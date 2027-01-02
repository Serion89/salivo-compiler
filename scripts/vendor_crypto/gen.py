# SPDX-License-Identifier: FSL-1.1-ALv2
"""Writes the vendored cryptography of the C runtime from the sources of its authors, each at a fixed commit.

    python scripts/vendor_crypto/gen.py HACL_CHECKOUT ARGON2_CHECKOUT BORINGSSL_CHECKOUT

crates/salivo_backend/src/salivo_hacl.inc     HACL* (https://github.com/hacl-star/hacl-star): formally verified C, MIT license
crates/salivo_backend/src/salivo_argon2.inc   the reference implementation of Argon2 (https://github.com/P-H-C/phc-winner-argon2), CC0
crates/salivo_backend/src/salivo_aesgcm.inc   AES and GHASH without tables from BoringSSL (https://github.com/google/boringssl), Apache-2.0

The files are joined and only names change: each `#include "..."` is replaced by the file it names, once, and
the public names get the prefix salivo_, so that they cannot meet another copy of the same library in a program.
A function that is `static` in one file gets the name of its file in front, because two files use the same name.
"""
import os
import re
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
OUT = os.path.join(ROOT, "crates", "salivo_backend", "src")
HACL = "f557259007db9933442dde10aa995c1b00bd3446"
ARGON2 = "f57e61e19229e23c4445b85494dbf7c07de721cb"
BORINGSSL = "698c3e8957d90731def1633e5ffe3445385e04d4"
INC = re.compile(r'^[ \t]*#[ \t]*include[ \t]+"([^"]+)"[^\n]*$', re.M)


def head(repo, want):
    got = subprocess.run(["git", "-C", repo, "rev-parse", "HEAD"], capture_output=True, text=True).stdout.strip()
    if got != want:
        sys.exit(f"{repo} is at {got}, expected {want}")


def join(files, dirs, skip, notice):
    """The text of files, with every project include put in at its first use."""
    done = set()

    def body(path, license_text):
        done.add(os.path.realpath(path))
        with open(path, encoding="utf-8") as f:
            s = f.read()
        # the license stands once at the top
        s = s.replace(license_text, "") if license_text else s

        s = s.replace("#include <argon2.h>", '#include "argon2.h"')
        if path in files and len(files) > 3:
            # functions of one file only: two files may use the same name
            own = set(re.findall(r"^static [^;{(]*?\b(\w+)\s*\(", s, re.M))
            tag = os.path.basename(path)[:-2].replace("Hacl_", "").lower()
            s = re.sub(r"\b(" + "|".join(sorted(own, key=len, reverse=True)) + r")\b(?=\s*\()", rf"{tag}_\1", s) if own else s

        def put(m):
            name = m.group(1)
            if name in skip:
                return ""
            for d in [os.path.dirname(path)] + dirs:
                p = os.path.join(d, name)
                if os.path.exists(p):
                    return "" if os.path.realpath(p) in done else body(p, license_text)
            sys.exit(f"{path}: {name} not found")

        return INC.sub(put, s).strip("\n") + "\n"

    out = []
    for f in files:
        if os.path.realpath(f) not in done:
            out.append(f"/* ---- {os.path.basename(f)} ---- */\n" + body(f, notice))
    return re.sub(r"\n{3,}", "\n\n", "\n".join(out))


def hacl(repo):
    head(repo, HACL)
    g = os.path.join(repo, "dist", "gcc-compatible")
    k = os.path.join(repo, "dist", "karamel")
    with open(os.path.join(g, "Hacl_Chacha20.c"), encoding="utf-8") as f:
        lic = re.match(r"/\* MIT License.*?\*/\n", f.read(), re.S).group(0)
    names = ["Hacl_Hash_SHA2", "Hacl_Chacha20", "Hacl_MAC_Poly1305", "Hacl_AEAD_Chacha20Poly1305", "Hacl_Curve25519_51", "Hacl_Ed25519", "Hacl_P256"]
    s = join([os.path.join(g, n + ".c") for n in names], [g, os.path.join(k, "include"), os.path.join(k, "krmllib", "dist", "minimal")],
             {"config.h", "fstar_uint128_msvc.h", "FStar_UInt128_Verified.h", "fstar_uint128_struct_endianness.h"}, lic)
    # every compiler this is built with is clang for a 64-bit system, which has __int128: the other choices are left out
    s = s.replace("#define KRML_TYPES_H\n", "#define KRML_TYPES_H\n\n#ifndef __SIZEOF_INT128__\n#error \"this copy of HACL* needs a compiler with __int128\"\n#endif\n", 1)
    s = re.sub(r"\bHacl_", "salivo_hacl_", s)
    top = (f"/* HACL*, a library of formally verified cryptography in C. Written by scripts/vendor_crypto/gen.py from\n"
           f"   https://github.com/hacl-star/hacl-star at {HACL}: do not edit. */\n")
    return top + lic + "\n" + s


