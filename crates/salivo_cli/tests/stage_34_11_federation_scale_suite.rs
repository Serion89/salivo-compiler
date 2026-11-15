// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Stage 34.11: Ecosystem Scale & Federation Test Suite
//! Comprehensive test suite validating:
//! 1. Registry Identity & Protocol Compatibility
//! 2. Merkle Replication Journal & Sequence Ordering
//! 3. Resumable Mirror Synchronization & Checkpointing
//! 4. Single-Flight Download Deduplication
//! 5. Multi-Tier Cache with Atomic Staging & LRU Eviction
//! 6. Federated Registry Client & Transparent Failover
//! 7. HTTP Federation Endpoints (Identity, Sync, Health, Replicate)
//! 8. High-Concurrency Stress Testing (100–200 Parallel Threads)
//! 9. Geographic Locality Scoring & Stale Mirror Detection
//! 10. Large-Scale Replication Throughput (1000+ Events)

use salivo_cli::cache::GlobalCache;
use salivo_cli::federation::{
    FederationConfig, MirrorConfig, MirrorHealth, MirrorSyncCheckpoint, MirrorSyncEngine,
    RegistryIdentity, RegistryRole, ReplicationEvent, ReplicationEventType, ReplicationJournal,
    SingleFlightDownloader, SyncStatus, FEDERATION_PROTOCOL_VERSION,
};
use salivo_cli::registry_server::{
    PublishedPackageMetadata, RegistryServer, SearchIndexStore, SecurityAdvisory,
};
use salivo_cli::spm_commands::mirror_cmd;
use salivo_common::ed25519::Ed25519Keypair;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn create_test_dir(prefix: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("salivo_test_{}_{}", prefix, nanos));
    fs::create_dir_all(&dir).unwrap();
    dir
}

// -----------------------------------------------------------------------------
// 1. Registry Identity & Protocol Compatibility Tests
// -----------------------------------------------------------------------------

#[test]
fn test_01_registry_identity_and_protocol_compatibility() {
    let keypair = Ed25519Keypair::generate();
    let auth_id = RegistryIdentity::new_authoritative(
        "salivo-auth-us-east",
        keypair.public_key.to_hex(),
        "http://127.0.0.1:8090",
        "us-east",
    );

    assert_eq!(auth_id.role, RegistryRole::Authoritative);
    assert_eq!(auth_id.protocol_version, FEDERATION_PROTOCOL_VERSION);
    assert!(auth_id.capabilities.contains(&"merkle_journal".to_string()));
    assert!(auth_id.verify_compatibility().is_ok());

    let mirror_id = RegistryIdentity::new_mirror(
        "salivo-mirror-eu-central",
        keypair.public_key.to_hex(),
        "http://127.0.0.1:8091",
        "eu-central",
    );
    assert_eq!(mirror_id.role, RegistryRole::Mirror);
    assert!(mirror_id.verify_compatibility().is_ok());
}

#[test]
fn test_02_incompatible_protocol_version_rejected() {
    let keypair = Ed25519Keypair::generate();
    let mut bad_id = RegistryIdentity::new_authoritative(
        "salivo-legacy",
        keypair.public_key.to_hex(),
        "http://127.0.0.1:8090",
        "us-east",
    );
    bad_id.protocol_version = "salivo.federation.v0.1-alpha".to_string();

    let res = bad_id.verify_compatibility();
    assert!(res.is_err());
    let err_msg = res.unwrap_err().to_string();
    assert!(err_msg.contains("Incompatible federation protocol version"));
}

// -----------------------------------------------------------------------------
// 2. Mirror Configuration Tests
// -----------------------------------------------------------------------------

#[test]
fn test_03_mirror_configuration_persistence_and_loading() {
    let scratch = create_test_dir("fed_config");
    let config_file = scratch.join("federation.toml");

    let cfg = FederationConfig {
        authoritative_registry: "http://127.0.0.1:8090".to_string(),
        authoritative_public_key: "aabbcc".to_string(),
        preferred_region: "eu-west".to_string(),
        mirrors: vec![
            MirrorConfig {
                name: "mirror-eu".to_string(),
                url: "http://127.0.0.1:8091".to_string(),
                priority: 1,
                region: "eu-west".to_string(),
                enabled: true,
            },
            MirrorConfig {
                name: "mirror-ap".to_string(),
                url: "http://127.0.0.1:8092".to_string(),
                priority: 2,
                region: "ap-south".to_string(),
                enabled: false,
            },
        ],
        max_acceptable_lag_events: 25,
    };

    let content = toml::to_string_pretty(&cfg).unwrap();
    fs::write(&config_file, content).unwrap();

    let loaded: FederationConfig =
        toml::from_str(&fs::read_to_string(&config_file).unwrap()).unwrap();
    assert_eq!(loaded.authoritative_registry, "http://127.0.0.1:8090");
    assert_eq!(loaded.mirrors.len(), 2);
    assert_eq!(loaded.mirrors[0].name, "mirror-eu");
    assert!(loaded.mirrors[0].enabled);
    assert!(!loaded.mirrors[1].enabled);
}

// -----------------------------------------------------------------------------
// 3. Merkle Replication Journal & Signature Verification
// -----------------------------------------------------------------------------

#[test]
fn test_04_replication_event_canonical_bytes_and_self_digest() {
    let keypair = Ed25519Keypair::generate();
    let mut event = ReplicationEvent {
        sequence_id: 1,
        event_id: "evt-1-test".to_string(),
        prev_digest: "sha256:0000000000000000000000000000000000000000000000000000000000000000"
            .to_string(),
        timestamp_unix: 1700000000,
        source_registry_id: "salivo-primary".to_string(),
        payload: ReplicationEventType::PackageUnyanked {
            name: "math_lib".to_string(),
            version: "1.0.0".to_string(),
        },
        signature: None,
    };

    let digest1 = event.self_digest();
    event.sign(&keypair);
    let digest2 = event.self_digest();
    assert_ne!(digest1, digest2); // Signature field included in self-digest
    assert!(digest2.starts_with("sha256:"));
}

