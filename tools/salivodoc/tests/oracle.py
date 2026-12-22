import argparse
import subprocess
import sys
import tempfile
from pathlib import Path


def norm(data: bytes) -> bytes:
    return data.replace(b"\r\n", b"\n")


def run_exe(exe: Path, args: list[str], cwd: Path):
    return subprocess.run(
        [str(exe), *args],
        cwd=cwd,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=60,
    )


def dir_snapshot(d: Path) -> dict[str, bytes]:
    if not d.is_dir():
        return {}
    snap: dict[str, bytes] = {}
    for p in sorted(d.rglob("*")):
        if p.is_file():
            snap[p.relative_to(d).as_posix()] = norm(p.read_bytes())
    return snap


def compare_dirs(oracle_dir: Path, sut_dir: Path) -> list[str]:
    oa = dir_snapshot(oracle_dir)
    sa = dir_snapshot(sut_dir)
    errs: list[str] = []
    if set(oa.keys()) != set(sa.keys()):
        errs.append(f"files: oracle={sorted(oa.keys())} sut={sorted(sa.keys())}")
        return errs
    for rel in sorted(oa.keys()):
        if oa[rel] != sa[rel]:
            la = oa[rel].splitlines()
            lb = sa[rel].splitlines()
            for i in range(max(len(la), len(lb))):
                ea = la[i] if i < len(la) else b"<EOF>"
                eb = lb[i] if i < len(lb) else b"<EOF>"
                if ea != eb:
                    errs.append(f"{rel}@{i + 1}: oracle={ea[:140]!r} sut={eb[:140]!r}")
                    break
    return errs


def collect_repo_sal_files(repo_root: Path) -> list[Path]:
    files: list[Path] = []
    for rel in ("tests", "examples", "std", "compiler/stage3", "tools"):
        d = repo_root / rel
        if not d.is_dir():
            continue
        for p in sorted(d.rglob("*.sal")):
            if p.is_file() and "target" not in p.parts and "build" not in p.parts:
                files.append(p)
    return sorted(files)


def synthetic_cases() -> list[tuple[str, str, list[str], str | None]]:
    basic_src = (
        "/// Module header\n"
        "module demo.mod;\n"
        "/// Greeting helper\n"
        "pub func greet(int x, string name) -> int {\n"
        "    return x;\n"
        "}\n"
        "/// Private helper\n"
        "func secret() {}\n"
        "/// A 2D point\n"
        "pub struct Point {\n"
        "    int x;\n"
        "    int y;\n"
        "}\n"
        "/// Primary color\n"
        "pub enum Color { Red, Green, Blue }\n"
        "/// Showable trait\n"
        "pub trait Show { func show(self); }\n"
        "/// Limit constant\n"
        "pub const MAX_N = 100;\n"
    )
    escape_src = (
        "/// Doc with <tag> & \"quoted\"\n"
        "pub func escape_demo(int a) -> int {\n"
        "    return a;\n"
        "}\n"
    )
    return [
        ("all_formats", basic_src, [], None),
        ("html_only", basic_src, ["--html"], None),
        ("markdown_only", basic_src, ["--markdown"], None),
        ("md_alias", basic_src, ["--md"], None),
        ("json_only", basic_src, ["--json"], None),
        (
            "config_include_private",
            basic_src,
            ["--config", "doc.toml"],
            "theme = \"auto\"\nformat = \"all\"\ninclude_private = true\noutput_dir = \"unused\"\n",
        ),
        ("escape_doc_and_sig", escape_src, [], None),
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
    excluded_rust_xss = {"escape_doc_and_sig"}

    with tempfile.TemporaryDirectory(prefix="salivodoc_oracle_") as td:
        tmp = Path(td)
        for name, src, extra_args, cfg_text in synthetic_cases():
            if name in excluded_rust_xss:
                # Rust doc_generator.rs:467,481 fails to HTML-escape doc comments; verified in doc_test.sal
                continue
            src_path = tmp / f"{name}.sal"
            src_path.write_text(src, encoding="utf-8")
            if cfg_text is not None:
                (tmp / "doc.toml").write_text(cfg_text, encoding="utf-8")
            o_dir = tmp / f"o_{name}"
            s_dir = tmp / f"s_{name}"
            try:
                ores = run_exe(oracle, ["-o", str(o_dir), *extra_args, str(src_path)], tmp)
                sres = run_exe(sut, ["-o", str(s_dir), *extra_args, str(src_path)], tmp)
            except Exception as e:
                print(f"CRASH {name}: {e}")
                crash += 1
                continue
            errs = []
            if ores.returncode != sres.returncode:
                errs.append(f"rc: oracle={ores.returncode} sut={sres.returncode}")
            errs.extend(compare_dirs(o_dir, s_dir))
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
            o_dir = tmp / "o_repo"
            s_dir = tmp / "s_repo"
            for d in (o_dir, s_dir):
                if d.exists():
                    for child in d.rglob("*"):
                        if child.is_file():
                            child.unlink()
            try:
                ores = run_exe(oracle, ["-o", str(o_dir), str(p)], tmp)
                sres = run_exe(sut, ["-o", str(s_dir), str(p)], tmp)
            except Exception as e:
                print(f"CRASH {name}: {e}")
                crash += 1
                continue
            errs = []
            if ores.returncode != sres.returncode:
                errs.append(f"rc: oracle={ores.returncode} sut={sres.returncode}")
            errs.extend(compare_dirs(o_dir, s_dir))
            if errs:
                print(f"DIFF {name}: " + "; ".join(errs))
                diff += 1
            else:
                ok += 1

    print(f"TOTAL ok={ok} diff={diff} crash={crash}")
    return 0 if (diff == 0 and crash == 0) else 1


if __name__ == "__main__":
    sys.exit(main())
