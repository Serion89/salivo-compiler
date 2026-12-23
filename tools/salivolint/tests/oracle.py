import argparse
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path


def norm(data: bytes) -> bytes:
    # --version: the port prints the release version, the Rust tool its own 1.0
    return re.sub(rb"\Asalivolint \d\S*\s*\Z", b"salivolint <version>\n", data.replace(b"\r\n", b"\n"))


def run_exe(exe: Path, args: list[str], cwd: Path, stdin_bytes: bytes | None = None):
    return subprocess.run(
        [str(exe), *args],
        cwd=cwd,
        input=stdin_bytes,
        stdin=None if stdin_bytes is not None else subprocess.DEVNULL,
        capture_output=True,
        timeout=60,
    )


def collect_repo_sal_files(repo_root: Path) -> list[Path]:
    files: list[Path] = []
    for rel in ("tests", "examples", "std", "compiler/stage3", "tools"):
        d = repo_root / rel
        if not d.is_dir():
            continue
        for p in sorted(d.rglob("*.sal")):
            if p.is_file() and "target" not in p.parts and "build" not in p.parts:
                # `total func` (unit F8) is Stage 3 syntax: the Rust parser the oracle runs cannot read it
                if "total func" in p.read_text(encoding="utf-8", errors="replace"):
                    continue
                files.append(p)
    return sorted(files)


def first_diff(label: str, a: bytes, b: bytes) -> str:
    la = a.splitlines()
    lb = b.splitlines()
    for i in range(max(len(la), len(lb))):
        ea = la[i] if i < len(la) else b"<EOF>"
        eb = lb[i] if i < len(lb) else b"<EOF>"
        if ea != eb:
            return f"{label}@{i + 1}: oracle={ea[:160]!r} sut={eb[:160]!r}"
    return f"{label}: len oracle={len(a)} sut={len(b)}"


