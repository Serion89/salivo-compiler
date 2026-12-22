// SPDX-License-Identifier: FSL-1.1-ALv2
use salivo_common::ed25519::{Ed25519PublicKey, Ed25519Signature};
use salivo_common::secure::{from_hex, random_bytes, to_hex, write_private};
use salivo_common::sha256::{ct_eq, pbkdf2_sha256, Sha256};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

static OWNERS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static USERS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static ADVISORIES_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static ORGS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static REVOKED_KEYS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static AUDIT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static DOWNLOADS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static SEARCH_INDEX_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static FEDERATION_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static AUDIT_COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static SERVER_START_TIME: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SecurityAdvisory {
    pub id: String,
    pub package: String,
    pub affected_versions: String,
    pub severity: String,
    pub title: String,
    pub description: String,
    pub advisory_url: String,
    #[serde(default)]
    pub patched_versions: Vec<String>,
    #[serde(default)]
    pub author: Option<String>,
    pub published_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PublishedPackageMetadata {
    pub name: String,
    pub version: String,
    pub description: String,
    pub authors: Vec<String>,
    pub license: String,
    pub checksum: String,
    pub signature_hex: String,
    pub publisher_pubkey_hex: String,
    pub publisher_identity: String,
    pub published_at: u64,
    pub is_yanked: bool,
    pub dependencies: HashMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deprecation: Option<crate::deprecation::PackageDeprecation>,
    #[serde(default)]
    pub api_stability: crate::api_stability::ApiStability,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub abi_metadata: Option<crate::api_stability::AbiMetadata>,
    /// Stage 34.6 signed attestation binding identity, version, publisher key and digest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attestation: Option<crate::supply_chain::SignedAttestation>,
}

impl Default for PublishedPackageMetadata {
    fn default() -> Self {
        Self {
            name: String::new(),
            version: "0.1.0".to_string(),
            description: String::new(),
            authors: Vec::new(),
            license: "MIT".to_string(),
            checksum: String::new(),
            signature_hex: String::new(),
            publisher_pubkey_hex: String::new(),
            publisher_identity: String::new(),
            published_at: 0,
            is_yanked: false,
            dependencies: HashMap::new(),
            deprecation: None,
            api_stability: crate::api_stability::ApiStability::Stable,
            abi_metadata: None,
            attestation: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishedPackageArchive {
    pub files: Vec<(String, Vec<u8>)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UserRole {
    #[default]
    Developer,
    SecurityOfficer,
    Admin,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegistryUser {
    pub username: String,
    pub password_hash: String,
    pub token: String,
    #[serde(default)]
    pub pubkeys: Vec<String>,
    #[serde(default)]
    pub role: UserRole,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackageRole {
    Owner,
    Maintainer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackageOwnerEntry {
    pub username: String,
    pub role: PackageRole,
    #[serde(default)]
    pub added_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PackageOwners {
    pub owners: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub maintainers: HashMap<String, Vec<String>>,
}

pub fn atomic_write_file(dest_path: &Path, content: &[u8]) -> std::io::Result<()> {
    let parent = dest_path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    // If destination already exists and is non-empty, create a backup copy (.bak)
    if dest_path.exists() {
        if let Ok(meta) = fs::metadata(dest_path) {
            if meta.len() > 0 {
                let bak_path = dest_path.with_extension("json.bak");
                let _ = fs::copy(dest_path, &bak_path);
            }
        }
    }

    let file_stem = dest_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("file");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id();
    let tmp_path = parent.join(format!(".{}.tmp.{}_{}", file_stem, pid, nanos));

    {
        write_private(&tmp_path, content)?;
        fs::OpenOptions::new()
            .write(true)
            .open(&tmp_path)?
            .sync_all()?;
    }

    if let Err(_e) = fs::rename(&tmp_path, dest_path) {
        #[cfg(windows)]
        {
            if dest_path.exists() {
                let _ = fs::remove_file(dest_path);
            }
            if let Err(e2) = fs::rename(&tmp_path, dest_path) {
                let _ = fs::remove_file(&tmp_path);
                return Err(e2);
            }
        }
        #[cfg(not(windows))]
        {
            let _ = fs::remove_file(&tmp_path);
            return Err(_e);
        }
    }

    Ok(())
}

pub fn safe_load_json_store<T: serde::de::DeserializeOwned + Default>(file_path: &Path) -> T {
    let bak_path = file_path.with_extension("json.bak");

    // Case 1: Primary file exists -> attempt to read & parse
    if file_path.is_file() {
        if let Ok(content) = fs::read_to_string(file_path) {
            if let Ok(store) = serde_json::from_str::<T>(&content) {
                return store;
            }
        }

        // Primary file exists but failed to read or parse -> Corruption detected!
        eprintln!(
            "[REGISTRY CORRUPTION DETECTED] Store {:?} is corrupt/unparseable! Attempting recovery from {:?}",
            file_path, bak_path
        );

        if bak_path.is_file() {
            if let Ok(bak_content) = fs::read_to_string(&bak_path) {
                if let Ok(bak_store) = serde_json::from_str::<T>(&bak_content) {
                    eprintln!(
                        "[REGISTRY AUTO-RECOVERY] Successfully restored {:?} from backup copy",
                        file_path
                    );
                    let nanos = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos();
                    let quarantine = file_path.with_extension(format!("corrupt.{}", nanos));
                    let _ = fs::rename(file_path, &quarantine);
                    let _ = atomic_write_file(file_path, bak_content.as_bytes());
                    return bak_store;
                }
            }
        }

        // Primary is corrupt and no valid backup exists -> quarantine corrupt file
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let quarantine = file_path.with_extension(format!("corrupt.{}", nanos));
        eprintln!(
            "[REGISTRY QUARANTINE] No valid backup for {:?}. Quarantining to {:?}",
            file_path, quarantine
        );
        let _ = fs::rename(file_path, &quarantine);
        return T::default();
    }

    // Case 2: Primary file does NOT exist -> check if a valid backup exists (e.g. crash during atomic rename)
    if bak_path.is_file() {
        if let Ok(bak_content) = fs::read_to_string(&bak_path) {
            if let Ok(bak_store) = serde_json::from_str::<T>(&bak_content) {
                eprintln!(
                    "[REGISTRY AUTO-RECOVERY] Primary {:?} missing, restoring from valid backup {:?}",
                    file_path, bak_path
                );
                let _ = atomic_write_file(file_path, bak_content.as_bytes());
                return bak_store;
            }
        }
    }

    // Case 3: Legitimate first-time initialization (neither primary nor backup exists)
    T::default()
}

pub fn with_cross_process_lock<R, F: FnOnce() -> R>(
    db_dir: &Path,
    lock_name: &str,
    f: F,
) -> std::io::Result<R> {
    let lock_path = db_dir.join(format!(".{}.lock", lock_name));
    let parent = lock_path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;

    let start = std::time::Instant::now();
    let timeout = std::time::Duration::from_secs(10);

    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let lock_token = format!("{}_{}", pid, nanos);

    loop {
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock_path)
        {
            Ok(mut file) => {
                let _ = writeln!(file, "{}", lock_token);
                let _ = file.flush();

                let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));

                // Safe release: only remove the lockfile if it still belongs to our token
                if let Ok(content) = fs::read_to_string(&lock_path) {
                    if content.trim() == lock_token.trim() {
                        let _ = fs::remove_file(&lock_path);
                    }
                }

                return match res {
                    Ok(val) => Ok(val),
                    Err(p) => std::panic::resume_unwind(p),
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if start.elapsed() > timeout {
                    if let Ok(meta) = fs::metadata(&lock_path) {
                        if let Ok(modified) = meta.modified() {
                            if let Ok(age) = modified.elapsed() {
                                if age > std::time::Duration::from_secs(15) {
                                    let _ = fs::remove_file(&lock_path);
                                    continue;
                                }
                            }
                        }
                    }
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        format!("Lock timeout waiting for {:?}", lock_path),
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            Err(e) => return Err(e),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum TxIntent {
    PublishPackage {
        name: String,
        version: String,
        is_new_package: bool,
        publisher: String,
    },
    YankPackage {
        name: String,
        version: String,
    },
    UnyankPackage {
        name: String,
        version: String,
    },
    RevokeKey {
        pubkey_hex: String,
        revoked_by: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JournalEntry {
    pub tx_id: String,
    pub intent: TxIntent,
    pub status: String,
    pub timestamp: u64,
}

pub struct TransactionJournal;

impl TransactionJournal {
    pub fn begin(db_dir: &Path, intent: TxIntent) -> std::io::Result<String> {
        let journal_dir = db_dir.join("journal");
        fs::create_dir_all(&journal_dir)?;
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tx_id = format!("tx_{}_{}", std::process::id(), nanos);
        let entry = JournalEntry {
            tx_id: tx_id.clone(),
            intent,
            status: "PENDING".to_string(),
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        };
        let file = journal_dir.join(format!("{}.json", tx_id));
        let content = serde_json::to_string_pretty(&entry).unwrap_or_default();
        atomic_write_file(&file, content.as_bytes())?;
        Ok(tx_id)
    }

    pub fn commit(db_dir: &Path, tx_id: &str) -> std::io::Result<()> {
        let journal_dir = db_dir.join("journal");
        let file = journal_dir.join(format!("{}.json", tx_id));
        if file.exists() {
            fs::remove_file(&file)?;
        }
        Ok(())
    }

    pub fn rollback(db_dir: &Path, tx_id: &str) -> std::io::Result<()> {
        let journal_dir = db_dir.join("journal");
        let file = journal_dir.join(format!("{}.json", tx_id));
        if file.exists() {
            if let Ok(content) = fs::read_to_string(&file) {
                if let Ok(entry) = serde_json::from_str::<JournalEntry>(&content) {
                    Self::apply_rollback_intent(db_dir, &entry.intent);
                }
            }
            fs::remove_file(&file)?;
        }
        Ok(())
    }

    pub fn recover_pending_on_startup(db_dir: &Path) {
        let journal_dir = db_dir.join("journal");
        if !journal_dir.exists() {
            return;
        }
        if let Ok(entries) = fs::read_dir(&journal_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("json") {
                    if let Ok(content) = fs::read_to_string(&path) {
                        match serde_json::from_str::<JournalEntry>(&content) {
                            Ok(journal_entry) => {
                                if journal_entry.status == "PENDING" {
                                    eprintln!(
                                        "[REGISTRY CRASH RECOVERY] Recovering uncommitted transaction: {:?}",
                                        journal_entry
                                    );
                                    Self::apply_rollback_intent(db_dir, &journal_entry.intent);
                                }
                                let _ = fs::remove_file(&path);
                            }
                            Err(e) => {
                                let nanos = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_nanos();
                                let quarantine = path.with_extension(format!("corrupt.{}", nanos));
                                eprintln!(
                                    "[REGISTRY CRASH RECOVERY ALERT] Corrupted journal entry {:?} ({}). Quarantining to {:?}",
                                    path, e, quarantine
                                );
                                let _ = fs::rename(&path, &quarantine);
                            }
                        }
                    }
                }
            }
        }
    }

    fn apply_rollback_intent(db_dir: &Path, intent: &TxIntent) {
        match intent {
            TxIntent::PublishPackage {
                name,
                version,
                is_new_package,
                ..
            } => {
                let pkg_dir = db_dir.join("packages").join(name).join(version);
                let _ = fs::remove_dir_all(&pkg_dir);
                if *is_new_package {
                    let mut owners = PackageOwners::load(db_dir);
                    owners.owners.remove(name);
                    owners.maintainers.remove(name);
                    let _ = owners.save(db_dir);
                    if let Some(parent) = pkg_dir.parent() {
                        let _ = fs::remove_dir(parent);
                    }
                }
                let _ = SearchIndexStore::update_package_entry(db_dir, name);
            }
            TxIntent::YankPackage { name, version } => {
                let meta_path = db_dir
                    .join("packages")
                    .join(name)
                    .join(version)
                    .join("metadata.json");
                if let Ok(content) = fs::read(&meta_path) {
                    if let Ok(mut meta) =
                        serde_json::from_slice::<PublishedPackageMetadata>(&content)
                    {
                        meta.is_yanked = false;
                        if let Ok(j) = serde_json::to_string_pretty(&meta) {
                            let _ = atomic_write_file(&meta_path, j.as_bytes());
                        }
                    }
                }
                let _ = SearchIndexStore::update_package_entry(db_dir, name);
            }
            TxIntent::UnyankPackage { name, version } => {
                let meta_path = db_dir
                    .join("packages")
                    .join(name)
                    .join(version)
                    .join("metadata.json");
                if let Ok(content) = fs::read(&meta_path) {
                    if let Ok(mut meta) =
                        serde_json::from_slice::<PublishedPackageMetadata>(&content)
                    {
                        meta.is_yanked = true;
                        if let Ok(j) = serde_json::to_string_pretty(&meta) {
                            let _ = atomic_write_file(&meta_path, j.as_bytes());
                        }
                    }
                }
                let _ = SearchIndexStore::update_package_entry(db_dir, name);
            }
            TxIntent::RevokeKey { .. } => {}
        }
    }
}

impl PackageOwners {
    pub fn load(db_dir: &Path) -> Self {
        let file = db_dir.join("package_owners.json");
        safe_load_json_store(&file)
    }

    pub fn save(&self, db_dir: &Path) -> std::io::Result<()> {
        let file = db_dir.join("package_owners.json");
        let content = serde_json::to_string_pretty(self).unwrap_or_default();
        atomic_write_file(&file, content.as_bytes())
    }

    pub fn get_entries(&self, package: &str) -> Vec<PackageOwnerEntry> {
        let mut result = Vec::new();
        if let Some(list) = self.owners.get(package) {
            for name in list {
                result.push(PackageOwnerEntry {
                    username: name.clone(),
                    role: PackageRole::Owner,
                    added_at: 0,
                });
            }
        }
        if let Some(list) = self.maintainers.get(package) {
            for name in list {
                result.push(PackageOwnerEntry {
                    username: name.clone(),
                    role: PackageRole::Maintainer,
                    added_at: 0,
                });
            }
        }
        result
    }

    pub fn is_owner(&self, package: &str, user: &str) -> bool {
        self.owners
            .get(package)
            .map(|l| l.iter().any(|u| u == user))
            .unwrap_or(false)
            || self
                .maintainers
                .get(package)
                .map(|l| l.iter().any(|u| u == user))
                .unwrap_or(false)
    }

    pub fn is_full_owner(&self, package: &str, user: &str) -> bool {
        self.owners
            .get(package)
            .map(|l| l.iter().any(|u| u == user))
            .unwrap_or(false)
    }

    pub fn register_initial_owner(&mut self, package: &str, user: &str) {
        let list = self.owners.entry(package.to_string()).or_default();
        if !list.iter().any(|u| u == user) {
            list.push(user.to_string());
        }
    }

    pub fn add_owner(&mut self, package: &str, user: &str, role: PackageRole) {
        if let Some(l) = self.owners.get_mut(package) {
            l.retain(|u| u != user);
        }
        if let Some(l) = self.maintainers.get_mut(package) {
            l.retain(|u| u != user);
        }
        match role {
            PackageRole::Owner => {
                self.owners
                    .entry(package.to_string())
                    .or_default()
                    .push(user.to_string());
            }
            PackageRole::Maintainer => {
                self.maintainers
                    .entry(package.to_string())
                    .or_default()
                    .push(user.to_string());
            }
        }
    }

    pub fn remove_owner(&mut self, package: &str, user: &str) -> Result<(), String> {
        let is_in_owners = self
            .owners
            .get(package)
            .map(|l| l.iter().any(|u| u == user))
            .unwrap_or(false);
        let is_in_maintainers = self
            .maintainers
            .get(package)
            .map(|l| l.iter().any(|u| u == user))
            .unwrap_or(false);

        if !is_in_owners && !is_in_maintainers {
            return Err(format!(
                "User '{}' is not an owner or maintainer of package '{}'",
                user, package
            ));
        }

        let owners_count = self.owners.get(package).map(|l| l.len()).unwrap_or(0);

        if is_in_owners && owners_count <= 1 {
            return Err("Cannot remove the last owner of a package".to_string());
        }

        if let Some(l) = self.owners.get_mut(package) {
            l.retain(|u| u != user);
        }
        if let Some(l) = self.maintainers.get_mut(package) {
            l.retain(|u| u != user);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OrgRole {
    Owner,
    Admin,
    Member,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrgMember {
    pub username: String,
    pub role: OrgRole,
    pub added_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Organization {
    pub name: String,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub members: Vec<OrgMember>,
    pub created_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct OrganizationStore {
    pub orgs: HashMap<String, Organization>,
}

impl OrganizationStore {
    pub fn load(db_dir: &Path) -> Self {
        let file = db_dir.join("organizations.json");
        safe_load_json_store(&file)
    }

    pub fn save(&self, db_dir: &Path) -> std::io::Result<()> {
        let file = db_dir.join("organizations.json");
        let content = serde_json::to_string_pretty(self).unwrap_or_default();
        atomic_write_file(&file, content.as_bytes())
    }

    pub fn can_publish_for_org(&self, org_name: &str, username: &str) -> bool {
        if let Some(org) = self.orgs.get(org_name) {
            org.members.iter().any(|m| {
                m.username == username && (m.role == OrgRole::Owner || m.role == OrgRole::Admin)
            })
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevokedKeyEntry {
    pub pubkey_hex: String,
    pub revoked_by: String,
    pub reason: String,
    pub revoked_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RevokedKeysStore {
    pub revoked: Vec<RevokedKeyEntry>,
}

impl RevokedKeysStore {
    pub fn load(db_dir: &Path) -> Self {
        let file = db_dir.join("revoked_keys.json");
        safe_load_json_store(&file)
    }

    pub fn save(&self, db_dir: &Path) -> std::io::Result<()> {
        let file = db_dir.join("revoked_keys.json");
        let content = serde_json::to_string_pretty(self).unwrap_or_default();
        atomic_write_file(&file, content.as_bytes())
    }

    pub fn is_revoked(&self, pubkey_hex: &str) -> bool {
        self.revoked.iter().any(|k| k.pubkey_hex == pubkey_hex)
    }

    pub fn revoke(&mut self, pubkey_hex: &str, revoked_by: &str, reason: &str) {
        if !self.is_revoked(pubkey_hex) {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            self.revoked.push(RevokedKeyEntry {
                pubkey_hex: pubkey_hex.to_string(),
                revoked_by: revoked_by.to_string(),
                reason: reason.to_string(),
                revoked_at: now,
            });
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditLogEntry {
    pub id: String,
    pub actor: String,
    pub action: String,
    pub target_type: String,
    pub target_id: String,
    pub metadata: HashMap<String, String>,
    pub timestamp: u64,
    #[serde(default)]
    pub prev_hash: String,
    #[serde(default)]
    pub entry_hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AuditLogsStore {
    pub entries: Vec<AuditLogEntry>,
}

impl AuditLogsStore {
    pub const GENESIS_HASH: &'static str =
        "0000000000000000000000000000000000000000000000000000000000000000";

    pub fn load(db_dir: &Path) -> Self {
        let file = db_dir.join("audit_logs.json");
        safe_load_json_store(&file)
    }

    pub fn compute_entry_hash(
        prev_hash: &str,
        id: &str,
        actor: &str,
        action: &str,
        target_type: &str,
        target_id: &str,
        metadata: &HashMap<String, String>,
        timestamp: u64,
    ) -> String {
        let mut sorted_keys: Vec<_> = metadata.keys().collect();
        sorted_keys.sort();
        let mut meta_str = String::new();
        for k in sorted_keys {
            if let Some(v) = metadata.get(k) {
                meta_str.push_str(k);
                meta_str.push('=');
                meta_str.push_str(v);
                meta_str.push(';');
            }
        }

        let mut hasher = Sha256::new();
        hasher.update(prev_hash.as_bytes());
        hasher.update(b":");
        hasher.update(id.as_bytes());
        hasher.update(b":");
        hasher.update(actor.as_bytes());
        hasher.update(b":");
        hasher.update(action.as_bytes());
        hasher.update(b":");
        hasher.update(target_type.as_bytes());
        hasher.update(b":");
        hasher.update(target_id.as_bytes());
        hasher.update(b":");
        hasher.update(meta_str.as_bytes());
        hasher.update(b":");
        hasher.update(&timestamp.to_be_bytes());
        format!("sha256:{}", hasher.finalize())
    }

    pub fn record(
        &mut self,
        actor: &str,
        action: &str,
        target_type: &str,
        target_id: &str,
        metadata: HashMap<String, String>,
        db_dir: &Path,
    ) -> std::io::Result<AuditLogEntry> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let seq = AUDIT_COUNTER.fetch_add(1, Ordering::SeqCst);
        let id = format!("audit_{}_{:09}_{:06}", now, nanos, seq);

        let prev_hash = self
            .entries
            .last()
            .map(|e| {
                if e.entry_hash.is_empty() {
                    Self::compute_entry_hash(
                        &e.prev_hash,
                        &e.id,
                        &e.actor,
                        &e.action,
                        &e.target_type,
                        &e.target_id,
                        &e.metadata,
                        e.timestamp,
                    )
                } else {
                    e.entry_hash.clone()
                }
            })
            .unwrap_or_else(|| Self::GENESIS_HASH.to_string());

        let entry_hash = Self::compute_entry_hash(
            &prev_hash,
            &id,
            actor,
            action,
            target_type,
            target_id,
            &metadata,
            now,
        );

        let entry = AuditLogEntry {
            id,
            actor: actor.to_string(),
            action: action.to_string(),
            target_type: target_type.to_string(),
            target_id: target_id.to_string(),
            metadata,
            timestamp: now,
            prev_hash,
            entry_hash,
        };
        self.entries.push(entry.clone());
        self.save(db_dir)?;
        Ok(entry)
    }

    pub fn verify_integrity(&self) -> Result<usize, String> {
        let mut expected_prev = Self::GENESIS_HASH.to_string();
        for (i, entry) in self.entries.iter().enumerate() {
            if !entry.prev_hash.is_empty() && entry.prev_hash != expected_prev {
                return Err(format!(
                    "Tamper detected at entry index {}: prev_hash mismatch (expected {}, got {})",
                    i, expected_prev, entry.prev_hash
                ));
            }
            let computed_hash = Self::compute_entry_hash(
                &expected_prev,
                &entry.id,
                &entry.actor,
                &entry.action,
                &entry.target_type,
                &entry.target_id,
                &entry.metadata,
                entry.timestamp,
            );
            if !entry.entry_hash.is_empty() && entry.entry_hash != computed_hash {
                return Err(format!(
                    "Tamper detected at entry index {}: entry_hash mismatch (expected {}, got {})",
                    i, computed_hash, entry.entry_hash
                ));
            }
            expected_prev = computed_hash;
        }
        Ok(self.entries.len())
    }

    pub fn save(&self, db_dir: &Path) -> std::io::Result<()> {
        let file = db_dir.join("audit_logs.json");
        let content = serde_json::to_string_pretty(self).unwrap_or_default();
        atomic_write_file(&file, content.as_bytes())
    }
}

const PBKDF2_ITERATIONS: u32 = 100_000;
const PBKDF2_PREFIX: &str = "pbkdf2-sha256$";

/// `pbkdf2-sha256$<iterations>$<salt hex>$<hash hex>` with a fresh random 16-byte salt.
fn hash_password(pass: &str) -> String {
    let salt = random_bytes::<16>();
    let hash = pbkdf2_sha256(pass.as_bytes(), &salt, PBKDF2_ITERATIONS, 32);
    format!(
        "{}{}${}${}",
        PBKDF2_PREFIX,
        PBKDF2_ITERATIONS,
        to_hex(&salt),
        to_hex(&hash)
    )
}

/// Checks `pass` against a stored hash. `None` = no match (including any unknown format),
/// `Some(None)` = match, `Some(Some(h))` = match of a legacy unsalted SHA-256 hash; store `h` instead.
fn verify_password(pass: &str, stored: &str) -> Option<Option<String>> {
    if let Some(rest) = stored.strip_prefix(PBKDF2_PREFIX) {
        let mut parts = rest.split('$');
        let iterations = parts.next()?.parse::<u32>().ok().filter(|&i| i > 0)?;
        let salt = from_hex(parts.next()?)?;
        let want = from_hex(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        let got = pbkdf2_sha256(pass.as_bytes(), &salt, iterations, want.len());
        return ct_eq(&got, &want).then_some(None);
    }
    if stored.len() == 64 && stored.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut h = Sha256::new();
        h.update(b"salivo_pass_salt:");
        h.update(pass.as_bytes());
        return ct_eq(
            h.finalize().as_bytes(),
            stored.to_ascii_lowercase().as_bytes(),
        )
        .then(|| Some(hash_password(pass)));
    }
    None
}

/// `salivo_token_` + 64 hex chars of 32 CSPRNG bytes.
fn new_token() -> String {
    format!("salivo_token_{}", to_hex(&random_bytes::<32>()))
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UsersStore {
    pub users: Vec<RegistryUser>,
}

impl UsersStore {
    pub fn load(db_dir: &Path) -> Vec<RegistryUser> {
        let file = db_dir.join("users.json");
        safe_load_json_store(&file)
    }

    pub fn save(users: &[RegistryUser], db_dir: &Path) -> std::io::Result<()> {
        let file = db_dir.join("users.json");
        let content = serde_json::to_string_pretty(users).unwrap_or_default();
        atomic_write_file(&file, content.as_bytes())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AdvisoriesStore {
    pub advisories: Vec<SecurityAdvisory>,
}

impl AdvisoriesStore {
    pub fn load(db_dir: &Path) -> Vec<SecurityAdvisory> {
        let file = db_dir.join("advisories.json");
        safe_load_json_store(&file)
    }

    pub fn save(advisories: &[SecurityAdvisory], db_dir: &Path) -> std::io::Result<()> {
        let file = db_dir.join("advisories.json");
        let content = serde_json::to_string_pretty(advisories).unwrap_or_default();
        atomic_write_file(&file, content.as_bytes())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DownloadsStore {
    pub total: u64,
    #[serde(default)]
    pub packages: HashMap<String, u64>,
}

impl DownloadsStore {
    pub fn load(db_dir: &Path) -> Self {
        let file = db_dir.join("downloads.json");
        safe_load_json_store(&file)
    }

    pub fn increment(db_dir: &Path, pkg_name: &str) -> std::io::Result<u64> {
        let _lock = DOWNLOADS_LOCK.lock().unwrap();
        with_cross_process_lock(db_dir, "downloads", || {
            let mut store = Self::load(db_dir);
            store.total = store.total.saturating_add(1);
            *store.packages.entry(pkg_name.to_string()).or_insert(0) += 1;
            let file = db_dir.join("downloads.json");
            let content = serde_json::to_string_pretty(&store).unwrap_or_default();
            atomic_write_file(&file, content.as_bytes())?;
            Ok(store.total)
        })?
    }

    pub fn get_total(db_dir: &Path) -> u64 {
        let _lock = DOWNLOADS_LOCK.lock().unwrap();
        Self::load(db_dir).total
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchIndexEntry {
    pub name: String,
    pub latest_version: String,
    pub description: String,
    pub authors: Vec<String>,
    pub license: String,
    pub publisher: String,
    pub is_yanked: bool,
    pub versions: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SearchIndexStore {
    pub packages: HashMap<String, SearchIndexEntry>,
}

impl SearchIndexStore {
    pub fn load(db_dir: &Path) -> Self {
        let file = db_dir.join("search_index.json");
        if !file.exists() {
            let _guard = SEARCH_INDEX_LOCK.lock().unwrap();
            return with_cross_process_lock(db_dir, "search_index", || {
                Self::rebuild_and_save_unlocked(db_dir).unwrap_or_default()
            })
            .unwrap_or_default();
        }
        let store: Self = safe_load_json_store(&file);
        if store.packages.is_empty() && db_dir.join("packages").exists() {
            let _guard = SEARCH_INDEX_LOCK.lock().unwrap();
            with_cross_process_lock(db_dir, "search_index", || {
                Self::rebuild_and_save_unlocked(db_dir).unwrap_or_default()
            })
            .unwrap_or(store)
        } else {
            store
        }
    }

    pub fn save(&self, db_dir: &Path) -> std::io::Result<()> {
        let file = db_dir.join("search_index.json");
        let content = serde_json::to_string_pretty(self).unwrap_or_default();
        atomic_write_file(&file, content.as_bytes())
    }

    pub fn compute_package_entry(db_dir: &Path, pkg_name: &str) -> Option<SearchIndexEntry> {
        let pkg_path = db_dir.join("packages").join(pkg_name);
        if !pkg_path.exists() {
            return None;
        }

        let ver_entries = fs::read_dir(&pkg_path).ok()?;
        let mut vers: Vec<(String, Option<PublishedPackageMetadata>)> = Vec::new();

        for entry in ver_entries.flatten() {
            let vname = entry.file_name().to_string_lossy().to_string();
            if vname.starts_with('.') || !entry.path().is_dir() {
                continue;
            }
            let meta_path = entry.path().join("metadata.json");
            let meta_opt = if meta_path.exists() {
                fs::read(&meta_path).ok().and_then(|bytes| {
                    serde_json::from_slice::<PublishedPackageMetadata>(&bytes).ok()
                })
            } else {
                None
            };
            vers.push((vname, meta_opt));
        }

        if vers.is_empty() {
            return None;
        }

        vers.sort_by(|a, b| {
            let va = crate::semver::SemVer::parse(&a.0).ok();
            let vb = crate::semver::SemVer::parse(&b.0).ok();
            match (va, vb) {
                (Some(sa), Some(sb)) => sa.cmp(&sb),
                _ => a.0.cmp(&b.0),
            }
        });

        // Pick highest non-yanked version as latest; fallback to highest version if all are yanked
        let latest_entry = vers
            .iter()
            .rev()
            .find(|(_, m)| m.as_ref().map(|meta| !meta.is_yanked).unwrap_or(true))
            .or_else(|| vers.last())
            .unwrap();

        let latest_ver = latest_entry.0.clone();
        let meta_opt = &latest_entry.1;

        let desc = meta_opt
            .as_ref()
            .map(|m| m.description.clone())
            .unwrap_or_else(|| "Salivo package".to_string());
        let authors = meta_opt
            .as_ref()
            .map(|m| m.authors.clone())
            .unwrap_or_default();
        let license = meta_opt
            .as_ref()
            .map(|m| m.license.clone())
            .unwrap_or_else(|| "MIT".to_string());
        let publisher = meta_opt
            .as_ref()
            .map(|m| m.publisher_identity.clone())
            .unwrap_or_default();
        let is_yanked = meta_opt.as_ref().map(|m| m.is_yanked).unwrap_or(false);

        Some(SearchIndexEntry {
            name: pkg_name.to_string(),
            latest_version: latest_ver,
            description: desc,
            authors,
            license,
            publisher,
            is_yanked,
            versions: vers.into_iter().map(|(v, _)| v).collect(),
        })
    }

    fn rebuild_and_save_unlocked(db_dir: &Path) -> std::io::Result<Self> {
        let pkgs_dir = db_dir.join("packages");
        let mut packages = HashMap::new();

        if pkgs_dir.exists() {
            let mut all_pkg_names: Vec<String> = Vec::new();
            if let Ok(entries) = fs::read_dir(&pkgs_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    let path = entry.path();
                    if name.starts_with('.') {
                        continue;
                    }
                    if name.starts_with('@') && path.is_dir() {
                        if let Ok(sub_entries) = fs::read_dir(&path) {
                            for sub in sub_entries.flatten() {
                                let sub_name = sub.file_name().to_string_lossy().to_string();
                                if !sub_name.starts_with('.') && sub.path().is_dir() {
                                    all_pkg_names.push(format!("{}/{}", name, sub_name));
                                }
                            }
                        }
                    } else if path.is_dir() {
                        all_pkg_names.push(name);
                    }
                }
            }

            for pkg_name in all_pkg_names {
                if let Some(entry) = Self::compute_package_entry(db_dir, &pkg_name) {
                    packages.insert(pkg_name, entry);
                }
            }
        }

        let store = Self { packages };
        store.save(db_dir)?;
        Ok(store)
    }

    pub fn rebuild_and_save(db_dir: &Path) -> std::io::Result<Self> {
        let _guard = SEARCH_INDEX_LOCK.lock().unwrap();
        with_cross_process_lock(db_dir, "search_index", || {
            Self::rebuild_and_save_unlocked(db_dir)
        })?
    }

    pub fn update_package_entry(db_dir: &Path, pkg_name: &str) -> std::io::Result<()> {
        let _guard = SEARCH_INDEX_LOCK.lock().unwrap();
        with_cross_process_lock(db_dir, "search_index", || {
            let file = db_dir.join("search_index.json");
            let mut store: Self = if file.exists() {
                safe_load_json_store(&file)
            } else {
                Self::rebuild_and_save_unlocked(db_dir)?
            };

            if let Some(entry) = Self::compute_package_entry(db_dir, pkg_name) {
                store.packages.insert(pkg_name.to_string(), entry);
            } else {
                store.packages.remove(pkg_name);
            }
            store.save(db_dir)
        })?
    }
}
pub struct RegistryServer {
    pub db_dir: PathBuf,
    pub port: u16,
    pub running: Arc<AtomicBool>,
}

impl RegistryServer {
    pub fn new(db_dir: PathBuf, port: u16) -> Self {
        RegistryServer {
            db_dir,
            port,
            running: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn default_db_dir() -> PathBuf {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        Path::new(&home).join(".salivo").join("registry_db")
    }

    pub fn start_in_background(db_dir: PathBuf, port: u16) -> (Arc<AtomicBool>, u16) {
        let _ = SERVER_START_TIME.set(std::time::Instant::now());
        fs::create_dir_all(&db_dir).ok();
        TransactionJournal::recover_pending_on_startup(&db_dir);
        let listener = TcpListener::bind(format!("127.0.0.1:{}", port))
            .or_else(|_| TcpListener::bind("127.0.0.1:0"))
            .expect("Failed to bind registry server socket");
        let bound_port = listener.local_addr().unwrap().port();

        let running = Arc::new(AtomicBool::new(true));
        let running_clone = running.clone();

        thread::spawn(move || {
            for stream in listener.incoming() {
                if !running_clone.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok(stream) = stream {
                    let db_dir = db_dir.clone();
                    thread::spawn(move || {
                        Self::handle_connection(stream, &db_dir);
                    });
                }
            }
        });

        (running, bound_port)
    }

    fn handle_connection(mut stream: TcpStream, db_dir: &Path) {
        let mut buffer = Vec::new();
        let mut temp_buf = [0u8; 4096];
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .ok();

        // Read HTTP request header and body
        let mut content_length = 0usize;
        let mut header_end = None;

        loop {
            match stream.read(&mut temp_buf) {
                Ok(0) => break,
                Ok(n) => {
                    buffer.extend_from_slice(&temp_buf[..n]);

                    // Early enforcement of 25MB body limit (+1MB for headers)
                    if buffer.len() > 26 * 1024 * 1024 {
                        let resp = "HTTP/1.1 413 Payload Too Large\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":\"Payload exceeds maximum size limit\"}";
                        stream.write_all(resp.as_bytes()).ok();
                        stream.flush().ok();
                        return;
                    }

                    if header_end.is_none() {
                        if let Some(pos) = find_subsequence(&buffer, b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            // Parse Content-Length if present
                            let header_str = String::from_utf8_lossy(&buffer[..pos]);
                            for line in header_str.lines() {
                                if line.to_lowercase().starts_with("content-length:") {
                                    if let Ok(len) = line[15..].trim().parse::<usize>() {
                                        content_length = len;
                                        if content_length > 25 * 1024 * 1024 {
                                            let resp = "HTTP/1.1 413 Payload Too Large\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n{\"error\":\"Content-Length exceeds maximum size limit\"}";
                                            stream.write_all(resp.as_bytes()).ok();
                                            stream.flush().ok();
                                            return;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(h_end) = header_end {
                        if buffer.len() >= h_end + content_length {
                            break;
                        }
                    }
                }
                Err(_) => break,
            }
        }

        if buffer.is_empty() {
            return;
        }

        let header_end_pos = header_end.unwrap_or(buffer.len());
        let request_headers = String::from_utf8_lossy(&buffer[..header_end_pos]);
        let body = if header_end_pos < buffer.len() {
            &buffer[header_end_pos..]
        } else {
            &[]
        };

        let mut lines = request_headers.lines();
        let request_line = match lines.next() {
            Some(l) => l,
            None => return,
        };

        let parts: Vec<&str> = request_line.split_whitespace().collect();
        if parts.len() < 2 {
            return;
        }

        let method = parts[0];
        let path = parts[1];

        // Parse HTTP Headers map
        let mut headers_map = HashMap::new();
        for line in lines {
            if let Some(idx) = line.find(':') {
                let key = line[..idx].trim().to_lowercase();
                let val = line[idx + 1..].trim().to_string();
                headers_map.insert(key, val);
            }
        }

        let (status_code, response_body, content_type) =
            Self::route_request(method, path, body, &headers_map, db_dir);

        let response = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccess-Control-Allow-Origin: *\r\nConnection: close\r\n\r\n",
            status_code,
            content_type,
            response_body.len()
        );

        stream.write_all(response.as_bytes()).ok();
        stream.write_all(&response_body).ok();
        stream.flush().ok();
    }

    fn route_request(
        method: &str,
        path: &str,
        body: &[u8],
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        // --- 0. Health & Stats ---
        if method == "GET" && (path == "/health" || path == "/api/v1/health") {
            return Self::handle_health(db_dir);
        }
        if method == "GET" && (path == "/stats" || path == "/api/v1/stats") {
            return Self::handle_stats(db_dir);
        }

        // --- Federation API ---
        if path.starts_with("/api/v1/federation") {
            if path == "/api/v1/federation/identity" && method == "GET" {
                return Self::handle_federation_identity(db_dir);
            }
            if path.starts_with("/api/v1/federation/sync") && method == "GET" {
                return Self::handle_federation_sync(path, db_dir);
            }
            if path == "/api/v1/federation/health" && method == "GET" {
                return Self::handle_federation_health(db_dir);
            }
            if path == "/api/v1/federation/replicate" && method == "POST" {
                return Self::handle_federation_replicate(body, headers, db_dir);
            }
        }

        // --- 1. Auth ---
        if method == "POST" && path == "/api/v1/auth/login" {
            return Self::handle_login(body, db_dir);
        }
        if method == "POST" && path == "/api/v1/auth/register" {
            return Self::handle_register(body, db_dir);
        }
        if method == "GET" && path == "/api/v1/auth/whoami" {
            return Self::handle_whoami(headers, db_dir);
        }

        // --- 2. Key Revocation ---
        if method == "POST" && path == "/api/v1/keys/revoke" {
            return Self::handle_revoke_key(body, headers, db_dir);
        }

        // --- 3. Package Ownership Top-level endpoints ---
        if method == "POST" && path == "/api/v1/owners/add" {
            return Self::handle_add_package_owner(body, headers, None, db_dir);
        }
        if method == "POST" && path == "/api/v1/owners/remove" {
            return Self::handle_remove_package_owner(body, headers, None, db_dir);
        }

        // --- 4. Organizations API ---
        if path.starts_with("/api/v1/orgs") {
            let sub = &path["/api/v1/orgs".len()..];
            let sub = sub.trim_start_matches('/');
            let parts: Vec<&str> = if sub.is_empty() {
                Vec::new()
            } else {
                sub.split('/').collect()
            };

            if method == "POST" && parts.is_empty() {
                return Self::handle_create_org(body, headers, db_dir);
            }
            if method == "GET" && parts.len() == 1 {
                return Self::handle_get_org(parts[0], db_dir);
            }
            if method == "POST" && parts.len() == 2 && parts[1] == "members" {
                return Self::handle_add_org_member(parts[0], body, headers, db_dir);
            }
            if method == "DELETE" && parts.len() == 3 && parts[1] == "members" {
                return Self::handle_remove_org_member(parts[0], parts[2], headers, db_dir);
            }
            if method == "GET" && parts.len() == 2 && parts[1] == "packages" {
                return Self::handle_get_org_packages(parts[0], db_dir);
            }
        }

        // --- 5. Audit Logs ---
        if path == "/api/v1/audit_logs/verify" && method == "GET" {
            return Self::handle_verify_audit_logs(headers, db_dir);
        }
        if path.starts_with("/api/v1/audit_logs") && method == "GET" {
            return Self::handle_get_audit_logs(headers, path, db_dir);
        }

        // --- 6. POST /api/v1/packages/publish ---
        if method == "POST" && path == "/api/v1/packages/publish" {
            return Self::handle_publish(body, headers, db_dir);
        }

        // --- 7. GET /api/v1/search?q=<query>&page=1&limit=20 ---
        if method == "GET" && path.starts_with("/api/v1/search") {
            return Self::handle_search(path, db_dir);
        }

        // --- 8. /api/v1/packages/<name>... ---
        if path.starts_with("/api/v1/packages/") {
            let sub_path = &path["/api/v1/packages/".len()..];
            let parts: Vec<&str> = sub_path.split('/').collect();

            // Check if this is a scoped package: @org/pkg
            if parts.len() >= 2 && parts[0].starts_with('@') {
                let pkg_name = format!("{}/{}", parts[0], parts[1]);
                if parts.len() == 2 && method == "GET" {
                    return Self::handle_get_package_index(&pkg_name, db_dir);
                }
                if parts.len() == 3 {
                    if parts[2] == "versions" && method == "GET" {
                        return Self::handle_get_package_index(&pkg_name, db_dir);
                    }
                    if parts[2] == "owners" {
                        if method == "GET" {
                            return Self::handle_get_package_owners(&pkg_name, db_dir);
                        }
                        if method == "POST" {
                            return Self::handle_add_package_owner(
                                body,
                                headers,
                                Some(&pkg_name),
                                db_dir,
                            );
                        }
                        if method == "DELETE" {
                            return Self::handle_remove_package_owner(
                                body,
                                headers,
                                Some(&pkg_name),
                                db_dir,
                            );
                        }
                    } else if method == "GET" {
                        return Self::handle_get_package_version(&pkg_name, parts[2], db_dir);
                    }
                }
                if parts.len() == 4 {
                    if method == "GET" && (parts[3] == "readme" || parts[3] == "doc") {
                        return Self::handle_get_package_readme(&pkg_name, parts[2], db_dir);
                    }
                    if method == "GET" && parts[3] == "download" {
                        return Self::handle_download_package(&pkg_name, parts[2], db_dir);
                    }
                    if method == "GET" && parts[3] == "signature" {
                        return Self::handle_get_signature(&pkg_name, parts[2], db_dir);
                    }
                    if method == "POST" && parts[3] == "yank" {
                        return Self::handle_yank(&pkg_name, parts[2], headers, db_dir);
                    }
                    if method == "POST" && parts[3] == "unyank" {
                        return Self::handle_unyank(&pkg_name, parts[2], headers, db_dir);
                    }
                    if method == "POST" && parts[3] == "deprecate" {
                        return Self::handle_deprecate(&pkg_name, parts[2], body, headers, db_dir);
                    }
                    if method == "POST" && parts[3] == "undeprecate" {
                        return Self::handle_undeprecate(&pkg_name, parts[2], headers, db_dir);
                    }
                }
            } else {
                // Non-scoped package
                if method == "GET" && parts.len() == 1 {
                    return Self::handle_get_package_index(parts[0], db_dir);
                }
                if parts.len() == 2 {
                    if parts[1] == "versions" && method == "GET" {
                        return Self::handle_get_package_index(parts[0], db_dir);
                    }
                    if parts[1] == "owners" {
                        if method == "GET" {
                            return Self::handle_get_package_owners(parts[0], db_dir);
                        }
                        if method == "POST" {
                            return Self::handle_add_package_owner(
                                body,
                                headers,
                                Some(parts[0]),
                                db_dir,
                            );
                        }
                        if method == "DELETE" {
                            return Self::handle_remove_package_owner(
                                body,
                                headers,
                                Some(parts[0]),
                                db_dir,
                            );
                        }
                    } else if method == "GET" {
                        return Self::handle_get_package_version(parts[0], parts[1], db_dir);
                    }
                }
                if parts.len() == 3 {
                    if method == "GET" && (parts[2] == "readme" || parts[2] == "doc") {
                        return Self::handle_get_package_readme(parts[0], parts[1], db_dir);
                    }
                    if method == "GET" && parts[2] == "download" {
                        return Self::handle_download_package(parts[0], parts[1], db_dir);
                    }
                    if method == "GET" && parts[2] == "signature" {
                        return Self::handle_get_signature(parts[0], parts[1], db_dir);
                    }
                    if method == "POST" && parts[2] == "yank" {
                        return Self::handle_yank(parts[0], parts[1], headers, db_dir);
                    }
                    if method == "POST" && parts[2] == "unyank" {
                        return Self::handle_unyank(parts[0], parts[1], headers, db_dir);
                    }
                    if method == "POST" && parts[2] == "deprecate" {
                        return Self::handle_deprecate(parts[0], parts[1], body, headers, db_dir);
                    }
                    if method == "POST" && parts[2] == "undeprecate" {
                        return Self::handle_undeprecate(parts[0], parts[1], headers, db_dir);
                    }
                }
            }
        }

        // --- 9. /api/v1/advisories ---
        if path.starts_with("/api/v1/advisories") {
            if method == "GET" {
                return Self::handle_get_advisories(path, db_dir);
            }
            if method == "POST" {
                return Self::handle_post_advisory(body, headers, db_dir);
            }
        }

        // --- 10. Admin User Role Management ---
        if method == "POST" && path == "/api/v1/admin/users/role" {
            return Self::handle_admin_update_role(body, headers, db_dir);
        }

        (
            "404 Not Found",
            b"{\"error\":\"Endpoint not found\"}".to_vec(),
            "application/json",
        )
    }

    fn authenticate_token(
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> Result<RegistryUser, (&'static str, Vec<u8>, &'static str)> {
        let auth_token = match headers.get("authorization") {
            Some(h) if h.starts_with("Bearer ") => h[7..].trim(),
            _ => {
                return Err((
                    "401 Unauthorized",
                    b"{\"error\":\"Missing or invalid Authorization header\"}".to_vec(),
                    "application/json",
                ));
            }
        };

        let _user_lock = USERS_LOCK.lock().unwrap();
        let users = UsersStore::load(db_dir);

        if let Some(user) = users
            .iter()
            .find(|u| ct_eq(u.token.as_bytes(), auth_token.as_bytes()) && !u.token.is_empty())
        {
            Ok(user.clone())
        } else {
            Err((
                "401 Unauthorized",
                b"{\"error\":\"Invalid or expired authentication token\"}".to_vec(),
                "application/json",
            ))
        }
    }

    fn handle_login(body: &[u8], db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        #[derive(Deserialize)]
        struct LoginReq {
            username: String,
            password: Option<String>,
        }
        let req: LoginReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(_) => {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Invalid JSON login payload\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let raw_pass = match req.password.as_deref() {
            Some(p) if !p.trim().is_empty() => p.trim(),
            _ => {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"password is required\"}".to_vec(),
                    "application/json",
                );
            }
        };

        // Hash outside the users lock: PBKDF2 is slow on purpose.
        let stored_hash = {
            let _user_lock = USERS_LOCK.lock().unwrap();
            UsersStore::load(db_dir)
                .into_iter()
                .find(|u| u.username == req.username)
                .map(|u| u.password_hash)
        };
        let Some(stored_hash) = stored_hash else {
            return (
                "401 Unauthorized",
                b"{\"error\":\"User does not exist. Please register first.\"}".to_vec(),
                "application/json",
            );
        };
        // Some(None) = matches, keep the hash; Some(Some(h)) = matches a legacy hash, store `h`.
        let upgrade = match verify_password(raw_pass, &stored_hash) {
            Some(upgrade) => upgrade,
            None => {
                return (
                    "401 Unauthorized",
                    b"{\"error\":\"Invalid password for user\"}".to_vec(),
                    "application/json",
                );
            }
        };
        let token = new_token();

        let _user_lock = USERS_LOCK.lock().unwrap();
        let mut users = UsersStore::load(db_dir);

        if let Some(user) = users.iter_mut().find(|u| u.username == req.username) {
            user.token = token.clone();
            if let Some(new_hash) = upgrade {
                user.password_hash = new_hash;
            }
        } else {
            return (
                "401 Unauthorized",
                b"{\"error\":\"User does not exist. Please register first.\"}".to_vec(),
                "application/json",
            );
        }

        if let Err(e) = UsersStore::save(&users, db_dir) {
            let err_msg = format!("{{\"error\":\"Failed to persist user session: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "token": token,
            "username": req.username,
            "status": "authenticated"
        });

        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    fn handle_register(body: &[u8], db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        #[derive(Deserialize)]
        struct RegisterReq {
            username: String,
            password: Option<String>,
            pubkey_hex: String,
        }
        let req: RegisterReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(_) => {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Invalid JSON register payload\"}".to_vec(),
                    "application/json",
                );
            }
        };

        if req.username.trim().is_empty() || req.pubkey_hex.trim().is_empty() {
            return (
                "400 Bad Request",
                b"{\"error\":\"Username and public key are required and cannot be empty\"}"
                    .to_vec(),
                "application/json",
            );
        }

        let raw_pass = match &req.password {
            Some(p) if !p.trim().is_empty() => p.trim(),
            _ => {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Password is required and cannot be empty\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let pass_hash = hash_password(raw_pass);
        let token = new_token();

        let _user_lock = USERS_LOCK.lock().unwrap();
        let mut users = UsersStore::load(db_dir);

        if users.iter().any(|u| u.username == req.username) {
            return (
                "409 Conflict",
                b"{\"error\":\"Username already registered\"}".to_vec(),
                "application/json",
            );
        }

        // Bootstrap the very first registered user as Admin on a fresh local/test instance
        // (unless disabled via SALIVO_DISABLE_AUTO_ADMIN_BOOTSTRAP in production);
        // ALL subsequent public registrations are strictly assigned Developer role.
        let auto_admin_allowed = std::env::var("SALIVO_DISABLE_AUTO_ADMIN_BOOTSTRAP").is_err();
        let role = if users.is_empty() && auto_admin_allowed {
            UserRole::Admin
        } else {
            UserRole::Developer
        };

        let new_user = RegistryUser {
            username: req.username.clone(),
            password_hash: pass_hash,
            token: token.clone(),
            pubkeys: vec![req.pubkey_hex.clone()],
            role,
        };

        users.push(new_user);
        if let Err(e) = UsersStore::save(&users, db_dir) {
            let err_msg = format!(
                "{{\"error\":\"Failed to persist user registration: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "token": token,
            "username": req.username,
            "role": format!("{:?}", role),
            "status": "registered"
        });

        (
            "201 Created",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    fn handle_admin_update_role(
        body: &[u8],
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let caller = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(resp) => return resp,
        };

        if caller.role != UserRole::Admin {
            return (
                "403 Forbidden",
                b"{\"error\":\"Forbidden: Only Administrators can manage user roles\"}".to_vec(),
                "application/json",
            );
        }

        #[derive(Deserialize)]
        struct UpdateRoleReq {
            username: String,
            role: UserRole,
        }

        let req: UpdateRoleReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid JSON role update payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        let _user_lock = USERS_LOCK.lock().unwrap();
        let mut users = UsersStore::load(db_dir);
        let orig_users = users.clone();

        let target = match users.iter_mut().find(|u| u.username == req.username) {
            Some(u) => u,
            None => {
                return (
                    "404 Not Found",
                    b"{\"error\":\"Target user not found\"}".to_vec(),
                    "application/json",
                );
            }
        };

        target.role = req.role;

        if let Err(e) = UsersStore::save(&users, db_dir) {
            let err_msg = format!(
                "{{\"error\":\"Failed to persist user role update: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta = HashMap::new();
        meta.insert("target_user".to_string(), req.username.clone());
        meta.insert("role".to_string(), format!("{:?}", req.role));
        if let Err(e) = audit_store.record(
            &caller.username,
            "user.role_update",
            "user",
            &req.username,
            meta,
            db_dir,
        ) {
            // Revert users state on audit write failure
            let rb_res = UsersStore::save(&orig_users, db_dir);
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "success": true,
            "username": req.username,
            "role": req.role
        });

        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    pub fn set_user_role(db_dir: &Path, username: &str, role: UserRole) -> Result<(), String> {
        let _user_lock = USERS_LOCK.lock().unwrap();
        let mut users = UsersStore::load(db_dir);

        let target = users
            .iter_mut()
            .find(|u| u.username == username)
            .ok_or_else(|| format!("User '{}' not found", username))?;
        target.role = role;

        UsersStore::save(&users, db_dir)
            .map_err(|e| format!("Failed to write users file: {}", e))?;
        Ok(())
    }

    fn handle_publish(
        body: &[u8],
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        // Enforce maximum payload size limit (25MB)
        if body.len() > 25 * 1024 * 1024 {
            return (
                "413 Payload Too Large",
                b"{\"error\":\"Package upload payload exceeds maximum 25MB size limit\"}".to_vec(),
                "application/json",
            );
        }

        // Authenticate bearer token
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(resp) => return resp,
        };

        #[derive(Deserialize)]
        struct PublishPayload {
            metadata: PublishedPackageMetadata,
            archive: PublishedPackageArchive,
        }

        let payload: PublishPayload = match serde_json::from_slice(body) {
            Ok(p) => p,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid publish payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        let mut meta = payload.metadata;

        // 0. Check for revoked publisher public keys
        {
            let _rev_lock = REVOKED_KEYS_LOCK.lock().unwrap();
            let rev_store = RevokedKeysStore::load(db_dir);
            if rev_store.is_revoked(&meta.publisher_pubkey_hex) {
                return (
                    "403 Forbidden",
                    b"{\"error\":\"Publisher public key has been revoked\"}".to_vec(),
                    "application/json",
                );
            }
        }

        // 1. Validate package name
        if let Err(e) = crate::manifest::validate_package_name(&meta.name) {
            let err_msg = format!("{{\"error\":\"Invalid package name: {}\"}}", e);
            return ("400 Bad Request", err_msg.into_bytes(), "application/json");
        }

        // 1b. Scoped packages (@org/pkg) check org membership / publishing permissions
        if meta.name.starts_with('@') {
            if let Some(stripped) = meta.name.strip_prefix('@') {
                if let Some(org_name) = stripped.split('/').next() {
                    let _org_lock = ORGS_LOCK.lock().unwrap();
                    let org_store = OrganizationStore::load(db_dir);
                    if !org_store.can_publish_for_org(org_name, &user.username)
                        && user.role != UserRole::Admin
                    {
                        return (
                            "403 Forbidden",
                            b"{\"error\":\"Unauthorized: user does not have publishing permissions for this organization namespace\"}".to_vec(),
                            "application/json",
                        );
                    }
                }
            }
        }

        // 2. Validate semver version
        if let Err(e) = crate::semver::SemVer::parse(&meta.version) {
            let err_msg = format!("{{\"error\":\"Invalid package version: {}\"}}", e);
            return ("400 Bad Request", err_msg.into_bytes(), "application/json");
        }

        // 3. Validate package archive file paths for path traversal & disallowed binary extensions
        let disallowed_exts = [
            ".exe", ".dll", ".so", ".dylib", ".bat", ".cmd", ".vbs", ".msi", ".jar",
        ];
        for (rel_path, _) in &payload.archive.files {
            if !is_safe_archive_path(rel_path) {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Path traversal attempt detected in archive file path\"}"
                        .to_vec(),
                    "application/json",
                );
            }

            let lower = rel_path.to_lowercase();
            if disallowed_exts.iter().any(|ext| lower.ends_with(ext)) {
                let err_msg = format!(
                    "{{\"error\":\"Security violation: binary or executable file not allowed in package archive: '{}'\"}}",
                    rel_path
                );
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        }

        // 4. Verify SHA-256 checksum across archive files
        let mut hasher = Sha256::new();
        let mut sorted_files = payload.archive.files.clone();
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
            return (
                "400 Bad Request",
                b"{\"error\":\"Checksum verification mismatch\"}".to_vec(),
                "application/json",
            );
        }

        // 5. Verify Ed25519 signature
        if !user.pubkeys.contains(&meta.publisher_pubkey_hex) {
            return (
                "403 Forbidden",
                b"{\"error\":\"User is not authorized to use this public key\"}".to_vec(),
                "application/json",
            );
        }

        let pubkey = match Ed25519PublicKey::from_hex(&meta.publisher_pubkey_hex) {
            Ok(k) => k,
            Err(_) => {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Invalid publisher public key\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let sig = match Ed25519Signature::from_hex(&meta.signature_hex) {
            Ok(s) => s,
            Err(_) => {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Invalid Ed25519 signature format\"}".to_vec(),
                    "application/json",
                );
            }
        };

        if !pubkey.verify(meta.checksum.as_bytes(), &sig) {
            return (
                "400 Bad Request",
                b"{\"error\":\"Ed25519 signature verification failed\"}".to_vec(),
                "application/json",
            );
        }

        // Stage 34.6: an attestation must be signed by this user's key, as this user, for exactly
        // this package, version and archive
        if let Some(att) = &meta.attestation {
            let mut policy = crate::supply_chain::TrustPolicy::default();
            policy.add_key(&user.username.to_ascii_lowercase(), &pubkey);
            let expected = crate::supply_chain::Expected {
                name: &meta.name,
                version: &meta.version,
                artifact_digest: &calc_checksum,
                target: None,
            };
            if let Err(e) = policy.verify(att, &expected) {
                let body = serde_json::json!({ "error": format!("Attestation rejected: {}", e) });
                return (
                    "400 Bad Request",
                    body.to_string().into_bytes(),
                    "application/json",
                );
            }
        }

        // Guarantee publisher_identity and published_at are set
        meta.publisher_identity = user.username.clone();
        if meta.published_at == 0 || meta.published_at < 1_000_000_000 {
            meta.published_at = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
        }

        let pkg_dir = db_dir.join("packages").join(&meta.name).join(&meta.version);

        // Prepare package in unique temporary staging directory
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let pid = std::process::id();
        let safe_tmp_name = meta.name.replace(['/', '@'], "_");
        let tmp_pkg_dir = db_dir.join("packages").join(format!(
            ".tmp_pub_{}_{}_{}_{}",
            safe_tmp_name, meta.version, pid, nanos
        ));

        if let Err(e) = fs::create_dir_all(&tmp_pkg_dir) {
            let err_msg = format!(
                "{{\"error\":\"Failed to create temporary upload directory: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let meta_json = match serde_json::to_string_pretty(&meta) {
            Ok(j) => j,
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp_pkg_dir);
                let err_msg = format!("{{\"error\":\"Failed to serialize metadata: {}\"}}", e);
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        };

        let arch_json = match serde_json::to_string_pretty(&payload.archive) {
            Ok(j) => j,
            Err(e) => {
                let _ = fs::remove_dir_all(&tmp_pkg_dir);
                let err_msg = format!("{{\"error\":\"Failed to serialize archive: {}\"}}", e);
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        };

        if let Err(e) = atomic_write_file(&tmp_pkg_dir.join("metadata.json"), meta_json.as_bytes())
        {
            let _ = fs::remove_dir_all(&tmp_pkg_dir);
            let err_msg = format!("{{\"error\":\"Failed to persist metadata: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        if let Err(e) = atomic_write_file(&tmp_pkg_dir.join("archive.json"), arch_json.as_bytes()) {
            let _ = fs::remove_dir_all(&tmp_pkg_dir);
            let err_msg = format!("{{\"error\":\"Failed to persist archive: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        // Critical transaction section under OWNERS_LOCK
        let _guard = OWNERS_LOCK.lock().unwrap();
        let mut owners_db = PackageOwners::load(db_dir);
        let orig_owners_db = owners_db.clone();

        let is_new_package = if owners_db.owners.contains_key(&meta.name) {
            if !owners_db.is_owner(&meta.name, &user.username) && user.role != UserRole::Admin {
                let _ = fs::remove_dir_all(&tmp_pkg_dir);
                return (
                    "403 Forbidden",
                    b"{\"error\":\"Publisher authorization failed: user is not an authorized owner or maintainer of this package\"}".to_vec(),
                    "application/json",
                );
            }
            false
        } else {
            true
        };

        if pkg_dir.exists() {
            let _ = fs::remove_dir_all(&tmp_pkg_dir);
            return (
                "409 Conflict",
                b"{\"error\":\"Duplicate package version: immutable version already published\"}"
                    .to_vec(),
                "application/json",
            );
        }

        if let Some(parent) = pkg_dir.parent() {
            let _ = fs::create_dir_all(parent);
        }

        // Register transaction intent in Write-Ahead Journal
        let tx_intent = TxIntent::PublishPackage {
            name: meta.name.clone(),
            version: meta.version.clone(),
            is_new_package,
            publisher: user.username.clone(),
        };
        let tx_id = TransactionJournal::begin(db_dir, tx_intent).ok();

        if fs::rename(&tmp_pkg_dir, &pkg_dir).is_err() {
            let _ = fs::remove_dir_all(&tmp_pkg_dir);
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            return (
                "409 Conflict",
                b"{\"error\":\"Duplicate package version or atomic rename failed\"}".to_vec(),
                "application/json",
            );
        }

        // Package is now officially visible on disk.
        // If this was the first publication of this package, commit ownership!
        if is_new_package {
            owners_db.register_initial_owner(&meta.name, &user.username);
            if let Err(e) = owners_db.save(db_dir) {
                let _ = fs::remove_dir_all(&pkg_dir);
                if let Some(ref id) = tx_id {
                    let _ = TransactionJournal::rollback(db_dir, id);
                }
                let err_msg = format!(
                    "{{\"error\":\"Failed to persist package ownership: {}\"}}",
                    e
                );
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        }
        drop(_guard);

        // Record immutable audit event
        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta_map = HashMap::new();
        meta_map.insert("name".to_string(), meta.name.clone());
        meta_map.insert("version".to_string(), meta.version.clone());
        meta_map.insert("checksum".to_string(), meta.checksum.clone());
        if let Err(e) = audit_store.record(
            &user.username,
            "package.publish",
            "package",
            &meta.name,
            meta_map,
            db_dir,
        ) {
            // Fail-closed atomic rollback: clean up package directory & revert ownership if new package
            let mut rb_errors = Vec::new();
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            if let Err(rb_e) = fs::remove_dir_all(&pkg_dir) {
                rb_errors.push(format!("remove pkg_dir failed: {}", rb_e));
            }
            if is_new_package {
                let _guard = OWNERS_LOCK.lock().unwrap();
                if let Err(rb_e) = orig_owners_db.save(db_dir) {
                    rb_errors.push(format!("revert owners_db failed: {}", rb_e));
                }
                if let Some(base_dir) = pkg_dir.parent() {
                    let _ = fs::remove_dir(base_dir);
                }
            }
            let err_msg = if rb_errors.is_empty() {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            } else {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e,
                    rb_errors.join(", ")
                )
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        // Commit search index before committing transaction journal
        if let Err(e) = SearchIndexStore::update_package_entry(db_dir, &meta.name) {
            let mut rb_errors = Vec::new();
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            if let Err(pkg_rb) = fs::remove_dir_all(&pkg_dir) {
                rb_errors.push(format!("remove pkg_dir failed: {}", pkg_rb));
            }
            if is_new_package {
                let _guard = OWNERS_LOCK.lock().unwrap();
                if let Err(rb_e) = orig_owners_db.save(db_dir) {
                    rb_errors.push(format!("revert owners_db failed: {}", rb_e));
                }
                if let Some(base_dir) = pkg_dir.parent() {
                    let _ = fs::remove_dir(base_dir);
                }
            }
            let err_msg = if rb_errors.is_empty() {
                format!("{{\"error\":\"Failed to update search index: {}\"}}", e)
            } else {
                format!(
                    "{{\"error\":\"Failed to update search index: {}; CRITICAL: rollback also failed: {}\"}}",
                    e,
                    rb_errors.join(", ")
                )
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        // Commit transaction in Journal
        if let Some(ref id) = tx_id {
            if let Err(e) = TransactionJournal::commit(db_dir, id) {
                let mut rb_errors = Vec::new();
                if let Err(rb_j) = TransactionJournal::rollback(db_dir, id) {
                    rb_errors.push(format!("rollback journal failed: {}", rb_j));
                }
                if let Err(pkg_rb) = fs::remove_dir_all(&pkg_dir) {
                    rb_errors.push(format!("remove pkg_dir failed: {}", pkg_rb));
                }
                if is_new_package {
                    let _guard = OWNERS_LOCK.lock().unwrap();
                    if let Err(rb_e) = orig_owners_db.save(db_dir) {
                        rb_errors.push(format!("revert owners_db failed: {}", rb_e));
                    }
                    if let Some(base_dir) = pkg_dir.parent() {
                        let _ = fs::remove_dir(base_dir);
                    }
                }
                let _ = SearchIndexStore::update_package_entry(db_dir, &meta.name);
                let err_msg = if rb_errors.is_empty() {
                    format!(
                        "{{\"error\":\"Failed to commit transaction journal: {}\"}}",
                        e
                    )
                } else {
                    format!(
                        "{{\"error\":\"Failed to commit transaction journal: {}; CRITICAL: rollback also failed: {}\"}}",
                        e,
                        rb_errors.join(", ")
                    )
                };
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        }

        let authoritative_url = Self::get_authoritative_endpoint(db_dir, headers);
        if let Err(repl_err) = Self::record_replication_event(
            db_dir,
            crate::federation::ReplicationEventType::PackagePublished {
                metadata: meta.clone(),
                archive_checksum: meta.checksum.clone(),
                archive_size: 0,
                archive_url: authoritative_url,
            },
        ) {
            let mut rb_errors = Vec::new();
            if let Some(ref id) = tx_id {
                if let Err(rb_j) = TransactionJournal::rollback(db_dir, id) {
                    rb_errors.push(format!("rollback journal failed: {}", rb_j));
                }
            }
            if let Err(pkg_rb) = fs::remove_dir_all(&pkg_dir) {
                rb_errors.push(format!("remove pkg_dir failed: {}", pkg_rb));
            }
            if is_new_package {
                let _guard = OWNERS_LOCK.lock().unwrap();
                if let Err(rb_e) = orig_owners_db.save(db_dir) {
                    rb_errors.push(format!("revert owners_db failed: {}", rb_e));
                }
                if let Some(base_dir) = pkg_dir.parent() {
                    let _ = fs::remove_dir(base_dir);
                }
            }
            let _ = SearchIndexStore::update_package_entry(db_dir, &meta.name);
            let err_msg = if rb_errors.is_empty() {
                format!(
                    "{{\"error\":\"Failed to record replication event: {}\"}}",
                    repl_err
                )
            } else {
                format!(
                    "{{\"error\":\"Failed to record replication event: {}; CRITICAL: rollback also failed: {}\"}}",
                    repl_err,
                    rb_errors.join(", ")
                )
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "status": "published",
            "name": meta.name,
            "version": meta.version,
            "checksum": meta.checksum
        });

        (
            "201 Created",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_get_package_index(
        name: &str,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let pkg_base = db_dir.join("packages").join(name);
        if !pkg_base.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package not found\"}".to_vec(),
                "application/json",
            );
        }

        let mut versions = Vec::new();
        if let Ok(entries) = fs::read_dir(&pkg_base) {
            for entry in entries.flatten() {
                if entry.path().is_dir() {
                    let meta_file = entry.path().join("metadata.json");
                    if meta_file.exists() {
                        if let Ok(content) = fs::read(&meta_file) {
                            if let Ok(meta) =
                                serde_json::from_slice::<PublishedPackageMetadata>(&content)
                            {
                                versions.push(meta);
                            }
                        }
                    }
                }
            }
        }

        // Sort versions deterministically by SemVer
        versions.sort_by(|a, b| {
            let va = crate::semver::SemVer::parse(&a.version).ok();
            let vb = crate::semver::SemVer::parse(&b.version).ok();
            match (va, vb) {
                (Some(sa), Some(sb)) => sa.cmp(&sb),
                _ => a.version.cmp(&b.version),
            }
        });

        let resp = serde_json::json!({
            "name": name,
            "versions": versions
        });

        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_get_package_version(
        name: &str,
        version: &str,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let meta_path = db_dir
            .join("packages")
            .join(name)
            .join(version)
            .join("metadata.json");
        if !meta_path.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package version not found\"}".to_vec(),
                "application/json",
            );
        }

        match fs::read(&meta_path) {
            Ok(bytes) => ("200 OK", bytes, "application/json"),
            Err(_) => (
                "500 Internal Server Error",
                b"{\"error\":\"Failed to read package metadata\"}".to_vec(),
                "application/json",
            ),
        }
    }

    fn handle_download_package(
        name: &str,
        version: &str,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let arch_path = db_dir
            .join("packages")
            .join(name)
            .join(version)
            .join("archive.json");
        if !arch_path.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package archive not found\"}".to_vec(),
                "application/json",
            );
        }

        let bytes = match fs::read(&arch_path) {
            Ok(b) => b,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to read package archive\"}".to_vec(),
                    "application/json",
                );
            }
        };

        // Increment download counters with explicit persistence error propagation
        if let Err(e) = DownloadsStore::increment(db_dir, name) {
            let err_msg = format!(
                "{{\"error\":\"Failed to persist download statistics: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        ("200 OK", bytes, "application/json")
    }

    fn handle_get_signature(
        name: &str,
        version: &str,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let meta_path = db_dir
            .join("packages")
            .join(name)
            .join(version)
            .join("metadata.json");
        if !meta_path.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package version not found\"}".to_vec(),
                "application/json",
            );
        }

        let bytes = match fs::read(&meta_path) {
            Ok(b) => b,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to read package metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let meta: PublishedPackageMetadata = match serde_json::from_slice(&bytes) {
            Ok(m) => m,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to parse package metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let resp = serde_json::json!({
            "signature": meta.signature_hex,
            "pubkey": meta.publisher_pubkey_hex,
            "checksum": meta.checksum
        });

        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_get_package_readme(
        name: &str,
        version: &str,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let pkg_dir = db_dir.join("packages").join(name).join(version);
        if !pkg_dir.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package version not found\"}".to_vec(),
                "application/json",
            );
        }

        let arch_path = pkg_dir.join("archive.json");
        if !arch_path.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package archive not found\"}".to_vec(),
                "application/json",
            );
        }

        let bytes = match fs::read(&arch_path) {
            Ok(b) => b,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to read package archive\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let archive: PublishedPackageArchive = match serde_json::from_slice(&bytes) {
            Ok(a) => a,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to parse package archive\"}".to_vec(),
                    "application/json",
                );
            }
        };

        // Search for README / documentation files in the package archive
        let readme_file = archive.files.iter().find(|(path, _)| {
            let lower = path.to_lowercase();
            lower == "readme.md"
                || lower == "readme"
                || lower == "readme.txt"
                || lower == "docs/readme.md"
                || lower == "docs/index.md"
                || lower.ends_with("/readme.md")
        });

        if let Some((fname, content_bytes)) = readme_file {
            let content_str = String::from_utf8_lossy(content_bytes).to_string();
            let resp = serde_json::json!({
                "name": name,
                "version": version,
                "filename": fname,
                "content": content_str
            });
            (
                "200 OK",
                serde_json::to_vec(&resp).unwrap_or_default(),
                "application/json",
            )
        } else {
            (
                "404 Not Found",
                b"{\"error\":\"No README or documentation found in package archive\"}".to_vec(),
                "application/json",
            )
        }
    }

    fn parse_query_params(url: &str) -> HashMap<String, String> {
        let mut params = HashMap::new();
        if let Some(idx) = url.find('?') {
            let query_str = &url[idx + 1..];
            for pair in query_str.split('&') {
                if let Some(eq_idx) = pair.find('=') {
                    let key = pair[..eq_idx].trim().to_string();
                    let val = pair[eq_idx + 1..].trim().to_string();
                    params.insert(key, val);
                } else if !pair.trim().is_empty() {
                    params.insert(pair.trim().to_string(), String::new());
                }
            }
        }
        params
    }

    fn handle_search(path_and_query: &str, db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        let params = Self::parse_query_params(path_and_query);
        let q = params
            .get("q")
            .or_else(|| params.get("query"))
            .map(|s| s.trim().to_lowercase())
            .unwrap_or_default();

        let page: usize = params
            .get("page")
            .and_then(|p| p.parse().ok())
            .unwrap_or(1)
            .max(1);

        let limit: usize = params
            .get("limit")
            .and_then(|l| l.parse().ok())
            .unwrap_or(20)
            .clamp(1, 100);

        let offset: usize = if let Some(o) = params.get("offset").and_then(|o| o.parse().ok()) {
            o
        } else {
            (page - 1) * limit
        };

        // Instant query on pre-aggregated search index (zero recursive filesystem scan!)
        let search_index = SearchIndexStore::load(db_dir);
        let mut matching_items: Vec<serde_json::Value> = Vec::new();

        for (pkg_name, entry) in &search_index.packages {
            let matches_query = q.is_empty()
                || pkg_name.to_lowercase().contains(&q)
                || entry.description.to_lowercase().contains(&q)
                || entry.authors.iter().any(|a| a.to_lowercase().contains(&q))
                || entry.publisher.to_lowercase().contains(&q)
                || entry.license.to_lowercase().contains(&q);

            if matches_query {
                matching_items.push(serde_json::json!({
                    "name": entry.name,
                    "latest_version": entry.latest_version,
                    "description": entry.description,
                    "authors": entry.authors,
                    "license": entry.license,
                    "publisher": entry.publisher,
                    "is_yanked": entry.is_yanked,
                    "versions": entry.versions,
                }));
            }
        }

        // Sort results deterministically by name
        matching_items.sort_by(|a, b| {
            let na = a.get("name").and_then(|n| n.as_str()).unwrap_or("");
            let nb = b.get("name").and_then(|n| n.as_str()).unwrap_or("");
            na.cmp(nb)
        });

        let total = matching_items.len();
        let total_pages = if total == 0 {
            1
        } else {
            (total + limit - 1) / limit
        };

        let paginated_results = if offset >= total {
            Vec::new()
        } else {
            matching_items[offset..(offset + limit).min(total)].to_vec()
        };

        let resp = serde_json::json!({
            "results": paginated_results,
            "total": total,
            "page": page,
            "limit": limit,
            "total_pages": total_pages,
            "offset": offset
        });

        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    fn handle_yank(
        name: &str,
        version: &str,
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(resp) => return resp,
        };
        let username = user.username.clone();

        let _guard = OWNERS_LOCK.lock().unwrap();
        let owners_db = PackageOwners::load(db_dir);
        if !owners_db.is_owner(name, &username) {
            return (
                "403 Forbidden",
                b"{\"error\":\"User is not an authorized owner\"}".to_vec(),
                "application/json",
            );
        }

        let meta_path = db_dir
            .join("packages")
            .join(name)
            .join(version)
            .join("metadata.json");

        if !meta_path.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package version not found\"}".to_vec(),
                "application/json",
            );
        }

        let bytes = match fs::read(&meta_path) {
            Ok(b) => b,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to read metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let mut meta: PublishedPackageMetadata = match serde_json::from_slice(&bytes) {
            Ok(m) => m,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to parse metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let orig_meta = meta.clone();
        meta.is_yanked = true;
        let meta_json = serde_json::to_string_pretty(&meta).unwrap_or_default();

        let tx_intent = TxIntent::YankPackage {
            name: name.to_string(),
            version: version.to_string(),
        };
        let tx_id = TransactionJournal::begin(db_dir, tx_intent).ok();

        if let Err(e) = atomic_write_file(&meta_path, meta_json.as_bytes()) {
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            let err_msg = format!("{{\"error\":\"Failed to persist yanked state: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta_map = HashMap::new();
        meta_map.insert("name".to_string(), name.to_string());
        meta_map.insert("version".to_string(), version.to_string());
        if let Err(e) = audit_store.record(
            &user.username,
            "package.yank",
            "package",
            name,
            meta_map,
            db_dir,
        ) {
            // Revert metadata state on audit write failure
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
            let rb_res = atomic_write_file(&meta_path, orig_json.as_bytes());
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        // Commit search index before committing transaction journal
        if let Err(e) = SearchIndexStore::update_package_entry(db_dir, name) {
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
            let rb_res = atomic_write_file(&meta_path, orig_json.as_bytes());
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to update search index on yank: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!(
                    "{{\"error\":\"Failed to update search index on yank: {}\"}}",
                    e
                )
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        if let Some(ref id) = tx_id {
            if let Err(e) = TransactionJournal::commit(db_dir, id) {
                let mut rb_errors = Vec::new();
                if let Err(rb_j) = TransactionJournal::rollback(db_dir, id) {
                    rb_errors.push(format!("rollback journal failed: {}", rb_j));
                }
                let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
                if let Err(rb_e) = atomic_write_file(&meta_path, orig_json.as_bytes()) {
                    rb_errors.push(format!("revert metadata failed: {}", rb_e));
                }
                let _ = SearchIndexStore::update_package_entry(db_dir, name);
                let err_msg = if rb_errors.is_empty() {
                    format!(
                        "{{\"error\":\"Failed to commit transaction journal on yank: {}\"}}",
                        e
                    )
                } else {
                    format!(
                        "{{\"error\":\"Failed to commit transaction journal on yank: {}; CRITICAL: rollback also failed: {}\"}}",
                        e,
                        rb_errors.join(", ")
                    )
                };
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        }

        if let Err(repl_err) = Self::record_replication_event(
            db_dir,
            crate::federation::ReplicationEventType::PackageYanked {
                name: name.to_string(),
                version: version.to_string(),
                reason: "Yanked by owner".to_string(),
            },
        ) {
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
            let _ = atomic_write_file(&meta_path, orig_json.as_bytes());
            let _ = SearchIndexStore::update_package_entry(db_dir, name);
            let err_msg = format!(
                "{{\"error\":\"Replication event recording failed on yank: {}\"}}",
                repl_err
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        (
            "200 OK",
            b"{\"status\":\"yanked\"}".to_vec(),
            "application/json",
        )
    }

    fn handle_unyank(
        name: &str,
        version: &str,
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(resp) => return resp,
        };
        let username = user.username.clone();

        let _guard = OWNERS_LOCK.lock().unwrap();
        let owners_db = PackageOwners::load(db_dir);
        if !owners_db.is_owner(name, &username) {
            return (
                "403 Forbidden",
                b"{\"error\":\"User is not an authorized owner\"}".to_vec(),
                "application/json",
            );
        }

        let meta_path = db_dir
            .join("packages")
            .join(name)
            .join(version)
            .join("metadata.json");
        if !meta_path.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package version not found\"}".to_vec(),
                "application/json",
            );
        }

        let bytes = match fs::read(&meta_path) {
            Ok(b) => b,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to read metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let mut meta: PublishedPackageMetadata = match serde_json::from_slice(&bytes) {
            Ok(m) => m,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to parse metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let orig_meta = meta.clone();
        meta.is_yanked = false;
        let meta_json = serde_json::to_string_pretty(&meta).unwrap_or_default();

        let tx_intent = TxIntent::UnyankPackage {
            name: name.to_string(),
            version: version.to_string(),
        };
        let tx_id = TransactionJournal::begin(db_dir, tx_intent).ok();

        if let Err(e) = atomic_write_file(&meta_path, meta_json.as_bytes()) {
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            let err_msg = format!("{{\"error\":\"Failed to persist unyanked state: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta_map = HashMap::new();
        meta_map.insert("name".to_string(), name.to_string());
        meta_map.insert("version".to_string(), version.to_string());
        if let Err(e) = audit_store.record(
            &user.username,
            "package.unyank",
            "package",
            name,
            meta_map,
            db_dir,
        ) {
            // Revert metadata state on audit write failure
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
            let rb_res = atomic_write_file(&meta_path, orig_json.as_bytes());
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        // Commit search index before committing transaction journal
        if let Err(e) = SearchIndexStore::update_package_entry(db_dir, name) {
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
            let rb_res = atomic_write_file(&meta_path, orig_json.as_bytes());
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to update search index on unyank: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!(
                    "{{\"error\":\"Failed to update search index on unyank: {}\"}}",
                    e
                )
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        if let Some(ref id) = tx_id {
            if let Err(e) = TransactionJournal::commit(db_dir, id) {
                let mut rb_errors = Vec::new();
                if let Err(rb_j) = TransactionJournal::rollback(db_dir, id) {
                    rb_errors.push(format!("rollback journal failed: {}", rb_j));
                }
                let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
                if let Err(rb_e) = atomic_write_file(&meta_path, orig_json.as_bytes()) {
                    rb_errors.push(format!("revert metadata failed: {}", rb_e));
                }
                let _ = SearchIndexStore::update_package_entry(db_dir, name);
                let err_msg = if rb_errors.is_empty() {
                    format!(
                        "{{\"error\":\"Failed to commit transaction journal on unyank: {}\"}}",
                        e
                    )
                } else {
                    format!(
                        "{{\"error\":\"Failed to commit transaction journal on unyank: {}; CRITICAL: rollback also failed: {}\"}}",
                        e,
                        rb_errors.join(", ")
                    )
                };
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        }

        if let Err(repl_err) = Self::record_replication_event(
            db_dir,
            crate::federation::ReplicationEventType::PackageUnyanked {
                name: name.to_string(),
                version: version.to_string(),
            },
        ) {
            if let Some(ref id) = tx_id {
                let _ = TransactionJournal::rollback(db_dir, id);
            }
            let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
            let _ = atomic_write_file(&meta_path, orig_json.as_bytes());
            let _ = SearchIndexStore::update_package_entry(db_dir, name);
            let err_msg = format!(
                "{{\"error\":\"Replication event recording failed on unyank: {}\"}}",
                repl_err
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        (
            "200 OK",
            b"{\"status\":\"unyanked\"}".to_vec(),
            "application/json",
        )
    }

    fn handle_deprecate(
        name: &str,
        version: &str,
        body: &[u8],
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(resp) => return resp,
        };
        let username = user.username.clone();

        let _guard = OWNERS_LOCK.lock().unwrap();
        let owners_db = PackageOwners::load(db_dir);
        let is_admin = user.role == UserRole::Admin;
        if !is_admin && !owners_db.is_owner(name, &username) {
            return (
                "403 Forbidden",
                b"{\"error\":\"User is not an authorized owner or admin\"}".to_vec(),
                "application/json",
            );
        }

        let meta_path = db_dir
            .join("packages")
            .join(name)
            .join(version)
            .join("metadata.json");

        if !meta_path.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package version not found\"}".to_vec(),
                "application/json",
            );
        }

        let bytes = match fs::read(&meta_path) {
            Ok(b) => b,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to read metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let mut meta: PublishedPackageMetadata = match serde_json::from_slice(&bytes) {
            Ok(m) => m,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to parse metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let deprecation: crate::deprecation::PackageDeprecation = if body.is_empty() {
            crate::deprecation::PackageDeprecation::default()
        } else {
            match serde_json::from_slice(body) {
                Ok(d) => d,
                Err(e) => {
                    let err_msg = format!("{{\"error\":\"Invalid deprecation payload: {}\"}}", e);
                    return ("400 Bad Request", err_msg.into_bytes(), "application/json");
                }
            }
        };

        let orig_meta = meta.clone();
        meta.deprecation = Some(deprecation.clone());
        let meta_json = serde_json::to_string_pretty(&meta).unwrap_or_default();

        if let Err(e) = atomic_write_file(&meta_path, meta_json.as_bytes()) {
            let err_msg = format!(
                "{{\"error\":\"Failed to persist deprecated state: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let repl_res = Self::record_replication_event(
            db_dir,
            crate::federation::ReplicationEventType::PackageDeprecated {
                name: name.to_string(),
                version: version.to_string(),
                deprecation: deprecation.clone(),
            },
        );
        if let Err(repl_err) = repl_res {
            let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
            let _ = atomic_write_file(&meta_path, orig_json.as_bytes());
            let err_msg = format!(
                "{{\"error\":\"Failed to record replication event on deprecate: {}\"}}",
                repl_err
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _ = SearchIndexStore::update_package_entry(db_dir, name);

        let resp = serde_json::json!({
            "status": "deprecated",
            "name": name,
            "version": version,
            "deprecation": deprecation
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_undeprecate(
        name: &str,
        version: &str,
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(resp) => return resp,
        };
        let username = user.username.clone();

        let _guard = OWNERS_LOCK.lock().unwrap();
        let owners_db = PackageOwners::load(db_dir);
        let is_admin = user.role == UserRole::Admin;
        if !is_admin && !owners_db.is_owner(name, &username) {
            return (
                "403 Forbidden",
                b"{\"error\":\"User is not an authorized owner or admin\"}".to_vec(),
                "application/json",
            );
        }

        let meta_path = db_dir
            .join("packages")
            .join(name)
            .join(version)
            .join("metadata.json");

        if !meta_path.exists() {
            return (
                "404 Not Found",
                b"{\"error\":\"Package version not found\"}".to_vec(),
                "application/json",
            );
        }

        let bytes = match fs::read(&meta_path) {
            Ok(b) => b,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to read metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let mut meta: PublishedPackageMetadata = match serde_json::from_slice(&bytes) {
            Ok(m) => m,
            Err(_) => {
                return (
                    "500 Internal Server Error",
                    b"{\"error\":\"Failed to parse metadata\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let orig_meta = meta.clone();
        meta.deprecation = None;
        let meta_json = serde_json::to_string_pretty(&meta).unwrap_or_default();

        if let Err(e) = atomic_write_file(&meta_path, meta_json.as_bytes()) {
            let err_msg = format!(
                "{{\"error\":\"Failed to persist undeprecated state: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let repl_res = Self::record_replication_event(
            db_dir,
            crate::federation::ReplicationEventType::PackageUndeprecated {
                name: name.to_string(),
                version: version.to_string(),
            },
        );
        if let Err(repl_err) = repl_res {
            let orig_json = serde_json::to_string_pretty(&orig_meta).unwrap_or_default();
            let _ = atomic_write_file(&meta_path, orig_json.as_bytes());
            let err_msg = format!(
                "{{\"error\":\"Failed to record replication event on undeprecate: {}\"}}",
                repl_err
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _ = SearchIndexStore::update_package_entry(db_dir, name);

        let resp = serde_json::json!({
            "status": "active",
            "name": name,
            "version": version
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_get_advisories(path: &str, db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        let pkg_filter = if let Some(idx) = path.find("package=") {
            let filter = &path[idx + "package=".len()..];
            let filter = filter.split('&').next().unwrap_or(filter);
            Some(filter)
        } else {
            None
        };

        let _lock = ADVISORIES_LOCK.lock().unwrap();
        let advisories = AdvisoriesStore::load(db_dir);

        let filtered: Vec<SecurityAdvisory> = if let Some(pkg) = pkg_filter {
            advisories
                .into_iter()
                .filter(|a| a.package == pkg)
                .collect()
        } else {
            advisories
        };

        let resp_json = serde_json::to_vec(&filtered).unwrap_or_default();
        ("200 OK", resp_json, "application/json")
    }

    fn handle_post_advisory(
        body: &[u8],
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        let mut advisory: SecurityAdvisory = match serde_json::from_slice(body) {
            Ok(a) => a,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid advisory payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        let owners = PackageOwners::load(db_dir);
        let is_sec_officer = user.role == UserRole::SecurityOfficer || user.role == UserRole::Admin;
        let is_owner = owners.is_owner(&advisory.package, &user.username);

        if !is_sec_officer && !is_owner {
            let err_msg = format!(
                "{{\"error\":\"Forbidden: User '{}' with role '{:?}' is not authorized to publish security advisories for package '{}'\"}}",
                user.username, user.role, advisory.package
            );
            return ("403 Forbidden", err_msg.into_bytes(), "application/json");
        }

        let _lock = ADVISORIES_LOCK.lock().unwrap();
        let mut advisories = AdvisoriesStore::load(db_dir);
        let orig_advisories = advisories.clone();

        if let Some(idx) = advisories.iter().position(|a| a.id == advisory.id) {
            let existing = &advisories[idx];
            let can_modify =
                is_sec_officer || existing.author.as_deref() == Some(&user.username) || is_owner;
            if !can_modify {
                let err_msg = format!(
                    "{{\"error\":\"Forbidden: Existing advisory '{}' can only be modified by its author or a security officer\"}}",
                    advisory.id
                );
                return ("403 Forbidden", err_msg.into_bytes(), "application/json");
            }
            if advisory.author.is_none() {
                advisory.author = existing
                    .author
                    .clone()
                    .or_else(|| Some(user.username.clone()));
            }
            advisories[idx] = advisory.clone();
        } else {
            if advisory.author.is_none() {
                advisory.author = Some(user.username.clone());
            }
            advisories.push(advisory.clone());
        }

        if let Err(e) = AdvisoriesStore::save(&advisories, db_dir) {
            let err_msg = format!(
                "{{\"error\":\"Failed to persist security advisory: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta_map = HashMap::new();
        meta_map.insert("package".to_string(), advisory.package.clone());
        meta_map.insert("severity".to_string(), advisory.severity.clone());
        if let Err(e) = audit_store.record(
            &user.username,
            "advisory.publish",
            "advisory",
            &advisory.id,
            meta_map,
            db_dir,
        ) {
            // Fail-closed atomic rollback: revert advisories state on audit write failure
            let rb_res = AdvisoriesStore::save(&orig_advisories, db_dir);
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "success": true,
            "id": advisory.id,
            "package": advisory.package,
            "author": advisory.author
        });
        (
            "201 Created",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    fn handle_health(db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        let uptime = SERVER_START_TIME
            .get()
            .map(|t| t.elapsed().as_secs())
            .unwrap_or(0);

        // 1. Deep Database Health Check with fine-grained scoped checks (deadlock-free)
        let mut db_healthy = db_dir.exists();
        let check_store = |file_name: &str| -> bool {
            let path = db_dir.join(file_name);
            if path.is_file() {
                if let Ok(content) = fs::read_to_string(&path) {
                    serde_json::from_str::<serde_json::Value>(&content).is_ok()
                } else {
                    false
                }
            } else {
                true
            }
        };

        {
            let _lock = USERS_LOCK.lock().unwrap();
            if !check_store("users.json") {
                db_healthy = false;
            }
        }
        {
            let _lock = OWNERS_LOCK.lock().unwrap();
            if !check_store("package_owners.json") {
                db_healthy = false;
            }
        }
        {
            let _lock = ORGS_LOCK.lock().unwrap();
            if !check_store("organizations.json") {
                db_healthy = false;
            }
        }
        {
            let _lock = REVOKED_KEYS_LOCK.lock().unwrap();
            if !check_store("revoked_keys.json") {
                db_healthy = false;
            }
        }
        {
            let _lock = ADVISORIES_LOCK.lock().unwrap();
            if !check_store("advisories.json") {
                db_healthy = false;
            }
        }
        {
            let _lock = DOWNLOADS_LOCK.lock().unwrap();
            if !check_store("downloads.json") {
                db_healthy = false;
            }
        }

        let db_connected = if db_healthy {
            "connected"
        } else if db_dir.exists() {
            "degraded"
        } else {
            "unhealthy"
        };

        // 2. Cryptographic Audit Chain Integrity Verification under its own scoped lock
        let (audit_chain_status, audit_valid) = {
            let _lock = AUDIT_LOCK.lock().unwrap();
            let audit_store = AuditLogsStore::load(db_dir);
            match audit_store.verify_integrity() {
                Ok(count) => {
                    if count == 0 {
                        ("empty", true)
                    } else {
                        ("valid", true)
                    }
                }
                Err(e) => {
                    eprintln!(
                        "[HEALTH CHECK ALERT] Audit chain integrity violation: {}",
                        e
                    );
                    ("tampered", false)
                }
            }
        };

        // 3. Storage Deep Check: probe writeability in db_dir using thread-unique probe file
        let packages_dir = db_dir.join("packages");
        let storage_healthy = if packages_dir.exists() || db_dir.exists() {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let pid = std::process::id();
            let probe_file = db_dir.join(format!(".health_probe_{}_{}", pid, nanos));
            if fs::write(&probe_file, b"ok").is_ok() {
                let _ = fs::remove_file(&probe_file);
                true
            } else {
                false
            }
        } else {
            false
        };
        let storage_connected = if storage_healthy {
            "connected"
        } else {
            "unhealthy"
        };

        let redis_status = match std::env::var("REDIS_URL") {
            Ok(url) if !url.trim().is_empty() => "configured",
            _ => "not_configured",
        };

        let queue_status = match std::env::var("WORKER_QUEUE_URL") {
            Ok(url) if !url.trim().is_empty() => "external",
            _ => "inline",
        };

        let overall_status =
            if db_connected == "connected" && storage_connected == "connected" && audit_valid {
                "healthy"
            } else {
                "degraded"
            };

        let resp = serde_json::json!({
            "status": overall_status,
            "database": db_connected,
            "redis": redis_status,
            "storage": storage_connected,
            "audit_chain": audit_chain_status,
            "worker_queue": queue_status,
            "uptime_seconds": uptime
        });

        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_stats(db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let window_30d = 30 * 24 * 3600; // 30 days in seconds

        let mut total_packages = 0usize;
        let mut total_versions = 0usize;
        let mut total_publishers_set = std::collections::HashSet::new();
        let mut active_publishers_30d_set = std::collections::HashSet::new();

        let packages_dir = db_dir.join("packages");
        if packages_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&packages_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with('.') {
                        continue;
                    }
                    if name.starts_with('@') && path.is_dir() {
                        if let Ok(sub_entries) = fs::read_dir(&path) {
                            for sub in sub_entries.flatten() {
                                let sub_path = sub.path();
                                let sub_name = sub.file_name().to_string_lossy().to_string();
                                if !sub_name.starts_with('.') && sub_path.is_dir() {
                                    total_packages += 1;
                                    if let Ok(ver_entries) = fs::read_dir(&sub_path) {
                                        for v in ver_entries.flatten() {
                                            if !v.file_name().to_string_lossy().starts_with('.')
                                                && v.path().is_dir()
                                            {
                                                total_versions += 1;
                                                let meta_file = v.path().join("metadata.json");
                                                if let Ok(content) = fs::read(&meta_file) {
                                                    if let Ok(meta) = serde_json::from_slice::<
                                                        PublishedPackageMetadata,
                                                    >(
                                                        &content
                                                    ) {
                                                        let pub_id = if !meta
                                                            .publisher_identity
                                                            .is_empty()
                                                        {
                                                            Some(meta.publisher_identity)
                                                        } else if !meta
                                                            .publisher_pubkey_hex
                                                            .is_empty()
                                                        {
                                                            Some(meta.publisher_pubkey_hex)
                                                        } else {
                                                            None
                                                        };
                                                        if let Some(id) = pub_id {
                                                            total_publishers_set.insert(id.clone());
                                                            if meta.published_at == 0
                                                                || meta.published_at < 1_000_000_000
                                                                || now.saturating_sub(
                                                                    meta.published_at,
                                                                ) <= window_30d
                                                            {
                                                                active_publishers_30d_set
                                                                    .insert(id);
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    } else if path.is_dir() {
                        total_packages += 1;
                        if let Ok(ver_entries) = fs::read_dir(&path) {
                            for v in ver_entries.flatten() {
                                if !v.file_name().to_string_lossy().starts_with('.')
                                    && v.path().is_dir()
                                {
                                    total_versions += 1;
                                    let meta_file = v.path().join("metadata.json");
                                    if let Ok(content) = fs::read(&meta_file) {
                                        if let Ok(meta) =
                                            serde_json::from_slice::<PublishedPackageMetadata>(
                                                &content,
                                            )
                                        {
                                            let pub_id = if !meta.publisher_identity.is_empty() {
                                                Some(meta.publisher_identity)
                                            } else if !meta.publisher_pubkey_hex.is_empty() {
                                                Some(meta.publisher_pubkey_hex)
                                            } else {
                                                None
                                            };
                                            if let Some(id) = pub_id {
                                                total_publishers_set.insert(id.clone());
                                                if meta.published_at == 0
                                                    || meta.published_at < 1_000_000_000
                                                    || now.saturating_sub(meta.published_at)
                                                        <= window_30d
                                                {
                                                    active_publishers_30d_set.insert(id);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let total_downloads = DownloadsStore::get_total(db_dir);
        let active_publishers = active_publishers_30d_set.len();
        let total_publishers = total_publishers_set.len();

        let resp = serde_json::json!({
            "total_packages": total_packages,
            "total_versions": total_versions,
            "total_downloads": total_downloads,
            "active_publishers": active_publishers,
            "active_publishers_30d": active_publishers,
            "total_publishers": total_publishers
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_whoami(
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        let resp = serde_json::json!({
            "username": user.username,
            "role": format!("{:?}", user.role),
            "pubkeys": user.pubkeys
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    fn handle_revoke_key(
        body: &[u8],
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        #[derive(Deserialize)]
        struct RevokeReq {
            pubkey_hex: String,
            reason: Option<String>,
        }

        let req: RevokeReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid JSON payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        let is_admin = user.role == UserRole::Admin || user.role == UserRole::SecurityOfficer;
        let is_owner_of_key = user.pubkeys.contains(&req.pubkey_hex);

        if !is_admin && !is_owner_of_key {
            return (
                "403 Forbidden",
                b"{\"error\":\"You are not authorized to revoke this public key\"}".to_vec(),
                "application/json",
            );
        }

        let _lock = REVOKED_KEYS_LOCK.lock().unwrap();
        let mut revoked_store = RevokedKeysStore::load(db_dir);
        let orig_revoked_store = revoked_store.clone();
        let reason_str = req.reason.as_deref().unwrap_or("Revoked by user");
        revoked_store.revoke(&req.pubkey_hex, &user.username, reason_str);
        if let Err(e) = revoked_store.save(db_dir) {
            let err_msg = format!("{{\"error\":\"Failed to save revoked key: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        // Record in audit log
        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta = HashMap::new();
        meta.insert("pubkey_hex".to_string(), req.pubkey_hex.clone());
        meta.insert("reason".to_string(), reason_str.to_string());
        if let Err(e) = audit_store.record(
            &user.username,
            "key.revoke",
            "key",
            &req.pubkey_hex,
            meta,
            db_dir,
        ) {
            // Revert revoked store on audit write failure
            let rb_res = orig_revoked_store.save(db_dir);
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "status": "revoked",
            "pubkey_hex": req.pubkey_hex,
            "reason": reason_str
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_add_package_owner(
        body: &[u8],
        headers: &HashMap<String, String>,
        pkg_from_path: Option<&str>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        #[derive(Deserialize)]
        struct AddOwnerReq {
            package: Option<String>,
            username: String,
            role: Option<String>,
        }

        let req: AddOwnerReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid JSON payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        let pkg_name = match pkg_from_path.or(req.package.as_deref()) {
            Some(p) => p,
            None => {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Missing package name\"}".to_vec(),
                    "application/json",
                );
            }
        };

        // Check if target user exists
        let users = {
            let _user_lock = USERS_LOCK.lock().unwrap();
            UsersStore::load(db_dir)
        };

        if !users.iter().any(|u| u.username == req.username) {
            let err_msg = format!(
                "{{\"error\":\"Target user '{}' not found in registry\"}}",
                req.username
            );
            return ("404 Not Found", err_msg.into_bytes(), "application/json");
        }

        let _lock = OWNERS_LOCK.lock().unwrap();
        let mut owners_db = PackageOwners::load(db_dir);
        let orig_owners_db = owners_db.clone();

        let is_admin = user.role == UserRole::Admin;
        let is_full_owner = owners_db.is_full_owner(pkg_name, &user.username);

        if !is_admin && !is_full_owner {
            return (
                "403 Forbidden",
                b"{\"error\":\"Only owners or admins can add owners or maintainers to this package\"}".to_vec(),
                "application/json",
            );
        }

        let new_role = match req
            .role
            .as_deref()
            .unwrap_or("owner")
            .to_lowercase()
            .as_str()
        {
            "maintainer" => PackageRole::Maintainer,
            _ => PackageRole::Owner,
        };

        owners_db.add_owner(pkg_name, &req.username, new_role.clone());
        if let Err(e) = owners_db.save(db_dir) {
            let err_msg = format!("{{\"error\":\"Failed to save package owners: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta = HashMap::new();
        meta.insert("package".to_string(), pkg_name.to_string());
        meta.insert("target_user".to_string(), req.username.clone());
        meta.insert("role".to_string(), format!("{:?}", new_role));
        if let Err(e) = audit_store.record(
            &user.username,
            "owner.add",
            "package",
            pkg_name,
            meta,
            db_dir,
        ) {
            // Revert owners state on audit write failure
            let rb_res = orig_owners_db.save(db_dir);
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "status": "added",
            "package": pkg_name,
            "username": req.username,
            "role": format!("{:?}", new_role)
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_remove_package_owner(
        body: &[u8],
        headers: &HashMap<String, String>,
        pkg_from_path: Option<&str>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        #[derive(Deserialize)]
        struct RemoveOwnerReq {
            package: Option<String>,
            username: String,
        }

        let req: RemoveOwnerReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid JSON payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        let pkg_name = match pkg_from_path.or(req.package.as_deref()) {
            Some(p) => p,
            None => {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Missing package name\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let _lock = OWNERS_LOCK.lock().unwrap();
        let mut owners_db = PackageOwners::load(db_dir);
        let orig_owners_db = owners_db.clone();

        let is_admin = user.role == UserRole::Admin;
        let is_full_owner = owners_db.is_full_owner(pkg_name, &user.username);
        let is_self_removal = user.username == req.username;

        if !is_admin && !is_full_owner && !is_self_removal {
            return (
                "403 Forbidden",
                b"{\"error\":\"Only owners or admins can remove owners from this package\"}"
                    .to_vec(),
                "application/json",
            );
        }

        if let Err(e) = owners_db.remove_owner(pkg_name, &req.username) {
            let err_msg = format!("{{\"error\":\"{}\"}}", e);
            return ("400 Bad Request", err_msg.into_bytes(), "application/json");
        }

        if let Err(e) = owners_db.save(db_dir) {
            let err_msg = format!("{{\"error\":\"Failed to save package owners: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta = HashMap::new();
        meta.insert("package".to_string(), pkg_name.to_string());
        meta.insert("target_user".to_string(), req.username.clone());
        if let Err(e) = audit_store.record(
            &user.username,
            "owner.remove",
            "package",
            pkg_name,
            meta,
            db_dir,
        ) {
            // Revert owners state on audit write failure
            let rb_res = orig_owners_db.save(db_dir);
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "status": "removed",
            "package": pkg_name,
            "username": req.username
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    fn handle_get_package_owners(
        pkg_name: &str,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let _lock = OWNERS_LOCK.lock().unwrap();
        let owners_db = PackageOwners::load(db_dir);
        let entries = owners_db.get_entries(pkg_name);

        let resp = serde_json::json!({
            "package": pkg_name,
            "owners": entries
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    fn handle_create_org(
        body: &[u8],
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        #[derive(Deserialize)]
        struct CreateOrgReq {
            name: String,
            display_name: Option<String>,
            description: Option<String>,
        }

        let req: CreateOrgReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid JSON payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        let trimmed_name = req.name.trim().to_lowercase();
        if trimmed_name.len() < 2
            || trimmed_name.len() > 64
            || !trimmed_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return (
                "400 Bad Request",
                b"{\"error\":\"Invalid organization name: must be 2-64 alphanumeric characters, hyphens or underscores\"}".to_vec(),
                "application/json",
            );
        }

        let _lock = ORGS_LOCK.lock().unwrap();
        let mut org_store = OrganizationStore::load(db_dir);
        let orig_org_store = org_store.clone();

        if org_store.orgs.contains_key(&trimmed_name) {
            return (
                "409 Conflict",
                b"{\"error\":\"Organization name already exists\"}".to_vec(),
                "application/json",
            );
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let org = Organization {
            name: trimmed_name.clone(),
            display_name: req.display_name.or_else(|| Some(trimmed_name.clone())),
            description: req.description,
            members: vec![OrgMember {
                username: user.username.clone(),
                role: OrgRole::Owner,
                added_at: now,
            }],
            created_at: now,
        };

        org_store.orgs.insert(trimmed_name.clone(), org.clone());
        if let Err(e) = org_store.save(db_dir) {
            let err_msg = format!("{{\"error\":\"Failed to save organization: {}\"}}", e);
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta = HashMap::new();
        meta.insert("org_name".to_string(), trimmed_name.clone());
        if let Err(e) = audit_store.record(
            &user.username,
            "org.create",
            "organization",
            &trimmed_name,
            meta,
            db_dir,
        ) {
            // Revert org store on audit write failure
            let rb_res = orig_org_store.save(db_dir);
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        (
            "201 Created",
            serde_json::to_vec(&org).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_get_org(org_name: &str, db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        let _lock = ORGS_LOCK.lock().unwrap();
        let org_store = OrganizationStore::load(db_dir);
        if let Some(org) = org_store.orgs.get(org_name) {
            (
                "200 OK",
                serde_json::to_vec(org).unwrap_or_default(),
                "application/json",
            )
        } else {
            (
                "404 Not Found",
                b"{\"error\":\"Organization not found\"}".to_vec(),
                "application/json",
            )
        }
    }

    fn handle_add_org_member(
        org_name: &str,
        body: &[u8],
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        #[derive(Deserialize)]
        struct AddMemberReq {
            username: String,
            role: Option<String>,
        }

        let req: AddMemberReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid JSON payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        // Check if target user exists
        let users = {
            let _user_lock = USERS_LOCK.lock().unwrap();
            UsersStore::load(db_dir)
        };

        if !users.iter().any(|u| u.username == req.username) {
            let err_msg = format!(
                "{{\"error\":\"Target user '{}' not found in registry\"}}",
                req.username
            );
            return ("404 Not Found", err_msg.into_bytes(), "application/json");
        }

        let _lock = ORGS_LOCK.lock().unwrap();
        let mut org_store = OrganizationStore::load(db_dir);
        let orig_org_store = org_store.clone();

        let org = match org_store.orgs.get_mut(org_name) {
            Some(o) => o,
            None => {
                return (
                    "404 Not Found",
                    b"{\"error\":\"Organization not found\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let is_admin = user.role == UserRole::Admin;
        let caller_role = org
            .members
            .iter()
            .find(|m| m.username == user.username)
            .map(|m| m.role);
        let can_manage =
            is_admin || matches!(caller_role, Some(OrgRole::Owner) | Some(OrgRole::Admin));

        if !can_manage {
            return (
                "403 Forbidden",
                b"{\"error\":\"Only organization owners or admins can add members\"}".to_vec(),
                "application/json",
            );
        }

        let member_role = match req
            .role
            .as_deref()
            .unwrap_or("member")
            .to_lowercase()
            .as_str()
        {
            "owner" => OrgRole::Owner,
            "admin" => OrgRole::Admin,
            _ => OrgRole::Member,
        };

        // Org Admins cannot promote anyone to Owner or Admin!
        if (member_role == OrgRole::Owner || member_role == OrgRole::Admin)
            && !is_admin
            && caller_role != Some(OrgRole::Owner)
        {
            return (
                "403 Forbidden",
                b"{\"error\":\"Only organization owners or registry administrators can assign the Owner or Admin role\"}".to_vec(),
                "application/json",
            );
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        org.members.retain(|m| m.username != req.username);
        org.members.push(OrgMember {
            username: req.username.clone(),
            role: member_role,
            added_at: now,
        });

        if let Err(e) = org_store.save(db_dir) {
            let err_msg = format!(
                "{{\"error\":\"Failed to save organization members: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta = HashMap::new();
        meta.insert("org".to_string(), org_name.to_string());
        meta.insert("target_user".to_string(), req.username.clone());
        meta.insert("role".to_string(), format!("{:?}", member_role));
        if let Err(e) = audit_store.record(
            &user.username,
            "org.member_add",
            "organization",
            org_name,
            meta,
            db_dir,
        ) {
            // Revert org store on audit write failure
            let rb_res = orig_org_store.save(db_dir);
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "status": "added",
            "org": org_name,
            "username": req.username,
            "role": format!("{:?}", member_role)
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_remove_org_member(
        org_name: &str,
        user_to_remove: &str,
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        let _lock = ORGS_LOCK.lock().unwrap();
        let mut org_store = OrganizationStore::load(db_dir);
        let orig_org_store = org_store.clone();

        let org = match org_store.orgs.get_mut(org_name) {
            Some(o) => o,
            None => {
                return (
                    "404 Not Found",
                    b"{\"error\":\"Organization not found\"}".to_vec(),
                    "application/json",
                );
            }
        };

        let is_admin = user.role == UserRole::Admin;
        let caller_role = org
            .members
            .iter()
            .find(|m| m.username == user.username)
            .map(|m| m.role);
        let is_self = user.username == user_to_remove;
        let can_manage = is_admin
            || is_self
            || matches!(caller_role, Some(OrgRole::Owner) | Some(OrgRole::Admin));

        if !can_manage {
            return (
                "403 Forbidden",
                b"{\"error\":\"Only organization owners or admins can remove members\"}".to_vec(),
                "application/json",
            );
        }

        let target_member = match org.members.iter().find(|m| m.username == user_to_remove) {
            Some(tm) => tm.clone(),
            None => {
                return (
                    "404 Not Found",
                    b"{\"error\":\"User is not a member of this organization\"}".to_vec(),
                    "application/json",
                );
            }
        };

        if target_member.role == OrgRole::Owner {
            let owner_count = org
                .members
                .iter()
                .filter(|m| m.role == OrgRole::Owner)
                .count();
            if owner_count <= 1 {
                return (
                    "400 Bad Request",
                    b"{\"error\":\"Cannot remove the last owner of an organization\"}".to_vec(),
                    "application/json",
                );
            }
            if !is_admin && !is_self && caller_role != Some(OrgRole::Owner) {
                return (
                    "403 Forbidden",
                    b"{\"error\":\"Organization admins cannot remove organization owners\"}"
                        .to_vec(),
                    "application/json",
                );
            }
        } else if target_member.role == OrgRole::Admin {
            if !is_admin && !is_self && caller_role != Some(OrgRole::Owner) {
                return (
                    "403 Forbidden",
                    b"{\"error\":\"Organization admins cannot remove other organization admins\"}"
                        .to_vec(),
                    "application/json",
                );
            }
        }

        org.members.retain(|m| m.username != user_to_remove);

        if let Err(e) = org_store.save(db_dir) {
            let err_msg = format!(
                "{{\"error\":\"Failed to save organization members: {}\"}}",
                e
            );
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let _aud_lock = AUDIT_LOCK.lock().unwrap();
        let mut audit_store = AuditLogsStore::load(db_dir);
        let mut meta = HashMap::new();
        meta.insert("org".to_string(), org_name.to_string());
        meta.insert("target_user".to_string(), user_to_remove.to_string());
        if let Err(e) = audit_store.record(
            &user.username,
            "org.member_remove",
            "organization",
            org_name,
            meta,
            db_dir,
        ) {
            // Revert org store on audit write failure
            let rb_res = orig_org_store.save(db_dir);
            let err_msg = if let Err(rb_e) = rb_res {
                format!(
                    "{{\"error\":\"Failed to persist audit log: {}; CRITICAL: rollback also failed: {}\"}}",
                    e, rb_e
                )
            } else {
                format!("{{\"error\":\"Failed to persist audit log: {}\"}}", e)
            };
            return (
                "500 Internal Server Error",
                err_msg.into_bytes(),
                "application/json",
            );
        }

        let resp = serde_json::json!({
            "status": "removed",
            "org": org_name,
            "username": user_to_remove
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_get_org_packages(
        org_name: &str,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let mut pkg_names = Vec::new();
        let org_dir = db_dir.join("packages").join(format!("@{}", org_name));
        if org_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&org_dir) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if !name.starts_with('.') && entry.path().is_dir() {
                        pkg_names.push(format!("@{}/{}", org_name, name));
                    }
                }
            }
        }

        let resp = serde_json::json!({
            "org": org_name,
            "packages": pkg_names
        });
        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap(),
            "application/json",
        )
    }

    fn handle_get_audit_logs(
        headers: &HashMap<String, String>,
        path: &str,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        if user.role != UserRole::Admin && user.role != UserRole::SecurityOfficer {
            return (
                "403 Forbidden",
                b"{\"error\":\"Only Admins or Security Officers can inspect audit logs\"}".to_vec(),
                "application/json",
            );
        }

        let _lock = AUDIT_LOCK.lock().unwrap();
        let audit_store = AuditLogsStore::load(db_dir);

        let actor_filter = if let Some(idx) = path.find("actor=") {
            let filter = &path[idx + "actor=".len()..];
            Some(filter.split('&').next().unwrap_or(filter))
        } else {
            None
        };

        let action_filter = if let Some(idx) = path.find("action=") {
            let filter = &path[idx + "action=".len()..];
            Some(filter.split('&').next().unwrap_or(filter))
        } else {
            None
        };

        let entries: Vec<AuditLogEntry> = audit_store
            .entries
            .into_iter()
            .filter(|e| {
                if let Some(act) = actor_filter {
                    if e.actor != act {
                        return false;
                    }
                }
                if let Some(act) = action_filter {
                    if e.action != act {
                        return false;
                    }
                }
                true
            })
            .collect();

        (
            "200 OK",
            serde_json::to_vec(&entries).unwrap(),
            "application/json",
        )
    }

    fn handle_verify_audit_logs(
        headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        let user = match Self::authenticate_token(headers, db_dir) {
            Ok(u) => u,
            Err(e) => return e,
        };

        if user.role != UserRole::Admin && user.role != UserRole::SecurityOfficer {
            return (
                "403 Forbidden",
                b"{\"error\":\"Only Admins or Security Officers can verify audit logs\"}".to_vec(),
                "application/json",
            );
        }

        let _lock = AUDIT_LOCK.lock().unwrap();
        let audit_store = AuditLogsStore::load(db_dir);
        match audit_store.verify_integrity() {
            Ok(count) => {
                let latest = audit_store
                    .entries
                    .last()
                    .map(|e| e.entry_hash.as_str())
                    .unwrap_or(AuditLogsStore::GENESIS_HASH);
                let resp = serde_json::json!({
                    "verified": true,
                    "entry_count": count,
                    "latest_hash": latest
                });
                (
                    "200 OK",
                    serde_json::to_vec(&resp).unwrap(),
                    "application/json",
                )
            }
            Err(err) => {
                let resp = serde_json::json!({
                    "verified": false,
                    "error": err
                });
                (
                    "409 Conflict",
                    serde_json::to_vec(&resp).unwrap(),
                    "application/json",
                )
            }
        }
    }

    /// Resolves the canonical authoritative endpoint URL from identity or request headers
    pub fn get_authoritative_endpoint(db_dir: &Path, headers: &HashMap<String, String>) -> String {
        let id_file = db_dir.join("registry_identity.json");
        if id_file.exists() {
            if let Ok(content) = fs::read_to_string(&id_file) {
                if let Ok(ident) =
                    serde_json::from_str::<crate::federation::RegistryIdentity>(&content)
                {
                    if !ident.endpoint_url.is_empty() {
                        return ident.endpoint_url;
                    }
                }
            }
        }
        for (k, v) in headers {
            if k.eq_ignore_ascii_case("host") {
                let scheme = headers
                    .get("x-forwarded-proto")
                    .or_else(|| headers.get("X-Forwarded-Proto"))
                    .map(|s| s.as_str())
                    .unwrap_or("http");
                return format!("{}://{}", scheme, v);
            }
        }
        "http://127.0.0.1:8090".to_string()
    }

    pub fn get_or_create_registry_keypair(db_dir: &Path) -> salivo_common::ed25519::Ed25519Keypair {
        Self::try_get_or_create_registry_keypair(db_dir)
            .expect("failed to persist the registry federation key")
    }

    fn try_get_or_create_registry_keypair(
        db_dir: &Path,
    ) -> std::io::Result<salivo_common::ed25519::Ed25519Keypair> {
        let _guard = FEDERATION_LOCK.lock().unwrap();
        let key_file = db_dir.join("federation_key.json");
        if key_file.exists() {
            if let Ok(content) = fs::read_to_string(&key_file) {
                if let Ok(seed_hex) = serde_json::from_str::<String>(&content) {
                    if let Ok(keypair) =
                        salivo_common::ed25519::Ed25519Keypair::from_secret_hex(&seed_hex)
                    {
                        return Ok(keypair);
                    }
                }
            }
        }
        let keypair = salivo_common::ed25519::Ed25519Keypair::generate();
        let seed_hex = keypair.secret_key.to_hex();
        if let Ok(json) = serde_json::to_string(&seed_hex) {
            write_private(&key_file, json.as_bytes())?;
        }
        Ok(keypair)
    }

    /// Records a replication event to the federation journal.
    /// Returns Err if the event cannot be durably persisted (Fix #10).
    pub fn record_replication_event(
        db_dir: &Path,
        payload: crate::federation::ReplicationEventType,
    ) -> Result<(), crate::diagnostics::CompilerError> {
        let _guard = FEDERATION_LOCK.lock().unwrap();
        let journal_path = crate::federation::ReplicationJournal::journal_path(db_dir);
        let mut journal = crate::federation::ReplicationJournal::load_from_file(&journal_path)?;
        let key_file = db_dir.join("federation_key.json");
        let keypair = if key_file.exists() {
            let content = fs::read_to_string(&key_file)
                .map_err(crate::diagnostics::CompilerError::IoError)?;
            let seed_hex: String = serde_json::from_str(&content).map_err(|e| {
                crate::diagnostics::CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!(
                        "Corrupted federation key file '{}': {}",
                        key_file.display(),
                        e
                    ),
                ))
            })?;
            salivo_common::ed25519::Ed25519Keypair::from_secret_hex(&seed_hex).map_err(|e| {
                crate::diagnostics::CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Invalid federation key hex: {}", e),
                ))
            })?
        } else {
            let kp = salivo_common::ed25519::Ed25519Keypair::generate();
            let seed_hex = kp.secret_key.to_hex();
            let json = serde_json::to_string(&seed_hex).map_err(|e| {
                crate::diagnostics::CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!("Failed to serialize federation key: {}", e),
                ))
            })?;
            write_private(&key_file, json.as_bytes())
                .map_err(crate::diagnostics::CompilerError::IoError)?;
            kp
        };

        journal.append_event(payload, &keypair)?;
        journal.save_to_file(&journal_path)?;
        Ok(())
    }

    fn handle_federation_identity(db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        let keypair = match Self::try_get_or_create_registry_keypair(db_dir) {
            Ok(k) => k,
            Err(e) => {
                let err_msg = format!(
                    "{{\"error\":\"Failed to write federation key file: {}\"}}",
                    e
                );
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        };
        let id_file = db_dir.join("registry_identity.json");
        let identity = if id_file.exists() {
            // FIX #9: If file exists but is corrupted, return 500 — do NOT silently create a new identity
            match fs::read_to_string(&id_file) {
                Ok(content) => {
                    match serde_json::from_str::<crate::federation::RegistryIdentity>(&content) {
                        Ok(ident) => ident,
                        Err(e) => {
                            let err_msg = format!(
                                "{{\"error\":\"Corrupted registry identity file at '{}': {}. Fix or delete the file.\"}}",
                                id_file.display(), e
                            );
                            return (
                                "500 Internal Server Error",
                                err_msg.into_bytes(),
                                "application/json",
                            );
                        }
                    }
                }
                Err(e) => {
                    let err_msg = format!(
                        "{{\"error\":\"Failed to read registry identity file: {}\"}}",
                        e
                    );
                    return (
                        "500 Internal Server Error",
                        err_msg.into_bytes(),
                        "application/json",
                    );
                }
            }
        } else {
            let ident = crate::federation::RegistryIdentity::new_authoritative(
                "salivo-reg-primary",
                keypair.public_key.to_hex(),
                "http://127.0.0.1:8090",
                "default",
            );
            if let Ok(json) = serde_json::to_string_pretty(&ident) {
                if let Err(e) = write_private(&id_file, json.as_bytes()) {
                    let err_msg = format!(
                        "{{\"error\":\"Failed to write registry identity file: {}\"}}",
                        e
                    );
                    return (
                        "500 Internal Server Error",
                        err_msg.into_bytes(),
                        "application/json",
                    );
                }
            }
            ident
        };

        (
            "200 OK",
            serde_json::to_vec(&identity).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_federation_sync(path: &str, db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        let _guard = FEDERATION_LOCK.lock().unwrap();
        let mut since = 0u64;
        let mut limit = 100usize;

        if let Some(query) = path.split('?').nth(1) {
            for pair in query.split('&') {
                let mut kv = pair.split('=');
                if let (Some(k), Some(v)) = (kv.next(), kv.next()) {
                    if k == "since" {
                        since = v.parse::<u64>().unwrap_or(0);
                    } else if k == "limit" {
                        limit = v.parse::<usize>().unwrap_or(100).min(500);
                    }
                }
            }
        }

        let journal_path = crate::federation::ReplicationJournal::journal_path(db_dir);
        let journal = match crate::federation::ReplicationJournal::load_from_file(&journal_path) {
            Ok(j) => j,
            Err(e) => {
                let err_msg = format!(
                    "{{\"error\":\"Replication journal corrupted or unreadable: {}\"}}",
                    e
                );
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        };
        let events = journal.get_events_since(since, limit);

        let resp = serde_json::json!({
            "latest_sequence": journal.latest_sequence,
            "latest_digest": journal.latest_digest,
            "since": since,
            "count": events.len(),
            "events": events
        });

        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    /// Health endpoint reports REAL health status based on checkpoint and journal state.
    /// Fails closed if the replication journal or checkpoint is corrupted.
    fn handle_federation_health(db_dir: &Path) -> (&'static str, Vec<u8>, &'static str) {
        let _guard = FEDERATION_LOCK.lock().unwrap();
        let journal_path = crate::federation::ReplicationJournal::journal_path(db_dir);
        let journal = if journal_path.exists() {
            match crate::federation::ReplicationJournal::load_from_file(&journal_path) {
                Ok(j) => j,
                Err(e) => {
                    let resp = serde_json::json!({
                        "status": format!("unavailable: replication journal corrupted: {}", e),
                        "role": "authoritative",
                        "protocol_version": crate::federation::FEDERATION_PROTOCOL_VERSION,
                        "sequence": 0,
                        "lag": 0,
                        "storage_healthy": false
                    });
                    return (
                        "200 OK",
                        serde_json::to_vec(&resp).unwrap_or_default(),
                        "application/json",
                    );
                }
            }
        } else {
            crate::federation::ReplicationJournal::default()
        };

        let checkpoint_path = crate::federation::MirrorSyncCheckpoint::checkpoint_path(db_dir);
        let (role, lag, status_str, storage_healthy) = if checkpoint_path.exists() {
            match crate::federation::MirrorSyncCheckpoint::load_from_file(&checkpoint_path) {
                Ok(cp) => {
                    let lag = journal
                        .latest_sequence
                        .saturating_sub(cp.last_applied_sequence);
                    let (status, storage_ok) = if let crate::federation::SyncStatus::Error {
                        ref message,
                    } = cp.sync_status
                    {
                        (format!("unavailable: sync error: {}", message), false)
                    } else if lag > 100 {
                        ("stale".to_string(), true)
                    } else if lag > 5 {
                        ("degraded".to_string(), true)
                    } else {
                        ("healthy".to_string(), true)
                    };
                    ("mirror", lag, status, storage_ok)
                }
                Err(e) => (
                    "mirror",
                    0u64,
                    format!("unavailable: checkpoint corrupted: {}", e),
                    false,
                ),
            }
        } else {
            ("authoritative", 0u64, "healthy".to_string(), true)
        };

        let resp = serde_json::json!({
            "status": status_str,
            "role": role,
            "protocol_version": crate::federation::FEDERATION_PROTOCOL_VERSION,
            "sequence": journal.latest_sequence,
            "lag": lag,
            "storage_healthy": storage_healthy
        });

        (
            "200 OK",
            serde_json::to_vec(&resp).unwrap_or_default(),
            "application/json",
        )
    }

    fn handle_federation_replicate(
        body: &[u8],
        _headers: &HashMap<String, String>,
        db_dir: &Path,
    ) -> (&'static str, Vec<u8>, &'static str) {
        #[derive(Deserialize)]
        struct ReplicateReq {
            authoritative_pubkey: String,
            events: Vec<crate::federation::ReplicationEvent>,
        }

        let req: ReplicateReq = match serde_json::from_slice(body) {
            Ok(r) => r,
            Err(e) => {
                let err_msg = format!("{{\"error\":\"Invalid replicate payload: {}\"}}", e);
                return ("400 Bad Request", err_msg.into_bytes(), "application/json");
            }
        };

        let _guard = FEDERATION_LOCK.lock().unwrap();
        let cp_path = crate::federation::MirrorSyncCheckpoint::checkpoint_path(db_dir);
        let mut checkpoint = match crate::federation::MirrorSyncCheckpoint::load_from_file(&cp_path)
        {
            Ok(cp) => cp,
            Err(e) => {
                let err_msg = format!(
                    "{{\"error\":\"Mirror checkpoint corrupted: {}. Manual recovery required.\"}}",
                    e
                );
                return (
                    "500 Internal Server Error",
                    err_msg.into_bytes(),
                    "application/json",
                );
            }
        };

        match crate::federation::MirrorSyncEngine::apply_events(
            &req.events,
            &req.authoritative_pubkey,
            db_dir,
            &mut checkpoint,
        ) {
            Ok(applied) => {
                let resp = serde_json::json!({
                    "status": "applied",
                    "applied_count": applied,
                    "last_applied_sequence": checkpoint.last_applied_sequence
                });
                (
                    "200 OK",
                    serde_json::to_vec(&resp).unwrap_or_default(),
                    "application/json",
                )
            }
            Err(err) => {
                let err_msg = format!("{{\"error\":\"Replication error: {}\"}}", err);
                ("409 Conflict", err_msg.into_bytes(), "application/json")
            }
        }
    }
}

pub fn is_safe_archive_path(rel_path: &str) -> bool {
    let p = Path::new(rel_path);
    if p.is_absolute()
        || rel_path.contains(':')
        || rel_path.starts_with('/')
        || rel_path.starts_with('\\')
    {
        return false;
    }
    for comp in p.components() {
        match comp {
            std::path::Component::Normal(_) => {}
            _ => return false,
        }
    }
    true
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}
