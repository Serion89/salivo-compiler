# SPDX-License-Identifier: FSL-1.1-ALv2
"""Fix-up tool for DR.1: insert `mut ` on plain `let` declarations flagged as reassigned.

Also fixes `p.x = v` through a plain `let p` (field write; the declaration gets `mut`).

Usage:
    python scripts/add_let_mut.py [--sf PATH] [--dry-run] <path> [<path> ...]
    python scripts/add_let_mut.py --from-lines <file_colon_line.txt>

Checks each target `.sal` file with `sf check` iteratively until no immutable
`let` diagnostics remain. Never modifies `global let` or `const`, and skips lines
that already have `mut`.
"""
import argparse
import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DEFAULT_SF = os.path.join(ROOT, "target", "release", "sf.exe" if os.name == "nt" else "sf")

DIAG_RE = re.compile(
    r"Line\s+(\d+),\s+Col\s+\d+:\s+'([^']+)'\s+is reassigned here but declared immutable:\s+declare it 'let mut [^']+'\s+\(declared on line\s+(\d+)\)"
)
# `p.x = v` through a plain `let p` (A14): same fix, the declaration gets `mut`
DIAG_FIELD_RE = re.compile(
    r"Line\s+(\d+),\s+Col\s+\d+:\s+a field of '([^']+)' is assigned here but '[^']+' is declared immutable:\s+declare it 'let mut [^']+'\s+\(declared on line\s+(\d+)\)"
)
FILE_LINE_RE = re.compile(r"^(.+?):(\d+)(?::\s*'?([A-Za-z_][A-Za-z0-9_]*)'?)?$")

STD_PRIORITY = [
    "prelude.sal",
    "core.sal",
    "option.sal",
    "result.sal",
    "mem.sal",
    "strings.sal",
    "collections.sal",
    "io.sal",
    "fs.sal",
    "math.sal",
    "time.sal",
    "crypto.sal",
    "encoding.sal",
    "hash.sal",
    "net.sal",
    "text.sal",
    "sync.sal",
    "thread.sal",
    "task.sal",
]


def insert_mut_on_line(line: str, var_name: str | None = None) -> tuple[str, bool]:
    if re.search(r"\bglobal\s+let\b", line) or re.match(r"^\s*(?:pub\s+)?const\b", line):
        return line, False
    name_pat = re.escape(var_name) + r"\b" if var_name else r"[A-Za-z_][A-Za-z0-9_]*\b"
    pat = re.compile(r"(^|[(\s;])(let)(\s+)(?!mut\b)(" + name_pat + r")")
    m = pat.search(line)
    if not m:
        return line, False
    new_line = line[:m.start(2)] + "let mut" + m.group(3) + m.group(4) + line[m.end(4):]
    return new_line, new_line != line


def patch_file_lines(path: str, edits: list[tuple[int, str | None]], dry_run: bool = False) -> int:
    with open(path, "r", encoding="utf-8") as f:
        lines = f.readlines()
    changed = 0
    seen = set()
    for line_no, var_name in edits:
        idx = line_no - 1
        if idx < 0 or idx >= len(lines) or (idx, var_name) in seen:
            continue
        seen.add((idx, var_name))
        updated, did = insert_mut_on_line(lines[idx], var_name)
        if did:
            lines[idx] = updated
            changed += 1
    if changed and not dry_run:
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            f.writelines(lines)
    return changed


def iter_sal_files(paths: list[str]) -> list[str]:
    files: list[str] = []
    for p in paths:
        full = p if os.path.isabs(p) else os.path.join(ROOT, p)
        if not os.path.exists(full):
            continue
        if os.path.isfile(full):
            if full.endswith(".sal"):
                files.append(full)
        else:
            for dirpath, dirnames, filenames in os.walk(full):
                dirnames.sort()
                for fn in sorted(filenames):
                    if fn.endswith(".sal"):
                        files.append(os.path.join(dirpath, fn))

    def sort_key(fp: str) -> tuple[int, str]:
        rel = os.path.relpath(fp, ROOT).replace("\\", "/")
        if rel.startswith("std/") and rel.count("/") == 1:
            bn = os.path.basename(rel)
            if bn in STD_PRIORITY:
                return (STD_PRIORITY.index(bn), rel)
            return (len(STD_PRIORITY), rel)
        return (len(STD_PRIORITY) + 1, rel)

    return sorted(files, key=sort_key)


