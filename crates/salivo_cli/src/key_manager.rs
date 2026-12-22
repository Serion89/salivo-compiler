// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::diagnostics::CompilerError;
use salivo_common::ed25519::Ed25519Keypair;
use std::fs;
use std::path::{Path, PathBuf};

pub struct KeyManager;

impl KeyManager {
    pub fn keys_dir() -> PathBuf {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        Path::new(&home).join(".salivo").join("keys")
    }

    pub fn generate_key(name_opt: Option<&str>) -> Result<Ed25519Keypair, CompilerError> {
        let name = name_opt.unwrap_or("default");
        let dir = Self::keys_dir();
        fs::create_dir_all(&dir).map_err(CompilerError::IoError)?;

        let keypair = Ed25519Keypair::generate();
        let sec_path = dir.join(format!("{}.key", name));
        let pub_path = dir.join(format!("{}.pub", name));

        salivo_common::secure::write_private(&sec_path, keypair.secret_key.to_hex().as_bytes())
            .map_err(CompilerError::IoError)?;
        fs::write(&pub_path, keypair.public_key.to_hex()).map_err(CompilerError::IoError)?;

        println!("   Generated Ed25519 keypair '{}'", name);
        println!("     Private key: {}", sec_path.display());
        println!("     Public key:  {}", pub_path.display());
        println!("     Public key hex: {}", keypair.public_key.to_hex());

        Ok(keypair)
    }

    pub fn list_keys() -> Result<Vec<(String, String)>, CompilerError> {
        let dir = Self::keys_dir();
        if !dir.exists() {
            return Ok(Vec::new());
        }

        let mut keys = Vec::new();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().map(|s| s == "pub").unwrap_or(false) {
                    let stem = path.file_stem().unwrap().to_string_lossy().to_string();
                    if let Ok(pub_hex) = fs::read_to_string(&path) {
                        keys.push((stem, pub_hex.trim().to_string()));
                    }
                }
            }
        }
        keys.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(keys)
    }

    pub fn load_key(name: &str) -> Result<Ed25519Keypair, CompilerError> {
        let dir = Self::keys_dir();
        let sec_path = dir.join(format!("{}.key", name));
        if !sec_path.exists() {
            // Auto-generate default key if missing
            if name == "default" {
                return Self::generate_key(Some("default"));
            }
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Key '{}' not found in {}", name, dir.display()),
            )));
        }
        let sec_hex = fs::read_to_string(&sec_path).map_err(CompilerError::IoError)?;
        Ed25519Keypair::from_secret_hex(sec_hex.trim()).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid secret key format: {}", e),
            ))
        })
    }

    pub fn load_default_key() -> Result<Ed25519Keypair, CompilerError> {
        Self::load_key("default")
    }
}
