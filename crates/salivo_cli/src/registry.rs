// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::archive::PackageArchive;
use crate::cache::GlobalCache;
use crate::diagnostics::CompilerError;
use crate::key_manager::KeyManager;
use crate::registry_http_client::RegistryHttpClient;
use crate::registry_server::{PublishedPackageArchive, PublishedPackageMetadata};
use salivo_common::ed25519::{Ed25519PublicKey, Ed25519Signature};
use salivo_common::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryEndpoint {
    pub name: String,
    pub url: String,
    pub priority: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryConfig {
    pub default_registry: String,
    pub registries: Vec<RegistryEndpoint>,
}

impl Default for RegistryConfig {
    fn default() -> Self {
        RegistryConfig {
            default_registry: "http://127.0.0.1:8090".to_string(),
            registries: vec![RegistryEndpoint {
                name: "default".to_string(),
                url: "http://127.0.0.1:8090".to_string(),
                priority: 1,
            }],
        }
    }
}

impl RegistryConfig {
    pub fn config_path() -> PathBuf {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        Path::new(&home).join(".salivo").join("config.toml")
    }

    pub fn load() -> Self {
        if let Ok(env_reg) = std::env::var("SALIVO_REGISTRY_URL") {
            if !env_reg.trim().is_empty() {
                return RegistryConfig {
                    default_registry: env_reg.clone(),
                    registries: vec![RegistryEndpoint {
                        name: "default".to_string(),
                        url: env_reg,
                        priority: 1,
                    }],
                };
            }
        }
        let path = Self::config_path();
        if path.exists() {
            if let Ok(content) = fs::read_to_string(&path) {
                if let Ok(cfg) = toml::from_str::<RegistryConfig>(&content) {
                    return cfg;
                }
            }
        }
        let cfg = RegistryConfig::default();
        let _ = cfg.save();
        cfg
    }

    pub fn save(&self) -> Result<(), CompilerError> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
        }
        let content = toml::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize registry config: {}", e),
            ))
        })?;
        fs::write(path, content).map_err(CompilerError::IoError)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserCredentials {
    pub username: String,
    pub token: String,
    pub registry: String,
}

impl UserCredentials {
    pub fn creds_path() -> PathBuf {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        Path::new(&home).join(".salivo").join("credentials.toml")
    }

    pub fn load() -> Option<Self> {
        let path = Self::creds_path();
        if path.exists() {
            if let Ok(content) = fs::read_to_string(&path) {
                if let Ok(creds) = toml::from_str::<UserCredentials>(&content) {
                    return Some(creds);
                }
            }
        }
        None
    }

    pub fn save(&self) -> Result<(), CompilerError> {
        let path = Self::creds_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
        }
        let content = toml::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize credentials: {}", e),
            ))
        })?;
        salivo_common::secure::write_private(&path, content.as_bytes())
            .map_err(CompilerError::IoError)?;
        Ok(())
    }

    pub fn clear() -> Result<(), CompilerError> {
        let path = Self::creds_path();
        if path.exists() {
            fs::remove_file(path).map_err(CompilerError::IoError)?;
        }
        Ok(())
    }
}

pub struct RegistryClient {
    pub config: RegistryConfig,
    pub cache: GlobalCache,
    pub offline: bool,
}

impl RegistryClient {
    pub fn new(offline: bool) -> Self {
        RegistryClient {
            config: RegistryConfig::load(),
            cache: GlobalCache::new(),
            offline,
        }
    }

    pub fn register(
        &self,
        username: &str,
        password: &str,
        pubkey_hex: &str,
    ) -> Result<String, CompilerError> {
        let token = RegistryHttpClient::register(
            &self.config.default_registry,
            username,
            password,
            pubkey_hex,
        )?;
        let creds = UserCredentials {
            username: username.to_string(),
            token: token.clone(),
            registry: self.config.default_registry.clone(),
        };
        creds.save()?;
        println!(
            "   Successfully registered and authenticated as '{}' at {}",
            username, self.config.default_registry
        );
        Ok(token)
    }

