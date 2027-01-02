#!/usr/bin/env python3
# SPDX-License-Identifier: FSL-1.1-ALv2
"""salivo.std.cipher, kdf, keys and pem against OpenSSL (through the Python package `cryptography`) on random input.

    python3 scripts/crypto_interop.py --salivoc PATH [--backend llvm|kiln] [--rounds 200] [--seed N]

Every round makes random keys and messages, lets OpenSSL compute the answers, and compares them with those of a Salivo program
(tests/runtime_feat/crypto_interop.sal). A third of the input to open and to verify is changed in one bit. Exits 1 on a difference.
"""
import argparse
import hashlib
import hmac
import os
import random
import subprocess
import sys
import tempfile

from cryptography.hazmat.primitives import hashes, serialization as ser
from cryptography.hazmat.primitives.asymmetric import ec, ed25519, x25519
from cryptography.hazmat.primitives.ciphers.aead import AESGCM, ChaCha20Poly1305
from cryptography.hazmat.primitives.kdf.argon2 import Argon2id
from cryptography.hazmat.primitives.kdf.hkdf import HKDF

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
HASH = {"256": hashes.SHA256(), "384": hashes.SHA384(), "512": hashes.SHA512()}
RAW = (ser.Encoding.Raw, ser.PublicFormat.Raw)


