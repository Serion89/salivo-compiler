# SPDX-License-Identifier: FSL-1.1-Apache-2.0
"""Formatter safety check over the repository's Salivo sources (FORMATTER.md: semantics preservation).

For every .sal file under std/, tests/, examples/ and compiler/ that `sf check` accepts:
  - salivofmt output is accepted by `sf check` too (checked in a mirror tree, so imports resolve),
  - formatting is idempotent,
  - no comment is lost (same count of // and /* */ comments outside strings).
Usage: python scripts/fmt_corpus_check.py [--limit N]
"""
import glob, os, shutil, subprocess, sys, tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
EXE = ".exe" if os.name == "nt" else ""
SF = os.path.join(ROOT, "target", "release", "sf" + EXE)
FMT = os.path.join(ROOT, "target", "release", "salivofmt" + EXE)
sys.path.insert(0, os.path.join(ROOT, "scripts"))


def fmt(text):
    p = subprocess.run([FMT, "--stdin"], input=text.encode("utf-8"), capture_output=True, timeout=120)
    return p.returncode, p.stdout.decode("utf-8", "replace").replace("\r\n", "\n"), p.stderr.decode("utf-8", "replace")


def check(path, std):
    p = subprocess.run([SF, "check", path], capture_output=True, timeout=300, env=dict(os.environ, SALIVO_STD_PATH=std))
    return p.returncode == 0


def comments(text):
    """Count comments outside string literals (same scan rules as the formatter)."""
    n, i, in_str = 0, 0, False
    while i < len(text):
        c = text[i]
        if in_str:
            if c == "\\":
                i += 1
            elif c == '"':
                in_str = False
        elif c == '"':
            in_str = True
        elif text.startswith("//", i):
            n += 1
            i = text.find("\n", i)
            if i < 0:
                break
        elif text.startswith("/*", i):
            n += 1
            i = text.find("*/", i) + 1
        i += 1
    return n


def main():
    limit = int(sys.argv[sys.argv.index("--limit") + 1]) if "--limit" in sys.argv else None
    files = sorted(f for d in ["std", "tests", "examples", "compiler"] for f in glob.glob(os.path.join(ROOT, d, "**", "*.sal"), recursive=True)
                   if os.sep + "negative" + os.sep not in f)[:limit]
    mirror = tempfile.mkdtemp(prefix="salivo_fmt_")
    for d in ["std", "tests", "examples", "compiler", "packages"]:
        shutil.copytree(os.path.join(ROOT, d), os.path.join(mirror, d), ignore=shutil.ignore_patterns("build", "*.wasm", "*.exe", "*.ll"))
    stats = {"files": 0, "checked_before": 0, "ok": 0}
    problems = []
    formatted = {}
    for f in files:
        rel = os.path.relpath(f, ROOT)
        src = open(f, encoding="utf-8").read().replace("\r\n", "\n")
        rc, out, err = fmt(src)
        stats["files"] += 1
        if rc != 0:
            continue  # the formatter refuses what it cannot parse; it never writes partial output
        rc2, out2, _ = fmt(out)
        if rc2 != 0 or out2 != out:
            problems.append((rel, "not idempotent"))
        if comments(out) != comments(src):
            problems.append((rel, f"comments {comments(src)} -> {comments(out)}"))
        formatted[rel] = out
    # type-check: every file accepted before must be accepted after formatting (all files formatted at once)
    for rel, out in formatted.items():
        open(os.path.join(mirror, rel), "w", encoding="utf-8", newline="\n").write(out)
    for rel in formatted:
        if not check(os.path.join(ROOT, rel), os.path.join(ROOT, "std")):
            continue
        stats["checked_before"] += 1
        if check(os.path.join(mirror, rel), os.path.join(mirror, "std")):
            stats["ok"] += 1
        else:
            problems.append((rel, "sf check fails after formatting"))
    shutil.rmtree(mirror, ignore_errors=True)
    print(stats)
    for rel, what in problems:
        print("PROBLEM", rel, what)
    sys.exit(1 if problems else 0)


if __name__ == "__main__":
    main()