def argon2(repo):
    head(repo, ARGON2)
    src = os.path.join(repo, "src")
    files = [os.path.join(src, "blake2", "blake2b.c"), os.path.join(src, "core.c"), os.path.join(src, "ref.c")]
    s = join(files, [os.path.join(repo, "include"), src, os.path.join(src, "blake2")], {"thread.h", "encoding.h"}, "")
    with open(os.path.join(src, "argon2.c"), encoding="utf-8") as f:  # of this file only the function that runs the algorithm
        s += "\n/* ---- argon2.c ---- */\n" + re.search(r"^int argon2_ctx\(.*?^}\n", f.read(), re.S | re.M).group(0)
    s = re.sub(r"\b(argon2|blake2b|blake2)(_\w+|\b)(?=\s*\()", r"salivo_\1\2", s)
    for n in ("fill_segment", "fill_memory_blocks", "validate_inputs", "initial_hash", "fill_first_blocks", "initialize", "finalize",
              "index_alpha", "init_block_value", "copy_block", "xor_block", "secure_wipe_memory", "clear_internal_memory", "allocate_memory", "free_memory",
              "load32", "load64", "load48", "store32", "store64", "store48", "rotr32", "rotr64", "fBlaMka"):
        s = re.sub(rf"\b{n}\b(?=\s*\()", "salivo_argon2_" + n, s)
    s = s.replace("#define _DEFAULT_SOURCE\n", "")
    s = s.replace("extern int FLAG_clear_internal_memory;", "static int FLAG_clear_internal_memory;").replace("\nint FLAG_clear_internal_memory", "\nstatic int FLAG_clear_internal_memory")
    # a program must not export it: lld-link would give every executable an export table with its own file name in it
    s = s.replace("#define ARGON2_PUBLIC __declspec(dllexport)", "#define ARGON2_PUBLIC")
    top = (f"/* Argon2 (RFC 9106), the reference implementation. Written by scripts/vendor_crypto/gen.py from\n"
           f"   https://github.com/P-H-C/phc-winner-argon2 at {ARGON2}: do not edit.\n"
           f"   Used here under CC0 1.0 (public domain dedication); also available under the Apache License 2.0. */\n"
           f"#ifndef ARGON2_NO_THREADS\n#define ARGON2_NO_THREADS\n#endif\n")
    return top + s


BORING_HELPERS = """
/* what the two files take from BoringSSL's own headers */
#define OPENSSL_64_BIT
#define BORINGSSL_HAS_UINT128
#define AES_MAXNR 14
typedef struct { uint32_t rd_key[60]; unsigned rounds; } SalivoAesKey;
typedef struct { uint64_t hi, lo; } SalivoU128;
static uint32_t salivo_boring_load_u32_be(const void* p) { const uint8_t* b = p; return ((uint32_t)b[0] << 24) | ((uint32_t)b[1] << 16) | ((uint32_t)b[2] << 8) | b[3]; }
static void salivo_boring_store_u32_be(void* p, uint32_t v) { uint8_t* b = p; b[0] = (uint8_t)(v >> 24); b[1] = (uint8_t)(v >> 16); b[2] = (uint8_t)(v >> 8); b[3] = (uint8_t)v; }
static uint64_t salivo_boring_load_u64_be(const void* p) { return ((uint64_t)salivo_boring_load_u32_be(p) << 32) | salivo_boring_load_u32_be((const uint8_t*)p + 4); }
static void salivo_boring_store_u64_be(void* p, uint64_t v) { salivo_boring_store_u32_be(p, (uint32_t)(v >> 32)); salivo_boring_store_u32_be((uint8_t*)p + 4, (uint32_t)v); }
"""


def boring(repo):
    head(repo, BORINGSSL)
    d = os.path.join(repo, "crypto", "fipsmodule", "aes")
    out = []
    for name in ("aes_nohw.cc.inc", "gcm_nohw.cc.inc"):
        with open(os.path.join(d, name), encoding="utf-8") as f:
            s = f.read()
        s = re.sub(r"^#include [^\n]*\n", "", s, flags=re.M).replace("using namespace bssl;\n", "")
        # C in place of C++, and every function local to this file
        s = re.sub(r"^(int|void) bssl::", r"static \1 ", s, flags=re.M)
        s = re.sub(r"\bCRYPTO_(load|store)_", r"salivo_boring_\1_", s)
        s = s.replace("AES_KEY", "SalivoAesKey").replace("u128", "SalivoU128").replace("uint128_t", "unsigned __int128").replace("alignas", "_Alignas")
        s = s.replace("static_assert", "_Static_assert")
        out.append(f"/* ---- {name} ---- */\n" + re.sub(r"\n{3,}", "\n\n", s).strip("\n") + "\n")
    top = (f"/* AES and GHASH in constant time, without tables. Written by scripts/vendor_crypto/gen.py from\n"
           f"   https://github.com/google/boringssl at {BORINGSSL}: do not edit. Changed for C: see boring() there. */\n"
           f"#include <assert.h>\n#include <string.h>\n")
    tail = "\n#undef OPENSSL_64_BIT\n#undef BORINGSSL_HAS_UINT128\n#undef AES_MAXNR\n"
    return top + BORING_HELPERS + "\n" + "\n".join(out) + tail


if __name__ == "__main__":
    for name, text in (("salivo_hacl.inc", hacl(sys.argv[1])), ("salivo_argon2.inc", argon2(sys.argv[2])),
                       ("salivo_aesgcm.inc", boring(sys.argv[3]))):
        with open(os.path.join(OUT, name), "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        print(name, len(text))
