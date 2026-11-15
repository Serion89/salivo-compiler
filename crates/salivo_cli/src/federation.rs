// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Stage 34.11: Ecosystem Scale & Federation
//! Production-grade federation engine providing:
//! 1. Registry Identity & Capabilities (RFC 4122 v5 UUID + Ed25519 Authority Key)
//! 2. Sequence-Chained Merkle Replication Journal (`ReplicationEvent` & `ReplicationJournal`)
//! 3. Resumable Mirror Synchronization with Persistent Checkpoints (`MirrorSyncEngine` & `MirrorSyncCheckpoint`)
//! 4. Mirror Health Monitoring, Geographic Locality Scoring, and Automatic Failover (`FederatedRegistryClient`)

use crate::diagnostics::CompilerError;
use crate::distribution::ReleaseRecord;
use crate::registry_server::{PublishedPackageMetadata, SecurityAdvisory};
use salivo_common::ed25519::{Ed25519Keypair, Ed25519PublicKey, Ed25519Signature};
use salivo_common::sha256::Sha256;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Maximum time a SingleFlight follower will wait before giving up
const SINGLE_FLIGHT_TIMEOUT: Duration = Duration::from_secs(300);

pub const FEDERATION_PROTOCOL_VERSION: &str = "salivo.federation.v1";

/// Role of a registry instance within the federated ecosystem
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RegistryRole {
    /// Authoritative source of truth for packages, versions, ownership, and releases
    Authoritative,
    /// Read-only replicating mirror caching and serving authoritative data
    Mirror,
}

impl RegistryRole {
    pub fn as_str(&self) -> &'static str {
        match self {
            RegistryRole::Authoritative => "authoritative",
            RegistryRole::Mirror => "mirror",
        }
    }
}

/// Cryptographic and endpoint identity of a registry or mirror
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RegistryIdentity {
    /// Unique stable identifier (e.g. "salivo-registry-primary-us" or UUID)
    pub registry_id: String,
    /// Ed25519 public key hex of the registry signing authority
    pub public_key: String,
    /// Canonical base URL for this registry instance
    pub endpoint_url: String,
    /// Declared role (Authoritative vs Mirror)
    pub role: RegistryRole,
    /// Protocol version (e.g. "salivo.federation.v1")
    pub protocol_version: String,
    /// Geographic region (e.g. "us-east-1", "eu-central-1", "ap-southeast-1")
    pub region: String,
    /// Advertised capabilities
    pub capabilities: Vec<String>,
}

impl RegistryIdentity {
    pub fn new_authoritative(
        registry_id: impl Into<String>,
        public_key: impl Into<String>,
        endpoint_url: impl Into<String>,
        region: impl Into<String>,
    ) -> Self {
        Self {
            registry_id: registry_id.into(),
            public_key: public_key.into(),
            endpoint_url: endpoint_url.into(),
            role: RegistryRole::Authoritative,
            protocol_version: FEDERATION_PROTOCOL_VERSION.to_string(),
            region: region.into(),
            capabilities: vec![
                "packages".to_string(),
                "releases".to_string(),
                "advisories".to_string(),
                "incremental_sync".to_string(),
                "merkle_journal".to_string(),
                "single_flight_download".to_string(),
            ],
        }
    }

    pub fn new_mirror(
        registry_id: impl Into<String>,
        public_key: impl Into<String>,
        endpoint_url: impl Into<String>,
        region: impl Into<String>,
    ) -> Self {
        Self {
            registry_id: registry_id.into(),
            public_key: public_key.into(),
            endpoint_url: endpoint_url.into(),
            role: RegistryRole::Mirror,
            protocol_version: FEDERATION_PROTOCOL_VERSION.to_string(),
            region: region.into(),
            capabilities: vec![
                "packages".to_string(),
                "releases".to_string(),
                "advisories".to_string(),
                "mirror_cache".to_string(),
            ],
        }
    }

    /// Verifies protocol version compatibility
    pub fn verify_compatibility(&self) -> Result<(), CompilerError> {
        if self.protocol_version != FEDERATION_PROTOCOL_VERSION {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!(
                    "Incompatible federation protocol version: registry '{}' uses '{}', expected '{}'",
                    self.registry_id, self.protocol_version, FEDERATION_PROTOCOL_VERSION
                ),
            )));
        }
        Ok(())
    }
}

/// Type and payload of a replication event
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum ReplicationEventType {
    PackagePublished {
        metadata: PublishedPackageMetadata,
        archive_checksum: String,
        archive_size: u64,
        /// URL from which mirrors can fetch the actual package archive
        #[serde(default)]
        archive_url: String,
    },
    PackageYanked {
        name: String,
        version: String,
        reason: String,
    },
    PackageUnyanked {
        name: String,
        version: String,
    },
    PackageDeprecated {
        name: String,
        version: String,
        deprecation: crate::deprecation::PackageDeprecation,
    },
    PackageUndeprecated {
        name: String,
        version: String,
    },
    OwnershipTransferred {
        name: String,
        owners: Vec<String>,
        maintainers: Vec<String>,
    },
    AdvisoryPublished {
        advisory: SecurityAdvisory,
    },
    ReleasePublished {
        release: ReleaseRecord,
    },
    ReleaseRolledBack {
        channel: String,
        target: String,
        rolled_back_id: String,
        active_id: Option<String>,
        reason: String,
    },
}

