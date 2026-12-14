import argparse
import os
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from pathlib import Path


def norm_bytes(data: bytes, roots: list[Path]) -> bytes:
    out = data.replace(b"\r\n", b"\n")
    variants: set[str] = set()
    for root in roots:
        for base in (str(root), str(root.resolve()), root.as_posix(), root.resolve().as_posix()):
            variants.add(base)
            variants.add(base.replace("\\", "/"))
            if len(base) >= 2 and base[1] == ":":
                variants.add(base[0].lower() + base[1:])
                variants.add(base[0].upper() + base[1:])
                variants.add(base[0].lower() + base[1:].replace("\\", "/"))
                variants.add(base[0].upper() + base[1:].replace("\\", "/"))
    for v in sorted(variants, key=len, reverse=True):
        out = out.replace(v.encode("utf-8"), b"<TMP>")
    return out


def tree_snapshot(root: Path) -> dict[str, bytes | None]:
    snap: dict[str, bytes | None] = {}
    for p in sorted(root.rglob("*")):
        rel_path = p.relative_to(root)
        rel = rel_path.as_posix()
        if p.is_dir():
            snap[rel] = None
        elif "target" in rel_path.parts or "build" in rel_path.parts:
            snap[rel] = b"<BUILD>"
        else:
            snap[rel] = p.read_bytes()
    return snap


def run_one(exe: Path, args: list[str], cwd: Path, env: dict[str, str] | None = None) -> subprocess.CompletedProcess[bytes]:
    return subprocess.run(
        [str(exe), *args],
        cwd=cwd,
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=300,
    )


def wait_port_ready(port: int, proc: subprocess.Popen[bytes], timeout_s: float = 10.0) -> bool:
    deadline = time.monotonic() + timeout_s
    probe = b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n"
    while time.monotonic() < deadline:
        if proc.poll() is not None:
            return False
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.3) as sock:
                sock.settimeout(1.0)
                sock.sendall(probe)
                data = sock.recv(256)
                if b"200 OK" in data:
                    return True
        except OSError:
            pass
        time.sleep(0.05)
    return False


def wait_port_closed(port: int, timeout_s: float = 5.0) -> None:
    deadline = time.monotonic() + timeout_s
    while time.monotonic() < deadline:
        try:
            with socket.create_connection(("127.0.0.1", port), timeout=0.1):
                pass
            time.sleep(0.05)
        except OSError:
            return


def is_reg_start(pre_args: list[str]) -> int | None:
    if len(pre_args) >= 2 and pre_args[0] == "registry" and pre_args[1] == "start":
        if len(pre_args) >= 4 and pre_args[3].isdigit():
            return int(pre_args[3])
        if len(pre_args) >= 3 and pre_args[2].isdigit():
            return int(pre_args[2])
        return 8090
    return None


def run_side_with_registry(
    side_exe: Path,
    oracle: Path,
    pres: list[list[str]],
    t_side: Path,
    p_side: Path,
    w_side: Path,
    cargs: list[str],
    shared_keys: dict[str, bytes] | None = None,
) -> tuple[bool, subprocess.CompletedProcess[bytes] | None, dict[str, bytes] | None]:
    home_dir = t_side / "home"
    home_dir.mkdir(exist_ok=True)
    env = os.environ.copy()
    env["USERPROFILE"] = str(home_dir)
    env["HOME"] = str(home_dir)
    out_keys: dict[str, bytes] | None = shared_keys
    bg_procs: list[tuple[subprocess.Popen[bytes], int]] = []
    try:
        for pre_args in pres:
            port = is_reg_start(pre_args)
            if port is not None:
                env["SALIVO_REGISTRY_URL"] = f"http://127.0.0.1:{port}"
                launch_args = pre_args
                if len(pre_args) == 3 and pre_args[2].isdigit():
                    launch_args = ["registry", "start", "local", pre_args[2]]
                proc = subprocess.Popen(
                    [str(oracle), *launch_args],
                    cwd=p_side,
                    env=env,
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                )
                bg_procs.append((proc, port))
                if not wait_port_ready(port, proc):
                    return True, None, out_keys
            elif pre_args == ["key", "generate"]:
                kdir = home_dir / ".salivo" / "keys"
                if shared_keys is not None:
                    kdir.mkdir(parents=True, exist_ok=True)
                    for fname, fbytes in shared_keys.items():
                        (kdir / fname).write_bytes(fbytes)
                else:
                    pr = run_one(oracle, pre_args, p_side, env=env)
                    if pr.returncode != 0:
                        return True, None, out_keys
                    if kdir.is_dir():
                        out_keys = {kf.name: kf.read_bytes() for kf in kdir.iterdir() if kf.is_file()}
            else:
                pr = run_one(oracle, pre_args, p_side, env=env)
                if pr.returncode != 0:
                    return True, None, out_keys
        res = run_one(side_exe, cargs, w_side, env=env)
        return False, res, out_keys
    finally:
        for proc, port in reversed(bg_procs):
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait(timeout=5)
            wait_port_closed(port)


