"""Differential test of the Salivo sf (tools/sf) against the Rust sf, like tools/spm/tests/oracle.py.

Two modes:
  cases     (default) every line of cases.txt runs once with each sf in its own copy of the fixtures and its own HOME;
            the exit code, stdout, and the files the run left behind are compared.
  programs  every tests/*.sal of the repository runs with `sf run` under both; exit code and stdout are compared.

Diagnostic text differs by design (Stage 3 prints its own messages), so a case marked @cmp=lines compares the exit code
and the line number of the first error instead of the text; @cmp=src also compares the source line printed under it
("    --> <line>"). @cmp=help compares stdout without the --compiler and
--seed lines, which say the Rust pipeline is gone. @design marks a case whose result differs on purpose (the Rust
pipeline is gone): it is run and shown, never counted as a difference.

Both sfs see the same environment, so point both at the same salivoc with SALIVO_STAGE3_COMPILER/SALIVO_STAGE3_DIR
and at the same std with SALIVO_STD_PATH. Until salivoc has SALIVO_CHECK_ONLY / SALIVO_DUMP (unit F7), set
SALIVO_STAGE3_COMPILER to tests/salivoc_stub.sh and SALIVO_STUB_REAL to the real salivoc. On Windows, where that
shell script cannot run, build tests/stub/salivoc_stub.sal (the same stub in Salivo) and point SALIVO_STAGE3_COMPILER
at that binary instead.
"""
import argparse
import os
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
SF_ROOT = HERE.parent
REPO = SF_ROOT.parent.parent

RUST_LINE = re.compile(r"Line (\d+), Col (\d+)")
STAGE3_LINE = re.compile(r"\((?:[^()]*, )?line (\d+), column (\d+)\)|\.sal:(\d+):(\d+)")


def norm(data: bytes, roots: list[Path]) -> bytes:
    out = data.replace(b"\r\n", b"\n")
    for root in sorted({str(r) for r in roots} | {str(r.resolve()) for r in roots}, key=len, reverse=True):
        out = out.replace(root.encode(), b"<TMP>")
    return version_line(usage_names(out))


VERSION_LINE = re.compile(rb"^salivo \d+\.\d+\.\d+\S*$", re.M)


def version_line(text: bytes) -> bytes:
    """`sf version` prints the release version (editors/vscode/package.json, through scripts/gen_sf_version.py);
    the Rust sf prints its crate version (0.1.0). That one line is accepted as different, so it reads the same
    for both."""
    return VERSION_LINE.sub(b"salivo <version>", text)


USAGE_SF = re.compile(rb"^(\s*Usage: )sf\.exe\b", re.M)


def usage_names(text: bytes) -> bytes:
    """clap names the program in a Usage line after argv[0]: `sf.exe` on Windows for the Rust sf, `sf` for the
    port. Both are the same program, so a Usage line reads `sf` for either."""
    return USAGE_SF.sub(rb"\1sf", text)


def first_error_line(text: str):
    m1 = STAGE3_LINE.search(text)
    m2 = RUST_LINE.search(text)
    if m1:
        return int(m1.group(1) or m1.group(3))
    if m2:
        return int(m2.group(1))
    return None


SOURCE_LINE = re.compile(r"^    --> (.*)$", re.M)


def first_source_line(text: str):
    """The text of the first "    --> " line both sfs print under a diagnostic, or None"""
    m = SOURCE_LINE.search(text.replace("\r\n", "\n"))
    return m.group(1) if m else None


def strip_help(text: bytes) -> bytes:
    keep = [l for l in text.split(b"\n") if b"--compiler" not in l and b"--seed" not in l]
    return b"\n".join(keep)


def snapshot(root: Path) -> dict[str, bytes | None]:
    snap: dict[str, bytes | None] = {}
    for p in sorted(root.rglob("*")):
        rel = p.relative_to(root)
        key = rel.as_posix()
        if p.is_dir():
            snap[key] = None
        elif "target" in rel.parts or "build" in rel.parts:
            # binaries, stamps and wasm modules differ between compilers' runs; their presence is what counts
            snap[key] = b"<BUILD>"
        else:
            snap[key] = p.read_bytes()
    return snap


def parse_case(toks: list[str]):
    opts = {"fix": [], "cwd": None, "env": {}, "cmp": "out", "design": False}
    i = 1
    while i < len(toks) and toks[i].startswith("@"):
        t = toks[i]
        if t.startswith("@fix="):
            opts["fix"].append(t[5:])
        elif t.startswith("@cwd="):
            opts["cwd"] = t[5:]
        elif t.startswith("@env="):
            k, v = t[5:].split("=", 1)
            opts["env"][k] = v
        elif t.startswith("@cmp="):
            opts["cmp"] = t[5:]
        elif t == "@design":
            opts["design"] = True
        else:
            raise ValueError(f"unknown directive {t}")
        i += 1
    return opts, toks[i:]


def run(exe: Path, args: list[str], cwd: Path, env: dict[str, str], timeout: int = 600):
    return subprocess.run([str(exe), *args], cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout)


def side(exe: Path, opts, args, tmp: Path):
    case = tmp / "case"
    case.mkdir()
    for name in opts["fix"]:
        shutil.copytree(HERE / "fixtures" / name, case, dirs_exist_ok=True)
    (tmp / "home").mkdir()
    env = os.environ.copy()
    env["HOME"] = env["USERPROFILE"] = str(tmp / "home")
    env.update(opts["env"])
    cwd = case / opts["cwd"] if opts["cwd"] else case
    r = run(exe, args, cwd, env)
    return r, snapshot(case), [tmp, case]


