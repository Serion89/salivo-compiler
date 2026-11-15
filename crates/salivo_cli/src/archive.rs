// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::diagnostics::CompilerError;
use salivo_common::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveFile {
    pub relative_path: String,
    pub content: Vec<u8>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageArchive {
    pub name: String,
    pub version: String,
    pub files: Vec<ArchiveFile>,
    pub checksum: String,
}

impl PackageArchive {
    pub fn create_from_dir(pkg_dir: &Path) -> Result<Self, CompilerError> {
        let toml_path = pkg_dir.join("salivo.toml");
        if !toml_path.exists() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("salivo.toml missing in {}", pkg_dir.display()),
            )));
        }

        let toml_bytes = fs::read(&toml_path).map_err(CompilerError::IoError)?;
        let toml_str = String::from_utf8(toml_bytes.clone()).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("salivo.toml is not valid UTF-8: {}", e),
            ))
        })?;

        let manifest: crate::manifest::Manifest = toml::from_str(&toml_str).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid salivo.toml: {}", e),
            ))
        })?;

        let (name, version) = if let Some(pkg) = &manifest.package {
            (pkg.name.clone(), pkg.version.clone())
        } else {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Package manifest missing [package] section",
            )));
        };

        let mut archive_files = Vec::new();

        // 1. Add salivo.toml
        archive_files.push(ArchiveFile {
            relative_path: "salivo.toml".to_string(),
            content: toml_bytes,
        });

        // 2. Add src/ files recursively
        let src_dir = pkg_dir.join("src");
        if src_dir.exists() {
            Self::collect_files_recursive(&src_dir, pkg_dir, &mut archive_files)?;
        }

        // 3. Add docs/, examples/, assets/ if present
        for sub in &["docs", "examples", "assets"] {
            let sub_dir = pkg_dir.join(sub);
            if sub_dir.exists() {
                Self::collect_files_recursive(&sub_dir, pkg_dir, &mut archive_files)?;
            }
        }

        // 4. Add root documentation and license files if present
        for root_file in &[
            "README.md",
            "README",
            "README.txt",
            "LICENSE",
            "LICENSE.md",
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "CHANGELOG.md",
            "CHANGELOG",
        ] {
            let file_path = pkg_dir.join(root_file);
            if file_path.exists() && file_path.is_file() {
                if let Ok(content) = fs::read(&file_path) {
                    archive_files.push(ArchiveFile {
                        relative_path: root_file.to_string(),
                        content,
                    });
                }
            }
        }

        // Sort files deterministically by normalized relative path before hashing
        archive_files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));

        // Compute real SHA-256 cryptographic digest across file paths and content bytes
        let mut hasher = Sha256::new();
        for file in &archive_files {
            let path_bytes = file.relative_path.as_bytes();
            hasher.update(&(path_bytes.len() as u64).to_be_bytes());
            hasher.update(path_bytes);
            hasher.update(&(file.content.len() as u64).to_be_bytes());
            hasher.update(&file.content);
        }
        let checksum = format!("sha256:{}", hasher.finalize());

        Ok(PackageArchive {
            name,
            version,
            files: archive_files,
            checksum,
        })
    }

    pub fn extract_to(&self, dest_dir: &Path) -> Result<(), CompilerError> {
        for file in &self.files {
            let rel = &file.relative_path;
            if rel.contains("..")
                || Path::new(rel).is_absolute()
                || rel.contains(':')
                || rel.starts_with('\\')
                || rel.starts_with('/')
            {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Security violation: Path traversal or absolute path in archive file: '{}'",
                        rel
                    ),
                )));
            }
            let target_path = dest_dir.join(rel);
            let norm_target = target_path.components().collect::<std::path::PathBuf>();
            let norm_dest = dest_dir.components().collect::<std::path::PathBuf>();
            if !norm_target.starts_with(&norm_dest) {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Security violation: Path traversal outside destination directory: '{}'",
                        rel
                    ),
                )));
            }
            if let Some(parent) = target_path.parent() {
                fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
            }
            fs::write(&target_path, &file.content).map_err(CompilerError::IoError)?;
        }
        Ok(())
    }

    fn collect_files_recursive(
        dir: &Path,
        base: &Path,
        files: &mut Vec<ArchiveFile>,
    ) -> Result<(), CompilerError> {
        if let Ok(entries) = fs::read_dir(dir) {
            let mut entry_paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
            entry_paths.sort();
            for path in entry_paths {
                if path.is_file() {
                    if let Ok(rel) = path.strip_prefix(base) {
                        let rel_str = rel.to_string_lossy().replace('\\', "/");
                        if let Ok(content) = fs::read(&path) {
                            files.push(ArchiveFile {
                                relative_path: rel_str,
                                content,
                            });
                        }
                    }
                } else if path.is_dir() {
                    Self::collect_files_recursive(&path, base, files)?;
                }
            }
        }
        Ok(())
    }
}