/// A sequence-numbered, Merkle hash-chained, Ed25519-signed replication event
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ReplicationEvent {
    /// Monotonically increasing sequence number (1, 2, 3, ...)
    pub sequence_id: u64,
    /// Unique event identifier
    pub event_id: String,
    /// SHA-256 digest of the previous event (forming an unbroken cryptographic Merkle chain)
    pub prev_digest: String,
    /// Unix timestamp when the event occurred on the authoritative registry
    pub timestamp_unix: u64,
    /// Registry ID of the authoritative originator
    pub source_registry_id: String,
    /// Event type and payload
    pub payload: ReplicationEventType,
    /// Ed25519 signature over the canonical serialization of this event (excluding signature field)
    #[serde(default)]
    pub signature: Option<String>,
}

impl ReplicationEvent {
    /// Computes the deterministic canonical byte representation of the event for signing and digesting
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let mut hasher = Sha256::new();
        hasher.update(&self.sequence_id.to_be_bytes());
        hasher.update(self.event_id.as_bytes());
        hasher.update(self.prev_digest.as_bytes());
        hasher.update(&self.timestamp_unix.to_be_bytes());
        hasher.update(self.source_registry_id.as_bytes());

        let payload_json = serde_json::to_string(&self.payload).unwrap_or_default();
        hasher.update(payload_json.as_bytes());

        hasher.finalize().into_bytes()
    }

    /// Computes the SHA-256 self-digest of this event
    pub fn self_digest(&self) -> String {
        let mut hasher = Sha256::new();
        let canon = self.canonical_bytes();
        hasher.update(&canon);
        if let Some(ref sig) = self.signature {
            hasher.update(sig.as_bytes());
        }
        format!("sha256:{}", hasher.finalize())
    }

    /// Cryptographically signs the event with the authoritative registry keypair
    pub fn sign(&mut self, keypair: &Ed25519Keypair) {
        let bytes = self.canonical_bytes();
        let sig = keypair.sign(&bytes);
        self.signature = Some(sig.to_hex());
    }

    /// Cryptographically verifies the event signature against the authoritative registry public key
    pub fn verify_signature(&self, authoritative_pubkey_hex: &str) -> Result<(), CompilerError> {
        let sig_hex = self.signature.as_ref().ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Replication event #{} is unsigned", self.sequence_id),
            ))
        })?;

        let pubkey = Ed25519PublicKey::from_hex(authoritative_pubkey_hex).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid authoritative public key: {}", e),
            ))
        })?;

        let sig = Ed25519Signature::from_hex(sig_hex).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Invalid event signature hex: {}", e),
            ))
        })?;

        let bytes = self.canonical_bytes();
        if !pubkey.verify(&bytes, &sig) {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                format!(
                    "Replication event #{} cryptographic signature verification failed against authoritative key",
                    self.sequence_id
                ),
            )));
        }

        Ok(())
    }
}

/// Sequence-numbered Merkle Replication Journal stored by registries and mirrors
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReplicationJournal {
    pub schema_version: String,
    pub authoritative_registry_id: String,
    pub latest_sequence: u64,
    pub latest_digest: String,
    pub events: Vec<ReplicationEvent>,
}

impl Default for ReplicationJournal {
    fn default() -> Self {
        Self {
            schema_version: "salivo.replication_journal.v1".to_string(),
            authoritative_registry_id: "default-authority".to_string(),
            latest_sequence: 0,
            latest_digest:
                "sha256:0000000000000000000000000000000000000000000000000000000000000000"
                    .to_string(),
            events: Vec::new(),
        }
    }
}

impl ReplicationJournal {
    pub fn new(authoritative_registry_id: impl Into<String>) -> Self {
        Self {
            schema_version: "salivo.replication_journal.v1".to_string(),
            authoritative_registry_id: authoritative_registry_id.into(),
            latest_sequence: 0,
            latest_digest:
                "sha256:0000000000000000000000000000000000000000000000000000000000000000"
                    .to_string(),
            events: Vec::new(),
        }
    }

    pub fn journal_path(db_dir: &Path) -> PathBuf {
        db_dir.join("federation_journal.json")
    }

    /// Appends a new replication event to the journal, generating sequential IDs, Merkle prev_digest, and signature
    pub fn append_event(
        &mut self,
        payload: ReplicationEventType,
        keypair: &Ed25519Keypair,
    ) -> Result<ReplicationEvent, CompilerError> {
        let seq = self.latest_sequence + 1;
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let event_id = format!("evt-{}-{:016x}", seq, nanos);

        let mut event = ReplicationEvent {
            sequence_id: seq,
            event_id,
            prev_digest: self.latest_digest.clone(),
            timestamp_unix: now_unix,
            source_registry_id: self.authoritative_registry_id.clone(),
            payload,
            signature: None,
        };

        event.sign(keypair);

        let digest = event.self_digest();
        self.latest_sequence = seq;
        self.latest_digest = digest;
        self.events.push(event.clone());

        Ok(event)
    }