def is_crash(rc: int) -> bool:
    return rc < 0 or rc >= 0x80000000


def parse_case(toks: list[str]) -> tuple[list[str], list[list[str]], str | None, list[str]]:
    fixtures: list[str] = []
    pres: list[list[str]] = []
    cwd_rel: str | None = None
    i = 1
    while i < len(toks) and toks[i].startswith("@"):
        tok = toks[i]
        if tok.startswith("@fix="):
            fixtures.append(tok[5:])
        elif tok.startswith("@pre="):
            pres.append(shlex.split(tok[5:]))
        elif tok.startswith("@cwd="):
            cwd_rel = tok[5:]
        else:
            raise ValueError(f"unknown directive: {tok}")
        i += 1
    return fixtures, pres, cwd_rel, toks[i:]


def main() -> int:
    spm_root = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser()
    ap.add_argument("--unit", default=None)
    ap.add_argument("--oracle", default=os.environ.get("SPM_ORACLE", str(Path.home() / ".salivo" / "bin" / "spm.exe")))
    ap.add_argument("--sut", default=os.environ.get("SPM_SUT", str(spm_root / "target/debug/spm.exe")))
    ap.add_argument("--cases", default=str(spm_root / "tests/cases.txt"))
    args = ap.parse_args()

    oracle = Path(args.oracle)
    sut = Path(args.sut)
    if not oracle.exists():
        print(f"missing oracle: {oracle}", file=sys.stderr)
        return 2
    if not sut.exists():
        print(f"missing sut: {sut}", file=sys.stderr)
        return 2

    cases: list[tuple[str, list[str]]] = []
    for raw in Path(args.cases).read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        toks = shlex.split(line)
        if args.unit and toks[0] != args.unit:
            continue
        cases.append((line, toks))

    ok = diff = crash = 0
    for label, toks in cases:
        try:
            fixtures, pres, cwd_rel, cargs = parse_case(toks)
            with tempfile.TemporaryDirectory() as d_ref, tempfile.TemporaryDirectory() as d_sut:
                t_ref, t_sut = Path(d_ref), Path(d_sut)
                p_ref, p_sut = t_ref / "case", t_sut / "case"
                p_ref.mkdir()
                p_sut.mkdir()
                setup_failed = False
                for name in fixtures:
                    src = spm_root / "tests/fixtures" / name
                    if not src.is_dir():
                        setup_failed = True
                        break
                    shutil.copytree(src, p_ref, dirs_exist_ok=True)
                    shutil.copytree(src, p_sut, dirs_exist_ok=True)
                w_ref = p_ref / cwd_rel if cwd_rel else p_ref
                w_sut = p_sut / cwd_rel if cwd_rel else p_sut
                has_reg = any(is_reg_start(pa) is not None for pa in pres)
                if not setup_failed and has_reg:
                    fail_ref, r_ref, shared_keys = run_side_with_registry(oracle, oracle, pres, t_ref, p_ref, w_ref, cargs)
                    fail_sut, r_sut, _ = run_side_with_registry(sut, oracle, pres, t_sut, p_sut, w_sut, cargs, shared_keys=shared_keys)
                    if fail_ref or fail_sut or r_ref is None or r_sut is None:
                        crash += 1
                        print(f"CRASH setup {label}")
                        continue
                else:
                    if not setup_failed:
                        for pre_args in pres:
                            pr_ref = run_one(oracle, pre_args, p_ref)
                            pr_sut = run_one(oracle, pre_args, p_sut)
                            if pr_ref.returncode != 0 or pr_sut.returncode != 0:
                                setup_failed = True
                                break
                    if setup_failed:
                        crash += 1
                        print(f"CRASH setup {label}")
                        continue
                    r_ref = run_one(oracle, cargs, w_ref)
                    r_sut = run_one(sut, cargs, w_sut)
                if is_crash(r_ref.returncode) or is_crash(r_sut.returncode):
                    crash += 1
                    print(f"CRASH {label} (ref={r_ref.returncode}, sut={r_sut.returncode})")
                    continue
                diffs: list[str] = []
                if r_ref.returncode != r_sut.returncode:
                    diffs.append(f"exit({r_ref.returncode}!={r_sut.returncode})")
                if norm_bytes(r_ref.stdout, [p_ref, t_ref]) != norm_bytes(r_sut.stdout, [p_sut, t_sut]):
                    diffs.append("stdout")
                if bool(r_ref.stderr) and not r_sut.stderr:
                    diffs.append("stderr-empty")
                if tree_snapshot(p_ref) != tree_snapshot(p_sut):
                    diffs.append("files")
                if diffs:
                    diff += 1
                    print(f"DIFF {','.join(diffs)} {label}")
                else:
                    ok += 1
                    print(f"OK {label}")
        except (OSError, ValueError, subprocess.TimeoutExpired) as exc:
            crash += 1
            print(f"CRASH {label} ({exc})")

    print(f"TOTAL ok={ok} diff={diff} crash={crash}")
    return 0 if diff == 0 and crash == 0 else 1


if __name__ == "__main__":
    raise SystemExit(main())