def cases_mode(oracle: Path, sut: Path, cases_file: Path, unit: str | None) -> int:
    ok = diff = design = 0
    for raw in cases_file.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        toks = shlex.split(line)
        if unit and toks[0] != unit:
            continue
        opts, args = parse_case(toks)
        with tempfile.TemporaryDirectory() as dr, tempfile.TemporaryDirectory() as ds:
            rr, sr, roots_r = side(oracle, opts, args, Path(dr))
            rs, ss, roots_s = side(sut, opts, args, Path(ds))
        problems = []
        if rr.returncode != rs.returncode:
            problems.append(f"exit {rr.returncode} vs {rs.returncode}")
        out_r = norm(rr.stdout, roots_r)
        out_s = norm(rs.stdout, roots_s)
        if opts["cmp"] == "out" and out_r != out_s:
            problems.append("stdout differs")
        if opts["cmp"] == "help" and strip_help(out_r) != strip_help(out_s):
            problems.append("help text differs")
        if opts["cmp"] == "src":
            # the first error's line and the source line printed under it ("    --> <line, trimmed>")
            tr = (rr.stdout + rr.stderr).decode(errors="replace")
            ts = (rs.stdout + rs.stderr).decode(errors="replace")
            if first_error_line(tr) != first_error_line(ts):
                problems.append(f"first error line {first_error_line(tr)} vs {first_error_line(ts)}")
            if first_source_line(tr) != first_source_line(ts):
                problems.append(f"source line {first_source_line(tr)!r} vs {first_source_line(ts)!r}")
        if opts["cmp"] == "lines":
            lr = first_error_line((rr.stdout + rr.stderr).decode(errors="replace"))
            ls = first_error_line((rs.stdout + rs.stderr).decode(errors="replace"))
            if lr != ls:
                problems.append(f"first error line {lr} vs {ls}")
        if set(sr) != set(ss):
            problems.append(f"files differ: only rust {sorted(set(sr) - set(ss))}, only salivo {sorted(set(ss) - set(sr))}")
        else:
            changed = [k for k in sr if sr[k] != ss[k]]
            if changed:
                problems.append(f"file contents differ: {changed}")
        if not problems:
            ok += 1
            print(f"OK     {line}")
        elif opts["design"]:
            design += 1
            print(f"DESIGN {line}: {'; '.join(problems)}")
        else:
            diff += 1
            print(f"DIFF   {line}: {'; '.join(problems)}")
            for label, r in (("rust", rr), ("salivo", rs)):
                for stream, data in (("stdout", r.stdout), ("stderr", r.stderr)):
                    text = data.decode(errors="replace").strip()
                    if text:
                        print(f"       {label} {stream}: " + text.replace("\n", "\n         ")[:1500])
    print(f"\n{ok} same, {diff} different, {design} different by design")
    return 0 if diff == 0 else 1


def programs_mode(oracle: Path, sut: Path, only: str | None, timeout: int) -> int:
    files = sorted((REPO / "tests").glob("*.sal"))
    if only:
        files = [f for f in files if only in f.name]
    ok = diff = 0
    for f in files:
        res = []
        for exe in (oracle, sut):
            with tempfile.TemporaryDirectory() as d:
                tmp = Path(d)
                (tmp / "home").mkdir()
                shutil.copy(f, tmp / f.name)
                env = os.environ.copy()
                env["HOME"] = env["USERPROFILE"] = str(tmp / "home")
                try:
                    r = run(exe, ["run", f.name], tmp, env, timeout)
                    res.append((r.returncode, norm(r.stdout, [tmp]), r.stderr.decode(errors="replace")))
                except subprocess.TimeoutExpired:
                    res.append(("timeout", b"", ""))
        (cr, outr, er), (cs, outs, es) = res
        if cr == cs and outr == outs:
            ok += 1
            print(f"OK     {f.name} (exit {cr})")
        else:
            diff += 1
            why = []
            if cr != cs:
                why.append(f"exit {cr} vs {cs}")
            if outr != outs:
                why.append("stdout differs")
            print(f"DIFF   {f.name}: {'; '.join(why)}")
            print("       rust stderr: " + er.strip()[-600:].replace("\n", "\n         "))
            print("       salivo stderr: " + es.strip()[-600:].replace("\n", "\n         "))
    print(f"\n{ok} same, {diff} different, of {len(files)} programs")
    return 0 if diff == 0 else 1


def main() -> int:
    # tools/sf/src/version.sal (SF_VERSION) comes from editors/vscode/package.json
    subprocess.run([sys.executable, os.path.join(str(REPO), "scripts", "gen_sf_version.py")], check=True)
    ap = argparse.ArgumentParser()
    ap.add_argument("mode", nargs="?", default="cases", choices=["cases", "programs"])
    ap.add_argument("--oracle", default=os.environ.get("SF_ORACLE", str(REPO / "target/release/sf")))
    ap.add_argument("--sut", default=os.environ.get("SF_SUT", str(SF_ROOT / "target/debug/sf")))
    ap.add_argument("--cases", default=str(HERE / "cases.txt"))
    ap.add_argument("--unit", default=None)
    ap.add_argument("--only", default=None, help="programs mode: only tests whose name contains this")
    ap.add_argument("--timeout", type=int, default=300)
    a = ap.parse_args()
    oracle, sut = Path(a.oracle), Path(a.sut)
    for p in (oracle, sut):
        if not p.exists():
            print(f"missing {p}", file=sys.stderr)
            return 2
    if a.mode == "programs":
        return programs_mode(oracle, sut, a.only, a.timeout)
    return cases_mode(oracle, sut, Path(a.cases), a.unit)


if __name__ == "__main__":
    sys.exit(main())