    /// Verifies the entire journal's Merkle hash chain and sequential integrity
    pub fn verify_chain_integrity(
        &self,
        authoritative_pubkey_hex: &str,
    ) -> Result<(), CompilerError> {
        let mut expected_prev =
            "sha256:0000000000000000000000000000000000000000000000000000000000000000".to_string();
        let mut expected_seq = 1u64;

        for event in &self.events {
            if event.sequence_id != expected_seq {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Replication journal sequence gap detected: expected seq {}, found seq {}",
                        expected_seq, event.sequence_id
                    ),
                )));
            }

            if event.prev_digest != expected_prev {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Replication journal Merkle hash chain broken at seq {}: expected prev {}, found {}",
                        event.sequence_id, expected_prev, event.prev_digest
                    ),
                )));
            }

            event.verify_signature(authoritative_pubkey_hex)?;
            expected_prev = event.self_digest();
            expected_seq += 1;
        }

        Ok(())
    }

    /// Retrieves events starting from a given sequence offset (exclusive)
    pub fn get_events_since(&self, since_seq: u64, limit: usize) -> Vec<ReplicationEvent> {
        self.events
            .iter()
            .filter(|e| e.sequence_id > since_seq)
            .take(limit)
            .cloned()
            .collect()
    }

    /// Loads replication journal from disk with backup recovery
    pub fn load_from_file(path: &Path) -> Result<Self, CompilerError> {
        if !path.exists() {
            let bkp_path = path.with_extension("json.bkp");
            if bkp_path.exists() {
                let content = fs::read_to_string(&bkp_path).map_err(CompilerError::IoError)?;
                let journal: Self = serde_json::from_str(&content).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Failed to parse replication journal backup: {}", e),
                    ))
                })?;
                return Ok(journal);
            }
            return Ok(Self::default());
        }

        let content = fs::read_to_string(path).map_err(CompilerError::IoError)?;
        let journal: Self = match serde_json::from_str(&content) {
            Ok(j) => j,
            Err(err) => {
                let bkp_path = path.with_extension("json.bkp");
                if bkp_path.exists() {
                    let bkp_content =
                        fs::read_to_string(&bkp_path).map_err(CompilerError::IoError)?;
                    serde_json::from_str(&bkp_content).map_err(|_| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Failed to parse replication journal: {}", err),
                        ))
                    })?
                } else {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Failed to parse replication journal: {}", err),
                    )));
                }
            }
        };

        Ok(journal)
    }

    /// Persists replication journal atomically with `.bkp` rotation
    pub fn save_to_file(&self, path: &Path) -> Result<(), CompilerError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
        }

        let json = serde_json::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize replication journal: {}", e),
            ))
        })?;

        let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_path = parent_dir.join(format!(
            "{}.tmp.{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            nanos
        ));

        {
            let mut file = File::create(&tmp_path).map_err(CompilerError::IoError)?;
            file.write_all(json.as_bytes())
                .map_err(CompilerError::IoError)?;
            file.flush().map_err(CompilerError::IoError)?;
            file.sync_all().map_err(CompilerError::IoError)?;
        }

        if path.exists() {
            let bkp_path = path.with_extension("json.bkp");
            fs::copy(path, &bkp_path).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!(
                        "Failed to create replication journal backup at '{}': {}",
                        bkp_path.display(),
                        e
                    ),
                ))
            })?;
        }

        fs::rename(&tmp_path, path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            CompilerError::IoError(e)
        })?;

        Ok(())
    }
}

/// Synchronization status of a mirror relative to its upstream authoritative registry
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncStatus {
    Synced,
    Lagging { lag_events: u64 },
    Syncing,
    Error { message: String },
}

/// Durable checkpoint persisted by a mirror to track replication progress
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MirrorSyncCheckpoint {
    pub upstream_registry_id: String,
    pub upstream_public_key: String,
    pub last_applied_sequence: u64,
    pub last_event_digest: String,
    pub last_sync_unix: u64,
    pub sync_status: SyncStatus,
    pub error_count: u64,
}

impl Default for MirrorSyncCheckpoint {
    fn default() -> Self {
        Self {
            upstream_registry_id: String::new(),
            upstream_public_key: String::new(),
            last_applied_sequence: 0,
            last_event_digest:
                "sha256:0000000000000000000000000000000000000000000000000000000000000000"
                    .to_string(),
            last_sync_unix: 0,
            sync_status: SyncStatus::Synced,
            error_count: 0,
        }
    }
}

impl MirrorSyncCheckpoint {
    pub fn checkpoint_path(db_dir: &Path) -> PathBuf {
        db_dir.join("mirror_checkpoint.json")
    }

    pub fn load_from_file(path: &Path) -> Result<Self, CompilerError> {
        if !path.exists() {
            let bkp = path.with_extension("json.bkp");
            if bkp.exists() {
                let content = fs::read_to_string(&bkp).map_err(CompilerError::IoError)?;
                if let Ok(cp) = serde_json::from_str::<Self>(&content) {
                    return Ok(cp);
                }
            }
            return Ok(Self::default());
        }

        let content = fs::read_to_string(path).map_err(CompilerError::IoError)?;
        let cp: Self = serde_json::from_str(&content).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to parse mirror checkpoint: {}", e),
            ))
        })?;
        Ok(cp)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), CompilerError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
        }

        let json = serde_json::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize mirror checkpoint: {}", e),
            ))
        })?;

        let parent_dir = path.parent().unwrap_or_else(|| Path::new("."));
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_path = parent_dir.join(format!(
            "{}.tmp.{}",
            path.file_name().unwrap_or_default().to_string_lossy(),
            nanos
        ));

        {
            let mut file = File::create(&tmp_path).map_err(CompilerError::IoError)?;
            file.write_all(json.as_bytes())
                .map_err(CompilerError::IoError)?;
            file.flush().map_err(CompilerError::IoError)?;
            file.sync_all().map_err(CompilerError::IoError)?;
        }

        if path.exists() {
            let bkp = path.with_extension("json.bkp");
            let _ = fs::copy(path, &bkp);
        }

        fs::rename(&tmp_path, path).map_err(|e| {
            let _ = fs::remove_file(&tmp_path);
            CompilerError::IoError(e)
        })?;

        Ok(())
    }
}

