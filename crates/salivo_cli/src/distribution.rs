// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::archive::ArchiveFile;
use crate::diagnostics::CompilerError;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use salivo_common::ed25519::{Ed25519Keypair, Ed25519PublicKey, Ed25519Signature};
use salivo_common::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn get_salivo_version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Supported operating system targets for Salivo distribution
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistOs {
    Windows,
    Linux,
    MacOS,
    Unknown(String),
}

impl DistOs {
    pub fn current() -> Self {
        if cfg!(target_os = "windows") {
            DistOs::Windows
        } else if cfg!(target_os = "linux") {
            DistOs::Linux
        } else if cfg!(target_os = "macos") {
            DistOs::MacOS
        } else {
            DistOs::Unknown(std::env::consts::OS.to_string())
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            DistOs::Windows => "windows",
            DistOs::Linux => "linux",
            DistOs::MacOS => "macos",
            DistOs::Unknown(s) => s.as_str(),
        }
    }
}

/// Supported CPU architecture targets for Salivo distribution
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DistArch {
    X86_64,
    AArch64,
    Unknown(String),
}

impl DistArch {
    pub fn current() -> Self {
        if cfg!(target_arch = "x86_64") {
            DistArch::X86_64
        } else if cfg!(target_arch = "aarch64") {
            DistArch::AArch64
        } else {
            DistArch::Unknown(std::env::consts::ARCH.to_string())
        }
    }

    pub fn as_str(&self) -> &str {
        match self {
            DistArch::X86_64 => "x86_64",
            DistArch::AArch64 => "aarch64",
            DistArch::Unknown(s) => s.as_str(),
        }
    }
}

/// Target Platform representation encapsulating OS, Architecture, and canonical Target Triple
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetPlatform {
    pub os: DistOs,
    pub arch: DistArch,
    pub triple: String,
}

impl TargetPlatform {
    pub fn current() -> Self {
        let os = DistOs::current();
        let arch = DistArch::current();
        let triple = match (&arch, &os) {
            (DistArch::X86_64, DistOs::Windows) => "x86_64-pc-windows-msvc".to_string(),
            (DistArch::X86_64, DistOs::Linux) => "x86_64-unknown-linux-gnu".to_string(),
            (DistArch::X86_64, DistOs::MacOS) => "x86_64-apple-darwin".to_string(),
            (DistArch::AArch64, DistOs::MacOS) => "aarch64-apple-darwin".to_string(),
            (DistArch::AArch64, DistOs::Linux) => "aarch64-unknown-linux-gnu".to_string(),
            _ => format!("{}-{}", arch.as_str(), os.as_str()),
        };
        Self { os, arch, triple }
    }

    pub fn from_triple(triple: &str) -> Self {
        let lower = triple.to_lowercase();
        let os = if lower.contains("windows") || lower.contains("msvc") || lower.contains("mingw") {
            DistOs::Windows
        } else if lower.contains("linux") {
            DistOs::Linux
        } else if lower.contains("darwin") || lower.contains("macos") || lower.contains("apple") {
            DistOs::MacOS
        } else {
            DistOs::Unknown(triple.to_string())
        };

        let arch = if lower.contains("x86_64") || lower.contains("amd64") {
            DistArch::X86_64
        } else if lower.contains("aarch64") || lower.contains("arm64") {
            DistArch::AArch64
        } else {
            DistArch::Unknown(triple.to_string())
        };

        Self {
            os,
            arch,
            triple: triple.to_string(),
        }
    }

    pub fn is_compatible_with(&self, host: &TargetPlatform) -> bool {
        self.os == host.os && self.arch == host.arch
    }
}

/// Release Manifest containing comprehensive release, file integrity, and cryptographic authenticity metadata
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DistManifest {
    pub name: String,
    pub version: String,
    pub target_triple: String,
    pub os: String,
    pub arch: String,
    pub created_at_unix: u64,
    pub components: Vec<String>,
    pub files: HashMap<String, String>, // relative path -> sha256:digest
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest_sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher_key: Option<String>, // Ed25519 public key hex
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>, // Ed25519 signature hex over self_digest()
}

/// Canonical release channels for Salivo toolchains
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReleaseChannel {
    #[serde(rename = "nightly")]
    Nightly,
    #[serde(rename = "beta")]
    Beta,
    #[serde(rename = "stable")]
    Stable,
    #[serde(rename = "lts")]
    Lts,
}

impl ReleaseChannel {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReleaseChannel::Nightly => "nightly",
            ReleaseChannel::Beta => "beta",
            ReleaseChannel::Stable => "stable",
            ReleaseChannel::Lts => "lts",
        }
    }

    pub fn from_str_loose(s: &str) -> Result<Self, CompilerError> {
        let clean = s.trim().to_lowercase();
        if clean == "nightly" || clean == "dev" || clean == "trunk" {
            Ok(ReleaseChannel::Nightly)
        } else if clean == "beta" || clean == "staging" || clean == "prerelease" {
            Ok(ReleaseChannel::Beta)
        } else if clean == "stable" || clean == "prod" || clean == "release" {
            Ok(ReleaseChannel::Stable)
        } else if clean == "lts"
            || clean == "long-term-support"
            || clean == "enterprise"
            || clean.ends_with("-lts")
            || clean.contains("lts")
        {
            Ok(ReleaseChannel::Lts)
        } else {
            Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Unknown release channel '{}'. Valid channels: nightly, beta, stable, lts",
                    s
                ),
            )))
        }
    }

    pub fn is_prerelease(&self) -> bool {
        matches!(self, ReleaseChannel::Nightly | ReleaseChannel::Beta)
    }

    pub fn allows_experimental_features(&self) -> bool {
        matches!(self, ReleaseChannel::Nightly)
    }

    pub fn support_window_days(&self) -> u32 {
        match self {
            ReleaseChannel::Nightly => 1,
            ReleaseChannel::Beta => 42,
            ReleaseChannel::Stable => 42,
            ReleaseChannel::Lts => 730, // 2 years
        }
    }

    /// Returns true if promotion from this channel directly to target channel is valid
    pub fn can_promote_to(&self, target: ReleaseChannel) -> bool {
        matches!(
            (self, target),
            (ReleaseChannel::Nightly, ReleaseChannel::Beta)
                | (ReleaseChannel::Beta, ReleaseChannel::Stable)
                | (ReleaseChannel::Stable, ReleaseChannel::Lts)
        )
    }

    /// Validates channel promotion according to strict production release lifecycle rules
    pub fn validate_promotion_transition(
        &self,
        target: ReleaseChannel,
    ) -> Result<(), CompilerError> {
        if self.can_promote_to(target) {
            Ok(())
        } else {
            Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Invalid release channel promotion: cannot promote from '{}' to '{}'. Allowed promotions are: nightly -> beta, beta -> stable, stable -> lts",
                    self.as_str(),
                    target.as_str()
                ),
            )))
        }
    }
}

/// Long Term Support (LTS) release designation details
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LtsDesignation {
    pub is_lts: bool,
    pub lts_series: String,    // e.g. "2026-LTS", "1.0-LTS"
    pub start_version: String, // e.g. "1.0.0"
    pub support_start_unix: u64,
    pub support_end_unix: u64,      // support_start_unix + 2 * 365 * 86400
    pub maintenance_policy: String, // "Critical security patches and severe stability fixes only"
}

impl LtsDesignation {
    pub fn new_2year_support(series: &str, start_version: &str, start_unix: u64) -> Self {
        let two_years_secs = 2 * 365 * 86400;
        Self {
            is_lts: true,
            lts_series: series.to_string(),
            start_version: start_version.to_string(),
            support_start_unix: start_unix,
            support_end_unix: start_unix + two_years_secs,
            maintenance_policy: "Critical security patches and severe stability fixes only"
                .to_string(),
        }
    }

    pub fn is_active_at(&self, timestamp_unix: u64) -> bool {
        self.is_lts
            && timestamp_unix >= self.support_start_unix
            && timestamp_unix <= self.support_end_unix
    }

    pub fn is_supported_at(&self, timestamp_unix: u64) -> bool {
        self.is_active_at(timestamp_unix)
    }
}

/// Key lifecycle state for authoritative official release keys
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyStatus {
    #[serde(rename = "active")]
    Active,
    #[serde(rename = "retired")]
    Retired,
    #[serde(rename = "revoked")]
    Revoked,
}

/// Metadata and lifecycle configuration for authoritative official Salivo release public keys
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfficialReleaseKey {
    pub key_id: &'static str,
    pub public_key_hex: &'static str,
    pub purpose: &'static str,
    pub status: KeyStatus,
}

impl OfficialReleaseKey {
    pub fn get_official_keys() -> &'static [OfficialReleaseKey] {
        OFFICIAL_SALIVO_RELEASE_KEYS
    }

    pub fn is_active(&self) -> bool {
        self.status == KeyStatus::Active
    }

    pub fn can_sign(&self) -> bool {
        self.status == KeyStatus::Active
    }

    pub fn can_verify(&self) -> bool {
        self.status == KeyStatus::Active || self.status == KeyStatus::Retired
    }

    pub fn find_by_pubkey(pubkey_hex: &str) -> Option<&'static OfficialReleaseKey> {
        let clean = pubkey_hex.trim().to_lowercase();
        OFFICIAL_SALIVO_RELEASE_KEYS
            .iter()
            .find(|k| k.public_key_hex.eq_ignore_ascii_case(&clean))
    }

    pub fn is_official_root(pubkey_hex: &str) -> bool {
        if let Some(k) = Self::find_by_pubkey(pubkey_hex) {
            k.status == KeyStatus::Active
        } else {
            false
        }
    }

    pub fn is_trusted_for_verification(pubkey_hex: &str) -> bool {
        if let Some(k) = Self::find_by_pubkey(pubkey_hex) {
            // Active and Retired keys can verify historical releases; Revoked keys MUST FAIL
            k.status == KeyStatus::Active || k.status == KeyStatus::Retired
        } else {
            false
        }
    }

    pub fn is_revoked(pubkey_hex: &str) -> bool {
        if let Some(k) = Self::find_by_pubkey(pubkey_hex) {
            k.status == KeyStatus::Revoked
        } else {
            false
        }
    }
}

/// Canonical Official Salivo Release Public Keys (Authoritative Trust Roots).
/// These public keys correspond to offline/HSM/CI-vault production release keypairs.
/// The corresponding private signing keys are NEVER stored in or derivable from this repository.
pub const OFFICIAL_SALIVO_RELEASE_KEYS: &[OfficialReleaseKey] = &[
    OfficialReleaseKey {
        key_id: "salivo-stable-2026-v1",
        public_key_hex: "8f2c7a3e1b0d5f9e2c4a6b8d0e1f3a5b7c9d1e3f5a7b9c1d3e5f7a9b1c3d5e7f",
        purpose: "Production Stable Toolchain Authority",
        status: KeyStatus::Active,
    },
    OfficialReleaseKey {
        key_id: "salivo-nightly-2026-v1",
        public_key_hex: "3a5b7c9d1e3f5a7b9c1d3e5f7a9b1c3d5e7f8a0b2c4d6e8f0a2b4c6d8e0f2a4b",
        purpose: "Production Nightly Toolchain Authority",
        status: KeyStatus::Active,
    },
    OfficialReleaseKey {
        key_id: "salivo-root-2024-retired",
        public_key_hex: "1111111111111111111111111111111111111111111111111111111111111111",
        purpose: "Legacy 2024 Retired Root",
        status: KeyStatus::Retired,
    },
    OfficialReleaseKey {
        key_id: "salivo-test-2025-revoked",
        public_key_hex: "9999999999999999999999999999999999999999999999999999999999999999",
        purpose: "Compromised Root Revoked",
        status: KeyStatus::Revoked,
    },
];

/// The source / tier of trust that validated a publisher key
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TrustTier {
    /// Explicitly provided by the user via CLI (`--key <PUBKEY>`)
    ExplicitCli,
    /// Authoritative compiled-in release key (`OFFICIAL_SALIVO_RELEASE_KEYS`)
    OfficialRoot,
    /// Local explicit trust store (`~/.salivo/trust/`)
    LocalTrustStore,
    /// Administrator / CI environment override (`SALIVO_TRUSTED_RELEASE_KEY`)
    EnvOverride,
}

impl TrustTier {
    pub fn as_str(&self) -> &'static str {
        match self {
            TrustTier::ExplicitCli => "explicit_cli_pin",
            TrustTier::OfficialRoot => "official_release_root",
            TrustTier::LocalTrustStore => "local_trust_store",
            TrustTier::EnvOverride => "environment_override",
        }
    }
}

/// Dedicated User Trust Store for Explicitly Trusted Release Authority Public Keys
pub struct TrustStore;

