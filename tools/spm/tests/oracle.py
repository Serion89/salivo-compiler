import argparse
import json
import os
import re
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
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
        if rel == "salivo.lock" or rel.endswith("/salivo.lock"):
            snap[rel] = norm_bytes(p.read_bytes(), [root])
        elif rel in ("dist_manifest.json",) or rel.endswith("/dist_manifest.json"):
            try:
                snap[rel] = json.dumps(json.loads(p.read_text(encoding="utf-8")), sort_keys=True).encode("utf-8")
            except (json.JSONDecodeError, UnicodeDecodeError):
                snap[rel] = p.read_bytes()
        elif rel.endswith("releases_ledger.json") or rel.endswith("releases_ledger.json.bkp"):
            try:
                obj = json.loads(p.read_text(encoding="utf-8"))
                obj["ledger_digest"] = "<DIGEST>"
                for rec in obj.get("releases", []):
                    if isinstance(rec, dict):
                        if rec.get("published_at_unix") is not None:
                            rec["published_at_unix"] = "<TS>"
                        if rec.get("rolled_back_at_unix") is not None:
                            rec["rolled_back_at_unix"] = "<TS>"
                snap[rel] = json.dumps(obj, sort_keys=True).encode("utf-8")
            except (json.JSONDecodeError, UnicodeDecodeError):
                snap[rel] = p.read_bytes()
        elif p.is_dir():
            snap[rel] = None
        elif "target" in rel_path.parts or "build" in rel_path.parts:
            snap[rel] = b"<BUILD>"
        else:
            snap[rel] = p.read_bytes()
    return snap


def reg_archives_snapshot(pkg_root: Path) -> dict[str, bytes]:
    if not pkg_root.is_dir():
        return {}
    return {
        p.relative_to(pkg_root).as_posix(): p.read_bytes()
        for p in sorted(pkg_root.rglob("archive.json"))
        if p.is_file()
    }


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


def is_reg_start(pre_args: list[str]) -> tuple[int, bool] | None:
    if len(pre_args) >= 2 and pre_args[0] in ("registry", "sut_registry") and pre_args[1] == "start":
        use_side = pre_args[0] == "sut_registry"
        if len(pre_args) >= 4 and pre_args[3].isdigit():
            return int(pre_args[3]), use_side
        if len(pre_args) >= 3 and pre_args[2].isdigit():
            return int(pre_args[2]), use_side
        return 8090, use_side
    return None


def needs_reg_runner(pres: list[list[str]]) -> bool:
    return any(
        is_reg_start(pa) is not None
        or (len(pa) >= 1 and pa[0] in ("mock_http", "seed_register", "sut_run", "switch_mirror_home"))
        for pa in pres
    )