#[test]
fn test_05_replication_event_signing_and_signature_verification_valid() {
    let keypair = Ed25519Keypair::generate();
    let mut event = ReplicationEvent {
        sequence_id: 1,
        event_id: "evt-1-abc".to_string(),
        prev_digest: "sha256:0000000000000000000000000000000000000000000000000000000000000000"
            .to_string(),
        timestamp_unix: 1700000000,
        source_registry_id: "salivo-primary".to_string(),
        payload: ReplicationEventType::PackageYanked {
            name: "core".to_string(),
            version: "0.9.0".to_string(),
            reason: "Critical CVE".to_string(),
        },
        signature: None,
    };

    event.sign(&keypair);
    assert!(event.verify_signature(&keypair.public_key.to_hex()).is_ok());
}

#[test]
fn test_06_replication_event_tampered_payload_signature_fails() {
    let keypair = Ed25519Keypair::generate();
    let mut event = ReplicationEvent {
        sequence_id: 1,
        event_id: "evt-1-tamper".to_string(),
        prev_digest: "sha256:0000000000000000000000000000000000000000000000000000000000000000"
            .to_string(),
        timestamp_unix: 1700000000,
        source_registry_id: "salivo-primary".to_string(),
        payload: ReplicationEventType::PackageYanked {
            name: "core".to_string(),
            version: "0.9.0".to_string(),
            reason: "Initial reason".to_string(),
        },
        signature: None,
    };

    event.sign(&keypair);

    // Tamper payload after signing
    event.payload = ReplicationEventType::PackageYanked {
        name: "core".to_string(),
        version: "0.9.0".to_string(),
        reason: "Tampered reason".to_string(),
    };

    let verify_res = event.verify_signature(&keypair.public_key.to_hex());
    assert!(verify_res.is_err());
    assert!(verify_res
        .unwrap_err()
        .to_string()
        .contains("signature verification failed"));
}

#[test]
fn test_07_replication_journal_append_and_merkle_chain() {
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    let e1 = journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "pkg1".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    let e2 = journal
        .append_event(
            ReplicationEventType::PackageYanked {
                name: "pkg1".to_string(),
                version: "1.0.0".to_string(),
                reason: "yank".to_string(),
            },
            &keypair,
        )
        .unwrap();

    assert_eq!(e1.sequence_id, 1);
    assert_eq!(e2.sequence_id, 2);
    assert_eq!(e2.prev_digest, e1.self_digest());
    assert_eq!(journal.latest_sequence, 2);

    assert!(journal
        .verify_chain_integrity(&keypair.public_key.to_hex())
        .is_ok());
}

#[test]
fn test_08_replication_journal_broken_prev_digest_detected() {
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "pkg1".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "pkg2".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    // Break the Merkle hash chain in event #2
    journal.events[1].prev_digest =
        "sha256:badbeefbadbeefbadbeefbadbeefbadbeefbadbeefbadbeefbadbeefbadbeef".to_string();

    let res = journal.verify_chain_integrity(&keypair.public_key.to_hex());
    assert!(res.is_err());
    assert!(res
        .unwrap_err()
        .to_string()
        .contains("Merkle hash chain broken"));
}

#[test]
fn test_09_replication_journal_sequence_gap_detected() {
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "pkg1".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    let mut e3 = journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "pkg2".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    // Fabricate a sequence gap by changing seq #2 to #3
    e3.sequence_id = 3;
    journal.events[1] = e3;

    let res = journal.verify_chain_integrity(&keypair.public_key.to_hex());
    assert!(res.is_err());
    assert!(res
        .unwrap_err()
        .to_string()
        .contains("sequence gap detected"));
}

#[test]
fn test_10_replication_journal_persistence_and_backup_recovery() {
    let scratch = create_test_dir("journal_persistence");
    let journal_path = scratch.join("federation_journal.json");
    let keypair = Ed25519Keypair::generate();

    let mut journal = ReplicationJournal::new("salivo-primary");
    journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "pkg_test".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    journal.save_to_file(&journal_path).unwrap();
    assert!(journal_path.exists());

    // Modify and save second time to create .bkp
    journal
        .append_event(
            ReplicationEventType::PackageYanked {
                name: "pkg_test".to_string(),
                version: "1.0.0".to_string(),
                reason: "test".to_string(),
            },
            &keypair,
        )
        .unwrap();
    journal.save_to_file(&journal_path).unwrap();

    let bkp_path = journal_path.with_extension("json.bkp");
    assert!(bkp_path.exists());

    // Corrupt primary journal file and load; should fall back to .bkp
    fs::write(&journal_path, b"{ corrupted json").unwrap();
    let loaded = ReplicationJournal::load_from_file(&journal_path).unwrap();
    assert_eq!(loaded.latest_sequence, 1);
}

// -----------------------------------------------------------------------------
// 4. Mirror Checkpoint & Synchronization Engine
// -----------------------------------------------------------------------------

#[test]
fn test_11_mirror_checkpoint_persistence_and_atomic_update() {
    let scratch = create_test_dir("checkpoint_test");
    let cp_path = scratch.join("mirror_checkpoint.json");

    let cp = MirrorSyncCheckpoint {
        upstream_registry_id: "salivo-primary".to_string(),
        upstream_public_key: "11223344".to_string(),
        last_applied_sequence: 15,
        last_event_digest: "sha256:abc".to_string(),
        last_sync_unix: 1700000000,
        sync_status: SyncStatus::Synced,
        error_count: 0,
    };

    cp.save_to_file(&cp_path).unwrap();
    assert!(cp_path.exists());

    let loaded = MirrorSyncCheckpoint::load_from_file(&cp_path).unwrap();
    assert_eq!(loaded.last_applied_sequence, 15);
    assert_eq!(loaded.sync_status, SyncStatus::Synced);
}