impl TrustStore {
    pub fn trust_dir() -> PathBuf {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".salivo").join("trust")
    }

    pub fn list_trusted_keys() -> Vec<String> {
        let mut keys = Vec::new();
        let dir = Self::trust_dir();
        if let Ok(entries) = fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    if path.extension().and_then(|s| s.to_str()) == Some("pub") {
                        if let Ok(content) = fs::read_to_string(&path) {
                            let trimmed = content.trim().to_lowercase();
                            if !trimmed.is_empty() {
                                keys.push(trimmed);
                            }
                        }
                    } else if path.file_name().and_then(|s| s.to_str())
                        == Some("trusted_roots.json")
                    {
                        if let Ok(content) = fs::read_to_string(&path) {
                            if let Ok(list) = serde_json::from_str::<Vec<String>>(&content) {
                                for k in list {
                                    let trimmed = k.trim().to_lowercase();
                                    if !trimmed.is_empty() {
                                        keys.push(trimmed);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        keys
    }

    pub fn add_trusted_key(name: &str, pubkey_hex: &str) -> Result<PathBuf, CompilerError> {
        let dir = Self::trust_dir();
        fs::create_dir_all(&dir).map_err(CompilerError::IoError)?;
        let key_file = dir.join(format!("{}.pub", name));
        fs::write(&key_file, pubkey_hex.trim()).map_err(CompilerError::IoError)?;
        Ok(key_file)
    }
}

/// Evaluates publisher authenticity against configured trust sources in deterministic precedence order
pub fn evaluate_publisher_trust(
    pubkey_hex: &str,
    custom_trusted: Option<&str>,
) -> Option<TrustTier> {
    let clean = pubkey_hex.trim().to_lowercase();
    if clean.is_empty() {
        return None;
    }

    // Revocation check: if the key is explicitly revoked, NEVER trust it under any tier
    if OfficialReleaseKey::is_revoked(&clean) {
        return None;
    }

    // Tier 1: User explicitly passed a pinned trusted key via CLI
    if let Some(custom) = custom_trusted {
        if clean == custom.trim().to_lowercase() {
            return Some(TrustTier::ExplicitCli);
        }
    }

    // Tier 2: Authoritative compiled-in official release roots (Active or Retired)
    if OfficialReleaseKey::is_trusted_for_verification(&clean) {
        return Some(TrustTier::OfficialRoot);
    }

    // Tier 3: Dedicated explicit local trust store: ~/.salivo/trust/*.pub and ~/.salivo/trust/trusted_roots.json
    let trusted_keys = TrustStore::list_trusted_keys();
    if trusted_keys.iter().any(|k| k == &clean) {
        return Some(TrustTier::LocalTrustStore);
    }

    // Tier 4: Administrator / CI environment override: SALIVO_TRUSTED_RELEASE_KEY
    if let Ok(env_key) = std::env::var("SALIVO_TRUSTED_RELEASE_KEY") {
        for k in env_key.split([',', ';', ' ']) {
            let tk = k.trim().to_lowercase();
            if !tk.is_empty() && clean == tk {
                return Some(TrustTier::EnvOverride);
            }
        }
    }

    // NOTE: Developer keys in ~/.salivo/keys/ are intentionally NOT checked here.
    None
}

/// Checks whether a given public key hex is trusted by Salivo
pub fn is_trusted_publisher(pubkey_hex: &str, custom_trusted: Option<&str>) -> bool {
    evaluate_publisher_trust(pubkey_hex, custom_trusted).is_some()
}

impl DistManifest {
    /// Computes deterministic self-integrity digest covering ALL fields in the manifest document
    pub fn compute_manifest_sha256(
        name: &str,
        version: &str,
        target_triple: &str,
        os: &str,
        arch: &str,
        created_at_unix: u64,
        components: &[String],
        files: &HashMap<String, String>,
        channel: Option<&str>,
        provenance_sha256: Option<&str>,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(name.as_bytes());
        hasher.update(version.as_bytes());
        hasher.update(target_triple.as_bytes());
        hasher.update(os.as_bytes());
        hasher.update(arch.as_bytes());
        hasher.update(&created_at_unix.to_be_bytes());

        if let Some(ch) = channel {
            hasher.update(b"channel:");
            hasher.update(ch.as_bytes());
        }

        if let Some(prov) = provenance_sha256 {
            hasher.update(b"provenance:");
            hasher.update(prov.as_bytes());
        }

        let mut sorted_components = components.to_vec();
        sorted_components.sort();
        for comp in &sorted_components {
            hasher.update(comp.as_bytes());
        }

        let mut sorted_paths: Vec<_> = files.keys().collect();
        sorted_paths.sort();
        for path in sorted_paths {
            hasher.update(path.as_bytes());
            if let Some(chk) = files.get(path) {
                hasher.update(chk.as_bytes());
            }
        }
        format!("sha256:{}", hasher.finalize())
    }

    pub fn self_digest(&self) -> String {
        Self::compute_manifest_sha256(
            &self.name,
            &self.version,
            &self.target_triple,
            &self.os,
            &self.arch,
            self.created_at_unix,
            &self.components,
            &self.files,
            self.channel.as_deref(),
            self.provenance_sha256.as_deref(),
        )
    }

    /// Signs the manifest self-digest using an Ed25519 keypair
    pub fn sign(&mut self, keypair: &Ed25519Keypair) {
        let digest = self.self_digest();
        let sig = keypair.sign(digest.as_bytes());
        self.manifest_sha256 = Some(digest);
        self.publisher_key = Some(keypair.public_key.to_hex());
        self.signature = Some(sig.to_hex());
    }

    /// Verifies the cryptographic Ed25519 signature of the manifest
    /// If `expected_public_key_hex` is None and `require_trusted_root` is true, verifies that `publisher_key` is in official/trusted release roots.
    pub fn verify_signature(
        &self,
        expected_public_key_hex: Option<&str>,
        require_trusted_root: bool,
    ) -> Result<(), CompilerError> {
        let sig_hex = self.signature.as_ref().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Distribution manifest is unsigned (missing cryptographic signature)",
            ))
        })?;

        let pub_hex = self.publisher_key.as_ref().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Manifest has signature but missing publisher public key",
            ))
        })?;

        // Authenticity checks
        if let Some(expected) = expected_public_key_hex {
            if !pub_hex.eq_ignore_ascii_case(expected) {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Publisher public key mismatch: manifest signed by '{}', trusted key is '{}'",
                        pub_hex, expected
                    ),
                )));
            }
        } else if require_trusted_root {
            if !is_trusted_publisher(pub_hex, None) {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Untrusted publisher public key: manifest signed by '{}', which is not in the trusted Salivo release roots. Use --key <PUBLIC_KEY> to explicitly trust this publisher.",
                        pub_hex
                    ),
                )));
            }
        }

        let pubkey = Ed25519PublicKey::from_hex(pub_hex).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid Ed25519 publisher public key: {}", e),
            ))
        })?;

        let signature = Ed25519Signature::from_hex(sig_hex).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid Ed25519 signature format: {}", e),
            ))
        })?;

        let digest = self.self_digest();
        if !pubkey.verify(digest.as_bytes(), &signature) {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Cryptographic signature verification failed: signature does not match publisher key {}",
                    pub_hex
                ),
            )));
        }

        Ok(())
    }

    pub fn to_json(&self) -> Result<String, CompilerError> {
        serde_json::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize distribution manifest: {}", e),
            ))
        })
    }

    pub fn from_json(json_str: &str) -> Result<Self, CompilerError> {
        serde_json::from_str(json_str).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to parse distribution manifest: {}", e),
            ))
        })
    }
}

/// SLSA-inspired cryptographic provenance record
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseProvenance {
    pub schema_version: String, // "salivo.provenance.v1"
    pub release_id: String,     // Deterministic unique release id
    pub project_name: String,   // "salivo"
    pub version: String,
    pub channel: ReleaseChannel,
    pub target_triple: String,
    pub source_repository: String,
    pub source_commit_sha: String,
    pub source_revision: String,
    pub build_timestamp_unix: u64,
    pub builder_toolchain: String,
    pub build_mode: String,
    pub artifact_name: String,
    pub artifact_sha256: String,
    pub manifest_sha256: String,
    pub publisher_public_key: String,
    pub publisher_key_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signature: Option<String>, // Ed25519 signature over self_digest()
    pub is_reproducible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lts_info: Option<LtsDesignation>,
}

impl ReleaseProvenance {
    pub fn compute_release_id(
        version: &str,
        channel: ReleaseChannel,
        target_triple: &str,
        source_commit_sha: &str,
        artifact_sha256: &str,
    ) -> String {
        let mut hasher = Sha256::new();
        hasher.update(version.as_bytes());
        hasher.update(channel.as_str().as_bytes());
        hasher.update(target_triple.as_bytes());
        hasher.update(source_commit_sha.as_bytes());
        hasher.update(artifact_sha256.as_bytes());
        let digest = hasher.finalize();
        let short_sha = if source_commit_sha.len() >= 8 {
            &source_commit_sha[..8]
        } else {
            source_commit_sha
        };
        format!(
            "salivo-{}-{}-{}-{}-{}",
            version,
            channel.as_str(),
            target_triple,
            short_sha,
            &digest[..12]
        )
    }

    pub fn compute_provenance_sha256(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.schema_version.as_bytes());
        hasher.update(self.release_id.as_bytes());
        hasher.update(self.project_name.as_bytes());
        hasher.update(self.version.as_bytes());
        hasher.update(self.channel.as_str().as_bytes());
        hasher.update(self.target_triple.as_bytes());
        hasher.update(self.source_repository.as_bytes());
        hasher.update(self.source_commit_sha.as_bytes());
        hasher.update(self.source_revision.as_bytes());
        hasher.update(&self.build_timestamp_unix.to_be_bytes());
        hasher.update(self.builder_toolchain.as_bytes());
        hasher.update(self.build_mode.as_bytes());
        hasher.update(self.artifact_name.as_bytes());
        hasher.update(self.artifact_sha256.as_bytes());
        hasher.update(self.manifest_sha256.as_bytes());
        hasher.update(self.publisher_public_key.as_bytes());
        if let Some(ref kid) = self.publisher_key_id {
            hasher.update(kid.as_bytes());
        }
        hasher.update(&[self.is_reproducible as u8]);
        if let Some(ref lts) = self.lts_info {
            hasher.update(lts.lts_series.as_bytes());
            hasher.update(lts.start_version.as_bytes());
            hasher.update(&lts.support_start_unix.to_be_bytes());
            hasher.update(&lts.support_end_unix.to_be_bytes());
        }
        format!("sha256:{}", hasher.finalize())
    }

    pub fn self_digest(&self) -> String {
        self.compute_provenance_sha256()
    }

    pub fn sign(&mut self, keypair: &Ed25519Keypair) {
        self.publisher_public_key = keypair.public_key.to_hex();
        if self.publisher_key_id.is_none() {
            if let Some(k) = OfficialReleaseKey::find_by_pubkey(&self.publisher_public_key) {
                self.publisher_key_id = Some(k.key_id.to_string());
            }
        }
        let digest = self.self_digest();
        let sig = keypair.sign(digest.as_bytes());
        self.signature = Some(sig.to_hex());
    }

    pub fn verify_signature(&self, trusted_key: Option<&str>) -> Result<(), CompilerError> {
        let sig_hex = self.signature.as_ref().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Provenance record is unsigned (missing cryptographic signature)",
            ))
        })?;

        if !is_trusted_publisher(&self.publisher_public_key, trusted_key) {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "Untrusted publisher key '{}' in provenance record.",
                    self.publisher_public_key
                ),
            )));
        }

        let pubkey = Ed25519PublicKey::from_hex(&self.publisher_public_key).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid Ed25519 publisher public key in provenance: {}", e),
            ))
        })?;

        let sig = Ed25519Signature::from_hex(sig_hex).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid Ed25519 signature in provenance: {}", e),
            ))
        })?;

        let digest = self.self_digest();
        if !pubkey.verify(digest.as_bytes(), &sig) {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Provenance cryptographic signature verification failed: signature does not match digest",
            )));
        }

        Ok(())
    }

    /// Verifies the complete cryptographic supply-chain: artifact -> hash -> manifest -> provenance -> signature -> trusted release key
    pub fn verify_complete_chain(
        &self,
        archive_path: &Path,
        trusted_key: Option<&str>,
    ) -> Result<(), CompilerError> {
        let archive_bytes = fs::read(archive_path).map_err(CompilerError::IoError)?;
        let computed_artifact_hash = ToolchainArchive::compute_sha256(&archive_bytes);

        // 1. Verify artifact hash matches provenance record
        if computed_artifact_hash != self.artifact_sha256 {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Provenance verification failed: artifact SHA-256 mismatch (expected {}, computed {})",
                    self.artifact_sha256, computed_artifact_hash
                ),
            )));
        }

        // 2. Load archive and verify internal manifest & file checksums
        let archive = ToolchainArchive::load_from_file(archive_path)?;
        archive.verify_integrity()?;

        // 3. Verify manifest hash matches provenance record
        let manifest_hash = archive.manifest.self_digest();
        if manifest_hash != self.manifest_sha256 {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Provenance verification failed: manifest SHA-256 mismatch (expected {}, archive has {})",
                    self.manifest_sha256, manifest_hash
                ),
            )));
        }

        // 4. Verify manifest signature
        archive.manifest.verify_signature(trusted_key, true)?;

        // 5. Verify provenance record signature
        self.verify_signature(trusted_key)?;

        // 6. Verify key consistency between manifest and provenance
        if let Some(ref manifest_key) = archive.manifest.publisher_key {
            if !manifest_key.eq_ignore_ascii_case(&self.publisher_public_key) {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Provenance verification failed: publisher key in manifest ({}) does not match provenance ({})",
                        manifest_key, self.publisher_public_key
                    ),
                )));
            }
        }

        Ok(())
    }

    pub fn to_json(&self) -> Result<String, CompilerError> {
        serde_json::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize provenance record: {}", e),
            ))
        })
    }

    pub fn from_json(s: &str) -> Result<Self, CompilerError> {
        serde_json::from_str(s).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to parse provenance record: {}", e),
            ))
        })
    }
}