/// Mirror configuration entry
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MirrorConfig {
    pub name: String,
    pub url: String,
    pub priority: u32,
    pub region: String,
    pub enabled: bool,
}

/// Federation configuration for SPM package manager
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FederationConfig {
    pub authoritative_registry: String,
    pub authoritative_public_key: String,
    pub preferred_region: String,
    pub mirrors: Vec<MirrorConfig>,
    pub max_acceptable_lag_events: u64,
}

impl Default for FederationConfig {
    fn default() -> Self {
        Self {
            authoritative_registry: "http://127.0.0.1:8090".to_string(),
            authoritative_public_key: String::new(),
            preferred_region: "local".to_string(),
            mirrors: Vec::new(),
            max_acceptable_lag_events: 50,
        }
    }
}

impl FederationConfig {
    pub fn config_path() -> PathBuf {
        let home = std::env::var("SALIVO_HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        Path::new(&home).join(".salivo").join("federation.toml")
    }

    /// Loads federation config from an explicit file path.
    pub fn load_from_path(path: &Path) -> Result<Self, CompilerError> {
        if path.exists() {
            let content = fs::read_to_string(path).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Failed to read federation config at '{}': {}",
                        path.display(),
                        e
                    ),
                ))
            })?;
            let cfg: Self = toml::from_str(&content).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Corrupted federation config at '{}': {}. \
                         Fix or delete the file to re-initialize.",
                        path.display(),
                        e
                    ),
                ))
            })?;
            return Ok(cfg);
        }
        Ok(Self::default())
    }

    /// Loads federation config. Returns Err if the file exists but is corrupted.
    /// Only falls back to defaults if no config file exists at all.
    pub fn load() -> Result<Self, CompilerError> {
        let path = Self::config_path();
        if path.exists() {
            Self::load_from_path(&path)
        } else {
            let cfg = Self::default();
            cfg.save()?;
            Ok(cfg)
        }
    }

    pub fn save(&self) -> Result<(), CompilerError> {
        let path = Self::config_path();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
        }
        let content = toml::to_string_pretty(self).map_err(|e| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("Failed to serialize federation config: {}", e),
            ))
        })?;
        fs::write(path, content).map_err(CompilerError::IoError)?;
        Ok(())
    }
}

/// Mirror health evaluation result
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MirrorHealth {
    Healthy {
        sequence: u64,
        lag: u64,
    },
    Degraded {
        sequence: u64,
        lag: u64,
        reason: String,
    },
    Stale {
        sequence: u64,
        lag: u64,
    },
    Unavailable {
        error: String,
    },
}

/// Completion state for a single-flight download slot
#[derive(Debug, Clone)]
enum SingleFlightState {
    /// Download is still in progress
    Pending,
    /// Download completed successfully
    Completed(PathBuf),
    /// Download failed with error message
    Failed(String),
}

/// In-flight single-flight coalescing downloader to prevent duplicate parallel transfers.
/// Includes timeout protection and panic recovery to prevent infinite follower hangs.
#[derive(Default)]
pub struct SingleFlightDownloader {
    in_flight: Arc<Mutex<HashMap<String, Arc<Mutex<SingleFlightState>>>>>,
    completed: Arc<Mutex<HashMap<String, PathBuf>>>,
}

impl SingleFlightDownloader {
    pub fn new() -> Self {
        Self {
            in_flight: Arc::new(Mutex::new(HashMap::new())),
            completed: Arc::new(Mutex::new(HashMap::new())),
        }
    }

    /// Executes `download_fn` once for a given `key`, sharing the verified result across all concurrent callers.
    /// Leader panics are caught and converted to errors. Followers time out after SINGLE_FLIGHT_TIMEOUT.
    pub fn execute<F>(&self, key: &str, download_fn: F) -> Result<PathBuf, CompilerError>
    where
        F: FnOnce() -> Result<PathBuf, CompilerError> + std::panic::UnwindSafe,
    {
        // Check if already completed
        {
            let comp = self.completed.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(path) = comp.get(key) {
                return Ok(path.clone());
            }
        }

        let (cell, is_leader) = {
            let mut map = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = map.get(key) {
                (existing.clone(), false)
            } else {
                let cell = Arc::new(Mutex::new(SingleFlightState::Pending));
                map.insert(key.to_string(), cell.clone());
                (cell, true)
            }
        };

        if is_leader {
            // Wrap download_fn in catch_unwind to prevent panics from permanently blocking followers
            let res = std::panic::catch_unwind(download_fn);
            let final_result = match res {
                Ok(Ok(path)) => {
                    let mut cell_lock = cell.lock().unwrap_or_else(|e| e.into_inner());
                    *cell_lock = SingleFlightState::Completed(path.clone());
                    {
                        let mut comp = self.completed.lock().unwrap_or_else(|e| e.into_inner());
                        comp.insert(key.to_string(), path.clone());
                    }
                    Ok(path)
                }
                Ok(Err(e)) => {
                    let err_str = e.to_string();
                    let mut cell_lock = cell.lock().unwrap_or_else(|e| e.into_inner());
                    *cell_lock = SingleFlightState::Failed(err_str);
                    Err(e)
                }
                Err(_panic_payload) => {
                    let err_msg = "Single-flight download leader panicked".to_string();
                    let mut cell_lock = cell.lock().unwrap_or_else(|e| e.into_inner());
                    *cell_lock = SingleFlightState::Failed(err_msg.clone());
                    Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        err_msg,
                    )))
                }
            };
            // Remove entry from in_flight map after completion
            {
                let mut map = self.in_flight.lock().unwrap_or_else(|e| e.into_inner());
                map.remove(key);
            }
            final_result
        } else {
            // Follower thread: wait for leader to complete, with timeout
            let start = Instant::now();
            loop {
                {
                    let cell_lock = cell.lock().unwrap_or_else(|e| e.into_inner());
                    match &*cell_lock {
                        SingleFlightState::Completed(path) => return Ok(path.clone()),
                        SingleFlightState::Failed(err_msg) => {
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::Other,
                                err_msg.clone(),
                            )));
                        }
                        SingleFlightState::Pending => {} // continue waiting
                    }
                }
                if start.elapsed() > SINGLE_FLIGHT_TIMEOUT {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        format!(
                            "Single-flight download timed out after {}s waiting for key '{}'",
                            SINGLE_FLIGHT_TIMEOUT.as_secs(),
                            key
                        ),
                    )));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