def synthetic_cases() -> list[tuple[str, list[str], bytes, str | None]]:
    long_body = "".join(f"    let x{i} = {i};\n" for i in range(52))
    return [
        # Naming conventions (fire / clean)
        ("naming_func_fire", ["--stdin"], b"func badName() {}\n", None),
        ("naming_func_clean", ["--stdin"], b"/// ok\npub func good_name() {}\n", None),
        ("naming_param_fire", ["--stdin"], b"func f(badParam: int) {}\n", None),
        ("naming_var_fire", ["--stdin"], b"func f() { let badVar = 1; }\n", None),
        ("naming_var_underscore_clean", ["--stdin"], b"func f() { let _Ok = 1; }\n", None),
        ("naming_const_fire", ["--stdin"], b"const badConst = 1;\n", None),
        ("naming_const_clean", ["--stdin"], b"const GOOD_CONST = 1;\n", None),
        ("naming_struct_fire", ["--stdin"], b"struct bad_struct { int x; }\n", None),
        ("naming_struct_clean", ["--stdin"], b"/// ok\npub struct GoodStruct { int x; }\n", None),
        ("naming_enum_fire", ["--stdin"], b"enum bad_enum { bad_var }\n", None),
        ("naming_enum_clean", ["--stdin"], b"enum GoodEnum { GoodVar }\n", None),
        ("naming_trait_fire", ["--stdin"], b"trait bad_trait { func f(self); }\n", None),
        ("naming_trait_clean", ["--stdin"], b"trait GoodTrait { func f(self); }\n", None),
        # Imports
        ("import_dup_fire", ["--stdin"], b"><a.b;\n><a.b;\nfunc f() {}\n", None),
        ("import_order_fire", ["--stdin"], b"><b.c;\n><a.b;\nfunc f() {}\n", None),
        ("import_clean", ["--stdin"], b"><a.b;\n><b.c;\nfunc f() {}\n", None),
        # Docs
        ("doc_pub_fn_fire", ["--stdin"], b"pub func no_doc() {}\n", None),
        ("doc_pub_fn_slash_clean", ["--stdin"], b"/// documented\npub func has_doc() {}\n", None),
        ("doc_pub_fn_block_clean", ["--stdin"], b"/** documented */\npub func has_doc() {}\n", None),
        ("doc_pub_struct_fire", ["--stdin"], b"pub struct NoDoc { int x; }\n", None),
        ("doc_pub_struct_clean", ["--stdin"], b"/// ok\npub struct HasDoc { int x; }\n", None),
        # Dead / unreachable / redundant / suspicious
        ("dead_code_return_fire", ["--stdin"], b"func f() -> int { return 1; let x = 2; }\n", None),
        ("dead_code_break_fire", ["--stdin"], b"func f() { while (true) { break; let x = 1; } }\n", None),
        ("dead_code_continue_fire", ["--stdin"], b"func f() { while (true) { continue; let x = 1; } }\n", None),
        ("if_true_fire", ["--stdin"], b"func f() { if (true) { let x = 1; } }\n", None),
        ("if_false_fire", ["--stdin"], b"func f() { if (false) { let x = 1; } }\n", None),
        ("while_false_fire", ["--stdin"], b"func f() { while (false) { let x = 1; } }\n", None),
        ("self_cmp_fire", ["--stdin"], b"func f(int x) -> bool { return x == x; }\n", None),
        ("self_assign_fire", ["--stdin"], b"func f() { let x = x; }\n", None),
        # Long function & deep nesting
        ("long_fn_fire", ["--stdin"], f"func f() {{\n{long_body}}}\n".encode("utf-8"), None),
        ("deep_nest_fire", ["--stdin"], b"func f() { if (1 == 2) { if (1 == 2) { if (1 == 2) { if (1 == 2) { let x = 1; } } } } }\n", None),
        # Async blocking & deprecated API
        ("async_block_fire", ["--stdin"], b"async func f() { io.file_read_sync(); io.file_write_sync(); th.thread_sleep(); }\n", None),
        ("async_block_clean", ["--stdin"], b"func f() { io.file_read_sync(); }\n", None),
        ("deprecated_api_fire", ["--stdin"], b"func f() { legacy_foo(); my_deprecated_fn(); }\n", None),
        ("deprecated_api_clean", ["--stdin"], b"func f() { modern_fn(); }\n", None),
        # Flags: --json, --deny, --config
        ("json_output", ["--stdin", "--json"], b"pub func badName() { let x = x; }\n", None),
        ("deny_flag_exit1", ["--stdin", "--deny"], b"func badName() {}\n", None),
        ("deny_flag_clean_exit0", ["--stdin", "--deny"], b"func good() {}\n", None),
        (
            "config_allow_rule",
            ["--stdin", "--json", "--config", "lint.toml"],
            b"pub func badName() {}\n",
            (
                "max_function_length = 50\n"
                "max_nesting_depth = 4\n"
                "enforce_snake_case = false\n"
                "enforce_pascal_case = true\n"
                "check_pub_docs = false\n"
                "[rules]\n"
                "\"style/naming_convention\" = \"allow\"\n"
            ),
        ),
        (
            "config_deny_rule",
            ["--stdin", "--deny", "--config", "lint.toml"],
            b"pub func badName() {}\n",
            (
                "max_function_length = 50\n"
                "max_nesting_depth = 4\n"
                "enforce_snake_case = true\n"
                "enforce_pascal_case = true\n"
                "check_pub_docs = false\n"
                "[rules]\n"
                "\"style/naming_convention\" = \"deny\"\n"
            ),
        ),
        ("version_flag", ["--version"], b"", None),
        ("missing_path", ["no_such_file_xyz.sal"], b"", None),
    ]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--oracle", required=True)
    ap.add_argument("--sut", required=True)
    ap.add_argument("--repo-root", default=str(Path(__file__).resolve().parents[3]))
    ap.add_argument("--limit", type=int, default=0)
    args = ap.parse_args()

    oracle = Path(args.oracle).resolve()
    sut = Path(args.sut).resolve()
    repo_root = Path(args.repo_root).resolve()

    ok = 0
    diff = 0
    crash = 0

    with tempfile.TemporaryDirectory(prefix="salivolint_oracle_") as td:
        tmp = Path(td)
        for name, cli_args, stdin_bytes, cfg_text in synthetic_cases():
            if cfg_text is not None:
                (tmp / "lint.toml").write_text(cfg_text, encoding="utf-8")
            try:
                ores = run_exe(oracle, cli_args, tmp, stdin_bytes if "--stdin" in cli_args else None)
                sres = run_exe(sut, cli_args, tmp, stdin_bytes if "--stdin" in cli_args else None)
            except Exception as e:
                print(f"CRASH {name}: {e}")
                crash += 1
                continue
            errs: list[str] = []
            if ores.returncode != sres.returncode:
                errs.append(f"rc: oracle={ores.returncode} sut={sres.returncode}")
            o_out, s_out = norm(ores.stdout), norm(sres.stdout)
            if "--json" in cli_args:
                try:
                    oj = json.loads(o_out.decode("utf-8"))
                    sj = json.loads(s_out.decode("utf-8"))
                    if oj != sj:
                        errs.append(first_diff("json", o_out, s_out))
                except Exception:
                    if o_out != s_out:
                        errs.append(first_diff("stdout", o_out, s_out))
            elif o_out != s_out:
                errs.append(first_diff("stdout", o_out, s_out))
            if norm(ores.stderr) != norm(sres.stderr):
                # Parse-error wording may differ; check both non-empty or equal
                if (norm(ores.stderr) == b"") != (norm(sres.stderr) == b""):
                    errs.append(first_diff("stderr", norm(ores.stderr), norm(sres.stderr)))
            if errs:
                print(f"DIFF {name}: " + "; ".join(errs))
                diff += 1
            else:
                ok += 1

        files = collect_repo_sal_files(repo_root)
        if args.limit > 0:
            files = files[: args.limit]
        for p in files:
            rel = p.relative_to(repo_root).as_posix()
            name = f"repo:{rel}"
            try:
                ores = run_exe(oracle, [str(p)], tmp)
                sres = run_exe(sut, [str(p)], tmp)
            except Exception as e:
                print(f"CRASH {name}: {e}")
                crash += 1
                continue
            errs = []
            if ores.returncode != sres.returncode:
                errs.append(f"rc: oracle={ores.returncode} sut={sres.returncode}")
            o_out, s_out = norm(ores.stdout), norm(sres.stdout)
            if o_out != s_out:
                errs.append(first_diff("stdout", o_out, s_out))
            if errs:
                print(f"DIFF {name}: " + "; ".join(errs))
                diff += 1
            else:
                ok += 1

    print(f"TOTAL ok={ok} diff={diff} crash={crash}")
    return 0 if (diff == 0 and crash == 0) else 1


if __name__ == "__main__":
    sys.exit(main())
