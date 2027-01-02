#!/usr/bin/env python3
"""The same tests of std on every system, and a file that says what ran where.

    python3 tests/conformance.py --comp=COMPILER [suite ...]      runs the suites and writes this system's result
    python3 tests/conformance.py --table                          only writes docs/STD_CONFORMANCE.md again

Results: tests/conformance/SYSTEM.json, one for each system. docs/STD_CONFORMANCE.md is made from all of them. A suite that was not
asked for keeps its old result, with the commit it belongs to. Exit code 0: nothing failed.
"""
import datetime
import json
import os
import platform
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DIR = os.path.join(ROOT, "tests", "conformance")
PAGE = os.path.join(ROOT, "docs", "STD_CONFORMANCE.md")
# name, what it covers, command
SUITES = [
    ("runtime-llvm", "std and its runtime, LLVM", ["tests/runtime_feat/run.py", "--backend=llvm"]),
    ("runtime-kiln", "std and its runtime, Kiln", ["tests/runtime_feat/run.py", "--backend=kiln"]),
    ("tls-client", "TLS for clients and databases", ["tests/tls/run.py"]),
    ("tls-server", "TLS for servers, HTTPS of std.web", ["tests/tls/server.py"]),
    ("docs", "the examples of the docs", ["tests/docs/run.py"]),
]


def system():
    name = {"win32": "windows", "darwin": "macos"}.get(sys.platform, sys.platform)
    machine = {"amd64": "x64", "x86_64": "x64", "aarch64": "arm64"}.get(platform.machine().lower(), platform.machine().lower())
    return "%s-%s" % (name, machine)


def version():
    if sys.platform == "win32":
        return "Windows build %d" % sys.getwindowsversion().build
    if sys.platform == "darwin":
        return "macOS " + platform.mac_ver()[0]
    try:
        return platform.freedesktop_os_release()["PRETTY_NAME"]
    except (OSError, AttributeError, KeyError):
        return platform.system()


def commit():
    def git(*a):
        return subprocess.run(["git", *a], cwd=ROOT, capture_output=True, text=True).stdout.strip()
    # the results themselves do not make a tree a changed one
    changed = [x for x in git("status", "--porcelain").splitlines() if "conformance" not in x and not x.endswith("STD_CONFORMANCE.md")]
    return (git("rev-parse", "--short=10", "HEAD") or "unknown") + (" with changes" if changed else "")


def run(suite, comp):
    name, _, command = suite
    r = subprocess.run([sys.executable, os.path.join(ROOT, command[0]), "--comp=" + comp, *command[1:]], cwd=ROOT, capture_output=True, text=True, errors="replace")
    out = r.stdout + r.stderr
    found = re.findall(r"^(PASS|FAIL|NOT RUN)\s+(.+)$", out, re.M)
    result = {"passed": sum(k == "PASS" for k, _ in found), "failed": [n.strip() for k, n in found if k == "FAIL"],
              "not run": [n.strip() for k, n in found if k == "NOT RUN"], "commit": commit(), "date": datetime.date.today().isoformat()}
    if r.returncode != 0 and not result["failed"]:
        result["failed"] = ["the suite itself: " + (out.strip().splitlines() or ["no output"])[-1][:200]]
    print("%-13s %d passed, %d failed, %d not run" % (name, result["passed"], len(result["failed"]), len(result["not run"])), flush=True)
    for n in result["failed"]:
        print("FAIL  " + n, flush=True)
    # what the suite says about each, for a system that one cannot look at again (a paid Mac)
    for part in re.split(r"^(?=(?:PASS|FAIL|NOT RUN)\s)", out, flags=re.M):
        if part.startswith("FAIL"):
            print("\n".join(part.splitlines()[:25]), flush=True)
    return name, result


def table():
    systems = []
    for f in sorted(os.listdir(DIR)) if os.path.isdir(DIR) else []:
        if f.endswith(".json"):
            with open(os.path.join(DIR, f), encoding="utf-8") as h:
                systems.append((f[:-5], json.load(h)))
    lines = ["# What was tested where", "", "Made by `python3 tests/conformance.py --comp=COMPILER` from the files in `tests/conformance`. Do not edit it by hand.",
             "A cell says passed / failed / not run. A system without a column has not been tested with this script.", "",
             "| Suite | " + " | ".join("%s (%s)" % (n, s["version"]) for n, s in systems) + " |", "| :--- |" + " :--- |" * len(systems)]
    for name, what, _ in SUITES:
        cells = []
        for _, s in systems:
            r = s["suites"].get(name)
            cells.append("%d / %d / %d, `%s`, %s" % (r["passed"], len(r["failed"]), len(r["not run"]), r["commit"], r["date"]) if r else "not run")
        lines.append("| %s: %s | " % (name, what) + " | ".join(cells) + " |")
    for n, s in systems:
        for title, key in (("failed", "failed"), ("not run", "not run")):
            rest = [(suite, r[key]) for suite, r in s["suites"].items() if r[key]]
            if rest:
                lines += ["", "## %s: %s" % (n, title), ""] + ["- **%s:** %s" % (suite, ", ".join(names)) for suite, names in rest]
    with open(PAGE, "w", encoding="utf-8", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


def main():
    comp = next((os.path.abspath(a[7:]) for a in sys.argv[1:] if a.startswith("--comp=")), "")
    wanted = [a for a in sys.argv[1:] if not a.startswith("--")]
    unknown = set(wanted) - {s[0] for s in SUITES}
    if unknown or not (comp or "--table" in sys.argv):
        sys.exit(__doc__ + "\nSuites: " + ", ".join(s[0] for s in SUITES))
    bad = False
    if comp:
        todo = [s for s in SUITES if not wanted or s[0] in wanted]
        path = os.path.join(DIR, system() + ".json")
        os.makedirs(DIR, exist_ok=True)
        all_results = {"suites": {}}
        if os.path.exists(path):
            with open(path, encoding="utf-8") as f:
                all_results = json.load(f)
        # one after the other: several suites look at times and memory
        done = dict(run(s, comp) for s in todo)
        all_results["version"] = version()
        all_results["suites"].update(done)
        all_results["suites"] = {s[0]: all_results["suites"][s[0]] for s in SUITES if s[0] in all_results["suites"]}
        with open(path, "w", encoding="utf-8", newline="\n") as f:
            json.dump(all_results, f, indent=1, ensure_ascii=False)
            f.write("\n")
        bad = any(r["failed"] for r in done.values())
    table()
    sys.exit(1 if bad else 0)


main()
