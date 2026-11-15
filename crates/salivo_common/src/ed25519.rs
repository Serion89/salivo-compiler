// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Ed25519 digital signature algorithm implementation (RFC 8032 compliant).
//! Uses ed25519-dalek to perform cryptographically secure Ed25519 signing and verification.

use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ed25519PublicKey {
    pub bytes: [u8; 32],
}

impl Ed25519PublicKey {
    pub fn from_hex(hex_str: &str) -> Result<Self, String> {
        let bytes = hex_to_bytes(hex_str)?;
        if bytes.len() != 32 {
            return Err("Ed25519 public key must be 32 bytes (64 hex characters)".to_string());
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        // Verify key format validity
        VerifyingKey::from_bytes(&arr).map_err(|e| format!("Invalid Ed25519 public key: {}", e))?;
        Ok(Self { bytes: arr })
    }

    pub fn to_hex(&self) -> String {
        bytes_to_hex(&self.bytes)
    }

    pub fn verify(&self, message: &[u8], signature: &Ed25519Signature) -> bool {
        let verifying_key = match VerifyingKey::from_bytes(&self.bytes) {
            Ok(vk) => vk,
            Err(_) => return false,
        };
        let dalek_sig = Signature::from_bytes(&signature.bytes);
        verifying_key.verify(message, &dalek_sig).is_ok()
    }

    /// RFC 8032 verification that also rejects small-order keys and non-canonical signatures,
    /// so one signature has exactly one valid encoding (supply-chain attestations use this).
    pub fn verify_strict(&self, message: &[u8], signature: &Ed25519Signature) -> bool {
        match VerifyingKey::from_bytes(&self.bytes) {
            Ok(vk) => vk
                .verify_strict(message, &Signature::from_bytes(&signature.bytes))
                .is_ok(),
            Err(_) => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ed25519SecretKey {
    pub bytes: [u8; 32],
}

impl Ed25519SecretKey {
    pub fn from_hex(hex_str: &str) -> Result<Self, String> {
        let bytes = hex_to_bytes(hex_str)?;
        if bytes.len() != 32 {
            return Err("Ed25519 secret key must be 32 bytes (64 hex characters)".to_string());
        }
        let mut arr = [0u8; 32];
        arr.copy_from_slice(&bytes);
        Ok(Self { bytes: arr })
    }

    pub fn to_hex(&self) -> String {
        bytes_to_hex(&self.bytes)
    }

    pub fn public_key(&self) -> Ed25519PublicKey {
        let signing_key = SigningKey::from_bytes(&self.bytes);
        let verifying_key = signing_key.verifying_key();
        Ed25519PublicKey {
            bytes: verifying_key.to_bytes(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ed25519Keypair {
    pub public_key: Ed25519PublicKey,
    pub secret_key: Ed25519SecretKey,
}

impl Ed25519Keypair {
    pub fn generate() -> Self {
        let mut seed = [0u8; 32];
        // Key material must only ever come from the operating system CSPRNG.
        // Continuing with a predictable fallback would compromise every key
        // produced by this process, so fail closed if the OS source is absent.
        getrandom::getrandom(&mut seed).expect("operating-system CSPRNG unavailable");

        let secret = Ed25519SecretKey { bytes: seed };
        let public = secret.public_key();
        Self {
            public_key: public,
            secret_key: secret,
        }
    }

    pub fn from_secret_hex(secret_hex: &str) -> Result<Self, String> {
        let secret = Ed25519SecretKey::from_hex(secret_hex)?;
        let public = secret.public_key();
        Ok(Self {
            public_key: public,
            secret_key: secret,
        })
    }

    pub fn sign(&self, message: &[u8]) -> Ed25519Signature {
        let signing_key = SigningKey::from_bytes(&self.secret_key.bytes);
        let sig = signing_key.sign(message);
        Ed25519Signature {
            bytes: sig.to_bytes(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ed25519Signature {
    pub bytes: [u8; 64],
}

impl Ed25519Signature {
    pub fn from_hex(hex_str: &str) -> Result<Self, String> {
        let bytes = hex_to_bytes(hex_str)?;
        if bytes.len() != 64 {
            return Err("Ed25519 signature must be 64 bytes (128 hex characters)".to_string());
        }
        let mut arr = [0u8; 64];
        arr.copy_from_slice(&bytes);
        Ok(Self { bytes: arr })
    }

    pub fn to_hex(&self) -> String {
        bytes_to_hex(&self.bytes)
    }
}

fn bytes_to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

#[allow(clippy::manual_is_multiple_of)]
fn hex_to_bytes(hex_str: &str) -> Result<Vec<u8>, String> {
    if !hex_str.is_ascii() || hex_str.len() % 2 != 0 {
        return Err("Invalid hex string format or length".to_string());
    }
    (0..hex_str.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex_str[i..i + 2], 16).map_err(|e| e.to_string()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ed25519_sign_verify_pass() {
        let keypair = Ed25519Keypair::generate();
        let message = b"Hello Salivo Package Ecosystem!";
        let signature = keypair.sign(message);
        assert!(keypair.public_key.verify(message, &signature));
    }

    #[test]
    fn test_ed25519_tampered_message_fails() {
        let keypair = Ed25519Keypair::generate();
        let message = b"Original Package Archive Payload";
        let signature = keypair.sign(message);
        let tampered = b"Tampered Package Archive Payload";
        assert!(!keypair.public_key.verify(tampered, &signature));
    }

    #[test]
    fn test_ed25519_tampered_signature_fails() {
        let keypair = Ed25519Keypair::generate();
        let message = b"Original Package Archive Payload";
        let mut signature = keypair.sign(message);
        signature.bytes[0] ^= 0xFF; // Modify 1 byte
        assert!(!keypair.public_key.verify(message, &signature));
    }

    #[test]
    fn test_ed25519_hex_serialization_roundtrip() {
        let keypair = Ed25519Keypair::generate();
        let sec_hex = keypair.secret_key.to_hex();
        let pub_hex = keypair.public_key.to_hex();

        let restored_keypair =
            Ed25519Keypair::from_secret_hex(&sec_hex).expect("Must parse secret hex");
        assert_eq!(restored_keypair.public_key.to_hex(), pub_hex);

        let restored_pub = Ed25519PublicKey::from_hex(&pub_hex).expect("Must parse public hex");
        assert_eq!(restored_pub.to_hex(), pub_hex);

        let msg = b"Test message for roundtrip validation";
        let sig = keypair.sign(msg);
        let sig_hex = sig.to_hex();
        let restored_sig = Ed25519Signature::from_hex(&sig_hex).expect("Must parse signature hex");
        assert!(restored_pub.verify(msg, &restored_sig));
    }

    #[test]
    fn test_ed25519_generated_keys_are_distinct() {
        let first = Ed25519Keypair::generate();
        let second = Ed25519Keypair::generate();
        assert_ne!(first.secret_key, second.secret_key);
    }
}