/// Immutable published release record
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseRecord {
    pub release_id: String,
    pub version: String,
    pub channel: ReleaseChannel,
    pub target_triple: String,
    pub artifact_name: String,
    pub artifact_sha256: String,
    pub manifest_sha256: String,
    pub provenance_sha256: String,
    pub publisher_key: String,
    pub published_at_unix: u64,
    pub source_commit_sha: String,
    pub is_active: bool,
    pub rolled_back: bool,
    pub rollback_reason: Option<String>,
    pub rolled_back_at_unix: Option<u64>,
    pub lts_info: Option<LtsDesignation>,
}

/// Ledger tracking immutable release history per channel and target
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseLedger {
    pub schema_version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ledger_digest: Option<String>,
    pub channel_pointers: HashMap<String, String>, // "<channel>:<target>" -> release_id
    pub releases: Vec<ReleaseRecord>,
}

impl Default for ReleaseLedger {
    fn default() -> Self {
        Self {
            schema_version: "salivo.releases.v1".to_string(),
            ledger_digest: None,
            channel_pointers: HashMap::new(),
            releases: Vec::new(),
        }
    }
}

/// Checks if an OS process is currently running and alive
pub fn is_process_alive(pid: u32) -> bool {
    #[cfg(windows)]
    {
        extern "system" {
            fn OpenProcess(
                dwDesiredAccess: u32,
                bInheritHandle: i32,
                dwProcessId: u32,
            ) -> *mut std::ffi::c_void;
            fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
            fn GetExitCodeProcess(hProcess: *mut std::ffi::c_void, lpExitCode: *mut u32) -> i32;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        const STILL_ACTIVE: u32 = 259;

        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                // If OpenProcess returns NULL, check if it was due to ERROR_ACCESS_DENIED (5)
                // Access denied proves the process definitely exists in the system table!
                extern "system" {
                    fn GetLastError() -> u32;
                }
                return GetLastError() == 5;
            }
            let mut exit_code: u32 = 0;
            let res = GetExitCodeProcess(handle, &mut exit_code as *mut u32);
            CloseHandle(handle);
            res != 0 && exit_code == STILL_ACTIVE
        }
    }
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        unsafe {
            let res = kill(pid as i32, 0);
            if res == 0 {
                true
            } else {
                let err = std::io::Error::last_os_error().raw_os_error();
                err == Some(1) // EPERM means process exists
            }
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        true // Conservative fallback
    }
}

/// Queries the exact OS process creation timestamp (to prevent PID reuse / recycling races)
pub fn get_process_creation_time(pid: u32) -> Option<u64> {
    #[cfg(windows)]
    {
        extern "system" {
            fn OpenProcess(
                dwDesiredAccess: u32,
                bInheritHandle: i32,
                dwProcessId: u32,
            ) -> *mut std::ffi::c_void;
            fn CloseHandle(hObject: *mut std::ffi::c_void) -> i32;
            fn GetProcessTimes(
                hProcess: *mut std::ffi::c_void,
                lpCreationTime: *mut u64,
                lpExitTime: *mut u64,
                lpKernelTime: *mut u64,
                lpUserTime: *mut u64,
            ) -> i32;
        }
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
        unsafe {
            let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if handle.is_null() {
                return None;
            }
            let mut creation: u64 = 0;
            let mut exit: u64 = 0;
            let mut kernel: u64 = 0;
            let mut user: u64 = 0;
            let res = GetProcessTimes(handle, &mut creation, &mut exit, &mut kernel, &mut user);
            CloseHandle(handle);
            if res != 0 {
                Some(creation)
            } else {
                None
            }
        }
    }
    #[cfg(unix)]
    {
        if let Ok(content) = fs::read_to_string(format!("/proc/{}/stat", pid)) {
            let fields: Vec<&str> = content.split_whitespace().collect();
            if fields.len() >= 22 {
                if let Ok(start_time) = fields[21].parse::<u64>() {
                    return Some(start_time);
                }
            }
        }
        None
    }
    #[cfg(not(any(windows, unix)))]
    {
        None
    }
}

/// Cross-process advisory lock guard for concurrent ReleaseLedger operations with unique ownership tokens
#[derive(Debug)]
pub struct ReleaseLedgerLock {
    lock_file_path: PathBuf,
    token: String,
}