    pub fn login(&self, username: &str, password: &str) -> Result<String, CompilerError> {
        let token = RegistryHttpClient::login(&self.config.default_registry, username, password)?;
        let creds = UserCredentials {
            username: username.to_string(),
            token: token.clone(),
            registry: self.config.default_registry.clone(),
        };
        creds.save()?;
        println!(
            "   Successfully authenticated as '{}' at {}",
            username, self.config.default_registry
        );
        Ok(token)
    }

    pub fn logout(&self) -> Result<(), CompilerError> {
        UserCredentials::clear()?;
        println!("   Logged out successfully");
        Ok(())
    }

    pub fn whoami(&self) -> Result<Option<UserCredentials>, CompilerError> {
        Ok(UserCredentials::load())
    }

    pub fn get_active_token(&self) -> Result<String, CompilerError> {
        if let Some(creds) = UserCredentials::load() {
            Ok(creds.token)
        } else {
            Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "No active authentication credentials found. Please run 'spm login' first.",
            )))
        }
    }

    pub fn install_package(
        &self,
        name: &str,
        version_opt: Option<&str>,
    ) -> Result<PathBuf, CompilerError> {
        let version = version_opt.unwrap_or("1.0.0");
        self.install_package_verified(name, version, None, None)
    }

    pub fn install_package_verified(
        &self,
        name: &str,
        version: &str,
        expected_checksum: Option<&str>,
        expected_signature: Option<&str>,
    ) -> Result<PathBuf, CompilerError> {
        if self.cache.has_package(name, version) {
            let pkg_dir = self.cache.get_package_dir(name, version);
            let mut cache_valid = true;
            if let Some(exp_chk) = expected_checksum {
                if let Ok(arch) = PackageArchive::create_from_dir(&pkg_dir) {
                    if arch.checksum != exp_chk {
                        cache_valid = false;
                        println!(
                            "   Corrupted cache detected for {} v{}! Purging and redownloading...",
                            name, version
                        );
                        let _ = fs::remove_dir_all(&pkg_dir);
                    }
                }
            }
            if cache_valid {
                println!("   Using cached {} v{}", name, version);
                return Ok(pkg_dir);
            }
        }

        // Check local package search paths (e.g. packages/<name> or packages/@salivo/<name>)
        let local_candidates = vec![
            PathBuf::from("packages").join(name),
            PathBuf::from("packages").join("@salivo").join(name),
            PathBuf::from("..").join(name),
        ];

        for cand in local_candidates {
            if cand.exists() && cand.join("salivo.toml").exists() {
                if let Ok(archive) = PackageArchive::create_from_dir(&cand) {
                    if archive.version == version || version == "*" {
                        println!(
                            "   Installing {} v{} from local path {}",
                            name,
                            archive.version,
                            cand.display()
                        );
                        let file_tuples: Vec<(&str, &[u8])> = archive
                            .files
                            .iter()
                            .map(|f| (f.relative_path.as_str(), f.content.as_slice()))
                            .collect();
                        let pkg_dir =
                            self.cache
                                .store_package(name, &archive.version, &file_tuples)?;
                        println!("  Installed {} v{} into cache", name, archive.version);
                        return Ok(pkg_dir);
                    }
                }
            }
        }

        if self.offline {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Package {} v{} not found in local cache (offline mode active)",
                    name, version
                ),
            )));
        }

        println!(
            "   Downloading {} v{} from registry {}",
            name, version, self.config.default_registry
        );

        // Query metadata & download archive over HTTP REST
        let meta = RegistryHttpClient::get_metadata(&self.config.default_registry, name, version)?;
        let remote_archive =
            RegistryHttpClient::download_archive(&self.config.default_registry, name, version)?;

        // 1. Verify SHA-256 checksum across downloaded files
        let mut hasher = Sha256::new();
        let mut sorted_files = remote_archive.files.clone();
        sorted_files.sort_by(|a, b| a.0.cmp(&b.0));

        for (rel_path, content) in &sorted_files {
            let path_bytes = rel_path.as_bytes();
            hasher.update(&(path_bytes.len() as u64).to_be_bytes());
            hasher.update(path_bytes);
            hasher.update(&(content.len() as u64).to_be_bytes());
            hasher.update(content);
        }
        let calc_checksum = format!("sha256:{}", hasher.finalize());

        if calc_checksum != meta.checksum {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Checksum mismatch on download! Expected {}, calculated {}",
                    meta.checksum, calc_checksum
                ),
            )));
        }

        if let Some(exp_chk) = expected_checksum {
            if calc_checksum != exp_chk {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Lockfile checksum mismatch for {} v{}! Expected {}, got {}",
                        name, version, exp_chk, calc_checksum
                    ),
                )));
            }
        }

        // 2. Verify Ed25519 signature
        let pubkey = Ed25519PublicKey::from_hex(&meta.publisher_pubkey_hex).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid publisher public key: {}", e),
            ))
        })?;

        let sig = Ed25519Signature::from_hex(&meta.signature_hex).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid signature: {}", e),
            ))
        })?;

        if let Some(exp_sig) = expected_signature {
            if meta.signature_hex != exp_sig {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Signature mismatch against lockfile for {} v{}!",
                        name, version
                    ),
                )));
            }
        }

        if !pubkey.verify(meta.checksum.as_bytes(), &sig) {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Ed25519 signature verification failed! Package signature is invalid or tampered.",
            )));
        }

        crate::supply_chain::enforce_install(
            name,
            version,
            &calc_checksum,
            meta.attestation.as_ref(),
        )?;

        println!("    Checksum verified: {}", calc_checksum);
        println!(
            "    Ed25519 signature verified via RFC 8032 curve25519 engine (Publisher: {})",
            meta.publisher_pubkey_hex
        );

        let file_tuples: Vec<(&str, &[u8])> = remote_archive
            .files
            .iter()
            .map(|f| (f.0.as_str(), f.1.as_slice()))
            .collect();

        let pkg_dir = self.cache.store_package(name, version, &file_tuples)?;
        println!("  Installed {} v{} into cache", name, version);
        Ok(pkg_dir)
    }

    pub fn materialize_package(
        &self,
        name: &str,
        version: &str,
        project_dir: &Path,
    ) -> Result<PathBuf, CompilerError> {
        let cached_dir = self.cache.get_package_dir(name, version);
        if !cached_dir.exists() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Package {} v{} not found in global cache", name, version),
            )));
        }

        let target_dir = project_dir.join("packages").join(name);
        if target_dir.exists() {
            let _ = fs::remove_dir_all(&target_dir);
        }
        fs::create_dir_all(&target_dir).map_err(CompilerError::IoError)?;

        let archive = PackageArchive::create_from_dir(&cached_dir)?;
        archive.extract_to(&target_dir)?;

        Ok(target_dir)
    }

    pub fn publish_package(&self, pkg_dir: &Path, dry_run: bool) -> Result<(), CompilerError> {
        println!("   Packaging {}", pkg_dir.display());

        // Validate manifest & source layout
        let toml_path = pkg_dir.join("salivo.toml");
        if !toml_path.exists() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("salivo.toml missing in {}", pkg_dir.display()),
            )));
        }

        let toml_content = fs::read_to_string(&toml_path).map_err(CompilerError::IoError)?;
        let manifest: crate::manifest::Manifest = toml::from_str(&toml_content).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid salivo.toml: {}", e),
            ))
        })?;

        let pkg_manifest = manifest.package.as_ref().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Package manifest missing [package] section",
            ))
        })?;

        // Pre-publish validation
        crate::manifest::validate_package_name(&pkg_manifest.name).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Validation error: {}", e),
            ))
        })?;

        crate::semver::SemVer::parse(&pkg_manifest.version).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Validation error: {}", e),
            ))
        })?;

        let src_dir = pkg_dir.join("src");
        if !src_dir.exists() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("Package 'src' directory missing in {}", pkg_dir.display()),
            )));
        }

        let archive = PackageArchive::create_from_dir(pkg_dir)?;
        let keypair = KeyManager::load_default_key()?;

        // Sign canonical archive checksum with developer's Ed25519 secret key
        let sig = keypair.sign(archive.checksum.as_bytes());

        println!("    Validating manifest and checksums");
        println!("     Archive file count: {}", archive.files.len());
        println!("     Calculated checksum: {}", archive.checksum);
        println!("     Ed25519 signature: {}", sig.to_hex());

        if dry_run {
            println!(
                "    Finished dry-run publish for {} v{}",
                archive.name, archive.version
            );
            return Ok(());
        }

        if self.offline {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Cannot publish package in offline mode",
            )));
        }

        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' before publishing.",
            ))
        })?;

        // Extract declared dependencies
        let mut deps = HashMap::new();
        if let Some(dep_map) = &manifest.dependencies {
            for (dname, dep) in dep_map {
                if let Some(v) = dep.get_version() {
                    deps.insert(dname.clone(), v.to_string());
                }
            }
        }

        let meta = PublishedPackageMetadata {
            name: archive.name.clone(),
            version: archive.version.clone(),
            description: pkg_manifest
                .description
                .clone()
                .unwrap_or_else(|| format!("Salivo package {}", archive.name)),
            authors: pkg_manifest
                .authors
                .clone()
                .unwrap_or_else(|| vec![creds.username.clone()]),
            license: pkg_manifest
                .license
                .clone()
                .unwrap_or_else(|| "MIT".to_string()),
            checksum: archive.checksum.clone(),
            signature_hex: sig.to_hex(),
            publisher_pubkey_hex: keypair.public_key.to_hex(),
            publisher_identity: creds.username.clone(),
            published_at: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            is_yanked: false,
            dependencies: deps,
            deprecation: pkg_manifest.deprecation.clone(),
            api_stability: pkg_manifest.api_stability.clone().unwrap_or_default(),
            abi_metadata: None,
            attestation: None,
        };
        let mut meta = meta;
        meta.attestation = Some(package_attestation(
            pkg_dir,
            &meta,
            &self.config.default_registry,
            &keypair,
        )?);

        let pub_archive = PublishedPackageArchive {
            files: archive
                .files
                .into_iter()
                .map(|f| (f.relative_path, f.content))
                .collect(),
        };

        RegistryHttpClient::publish(
            &self.config.default_registry,
            &creds.token,
            &meta,
            &pub_archive,
        )?;

        println!(
            "   Published {} v{} to {}",
            meta.name, meta.version, self.config.default_registry
        );
        Ok(())
    }

    pub fn yank_package(&self, name: &str, version: &str) -> Result<(), CompilerError> {
        if self.offline {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Cannot yank package in offline mode",
            )));
        }

        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' before yanking.",
            ))
        })?;

        RegistryHttpClient::yank(&self.config.default_registry, &creds.token, name, version)?;
        println!(
            "   Yanked {} v{} from {}",
            name, version, self.config.default_registry
        );
        Ok(())
    }

    pub fn unyank_package(&self, name: &str, version: &str) -> Result<(), CompilerError> {
        if self.offline {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Cannot unyank package in offline mode",
            )));
        }

        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' before unyanking.",
            ))
        })?;

        RegistryHttpClient::unyank(&self.config.default_registry, &creds.token, name, version)?;
        println!(
            "   Unyanked {} v{} from {}",
            name, version, self.config.default_registry
        );
        Ok(())
    }

    pub fn search(&self, query: &str) -> Result<Vec<(String, String, String)>, CompilerError> {
        if !self.offline {
            if let Ok(results) = RegistryHttpClient::search(&self.config.default_registry, query) {
                return Ok(results
                    .into_iter()
                    .map(|r| (r.name, r.latest_version, r.description))
                    .collect());
            }
        }

        let cached = self.cache.list_cached()?;
        let mut results = Vec::new();
        for (name, ver) in cached {
            if name.contains(query) {
                results.push((name, ver, "Local Package Cache".to_string()));
            }
        }
        Ok(results)
    }

    pub fn get_advisories(
        &self,
        package_filter: Option<&str>,
    ) -> Result<Vec<crate::registry_server::SecurityAdvisory>, CompilerError> {
        if self.offline {
            return Ok(Vec::new());
        }
        RegistryHttpClient::get_advisories(&self.config.default_registry, package_filter)
    }

    pub fn publish_advisory(
        &self,
        advisory: &crate::registry_server::SecurityAdvisory,
    ) -> Result<(), CompilerError> {
        let creds = self.whoami()?.ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Authentication required to publish advisory. Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::publish_advisory(&self.config.default_registry, &creds.token, advisory)
    }

    pub fn get_health(&self) -> Result<crate::registry_http_client::HealthInfo, CompilerError> {
        RegistryHttpClient::get_health(&self.config.default_registry)
    }

    pub fn get_stats(&self) -> Result<crate::registry_http_client::StatsInfo, CompilerError> {
        RegistryHttpClient::get_stats(&self.config.default_registry)
    }

    pub fn get_server_whoami(
        &self,
    ) -> Result<crate::registry_http_client::WhoamiInfo, CompilerError> {
        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::whoami(&self.config.default_registry, &creds.token)
    }

    pub fn revoke_key(&self, pubkey_hex: &str, reason: Option<&str>) -> Result<(), CompilerError> {
        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::revoke_key(
            &self.config.default_registry,
            &creds.token,
            pubkey_hex,
            reason,
        )
    }

    pub fn add_owner(
        &self,
        package: &str,
        username: &str,
        role: &str,
    ) -> Result<(), CompilerError> {
        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::add_package_owner(
            &self.config.default_registry,
            &creds.token,
            package,
            username,
            role,
        )
    }

    pub fn remove_owner(&self, package: &str, username: &str) -> Result<(), CompilerError> {
        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::remove_package_owner(
            &self.config.default_registry,
            &creds.token,
            package,
            username,
        )
    }

    pub fn list_owners(
        &self,
        package: &str,
    ) -> Result<Vec<crate::registry_http_client::OwnerInfo>, CompilerError> {
        RegistryHttpClient::get_package_owners(&self.config.default_registry, package)
    }

    pub fn create_org(
        &self,
        name: &str,
        display_name: Option<&str>,
        description: Option<&str>,
    ) -> Result<crate::registry_http_client::OrgInfo, CompilerError> {
        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::create_organization(
            &self.config.default_registry,
            &creds.token,
            name,
            display_name,
            description,
        )
    }

    pub fn get_org(
        &self,
        name: &str,
    ) -> Result<crate::registry_http_client::OrgInfo, CompilerError> {
        RegistryHttpClient::get_organization(&self.config.default_registry, name)
    }

    pub fn add_org_member(
        &self,
        org: &str,
        username: &str,
        role: &str,
    ) -> Result<(), CompilerError> {
        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::add_org_member(
            &self.config.default_registry,
            &creds.token,
            org,
            username,
            role,
        )
    }

    pub fn remove_org_member(&self, org: &str, username: &str) -> Result<(), CompilerError> {
        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::remove_org_member(
            &self.config.default_registry,
            &creds.token,
            org,
            username,
        )
    }

    pub fn get_org_packages(&self, org: &str) -> Result<Vec<String>, CompilerError> {
        RegistryHttpClient::get_org_packages(&self.config.default_registry, org)
    }

    pub fn get_audit_logs(
        &self,
        actor: Option<&str>,
        action: Option<&str>,
    ) -> Result<Vec<crate::registry_http_client::AuditLogItem>, CompilerError> {
        let creds = UserCredentials::load().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "Not logged in! Run 'spm login' first.",
            ))
        })?;
        RegistryHttpClient::get_audit_logs(
            &self.config.default_registry,
            &creds.token,
            actor,
            action,
        )
    }
}

fn git_out(dir: &Path, args: &[&str]) -> String {
    std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Stage 34.6: signs the canonical attestation for a package about to be published.
pub fn package_attestation(
    pkg_dir: &Path,
    meta: &PublishedPackageMetadata,
    registry: &str,
    keypair: &salivo_common::ed25519::Ed25519Keypair,
) -> Result<crate::supply_chain::SignedAttestation, CompilerError> {
    let att = crate::supply_chain::Attestation {
        name: meta.name.clone(),
        version: meta.version.clone(),
        publisher: meta.publisher_identity.to_ascii_lowercase(),
        key_id: String::new(),
        algorithm: String::new(),
        target: "any".into(),
        artifact_kind: "package".into(),
        artifact_digest: meta.checksum.clone(),
        registry: registry.to_string(),
        provenance: crate::supply_chain::Provenance {
            source_repo: git_out(pkg_dir, &["config", "--get", "remote.origin.url"]),
            source_rev: git_out(pkg_dir, &["rev-parse", "HEAD"]),
            builder: format!("spm {}", env!("CARGO_PKG_VERSION")),
            build_command: "spm publish".into(),
            reproducible: false,
        },
        dependencies: Default::default(),
    };
    Ok(att.sign(keypair)?)
}
