import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def norm_bytes(data: bytes, roots: list[Path]) -> bytes:
    # --version: the port prints the release version, the Rust tool its own 1.0
    out = re.sub(rb"\Asalivofmt \d\S*\s*\Z", b"salivofmt <version>\n", data.replace(b"\r\n", b"\n"))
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


def norm_stderr(data: bytes, roots: list[Path], exes: list[Path]) -> bytes:
    out = norm_bytes(data, roots)
    for exe in exes:
        for pat in (str(exe), exe.name, exe.stem):
            out = out.replace(pat.encode("utf-8"), b"<EXE>")
    return out


def run_exe(
    exe: Path,
    args: list[str],
    cwd: Path,
    stdin_bytes: bytes | None = None,
) -> subprocess.CompletedProcess[bytes]:
    return subprocess.run(
        [str(exe), *args],
        cwd=cwd,
        input=stdin_bytes,
        stdin=None if stdin_bytes is not None else subprocess.DEVNULL,
        capture_output=True,
        timeout=60,
    )


def first_diff(label: str, a: bytes, b: bytes) -> str:
    la = a.splitlines()
    lb = b.splitlines()
    for idx in range(max(len(la), len(lb))):
        ea = la[idx] if idx < len(la) else b"<EOF>"
        eb = lb[idx] if idx < len(lb) else b"<EOF>"
        if ea != eb:
            return f"{label}@{idx + 1}: oracle={ea[:120]!r} sut={eb[:120]!r}"
    return f"{label}: len oracle={len(a)} sut={len(b)}"


def collect_repo_sal_files(repo_root: Path) -> list[Path]:
    dirs = ["tests", "examples", "std", "compiler/stage3", "tools"]
    files: list[Path] = []
    for rel in dirs:
        d = repo_root / rel
        if not d.is_dir():
            continue
        for p in sorted(d.rglob("*.sal")):
            if p.is_file():
                # Skip build/target artifacts inside tools
                if "target" in p.parts or "build" in p.parts:
                    continue
                # `total func` (unit F8) is Stage 3 syntax: the Rust parser the oracle runs cannot read it
                if "total func" in p.read_text(encoding="utf-8", errors="replace"):
                    continue
                files.append(p)
    return sorted(files)


def load_excluded_cases(cases_path: Path) -> dict[str, str]:
    excluded: dict[str, str] = {}
    if not cases_path.is_file():
        return excluded
    for raw in cases_path.read_text(encoding="utf-8").splitlines():
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("exclude "):
            rest = line[len("exclude "):].strip()
            if "#" in rest:
                name, reason = rest.split("#", 1)
                excluded[name.strip()] = reason.strip()
            else:
                excluded[rest] = "excluded in cases.txt"
    return excluded


def compare_run(
    name: str,
    oracle_res: subprocess.CompletedProcess[bytes],
    sut_res: subprocess.CompletedProcess[bytes],
    roots: list[Path],
    exes: list[Path],
    compare_stderr: bool,
    extra_oracle: bytes | None = None,
    extra_sut: bytes | None = None,
) -> list[str]:
    diffs: list[str] = []
    if oracle_res.returncode != sut_res.returncode:
        diffs.append(f"rc: oracle={oracle_res.returncode} sut={sut_res.returncode}")
    # Compare raw stdout bytes for formatting output (normalize only temp roots, NOT CRLF for code)
    o_out = norm_bytes(oracle_res.stdout, roots)
    s_out = norm_bytes(sut_res.stdout, roots)
    if o_out != s_out:
        diffs.append(first_diff("stdout", o_out, s_out))
    if compare_stderr:
        o_err = norm_stderr(oracle_res.stderr, roots, exes)
        s_err = norm_stderr(sut_res.stderr, roots, exes)
        if o_err != s_err:
            diffs.append(first_diff("stderr", o_err, s_err))
    if extra_oracle is not None and extra_sut is not None and extra_oracle != extra_sut:
        diffs.append(first_diff("file", extra_oracle, extra_sut))
    return diffs