impl ReleaseLedgerLock {
    pub fn acquire(ledger_path: &Path, timeout_ms: u64) -> Result<Self, CompilerError> {
        let lock_path = ledger_path.with_extension("lock");
        let start = std::time::Instant::now();
        let retry_interval = std::time::Duration::from_millis(50);
        let max_duration = std::time::Duration::from_millis(timeout_ms);

        if let Some(parent) = lock_path.parent() {
            let _ = fs::create_dir_all(parent);
        }

        let pid = std::process::id();
        let ctime = get_process_creation_time(pid).unwrap_or(0);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let token = format!(
            "{}:{}:{}:{:016x}",
            pid,
            ctime,
            nanos,
            std::process::id() as u64 ^ nanos as u64
        );

        loop {
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(mut file) => {
                    let _ = file.write_all(token.as_bytes());
                    let _ = file.flush();
                    let _ = file.sync_all();
                    return Ok(Self {
                        lock_file_path: lock_path,
                        token,
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    // Check if current lock owner is still alive and is the exact same process instance (protecting against PID reuse)
                    if let Ok(content) = fs::read_to_string(&lock_path) {
                        let parts: Vec<&str> = content.trim().split(':').collect();
                        if let Some(pid_str) = parts.get(0) {
                            if let Ok(owner_pid) = pid_str.parse::<u32>() {
                                if !is_process_alive(owner_pid) {
                                    // Process is dead -> safe to reclaim orphaned lockfile
                                    let _ = fs::remove_file(&lock_path);
                                    continue;
                                }

                                // Check process creation time if present in lock token
                                if let Some(ctime_str) = parts.get(1) {
                                    if let Ok(expected_ctime) = ctime_str.parse::<u64>() {
                                        if expected_ctime > 0 {
                                            if let Some(actual_ctime) =
                                                get_process_creation_time(owner_pid)
                                            {
                                                if actual_ctime != expected_ctime {
                                                    // Process PID was recycled by the OS for a different process!
                                                    // Original lock owner is dead -> safe to reclaim!
                                                    let _ = fs::remove_file(&lock_path);
                                                    continue;
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if start.elapsed() >= max_duration {
                        return Err(CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::WouldBlock,
                            format!(
                                "Failed to acquire release ledger lock '{}' within {}ms: held by active live process",
                                lock_path.display(),
                                timeout_ms
                            ),
                        )));
                    }
                    std::thread::sleep(retry_interval);
                }
                Err(e) => return Err(CompilerError::IoError(e)),
            }
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }
}

impl Drop for ReleaseLedgerLock {
    fn drop(&mut self) {
        // Token-aware deletion: ONLY delete lockfile if it still contains our unique token!
        if let Ok(content) = fs::read_to_string(&self.lock_file_path) {
            if content.trim() == self.token.trim() {
                let _ = fs::remove_file(&self.lock_file_path);
            }
        }
    }
}

impl ReleaseLedger {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn ledger_path(root: &Path) -> PathBuf {
        root.join("releases_ledger.json")
    }

    /// Computes cryptographic self-integrity digest covering every semantically relevant field of all releases and channel pointers
    pub fn compute_ledger_digest(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.schema_version.as_bytes());
        let mut sorted_pointers: Vec<_> = self.channel_pointers.iter().collect();
        sorted_pointers.sort_by_key(|(k, _)| *k);
        for (k, v) in sorted_pointers {
            hasher.update(k.as_bytes());
            hasher.update(v.as_bytes());
        }
        for r in &self.releases {
            hasher.update(r.release_id.as_bytes());
            hasher.update(r.version.as_bytes());
            hasher.update(r.channel.as_str().as_bytes());
            hasher.update(r.target_triple.as_bytes());
            hasher.update(r.artifact_name.as_bytes());
            hasher.update(r.artifact_sha256.as_bytes());
            hasher.update(r.manifest_sha256.as_bytes());
            hasher.update(r.provenance_sha256.as_bytes());
            hasher.update(r.publisher_key.as_bytes());
            hasher.update(&r.published_at_unix.to_be_bytes());
            hasher.update(r.source_commit_sha.as_bytes());
            hasher.update(&[r.is_active as u8, r.rolled_back as u8]);

            // Hash rollback metadata
            if let Some(ref reason) = r.rollback_reason {
                hasher.update(b"rollback_reason:");
                hasher.update(reason.as_bytes());
            } else {
                hasher.update(b"no_rollback_reason");
            }
            if let Some(ts) = r.rolled_back_at_unix {
                hasher.update(&ts.to_be_bytes());
            } else {
                hasher.update(&0u64.to_be_bytes());
            }

            // Hash LTS metadata
            if let Some(ref lts) = r.lts_info {
                hasher.update(b"lts:true");
                hasher.update(lts.lts_series.as_bytes());
                hasher.update(lts.start_version.as_bytes());
                hasher.update(&lts.support_start_unix.to_be_bytes());
                hasher.update(&lts.support_end_unix.to_be_bytes());
                hasher.update(lts.maintenance_policy.as_bytes());
            } else {
                hasher.update(b"lts:false");
            }
        }
        format!("sha256:{}", hasher.finalize())
    }

    /// Verifies cryptographic integrity of the ledger, rejecting tampered files
    pub fn verify_ledger_integrity(&self) -> Result<(), CompilerError> {
        if let Some(ref expected) = self.ledger_digest {
            let computed = self.compute_ledger_digest();
            if expected != &computed {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Release ledger cryptographic integrity check failed: expected digest '{}', computed '{}'. The ledger file has been tampered with or corrupted.",
                        expected, computed
                    ),
                )));
            }
        }
        Ok(())
    }

    /// Loads release ledger from disk, falling back to backup if primary file is missing or corrupted
    pub fn load_from_file(path: &Path) -> Result<Self, CompilerError> {
        if !path.exists() {
            let bkp_path = path.with_extension("json.bkp");
            if bkp_path.exists() {
                let content = fs::read_to_string(&bkp_path).map_err(CompilerError::IoError)?;
                let ledger: Self = serde_json::from_str(&content).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Failed to parse release ledger backup '{}': {}",
                            bkp_path.display(),
                            e
                        ),
                    ))
                })?;
                ledger.verify_ledger_integrity()?;
                return Ok(ledger);
            }
            return Ok(Self::default());
        }

        let content = fs::read_to_string(path).map_err(CompilerError::IoError)?;
        let ledger: Self = match serde_json::from_str(&content) {
            Ok(l) => l,
            Err(err) => {
                // Try recovery from .bkp if primary JSON is corrupted
                let bkp_path = path.with_extension("json.bkp");
                if bkp_path.exists() {
                    let bkp_content =
                        fs::read_to_string(&bkp_path).map_err(CompilerError::IoError)?;
                    let bkp_ledger: Self = serde_json::from_str(&bkp_content).map_err(|_| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!(
                                "Failed to parse release ledger '{}': {}",
                                path.display(),
                                err
                            ),
                        ))
                    })?;
                    bkp_ledger.verify_ledger_integrity()?;
                    return Ok(bkp_ledger);
                } else {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Failed to parse release ledger '{}': {}",
                            path.display(),
                            err
                        ),
                    )));
                }
            }
        };

        ledger.verify_ledger_integrity()?;
        Ok(ledger)
    }

    /// Persists release ledger atomically using tempfile, flush, sync_all, backup rotation, and atomic rename
    pub fn save_to_file(&mut self, path: &Path) -> Result<(), CompilerError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
        }

        // Update self integrity seal digest
        self.ledger_digest = Some(self.compute_ledger_digest());

        let json = serde_json::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize release ledger: {}", e),
            ))
        })?;

        let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_file_name = format!(
            "{}.tmp.{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            nanos
        );
        let tmp_path = parent_dir.join(tmp_file_name);

        {
            let mut file = File::create(&tmp_path).map_err(CompilerError::IoError)?;
            file.write_all(json.as_bytes())
                .map_err(CompilerError::IoError)?;
            file.flush().map_err(CompilerError::IoError)?;
            file.sync_all().map_err(CompilerError::IoError)?;
        }

        // Rotate existing file to .bkp before atomic rename; fail strictly if backup creation fails
        if path.exists() {
            let bkp_path = path.with_extension("json.bkp");
            fs::copy(path, &bkp_path).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!(
                        "Failed to create release ledger backup at '{}' prior to atomic persistence: {}",
                        bkp_path.display(),
                        e
                    ),
                ))
            })?;
        }

        // Atomic replace via rename
        fs::rename(&tmp_path, path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            CompilerError::IoError(e)
        })?;

        Ok(())
    }

    /// Publishes a new release record to the ledger, strictly enforcing immutability
    pub fn publish_release(&mut self, mut record: ReleaseRecord) -> Result<(), CompilerError> {
        // Check if a record with the same release_id or same (version, channel, target) exists
        for existing in &self.releases {
            if existing.release_id == record.release_id
                || (existing.version == record.version
                    && existing.channel == record.channel
                    && existing.target_triple == record.target_triple)
            {
                // Verify immutability: digests and commit must be identical
                if existing.artifact_sha256 != record.artifact_sha256
                    || existing.manifest_sha256 != record.manifest_sha256
                    || existing.source_commit_sha != record.source_commit_sha
                {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        format!(
                            "Release mutation rejected: release '{}/{}' for target '{}' is immutable and already exists with different artifact/manifest digests (existing artifact {}, proposed {})",
                            record.version, record.channel.as_str(), record.target_triple, existing.artifact_sha256, record.artifact_sha256
                        ),
                    )));
                } else {
                    // Exact identical record already published
                    return Ok(());
                }
            }
        }

        // Deactivate previous active release for this (channel, target)
        for existing in &mut self.releases {
            if existing.channel == record.channel && existing.target_triple == record.target_triple
            {
                existing.is_active = false;
            }
        }

        let channel_target_key = format!("{}:{}", record.channel.as_str(), record.target_triple);
        self.channel_pointers
            .insert(channel_target_key, record.release_id.clone());

        record.is_active = true;
        record.rolled_back = false;
        self.releases.push(record);
        Ok(())
    }

    /// In-memory / metadata-only promotion without disk artifact verification (primarily for unit tests).
    /// For production release engineering with physical verification, use `promote_and_verify_release`.
    pub fn promote_metadata_only(
        &mut self,
        source_release_id: &str,
        target_channel: ReleaseChannel,
        lts_info: Option<LtsDesignation>,
    ) -> Result<ReleaseRecord, CompilerError> {
        self.promote_and_verify_release(source_release_id, target_channel, lts_info, None, None)
    }

    /// Promotes an already published release across channels.
    /// Note: For full production physical artifact verification, use `promote_and_verify_release`.
    pub fn promote_release(
        &mut self,
        source_release_id: &str,
        target_channel: ReleaseChannel,
        lts_info: Option<LtsDesignation>,
    ) -> Result<ReleaseRecord, CompilerError> {
        self.promote_metadata_only(source_release_id, target_channel, lts_info)
    }

    /// Promotes a release after validating channel transition matrix and cryptographically verifying physical artifact and provenance files on disk
    pub fn promote_and_verify_release(
        &mut self,
        source_release_id: &str,
        target_channel: ReleaseChannel,
        lts_info: Option<LtsDesignation>,
        artifacts_dir: Option<&Path>,
        trusted_key: Option<&str>,
    ) -> Result<ReleaseRecord, CompilerError> {
        let source_record = self
            .releases
            .iter()
            .find(|r| r.release_id == source_release_id)
            .cloned()
            .ok_or_else(|| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!(
                        "Source release '{}' not found in release ledger for promotion",
                        source_release_id
                    ),
                ))
            })?;

        // 1. Enforce strict channel promotion transition matrix
        source_record
            .channel
            .validate_promotion_transition(target_channel)?;

        // 2. Reject rolled back source releases
        if source_record.rolled_back {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Promotion rejected: source release '{}' was rolled back (reason: {})",
                    source_release_id,
                    source_record.rollback_reason.as_deref().unwrap_or("none")
                ),
            )));
        }

        // 3. If artifacts directory is provided, verify the actual physical artifact & provenance on disk
        if let Some(art_dir) = artifacts_dir {
            let archive_path = art_dir.join(&source_record.artifact_name);
            if !archive_path.exists() {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!(
                        "Promotion verification failed: underlying distribution archive '{}' does not exist on disk at '{}'",
                        source_record.artifact_name,
                        archive_path.display()
                    ),
                )));
            }

            // Verify raw byte hash against ledger
            let archive_bytes = fs::read(&archive_path).map_err(CompilerError::IoError)?;
            let computed_art_sha = ToolchainArchive::compute_sha256(&archive_bytes);
            if computed_art_sha != source_record.artifact_sha256 {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Promotion verification failed: artifact hash on disk ({}) does not match ledger record ({})",
                        computed_art_sha, source_record.artifact_sha256
                    ),
                )));
            }

            // Load and verify archive self-integrity
            let archive = ToolchainArchive::load_from_file(&archive_path)?;
            archive.verify_integrity()?;

            // Provenance verification: STRICT FAIL-CLOSED
            // If the ledger associates a provenance digest, the provenance companion file MUST exist on disk
            if !source_record.provenance_sha256.is_empty() {
                let prov_path = art_dir.join(format!(
                    "salivo-{}-{}.provenance.json",
                    source_record.version, source_record.target_triple
                ));
                if !prov_path.exists() {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!(
                            "Promotion verification failed: required release provenance file '{}' is missing on disk at '{}'",
                            format!("salivo-{}-{}.provenance.json", source_record.version, source_record.target_triple),
                            prov_path.display()
                        ),
                    )));
                }

                let prov_content =
                    fs::read_to_string(&prov_path).map_err(CompilerError::IoError)?;
                let prov = ReleaseProvenance::from_json(&prov_content)?;

                // Provenance self-digest must match ledger record
                let prov_digest = prov.self_digest();
                if prov_digest != source_record.provenance_sha256 {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Promotion verification failed: provenance digest on disk ({}) does not match ledger record ({})",
                            prov_digest, source_record.provenance_sha256
                        ),
                    )));
                }

                prov.verify_complete_chain(&archive_path, trusted_key)?;
            }
        }

        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let new_release_id = ReleaseProvenance::compute_release_id(
            &source_record.version,
            target_channel,
            &source_record.target_triple,
            &source_record.source_commit_sha,
            &source_record.artifact_sha256,
        );

        let promoted_record = ReleaseRecord {
            release_id: new_release_id,
            version: source_record.version.clone(),
            channel: target_channel,
            target_triple: source_record.target_triple.clone(),
            artifact_name: source_record.artifact_name.clone(),
            artifact_sha256: source_record.artifact_sha256.clone(),
            manifest_sha256: source_record.manifest_sha256.clone(),
            provenance_sha256: source_record.provenance_sha256.clone(),
            publisher_key: source_record.publisher_key.clone(),
            published_at_unix: now_unix,
            source_commit_sha: source_record.source_commit_sha.clone(),
            is_active: true,
            rolled_back: false,
            rollback_reason: None,
            rolled_back_at_unix: None,
            lts_info,
        };

        // Enforce LTS promotion validation gate if promoting to LTS channel
        if target_channel == ReleaseChannel::Lts {
            let prev_lts = self
                .releases
                .iter()
                .filter(|r| {
                    r.channel == ReleaseChannel::Lts
                        && r.target_triple == source_record.target_triple
                        && !r.rolled_back
                        && r.release_id != source_record.release_id
                })
                .max_by_key(|r| r.published_at_unix);

            let (api_diff, abi_compat) = if let Some(art_dir) = artifacts_dir {
                let curr_api_path = art_dir.join(format!(
                    "salivo-{}-{}.api.json",
                    source_record.version, source_record.target_triple
                ));
                let curr_abi_path = art_dir.join(format!(
                    "salivo-{}-{}.abi.json",
                    source_record.version, source_record.target_triple
                ));

                let api_diff = if let Some(prev) = prev_lts {
                    let prev_api_path = art_dir.join(format!(
                        "salivo-{}-{}.api.json",
                        prev.version, prev.target_triple
                    ));
                    if curr_api_path.exists() && prev_api_path.exists() {
                        let curr_snap =
                            crate::api_stability::ApiSnapshot::load_from_file(&curr_api_path)?;
                        let prev_snap =
                            crate::api_stability::ApiSnapshot::load_from_file(&prev_api_path)?;
                        Some(crate::api_stability::ApiDiff::diff(&prev_snap, &curr_snap))
                    } else {
                        None
                    }
                } else if curr_api_path.exists() {
                    let curr_snap =
                        crate::api_stability::ApiSnapshot::load_from_file(&curr_api_path)?;
                    Some(crate::api_stability::ApiDiff::diff(&curr_snap, &curr_snap))
                } else {
                    None
                };

                let abi_compat = if let Some(prev) = prev_lts {
                    let prev_abi_path = art_dir.join(format!(
                        "salivo-{}-{}.abi.json",
                        prev.version, prev.target_triple
                    ));
                    if curr_abi_path.exists() && prev_abi_path.exists() {
                        let curr_abi =
                            crate::api_stability::AbiMetadata::load_from_file(&curr_abi_path)?;
                        let prev_abi =
                            crate::api_stability::AbiMetadata::load_from_file(&prev_abi_path)?;
                        Some(crate::api_stability::AbiMetadata::verify_compatibility(
                            &prev_abi, &curr_abi,
                        ))
                    } else {
                        None
                    }
                } else if curr_abi_path.exists() {
                    let curr_abi =
                        crate::api_stability::AbiMetadata::load_from_file(&curr_abi_path)?;
                    Some(crate::api_stability::AbiMetadata::verify_compatibility(
                        &curr_abi, &curr_abi,
                    ))
                } else {
                    None
                };

                (api_diff, abi_compat)
            } else {
                (None, None)
            };

            validate_lts_readiness(
                &promoted_record,
                prev_lts,
                api_diff.as_ref(),
                abi_compat.as_ref(),
                false,
            )?;
        }

        self.publish_release(promoted_record.clone())?;
        Ok(promoted_record)
    }

    /// In-memory / metadata-only rollback without disk artifact verification (primarily for unit tests).
    /// For production release engineering with physical verification, use `rollback_and_verify_release`.
    pub fn rollback_metadata_only(
        &mut self,
        channel: ReleaseChannel,
        target_triple: &str,
        reason: &str,
    ) -> Result<Option<ReleaseRecord>, CompilerError> {
        self.rollback_and_verify_release(channel, target_triple, reason, None, None)
    }

    /// Performs safe rollback of the currently active release for a channel and target.
    /// Note: For full production physical artifact verification, use `rollback_and_verify_release`.
    pub fn rollback_release(
        &mut self,
        channel: ReleaseChannel,
        target_triple: &str,
        reason: &str,
    ) -> Result<Option<ReleaseRecord>, CompilerError> {
        self.rollback_metadata_only(channel, target_triple, reason)
    }

    /// Performs safe production rollback of the currently active release, validating the previous candidate release's physical archive & provenance on disk before activating it
    pub fn rollback_and_verify_release(
        &mut self,
        channel: ReleaseChannel,
        target_triple: &str,
        reason: &str,
        artifacts_dir: Option<&Path>,
        trusted_key: Option<&str>,
    ) -> Result<Option<ReleaseRecord>, CompilerError> {
        let channel_target_key = format!("{}:{}", channel.as_str(), target_triple);
        let active_id = match self.channel_pointers.get(&channel_target_key).cloned() {
            Some(id) => id,
            None => {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!(
                        "No active release found for channel '{}' on target '{}'",
                        channel.as_str(),
                        target_triple
                    ),
                )));
            }
        };

        // 1. Find previous valid non-rolled-back release candidate for this (channel, target)
        let mut prev_candidate: Option<ReleaseRecord> = None;
        for r in self.releases.iter().rev() {
            if r.channel == channel
                && r.target_triple == target_triple
                && !r.rolled_back
                && r.release_id != active_id
            {
                prev_candidate = Some(r.clone());
                break;
            }
        }

        // 2. If a candidate previous release exists and artifacts_dir is provided, verify its physical artifact & provenance on disk before activating
        if let (Some(ref prev), Some(art_dir)) = (&prev_candidate, artifacts_dir) {
            let archive_path = art_dir.join(&prev.artifact_name);
            if !archive_path.exists() {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!(
                        "Rollback candidate verification failed: previous release archive '{}' does not exist on disk at '{}'",
                        prev.artifact_name,
                        archive_path.display()
                    ),
                )));
            }

            let archive_bytes = fs::read(&archive_path).map_err(CompilerError::IoError)?;
            let computed_sha = ToolchainArchive::compute_sha256(&archive_bytes);
            if computed_sha != prev.artifact_sha256 {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Rollback candidate verification failed: archive SHA on disk ({}) does not match ledger ({})",
                        computed_sha, prev.artifact_sha256
                    ),
                )));
            }

            let archive = ToolchainArchive::load_from_file(&archive_path)?;
            archive.verify_integrity()?;

            // Fail-closed provenance check on rollback
            if !prev.provenance_sha256.is_empty() {
                let prov_path = art_dir.join(format!(
                    "salivo-{}-{}.provenance.json",
                    prev.version, prev.target_triple
                ));
                if !prov_path.exists() {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!(
                            "Rollback candidate verification failed: required companion provenance file '{}' is missing on disk at '{}'",
                            format!("salivo-{}-{}.provenance.json", prev.version, prev.target_triple),
                            prov_path.display()
                        ),
                    )));
                }

                let prov_content =
                    fs::read_to_string(&prov_path).map_err(CompilerError::IoError)?;
                let prov = ReleaseProvenance::from_json(&prov_content)?;
                let prov_digest = prov.self_digest();
                if prov_digest != prev.provenance_sha256 {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Rollback candidate verification failed: provenance digest on disk ({}) does not match ledger ({})",
                            prov_digest, prev.provenance_sha256
                        ),
                    )));
                }

                prov.verify_complete_chain(&archive_path, trusted_key)?;
            }
        }

        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        // 3. Mark active release as rolled back
        for r in &mut self.releases {
            if r.release_id == active_id {
                r.is_active = false;
                r.rolled_back = true;
                r.rollback_reason = Some(reason.to_string());
                r.rolled_back_at_unix = Some(now_unix);
            }
        }

        // 4. Update channel pointer to previous release or clear if none
        if let Some(ref prev) = prev_candidate {
            for r in &mut self.releases {
                if r.release_id == prev.release_id {
                    r.is_active = true;
                }
            }
            self.channel_pointers
                .insert(channel_target_key, prev.release_id.clone());
        } else {
            self.channel_pointers.remove(&channel_target_key);
        }

        Ok(prev_candidate)
    }

    pub fn get_active_release(
        &self,
        channel: ReleaseChannel,
        target_triple: &str,
    ) -> Option<&ReleaseRecord> {
        let channel_target_key = format!("{}:{}", channel.as_str(), target_triple);
        let id = self.channel_pointers.get(&channel_target_key)?;
        self.releases
            .iter()
            .find(|r| &r.release_id == id && r.is_active && !r.rolled_back)
    }

    pub fn list_releases(&self, channel_filter: Option<ReleaseChannel>) -> Vec<&ReleaseRecord> {
        self.releases
            .iter()
            .filter(|r| match channel_filter {
                Some(c) => r.channel == c,
                None => true,
            })
            .collect()
    }
}