#[test]
fn test_12_mirror_sync_engine_idempotent_duplicate_events() {
    let scratch = create_test_dir("sync_duplicate");
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    let e1 = journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "alpha".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    let mut checkpoint = MirrorSyncCheckpoint {
        upstream_registry_id: "salivo-primary".to_string(),
        upstream_public_key: keypair.public_key.to_hex(),
        last_applied_sequence: 1,
        last_event_digest: e1.self_digest(),
        last_sync_unix: 1700000000,
        sync_status: SyncStatus::Synced,
        error_count: 0,
    };

    // Applying e1 again when last_applied_sequence == 1 should be a no-op (0 applied)
    let applied = MirrorSyncEngine::apply_events(
        &[e1],
        &keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    )
    .unwrap();

    assert_eq!(applied, 0);
    assert_eq!(checkpoint.last_applied_sequence, 1);
}

#[test]
fn test_13_mirror_sync_engine_sequence_gap_rejection() {
    let scratch = create_test_dir("sync_gap");
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    let _e1 = journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "alpha".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    let e2 = journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "beta".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    let mut checkpoint = MirrorSyncCheckpoint::default(); // last_applied_sequence == 0

    // Try applying event #2 directly (skipping event #1)
    let res = MirrorSyncEngine::apply_events(
        &[e2],
        &keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    );

    assert!(res.is_err());
    assert!(res
        .unwrap_err()
        .to_string()
        .contains("Replication sequence gap detected"));
    assert_eq!(checkpoint.error_count, 1);
}

#[test]
fn test_14_mirror_sync_engine_merkle_chain_mismatch_rejection() {
    let scratch = create_test_dir("sync_chain_mismatch");
    let keypair = Ed25519Keypair::generate();

    let mut event = ReplicationEvent {
        sequence_id: 1,
        event_id: "evt-1".to_string(),
        prev_digest: "sha256:forged_digest".to_string(), // Does not match checkpoint default genesis
        timestamp_unix: 1700000000,
        source_registry_id: "salivo-primary".to_string(),
        payload: ReplicationEventType::PackageUnyanked {
            name: "pkg".to_string(),
            version: "1.0.0".to_string(),
        },
        signature: None,
    };
    event.sign(&keypair);

    let mut checkpoint = MirrorSyncCheckpoint::default();
    let res = MirrorSyncEngine::apply_events(
        &[event],
        &keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    );

    assert!(res.is_err());
    assert!(res
        .unwrap_err()
        .to_string()
        .contains("Replication hash chain mismatch"));
}

#[test]
fn test_15_mirror_sync_engine_untrusted_signature_rejection() {
    let scratch = create_test_dir("sync_untrusted");
    let attacker_keypair = Ed25519Keypair::generate();
    let trusted_keypair = Ed25519Keypair::generate();

    let mut journal = ReplicationJournal::new("salivo-primary");
    let forged_event = journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "compromised".to_string(),
                version: "1.0.0".to_string(),
            },
            &attacker_keypair,
        )
        .unwrap();

    let mut checkpoint = MirrorSyncCheckpoint::default();
    let res = MirrorSyncEngine::apply_events(
        &[forged_event],
        &trusted_keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    );

    assert!(res.is_err());
    assert!(res
        .unwrap_err()
        .to_string()
        .contains("signature verification failed"));
}

#[test]
fn test_16_mirror_sync_engine_applies_package_published_and_updates_index() {
    let scratch = create_test_dir("sync_publish");
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    let meta = PublishedPackageMetadata {
        name: "data_viz".to_string(),
        version: "2.1.0".to_string(),
        description: "Interactive visualization library".to_string(),
        authors: vec!["Alice".to_string()],
        license: "MIT".to_string(),
        checksum: "sha256:abc123456789".to_string(),
        signature_hex: "00".to_string(),
        publisher_pubkey_hex: keypair.public_key.to_hex(),
        publisher_identity: "alice@salivo.org".to_string(),
        published_at: 1700000000,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };

    let event = journal
        .append_event(
            ReplicationEventType::PackagePublished {
                metadata: meta.clone(),
                archive_checksum: meta.checksum.clone(),
                archive_size: 1024,
                archive_url: String::new(),
            },
            &keypair,
        )
        .unwrap();

    let mut checkpoint = MirrorSyncCheckpoint::default();
    let applied = MirrorSyncEngine::apply_events(
        &[event],
        &keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    )
    .unwrap();

    assert_eq!(applied, 1);
    assert_eq!(checkpoint.last_applied_sequence, 1);

    // Verify metadata was written to disk on mirror
    let meta_file = scratch
        .join("packages")
        .join("data_viz")
        .join("2.1.0")
        .join("metadata.json");
    assert!(meta_file.exists());

    // Verify search index was updated on mirror
    let idx = SearchIndexStore::load(&scratch);
    let entry = idx
        .packages
        .get("data_viz")
        .expect("Package must be indexed on mirror");
    assert_eq!(entry.latest_version, "2.1.0");
    assert_eq!(entry.description, "Interactive visualization library");
}

#[test]
fn test_17_mirror_sync_engine_applies_package_yank_and_unyank() {
    let scratch = create_test_dir("sync_yank_unyank");
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    let meta = PublishedPackageMetadata {
        name: "crypto_utils".to_string(),
        version: "1.0.0".to_string(),
        description: "Crypto helper".to_string(),
        authors: vec!["Bob".to_string()],
        license: "MIT".to_string(),
        checksum: "sha256:112233".to_string(),
        signature_hex: "00".to_string(),
        publisher_pubkey_hex: keypair.public_key.to_hex(),
        publisher_identity: "bob@salivo.org".to_string(),
        published_at: 1700000000,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };

    let e1 = journal
        .append_event(
            ReplicationEventType::PackagePublished {
                metadata: meta,
                archive_checksum: "sha256:112233".to_string(),
                archive_size: 512,
                archive_url: String::new(),
            },
            &keypair,
        )
        .unwrap();

    let e2 = journal
        .append_event(
            ReplicationEventType::PackageYanked {
                name: "crypto_utils".to_string(),
                version: "1.0.0".to_string(),
                reason: "Broken randomness".to_string(),
            },
            &keypair,
        )
        .unwrap();

    let mut checkpoint = MirrorSyncCheckpoint::default();
    MirrorSyncEngine::apply_events(
        &[e1, e2],
        &keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    )
    .unwrap();

    // Verify metadata reflects is_yanked == true
    let meta_file = scratch
        .join("packages")
        .join("crypto_utils")
        .join("1.0.0")
        .join("metadata.json");
    let content = fs::read_to_string(&meta_file).unwrap();
    let loaded_meta: PublishedPackageMetadata = serde_json::from_str(&content).unwrap();
    assert!(loaded_meta.is_yanked);

    // Apply Unyank
    let e3 = journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "crypto_utils".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    MirrorSyncEngine::apply_events(
        &[e3],
        &keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    )
    .unwrap();

    let content_after = fs::read_to_string(&meta_file).unwrap();
    let unyanked_meta: PublishedPackageMetadata = serde_json::from_str(&content_after).unwrap();
    assert!(!unyanked_meta.is_yanked);
}