def check_idempotence(
    exe: Path,
    src_bytes: bytes,
    cwd: Path,
) -> tuple[bool, str]:
    r1 = run_exe(exe, ["--stdin"], cwd, src_bytes)
    if r1.returncode != 0:
        return True, ""
    r2 = run_exe(exe, ["--stdin"], cwd, r1.stdout)
    if r2.returncode != 0:
        return False, f"second pass failed rc={r2.returncode}: {r2.stderr[:160]!r}"
    if r1.stdout != r2.stdout:
        return False, first_diff("idempotence", r1.stdout, r2.stdout)
    return True, ""


def make_synthetic_cases() -> list[tuple[str, str, bytes, list[str], dict[str, bytes] | None]]:
    """Returns (name, mode, stdin_or_file_bytes, args, extra_files)."""
    cases: list[tuple[str, str, bytes, list[str], dict[str, bytes] | None]] = []
    sample_unfmt = b"module demo;\nfunc add(int a,int b)->int{return a+b;}\n"
    sample_fmt = b"module demo;\n\nfunc add(int a, int b) -> int {\n    return a + b;\n}\n"

    cases.append(("flag_version", "direct", b"", ["--version"], None))
    cases.append(("flag_help", "direct", b"", ["--help"], None))
    cases.append(("flag_missing_file", "direct", b"", ["no_such_file.sal"], None))
    cases.append(("flag_missing_file_check", "direct", b"", ["--check", "no_such_file.sal"], None))
    cases.append(("flag_empty_stdin", "stdin", b"", ["--stdin"], None))
    cases.append(("flag_empty_write", "write", b"", ["--write", "empty.sal"], {"empty.sal": b""}))
    cases.append(("flag_empty_check", "direct", b"", ["--check", "empty.sal"], {"empty.sal": b""}))
    cases.append(("flag_dir_write", "dir_write", b"", ["--write", "sub"], {
        "sub/b.sal": sample_unfmt,
        "sub/nested/a.sal": b"func z(){return 1;}\n",
        "sub/ignore.txt": b"not salivo",
    }))
    cases.append(("flag_dir_check_fail", "direct", b"", ["--check", "sub"], {
        "sub/a.sal": sample_unfmt,
    }))
    cases.append(("flag_dir_check_ok", "direct", b"", ["--check", "sub"], {
        "sub/a.sal": sample_fmt,
    }))
    cases.append(("flag_diff", "direct", b"", ["--diff", "a.sal"], {"a.sal": sample_unfmt}))
    cases.append(("flag_multi_files", "direct", b"", ["a.sal", "b.sal"], {
        "a.sal": b"func a(){return 1;}\n",
        "b.sal": b"func b(){return 2;}\n",
    }))
    cases.append(("flag_config_tabs", "stdin", sample_unfmt, ["--config", "salivofmt.toml", "--stdin"], {
        "salivofmt.toml": b"indent_width = 2\nuse_tabs = true\nmax_line_length = 80\ntrailing_commas = true\nsort_imports = false\n",
    }))
    cases.append(("flag_config_sort_imports", "stdin", b"><b.mod;\n><a.mod;\nfunc f(){}\n", ["--config", "custom.toml", "--stdin"], {
        "custom.toml": b"indent_width = 4\nuse_tabs = false\nmax_line_length = 100\ntrailing_commas = true\nsort_imports = true\n",
    }))
    cases.append(("flag_config_partial_fallback", "stdin", sample_unfmt, ["--config", "partial.toml", "--stdin"], {
        "partial.toml": b"indent_width = 2\n",
    }))
    cases.append(("edge_parse_error_stdin", "stdin", b"func broken( { return 1; }", ["--stdin"], None))
    cases.append(("edge_parse_error_file", "direct", b"", ["bad.sal"], {"bad.sal": b"func broken( { return 1; }"}))
    cases.append(("edge_lex_error_string", "stdin", b"let s = \"unterminated", ["--stdin"], None))
    cases.append(("edge_lex_error_comment", "stdin", b"/* unclosed", ["--stdin"], None))
    cases.append(("edge_crlf_stdin", "stdin", b"module m;\r\nfunc f() -> int {\r\n    return 1;\r\n}\r\n", ["--stdin"], None))
    cases.append(("edge_bom_stdin", "stdin", b"\xef\xbb\xbfmodule m;\nfunc f()->int{return 1;}\n", ["--stdin"], None))
    cases.append(("edge_bom_file", "write", b"", ["--write", "bom.sal"], {"bom.sal": b"\xef\xbb\xbfmodule m;\nfunc f()->int{return 1;}\n"}))
    cases.append(("edge_tabs_stdin", "stdin", b"func f() {\n\tlet x = 1;\n\treturn x;\n}\n", ["--stdin"], None))
    cases.append(("edge_no_trailing_nl", "stdin", b"func f(){return 1;}", ["--stdin"], None))
    cases.append(("edge_non_ascii_str_cmt", "stdin", "// caf\xc3\xa9 \xe6\x97\xa5\xe6\x9c\xac\xe8\xaa\x9e\nfunc f() -> string { return \"h\xc3\xa9llo \xe4\xb8\x96\xe7\x95\x8c\"; }\n".encode("utf-8"), ["--stdin"], None))
    cases.append(("edge_non_ascii_ident", "stdin", "let caf\xc3\xa9 = 1;".encode("utf-8"), ["--stdin"], None))
    cases.append(("edge_char_escapes", "stdin", b"func f() { let a = '\\n'; let b = '\\t'; let c = '\\\\'; let d = '\\''; }\n", ["--stdin"], None))
    cases.append(("edge_i64_min", "stdin", b"func f() -> int { return -9223372036854775808; }\n", ["--stdin"], None))
    cases.append(("edge_right_assoc_sub", "stdin", b"func f(int a, int b, int c) -> int { return a - (b - c); }\n", ["--stdin"], None))
    return cases