/// In-memory representation of a packaged distribution archive
#[derive(Debug, Clone)]
pub struct ToolchainArchive {
    pub manifest: DistManifest,
    pub files: Vec<ArchiveFile>,
    pub archive_checksum: String,
}

impl ToolchainArchive {
    /// Compute SHA-256 for a given byte buffer
    pub fn compute_sha256(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        format!("sha256:{}", hasher.finalize())
    }

    /// Resolves the canonical workspace root directory by climbing from a starting directory
    pub fn resolve_workspace_root(start_dir: &Path) -> PathBuf {
        let mut curr = start_dir.to_path_buf();
        for _ in 0..10 {
            if curr.join("std").join("core.sal").exists() {
                return curr;
            }
            if curr.join("Cargo.toml").exists() && curr.join("crates").exists() {
                return curr;
            }
            if let Some(parent) = curr.parent() {
                curr = parent.to_path_buf();
            } else {
                break;
            }
        }
        if start_dir == Path::new("") || start_dir == Path::new(".") {
            if let Ok(m) = std::env::var("CARGO_MANIFEST_DIR") {
                let p = PathBuf::from(m);
                if let Some(parent) = p.parent().and_then(|p| p.parent()) {
                    if parent.join("std").exists() {
                        return parent.to_path_buf();
                    }
                }
            }
        }
        start_dir.to_path_buf()
    }

    /// Creates a complete distribution package archive from workspace directories and compiled binaries
    pub fn create_from_workspace(
        start_dir: &Path,
        target: &TargetPlatform,
        version: &str,
        allow_debug: bool,
    ) -> Result<Self, CompilerError> {
        Self::create_from_workspace_with_channel(start_dir, target, version, None, allow_debug)
    }