/// Synchronization engine for replicating authoritative data into a mirror
pub struct MirrorSyncEngine;

impl MirrorSyncEngine {
    /// Applies a batch of incremental replication events to the local mirror state with full integrity verification
    pub fn apply_events(
        events: &[ReplicationEvent],
        authoritative_pubkey_hex: &str,
        db_dir: &Path,
        checkpoint: &mut MirrorSyncCheckpoint,
    ) -> Result<usize, CompilerError> {
        let mut applied_count = 0;

        for event in events {
            // 1. Idempotency check: Ignore already applied events
            if event.sequence_id <= checkpoint.last_applied_sequence {
                continue;
            }

            // 2. Strict sequence gap check
            if event.sequence_id != checkpoint.last_applied_sequence + 1 {
                checkpoint.sync_status = SyncStatus::Error {
                    message: format!(
                        "Replication sequence gap: expected #{}, received #{}",
                        checkpoint.last_applied_sequence + 1,
                        event.sequence_id
                    ),
                };
                checkpoint.error_count += 1;
                let _ = checkpoint.save_to_file(&MirrorSyncCheckpoint::checkpoint_path(db_dir));
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Replication sequence gap detected: expected event #{}, got #{}",
                        checkpoint.last_applied_sequence + 1,
                        event.sequence_id
                    ),
                )));
            }

            // 3. Merkle hash chain integrity check
            if event.prev_digest != checkpoint.last_event_digest {
                checkpoint.sync_status = SyncStatus::Error {
                    message: format!(
                        "Replication hash chain broken at #{}: expected prev {}, found {}",
                        event.sequence_id, checkpoint.last_event_digest, event.prev_digest
                    ),
                };
                checkpoint.error_count += 1;
                let _ = checkpoint.save_to_file(&MirrorSyncCheckpoint::checkpoint_path(db_dir));
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Replication hash chain mismatch at event #{}: expected prev {}, got {}",
                        event.sequence_id, checkpoint.last_event_digest, event.prev_digest
                    ),
                )));
            }

            // 4. Cryptographic signature verification against authoritative registry key
            event.verify_signature(authoritative_pubkey_hex)?;

            // 5. Apply event payload to mirror disk storage
            Self::apply_payload(&event.payload, db_dir)?;

            // 6. Update checkpoint
            checkpoint.last_applied_sequence = event.sequence_id;
            checkpoint.last_event_digest = event.self_digest();
            checkpoint.last_sync_unix = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            checkpoint.sync_status = SyncStatus::Synced;
            checkpoint.save_to_file(&MirrorSyncCheckpoint::checkpoint_path(db_dir))?;

            applied_count += 1;
        }

        Ok(applied_count)
    }

    /// Applies a single replication event payload to the mirror's on-disk state.
    /// All operations MUST propagate errors — a failed apply_payload prevents checkpoint advancement.
    /// Operations are idempotent: safe to replay if a previous checkpoint save failed.
    fn apply_payload(payload: &ReplicationEventType, db_dir: &Path) -> Result<(), CompilerError> {
        match payload {
            ReplicationEventType::PackagePublished {
                metadata,
                archive_checksum,
                archive_size: _,
                archive_url,
            } => {
                let pkg_ver_dir = db_dir
                    .join("packages")
                    .join(&metadata.name)
                    .join(&metadata.version);
                fs::create_dir_all(&pkg_ver_dir).map_err(CompilerError::IoError)?;

                // Write metadata atomically
                let meta_path = pkg_ver_dir.join("metadata.json");
                let meta_json = serde_json::to_string_pretty(metadata).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Failed to serialize package metadata: {}", e),
                    ))
                })?;
                crate::registry_server::atomic_write_file(&meta_path, meta_json.as_bytes())
                    .map_err(CompilerError::IoError)?;

                // FIX #4: Fetch and verify the actual package archive from the authoritative registry.
                // A mirror MUST hold the archive to serve as a package source.
                let archive_path = pkg_ver_dir.join("archive.bin");
                if !archive_url.is_empty() && !archive_path.exists() {
                    // Fetch archive from authoritative source
                    let archive_result =
                        crate::registry_http_client::RegistryHttpClient::download_archive(
                            archive_url,
                            &metadata.name,
                            &metadata.version,
                        );
                    match archive_result {
                        Ok(archive) => {
                            // Verify SHA-256 checksum of downloaded archive
                            let mut hasher = Sha256::new();
                            let mut sorted_files = archive.files.clone();
                            sorted_files.sort_by(|a, b| a.0.cmp(&b.0));
                            for (rel_path, content) in &sorted_files {
                                let path_bytes = rel_path.as_bytes();
                                hasher.update(&(path_bytes.len() as u64).to_be_bytes());
                                hasher.update(path_bytes);
                                hasher.update(&(content.len() as u64).to_be_bytes());
                                hasher.update(content);
                            }
                            let calc_checksum = format!("sha256:{}", hasher.finalize());

                            if calc_checksum != *archive_checksum {
                                // Integrity violation — abort, do NOT advance checkpoint
                                return Err(CompilerError::IoError(std::io::Error::new(
                                    std::io::ErrorKind::InvalidData,
                                    format!(
                                        "Archive checksum mismatch during replication of {} v{}: expected {}, got {}",
                                        metadata.name, metadata.version, archive_checksum, calc_checksum
                                    ),
                                )));
                            }

                            // Write each archive file atomically into the package version dir
                            for (rel_path, content) in &sorted_files {
                                let file_path = pkg_ver_dir.join(rel_path);
                                if let Some(parent) = file_path.parent() {
                                    fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
                                }
                                fs::write(&file_path, content).map_err(CompilerError::IoError)?;
                            }

                            // Write sentinel to mark archive as successfully replicated
                            fs::write(&archive_path, calc_checksum.as_bytes())
                                .map_err(CompilerError::IoError)?;
                        }
                        Err(e) => {
                            return Err(CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::Other,
                                format!(
                                    "Failed to fetch archive for {} v{} from '{}': {}",
                                    metadata.name, metadata.version, archive_url, e
                                ),
                            )));
                        }
                    }
                }

                // Update search index — propagate errors (Fix #5)
                crate::registry_server::SearchIndexStore::update_package_entry(
                    db_dir,
                    &metadata.name,
                )
                .map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        format!(
                            "Failed to update search index for '{}': {}",
                            metadata.name, e
                        ),
                    ))
                })?;
            }
            ReplicationEventType::PackageYanked {
                name,
                version,
                reason: _,
            } => {
                let meta_path = db_dir
                    .join("packages")
                    .join(name)
                    .join(version)
                    .join("metadata.json");
                if meta_path.exists() {
                    let content = fs::read_to_string(&meta_path).map_err(CompilerError::IoError)?;
                    let mut meta: PublishedPackageMetadata = serde_json::from_str(&content)
                        .map_err(|e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Failed to parse metadata for yank of {} v{}: {}",
                                    name, version, e
                                ),
                            ))
                        })?;
                    meta.is_yanked = true;
                    let json = serde_json::to_string_pretty(&meta).map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Failed to serialize yanked metadata: {}", e),
                        ))
                    })?;
                    crate::registry_server::atomic_write_file(&meta_path, json.as_bytes())
                        .map_err(CompilerError::IoError)?;
                }
                // Update search index — propagate errors
                crate::registry_server::SearchIndexStore::update_package_entry(db_dir, name)
                    .map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            format!("Failed to update search index for '{}': {}", name, e),
                        ))
                    })?;
            }
            ReplicationEventType::PackageUnyanked { name, version } => {
                let meta_path = db_dir
                    .join("packages")
                    .join(name)
                    .join(version)
                    .join("metadata.json");
                if meta_path.exists() {
                    let content = fs::read_to_string(&meta_path).map_err(CompilerError::IoError)?;
                    let mut meta: PublishedPackageMetadata = serde_json::from_str(&content)
                        .map_err(|e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Failed to parse metadata for unyank of {} v{}: {}",
                                    name, version, e
                                ),
                            ))
                        })?;
                    meta.is_yanked = false;
                    let json = serde_json::to_string_pretty(&meta).map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Failed to serialize unyanked metadata: {}", e),
                        ))
                    })?;
                    crate::registry_server::atomic_write_file(&meta_path, json.as_bytes())
                        .map_err(CompilerError::IoError)?;
                }
                // Update search index — propagate errors
                crate::registry_server::SearchIndexStore::update_package_entry(db_dir, name)
                    .map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            format!("Failed to update search index for '{}': {}", name, e),
                        ))
                    })?;
            }
            ReplicationEventType::PackageDeprecated {
                name,
                version,
                deprecation,
            } => {
                let meta_path = db_dir
                    .join("packages")
                    .join(name)
                    .join(version)
                    .join("metadata.json");
                if meta_path.exists() {
                    let content = fs::read_to_string(&meta_path).map_err(CompilerError::IoError)?;
                    let mut meta: PublishedPackageMetadata = serde_json::from_str(&content)
                        .map_err(|e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Failed to parse metadata for deprecation of {} v{}: {}",
                                    name, version, e
                                ),
                            ))
                        })?;
                    meta.deprecation = Some(deprecation.clone());
                    let json = serde_json::to_string_pretty(&meta).map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Failed to serialize deprecated metadata: {}", e),
                        ))
                    })?;
                    crate::registry_server::atomic_write_file(&meta_path, json.as_bytes())
                        .map_err(CompilerError::IoError)?;
                }
                crate::registry_server::SearchIndexStore::update_package_entry(db_dir, name)
                    .map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            format!("Failed to update search index for '{}': {}", name, e),
                        ))
                    })?;
            }
            ReplicationEventType::PackageUndeprecated { name, version } => {
                let meta_path = db_dir
                    .join("packages")
                    .join(name)
                    .join(version)
                    .join("metadata.json");
                if meta_path.exists() {
                    let content = fs::read_to_string(&meta_path).map_err(CompilerError::IoError)?;
                    let mut meta: PublishedPackageMetadata = serde_json::from_str(&content)
                        .map_err(|e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Failed to parse metadata for undeprecation of {} v{}: {}",
                                    name, version, e
                                ),
                            ))
                        })?;
                    meta.deprecation = None;
                    let json = serde_json::to_string_pretty(&meta).map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Failed to serialize undeprecated metadata: {}", e),
                        ))
                    })?;
                    crate::registry_server::atomic_write_file(&meta_path, json.as_bytes())
                        .map_err(CompilerError::IoError)?;
                }
                crate::registry_server::SearchIndexStore::update_package_entry(db_dir, name)
                    .map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            format!("Failed to update search index for '{}': {}", name, e),
                        ))
                    })?;
            }
            ReplicationEventType::OwnershipTransferred {
                name,
                owners,
                maintainers,
            } => {
                let mut owners_store = crate::registry_server::PackageOwners::load(db_dir);
                owners_store.owners.insert(name.clone(), owners.clone());
                owners_store
                    .maintainers
                    .insert(name.clone(), maintainers.clone());
                owners_store.save(db_dir).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        format!("Failed to save ownership transfer for '{}': {}", name, e),
                    ))
                })?;
            }
            ReplicationEventType::AdvisoryPublished { advisory } => {
                let mut adv_store = crate::registry_server::AdvisoriesStore::load(db_dir);
                adv_store.retain(|a| a.id != advisory.id); // Idempotent: dedup by ID
                adv_store.push(advisory.clone());
                crate::registry_server::AdvisoriesStore::save(&adv_store, db_dir).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::Other,
                        format!("Failed to save advisory '{}': {}", advisory.id, e),
                    ))
                })?;
            }
            ReplicationEventType::ReleasePublished { release } => {
                let ledger_path = db_dir.join("releases_ledger.json");
                let mut ledger = if ledger_path.exists() {
                    crate::distribution::ReleaseLedger::load_from_file(&ledger_path)?
                } else {
                    crate::distribution::ReleaseLedger::default()
                };
                // Idempotent: skip if release already exists
                let already_exists = ledger
                    .releases
                    .iter()
                    .any(|r| r.release_id == release.release_id);
                if !already_exists {
                    ledger.publish_release(release.clone()).map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::Other,
                            format!(
                                "Failed to publish replicated release '{}': {}",
                                release.release_id, e
                            ),
                        ))
                    })?;
                }
                ledger.save_to_file(&ledger_path)?;
            }
            ReplicationEventType::ReleaseRolledBack {
                channel,
                target: _,
                rolled_back_id: _,
                active_id,
                reason,
            } => {
                let ledger_path = db_dir.join("releases_ledger.json");
                let mut ledger = if ledger_path.exists() {
                    crate::distribution::ReleaseLedger::load_from_file(&ledger_path)?
                } else {
                    crate::distribution::ReleaseLedger::default()
                };
                let ch =
                    crate::distribution::ReleaseChannel::from_str_loose(channel).map_err(|e| {
                        CompilerError::IoError(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            format!("Invalid release channel '{}': {}", channel, e),
                        ))
                    })?;
                if let Some(target_id) = active_id {
                    ledger
                        .rollback_metadata_only(ch, target_id, reason)
                        .map_err(|e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::Other,
                                format!(
                                    "Failed to rollback release on channel '{}': {}",
                                    channel, e
                                ),
                            ))
                        })?;
                    ledger.save_to_file(&ledger_path)?;
                }
            }
        }
        Ok(())
    }
}