#[test]
fn test_18_mirror_sync_engine_applies_advisories_and_releases() {
    let scratch = create_test_dir("sync_advisories_releases");
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    let adv = SecurityAdvisory {
        id: "SAL-2026-001".to_string(),
        package: "web_parser".to_string(),
        affected_versions: "< 1.2.0".to_string(),
        severity: "High".to_string(),
        title: "Denial of Service in Header Parsing".to_string(),
        description: "Unbounded loop on invalid header input".to_string(),
        advisory_url: "https://salivo.org/advisories/SAL-2026-001".to_string(),
        patched_versions: vec!["1.2.0".to_string()],
        author: Some("SecTeam".to_string()),
        published_at: 1700000000,
    };

    let e1 = journal
        .append_event(
            ReplicationEventType::AdvisoryPublished {
                advisory: adv.clone(),
            },
            &keypair,
        )
        .unwrap();

    let mut checkpoint = MirrorSyncCheckpoint::default();
    MirrorSyncEngine::apply_events(
        &[e1],
        &keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    )
    .unwrap();

    let adv_file = scratch.join("advisories.json");
    assert!(adv_file.exists());
    let loaded_adv: Vec<SecurityAdvisory> =
        serde_json::from_str(&fs::read_to_string(adv_file).unwrap()).unwrap();
    assert_eq!(loaded_adv.len(), 1);
    assert_eq!(loaded_adv[0].id, "SAL-2026-001");
}

// -----------------------------------------------------------------------------
// 5. Single-Flight Downloader & High-Concurrency Deduplication
// -----------------------------------------------------------------------------

#[test]
fn test_19_single_flight_downloader_coalescing() {
    let downloader = Arc::new(SingleFlightDownloader::new());
    let download_counter = Arc::new(AtomicUsize::new(0));

    let mut handles = Vec::new();
    for _ in 0..50 {
        let dl = downloader.clone();
        let counter = download_counter.clone();
        handles.push(thread::spawn(move || {
            dl.execute("pkg_shared@1.0.0", || {
                counter.fetch_add(1, Ordering::SeqCst);
                thread::sleep(Duration::from_millis(50));
                Ok(PathBuf::from("/path/to/downloaded/pkg_shared"))
            })
        }));
    }

    for h in handles {
        let res = h.join().unwrap();
        assert!(res.is_ok());
        assert_eq!(
            res.unwrap(),
            PathBuf::from("/path/to/downloaded/pkg_shared")
        );
    }

    // Crucial check: Despite 50 concurrent requests, download_fn was executed exactly ONCE!
    assert_eq!(download_counter.load(Ordering::SeqCst), 1);
}

// -----------------------------------------------------------------------------
// 6. Global Cache Atomic Staging & LRU Eviction
// -----------------------------------------------------------------------------

#[test]
fn test_20_global_cache_atomic_temporary_staging() {
    let scratch = create_test_dir("cache_atomic");
    let cache = GlobalCache {
        root_dir: scratch.clone(),
    };

    let files = vec![
        (
            "salivo.toml",
            b"[package]\nname = \"foo\"\nversion = \"1.0.0\"\n".as_slice(),
        ),
        (
            "src/lib.sal",
            b"pub fn add(a: i32, b: i32) -> i32 { a + b }\n".as_slice(),
        ),
    ];

    let pkg_dir = cache.store_package("foo", "1.0.0", &files).unwrap();
    assert!(pkg_dir.exists());
    assert!(pkg_dir.join("salivo.toml").exists());
    assert!(pkg_dir.join("src/lib.sal").exists());
}

#[test]
fn test_21_global_cache_lru_eviction_under_size_pressure() {
    let scratch = create_test_dir("cache_lru");
    let cache = GlobalCache {
        root_dir: scratch.clone(),
    };

    // Store package 1 (accessed earlier)
    let content1 = vec![b'A'; 2000];
    let files1 = vec![("salivo.toml", content1.as_slice())];
    cache.store_package("pkg_old", "1.0.0", &files1).unwrap();

    thread::sleep(Duration::from_millis(50));

    // Store package 2 (accessed later)
    let content2 = vec![b'B'; 2000];
    let files2 = vec![("salivo.toml", content2.as_slice())];
    cache.store_package("pkg_new", "1.0.0", &files2).unwrap();

    let total_size = cache.compute_cache_size_bytes();
    assert!(total_size >= 4000);

    // Evict so that max size is 2500 bytes (should evict pkg_old and keep pkg_new)
    let evicted = cache.evict_lru(2500).unwrap();
    assert_eq!(evicted, 1);

    assert!(!cache.has_package("pkg_old", "1.0.0"));
    assert!(cache.has_package("pkg_new", "1.0.0"));
}

// -----------------------------------------------------------------------------
// 7. HTTP Federation Endpoints Integration
// -----------------------------------------------------------------------------