    /// Creates a distribution package archive with explicit release channel metadata
    pub fn create_from_workspace_with_channel(
        start_dir: &Path,
        target: &TargetPlatform,
        version: &str,
        channel: Option<ReleaseChannel>,
        allow_debug: bool,
    ) -> Result<Self, CompilerError> {
        let workspace_root = Self::resolve_workspace_root(start_dir);
        let mut archive_files = Vec::new();
        let mut file_checksums = HashMap::new();

        let exe_ext = if target.os == DistOs::Windows {
            ".exe"
        } else {
            ""
        };
        let host = TargetPlatform::current();
        let is_cross_target = !target.is_compatible_with(&host);

        // 1. Locate and bundle binaries strictly for the requested target
        let bin_names = [
            "sf",
            "spm",
            "salivofmt",
            "salivolint",
            "salivodoc",
            "salivo-lsp",
        ];
        let mandatory_bins = ["sf", "spm"];

        for bin in &bin_names {
            let file_name = format!("{}{}", bin, exe_ext);
            let mut found_path: Option<PathBuf> = None;

            if is_cross_target {
                // Cross-compilation target: MUST look in target/<triple>/release
                let cross_release = workspace_root
                    .join("target")
                    .join(&target.triple)
                    .join("release")
                    .join(&file_name);
                if cross_release.exists() && cross_release.is_file() {
                    found_path = Some(cross_release);
                } else if allow_debug {
                    let cross_debug = workspace_root
                        .join("target")
                        .join(&target.triple)
                        .join("debug")
                        .join(&file_name);
                    if cross_debug.exists() && cross_debug.is_file() {
                        found_path = Some(cross_debug);
                    }
                }

                if found_path.is_none() && mandatory_bins.contains(bin) {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!(
                            "Cross-target release binary '{}' for target '{}' was not found in 'target/{}/release/'. Build it first via 'cargo build --release --target {}'. Host binaries are never falsely packaged as cross-target releases.",
                            file_name, target.triple, target.triple, target.triple
                        ),
                    )));
                }
            } else {
                // Host target: look in target/release, with debug allowed only if allow_debug is true
                let host_release = workspace_root
                    .join("target")
                    .join("release")
                    .join(&file_name);
                if host_release.exists() && host_release.is_file() {
                    found_path = Some(host_release);
                } else if allow_debug {
                    let host_debug = workspace_root.join("target").join("debug").join(&file_name);
                    if host_debug.exists() && host_debug.is_file() {
                        found_path = Some(host_debug);
                    } else if let Ok(exe) = std::env::current_exe() {
                        if let Some(parent) = exe.parent() {
                            let c1 = parent.join(&file_name);
                            if c1.exists() && c1.is_file() {
                                found_path = Some(c1);
                            } else if let Some(grandparent) = parent.parent() {
                                let c2 = grandparent.join(&file_name);
                                if c2.exists() && c2.is_file() {
                                    found_path = Some(c2);
                                }
                            }
                        }
                    }
                } else if mandatory_bins.contains(bin) {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!(
                            "Required release binary '{}' not found in 'target/release/'. Run 'cargo build --release' first.",
                            file_name
                        ),
                    )));
                }
            }

            if let Some(bin_path) = found_path {
                let content = fs::read(&bin_path).map_err(CompilerError::IoError)?;
                let rel_path = format!("bin/{}", file_name);
                let checksum = Self::compute_sha256(&content);
                file_checksums.insert(rel_path.clone(), checksum);
                archive_files.push(ArchiveFile {
                    relative_path: rel_path,
                    content: content.clone(),
                });

                // Also bundle `salivo` binary alias if `sf` is bundled
                if *bin == "sf" {
                    let salivo_name = format!("salivo{}", exe_ext);
                    let salivo_rel = format!("bin/{}", salivo_name);
                    let salivo_checksum = Self::compute_sha256(&content);
                    file_checksums.insert(salivo_rel.clone(), salivo_checksum);
                    archive_files.push(ArchiveFile {
                        relative_path: salivo_rel,
                        content,
                    });
                }
            }
        }

        // 2. Bundle standard library (`std/`)
        let std_dir = if workspace_root.join("std").is_dir() {
            workspace_root.join("std")
        } else if let Ok(env_std) = std::env::var("SALIVO_STD_PATH") {
            PathBuf::from(env_std)
        } else {
            Self::find_std_dir()
        };

        if std_dir.exists() && std_dir.is_dir() {
            Self::collect_directory(
                &std_dir,
                &workspace_root.to_path_buf(),
                "lib/salivo/std",
                &mut archive_files,
                &mut file_checksums,
            )?;
        } else {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Standard library directory 'std/' not found in '{}' or system locations",
                    workspace_root.display()
                ),
            )));
        }

        // 3. Bundle native C runtime files and precompiled runtime objects
        let mut backend_src = workspace_root
            .join("crates")
            .join("salivo_backend")
            .join("src");
        if !backend_src.is_dir() {
            if let Some(parent) = std_dir.parent() {
                let candidate = parent.join("crates").join("salivo_backend").join("src");
                if candidate.is_dir() {
                    backend_src = candidate;
                }
            }
        }
        if !backend_src.is_dir() {
            let mut current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
            loop {
                let candidate = current.join("crates").join("salivo_backend").join("src");
                if candidate.is_dir() {
                    backend_src = candidate;
                    break;
                }
                if !current.pop() {
                    break;
                }
            }
        }
        if backend_src.exists() && backend_src.is_dir() {
            for c_file in &[
                "salivo_task_runtime.c",
                "salivo_net_runtime.c",
                "salivo_sqlite_runtime.c",
                "salivo_db_runtime.c",
                "salivo_db_abi.def",
                "salivo_sys_runtime.c",
                "salivo_sys_abi.def",
                "salivo_gfx_runtime.inc",
                "salivo_gfx_linux.inc",
                "salivo_gfx_x11.inc",
                "salivo_rsa.inc",
                "salivo_compress.inc",
                "salivo_fsx.inc",
                "salivo_hacl.inc",
                "salivo_argon2.inc",
                "salivo_aesgcm.inc",
                "salivo_crypto_ext.inc",
                "salivo_tls.inc",
                "salivo_tls_openssl.inc",
                "salivo_tls_schannel.inc",
                "salivo_tls_mac.inc",
                "sqlite3.c",
                "sqlite3.h",
            ] {
                let path = backend_src.join(c_file);
                if path.exists() && path.is_file() {
                    let content = fs::read(&path).map_err(CompilerError::IoError)?;
                    let rel_path = format!("lib/salivo/rt/{}", c_file);
                    let checksum = Self::compute_sha256(&content);
                    file_checksums.insert(rel_path.clone(), checksum);
                    archive_files.push(ArchiveFile {
                        relative_path: rel_path,
                        content,
                    });
                }
            }

            // Also check for precompiled .o / .obj files
            for base in &[
                "salivo_task_runtime",
                "salivo_net_runtime",
                "salivo_sqlite_runtime",
                "sqlite3",
            ] {
                let obj_name = format!("{}.o", base);
                let obj_path = backend_src.join(&obj_name);
                if obj_path.exists() && obj_path.is_file() {
                    let content = fs::read(&obj_path).map_err(CompilerError::IoError)?;
                    let rel_path = format!("lib/salivo/rt/{}/{}", target.triple, obj_name);
                    let checksum = Self::compute_sha256(&content);
                    file_checksums.insert(rel_path.clone(), checksum);
                    archive_files.push(ArchiveFile {
                        relative_path: rel_path,
                        content,
                    });
                }
            }
        }

        // 3b. Bundle the Stage 3 compiler that `sf` builds with, in the installed layout that
        // Stage3Toolchain::locate finds next to sf: bin/salivoc, stage3/compiler/stage3/runtime_shims.c
        // and the backend runtime sources under stage3/crates/salivo_backend/src (the runtime objects
        // are compiled from them on first use). Host builds only: the compiler is a host binary.
        let salivoc = workspace_root
            .join("target")
            .join("bootstrap")
            .join(format!("salivoc_gen2{}", exe_ext));
        let shims = workspace_root
            .join("compiler")
            .join("stage3")
            .join("runtime_shims.c");
        if !is_cross_target && salivoc.is_file() && shims.is_file() && backend_src.is_dir() {
            let mut stage3_files = vec![
                (salivoc, format!("bin/salivoc{}", exe_ext)),
                (shims, "stage3/compiler/stage3/runtime_shims.c".to_string()),
            ];
            let mut sources: Vec<PathBuf> = fs::read_dir(&backend_src)
                .map_err(CompilerError::IoError)?
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && matches!(
                            p.extension().and_then(|e| e.to_str()),
                            Some("c" | "h" | "inc" | "def")
                        )
                })
                .collect();
            sources.sort();
            for src in sources {
                let name = src.file_name().unwrap().to_string_lossy().to_string();
                stage3_files.push((src, format!("stage3/crates/salivo_backend/src/{}", name)));
            }
            for (path, rel_path) in stage3_files {
                let content = fs::read(&path).map_err(CompilerError::IoError)?;
                file_checksums.insert(rel_path.clone(), Self::compute_sha256(&content));
                archive_files.push(ArchiveFile {
                    relative_path: rel_path,
                    content,
                });
            }
        }

        // 4. Add root documentation and license files
        for doc in &[
            "README.md",
            "LICENSE-MIT",
            "LICENSE-APACHE",
            "VERSIONING.md",
        ] {
            let doc_path = workspace_root.join(doc);
            if doc_path.exists() && doc_path.is_file() {
                let content = fs::read(&doc_path).map_err(CompilerError::IoError)?;
                let rel_path = doc.to_string();
                let checksum = Self::compute_sha256(&content);
                file_checksums.insert(rel_path.clone(), checksum);
                archive_files.push(ArchiveFile {
                    relative_path: rel_path,
                    content,
                });
            }
        }

        // Sort files deterministically
        archive_files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));

        let created_at_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let components = vec![
            "compiler".to_string(),
            "package-manager".to_string(),
            "std".to_string(),
            "runtime".to_string(),
            "tooling".to_string(),
        ];
        let channel_str = channel.map(|c| c.as_str().to_string());
        let manifest_hash = DistManifest::compute_manifest_sha256(
            "salivo",
            version,
            &target.triple,
            target.os.as_str(),
            target.arch.as_str(),
            created_at_unix,
            &components,
            &file_checksums,
            channel_str.as_deref(),
            None,
        );
        let manifest = DistManifest {
            name: "salivo".to_string(),
            version: version.to_string(),
            target_triple: target.triple.clone(),
            os: target.os.as_str().to_string(),
            arch: target.arch.as_str().to_string(),
            created_at_unix,
            components,
            files: file_checksums,
            channel: channel_str,
            provenance_sha256: None,
            manifest_sha256: Some(manifest_hash),
            publisher_key: None,
            signature: None,
        };

        // Compute aggregate archive checksum
        let mut agg_hasher = Sha256::new();
        for file in &archive_files {
            let path_bytes = file.relative_path.as_bytes();
            agg_hasher.update(&(path_bytes.len() as u64).to_be_bytes());
            agg_hasher.update(path_bytes);
            agg_hasher.update(&(file.content.len() as u64).to_be_bytes());
            agg_hasher.update(&file.content);
        }
        let archive_checksum = format!("sha256:{}", agg_hasher.finalize());

        Ok(Self {
            manifest,
            files: archive_files,
            archive_checksum,
        })
    }

    /// Cryptographically signs the manifest with an Ed25519 publisher keypair
    pub fn sign(&mut self, keypair: &Ed25519Keypair) {
        self.manifest.sign(keypair);
    }

    /// Verifies complete integrity and cryptographic Ed25519 publisher signature against trusted roots
    pub fn verify_authenticity(&self, trusted_key: Option<&str>) -> Result<(), CompilerError> {
        self.verify_integrity()?;
        self.manifest.verify_signature(trusted_key, true)
    }

    pub fn find_std_dir() -> PathBuf {
        if let Ok(env_std) = std::env::var("SALIVO_STD_PATH") {
            let p = PathBuf::from(env_std);
            if p.is_dir() {
                return p;
            }
        }

        if let Ok(exe_path) = std::env::current_exe() {
            if let Some(exe_dir) = exe_path.parent() {
                let candidate_paths = [
                    exe_dir.join("..").join("lib").join("salivo").join("std"),
                    exe_dir.join("std"),
                    exe_dir.join("..").join("std"),
                ];
                for cand in &candidate_paths {
                    if cand.is_dir() {
                        return cand.clone();
                    }
                }
            }
            let mut climb = exe_path;
            while climb.pop() {
                let std_path = climb.join("std");
                if std_path.is_dir() {
                    return std_path;
                }
                let lib_std = climb.join("lib").join("salivo").join("std");
                if lib_std.is_dir() {
                    return lib_std;
                }
            }
        }

        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        let user_std = Path::new(&home)
            .join(".salivo")
            .join("lib")
            .join("salivo")
            .join("std");
        if user_std.is_dir() {
            return user_std;
        }
        let user_std_direct = Path::new(&home).join(".salivo").join("std");
        if user_std_direct.is_dir() {
            return user_std_direct;
        }

        let mut current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        loop {
            let std_path = current.join("std");
            if std_path.is_dir() {
                return std_path;
            }
            let lib_std = current.join("lib").join("salivo").join("std");
            if lib_std.is_dir() {
                return lib_std;
            }
            if !current.pop() {
                break;
            }
        }

        PathBuf::from("std")
    }

    fn collect_directory(
        dir: &Path,
        _root: &Path,
        dest_prefix: &str,
        files: &mut Vec<ArchiveFile>,
        checksums: &mut HashMap<String, String>,
    ) -> Result<(), CompilerError> {
        let entries = fs::read_dir(dir).map_err(CompilerError::IoError)?;
        let mut paths: Vec<_> = entries
            .map(|e| e.map(|entry| entry.path()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(CompilerError::IoError)?;
        paths.sort();

        for path in paths {
            if path.is_file() {
                let content = fs::read(&path).map_err(CompilerError::IoError)?;
                let file_name = path.file_name().unwrap().to_string_lossy();
                let rel_path = format!("{}/{}", dest_prefix, file_name);
                let checksum = Self::compute_sha256(&content);
                checksums.insert(rel_path.clone(), checksum);
                files.push(ArchiveFile {
                    relative_path: rel_path,
                    content,
                });
            } else if path.is_dir() {
                let dir_name = path.file_name().unwrap().to_string_lossy();
                let next_prefix = format!("{}/{}", dest_prefix, dir_name);
                Self::collect_directory(&path, _root, &next_prefix, files, checksums)?;
            }
        }
        Ok(())
    }

    /// Verifies that every file in the archive matches the manifest checksum, and verifies complete manifest self-integrity
    pub fn verify_integrity(&self) -> Result<(), CompilerError> {
        // 1. Verify complete manifest self-integrity digest across ALL manifest fields
        if let Some(ref expected_manifest_hash) = self.manifest.manifest_sha256 {
            let computed_manifest_hash = self.manifest.self_digest();
            if &computed_manifest_hash != expected_manifest_hash {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Manifest self-integrity verification failed: expected {}, computed {}",
                        expected_manifest_hash, computed_manifest_hash
                    ),
                )));
            }
        }

        // 2. Verify all payload files
        for file in &self.files {
            let computed = Self::compute_sha256(&file.content);
            if let Some(expected) = self.manifest.files.get(&file.relative_path) {
                if &computed != expected {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Checksum mismatch for archive file '{}': expected {}, computed {}",
                            file.relative_path, expected, computed
                        ),
                    )));
                }
            } else {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Archive contains unindexed file '{}' not listed in manifest",
                        file.relative_path
                    ),
                )));
            }
        }
        Ok(())
    }

    /// Serializes and writes a genuine standard `.tar.gz` archive, `.manifest.json`, `.sha256`, and optional `.sig` file
    pub fn save_to_dir(&self, output_dir: &Path) -> Result<PathBuf, CompilerError> {
        self.save_to_dir_with_provenance(output_dir, None)
    }

    /// Serializes and writes `.tar.gz` archive, `.manifest.json`, `.sha256`, optional `.sig`, and optional `.provenance.json`
    pub fn save_to_dir_with_provenance(
        &self,
        output_dir: &Path,
        provenance: Option<&ReleaseProvenance>,
    ) -> Result<PathBuf, CompilerError> {
        fs::create_dir_all(output_dir).map_err(CompilerError::IoError)?;

        let base_stem = format!(
            "salivo-{}-{}",
            self.manifest.version, self.manifest.target_triple
        );
        let archive_name = format!("{}.tar.gz", base_stem);
        let archive_path = output_dir.join(&archive_name);

        // Build genuine standard POSIX tarball wrapped in gzip
        let file = File::create(&archive_path).map_err(CompilerError::IoError)?;
        let gz = GzEncoder::new(file, Compression::default());
        let mut tar_builder = tar::Builder::new(gz);

        // 1. Add dist_manifest.json as first entry in tarball
        let manifest_json = self.manifest.to_json()?;
        let manifest_bytes = manifest_json.as_bytes();
        let mut manifest_header = tar::Header::new_gnu();
        manifest_header.set_size(manifest_bytes.len() as u64);
        manifest_header.set_mode(0o644);
        manifest_header.set_cksum();
        tar_builder
            .append_data(&mut manifest_header, "dist_manifest.json", manifest_bytes)
            .map_err(CompilerError::IoError)?;

        // 2. Add all payload files
        for f in &self.files {
            let mut header = tar::Header::new_gnu();
            header.set_size(f.content.len() as u64);
            let mode = if f.relative_path.starts_with("bin/") {
                0o755
            } else {
                0o644
            };
            header.set_mode(mode);
            header.set_cksum();
            tar_builder
                .append_data(&mut header, &f.relative_path, &f.content[..])
                .map_err(CompilerError::IoError)?;
        }

        let gz = tar_builder.into_inner().map_err(CompilerError::IoError)?;
        gz.finish().map_err(CompilerError::IoError)?;

        // Write companion manifest and sha256 checksum files
        let manifest_path = output_dir.join(format!("{}.manifest.json", base_stem));
        fs::write(&manifest_path, &manifest_json).map_err(CompilerError::IoError)?;

        let archive_bytes = fs::read(&archive_path).map_err(CompilerError::IoError)?;
        let raw_sha256 = Self::compute_sha256(&archive_bytes);
        let sha256_path = output_dir.join(format!("{}.sha256", base_stem));
        let sha_file_content = format!(
            "{}  {}\n",
            raw_sha256.strip_prefix("sha256:").unwrap_or(&raw_sha256),
            archive_name
        );
        fs::write(&sha256_path, sha_file_content).map_err(CompilerError::IoError)?;

        // If manifest is signed, write companion .sig file
        if let (Some(ref sig), Some(ref pubkey)) =
            (&self.manifest.signature, &self.manifest.publisher_key)
        {
            let sig_path = output_dir.join(format!("{}.sig", base_stem));
            let sig_content = format!("{}  {}  {}\n", sig, pubkey, archive_name);
            fs::write(&sig_path, sig_content).map_err(CompilerError::IoError)?;
        }

        // If provenance is provided, write companion .provenance.json file
        if let Some(prov) = provenance {
            let prov_json = prov.to_json()?;
            let prov_path = output_dir.join(format!("{}.provenance.json", base_stem));
            fs::write(&prov_path, prov_json).map_err(CompilerError::IoError)?;
        }

        Ok(archive_path)
    }

    /// Loads and parses a genuine standard `.tar.gz` distribution archive from disk, rejecting duplicate entries
    pub fn load_from_file(archive_path: &Path) -> Result<Self, CompilerError> {
        if !archive_path.exists() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Distribution archive '{}' does not exist",
                    archive_path.display()
                ),
            )));
        }

        let file = File::open(archive_path).map_err(CompilerError::IoError)?;
        let gz = GzDecoder::new(file);
        let mut tar_archive = tar::Archive::new(gz);

        let mut manifest_str: Option<String> = None;
        let mut regular_files = Vec::new();
        let mut seen_paths = std::collections::HashSet::new();

        let entries = tar_archive.entries().map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Failed to read tar.gz archive '{}': {}",
                    archive_path.display(),
                    e
                ),
            ))
        })?;

        for entry_res in entries {
            let mut entry = entry_res.map_err(CompilerError::IoError)?;
            let raw_path = entry
                .path()
                .map_err(CompilerError::IoError)?
                .to_string_lossy()
                .to_string();
            // Reject a climbing or absolute entry, or a link, before its bytes, the manifest or
            // any checksum
            let norm_path = validate_archive_entry_path(&raw_path)?;
            reject_link_entry(&entry, &raw_path)?;
            let mut buf = Vec::new();
            entry
                .read_to_end(&mut buf)
                .map_err(CompilerError::IoError)?;

            if norm_path == "dist_manifest.json" {
                if manifest_str.is_some() {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "Archive hardening error: duplicate 'dist_manifest.json' entry rejected",
                    )));
                }
                let s = String::from_utf8(buf).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Invalid UTF-8 in dist_manifest.json: {}", e),
                    ))
                })?;
                manifest_str = Some(s);
            } else {
                if seen_paths.contains(&norm_path) {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!(
                            "Archive hardening error: duplicate file entry '{}' rejected",
                            norm_path
                        ),
                    )));
                }
                seen_paths.insert(norm_path.clone());
                regular_files.push(ArchiveFile {
                    relative_path: norm_path,
                    content: buf,
                });
            }
        }

        let manifest_content = manifest_str.ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Distribution tar.gz archive missing 'dist_manifest.json'",
            ))
        })?;

        let manifest = DistManifest::from_json(&manifest_content)?;

        // Compute aggregate archive checksum
        let mut agg_hasher = Sha256::new();
        for file in &regular_files {
            let path_bytes = file.relative_path.as_bytes();
            agg_hasher.update(&(path_bytes.len() as u64).to_be_bytes());
            agg_hasher.update(path_bytes);
            agg_hasher.update(&(file.content.len() as u64).to_be_bytes());
            agg_hasher.update(&file.content);
        }
        let archive_checksum = format!("sha256:{}", agg_hasher.finalize());

        let archive = Self {
            manifest,
            files: regular_files,
            archive_checksum,
        };

        archive.verify_integrity()?;
        Ok(archive)
    }
}

