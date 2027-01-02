#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
"""Writes the third-party license notices that ship with Salivo.

THIRD_PARTY_NOTICES.txt                   repo root and SDK: LLVM, the Rust crates compiled into the tools
editors/vscode/THIRD_PARTY_NOTICES.txt    extension: the JavaScript packages bundled into dist/extension.js

Run after changing Cargo.lock or the extension's npm dependencies:  python scripts/gen_notices.py
"""
import glob
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RULE = "=" * 78

LLVM_EXCEPTION = """---- LLVM Exceptions to the Apache 2.0 License ----

As an exception, if, as a result of your compiling your source code, portions
of this Software are embedded into an Object form of such source code, you
may redistribute such embedded portions in such Object form without complying
with the conditions of Sections 4(a), 4(b) and 4(d) of the License.

In addition, if you combine or link compiled forms of this Software with
software that is licensed under the GPLv2 ("Combined Software") and if a
court of competent jurisdiction determines that the patent provision (Section
3), the indemnity provision (Section 9) or other Section of the License
conflicts with the conditions of the GPLv2, you may retroactively and
prospectively choose to deem waived or otherwise exclude such Section(s) of
the License, but only in their entirety and only with respect to the Combined
Software.
"""


EXTRA = [('SQLite (public domain)', 'SQLite 3.45.2 amalgamation (crates/salivo_backend/src/sqlite3.c, sqlite3.h), built into the sqlite runtime.\nSQLite is in the public domain. The author disclaims copyright; the source carries this blessing:\n\n   *   May you do good and not evil.\n   *   May you find forgiveness for yourself and forgive others.\n   *   May you share freely, never taking more than you give.'), ('stb single-file libraries (public domain / MIT)', 'stb_image.h and stb_truetype.h (crates/salivo_backend/src), by Sean Barrett and contributors.\nPublic domain or MIT, at your choice; the license block of each header is kept in the header itself.\nUsed by the desktop game runtime (PNG/JPEG/GIF decoding, TrueType fonts).'), ("musl libc (MIT, linked from the user's sysroot)", "musl libc, Copyright (c) 2005-2020 Rich Felker, et al., MIT license (https://musl.libc.org).\nNot part of this repository or the SDK. The Linux backend links the program statically against the musl objects of\nthe sysroot the user provides (SALIVO_SYSROOT or the host clang's). A binary built that way contains musl code, so\nwhoever redistributes it must keep the musl copyright and MIT notice.")]


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().strip()


def license_files(directory):
    names = []
    for pattern in ("LICENSE*", "LICENCE*", "COPYING*", "NOTICE*", "UNLICENSE*"):
        names += glob.glob(os.path.join(directory, pattern))
    return sorted(set(n for n in names if os.path.isfile(n)))


def section(title, body):
    return "%s\n%s\n%s\n\n%s\n\n" % (RULE, title, RULE, body)


def first_comment(name, start):
    """The comment of a vendored C file that begins with `start`, without its stars"""
    text = read(os.path.join(ROOT, "crates", "salivo_backend", "src", name))
    at = text.index(start)
    lines = text[at + 2:text.index("*/", at)].splitlines()
    return "\n".join(l.strip().lstrip("*").strip() for l in lines).strip()


def vendored():
    """The cryptography in C (scripts/vendor_crypto/gen.py)"""
    return [
        section(
            "HACL* (MIT), in programs that use salivo.std.cipher, kdf, keys, pem, digest",
            "https://github.com/hacl-star/hacl-star: crates/salivo_backend/src/salivo_hacl.inc\n\n"
            + first_comment("salivo_hacl.inc", "/* MIT License")),
        section(
            "Argon2 reference implementation (CC0 1.0), in programs that use salivo.std.kdf",
            "https://github.com/P-H-C/phc-winner-argon2: crates/salivo_backend/src/salivo_argon2.inc\n"
            "Copyright 2015 Daniel Dinu, Dmitry Khovratovich, Jean-Philippe Aumasson, and Samuel Neves. Used under CC0 1.0\n"
            "(public domain dedication), https://creativecommons.org/publicdomain/zero/1.0"),
        section(
            "BoringSSL, AES and GHASH (Apache License 2.0), in programs that use salivo.std.cipher",
            "https://github.com/google/boringssl: crates/salivo_backend/src/salivo_aesgcm.inc\n"
            "Copyright 2019 The BoringSSL Authors. Changed for Salivo: the two files are C here and have other names.\n"
            "The text of the Apache License 2.0 stands above, at LLVM."),
    ]


