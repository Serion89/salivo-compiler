# `@salivo/crypto`

Cryptographic primitives (AES-256-GCM, RSA, Ed25519, SHA-256) for **Salivo**.

```salivo
module main;

><salivo_crypto::{generate_ed25519_keypair, sign, verify};

func main() -> int {
    let keys = generate_ed25519_keypair();
    let sig = sign(keys.private_key, "hello world");
    let valid = verify(keys.public_key, "hello world", sig);
    if valid {
        outln("Ed25519 Signature Verified Successfully!");
    }
    return 0;
}
```
