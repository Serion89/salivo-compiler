// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::diagnostics::CompilerError;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct GlobalCache {
    pub root_dir: PathBuf,
}

impl Default for GlobalCache {
    fn default() -> Self {
        Self::new()
    }
}

impl GlobalCache {
    pub fn new() -> Self {
        let root_dir = if let Ok(cache_dir) = std::env::var("SALIVO_CACHE_DIR") {
            PathBuf::from(cache_dir)
        } else {
            let home = std::env::var("SALIVO_HOME")
                .or_else(|_| std::env::var("USERPROFILE"))
                .or_else(|_| std::env::var("HOME"))
                .unwrap_or_else(|_| ".".to_string());
            Path::new(&home).join(".salivo").join("cache")
        };

        let _ = fs::create_dir_all(root_dir.join("packages"));
        let _ = fs::create_dir_all(root_dir.join("index"));

        GlobalCache { root_dir }
    }

    pub fn validate_path_component(s: &str) -> Result<(), CompilerError> {
        if s.is_empty()
            || s.contains("..")
            || s.contains('\\')
            || s.starts_with('.')
            || Path::new(s).is_absolute()
        {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Path traversal or invalid path component: '{}'", s),
            )));
        }

        if s.contains('/') {
            // Allow scoped package format: @org/pkg
            if let Some(stripped) = s.strip_prefix('@') {
                let parts: Vec<&str> = stripped.split('/').collect();
                if parts.len() == 2
                    && !parts[0].is_empty()
                    && !parts[1].is_empty()
                    && !parts[0].contains('.')
                    && !parts[1].contains('.')
                {
                    return Ok(());
                }
            }
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!("Path traversal or invalid path component: '{}'", s),
            )));
        }

        Ok(())
    }

    pub fn get_package_dir(&self, name: &str, version: &str) -> PathBuf {
        self.root_dir.join("packages").join(name).join(version)
    }

    pub fn has_package(&self, name: &str, version: &str) -> bool {
        if Self::validate_path_component(name).is_err()
            || Self::validate_path_component(version).is_err()
        {
            return false;
        }
        let dir = self.get_package_dir(name, version);
        dir.exists() && dir.join("salivo.toml").exists()
    }

    pub fn store_package<T: AsRef<[u8]>>(
        &self,
        name: &str,
        version: &str,
        files: &[(&str, T)],
    ) -> Result<PathBuf, CompilerError> {
        Self::validate_path_component(name)?;
        Self::validate_path_component(version)?;

        let pkg_dir = self.get_package_dir(name, version);
        let parent_dir = pkg_dir.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent_dir).map_err(CompilerError::IoError)?;

        // Atomic staging into a unique temporary directory
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_dir = parent_dir.join(format!(".tmp.{}.{}", version, nanos));
        let src_dir = tmp_dir.join("src");
        fs::create_dir_all(&src_dir).map_err(CompilerError::IoError)?;

        for (rel_path, content) in files {
            if rel_path.contains("..") || Path::new(rel_path).is_absolute() {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("Path traversal in archive file entry: '{}'", rel_path),
                )));
            }
            let target_path = tmp_dir.join(rel_path);
            let normalized_target = target_path.components().collect::<PathBuf>();
            let normalized_pkg_dir = tmp_dir.components().collect::<PathBuf>();
            if !normalized_target.starts_with(&normalized_pkg_dir) {
                let _ = fs::remove_dir_all(&tmp_dir);
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!("Path traversal outside target directory: '{}'", rel_path),
                )));
            }
            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
            }
            fs::write(&target_path, content.as_ref()).map_err(CompilerError::IoError)?;
        }

        // Atomic rename into place
        if pkg_dir.exists() && pkg_dir.join("salivo.toml").exists() {
            let _ = fs::remove_dir_all(&tmp_dir);
            let _ = self.record_access(name, version);
            return Ok(pkg_dir);
        }

        if let Err(e) = fs::rename(&tmp_dir, &pkg_dir) {
            let _ = fs::remove_dir_all(&tmp_dir);
            if !pkg_dir.exists() || !pkg_dir.join("salivo.toml").exists() {
                return Err(CompilerError::IoError(e));
            }
        }

        self.record_access(name, version)?;
        Ok(pkg_dir)
    }

    /// Loads the access log from disk. Returns Err if corrupted.
    pub fn load_access_map(&self) -> Result<HashMap<String, u64>, CompilerError> {
        let access_file = self.root_dir.join("access_log.json");
        if !access_file.exists() {
            return Ok(HashMap::new());
        }
        let content = fs::read_to_string(&access_file).map_err(CompilerError::IoError)?;
        serde_json::from_str(&content).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Corrupted access log at '{}': {}", access_file.display(), e),
            ))
        })
    }

    /// Atomically persists the access log to disk with tmp file and rename.
    pub fn save_access_map(&self, map: &HashMap<String, u64>) -> Result<(), CompilerError> {
        let access_file = self.root_dir.join("access_log.json");
        let json = serde_json::to_string(map).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize access log: {}", e),
            ))
        })?;

        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_path = self.root_dir.join(format!("access_log.json.tmp.{}", nanos));
        fs::write(&tmp_path, &json).map_err(CompilerError::IoError)?;
        fs::rename(&tmp_path, &access_file).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            CompilerError::IoError(e)
        })?;

        Ok(())
    }

    /// Records a package access timestamp for LRU eviction ordering.
    /// Returns Result to propagate I/O failures.
    pub fn record_access(&self, name: &str, version: &str) -> Result<(), CompilerError> {
        // One update at a time: threads that read, change and replace the log together lose
        // entries, and on Windows the rename fails while another thread reads the file.
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut map = self.load_access_map()?;
        let key = format!("{}@{}", name, version);
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;
        map.insert(key, now_unix);
        self.save_access_map(&map)
    }

    /// Computes the total disk size in bytes of all cached packages
    pub fn compute_cache_size_bytes(&self) -> u64 {
        let packages_dir = self.root_dir.join("packages");
        let mut total = 0u64;
        if let Ok(entries) = fs::read_dir(&packages_dir) {
            for entry in entries.flatten() {
                total += dir_size_bytes(&entry.path());
            }
        }
        total
    }

    /// Performs safe LRU cache eviction when total cache size exceeds `max_bytes`
    pub fn evict_lru(&self, max_bytes: u64) -> Result<usize, CompilerError> {
        let current_size = self.compute_cache_size_bytes();
        if current_size <= max_bytes {
            return Ok(0);
        }

        let mut map = self.load_access_map()?;

        let cached = self.list_cached()?;
        let mut entries_with_access: Vec<((String, String), u64)> = cached
            .into_iter()
            .map(|(pkg, ver)| {
                let key = format!("{}@{}", pkg, ver);
                let last_access = map.get(&key).cloned().unwrap_or(0);
                ((pkg, ver), last_access)
            })
            .collect();

        // Sort ascending by last access time (oldest first)
        entries_with_access.sort_by_key(|(_, ts)| *ts);

        let mut evicted_count = 0;
        let mut size = current_size;

        for ((pkg, ver), _) in entries_with_access {
            if size <= max_bytes {
                break;
            }
            let pkg_dir = self.get_package_dir(&pkg, &ver);
            let dir_size = dir_size_bytes(&pkg_dir);
            if fs::remove_dir_all(&pkg_dir).is_ok() {
                size = size.saturating_sub(dir_size);
                evicted_count += 1;
                let key = format!("{}@{}", pkg, ver);
                map.remove(&key);
            }
        }

        self.save_access_map(&map)?;

        Ok(evicted_count)
    }

    pub fn verify_package_checksum(
        &self,
        name: &str,
        version: &str,
        expected_checksum: &str,
    ) -> Result<bool, CompilerError> {
        let pkg_dir = self.get_package_dir(name, version);
        if !pkg_dir.exists() {
            return Ok(false);
        }

        let archive = crate::archive::PackageArchive::create_from_dir(&pkg_dir)?;
        Ok(expected_checksum == archive.checksum)
    }

    pub fn clean(&self) -> Result<(), CompilerError> {
        let packages_dir = self.root_dir.join("packages");
        if packages_dir.exists() {
            fs::remove_dir_all(&packages_dir).map_err(CompilerError::IoError)?;
            fs::create_dir_all(&packages_dir).map_err(CompilerError::IoError)?;
        }
        let _ = fs::remove_file(self.root_dir.join("access_log.json"));
        Ok(())
    }

    pub fn list_cached(&self) -> Result<Vec<(String, String)>, CompilerError> {
        let mut list = Vec::new();
        let packages_dir = self.root_dir.join("packages");
        if packages_dir.exists() {
            if let Ok(entries) = fs::read_dir(&packages_dir) {
                for pkg_entry in entries.flatten() {
                    let pkg_name = pkg_entry.file_name().to_string_lossy().to_string();
                    if pkg_name.starts_with('@') && pkg_entry.path().is_dir() {
                        // Scoped directory @org
                        if let Ok(sub_entries) = fs::read_dir(pkg_entry.path()) {
                            for sub_entry in sub_entries.flatten() {
                                let sub_pkg_name = format!(
                                    "{}/{}",
                                    pkg_name,
                                    sub_entry.file_name().to_string_lossy()
                                );
                                if let Ok(ver_entries) = fs::read_dir(sub_entry.path()) {
                                    for ver_entry in ver_entries.flatten() {
                                        let ver =
                                            ver_entry.file_name().to_string_lossy().to_string();
                                        list.push((sub_pkg_name.clone(), ver));
                                    }
                                }
                            }
                        }
                    } else if let Ok(ver_entries) = fs::read_dir(pkg_entry.path()) {
                        for ver_entry in ver_entries.flatten() {
                            let ver = ver_entry.file_name().to_string_lossy().to_string();
                            list.push((pkg_name.clone(), ver));
                        }
                    }
                }
            }
        }
        Ok(list)
    }
}

fn dir_size_bytes(path: &Path) -> u64 {
    let mut total = 0u64;
    if path.is_file() {
        return fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    }
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total += dir_size_bytes(&p);
            } else if let Ok(meta) = entry.metadata() {
                total += meta.len();
            }
        }
    }
    total
}