/// Client for federated package resolution and download across authoritative registries and mirrors
pub struct FederatedRegistryClient;

impl FederatedRegistryClient {
    /// Filters mirrors by health and lag, returning only those acceptable for serving.
    /// FIX #6: Enforces `max_acceptable_lag_events` — mirrors lagging beyond threshold are excluded.
    fn filter_healthy_mirrors(fed_config: &FederationConfig) -> Vec<String> {
        let mut candidates: Vec<String> = Vec::new();

        let mut sorted_mirrors = fed_config.mirrors.clone();
        sorted_mirrors.sort_by(|a, b| {
            let a_reg = a.region == fed_config.preferred_region;
            let b_reg = b.region == fed_config.preferred_region;
            if a_reg != b_reg {
                return b_reg.cmp(&a_reg);
            }
            a.priority.cmp(&b.priority)
        });

        for m in sorted_mirrors {
            if !m.enabled {
                continue;
            }
            // Check mirror health before adding to candidates
            match crate::registry_http_client::RegistryHttpClient::get_federation_health(&m.url) {
                Ok(MirrorHealth::Healthy { lag, .. }) => {
                    if lag <= fed_config.max_acceptable_lag_events {
                        candidates.push(m.url);
                    }
                    // lag exceeds threshold → skip this mirror
                }
                Ok(MirrorHealth::Degraded { lag, .. }) => {
                    if lag <= fed_config.max_acceptable_lag_events {
                        candidates.push(m.url);
                    }
                }
                Ok(MirrorHealth::Stale { .. }) | Ok(MirrorHealth::Unavailable { .. }) => {
                    // Skip stale/unavailable mirrors entirely
                }
                Err(_) => {
                    // Health check failed (network error) — skip, don't block
                }
            }
        }

        candidates
    }

