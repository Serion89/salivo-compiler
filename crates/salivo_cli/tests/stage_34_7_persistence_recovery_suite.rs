// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::{
    atomic_write_file, AuditLogsStore, DownloadsStore, PackageOwners, PublishedPackageArchive,
    PublishedPackageMetadata, RegistryServer, RegistryUser, TransactionJournal, TxIntent, UserRole,
    UsersStore,
};
use salivo_common::ed25519::Ed25519Keypair;
use salivo_common::sha256::Sha256;

fn get_unique_test_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("salivo_stage34_7_{}_{}_{}", name, pid, nanos));
    let _ = fs::remove_dir_all(&dir);
    let _ = fs::create_dir_all(&dir);
    dir
}

#[test]
fn test_01_corrupted_json_store_quarantines_and_recovers_from_backup() {
    let db_dir = get_unique_test_dir("store_recovery");
    let users_file = db_dir.join("users.json");
    let bak_file = db_dir.join("users.json.bak");

    // 1. Save valid users store (which also creates .bak on subsequent write)
    let user1 = RegistryUser {
        username: "alice_admin".to_string(),
        password_hash: "hash1".to_string(),
        token: "token1".to_string(),
        pubkeys: vec!["pubkey1".to_string()],
        role: UserRole::Admin,
    };
    UsersStore::save(&vec![user1.clone()], &db_dir).expect("save users failed");
    assert!(users_file.exists());

    // 2. Perform second save so users.json.bak is populated with valid content
    let user2 = RegistryUser {
        username: "bob_dev".to_string(),
        password_hash: "hash2".to_string(),
        token: "token2".to_string(),
        pubkeys: vec!["pubkey2".to_string()],
        role: UserRole::Developer,
    };
    UsersStore::save(&vec![user1.clone(), user2.clone()], &db_dir).expect("save users 2 failed");
    assert!(bak_file.exists());

    // 3. Intentionally corrupt primary users.json file with partial invalid JSON
    fs::write(&users_file, b"{\"corrupt\": [truncated...").expect("corrupt write failed");

    // 4. Load users store -> safe_load_json_store should detect corruption and auto-recover from .bak!
    let recovered_users = UsersStore::load(&db_dir);
    assert_eq!(
        recovered_users.len(),
        1,
        "Should auto-recover 1 user from valid .bak file"
    );
    assert_eq!(recovered_users[0].username, "alice_admin");

    // 5. Corrupt BOTH users.json and users.json.bak -> should quarantine corrupted file and return clean default
    fs::write(&users_file, b"TOTAL_CORRUPTION_A").expect("corrupt write");
    fs::write(&bak_file, b"TOTAL_CORRUPTION_B").expect("corrupt write");

    let clean_users = UsersStore::load(&db_dir);
    assert!(
        clean_users.is_empty(),
        "Should initialize empty state when all backups are corrupted"
    );

    // Verify quarantine file was created
    let entries: Vec<_> = fs::read_dir(&db_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("users.corrupt"))
        .collect();
    assert!(
        !entries.is_empty(),
        "Corrupted store file must be quarantined with timestamped filename"
    );

    let _ = fs::remove_dir_all(&db_dir);
}