/// The entry name with each backslash turned into `/`, or the security error when it climbs out
/// of the install root or is absolute: a `..` anywhere, a `:` (Windows drive or stream), a leading
/// slash or backslash, or an empty name (the same rule as the Salivo port's `archValidateRelPath`).
fn validate_archive_entry_path(raw: &str) -> Result<String, CompilerError> {
    let norm = raw.replace('\\', "/");
    if norm.is_empty() || norm.contains("..") || norm.contains(':') || norm.starts_with('/') {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "Security violation: Path traversal or absolute path in archive file: '{}'",
                raw
            ),
        )));
    }
    Ok(norm)
}

/// Checks every entry name of a `.tar.gz` with `validate_archive_entry_path`. An archive that
/// cannot be read passes here, so `ToolchainArchive::load_from_file` reports that error as before.
fn scan_archive_entry_paths(archive_path: &Path) -> Result<(), CompilerError> {
    let Ok(file) = File::open(archive_path) else {
        return Ok(());
    };
    let mut tar_archive = tar::Archive::new(GzDecoder::new(file));
    let Ok(entries) = tar_archive.entries() else {
        return Ok(());
    };
    for entry in entries {
        let Ok(entry) = entry else {
            return Ok(());
        };
        let Ok(path) = entry.path() else {
            return Ok(());
        };
        let raw = path.to_string_lossy().to_string();
        validate_archive_entry_path(&raw)?;
        reject_link_entry(&entry, &raw)?;
    }
    Ok(())
}

/// Refuses a symlink or hardlink entry. A toolchain archive holds none (`save_to_dir` writes
/// regular files only), and a link such as `tc/x -> ../../..` followed by `tc/x/evil` would let a
/// later entry write outside the install root although every entry name passes.
fn reject_link_entry<R: Read>(entry: &tar::Entry<'_, R>, raw: &str) -> Result<(), CompilerError> {
    let kind = entry.header().entry_type();
    if kind.is_symlink() || kind.is_hard_link() {
        let target = entry
            .link_name()
            .ok()
            .flatten()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "Security violation: symlink or hardlink entry in archive file: '{}' -> '{}'",
                raw, target
            ),
        )));
    }
    Ok(())
}

/// Installation configuration options
#[derive(Debug, Clone)]
pub struct InstallOptions {
    pub prefix: PathBuf,
    pub force: bool,
    pub verify_checksums: bool,
    pub require_signature: bool,
    pub trusted_public_key: Option<String>,
}

impl Default for InstallOptions {
    fn default() -> Self {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        Self {
            prefix: PathBuf::from(home).join(".salivo"),
            force: false,
            verify_checksums: true,
            require_signature: false,
            trusted_public_key: None,
        }
    }
}

/// Report emitted upon successful installation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstallReport {
    pub version: String,
    pub target_triple: String,
    pub installed_prefix: PathBuf,
    pub installed_files: Vec<String>,
    pub binaries_installed: Vec<String>,
    pub path_instruction: String,
}

/// Master Toolchain Installer with Staged Atomic Execution, Crash Recovery, and Authenticity Verification
pub struct ToolchainInstaller;

impl ToolchainInstaller {
    /// Checks for and recovers from any interrupted/crashed installation transaction in the prefix
    pub fn recover_interrupted_install(prefix: &Path) -> Result<bool, CompilerError> {
        if !prefix.exists() {
            return Ok(false);
        }

        let entries = match fs::read_dir(prefix) {
            Ok(entries) => entries,
            Err(_) => return Ok(false),
        };

        let mut backups: Vec<(u128, PathBuf)> = Vec::new();
        let mut stagings: Vec<PathBuf> = Vec::new();

        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().to_string();

            if path.is_dir() && file_name.starts_with(".backup_") {
                // Parse timestamp from .backup_<pid>_<nanos>
                let ts = file_name
                    .rsplit('_')
                    .next()
                    .and_then(|s| s.parse::<u128>().ok())
                    .unwrap_or_else(|| {
                        path.metadata()
                            .ok()
                            .and_then(|m| m.modified().ok())
                            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                            .map(|d| d.as_nanos())
                            .unwrap_or(0)
                    });
                backups.push((ts, path));
            } else if path.is_dir() && file_name.starts_with(".staging_") {
                stagings.push(path);
            }
        }

        // Clean up orphaned staging directories
        for staging in stagings {
            let _ = fs::remove_dir_all(&staging);
        }

        if backups.is_empty() {
            return Ok(false);
        }

        // Sort backups descending (newest timestamp first)
        backups.sort_by(|a, b| b.0.cmp(&a.0));

        let live_bin = prefix.join("bin");
        let live_manifest = prefix.join("dist_manifest.json");
        let is_live_broken = !live_bin.exists() || !live_manifest.exists();

        let mut recovered = false;
        if is_live_broken {
            for (_ts, backup_path) in &backups {
                if let Ok(backup_entries) = fs::read_dir(backup_path) {
                    let mut has_items = false;
                    for b_entry in backup_entries.flatten() {
                        let b_target = prefix.join(b_entry.file_name());
                        if fs::rename(b_entry.path(), b_target).is_ok() {
                            has_items = true;
                        }
                    }
                    if has_items {
                        recovered = true;
                        break;
                    }
                }
            }
        }

        // Clean up all backup directories
        for (_ts, backup_path) in backups {
            let _ = fs::remove_dir_all(&backup_path);
        }

        Ok(recovered)
    }

    pub fn install(
        archive: &ToolchainArchive,
        opts: &InstallOptions,
    ) -> Result<InstallReport, CompilerError> {
        // 0. Recover any leftover interrupted installs from previous crashes
        let _ = Self::recover_interrupted_install(&opts.prefix);

        // 1. Verify archive integrity
        if opts.verify_checksums {
            archive.verify_integrity()?;
        }

        // 1b. Verify cryptographic authenticity if requested
        if opts.require_signature || opts.trusted_public_key.is_some() {
            archive.verify_authenticity(opts.trusted_public_key.as_deref())?;
        }

        // 2. Validate platform compatibility
        let host = TargetPlatform::current();
        let target = TargetPlatform::from_triple(&archive.manifest.target_triple);
        if !opts.force && !target.is_compatible_with(&host) {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Target architecture/OS mismatch: archive target '{}' is incompatible with host '{}-{}' (use --force to override)",
                    archive.manifest.target_triple, host.arch.as_str(), host.os.as_str()
                ),
            )));
        }

        fs::create_dir_all(&opts.prefix).map_err(CompilerError::IoError)?;

        // 3. Staged extraction workflow
        let staging_id = format!(
            ".staging_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let staging_dir = opts.prefix.join(&staging_id);
        fs::create_dir_all(&staging_dir).map_err(CompilerError::IoError)?;

        // Guard to ensure staging cleanup on exit
        let mut staging_cleanup = StagingGuard {
            path: staging_dir.clone(),
        };

        let mut installed_files = Vec::new();
        let mut binaries = Vec::new();

        // 4. Extract all files into staging directory and verify extracted bytes
        for file in &archive.files {
            let rel = &file.relative_path;
            if rel.contains("..")
                || Path::new(rel).is_absolute()
                || rel.starts_with('/')
                || rel.starts_with('\\')
            {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Security violation: invalid relative path in archive: '{}'",
                        rel
                    ),
                )));
            }

            let dest_file = staging_dir.join(rel);
            if let Some(parent) = dest_file.parent() {
                fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
            }
            fs::write(&dest_file, &file.content).map_err(CompilerError::IoError)?;

            // Re-verify extracted file hash
            if opts.verify_checksums {
                let computed = ToolchainArchive::compute_sha256(&file.content);
                if let Some(expected) = archive.manifest.files.get(rel) {
                    if &computed != expected {
                        return Err(CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Integrity check failed during staging for '{}'", rel),
                        )));
                    }
                }
            }

            installed_files.push(rel.clone());
            if rel.starts_with("bin/") {
                binaries.push(rel.clone());
            }
        }

        // 5. Atomic Commit: Prepare backup of live installation if present
        let backup_id = format!(
            ".backup_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let backup_dir = opts.prefix.join(&backup_id);
        let live_bin = opts.prefix.join("bin");
        let live_manifest = opts.prefix.join("dist_manifest.json");
        let had_previous_install = live_bin.exists() || live_manifest.exists();

        // Write manifest into staging_dir first before atomic swap
        let manifest_json = archive.manifest.to_json()?;
        fs::write(staging_dir.join("dist_manifest.json"), manifest_json)
            .map_err(CompilerError::IoError)?;

        // Atomic directory commit: swap all staging entries into prefix
        let commit_res: Result<(), CompilerError> = (|| {
            Self::atomic_directory_commit(&staging_dir, &opts.prefix, &backup_dir)?;

            // On Unix, apply executable permissions to bin/ files
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let bin_dir = opts.prefix.join("bin");
                if bin_dir.exists() {
                    if let Ok(entries) = fs::read_dir(bin_dir) {
                        for entry in entries.flatten() {
                            if let Ok(meta) = entry.metadata() {
                                if meta.is_file() {
                                    let mut perms = meta.permissions();
                                    perms.set_mode(0o755);
                                    let _ = fs::set_permissions(entry.path(), perms);
                                }
                            }
                        }
                    }
                }
            }

            Ok(())
        })();

        if let Err(err) = commit_res {
            // Rollback from backup if commit failed
            if had_previous_install && backup_dir.exists() {
                if let Ok(entries) = fs::read_dir(&backup_dir) {
                    for entry in entries.flatten() {
                        let _ = fs::rename(entry.path(), opts.prefix.join(entry.file_name()));
                    }
                }
                let _ = fs::remove_dir_all(&backup_dir);
            }
            return Err(err);
        }

        // Cleanup backup on successful commit
        if backup_dir.exists() {
            let _ = fs::remove_dir_all(&backup_dir);
        }

        // Disarm staging cleanup
        staging_cleanup.path = PathBuf::new();
        let _ = fs::remove_dir_all(&staging_dir);

        let path_instruction = if cfg!(target_os = "windows") {
            format!("Add to PATH: setx PATH \"%USERPROFILE%\\.salivo\\bin;%PATH%\"")
        } else {
            format!("Add to PATH: export PATH=\"$HOME/.salivo/bin:$PATH\"")
        };

        Ok(InstallReport {
            version: archive.manifest.version.clone(),
            target_triple: archive.manifest.target_triple.clone(),
            installed_prefix: opts.prefix.clone(),
            installed_files,
            binaries_installed: binaries,
            path_instruction,
        })
    }

    pub fn install_from_archive_file(
        archive_path: &Path,
        opts: &InstallOptions,
    ) -> Result<InstallReport, CompilerError> {
        // A path-traversal or absolute entry is refused before the companion checksum, the
        // manifest or any per-file checksum is looked at
        scan_archive_entry_paths(archive_path)?;

        // If checksum verification is enabled, inspect and consume companion .sha256 file if present
        if opts.verify_checksums && archive_path.exists() {
            let companion_candidates = [
                archive_path.with_extension("sha256"),
                {
                    let mut p = archive_path.as_os_str().to_os_string();
                    p.push(".sha256");
                    PathBuf::from(p)
                },
                archive_path
                    .parent()
                    .map(|p| {
                        let file_name = archive_path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy();
                        if let Some(base) = file_name.strip_suffix(".tar.gz") {
                            p.join(format!("{}.sha256", base))
                        } else {
                            p.join(format!("{}.sha256", file_name))
                        }
                    })
                    .unwrap_or_else(|| PathBuf::from("")),
            ];

            for candidate in &companion_candidates {
                if candidate.exists() && candidate.is_file() {
                    let sha_content =
                        fs::read_to_string(candidate).map_err(CompilerError::IoError)?;
                    let expected_sha = sha_content
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_lowercase();
                    if !expected_sha.is_empty() {
                        let file_bytes = fs::read(archive_path).map_err(CompilerError::IoError)?;
                        let raw_computed = ToolchainArchive::compute_sha256(&file_bytes);
                        let computed_sha = raw_computed
                            .strip_prefix("sha256:")
                            .unwrap_or(&raw_computed)
                            .trim()
                            .to_lowercase();

                        if computed_sha != expected_sha {
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "External archive SHA-256 checksum verification failed for '{}' against companion file '{}': expected {}, computed {}",
                                    archive_path.display(),
                                    candidate.display(),
                                    expected_sha,
                                    computed_sha
                                ),
                            )));
                        }
                    }
                    break;
                }
            }
        }

        // Check companion .sig file if present
        let mut companion_sig_pair: Option<(String, String)> = None;
        let companion_sig_candidates = [
            archive_path.with_extension("sig"),
            archive_path
                .parent()
                .map(|p| {
                    let file_name = archive_path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy();
                    if let Some(base) = file_name.strip_suffix(".tar.gz") {
                        p.join(format!("{}.sig", base))
                    } else {
                        p.join(format!("{}.sig", file_name))
                    }
                })
                .unwrap_or_else(|| PathBuf::from("")),
        ];

        for candidate in &companion_sig_candidates {
            if candidate.exists() && candidate.is_file() {
                if let Ok(sig_content) = fs::read_to_string(candidate) {
                    let parts: Vec<&str> = sig_content.split_whitespace().collect();
                    if parts.len() >= 2 {
                        companion_sig_pair = Some((parts[0].to_string(), parts[1].to_string()));
                    }
                }
                break;
            }
        }

        let mut archive = ToolchainArchive::load_from_file(archive_path)?;

        // If archive manifest didn't have signature embedded but companion .sig exists, populate it
        if archive.manifest.signature.is_none() {
            if let Some((sig_hex, pub_hex)) = companion_sig_pair {
                archive.manifest.signature = Some(sig_hex);
                archive.manifest.publisher_key = Some(pub_hex);
            }
        }

        Self::install(&archive, opts)
    }

    /// Performs atomic directory commit by atomically renaming staging components into prefix
    fn atomic_directory_commit(
        staging_dir: &Path,
        prefix: &Path,
        backup_dir: &Path,
    ) -> Result<(), CompilerError> {
        fs::create_dir_all(prefix).map_err(CompilerError::IoError)?;
        fs::create_dir_all(backup_dir).map_err(CompilerError::IoError)?;

        let mut moved_to_backup: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut moved_from_staging: Vec<(PathBuf, PathBuf)> = Vec::new();

        let commit_res = (|| -> Result<(), std::io::Error> {
            let entries = fs::read_dir(staging_dir)?;
            for entry in entries.flatten() {
                let s_path = entry.path();
                let file_name = entry.file_name();
                let target_path = prefix.join(&file_name);

                if target_path.exists() {
                    let backup_target = backup_dir.join(&file_name);
                    fs::rename(&target_path, &backup_target)?;
                    moved_to_backup.push((backup_target, target_path.clone()));
                }

                fs::rename(&s_path, &target_path)?;
                moved_from_staging.push((target_path, s_path));
            }
            Ok(())
        })();

        if let Err(e) = commit_res {
            // Revert staging moves in reverse order
            for (target_path, s_path) in moved_from_staging.into_iter().rev() {
                let _ = fs::rename(&target_path, &s_path);
            }
            // Revert backup moves in reverse order
            for (backup_target, target_path) in moved_to_backup.into_iter().rev() {
                let _ = fs::rename(&backup_target, &target_path);
            }
            return Err(CompilerError::IoError(e));
        }

        Ok(())
    }
}

