// SPDX-License-Identifier: FSL-1.1-ALv2
use salivo_backend::target::SalivoOptLevel;
use salivo_common::sha256::Sha256;
use std::fs;
use std::path::{Path, PathBuf};

pub struct ExecCache;

impl ExecCache {
    /// Returns the target-native executable cache directory (~/.salivo/bin_cache/).
    pub fn cache_dir() -> PathBuf {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        Path::new(&home).join(".salivo").join("bin_cache")
    }

    /// Computes a deterministic SHA-256 cache key factoring in optimization level.
    pub fn compute_cache_key(
        source_content: &str,
        file_path: &Path,
        opt_level: SalivoOptLevel,
    ) -> String {
        let mut hasher = Sha256::new();

        // 1. Source content
        hasher.update(source_content.as_bytes());

        // 1b. Optimization level
        hasher.update(format!("{:?}", opt_level).as_bytes());

        // 2. Compiler version and executable binary metadata
        hasher.update(env!("CARGO_PKG_VERSION").as_bytes());
        if let Ok(exe_path) = std::env::current_exe() {
            if let Ok(meta) = fs::metadata(&exe_path) {
                if let Ok(modified) = meta.modified() {
                    if let Ok(duration) = modified.duration_since(std::time::UNIX_EPOCH) {
                        hasher.update(&duration.as_nanos().to_le_bytes());
                    }
                }
                hasher.update(&meta.len().to_le_bytes());
            }
        }

        // 2b. Overflow checks change the generated code (the compiler choice is in the source key)
        hasher.update(
            std::env::var("SALIVO_OVERFLOW_CHECKS")
                .unwrap_or_default()
                .as_bytes(),
        );

        // 3. Target triple
        let target_triple = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
        hasher.update(target_triple.as_bytes());

        // 4. Standard library files hash
        let std_dir = std::env::var("SALIVO_STD_PATH")
            .ok()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(|| {
                file_path
                    .ancestors()
                    .find(|p| p.join("std").is_dir())
                    .map(|p| p.join("std"))
            })
            .or_else(|| {
                let mut current = std::env::current_dir().ok()?;
                loop {
                    let std_path = current.join("std");
                    if std_path.is_dir() {
                        return Some(std_path);
                    }
                    if !current.pop() {
                        break;
                    }
                }
                None
            })
            .or_else(|| {
                let cand = crate::commands::find_std_dir();
                if cand.is_dir() {
                    Some(cand)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| PathBuf::from("std"));

        static STD_HASHES: std::sync::OnceLock<
            std::sync::Mutex<std::collections::HashMap<PathBuf, String>>,
        > = std::sync::OnceLock::new();
        let std_hash = {
            let mut memo = STD_HASHES
                .get_or_init(Default::default)
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            memo.entry(std_dir.clone())
                .or_insert_with(|| {
                    let mut std_hasher = Sha256::new();
                    if let Ok(entries) = fs::read_dir(&std_dir) {
                        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                        paths.sort();
                        for path in paths {
                            if path.is_file() {
                                if let Ok(content) = fs::read(&path) {
                                    if let Some(fname) = path.file_name() {
                                        std_hasher.update(fname.to_string_lossy().as_bytes());
                                    }
                                    std_hasher.update(&content);
                                }
                            }
                        }
                    }
                    std_hasher.finalize()
                })
                .clone()
        };
        hasher.update(std_hash.as_bytes());

        // 5. Package lockfile (salivo.lock)
        let lock_file = file_path
            .ancestors()
            .find(|p| p.join("salivo.lock").exists())
            .map(|p| p.join("salivo.lock"));
        if let Some(lf) = lock_file {
            if let Ok(content) = fs::read(&lf) {
                hasher.update(&content);
            }
        }

        // 6. Manifest file (salivo.toml)
        let manifest_file = file_path
            .ancestors()
            .find(|p| p.join("salivo.toml").exists())
            .map(|p| p.join("salivo.toml"));
        if let Some(mf) = manifest_file {
            if let Ok(content) = fs::read(&mf) {
                hasher.update(&content);
            }
        }

        let hash_hex = hasher.finalize();
        let ext = if cfg!(target_os = "windows") {
            ".exe"
        } else {
            ""
        };
        format!("salivo_bin_{}{}", &hash_hex[..24], ext)
    }

    /// Returns the cached binary for a key from `compute_cache_key`, if present.
    pub fn cached_executable(key_name: &str) -> Option<PathBuf> {
        let cached_path = Self::cache_dir().join(key_name);
        cached_path.exists().then_some(cached_path)
    }

    /// Stores a compiled binary executable into the cache under a key from `compute_cache_key`.
    pub fn store_built(key_name: &str, built_exe: &Path) -> Option<PathBuf> {
        if !built_exe.exists() {
            return None;
        }
        let _ = fs::create_dir_all(Self::cache_dir());
        let cached_path = Self::cache_dir().join(key_name);
        fs::copy(built_exe, &cached_path)
            .is_ok()
            .then_some(cached_path)
    }

    /// Clears all cached executables in ~/.salivo/bin_cache/.
    pub fn clear_cache() {
        let dir = Self::cache_dir();
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::create_dir_all(&dir);
    }
}