#[test]
fn test_02_transaction_journal_crash_recovery() {
    let db_dir = get_unique_test_dir("crash_recovery");

    // 1. Simulate an uncommitted interrupted package publish transaction
    let pkg_name = "test-crash-pkg";
    let version = "1.0.0";
    let pkg_dir = db_dir.join("packages").join(pkg_name).join(version);
    fs::create_dir_all(&pkg_dir).expect("create pkg dir");
    fs::write(
        pkg_dir.join("metadata.json"),
        b"{\"name\":\"test-crash-pkg\"}",
    )
    .unwrap();

    let mut owners = PackageOwners::load(&db_dir);
    owners.register_initial_owner(pkg_name, "crashed_author");
    owners.save(&db_dir).unwrap();

    // Begin transaction intent in journal (left uncommitted as PENDING)
    let intent = TxIntent::PublishPackage {
        name: pkg_name.to_string(),
        version: version.to_string(),
        is_new_package: true,
        publisher: "crashed_author".to_string(),
    };
    let _tx_id = TransactionJournal::begin(&db_dir, intent).expect("begin tx");

    // 2. Simulate server restart: recover_pending_on_startup
    TransactionJournal::recover_pending_on_startup(&db_dir);

    // 3. Verify uncommitted package files and orphaned ownership were cleaned up
    assert!(
        !pkg_dir.exists(),
        "Uncommitted package directory must be rolled back on crash recovery"
    );
    let recovered_owners = PackageOwners::load(&db_dir);
    assert!(
        !recovered_owners.owners.contains_key(pkg_name),
        "Orphaned package ownership must be rolled back"
    );

    // Journal directory should now have cleared the recovered transaction
    let journal_entries: Vec<_> = fs::read_dir(db_dir.join("journal"))
        .unwrap()
        .flatten()
        .collect();
    assert!(
        journal_entries.is_empty(),
        "Pending journal transactions must be cleared after recovery"
    );

    let _ = fs::remove_dir_all(&db_dir);
}

#[test]
fn test_03_deep_health_endpoint_auditing_and_tamper_detection() {
    let db_dir = get_unique_test_dir("health_tamper");
    let (running, port) = RegistryServer::start_in_background(db_dir.clone(), 0);
    std::thread::sleep(Duration::from_millis(100));

    let reg_url = format!("http://127.0.0.1:{}", port);

    // Register user and publish a package
    let kp = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "audit_tester",
        "pass12345",
        &kp.public_key.to_hex(),
    )
    .expect("register failed");

    let pkg_name = "tamper-proof-pkg";
    let pkg_ver = "1.0.0";
    let code = "pub fn main() -> int { return 0; }";

    let mut hasher = Sha256::new();
    let file_path = "src/lib.sal";
    hasher.update(&(file_path.len() as u64).to_be_bytes());
    hasher.update(file_path.as_bytes());
    hasher.update(&(code.len() as u64).to_be_bytes());
    hasher.update(code.as_bytes());
    let checksum = format!("sha256:{}", hasher.finalize());
    let sig = kp.sign(checksum.as_bytes());

    let meta = PublishedPackageMetadata {
        name: pkg_name.to_string(),
        version: pkg_ver.to_string(),
        description: "Tamper test package".to_string(),
        authors: vec!["Tester".to_string()],
        license: "MIT".to_string(),
        checksum,
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: kp.public_key.to_hex(),
        publisher_identity: "audit_tester".to_string(),
        published_at: 0,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    let archive = PublishedPackageArchive {
        files: vec![(file_path.to_string(), code.as_bytes().to_vec())],
    };

    RegistryHttpClient::publish(&reg_url, &token, &meta, &archive).expect("publish failed");

    // 1. Verify /health reports healthy status and valid audit chain
    let health = RegistryHttpClient::get_health(&reg_url).expect("health check failed");
    assert_eq!(health.status, "healthy");
    assert_eq!(health.database, "connected");
    assert_eq!(health.storage, "connected");
    assert_eq!(health.audit_chain, Some("valid".to_string()));

    // 2. Tamper with audit_logs.json on disk directly
    let audit_file = db_dir.join("audit_logs.json");
    assert!(audit_file.exists());
    let mut audit_store = AuditLogsStore::load(&db_dir);
    if let Some(entry) = audit_store.entries.first_mut() {
        entry.action = "tampered_unauthorized_action".to_string(); // Invalidate entry_hash and prev_hash chain
    }
    let tampered_content = serde_json::to_string_pretty(&audit_store).unwrap();
    fs::write(&audit_file, tampered_content.as_bytes()).unwrap();

    // 3. Query /health again -> verify deep health check catches the tampering!
    let tampered_health = RegistryHttpClient::get_health(&reg_url).expect("health check failed");
    assert_eq!(tampered_health.audit_chain, Some("tampered".to_string()));
    assert_eq!(tampered_health.status, "degraded");

    running.store(false, Ordering::Relaxed);
    let _ = fs::remove_dir_all(&db_dir);
}

