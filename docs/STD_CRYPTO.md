# Cryptography in the standard library

Every example on this page is compiled and run by `tests/docs/run.py`.

| Module | What it does |
| :--- | :--- |
| `salivo.std.secret` | `Secret`: bytes that are set to zero before their memory is given back |
| `salivo.std.cipher` | AES-GCM and ChaCha20-Poly1305 |
| `salivo.std.kdf` | HMAC, HKDF, PBKDF2, Argon2id, password hashes |
| `salivo.std.keys` | Ed25519, ECDSA and ECDH on P-256, X25519 |
| `salivo.std.pem` | private keys, public keys and certificates in PEM and DER |
| `salivo.std.digest` | SHA-256, SHA-384, SHA-512 |
| `salivo.std.crypto` | the error type, random bytes |

Every function that can fail returns a `Result` with a `CryptoError`: `kind` for the program, `message` for a person.

## Encrypt a text

`sealText` chooses the nonce itself and notices every later change. The last argument ties the result to its place: a value copied to another user's row does not open.

```salivo
><salivo.std.core::{outln};
><salivo.std.secret::{secretRandom};
><salivo.std.cipher::{sealText, openText};

func main() -> int {
    let key = secretRandom(32).value;
    let sealed = sealText(key, "card on file", "user 7").value;
    outln(openText(key, sealed, "user 7").value);
    if (!openText(key, sealed, "user 8").is_ok) { outln("does not belong to user 8"); }
    return 0;
}
```

For a format that somebody else defines, use `aesGcmSeal`, `aesGcmOpen`, `chachaSeal` and `chachaOpen`. There you choose the nonce. **The same nonce must never be used twice with one key.** `randomNonce` is good for 2^32 messages with one key.

## Store a password

`hashPassword` uses Argon2id with 64 MiB, 3 passes and 4 lanes. That takes about a quarter of a second and 64 MiB for each call, so limit how many logins run at once.

```salivo
><salivo.std.core::{outln};
><salivo.std.kdf::{hashPassword, verifyPassword, passwordNeedsRehash, argon2Default};

func main() -> int {
    let stored = hashPassword("correct horse").value;
    if (verifyPassword("correct horse", stored)) { outln("welcome"); }
    if (!verifyPassword("wrong", stored)) { outln("no"); }
    // after a higher cost was chosen: hash the password again at the next login
    if (passwordNeedsRehash(stored, argon2Default())) { outln("hash again"); }
    return 0;
}
```

Do not use Argon2id or PBKDF2 on a key that is already random. Use `hkdf` there; it is fast.

## Sign a message

```salivo
><salivo.std.core::{outln};
><salivo.std.secret::{secretBytes, secretFromText};
><salivo.std.keys::{ed25519KeyPair, ed25519Sign, ed25519Verify};

func main() -> int {
    let pair = ed25519KeyPair().value;
    let message = secretBytes(secretFromText("release 1.3.36"));
    let signature = ed25519Sign(pair.secretKey, message).value;
    if (ed25519Verify(pair.publicKey, message, signature)) { outln("genuine"); }
    return 0;
}
```

`p256Sign` and `p256Verify` do the same with ECDSA. Their signature is the 64 bytes `r` and `s`, as in a JWT; `ecdsaToDer` and `ecdsaFromDer` convert to the form of OpenSSL and TLS. A valid ECDSA signature can be turned into a second valid one without the key, so never use a signature as an identity.

## Agree on a key

```salivo
><salivo.std.core::{outln};
><salivo.std.collections::{Vec, vecNew};
><salivo.std.secret::{secretEq, secretBytes, secretFromText};
><salivo.std.keys::{x25519KeyPair, x25519};
><salivo.std.kdf::{HashKind, hkdf};

func main() -> int {
    let alice = x25519KeyPair().value;
    let bob = x25519KeyPair().value;
    let a = x25519(alice.secretKey, bob.publicKey).value;
    let b = x25519(bob.secretKey, alice.publicKey).value;
    if (secretEq(a, b)) { outln("the same secret"); }
    let key = hkdf(HashKind::Sha256, a, vecNew<int>(), secretBytes(secretFromText("my app, messages")), 32).value;
    outln(str(key.length) + " bytes");
    return 0;
}
```

This does not say who the other side is. Sign the public keys, or use TLS.

## Key files and certificates

```salivo
><salivo.std.core::{outln};
><salivo.std.pem::{KeyAlgorithm, PrivateKey, privateKeyToPem, privateKeyFromPem, keyAlgorithmName};
><salivo.std.keys::{ed25519KeyPair};

func main() -> int {
    let pair = ed25519KeyPair().value;
    let text = privateKeyToPem(PrivateKey { algorithm: KeyAlgorithm::Ed25519, secretKey: pair.secretKey, publicKey: pair.publicKey }).value;
    let again = privateKeyFromPem(text);
    if (!again.is_ok) { outln(again.error.message); return 1; }
    outln(keyAlgorithmName(again.value.algorithm));
    return 0;
}
```

`certificatesFromPem` gives the names, dates, serial number, fingerprint and public key of each certificate in a file. **Reading a certificate does not check it.** Nothing here decides whether a certificate is to be trusted.

## Limits

- **Keys with a password** (`ENCRYPTED PRIVATE KEY`) are not read. Convert them with `openssl pkcs8`.
- **RSA keys** are read and written, but `keys` has no RSA functions. RS256 tokens are in `salivo.std.web`. Of elliptic curves, only P-256, Ed25519 and X25519 are known.
- **Sizes:** AES-GCM up to 64 GiB in one message, ChaCha20-Poly1305, Ed25519 and the keys of HMAC up to 4 GiB. HKDF gives at most 255 times the hash length.
- **Nonces** have 12 bytes. Other lengths are refused.
- **What a `Secret` does not protect:** a text made from it (`secretHex`, `privateKeyToPem`) is an ordinary text and is not cleared. Neither is a copy in the swap file, in a core dump or in a CPU register.
- **Browser programs** (`--target wasm32`) cannot use `secret`, `cipher`, `kdf`, `keys`, `pem`, and the SHA-384 and SHA-512 functions of `digest`.
- **The older functions** `sha256()`, `sha512()`, `blake3()`, `aes128()` and `aes256()` of `salivo.std.crypto` only make a struct and compute nothing. They stay so that old programs compile. Use `digest` and `cipher`.

## Where the code comes from

| Part | Source |
| :--- | :--- |
| ChaCha20-Poly1305, Ed25519, X25519, P-256, SHA-384, SHA-512 | HACL*, formally verified C (MIT) |
| AES and GHASH without tables | BoringSSL (Apache 2.0) |
| Argon2id | the reference implementation (CC0) |
| HMAC, HKDF, PBKDF2, the GCM mode, the AES path for x86 instructions, the ECDSA nonce (RFC 6979) | written for Salivo |

`scripts/vendor_crypto/gen.py` writes the first three from fixed commits. The code written for Salivo has no outside review. It is tested with the vectors of Project Wycheproof and the RFCs, and with random input against OpenSSL (`scripts/crypto_interop.py`). No branch and no memory address in the C code depends on a secret, with one exception that is part of Argon2id: after the first half of its first pass, it reads memory at places that depend on the password. In Salivo code, lists of bytes (`Vec<int>`) are copied without regard to that, and are not cleared.