def run_sf_check(sf: str, path: str, env: dict[str, str]) -> list[tuple[int, str, int]]:
    r = subprocess.run([sf, "check", path], cwd=ROOT, env=env, capture_output=True, text=True)
    text = (r.stdout or "") + "\n" + (r.stderr or "")
    hits: list[tuple[int, str, int]] = []
    for rx in (DIAG_RE, DIAG_FIELD_RE):
        for m in rx.finditer(text):
            hits.append((int(m.group(3)), m.group(2), int(m.group(1))))
    return hits


def check_prelude_or_core(sf: str, fp: str, env: dict[str, str]) -> list[tuple[int, str]]:
    """std/prelude.sal and std/core.sal are auto-prepended by sf; probe via an empty main."""
    prelude_path = os.path.join(ROOT, "std", "prelude.sal")
    with open(prelude_path, "r", encoding="utf-8") as f:
        prelude_lines = f.read().splitlines()
    # commands.rs appends "\n\n" to prelude (1 blank line if prelude didn't end with \n, 2 if it did)
    with open(prelude_path, "r", encoding="utf-8") as f:
        ends_nl = f.read().endswith("\n")
    prelude_span = len(prelude_lines) + (2 if ends_nl else 1)

    with tempfile.NamedTemporaryFile("w", suffix=".sal", delete=False, encoding="utf-8") as tf:
        tf.write("module main;\nfunc main() -> int { return 0; }\n")
        tmp = tf.name
    try:
        raw_hits = run_sf_check(sf, tmp, env)
    finally:
        if os.path.exists(tmp):
            os.remove(tmp)

    rel = os.path.relpath(fp, ROOT).replace("\\", "/")
    if rel == "std/prelude.sal":
        return [(dl, name) for dl, name, _ in raw_hits if dl <= len(prelude_lines)]
    return [(dl - prelude_span, name) for dl, name, _ in raw_hits if dl > prelude_span]


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--sf", default=DEFAULT_SF)
    ap.add_argument("--dry-run", action="store_true")
    ap.add_argument("--from-lines", default="")
    ap.add_argument("paths", nargs="*")
    args = ap.parse_args()

    if args.from_lines:
        by_file: dict[str, list[tuple[int, str | None]]] = {}
        with open(args.from_lines, "r", encoding="utf-8") as f:
            for raw in f:
                raw = raw.strip()
                m = FILE_LINE_RE.match(raw)
                if m:
                    fp = m.group(1) if os.path.isabs(m.group(1)) else os.path.join(ROOT, m.group(1))
                    by_file.setdefault(fp, []).append((int(m.group(2)), m.group(3)))
        total = 0
        for fp, edits in sorted(by_file.items()):
            n = patch_file_lines(fp, edits, args.dry_run)
            total += n
            if n:
                print(f"{os.path.relpath(fp, ROOT)}: +{n} mut")
        print(f"Total insertions: {total}")
        return 0

    env = dict(os.environ)
    env["SALIVO_STD_DIR"] = os.path.join(ROOT, "std")
    env["SALIVO_STD_PATH"] = os.path.join(ROOT, "std")
    env["SALIVO_STAGE3_DIR"] = os.path.join(ROOT, "compiler", "stage3")
    files = iter_sal_files(args.paths)
    totals: dict[str, int] = {}

    for _round in range(20):
        round_changes = 0
        for fp in files:
            rel = os.path.relpath(fp, ROOT).replace("\\", "/")
            if rel.startswith("std/runtime/"):
                # runtime modules use extern/threadlocal and cannot be sf-checked as user programs
                continue
            while True:
                if rel in ("std/prelude.sal", "std/core.sal"):
                    hits = check_prelude_or_core(args.sf, fp, env)
                else:
                    hits = [(dl, name) for dl, name, _ in run_sf_check(args.sf, fp, env)]
                if not hits:
                    break
                n = patch_file_lines(fp, hits, args.dry_run)
                if n == 0:
                    break
                round_changes += n
                totals[rel] = totals.get(rel, 0) + n
                if args.dry_run:
                    break
        if round_changes == 0 or args.dry_run:
            break

    remaining = 0
    for fp in files:
        rel = os.path.relpath(fp, ROOT).replace("\\", "/")
        if rel.startswith("std/runtime/"):
            continue
        if rel in ("std/prelude.sal", "std/core.sal"):
            hits = check_prelude_or_core(args.sf, fp, env)
        else:
            hits = [(dl, name) for dl, name, _ in run_sf_check(args.sf, fp, env)]
        if hits:
            remaining += len(hits)
            print(f"REMAINING {rel}: {hits}", file=sys.stderr)

    for rel in sorted(totals):
        print(f"{rel}: +{totals[rel]} mut")
    print(f"Total insertions: {sum(totals.values())}, remaining hits: {remaining}")
    return 1 if remaining else 0


if __name__ == "__main__":
    sys.exit(main())