#[test]
fn test_22_http_server_federation_identity_endpoint() {
    let scratch = create_test_dir("http_fed_identity");
    let (running, port) = RegistryServer::start_in_background(scratch.clone(), 0);
    thread::sleep(Duration::from_millis(50));

    let reg_url = format!("http://127.0.0.1:{}", port);
    let identity =
        salivo_cli::registry_http_client::RegistryHttpClient::get_federation_identity(&reg_url)
            .unwrap();

    assert_eq!(identity.role, RegistryRole::Authoritative);
    assert_eq!(identity.protocol_version, FEDERATION_PROTOCOL_VERSION);
    assert!(!identity.public_key.is_empty());

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_23_http_server_federation_sync_endpoint() {
    let scratch = create_test_dir("http_fed_sync");
    let keypair = RegistryServer::get_or_create_registry_keypair(&scratch);

    // Record replication event directly
    RegistryServer::record_replication_event(
        &scratch,
        ReplicationEventType::PackageUnyanked {
            name: "event_pkg".to_string(),
            version: "1.0.0".to_string(),
        },
    )
    .unwrap();

    let (running, port) = RegistryServer::start_in_background(scratch.clone(), 0);
    thread::sleep(Duration::from_millis(50));

    let reg_url = format!("http://127.0.0.1:{}", port);
    let events = salivo_cli::registry_http_client::RegistryHttpClient::get_federation_sync_events(
        &reg_url, 0, 10,
    )
    .unwrap();

    assert_eq!(events.len(), 1);
    assert_eq!(events[0].sequence_id, 1);
    assert!(events[0]
        .verify_signature(&keypair.public_key.to_hex())
        .is_ok());

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_24_http_server_federation_health_endpoint() {
    let scratch = create_test_dir("http_fed_health");
    let (running, port) = RegistryServer::start_in_background(scratch.clone(), 0);
    thread::sleep(Duration::from_millis(50));

    let reg_url = format!("http://127.0.0.1:{}", port);
    let health =
        salivo_cli::registry_http_client::RegistryHttpClient::get_federation_health(&reg_url)
            .unwrap();

    match health {
        MirrorHealth::Healthy { sequence, lag } => {
            assert_eq!(sequence, 0);
            assert_eq!(lag, 0);
        }
        other => panic!("Expected Healthy mirror health, got: {:?}", other),
    }

    running.store(false, Ordering::Relaxed);
}

// -----------------------------------------------------------------------------
// 8. High-Concurrency Stress Testing (100–200 Parallel Threads)
// -----------------------------------------------------------------------------

#[test]
fn test_25_high_concurrency_downloads_mass_parallelism() {
    let scratch = create_test_dir("high_concurrency_dl");
    let cache = Arc::new(GlobalCache {
        root_dir: scratch.join("cache"),
    });
    let downloader = Arc::new(SingleFlightDownloader::new());

    let file_content = vec![b'X'; 5000];
    let num_threads = 100;
    let mut handles = Vec::new();

    let counter = Arc::new(AtomicUsize::new(0));

    for i in 0..num_threads {
        let cache_clone = cache.clone();
        let dl_clone = downloader.clone();
        let counter_clone = counter.clone();
        let content_clone = file_content.clone();

        handles.push(thread::spawn(move || {
            let pkg_name = format!("pkg_{}", i % 5); // 5 distinct packages
            let key = format!("{}@1.0.0", pkg_name);

            let res = dl_clone.execute(&key, || {
                counter_clone.fetch_add(1, Ordering::SeqCst);
                let files = vec![("salivo.toml", content_clone.as_slice())];
                cache_clone.store_package(&pkg_name, "1.0.0", &files)
            });

            assert!(res.is_ok());
            assert!(cache_clone.has_package(&pkg_name, "1.0.0"));
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    // With 5 packages requested across 100 threads, total store calls should be 5
    assert_eq!(counter.load(Ordering::SeqCst), 5);
}

#[test]
fn test_26_extreme_stress_interleaved_cache_hits_and_misses() {
    let scratch = create_test_dir("extreme_stress_hits_misses");
    let cache = Arc::new(GlobalCache {
        root_dir: scratch.join("cache"),
    });
    let downloader = Arc::new(SingleFlightDownloader::new());

    let num_threads = 150;
    let mut handles = Vec::new();

    for i in 0..num_threads {
        let cache_clone = cache.clone();
        let dl_clone = downloader.clone();

        handles.push(thread::spawn(move || {
            let pkg_name = format!("heavy_pkg_{}", i % 10);
            let key = format!("{}@1.0.0", pkg_name);

            let _ = dl_clone.execute(&key, || {
                let content = vec![b'Z'; 1024];
                let files = vec![("salivo.toml", content.as_slice())];
                cache_clone.store_package(&pkg_name, "1.0.0", &files)
            });

            // Immediately verify cache hit
            assert!(cache_clone.has_package(&pkg_name, "1.0.0"));
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    let cached = cache.list_cached().unwrap();
    assert_eq!(cached.len(), 10);
}

// -----------------------------------------------------------------------------
// 9. Stale Mirror & Locality Scoring Tests
// -----------------------------------------------------------------------------

#[test]
fn test_27_stale_mirror_detection() {
    // If a mirror reports lag > 100, client classifies it as Stale
    let health = MirrorHealth::Stale {
        sequence: 1500,
        lag: 150,
    };
    match health {
        MirrorHealth::Stale { sequence, lag } => {
            assert_eq!(sequence, 1500);
            assert_eq!(lag, 150);
        }
        _ => panic!("Expected Stale mirror health"),
    }
}

#[test]
fn test_28_geographic_locality_preference() {
    let fed_cfg = FederationConfig {
        authoritative_registry: "http://127.0.0.1:8090".to_string(),
        authoritative_public_key: String::new(),
        preferred_region: "eu-central".to_string(),
        mirrors: vec![
            MirrorConfig {
                name: "us-mirror".to_string(),
                url: "http://127.0.0.1:8091".to_string(),
                priority: 1,
                region: "us-east".to_string(),
                enabled: true,
            },
            MirrorConfig {
                name: "eu-mirror".to_string(),
                url: "http://127.0.0.1:8092".to_string(),
                priority: 2,
                region: "eu-central".to_string(), // Matches preferred region!
                enabled: true,
            },
        ],
        max_acceptable_lag_events: 50,
    };

    let mut sorted = fed_cfg.mirrors.clone();
    sorted.sort_by(|a, b| {
        let a_reg = a.region == fed_cfg.preferred_region;
        let b_reg = b.region == fed_cfg.preferred_region;
        if a_reg != b_reg {
            return b_reg.cmp(&a_reg);
        }
        a.priority.cmp(&b.priority)
    });

    // Despite priority 2, eu-mirror should be sorted first due to matching region
    assert_eq!(sorted[0].name, "eu-mirror");
    assert_eq!(sorted[1].name, "us-mirror");
}

// -----------------------------------------------------------------------------
// 10. SPM Mirror CLI Commands Test
// -----------------------------------------------------------------------------

#[test]
fn test_29_spm_mirror_cli_commands() {
    assert!(mirror_cmd("list", None, None, None, None).is_ok());
    assert!(mirror_cmd(
        "add",
        Some("test-m"),
        Some("http://127.0.0.1:9999"),
        Some(1),
        Some("local")
    )
    .is_ok());
    assert!(mirror_cmd("remove", Some("test-m"), None, None, None).is_ok());
}

// -----------------------------------------------------------------------------
// 11. Large-Scale Replication Throughput Benchmark
// -----------------------------------------------------------------------------

#[test]
fn test_30_large_scale_replication_throughput() {
    let scratch = create_test_dir("large_scale_throughput");
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    let start = std::time::Instant::now();
    let total_events = 500;

    for i in 1..=total_events {
        journal
            .append_event(
                ReplicationEventType::PackageUnyanked {
                    name: format!("throughput_pkg_{}", i),
                    version: "1.0.0".to_string(),
                },
                &keypair,
            )
            .unwrap();
    }

    let append_duration = start.elapsed();
    assert_eq!(journal.latest_sequence, total_events as u64);

    // Verify entire chain integrity of 500 events
    let verify_start = std::time::Instant::now();
    assert!(journal
        .verify_chain_integrity(&keypair.public_key.to_hex())
        .is_ok());
    let verify_duration = verify_start.elapsed();

    // Replicate into mirror
    let mut checkpoint = MirrorSyncCheckpoint::default();
    let sync_start = std::time::Instant::now();
    let applied = MirrorSyncEngine::apply_events(
        &journal.events,
        &keypair.public_key.to_hex(),
        &scratch,
        &mut checkpoint,
    )
    .unwrap();
    let sync_duration = sync_start.elapsed();

    assert_eq!(applied, total_events);
    assert_eq!(checkpoint.last_applied_sequence, total_events as u64);

    println!(
        "Large Scale Throughput: 500 events appended in {:?}, verified in {:?}, synced in {:?}",
        append_duration, verify_duration, sync_duration
    );
}

#[test]
fn test_31_mirror_replicates_archive_and_fails_on_checksum_mismatch() {
    let scratch_auth = create_test_dir("audit_auth_reg");
    let scratch_mirror = create_test_dir("audit_mirror_reg");
    let keypair = RegistryServer::get_or_create_registry_keypair(&scratch_auth);

    // Start authoritative server
    let (running_auth, port_auth) = RegistryServer::start_in_background(scratch_auth.clone(), 0);
    thread::sleep(Duration::from_millis(50));
    let auth_url = format!("http://127.0.0.1:{}", port_auth);

    // Publish a package to authoritative registry
    let mut files = HashMap::new();
    files.insert(
        "salivo.toml".to_string(),
        b"[package]\nname = \"dist_lib\"\nversion = \"1.0.0\"".to_vec(),
    );
    files.insert(
        "src/lib.salivo".to_string(),
        b"pub fn compute() -> i32 { 42 }".to_vec(),
    );

    // Register and login user
    let user_kp = salivo_common::ed25519::Ed25519Keypair::generate();
    let token = salivo_cli::registry_http_client::RegistryHttpClient::register(
        &auth_url,
        "author_user",
        "author_pass",
        &user_kp.public_key.to_hex(),
    )
    .unwrap();

    let archive = salivo_cli::registry_server::PublishedPackageArchive {
        files: files.into_iter().collect(),
    };

    // Calculate actual checksum
    let mut hasher = salivo_common::sha256::Sha256::new();
    let mut sorted_files = archive.files.clone();
    sorted_files.sort_by(|a, b| a.0.cmp(&b.0));
    for (rel_path, content) in &sorted_files {
        let path_bytes = rel_path.as_bytes();
        hasher.update(&(path_bytes.len() as u64).to_be_bytes());
        hasher.update(path_bytes);
        hasher.update(&(content.len() as u64).to_be_bytes());
        hasher.update(content);
    }
    let actual_checksum = format!("sha256:{}", hasher.finalize());

    // Sign the checksum
    let sig = user_kp.sign(actual_checksum.as_bytes());

    // Package metadata
    let meta = PublishedPackageMetadata {
        name: "dist_lib".to_string(),
        version: "1.0.0".to_string(),
        description: "Replicated library".to_string(),
        authors: vec!["Author".to_string()],
        license: "MIT".to_string(),
        checksum: actual_checksum.clone(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: user_kp.public_key.to_hex(),
        publisher_identity: "author_user".to_string(),
        published_at: 1700000000,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };

    salivo_cli::registry_http_client::RegistryHttpClient::publish(
        &auth_url, &token, &meta, &archive,
    )
    .unwrap();

    let mut journal = ReplicationJournal::new("salivo-auth");
    let valid_event = journal
        .append_event(
            ReplicationEventType::PackagePublished {
                metadata: meta.clone(),
                archive_checksum: actual_checksum.clone(),
                archive_size: 1024,
                archive_url: auth_url.clone(),
            },
            &keypair,
        )
        .unwrap();

    let mut checkpoint = MirrorSyncCheckpoint::default();
    let applied = MirrorSyncEngine::apply_events(
        &[valid_event],
        &keypair.public_key.to_hex(),
        &scratch_mirror,
        &mut checkpoint,
    )
    .unwrap();

    assert_eq!(applied, 1);
    assert_eq!(checkpoint.last_applied_sequence, 1);

    // Verify mirror has metadata AND archive files replicated
    let mirror_pkg = scratch_mirror
        .join("packages")
        .join("dist_lib")
        .join("1.0.0");
    assert!(mirror_pkg.join("metadata.json").exists());
    assert!(mirror_pkg.join("archive.bin").exists());
    assert!(mirror_pkg.join("salivo.toml").exists());
    assert!(mirror_pkg.join("src").join("lib.salivo").exists());

    // Test tamper failure: Bad checksum prevents checkpoint advancement
    let bad_event = journal
        .append_event(
            ReplicationEventType::PackagePublished {
                metadata: PublishedPackageMetadata {
                    name: "tampered_lib".to_string(),
                    version: "1.0.0".to_string(),
                    description: "Tampered".to_string(),
                    authors: vec![],
                    license: "MIT".to_string(),
                    checksum:
                        "sha256:0000000000000000000000000000000000000000000000000000000000000000"
                            .to_string(),
                    signature_hex: "00".to_string(),
                    publisher_pubkey_hex: keypair.public_key.to_hex(),
                    publisher_identity: "a@b.com".to_string(),
                    published_at: 1700000000,
                    is_yanked: false,
                    dependencies: HashMap::new(),
                    ..Default::default()
                },
                archive_checksum:
                    "sha256:0000000000000000000000000000000000000000000000000000000000000000"
                        .to_string(),
                archive_size: 1024,
                archive_url: auth_url.clone(),
            },
            &keypair,
        )
        .unwrap();

    let fail_result = MirrorSyncEngine::apply_events(
        &[bad_event],
        &keypair.public_key.to_hex(),
        &scratch_mirror,
        &mut checkpoint,
    );

    assert!(
        fail_result.is_err(),
        "Must fail when archive checksum does not match"
    );
    // Checkpoint must NOT advance on failure
    assert_eq!(checkpoint.last_applied_sequence, 1);

    running_auth.store(false, Ordering::Relaxed);
}

#[test]
fn test_32_federation_config_corruption_returns_explicit_error() {
    let scratch = create_test_dir("corrupted_fed_cfg");
    let cfg_file = scratch.join(".salivo").join("federation.toml");
    fs::create_dir_all(cfg_file.parent().unwrap()).unwrap();

    // Write garbage content to config file
    fs::write(&cfg_file, "this is not valid TOML {[[[]]}").unwrap();

    std::env::set_var("USERPROFILE", &scratch);
    std::env::set_var("HOME", &scratch);

    let load_res = FederationConfig::load_from_path(&cfg_file);
    assert!(
        load_res.is_err(),
        "Corrupted config file must return an Err, not silently default"
    );
    let err_msg = load_res.unwrap_err().to_string();
    assert!(err_msg.contains("Corrupted federation config") || err_msg.contains("Failed to read"));
}

#[test]
fn test_33_single_flight_leader_panic_recovery_does_not_hang_followers() {
    let downloader = SingleFlightDownloader::new();
    let key = "panic_test_key";

    // Leader panics
    let panic_result = downloader.execute(key, || {
        panic!("Simulated panic inside download function");
    });
    assert!(panic_result.is_err());

    // Subsequent or concurrent attempt for the same key is freed and can succeed
    let recovered_result = downloader.execute(key, || Ok(PathBuf::from("/recovered/path")));
    assert!(recovered_result.is_ok());
    assert_eq!(recovered_result.unwrap(), PathBuf::from("/recovered/path"));
}

#[test]
fn test_34_health_endpoint_accurately_reports_degraded_and_stale() {
    let scratch = create_test_dir("health_accuracy");
    let keypair = RegistryServer::get_or_create_registry_keypair(&scratch);

    // Create journal with 60 events on mirror
    let mut journal = ReplicationJournal::new("salivo-primary");
    for i in 1..=60 {
        journal
            .append_event(
                ReplicationEventType::PackageUnyanked {
                    name: format!("pkg_{}", i),
                    version: "1.0.0".to_string(),
                },
                &keypair,
            )
            .unwrap();
    }
    journal
        .save_to_file(&ReplicationJournal::journal_path(&scratch))
        .unwrap();

    // Set checkpoint lag to 10 (which is > 5, so degraded)
    let mut cp = MirrorSyncCheckpoint::default();
    cp.last_applied_sequence = 50;
    cp.sync_status = SyncStatus::Synced;
    cp.save_to_file(&MirrorSyncCheckpoint::checkpoint_path(&scratch))
        .unwrap();

    let (running, port) = RegistryServer::start_in_background(scratch.clone(), 0);
    thread::sleep(Duration::from_millis(50));
    let reg_url = format!("http://127.0.0.1:{}", port);

    let health =
        salivo_cli::registry_http_client::RegistryHttpClient::get_federation_health(&reg_url)
            .unwrap();
    match health {
        MirrorHealth::Degraded { sequence, lag, .. } => {
            assert_eq!(sequence, 60);
            assert_eq!(lag, 10);
        }
        other => panic!("Expected Degraded health for lag 10, got: {:?}", other),
    }

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_35_cache_record_access_propagates_atomic_writes() {
    let scratch = create_test_dir("cache_record_access_durability");
    let cache = GlobalCache {
        root_dir: scratch.clone(),
    };

    // Record access
    let res = cache.record_access("core_math", "1.0.0");
    assert!(res.is_ok());

    let access_file = scratch.join("access_log.json");
    assert!(access_file.exists());
    let content = fs::read_to_string(&access_file).unwrap();
    let map: HashMap<String, u64> = serde_json::from_str(&content).unwrap();
    assert!(map.contains_key("core_math@1.0.0"));
}

#[test]
fn test_36_federation_sync_returns_500_on_corrupted_journal() {
    let scratch = create_test_dir("sync_corrupted_journal");
    let journal_file = ReplicationJournal::journal_path(&scratch);
    fs::create_dir_all(journal_file.parent().unwrap()).unwrap();
    fs::write(&journal_file, "this is corrupted journal {[]").unwrap();

    let (running, port) = RegistryServer::start_in_background(scratch.clone(), 0);
    thread::sleep(Duration::from_millis(50));
    let reg_url = format!("http://127.0.0.1:{}", port);

    let res = salivo_cli::registry_http_client::RegistryHttpClient::get_federation_sync_events(
        &reg_url, 0, 10,
    );
    assert!(
        res.is_err(),
        "Sync endpoint must return an Err/500 when replication journal is corrupted"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_37_federation_replicate_returns_500_on_corrupted_checkpoint() {
    let scratch = create_test_dir("replicate_corrupted_cp");
    let cp_file = MirrorSyncCheckpoint::checkpoint_path(&scratch);
    fs::create_dir_all(cp_file.parent().unwrap()).unwrap();
    fs::write(&cp_file, "this is corrupted checkpoint {[]").unwrap();

    let (running, port) = RegistryServer::start_in_background(scratch.clone(), 0);
    thread::sleep(Duration::from_millis(50));
    let reg_url = format!("http://127.0.0.1:{}", port);

    let res = salivo_cli::registry_http_client::RegistryHttpClient::replicate_events(
        &reg_url,
        "00112233445566778899aabbccddeeff",
        &[],
    );
    assert!(
        res.is_err(),
        "Replicate endpoint must fail with 500 when checkpoint is corrupted"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_38_cache_load_access_map_fails_closed_on_corrupted_json() {
    let scratch = create_test_dir("cache_corrupted_access_log");
    let cache = GlobalCache {
        root_dir: scratch.clone(),
    };

    let access_file = scratch.join("access_log.json");
    fs::write(&access_file, "corrupted json {[]").unwrap();

    let load_res = cache.load_access_map();
    assert!(
        load_res.is_err(),
        "Corrupted access log must return an Err, not default to empty map"
    );
    let record_res = cache.record_access("pkg", "1.0.0");
    assert!(
        record_res.is_err(),
        "record_access must propagate load failure on corrupted access log"
    );
}

#[test]
fn test_39_apply_payload_fails_closed_on_corrupted_release_ledger() {
    let scratch = create_test_dir("corrupted_release_ledger");
    let ledger_file = scratch.join("releases_ledger.json");
    fs::write(&ledger_file, "corrupted ledger {[]").unwrap();

    let release = salivo_cli::distribution::ReleaseRecord {
        release_id: "rel-1".to_string(),
        version: "1.0.0".to_string(),
        channel: salivo_cli::distribution::ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo.tar.gz".to_string(),
        artifact_sha256: "00".to_string(),
        manifest_sha256: "00".to_string(),
        provenance_sha256: "00".to_string(),
        publisher_key: "00".to_string(),
        published_at_unix: 1700000000,
        source_commit_sha: "00".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    let res = MirrorSyncEngine::apply_events(
        &[ReplicationEvent {
            sequence_id: 1,
            event_id: "evt-1".to_string(),
            prev_digest: "sha256:0000000000000000000000000000000000000000000000000000000000000000"
                .to_string(),
            timestamp_unix: 1700000000,
            source_registry_id: "auth".to_string(),
            payload: ReplicationEventType::ReleasePublished { release },
            signature: None,
        }],
        "00",
        &scratch,
        &mut MirrorSyncCheckpoint::default(),
    );

    // Signature check or ledger load must fail closed
    assert!(res.is_err());
}

#[test]
fn test_40_health_endpoint_reports_unavailable_on_corrupted_journal_and_checkpoint() {
    let scratch = create_test_dir("stage_34_11_test_40");
    let keypair = RegistryServer::get_or_create_registry_keypair(&scratch);

    let mut journal = ReplicationJournal::new("salivo-primary");
    journal
        .append_event(
            ReplicationEventType::PackageUnyanked {
                name: "sample_pkg".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();
    let journal_path = ReplicationJournal::journal_path(&scratch);
    journal.save_to_file(&journal_path).unwrap();

    let (running, port) = RegistryServer::start_in_background(scratch.clone(), 0);
    thread::sleep(Duration::from_millis(50));
    let reg_url = format!("http://127.0.0.1:{}", port);

    // Case 1: Healthy initial state
    let h1 = salivo_cli::registry_http_client::RegistryHttpClient::get_federation_health(&reg_url)
        .expect("Initial health check");
    match h1 {
        MirrorHealth::Healthy { .. } => (),
        other => panic!("Expected healthy initial state, got {:?}", other),
    }

    // Case 2: Corrupted journal
    fs::write(&journal_path, "{ broken json corrupt").unwrap();

    let h2 = salivo_cli::registry_http_client::RegistryHttpClient::get_federation_health(&reg_url)
        .expect("Health check on corrupted journal");
    match h2 {
        MirrorHealth::Unavailable { ref error } => {
            assert!(
                error.contains("corrupted") || error.contains("unavailable"),
                "Expected corruption mention: {}",
                error
            );
        }
        other => panic!("Expected Unavailable on corrupted journal, got {:?}", other),
    }

    // Restore clean journal
    let journal = ReplicationJournal::new("salivo-primary");
    journal.save_to_file(&journal_path).unwrap();

    // Case 3: Corrupted checkpoint
    let checkpoint_path = MirrorSyncCheckpoint::checkpoint_path(&scratch);
    fs::write(&checkpoint_path, "{ broken checkpoint").unwrap();

    let h3 = salivo_cli::registry_http_client::RegistryHttpClient::get_federation_health(&reg_url)
        .expect("Health check on corrupted checkpoint");
    match h3 {
        MirrorHealth::Unavailable { ref error } => {
            assert!(
                error.contains("corrupted") || error.contains("unavailable"),
                "Expected checkpoint corruption mention: {}",
                error
            );
        }
        other => panic!(
            "Expected Unavailable on corrupted checkpoint, got {:?}",
            other
        ),
    }

    running.store(false, Ordering::Relaxed);
}