def main() -> int:
    repo = Path(__file__).resolve().parents[3]
    ap = argparse.ArgumentParser()
    ap.add_argument("--oracle", default=str(repo / "target/release/salivofmt.exe"))
    ap.add_argument("--sut", default=str(repo / "tools/salivofmt/target/debug/salivofmt.exe"))
    ap.add_argument("--repo", default=str(repo))
    ap.add_argument("--cases", default=str(Path(__file__).with_name("cases.txt")))
    ap.add_argument("--no-stderr", action="store_true", help="Disable stderr comparison (enabled by default)")
    ap.add_argument("--limit", type=int, default=0, help="Limit number of repo .sal files (0 = all)")
    args = ap.parse_args()

    oracle = Path(args.oracle)
    sut = Path(args.sut)
    repo = Path(args.repo)
    compare_stderr = not args.no_stderr
    excluded = load_excluded_cases(Path(args.cases))

    if not oracle.is_file():
        print(f"oracle not found: {oracle}", file=sys.stderr)
        return 2
    if not sut.is_file():
        print(f"sut not found: {sut}", file=sys.stderr)
        return 2

    exes = [oracle, sut]
    ok = 0
    diff = 0
    crash = 0
    skipped = 0

    with tempfile.TemporaryDirectory(prefix="salivofmt_oracle_") as td:
        tmp = Path(td)
        # 1. Synthetic flag & edge-path cases
        for name, mode, data, cargs, extra in make_synthetic_cases():
            if name in excluded:
                print(f"SKIP {name} ({excluded[name]})")
                skipped += 1
                continue
            d_o = tmp / f"o_{name}"
            d_s = tmp / f"s_{name}"
            d_o.mkdir(parents=True, exist_ok=True)
            d_s.mkdir(parents=True, exist_ok=True)
            if extra:
                for rel, content in extra.items():
                    (d_o / rel).parent.mkdir(parents=True, exist_ok=True)
                    (d_o / rel).write_bytes(content)
                    (d_s / rel).parent.mkdir(parents=True, exist_ok=True)
                    (d_s / rel).write_bytes(content)
            try:
                r_o = run_exe(oracle, cargs, d_o, data if mode == "stdin" else None)
                r_s = run_exe(sut, cargs, d_s, data if mode == "stdin" else None)
            except Exception as exc:
                print(f"CRASH {name}: {exc}")
                crash += 1
                continue
            e_o = None
            e_s = None
            if mode == "write":
                target = cargs[-1]
                e_o = (d_o / target).read_bytes() if (d_o / target).is_file() else b"<MISSING>"
                e_s = (d_s / target).read_bytes() if (d_s / target).is_file() else b"<MISSING>"
            elif mode == "dir_write":
                sub = cargs[-1]
                e_o = b"\n".join(
                    p.relative_to(d_o / sub).as_posix().encode("utf-8") + b":" + p.read_bytes()
                    for p in sorted((d_o / sub).rglob("*")) if p.is_file()
                )
                e_s = b"\n".join(
                    p.relative_to(d_s / sub).as_posix().encode("utf-8") + b":" + p.read_bytes()
                    for p in sorted((d_s / sub).rglob("*")) if p.is_file()
                )
            diffs = compare_run(name, r_o, r_s, [d_o, d_s], exes, compare_stderr, e_o, e_s)
            if mode == "stdin" and not diffs:
                iok_o, imsg_o = check_idempotence(oracle, data, d_o)
                if not iok_o:
                    diffs.append(f"oracle_idem: {imsg_o}")
                iok_s, imsg_s = check_idempotence(sut, data, d_s)
                if not iok_s:
                    diffs.append(f"sut_idem: {imsg_s}")
            if diffs:
                print(f"DIFF {name}: " + "; ".join(diffs))
                diff += 1
            else:
                ok += 1

        # 2. Every repo .sal file via --stdin, --write, and idempotence
        repo_files = collect_repo_sal_files(repo)
        if args.limit > 0:
            repo_files = repo_files[:args.limit]
        d_stdin = tmp / "stdin_cwd"
        d_stdin.mkdir(parents=True, exist_ok=True)
        d_w_o = tmp / "write_o"
        d_w_s = tmp / "write_s"
        d_w_o.mkdir(parents=True, exist_ok=True)
        d_w_s.mkdir(parents=True, exist_ok=True)

        for p in repo_files:
            rel = p.relative_to(repo).as_posix()
            case_name = f"repo:{rel}"
            if case_name in excluded:
                print(f"SKIP {case_name} ({excluded[case_name]})")
                skipped += 1
                continue
            raw = p.read_bytes()
            # 2a. --stdin
            try:
                r_o = run_exe(oracle, ["--stdin"], d_stdin, raw)
                r_s = run_exe(sut, ["--stdin"], d_stdin, raw)
            except Exception as exc:
                print(f"CRASH {case_name} [stdin]: {exc}")
                crash += 1
                continue
            diffs = compare_run(case_name, r_o, r_s, [d_stdin], exes, compare_stderr)
            # 2b. --write on temp copy
            fo = d_w_o / rel
            fs = d_w_s / rel
            fo.parent.mkdir(parents=True, exist_ok=True)
            fs.parent.mkdir(parents=True, exist_ok=True)
            fo.write_bytes(raw)
            fs.write_bytes(raw)
            try:
                wo = run_exe(oracle, ["--write", str(fo)], d_w_o)
                ws = run_exe(sut, ["--write", str(fs)], d_w_s)
            except Exception as exc:
                print(f"CRASH {case_name} [write]: {exc}")
                crash += 1
                continue
            wdiffs = compare_run(f"{case_name}[write]", wo, ws, [d_w_o, d_w_s], exes, compare_stderr, fo.read_bytes(), fs.read_bytes())
            diffs.extend(f"write:{d}" for d in wdiffs)
            # 2c. idempotence on both binaries
            if r_o.returncode == 0:
                iok_o, imsg_o = check_idempotence(oracle, raw, d_stdin)
                if not iok_o:
                    diffs.append(f"oracle_idem:{imsg_o}")
            if r_s.returncode == 0:
                iok_s, imsg_s = check_idempotence(sut, raw, d_stdin)
                if not iok_s:
                    diffs.append(f"sut_idem:{imsg_s}")
            if diffs:
                print(f"DIFF {case_name}: " + "; ".join(diffs))
                diff += 1
            else:
                ok += 1

    print(f"TOTAL ok={ok} diff={diff} crash={crash} skipped={skipped}")
    return 0 if (diff == 0 and crash == 0) else 1


if __name__ == "__main__":
    raise SystemExit(main())