def start_mock_http(port: int, mode: str) -> tuple[socket.socket, threading.Event, threading.Thread]:
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", port))
    srv.listen(8)
    srv.settimeout(0.2)
    stop_ev = threading.Event()

    def serve() -> None:
        while not stop_ev.is_set():
            try:
                conn, _ = srv.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            with conn:
                try:
                    conn.settimeout(1.0)
                    _ = conn.recv(4096)
                    if mode == "bad_cl":
                        conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: nope\r\nConnection: close\r\n\r\n{}")
                    elif mode == "oversize_cl":
                        conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 268435457\r\nConnection: close\r\n\r\n")
                    elif mode == "oversize_stream":
                        conn.sendall(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n")
                        chunk = b"x" * (1024 * 1024)
                        for _ in range(257):
                            conn.sendall(chunk)
                except OSError:
                    pass

    t = threading.Thread(target=serve, daemon=True)
    t.start()
    return srv, stop_ev, t


TOKEN_RE = re.compile(r"^salivo_token_[0-9a-f]{64}$")
PBKDF2_RE = re.compile(r"^pbkdf2-sha256\$100000\$[0-9a-f]{32}\$[0-9a-f]{64}$")


def validate_seeded_user(home_dir: Path, username: str) -> bool:
    users_path = home_dir / ".salivo" / "registry_db" / "users.json"
    if not users_path.is_file():
        return False
    users = json.loads(users_path.read_text(encoding="utf-8"))
    for u in users:
        if u.get("username") == username:
            return bool(
                PBKDF2_RE.fullmatch(u.get("password_hash", ""))
                and TOKEN_RE.fullmatch(u.get("token", ""))
            )
    return False


def run_side_with_registry(
    side_exe: Path,
    oracle: Path,
    pres: list[list[str]],
    t_side: Path,
    p_side: Path,
    w_side: Path,
    cargs: list[str],
    shared_keys: dict[str, bytes] | None = None,
    env_extra: dict[str, str] | None = None,
) -> tuple[bool, subprocess.CompletedProcess[bytes] | None, dict[str, bytes] | None]:
    home_dir = t_side / "home"
    home_dir.mkdir(exist_ok=True)
    env = os.environ.copy()
    env.pop("SALIVO_HOME", None)
    env.pop("SALIVO_CACHE_DIR", None)
    if env_extra:
        env.update(env_extra)
    env["USERPROFILE"] = str(home_dir)
    env["HOME"] = str(home_dir)
    out_keys: dict[str, bytes] | None = shared_keys
    bg_procs: list[tuple[subprocess.Popen[bytes], int]] = []
    mock_srvs: list[tuple[socket.socket, threading.Event, threading.Thread]] = []
    try:
        for pre_args in pres:
            reg_info = is_reg_start(pre_args)
            if reg_info is not None:
                port, use_side = reg_info
                srv_exe = side_exe if use_side else oracle
                env["SALIVO_REGISTRY_URL"] = f"http://127.0.0.1:{port}"
                launch_args = ["registry", *pre_args[1:]]
                if len(launch_args) == 3 and launch_args[2].isdigit():
                    launch_args = ["registry", "start", "local", launch_args[2]]
                proc = subprocess.Popen(
                    [str(srv_exe), *launch_args],
                    cwd=p_side,
                    env=env,
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                )
                bg_procs.append((proc, port))
                if not wait_port_ready(port, proc):
                    return True, None, out_keys
            elif len(pre_args) == 3 and pre_args[0] == "mock_http" and pre_args[1].isdigit():
                port = int(pre_args[1])
                env["SALIVO_REGISTRY_URL"] = f"http://127.0.0.1:{port}"
                mock_srvs.append(start_mock_http(port, pre_args[2]))
            elif len(pre_args) == 5 and pre_args[0] == "seed_register" and pre_args[2].isdigit():
                who, port, uname, upass = pre_args[1], int(pre_args[2]), pre_args[3], pre_args[4]
                seed_exe = side_exe if who == "side" else oracle
                env["SALIVO_REGISTRY_URL"] = f"http://127.0.0.1:{port}"
                sproc = subprocess.Popen(
                    [str(seed_exe), "registry", "start", "local", str(port)],
                    cwd=p_side,
                    env=env,
                    stdin=subprocess.DEVNULL,
                    stdout=subprocess.PIPE,
                    stderr=subprocess.PIPE,
                )
                try:
                    if not wait_port_ready(port, sproc):
                        return True, None, out_keys
                    if (
                        run_one(seed_exe, ["key", "generate"], p_side, env=env).returncode != 0
                        or run_one(seed_exe, ["register", "-u", uname, "-p", upass], p_side, env=env).returncode != 0
                        or run_one(seed_exe, ["logout"], p_side, env=env).returncode != 0
                    ):
                        return True, None, out_keys
                finally:
                    if sproc.poll() is None:
                        sproc.terminate()
                        try:
                            sproc.wait(timeout=5)
                        except subprocess.TimeoutExpired:
                            sproc.kill()
                            sproc.wait(timeout=5)
                    wait_port_closed(port)
                if not validate_seeded_user(home_dir, uname):
                    return True, None, out_keys
            elif len(pre_args) >= 2 and pre_args[0] == "switch_mirror_home" and pre_args[1].isdigit():
                m_port = int(pre_args[1])
                m_home = t_side / "home_mirror"
                salivo_dir = m_home / ".salivo"
                salivo_dir.mkdir(parents=True, exist_ok=True)
                (salivo_dir / "federation.toml").write_text(
                    f'authoritative_registry = "http://127.0.0.1:{m_port}"\n'
                    'authoritative_public_key = ""\n'
                    'preferred_region = "local"\n'
                    "max_acceptable_lag_events = 50\n"
                    "mirrors = []\n",
                    encoding="utf-8",
                )
                home_dir = m_home
                env["USERPROFILE"] = str(home_dir)
                env["HOME"] = str(home_dir)
            elif len(pre_args) >= 2 and pre_args[0] == "sut_run":
                pr = run_one(side_exe, pre_args[1:], p_side, env=env)
                if pr.returncode != 0:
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
        for msrv, sev, sth in reversed(mock_srvs):
            sev.set()
            try:
                msrv.close()
            except OSError:
                pass
            sth.join(timeout=2)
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


def parse_case(toks: list[str]) -> tuple[list[str], list[list[str]], str | None, str | None, dict[str, str], list[str]]:
    fixtures: list[str] = []
    pres: list[list[str]] = []
    cwd_rel: str | None = None
    home_fix: str | None = None
    env_extra: dict[str, str] = {}
    i = 1
    while i < len(toks) and toks[i].startswith("@"):
        tok = toks[i]
        if tok.startswith("@fix="):
            fixtures.append(tok[5:])
        elif tok.startswith("@home="):
            home_fix = tok[6:]
        elif tok.startswith("@env="):
            kv = tok[5:]
            if "=" not in kv:
                raise ValueError(f"invalid @env directive: {tok}")
            k, v = kv.split("=", 1)
            env_extra[k] = v
        elif tok.startswith("@pre="):
            pres.append(shlex.split(tok[5:]))
        elif tok.startswith("@cwd="):
            cwd_rel = tok[5:]
        else:
            raise ValueError(f"unknown directive: {tok}")
        i += 1
    return fixtures, pres, cwd_rel, home_fix, env_extra, toks[i:]


def main() -> int:
    spm_root = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser()
    ap.add_argument("--unit", default=None)
    ap.add_argument("--oracle", default=os.environ.get("SPM_ORACLE", str(Path.home() / ".salivo" / "bin" / "spm.exe")))
    ap.add_argument("--sut", default=os.environ.get("SPM_SUT", str(spm_root / "target/debug/spm.exe")))
    ap.add_argument("--cases", default=str(spm_root / "tests/cases.txt"))
    ap.add_argument("--stderr", action=argparse.BooleanOptionalAction, default=False, help="compare normalized stderr text")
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
            fixtures, pres, cwd_rel, home_fix, env_extra, cargs = parse_case(toks)
            with tempfile.TemporaryDirectory() as d_ref, tempfile.TemporaryDirectory() as d_sut:
                t_ref, t_sut = Path(d_ref), Path(d_sut)
                p_ref, p_sut = t_ref / "case", t_sut / "case"
                p_ref.mkdir()
                p_sut.mkdir()
                setup_failed = False
                if home_fix:
                    hsrc = spm_root / "tests/fixtures" / home_fix
                    if not hsrc.is_dir():
                        setup_failed = True
                    else:
                        shutil.copytree(hsrc, t_ref / "home", dirs_exist_ok=True)
                        shutil.copytree(hsrc, t_sut / "home", dirs_exist_ok=True)
                for name in fixtures:
                    src = spm_root / "tests/fixtures" / name
                    if not src.is_dir():
                        setup_failed = True
                        break
                    shutil.copytree(src, p_ref, dirs_exist_ok=True)
                    shutil.copytree(src, p_sut, dirs_exist_ok=True)
                w_ref = p_ref / cwd_rel if cwd_rel else p_ref
                w_sut = p_sut / cwd_rel if cwd_rel else p_sut
                has_reg = needs_reg_runner(pres)
                if not setup_failed and has_reg:
                    fail_ref, r_ref, shared_keys = run_side_with_registry(oracle, oracle, pres, t_ref, p_ref, w_ref, cargs, env_extra=env_extra)
                    fail_sut, r_sut, _ = run_side_with_registry(sut, oracle, pres, t_sut, p_sut, w_sut, cargs, shared_keys=shared_keys, env_extra=env_extra)
                    if fail_ref or fail_sut or r_ref is None or r_sut is None:
                        crash += 1
                        print(f"CRASH setup {label}")
                        continue
                else:
                    use_iso = home_fix is not None or (len(cargs) > 0 and cargs[0] in ("registry", "mirror")) or any(
                        len(pa) > 0 and pa[0] in ("registry", "mirror") for pa in pres
                    )
                    env_ref = env_sut = None
                    if use_iso or env_extra:
                        env_ref = os.environ.copy()
                        env_sut = os.environ.copy()
                        if use_iso:
                            (t_ref / "home").mkdir(exist_ok=True)
                            (t_sut / "home").mkdir(exist_ok=True)
                            for ev in (env_ref, env_sut):
                                ev.pop("SALIVO_HOME", None)
                                ev.pop("SALIVO_CACHE_DIR", None)
                                ev.pop("SALIVO_REGISTRY_URL", None)
                            env_ref["USERPROFILE"] = env_ref["HOME"] = str(t_ref / "home")
                            env_sut["USERPROFILE"] = env_sut["HOME"] = str(t_sut / "home")
                        if env_extra:
                            env_ref.update(env_extra)
                            env_sut.update(env_extra)
                    if not setup_failed:
                        for pre_args in pres:
                            pr_ref = run_one(oracle, pre_args, p_ref, env=env_ref)
                            pr_sut = run_one(oracle, pre_args, p_sut, env=env_sut)
                            if pr_ref.returncode != 0 or pr_sut.returncode != 0:
                                setup_failed = True
                                break
                    if setup_failed:
                        crash += 1
                        print(f"CRASH setup {label}")
                        continue
                    r_ref = run_one(oracle, cargs, w_ref, env=env_ref)
                    r_sut = run_one(sut, cargs, w_sut, env=env_sut)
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
                elif args.stderr and norm_bytes(r_ref.stderr, [p_ref, t_ref]) != norm_bytes(r_sut.stderr, [p_sut, t_sut]):
                    diffs.append("stderr")
                if tree_snapshot(p_ref) != tree_snapshot(p_sut):
                    diffs.append("files")
                if has_reg and len(cargs) > 0 and cargs[0] == "publish":
                    ref_arch = reg_archives_snapshot(t_ref / "home" / ".salivo" / "registry_db" / "packages")
                    sut_arch = reg_archives_snapshot(t_sut / "home" / ".salivo" / "registry_db" / "packages")
                    if ref_arch != sut_arch:
                        diffs.append("reg-archive")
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
