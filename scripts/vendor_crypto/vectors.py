# SPDX-License-Identifier: FSL-1.1-ALv2
"""Writes tests/runtime_feat/vectors/wycheproof.txt: the official test vectors of Project Wycheproof in one line each.

    python3 scripts/vendor_crypto/vectors.py WYCHEPROOF

WYCHEPROOF is a clone of https://github.com/C2SP/wycheproof at the commit below. Every vector of the files named here is
written, none is left out. Columns: kind, result (valid, acceptable or invalid), number, then the fields in hex ("-": empty).
"""
import json
import os
import subprocess
import sys

COMMIT = "cb2308fa39a7451e03405ef4796d62dc9924d82d"
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))


def main():
    src = os.path.join(sys.argv[1], "testvectors_v1")
    head = subprocess.run(["git", "-C", sys.argv[1], "rev-parse", "HEAD"], capture_output=True, text=True, check=True).stdout.strip()
    assert head == COMMIT, "expected commit " + COMMIT + ", found " + head
    lines = ["# Project Wycheproof, commit " + COMMIT + ", Apache License 2.0. Made by scripts/vendor_crypto/vectors.py"]

    def put(name, kind, fields):
        with open(os.path.join(src, name + "_test.json"), encoding="utf-8") as f:
            data = json.load(f)
        count = 0
        for g in data["testGroups"]:
            for t in g["tests"]:
                row = [str(x) or "-" for x in fields(g, t)]
                lines.append(" ".join([kind, t["result"], str(t["tcId"])] + row))
                count += 1
        assert count == data["numberOfTests"], name

    aead = lambda g, t: (t["key"], t["iv"], t["aad"], t["msg"], t["ct"] + t["tag"])
    put("aes_gcm", "aesgcm", aead)
    put("chacha20_poly1305", "chacha", aead)
    put("x25519", "x25519", lambda g, t: (t["private"], t["public"], t["shared"]))
    put("ed25519", "ed25519", lambda g, t: (g["publicKey"]["pk"], t["msg"], t["sig"]))
    put("ecdsa_secp256r1_sha256", "ecdsa-der", lambda g, t: (g["publicKey"]["uncompressed"], t["msg"], t["sig"]))
    put("ecdsa_secp256r1_sha256_p1363", "ecdsa-raw", lambda g, t: (g["publicKey"]["uncompressed"], t["msg"], t["sig"]))
    for h in ("256", "384", "512"):
        put("hkdf_sha" + h, "hkdf" + h, lambda g, t: (t["ikm"], t["salt"], t["info"], t["size"], t["okm"]))
        put("pbkdf2_hmacsha" + h, "pbkdf" + h, lambda g, t: (t["password"], t["salt"], t["iterationCount"], t["dkLen"], t["dk"]))
    out = os.path.join(ROOT, "tests", "runtime_feat", "vectors")
    os.makedirs(out, exist_ok=True)
    with open(os.path.join(out, "wycheproof.txt"), "w", encoding="ascii", newline="\n") as f:
        f.write("\n".join(lines) + "\n")
    print(len(lines) - 1, "vectors")


main()