def commands(rounds):
    """(line, expected answer)"""
    rb = random.randbytes
    out = []
    add = lambda want, name, *f: out.append((" ".join([name] + [(x.hex() or "-") if isinstance(x, bytes) else str(x) for x in f]), want))

    def flip(b):
        b = bytearray(b)
        b[random.randrange(len(b))] ^= 1 << random.randrange(8)
        return bytes(b)

    for i in range(rounds):
        msg, aad, nonce = rb(random.choice([0, 1, 15, 16, 17, 63, 64, 65, 255, random.randrange(3000)])), rb(random.choice([0, 1, 16, 77])), rb(12)
        for name, cls, size in (("aes", AESGCM, random.choice([16, 24, 32])), ("chacha", ChaCha20Poly1305, 32)):
            key = rb(size)
            ct = cls(key).encrypt(nonce, msg, aad)
            add(ct.hex(), name + "-seal", key, nonce, aad, msg)
            bad = i % 3 == 0
            add("no" if bad else msg.hex(), name + "-open", key, nonce, aad, flip(ct) if bad else ct)
        add(hashlib.sha256(msg).hexdigest(), "sha256", msg)
        add(hashlib.sha512(msg).hexdigest(), "sha512", msg)
        for h, alg in HASH.items():
            key, salt, size = rb(random.randrange(1, 200)), rb(random.randrange(0, 90)), random.randrange(1, 300)
            add(hmac.new(key, msg, "sha" + h).hexdigest(), "hmac", h, key, msg)
            add(HKDF(alg, size, salt, aad).derive(key).hex(), "hkdf", h, key, salt, aad, size)
            n = random.randrange(1, 20)
            add(hashlib.pbkdf2_hmac("sha" + h, key, salt, n, size).hex(), "pbkdf2", h, key, salt, n, size)
        if i % 4 == 0:
            lanes, passes, size, salt = random.randrange(1, 5), random.randrange(1, 4), random.randrange(4, 100), rb(random.randrange(8, 40))
            mem = random.randrange(8 * lanes, 200)
            add(Argon2id(salt=salt, length=size, iterations=passes, lanes=lanes, memory_cost=mem).derive(key).hex(), "argon2", key, salt, mem, passes, lanes, size)
        a, b = rb(32), rb(32)
        xa, xb = x25519.X25519PrivateKey.from_private_bytes(a), x25519.X25519PrivateKey.from_private_bytes(b)
        add(xa.public_key().public_bytes(*RAW).hex(), "x-public", a)
        add(xa.exchange(xb.public_key()).hex(), "x", a, xb.public_key().public_bytes(*RAW))
        ed = ed25519.Ed25519PrivateKey.from_private_bytes(a)
        pk, sig = ed.public_key().public_bytes(*RAW), ed.sign(msg)
        add(pk.hex(), "ed-public", a)
        add(sig.hex(), "ed-sign", a, msg)
        add("no" if bad else "yes", "ed-verify", pk, msg, flip(sig) if bad else sig)
        p, q = ec.generate_private_key(ec.SECP256R1()), ec.generate_private_key(ec.SECP256R1())
        d = p.private_numbers().private_value.to_bytes(32, "big")
        point = lambda k, f: k.public_key().public_bytes(ser.Encoding.X962, f)
        long, short = ser.PublicFormat.UncompressedPoint, ser.PublicFormat.CompressedPoint
        add(point(p, long).hex(), "p-public", d)
        add(point(q, long).hex(), "p-point", point(q, short))
        add(p.exchange(ec.ECDH(), q.public_key()).hex(), "p-dh", d, point(q, short))
        for h, alg in HASH.items():
            add(p.sign(msg, ec.ECDSA(alg, deterministic_signing=True)).hex(), "p-sign", h, d, msg)
            sig = p.sign(msg, ec.ECDSA(alg))
            add("no" if bad else "yes", "p-verify", h, point(p, long), msg, flip(sig) if bad else sig)
        for k in (xa, ed, p):
            pem = k.private_bytes(ser.Encoding.PEM, ser.PrivateFormat.PKCS8, ser.NoEncryption()).decode()
            pub = k.public_key().public_bytes(ser.Encoding.PEM, ser.PublicFormat.SubjectPublicKeyInfo).decode()
            add((pem + pub).replace("\n", "_"), "pem", pem.replace("\n", "_").replace(" ", "~"))
    return out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--salivoc", required=True)
    ap.add_argument("--backend", default="llvm", choices=("llvm", "kiln"))
    ap.add_argument("--rounds", type=int, default=200)
    ap.add_argument("--seed", type=int, default=None)
    a = ap.parse_args()
    seed = a.seed if a.seed is not None else random.randrange(1 << 30)
    random.seed(seed)
    todo = commands(a.rounds)
    with tempfile.TemporaryDirectory(prefix="crypto_interop_") as d:
        exe, text = os.path.join(d, "interop.exe"), os.path.join(d, "in.txt")
        with open(text, "w", encoding="ascii", newline="\n") as f:
            f.write("\n".join(line for line, _ in todo) + "\n")
        env = dict(os.environ, SALIVO_BACKEND=a.backend, SALIVO_BOOTSTRAP_OUTPUT=exe, SALIVO_INTEROP_FILE=text,
                   SALIVO_SOURCE_FILE=os.path.join(ROOT, "tests", "runtime_feat", "crypto_interop.sal"),
                   SALIVO_STAGE3_DIR=os.path.join(ROOT, "compiler", "stage3"), SALIVO_STD_DIR=os.path.join(ROOT, "std"))
        c = subprocess.run([os.path.abspath(a.salivoc)], env=env, capture_output=True, text=True, errors="replace")
        if not os.path.exists(exe):
            sys.exit("does not compile:\n" + (c.stdout + c.stderr)[-2000:])
        got = subprocess.run([exe], env=env, capture_output=True, text=True, errors="replace").stdout.splitlines()
    wrong = [(line, want, g) for (line, want), g in zip(todo, got) if want != g]
    for line, want, g in wrong[:10]:
        print("DIFFERENT %s\n  OpenSSL %s\n  Salivo  %s" % (line[:200], want[:200], g[:200]))
    print("seed %d, %s: %d comparisons, %d different, %d without an answer" % (seed, a.backend, len(todo), len(wrong), len(todo) - len(got)))
    sys.exit(1 if wrong or len(got) != len(todo) else 0)


if __name__ == "__main__":
    main()