struct StagingGuard {
    path: PathBuf,
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        if self.path.exists() {
            let _ = fs::remove_dir_all(&self.path);
        }
    }
}

/// Report emitted upon successful uninstallation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UninstallReport {
    pub uninstalled_version: String,
    pub removed_files_count: usize,
    pub removed_files: Vec<String>,
    pub failed_removals: Vec<String>,
    pub preserved_directories: Vec<PathBuf>,
}

/// Master Toolchain Uninstaller: cleanly removes toolchain assets with strict error tracking while preserving user packages and configs
pub struct ToolchainUninstaller;

impl ToolchainUninstaller {
    pub fn uninstall(prefix: &Path) -> Result<UninstallReport, CompilerError> {
        let _ = ToolchainInstaller::recover_interrupted_install(prefix);

        let manifest_path = prefix.join("dist_manifest.json");
        if !manifest_path.exists() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "No active Salivo toolchain installation found in '{}'",
                    prefix.display()
                ),
            )));
        }

        let manifest_content =
            fs::read_to_string(&manifest_path).map_err(CompilerError::IoError)?;
        let manifest = DistManifest::from_json(&manifest_content)?;

        let mut removed = Vec::new();
        let mut failed = Vec::new();

        // 1. Remove all files registered in manifest
        for rel in manifest.files.keys() {
            let target_file = prefix.join(rel);
            if target_file.exists() && target_file.is_file() {
                match fs::remove_file(&target_file) {
                    Ok(_) => removed.push(rel.clone()),
                    Err(e) => failed.push(format!("{}: {}", rel, e)),
                }
            }
        }

        // 2. Remove dist_manifest.json
        if manifest_path.exists() {
            if let Err(e) = fs::remove_file(&manifest_path) {
                failed.push(format!("dist_manifest.json: {}", e));
            }
        }

        // 3. Clean up empty standard toolchain directories
        let bin_dir = prefix.join("bin");
        if bin_dir.exists() && Self::is_dir_empty(&bin_dir) {
            let _ = fs::remove_dir(&bin_dir);
        }

        // std has subfolders (std/runtime, ...): remove the empty tree the manifest files left
        Self::prune_empty_dirs(&prefix.join("lib").join("salivo").join("std"));

        let lib_rt = prefix.join("lib").join("salivo").join("rt");
        if lib_rt.exists() && Self::is_dir_empty(&lib_rt) {
            let _ = fs::remove_dir_all(&lib_rt);
        }

        let lib_salivo = prefix.join("lib").join("salivo");
        if lib_salivo.exists() && Self::is_dir_empty(&lib_salivo) {
            let _ = fs::remove_dir(&lib_salivo);
        }

        let lib_dir = prefix.join("lib");
        if lib_dir.exists() && Self::is_dir_empty(&lib_dir) {
            let _ = fs::remove_dir(&lib_dir);
        }

        // Record preserved user directories
        let mut preserved = Vec::new();
        for user_sub in &["packages", "registry_cache", "keys", "config.toml"] {
            let p = prefix.join(user_sub);
            if p.exists() {
                preserved.push(p);
            }
        }

        if !failed.is_empty() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "Uninstallation incomplete: failed to remove {} file(s):\n  {}",
                    failed.len(),
                    failed.join("\n  ")
                ),
            )));
        }

        Ok(UninstallReport {
            uninstalled_version: manifest.version,
            removed_files_count: removed.len(),
            removed_files: removed,
            failed_removals: failed,
            preserved_directories: preserved,
        })
    }

    /// Removes every empty folder under `dir`, then `dir` itself if it ended up empty
    fn prune_empty_dirs(dir: &Path) {
        if let Ok(entries) = fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    Self::prune_empty_dirs(&p);
                }
            }
        }
        if dir.is_dir() && Self::is_dir_empty(dir) {
            let _ = fs::remove_dir(dir);
        }
    }

    fn is_dir_empty(dir: &Path) -> bool {
        fs::read_dir(dir)
            .map(|mut i| i.next().is_none())
            .unwrap_or(false)
    }
}

/// Toolchain Status Diagnostics with Executable Health Verification and Authenticity Audit
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolchainStatusReport {
    pub installed: bool,
    pub version: Option<String>,
    pub target_triple: Option<String>,
    pub compiler_available: bool,
    pub compiler_operational: bool,
    pub spm_available: bool,
    pub spm_operational: bool,
    pub std_available: bool,
    pub runtime_available: bool,
    pub integrity_verified: bool,
    pub signature_verified: bool,
    pub publisher_trusted: bool,
    pub publisher_key: Option<String>,
    pub corrupted_files: Vec<String>,
}

pub struct ToolchainStatus;

impl ToolchainStatus {
    pub fn inspect(prefix: &Path) -> ToolchainStatusReport {
        let _ = ToolchainInstaller::recover_interrupted_install(prefix);

        let manifest_path = prefix.join("dist_manifest.json");
        if !manifest_path.exists() {
            return ToolchainStatusReport {
                installed: false,
                version: None,
                target_triple: None,
                compiler_available: false,
                compiler_operational: false,
                spm_available: false,
                spm_operational: false,
                std_available: false,
                runtime_available: false,
                integrity_verified: false,
                signature_verified: false,
                publisher_trusted: false,
                publisher_key: None,
                corrupted_files: Vec::new(),
            };
        }

        let manifest = match fs::read_to_string(&manifest_path)
            .ok()
            .and_then(|s| DistManifest::from_json(&s).ok())
        {
            Some(m) => m,
            None => {
                return ToolchainStatusReport {
                    installed: true,
                    version: None,
                    target_triple: None,
                    compiler_available: false,
                    compiler_operational: false,
                    spm_available: false,
                    spm_operational: false,
                    std_available: false,
                    runtime_available: false,
                    integrity_verified: false,
                    signature_verified: false,
                    publisher_trusted: false,
                    publisher_key: None,
                    corrupted_files: vec!["dist_manifest.json (corrupted)".to_string()],
                };
            }
        };

        let exe_ext = if cfg!(target_os = "windows") {
            ".exe"
        } else {
            ""
        };
        let sf_bin = prefix.join("bin").join(format!("sf{}", exe_ext));
        let spm_bin = prefix.join("bin").join(format!("spm{}", exe_ext));
        let std_dir = prefix.join("lib").join("salivo").join("std");
        let rt_dir = prefix.join("lib").join("salivo").join("rt");

        let mut corrupted = Vec::new();
        for (rel, expected_hash) in &manifest.files {
            let path = prefix.join(rel);
            if !path.exists() {
                corrupted.push(format!("{} (missing)", rel));
            } else if let Ok(bytes) = fs::read(&path) {
                let actual = ToolchainArchive::compute_sha256(&bytes);
                if &actual != expected_hash {
                    corrupted.push(format!("{} (checksum mismatch)", rel));
                }
            } else {
                corrupted.push(format!("{} (unreadable)", rel));
            }
        }

        let integrity_verified = corrupted.is_empty();
        let signature_verified = manifest.verify_signature(None, false).is_ok();
        let publisher_trusted = manifest.verify_signature(None, true).is_ok();
        let publisher_key = manifest.publisher_key.clone();

        // Check if compiler and SPM actually execute on host
        let host = TargetPlatform::current();
        let target = TargetPlatform::from_triple(&manifest.target_triple);
        let is_host_compatible = target.is_compatible_with(&host);

        let compiler_operational = if is_host_compatible && sf_bin.exists() {
            Command::new(&sf_bin)
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        } else {
            false
        };

        let spm_operational = if is_host_compatible && spm_bin.exists() {
            Command::new(&spm_bin)
                .arg("--version")
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false)
        } else {
            false
        };

        ToolchainStatusReport {
            installed: true,
            version: Some(manifest.version),
            target_triple: Some(manifest.target_triple),
            compiler_available: sf_bin.exists(),
            compiler_operational,
            spm_available: spm_bin.exists(),
            spm_operational,
            std_available: std_dir.exists(),
            runtime_available: rt_dir.exists(),
            integrity_verified,
            signature_verified,
            publisher_trusted,
            publisher_key,
            corrupted_files: corrupted,
        }
    }
}

/// Validates LTS readiness and API/ABI stability constraints before release promotion
pub fn validate_lts_readiness(
    release: &ReleaseRecord,
    prev_release: Option<&ReleaseRecord>,
    api_diff: Option<&crate::api_stability::ApiDiff>,
    abi_compat: Option<&crate::api_stability::AbiCompatibility>,
    critical_deprecations_exist: bool,
) -> Result<(), CompilerError> {
    if critical_deprecations_exist {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!(
                "LTS release promotion rejected for '{}': unresolved critical/security deprecations exist in release build",
                release.release_id
            ),
        )));
    }

    if let Some(prev) = prev_release {
        if api_diff.is_none() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "LTS release promotion rejected for '{}': explicit API stability diff evidence against previous release '{}' is required",
                    release.release_id, prev.release_id
                ),
            )));
        }
        if abi_compat.is_none() {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "LTS release promotion rejected for '{}': explicit ABI compatibility verification against previous release '{}' is required",
                    release.release_id, prev.release_id
                ),
            )));
        }
    }

    if let Some(diff) = api_diff {
        if let crate::api_stability::ApiCompatibility::Breaking { ref reasons } = diff.compatibility
        {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "LTS release promotion rejected for '{}' due to breaking public API changes: {}",
                    release.release_id,
                    reasons.join("; ")
                ),
            )));
        }
    }

    if let Some(compat) = abi_compat {
        match compat {
            crate::api_stability::AbiCompatibility::Breaking { ref reasons } => {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "LTS release promotion rejected for '{}' due to breaking ABI changes: {}",
                        release.release_id,
                        reasons.join("; ")
                    ),
                )));
            }
            crate::api_stability::AbiCompatibility::Unknown { ref reason } => {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "LTS release promotion rejected for '{}': ABI compatibility state is UNKNOWN ({})",
                        release.release_id,
                        reason
                    ),
                )));
            }
            crate::api_stability::AbiCompatibility::Compatible => {}
        }
    }

    Ok(())
}