    /// Resolves and fetches package metadata across mirrors with authoritative failover.
    /// Only uses mirrors that pass health/lag checks.
    pub fn get_metadata(
        fed_config: &FederationConfig,
        name: &str,
        version: &str,
    ) -> Result<PublishedPackageMetadata, CompilerError> {
        let mut candidates = Self::filter_healthy_mirrors(fed_config);

        // Authoritative registry as ultimate fallback
        if !candidates.contains(&fed_config.authoritative_registry) {
            candidates.push(fed_config.authoritative_registry.clone());
        }

        let mut last_err = None;

        for endpoint in &candidates {
            match crate::registry_http_client::RegistryHttpClient::get_metadata(
                endpoint, name, version,
            ) {
                Ok(meta) => return Ok(meta),
                Err(err) => {
                    last_err = Some(err);
                }
            }
        }

        Err(last_err.unwrap_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Package '{}' v'{}' not found across any federated registry endpoint",
                    name, version
                ),
            ))
        }))
    }

    /// Fetches package archive with in-flight deduplication, multi-mirror failover, and mandatory cryptographic verification
    pub fn download_and_install_verified(
        fed_config: &FederationConfig,
        downloader: &SingleFlightDownloader,
        cache: &crate::cache::GlobalCache,
        name: &str,
        version: &str,
        expected_checksum: Option<&str>,
        expected_signature: Option<&str>,
    ) -> Result<PathBuf, CompilerError> {
        let cache_key = format!("{}@{}", name, version);

        downloader.execute(&cache_key, || {
            // FIX #14: Always verify cache against authoritative metadata, not just caller-provided checksum
            // 1. Query metadata first — we need it for verification regardless
            let meta = Self::get_metadata(fed_config, name, version)?;
            // Stage 34.6: a mirror must serve the artifact the authoritative registry published
            if let Ok(auth) = crate::registry_http_client::RegistryHttpClient::get_metadata(
                &fed_config.authoritative_registry,
                name,
                version,
            ) {
                if let Err(e) = crate::supply_chain::check_registry_agreement(
                    &cache_key,
                    &[
                        (
                            fed_config.authoritative_registry.clone(),
                            auth.checksum.clone(),
                        ),
                        ("mirror".to_string(), meta.checksum.clone()),
                    ],
                ) {
                    crate::supply_chain::audit("registry_conflict", &cache_key, &e.to_string());
                    return Err(e.into());
                }
            }

            // 2. Check local cache with mandatory checksum verification
            if cache.has_package(name, version) {
                let pkg_dir = cache.get_package_dir(name, version);
                let mut valid = true;

                // Always verify against authoritative metadata checksum
                if let Ok(arch) = crate::archive::PackageArchive::create_from_dir(&pkg_dir) {
                    if arch.checksum != meta.checksum {
                        valid = false;
                        let _ = fs::remove_dir_all(&pkg_dir);
                    }
                } else {
                    // Can't create archive from cache → corrupted
                    valid = false;
                    let _ = fs::remove_dir_all(&pkg_dir);
                }

                // Also verify caller's expected checksum if provided
                if valid {
                    if let Some(exp_chk) = expected_checksum {
                        if exp_chk != meta.checksum {
                            valid = false;
                            let _ = fs::remove_dir_all(&pkg_dir);
                        }
                    }
                }

                if valid {
                    let _ = cache.record_access(name, version);
                    return Ok(pkg_dir);
                }
            }

            // 3. Build candidate endpoints using health-filtered mirrors (Fix #6)
            let mut candidates = Self::filter_healthy_mirrors(fed_config);
            if !candidates.contains(&fed_config.authoritative_registry) {
                candidates.push(fed_config.authoritative_registry.clone());
            }

            let mut last_err = None;
            let mut downloaded_archive = None;

            for endpoint in &candidates {
                match crate::registry_http_client::RegistryHttpClient::download_archive(
                    endpoint, name, version,
                ) {
                    Ok(arch) => {
                        downloaded_archive = Some(arch);
                        break;
                    }
                    Err(err) => {
                        last_err = Some(err);
                    }
                }
            }

            let remote_archive = downloaded_archive.ok_or_else(|| {
                last_err.unwrap_or_else(|| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!(
                            "Failed to download archive for {} v{} from all federated sources",
                            name, version
                        ),
                    ))
                })
            })?;

            // 4. Verify SHA-256 checksum across downloaded files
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
                        "Checksum mismatch on federated download! Expected {}, calculated {}",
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

            // 5. Verify Ed25519 publisher signature
            let pubkey = Ed25519PublicKey::from_hex(&meta.publisher_pubkey_hex).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Invalid publisher public key: {}", e),
                ))
            })?;

            let sig = Ed25519Signature::from_hex(&meta.signature_hex).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Invalid signature hex: {}", e),
                ))
            })?;

            if let Some(exp_sig) = expected_signature {
                if meta.signature_hex != exp_sig {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::PermissionDenied,
                        format!(
                            "Lockfile signature mismatch: expected {}, got {}",
                            exp_sig, meta.signature_hex
                        ),
                    )));
                }
            }

            if !pubkey.verify(meta.checksum.as_bytes(), &sig) {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    format!(
                        "Cryptographic signature verification failed for {} v{}",
                        name, version
                    ),
                )));
            }

            crate::supply_chain::enforce_install(
                name,
                version,
                &calc_checksum,
                meta.attestation.as_ref(),
            )?;

            // 6. Store atomically into cache
            let file_refs: Vec<(&str, &[u8])> = sorted_files
                .iter()
                .map(|(p, c)| (p.as_str(), c.as_slice()))
                .collect();
            let pkg_dir = cache.store_package(name, version, &file_refs)?;
            Ok(pkg_dir)
        })
    }
}