def rust_crates():
    meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked"], cwd=ROOT))
    members = set(meta["workspace_members"])
    return sorted((p for p in meta["packages"] if p["id"] not in members), key=lambda p: (p["name"], p["version"]))


def main():
    crates = rust_crates()
    apache = ""
    out = []
    out.append(
        "Salivo third-party notices\n\n"
        "Salivo is licensed under FSL-1.1-ALv2 (see LICENSE); std/ is Apache-2.0 (std/LICENSE). The Salivo SDK\n"
        "also contains the third-party software listed below, each under its own license.\n\n")

    # LLVM ----------------------------------------------------------------------------------
    for crate in crates:
        for f in license_files(os.path.dirname(crate["manifest_path"])):
            if os.path.basename(f).upper().startswith("LICENSE-APACHE") and not apache:
                apache = read(f)
    out.append(section(
        "LLVM (bin/LLVM-C.dll)",
        "The Salivo compiler generates code through the LLVM C library, shipped as LLVM-C.dll.\n"
        "LLVM is Copyright (c) the LLVM Project contributors, https://llvm.org, and is licensed under\n"
        "the Apache License v2.0 with LLVM Exceptions. The license text follows.\n\n"
        + apache + "\n\n" + LLVM_EXCEPTION))

    out += vendored()

    for title, body in EXTRA:
        out.append(section(title, body))

    # Rust crates ---------------------------------------------------------------------------
    lines = []
    for c in crates:
        lines.append("  %-34s %-12s %s" % (c["name"], c["version"], c["license"] or "see license files"))
    out.append(section(
        "Rust crates compiled into sf, spm, salivo-lsp, salivofmt, salivolint, salivodoc and salivoc",
        "Name, version and license of every crate:\n\n" + "\n".join(lines)))
    # Identical license texts are printed once, with the crates they apply to.
    groups = {}
    for c in crates:
        for f in license_files(os.path.dirname(c["manifest_path"])):
            groups.setdefault(read(f), []).append("%s %s" % (c["name"], c["version"]))
    for text, names in sorted(groups.items(), key=lambda kv: kv[1][0]):
        out.append("%s\nApplies to: %s\n%s\n\n%s\n\n" % ("-" * 78, ", ".join(names), "-" * 78, text))

    with open(os.path.join(ROOT, "THIRD_PARTY_NOTICES.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("".join(out))

    if not os.path.isdir(os.path.join(ROOT, 'editors', 'vscode', 'node_modules')):
        print('crates:', len(crates), '(extension notices skipped: no node_modules)')
        return

    # VS Code extension ---------------------------------------------------------------------
    ext = os.path.join(ROOT, "editors", "vscode")
    bundled = ["vscode-languageclient", "vscode-jsonrpc", "vscode-languageserver-protocol",
               "vscode-languageserver-types", "semver", "minimatch", "brace-expansion", "balanced-match"]
    parts = ["Salivo for Visual Studio Code: third-party notices\n\n"
             "The extension bundles the following packages into dist/extension.js, each under its own license.\n\n"]
    for name in bundled:
        d = os.path.join(ext, "node_modules", name)
        pkg = json.loads(read(os.path.join(d, "package.json")))
        files = license_files(d)
        body = "\n\n".join("[%s]\n%s" % (os.path.basename(f), read(f)) for f in files) or "(no license file in the package)"
        parts.append("%s\n%s %s (%s)\n%s\n\n%s\n\n" % ("-" * 78, name, pkg["version"], pkg.get("license", "see below"), "", body))
    with open(os.path.join(ext, "THIRD_PARTY_NOTICES.txt"), "w", encoding="utf-8", newline="\n") as f:
        f.write("".join(parts))

    print("crates:", len(crates), "| apache text:", "yes" if apache else "MISSING")
    if not apache:
        sys.exit("no LICENSE-APACHE found in the cargo registry")


if __name__ == "__main__":
    main()
