#!/usr/bin/env python3
"""Gate of `spm audit --caps`: builds small packages and compares the report, on Windows, Linux and macOS alike.

usage: run.py SPM   (environment: SALIVO_SF_BIN, SALIVO_STAGE3_COMPILER, SALIVO_STAGE3_DIR, SALIVO_STD_PATH as for sf)

What it holds down: a capability is shown with the way to it, a pure package has none (the C library's inside does not
count: malloc of a static glibc reads an environment variable), two packages may have a private function of the same
name, a function value that is
the name of a function counts for the package that names it, a computed address and a write by address are "unknown", and a capability gained after --accept-caps fails the audit."""
import pathlib, subprocess, sys, tempfile

LIB = {
    "pure": ({}, "pub func add(a: int, b: int) -> int { return a + b; }\n"
                 "pub func shout(s: string) -> string { return $\"{s:upper}!\"; }\n"),
    "netdep": ({}, "><salivo.std.net::{connect};\n><salivo.std.csv::{csvRead};\n"
                   "func dial() -> int { let r = connect(1); return 1; }\n"
                   "pub func runNet() -> int { let c = csvRead(\"x.csv\", \",\"); return dial(); }\n"),
    "dupa": ({}, "func helper() -> int { return 1; }\npub func runA() -> int { return helper(); }\n"),
    "dupb": ({}, "><salivo.std.process::{system};\nfunc helper() -> int { return system(\"exit 2\"); }\n"
                 "pub func runB() -> int { return helper(); }\n"),
    "calls": ({}, "><salivo.std.iter::{mapInts};\n><salivo.std.collections::{vecNew, push, get};\n"
                  "pub func apply(f: int, x: int) -> int { let v = push<int>(vecNew<int>(), x); return get<int>(mapInts(v, f), 0); }\n"),
    "forge": ({}, "><salivo.std.iter::{mapInts};\n><salivo.std.collections::{vecNew, push, get};\n"
                  "func pass(f: int, x: int) -> int { let v = push<int>(vecNew<int>(), x); return get<int>(mapInts(v, f), 0); }\n"
                  "pub func jump(x: int) -> int { if (x < 100) { return x; } let at = x * 2; return pass(at, x); }\n"),
    "poke": ({}, "><salivo.std.mem::{writeval};\npub func put7(p: int) -> int { if (p != 0) { writeval<int>(p, 0, 7); } return p; }\n"),
    "app": (["pure", "netdep", "dupa", "dupb", "calls", "forge", "poke"],
            "><salivo.std.core::{outln};\n><pure::{add, shout};\n><netdep::{runNet};\n><dupa::{runA};\n><dupb::{runB};\n"
            "><calls::{apply};\n><forge::{jump};\n><poke::{put7};\nfunc helper(x: int) -> int { return x * 2; }\npub func main() -> int {\n"
            "    outln($\"{add(1, 2)} {shout(\"a\")} {runNet()} {runA()} {runB()} {apply(helper, 4)} {jump(1)} {put7(0)}\");\n    return 0;\n}\n"),
}
WANT = {
    "pure": {},
    "netdep": {"fs": "runNet -> csvRead -> readStr", "net": "dial -> connect"},
    "dupa": {},
    "dupb": {"process": "helper -> system"},
    "calls": {},
    "forge": {"unknown": "jump (calls a computed address)"},
    "poke": {"unknown": "put7 (writes memory by address)"},
}


def report(text):
    """{package: {capability: chain}} of the printed report"""
    out, at = {}, None
    for line in text.splitlines():
        if line.startswith("    ") and at is not None:
            cap, chain = line.strip().split(": ", 1)
            out[at][cap] = chain
        elif line.startswith("  ") and " v0.1.0:" in line:
            at = line.split()[0]
            out[at] = {}
    return out


def main():
    spm = str(pathlib.Path(sys.argv[1]).resolve())
    bad = []
    with tempfile.TemporaryDirectory(prefix="cap_audit_") as tmp:
        root = pathlib.Path(tmp)
        for name, (deps, src) in LIB.items():
            d = root / name
            (d / "src").mkdir(parents=True)
            toml = f'[package]\nname = "{name}"\nversion = "0.1.0"\n\n[dependencies]\n'
            toml += "".join(f'{x} = {{ path = "../{x}" }}\n' for x in deps)
            (d / "salivo.toml").write_text(toml)
            (d / "src" / ("main.sal" if name == "app" else "lib.sal")).write_text(f"module {name};\n{src}")

        def audit(*flags):
            r = subprocess.run([spm, "audit", *flags], cwd=root / "app", capture_output=True, text=True, encoding="utf-8")
            return r.returncode, r.stdout + r.stderr

        rc, text = audit("--caps")
        got = report(text)
        for name, want in WANT.items():
            if got.get(name) != want:
                bad.append(f"{name}: got {got.get(name)}, want {want}")
        if set(got.get("app", {})) != {"fs", "net", "process", "unknown"}:
            bad.append(f"app: got {got.get('app')}")
        if rc != 0:
            bad.append(f"first audit: exit code {rc}")
        rc, accepted = audit("--accept-caps")
        rc2, again = audit("--caps")
        if rc != 0 or rc2 != 0:
            bad.append(f"accept: exit codes {rc} {rc2}\n{accepted}{again}")
        lib = root / "pure" / "src" / "lib.sal"
        lib.write_text(lib.read_text().replace("return a + b;", 'let h = env("HOME", ""); return a + b;'))
        rc, gained = audit("--caps")
        if rc == 0 or "env" not in report(gained).get("pure", {}):
            bad.append(f"a gained capability was not caught: exit code {rc}\n{gained}")
        if bad:
            print(text)
    for b in bad:
        print("FAIL", b)
    print(f"cap_audit: {'FAIL' if bad else 'PASS'}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
