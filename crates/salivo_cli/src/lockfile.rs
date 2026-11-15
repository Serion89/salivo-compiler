// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::diagnostics::CompilerError;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Lockfile {
    pub package: Vec<LockedPackage>,
    pub metadata: LockfileMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockedPackage {
    pub name: String,
    pub version: String,
    pub source: String,
    pub checksum: String,
    pub dependencies: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LockfileMetadata {
    pub compiler_version: String,
    pub platform: String,
}

impl Default for LockfileMetadata {
    fn default() -> Self {
        Self {
            compiler_version: "1.0.0".to_string(),
            platform: std::env::consts::OS.to_string(),
        }
    }
}

impl Lockfile {
    pub fn load_from_file(path: &Path) -> Result<Self, CompilerError> {
        if !path.exists() {
            return Ok(Lockfile::default());
        }
        let content = fs::read_to_string(path).map_err(CompilerError::IoError)?;
        let lockfile: Lockfile = toml::from_str(&content).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to parse salivo.lock: {}", e),
            ))
        })?;
        Ok(lockfile)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), CompilerError> {
        let content = toml::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize salivo.lock: {}", e),
            ))
        })?;
        fs::write(path, content).map_err(CompilerError::IoError)?;
        Ok(())
    }

    pub fn compute_checksum(pkg_name: &str, pkg_version: &str, files_hash: u64) -> String {
        use salivo_common::sha256::Sha256;
        let mut hasher = Sha256::new();
        hasher.update(pkg_name.as_bytes());
        hasher.update(pkg_version.as_bytes());
        hasher.update(&files_hash.to_be_bytes());
        format!("sha256:{}", hasher.finalize())
    }
}