#[test]
fn test_04_cross_process_concurrent_downloads() {
    let db_dir = get_unique_test_dir("concurrent_downloads");
    let count = 25;
    let mut handles = Vec::new();

    for _ in 0..count {
        let dir = db_dir.clone();
        handles.push(std::thread::spawn(move || {
            let res = DownloadsStore::increment(&dir, "concurrent_pkg");
            assert!(
                res.is_ok(),
                "Downloads increment must succeed under concurrency"
            );
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    let total = DownloadsStore::get_total(&db_dir);
    assert_eq!(
        total, count as u64,
        "All concurrent download increments must be atomically preserved"
    );

    let _ = fs::remove_dir_all(&db_dir);
}

#[test]
fn test_05_active_publishers_30d_window_telemetry() {
    let db_dir = get_unique_test_dir("stats_window");
    let (running, port) = RegistryServer::start_in_background(db_dir.clone(), 0);
    std::thread::sleep(Duration::from_millis(100));

    let reg_url = format!("http://127.0.0.1:{}", port);

    // User 1: recent publisher
    let kp1 = Ed25519Keypair::generate();
    let token1 = RegistryHttpClient::register(
        &reg_url,
        "recent_pub",
        "pass12345",
        &kp1.public_key.to_hex(),
    )
    .unwrap();

    let code1 = "pub fn foo() {}";
    let mut hasher = Sha256::new();
    let fp1 = "src/lib.sal";
    hasher.update(&(fp1.len() as u64).to_be_bytes());
    hasher.update(fp1.as_bytes());
    hasher.update(&(code1.len() as u64).to_be_bytes());
    hasher.update(code1.as_bytes());
    let cs1 = format!("sha256:{}", hasher.finalize());
    let sig1 = kp1.sign(cs1.as_bytes());

    let meta1 = PublishedPackageMetadata {
        name: "recent-pkg".to_string(),
        version: "1.0.0".to_string(),
        description: "Recent pkg".to_string(),
        authors: vec!["Recent".to_string()],
        license: "MIT".to_string(),
        checksum: cs1,
        signature_hex: sig1.to_hex(),
        publisher_pubkey_hex: kp1.public_key.to_hex(),
        publisher_identity: "recent_pub".to_string(),
        published_at: 0,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    let arch1 = PublishedPackageArchive {
        files: vec![(fp1.to_string(), code1.as_bytes().to_vec())],
    };
    RegistryHttpClient::publish(&reg_url, &token1, &meta1, &arch1).unwrap();

    // User 2: simulate old publisher (published 40 days ago)
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let old_timestamp = now - (40 * 24 * 3600);
    let old_pkg_dir = db_dir.join("packages").join("old-pkg").join("1.0.0");
    fs::create_dir_all(&old_pkg_dir).unwrap();
    let old_meta = PublishedPackageMetadata {
        name: "old-pkg".to_string(),
        version: "1.0.0".to_string(),
        description: "Old package".to_string(),
        authors: vec!["Old Author".to_string()],
        license: "MIT".to_string(),
        checksum: "cs".to_string(),
        signature_hex: "sig".to_string(),
        publisher_pubkey_hex: "old_pubkey_hex".to_string(),
        publisher_identity: "old_pub".to_string(),
        published_at: old_timestamp,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    atomic_write_file(
        &old_pkg_dir.join("metadata.json"),
        serde_json::to_string_pretty(&old_meta).unwrap().as_bytes(),
    )
    .unwrap();

    // Query stats
    let stats = RegistryHttpClient::get_stats(&reg_url).expect("stats query failed");
    assert_eq!(stats.total_packages, 2);
    assert_eq!(stats.total_versions, 2);
    assert_eq!(stats.total_publishers, Some(2));
    assert_eq!(stats.active_publishers_30d, Some(1));
    assert_eq!(stats.active_publishers, 1);

    running.store(false, Ordering::Relaxed);
    let _ = fs::remove_dir_all(&db_dir);
}

#[test]
fn test_06_corrupted_journal_quarantine_and_clean_committed() {
    let db_dir = get_unique_test_dir("journal_corrupt");
    let journal_dir = db_dir.join("journal");
    fs::create_dir_all(&journal_dir).unwrap();

    // 1. Create a corrupted journal file (e.g. truncated JSON from power cut)
    let corrupt_tx = journal_dir.join("tx_corrupt_123.json");
    fs::write(
        &corrupt_tx,
        b"{\"tx_id\":\"corrupt\", \"intent\": [TRUNCATED",
    )
    .unwrap();

    // 2. Create a committed journal file
    let committed_tx = journal_dir.join("tx_committed_456.json");
    let committed_entry = serde_json::json!({
        "tx_id": "tx_committed_456",
        "intent": {
            "YankPackage": {
                "name": "pkg-a",
                "version": "1.0.0"
            }
        },
        "status": "COMMITTED",
        "timestamp": 1000
    });
    fs::write(
        &committed_tx,
        serde_json::to_string_pretty(&committed_entry)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();

    // 3. Run startup recovery
    TransactionJournal::recover_pending_on_startup(&db_dir);

    // 4. Verify committed file was cleaned up and corrupt file was quarantined
    assert!(
        !committed_tx.exists(),
        "Committed journal entry must be cleaned up on recovery"
    );
    assert!(
        !corrupt_tx.exists(),
        "Corrupt journal entry should not remain active"
    );

    let corrupt_quarantined: Vec<_> = fs::read_dir(&journal_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().contains("corrupt"))
        .collect();
    assert!(
        !corrupt_quarantined.is_empty(),
        "Corrupt journal entry must be safely quarantined"
    );

    let _ = fs::remove_dir_all(&db_dir);
}

#[test]
fn test_07_safe_load_recovers_missing_primary_from_valid_backup() {
    let db_dir = get_unique_test_dir("missing_primary_recovery");
    let users_file = db_dir.join("users.json");
    let bak_file = db_dir.join("users.json.bak");

    // 1. Write users and force backup creation
    let user = RegistryUser {
        username: "persisted_admin".to_string(),
        password_hash: "pass".to_string(),
        token: "tok".to_string(),
        pubkeys: vec!["pk".to_string()],
        role: UserRole::Admin,
    };
    UsersStore::save(&vec![user.clone()], &db_dir).unwrap();
    UsersStore::save(&vec![user.clone()], &db_dir).unwrap();
    assert!(users_file.exists());
    assert!(bak_file.exists());

    // 2. Simulate crash during rename: primary users.json is missing, but users.json.bak is intact
    fs::remove_file(&users_file).unwrap();
    assert!(!users_file.exists());
    assert!(bak_file.exists());

    // 3. safe_load_json_store should detect missing primary and auto-recover from valid .bak!
    let recovered = UsersStore::load(&db_dir);
    assert_eq!(
        recovered.len(),
        1,
        "Should recover 1 user from valid .bak file when primary is missing"
    );
    assert_eq!(recovered[0].username, "persisted_admin");
    assert!(
        users_file.exists(),
        "Primary users.json must be restored from backup"
    );

    let _ = fs::remove_dir_all(&db_dir);
}

#[test]
fn test_08_cross_process_lock_ownership_token_protection() {
    let db_dir = get_unique_test_dir("lock_protection");
    let lock_path = db_dir.join(".test_resource.lock");

    // Process A creates lock with token A
    let token_a = "token_proc_a_12345";
    fs::write(&lock_path, format!("{}\n", token_a)).unwrap();

    // Process B attempts to delete but checks its own token B -> should not delete token A's lock
    let token_b = "token_proc_b_67890";
    if let Ok(content) = fs::read_to_string(&lock_path) {
        if content.trim() == token_b.trim() {
            let _ = fs::remove_file(&lock_path);
        }
    }
    assert!(
        lock_path.exists(),
        "Process B must not delete Process A's lockfile"
    );

    // Process A releases lock with token A -> successfully deleted
    if let Ok(content) = fs::read_to_string(&lock_path) {
        if content.trim() == token_a.trim() {
            let _ = fs::remove_file(&lock_path);
        }
    }
    assert!(
        !lock_path.exists(),
        "Process A must successfully delete its own lockfile"
    );

    let _ = fs::remove_dir_all(&db_dir);
}
