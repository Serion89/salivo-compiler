// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Stage 34.12: Ecosystem Maturity, API Stability & LTS Readiness Test Suite
//!
//! Comprehensive test suite validating:
//! 1. Package deprecation machinery and atomic transactions
//! 2. Federation and replication of deprecation events
//! 3. SemVer-aware migration diagnostics and compiler-style formatting
//! 4. Removal version boundary enforcement on fresh vs locked resolution
//! 5. API stability freeze, deterministic snapshots, and semantic diffing
//! 6. ABI boundary verification and layout checking
//! 7. Release engineering and LTS promotion validation gates
//! 8. Fail-closed invariants and corrupted state handling

use salivo_cli::api_stability::{
    AbiCompatibility, AbiMetadata, AbiSymbol, AbiTypeLayout, ApiChange, ApiChangeKind,
    ApiCompatibility, ApiDiff, ApiItem, ApiSnapshot, ApiStability,
};
use salivo_cli::deprecation::{
    classify_semver_migration, format_compiler_deprecation_warning, DeprecationReason,
    DeprecationSeverity, MigrationDiagnostic, MigrationKind, PackageDeprecation,
};
use salivo_cli::distribution::{validate_lts_readiness, ReleaseChannel, ReleaseRecord};
use salivo_cli::federation::{
    MirrorSyncCheckpoint, MirrorSyncEngine, ReplicationEventType, ReplicationJournal,
};
use salivo_cli::key_manager::KeyManager;
use salivo_cli::manifest::{Manifest, PackageManifest};
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::{
    PublishedPackageArchive, PublishedPackageMetadata, RegistryServer,
};
use salivo_cli::resolver::{check_graph_deprecations, DependencyGraph, ResolvedNode};
use salivo_common::ed25519::Ed25519Keypair;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

fn create_test_dir(name: &str) -> PathBuf {
    let base = std::env::temp_dir()
        .join("salivo_stage34_12_tests")
        .join(name);
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    base
}

fn setup_test_registry(
    test_name: &str,
) -> (
    PathBuf,
    String,
    String,
    Ed25519Keypair,
    Arc<AtomicBool>,
    u16,
) {
    let db_dir = create_test_dir(test_name).join("db");
    fs::create_dir_all(&db_dir).unwrap();

    let (running, port) = RegistryServer::start_in_background(db_dir.clone(), 0);
    thread::sleep(Duration::from_millis(150));
    let reg_url = format!("http://127.0.0.1:{}", port);

    let keypair = KeyManager::generate_key(Some(test_name)).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "test_owner",
        "password123",
        &keypair.public_key.to_hex(),
    )
    .unwrap();

    (db_dir, reg_url, token, keypair, running, port)
}

fn publish_dummy_package(
    reg_url: &str,
    token: &str,
    keypair: &Ed25519Keypair,
    name: &str,
    version: &str,
) -> PublishedPackageMetadata {
    use salivo_common::sha256::Sha256;
    let archive = PublishedPackageArchive {
        files: vec![(
            "src/lib.sal".to_string(),
            b"module dummy;\n\npub func hello() {}\n".to_vec(),
        )],
    };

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
    let sig = keypair.sign(calc_checksum.as_bytes());

    let meta = PublishedPackageMetadata {
        name: name.to_string(),
        version: version.to_string(),
        description: format!("Dummy package {}", name),
        authors: vec!["Test Author".to_string()],
        license: "MIT".to_string(),
        checksum: calc_checksum,
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: keypair.public_key.to_hex(),
        publisher_identity: "test_owner".to_string(),
        published_at: 1700000000,
        is_yanked: false,
        dependencies: HashMap::new(),
        deprecation: None,
        api_stability: ApiStability::Stable,
        abi_metadata: None,
        attestation: None,
    };
    RegistryHttpClient::publish(reg_url, token, &meta, &archive).unwrap();
    meta
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 1: Package Deprecation Mechanics
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_01_deprecate_package_sets_metadata_fields() {
    let (_db_dir, reg_url, token, kp, running, _port) = setup_test_registry("deprecate_fields");
    publish_dummy_package(&reg_url, &token, &kp, "log-helper", "1.0.0");

    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Superseded,
        message: "Please upgrade to log-helper-v2".to_string(),
        replacement: Some("log-helper-v2".to_string()),
        deprecated_since: Some("1.2.0".to_string()),
        removal_version: Some("2.0.0".to_string()),
    };

    RegistryHttpClient::deprecate(&reg_url, &token, "log-helper", "1.0.0", &dep).unwrap();

    let meta = RegistryHttpClient::get_metadata(&reg_url, "log-helper", "1.0.0").unwrap();
    assert!(meta.deprecation.is_some());
    let d = meta.deprecation.unwrap();
    assert!(d.is_deprecated);
    assert_eq!(d.reason, DeprecationReason::Superseded);
    assert_eq!(d.replacement.as_deref(), Some("log-helper-v2"));
    assert_eq!(d.deprecated_since.as_deref(), Some("1.2.0"));
    assert_eq!(d.removal_version.as_deref(), Some("2.0.0"));

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_02_undeprecate_package_restores_active_state() {
    let (_db_dir, reg_url, token, kp, running, _port) = setup_test_registry("undeprecate_restore");
    publish_dummy_package(&reg_url, &token, &kp, "math-core", "1.0.0");

    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Deprecated,
        message: "Accidentally deprecated".to_string(),
        ..Default::default()
    };
    RegistryHttpClient::deprecate(&reg_url, &token, "math-core", "1.0.0", &dep).unwrap();

    let meta_before = RegistryHttpClient::get_metadata(&reg_url, "math-core", "1.0.0").unwrap();
    assert!(meta_before.deprecation.is_some());

    RegistryHttpClient::undeprecate(&reg_url, &token, "math-core", "1.0.0").unwrap();

    let meta_after = RegistryHttpClient::get_metadata(&reg_url, "math-core", "1.0.0").unwrap();
    assert!(meta_after.deprecation.is_none());

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_03_non_owner_cannot_deprecate_package() {
    let (_db_dir, reg_url, owner_token, owner_kp, running, _port) =
        setup_test_registry("non_owner_deprecate");
    publish_dummy_package(&reg_url, &owner_token, &owner_kp, "secure-auth", "1.0.0");

    // Register a second, unauthorized user
    let hacker_kp = KeyManager::generate_key(Some("hacker")).unwrap();
    let hacker_token = RegistryHttpClient::register(
        &reg_url,
        "hacker_bob",
        "pass123",
        &hacker_kp.public_key.to_hex(),
    )
    .unwrap();

    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Security,
        message: "Malicious deprecation attempt".to_string(),
        ..Default::default()
    };

    let res = RegistryHttpClient::deprecate(&reg_url, &hacker_token, "secure-auth", "1.0.0", &dep);
    assert!(
        res.is_err(),
        "Non-owner deprecation must return 403 Forbidden"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_04_deprecate_non_existent_package_returns_404() {
    let (_db_dir, reg_url, token, _kp, running, _port) = setup_test_registry("deprecate_404");

    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Deprecated,
        ..Default::default()
    };

    let res = RegistryHttpClient::deprecate(&reg_url, &token, "ghost-pkg", "1.0.0", &dep);
    assert!(
        res.is_err(),
        "Deprecating non-existent package must return error"
    );

    running.store(false, Ordering::Relaxed);
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 2: Replication & Federation of Deprecation Events
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_05_deprecation_emits_package_deprecated_replication_event() {
    let (db_dir, reg_url, token, kp, running, _port) = setup_test_registry("repl_deprecated_event");
    publish_dummy_package(&reg_url, &token, &kp, "repl-pkg", "1.0.0");

    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::MaintenanceEnded,
        message: "No longer maintained".to_string(),
        replacement: Some("repl-pkg-ng".to_string()),
        deprecated_since: Some("1.0.0".to_string()),
        removal_version: None,
    };
    RegistryHttpClient::deprecate(&reg_url, &token, "repl-pkg", "1.0.0", &dep).unwrap();

    let journal =
        ReplicationJournal::load_from_file(&db_dir.join("federation_journal.json")).unwrap();
    let has_dep_event = journal.events.iter().any(|e| match &e.payload {
        ReplicationEventType::PackageDeprecated {
            name,
            version,
            deprecation,
        } => {
            name == "repl-pkg"
                && version == "1.0.0"
                && deprecation.reason == DeprecationReason::MaintenanceEnded
        }
        _ => false,
    });
    assert!(
        has_dep_event,
        "Federation journal must record PackageDeprecated event"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_06_undeprecation_emits_package_undeprecated_replication_event() {
    let (db_dir, reg_url, token, kp, running, _port) =
        setup_test_registry("repl_undeprecated_event");
    publish_dummy_package(&reg_url, &token, &kp, "repl-undep", "1.0.0");

    let dep = PackageDeprecation {
        is_deprecated: true,
        ..Default::default()
    };
    RegistryHttpClient::deprecate(&reg_url, &token, "repl-undep", "1.0.0", &dep).unwrap();
    RegistryHttpClient::undeprecate(&reg_url, &token, "repl-undep", "1.0.0").unwrap();

    let journal =
        ReplicationJournal::load_from_file(&db_dir.join("federation_journal.json")).unwrap();
    let has_undep_event = journal.events.iter().any(|e| match &e.payload {
        ReplicationEventType::PackageUndeprecated { name, version } => {
            name == "repl-undep" && version == "1.0.0"
        }
        _ => false,
    });
    assert!(
        has_undep_event,
        "Federation journal must record PackageUndeprecated event"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_07_mirror_sync_engine_applies_deprecation_and_undeprecation() {
    let scratch_mirror = create_test_dir("mirror_sync_dep");
    let keypair = Ed25519Keypair::generate();
    let mut journal = ReplicationJournal::new("salivo-primary");

    // 1. Initial publish event
    let meta = PublishedPackageMetadata {
        name: "mirror_lib".to_string(),
        version: "1.0.0".to_string(),
        description: "Mirror test library".to_string(),
        authors: vec!["Author".to_string()],
        license: "MIT".to_string(),
        checksum: "sha256:11223344".to_string(),
        signature_hex: "00".to_string(),
        publisher_pubkey_hex: keypair.public_key.to_hex(),
        publisher_identity: "author@salivo.org".to_string(),
        published_at: 1700000000,
        is_yanked: false,
        dependencies: HashMap::new(),
        deprecation: None,
        api_stability: ApiStability::Stable,
        abi_metadata: None,
        attestation: None,
    };
    let e1 = journal
        .append_event(
            ReplicationEventType::PackagePublished {
                metadata: meta.clone(),
                archive_checksum: meta.checksum.clone(),
                archive_size: 512,
                archive_url: String::new(),
            },
            &keypair,
        )
        .unwrap();

    // 2. Deprecation event
    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Superseded,
        message: "Superseded on mirror".to_string(),
        replacement: Some("mirror_lib_v2".to_string()),
        deprecated_since: Some("1.0.0".to_string()),
        removal_version: Some("2.0.0".to_string()),
    };
    let e2 = journal
        .append_event(
            ReplicationEventType::PackageDeprecated {
                name: "mirror_lib".to_string(),
                version: "1.0.0".to_string(),
                deprecation: dep.clone(),
            },
            &keypair,
        )
        .unwrap();

    let mut checkpoint = MirrorSyncCheckpoint::default();
    let applied = MirrorSyncEngine::apply_events(
        &[e1, e2],
        &keypair.public_key.to_hex(),
        &scratch_mirror,
        &mut checkpoint,
    )
    .unwrap();

    assert_eq!(applied, 2);
    let meta_file = scratch_mirror
        .join("packages")
        .join("mirror_lib")
        .join("1.0.0")
        .join("metadata.json");
    let content = fs::read_to_string(&meta_file).unwrap();
    let mirror_meta: PublishedPackageMetadata = serde_json::from_str(&content).unwrap();
    assert!(mirror_meta.deprecation.is_some());
    assert_eq!(
        mirror_meta.deprecation.unwrap().reason,
        DeprecationReason::Superseded
    );

    // 3. Undeprecation event applied on mirror
    let e3 = journal
        .append_event(
            ReplicationEventType::PackageUndeprecated {
                name: "mirror_lib".to_string(),
                version: "1.0.0".to_string(),
            },
            &keypair,
        )
        .unwrap();

    let applied3 = MirrorSyncEngine::apply_events(
        &[e3],
        &keypair.public_key.to_hex(),
        &scratch_mirror,
        &mut checkpoint,
    )
    .unwrap();
    assert_eq!(applied3, 1);

    let content3 = fs::read_to_string(&meta_file).unwrap();
    let mirror_meta3: PublishedPackageMetadata = serde_json::from_str(&content3).unwrap();
    assert!(mirror_meta3.deprecation.is_none());
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 3: Fail-Closed Transactional Deprecation
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_08_corrupted_journal_prevents_deprecation_and_fails_closed() {
    let (db_dir, reg_url, token, kp, running, _port) = setup_test_registry("fail_closed_dep");
    publish_dummy_package(&reg_url, &token, &kp, "tx-fail-pkg", "1.0.0");

    // Corrupt federation_journal.json on disk to simulate write failure / lock failure
    let journal_path = db_dir.join("federation_journal.json");
    fs::write(&journal_path, b"CORRUPTED_NON_JSON_DATA").unwrap();

    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Security,
        ..Default::default()
    };

    let res = RegistryHttpClient::deprecate(&reg_url, &token, "tx-fail-pkg", "1.0.0", &dep);
    assert!(
        res.is_err(),
        "Deprecation must fail closed when journal recording fails"
    );

    // Verify metadata on disk was reverted and is not marked deprecated
    let meta = RegistryHttpClient::get_metadata(&reg_url, "tx-fail-pkg", "1.0.0").unwrap();
    assert!(
        meta.deprecation.is_none(),
        "Metadata must be reverted on transaction rollback"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_09_corrupted_journal_prevents_undeprecation_and_fails_closed() {
    let (db_dir, reg_url, token, kp, running, _port) = setup_test_registry("fail_closed_undep");
    publish_dummy_package(&reg_url, &token, &kp, "tx-undep-pkg", "1.0.0");

    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Deprecated,
        ..Default::default()
    };
    RegistryHttpClient::deprecate(&reg_url, &token, "tx-undep-pkg", "1.0.0", &dep).unwrap();

    // Corrupt journal and any backup to ensure total failure and fail-closed transaction
    let journal_path = db_dir.join("federation_journal.json");
    fs::write(&journal_path, b"CORRUPTED_NON_JSON_DATA").unwrap();
    let bkp_path = db_dir.join("federation_journal.json.bkp");
    if bkp_path.exists() {
        fs::write(&bkp_path, b"CORRUPTED_NON_JSON_DATA").unwrap();
    }

    let res = RegistryHttpClient::undeprecate(&reg_url, &token, "tx-undep-pkg", "1.0.0");
    assert!(
        res.is_err(),
        "Undeprecation must fail closed when journal recording fails"
    );

    // Verify package is STILL deprecated on disk (rollback restored previous state)
    let meta = RegistryHttpClient::get_metadata(&reg_url, "tx-undep-pkg", "1.0.0").unwrap();
    assert!(meta.deprecation.is_some());

    running.store(false, Ordering::Relaxed);
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 4: SemVer-Aware Migration Diagnostics & Formatting
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_10_semver_migration_classification_patch_vs_minor_vs_major() {
    assert_eq!(
        classify_semver_migration("1.0.0", "1.0.1"),
        MigrationKind::Patch
    );
    assert_eq!(
        classify_semver_migration("1.0.0", "1.1.0"),
        MigrationKind::Minor
    );
    assert_eq!(
        classify_semver_migration("1.0.0", "2.0.0"),
        MigrationKind::Major
    );
    assert_eq!(
        classify_semver_migration("1.0.0", "other-package"),
        MigrationKind::Unknown
    );
}

#[test]
fn test_11_migration_diagnostic_formatting_and_dependency_chain() {
    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Superseded,
        message: "Migrate to modern async runtime".to_string(),
        replacement: Some("salivo-async-rt".to_string()),
        deprecated_since: Some("0.5.0".to_string()),
        removal_version: Some("1.0.0".to_string()),
    };
    let chain = vec![
        "my-app".to_string(),
        "framework-x".to_string(),
        "legacy-rt".to_string(),
    ];
    let diag = MigrationDiagnostic::new("legacy-rt", "0.5.2", &dep, &chain, false);

    assert_eq!(diag.severity, DeprecationSeverity::FutureIncompatible);
    assert_eq!(
        diag.dependency_chain,
        vec![
            "my-app".to_string(),
            "framework-x".to_string(),
            "legacy-rt".to_string()
        ]
    );

    let formatted = diag.to_string();
    assert!(formatted.contains("future-incompatible: package 'legacy-rt@0.5.2' is deprecated"));
    assert!(formatted.contains("dependency chain: my-app -> framework-x -> legacy-rt"));
    assert!(formatted.contains("replacement: 'salivo-async-rt'"));
    assert!(formatted.contains("planned removal: 1.0.0"));
}

#[test]
fn test_12_compiler_style_deprecation_warning_formatting() {
    let formatted = format_compiler_deprecation_warning(
        "function",
        "old_sync_read",
        Some("0.5.0"),
        Some("read_async"),
        Some("2.0.0"),
        Some("Use async I/O"),
    );
    assert!(formatted.contains("warning: function 'old_sync_read' is deprecated"));
    assert!(formatted.contains("since: 0.5.0"));
    assert!(formatted.contains("replacement: 'read_async'"));
    assert!(formatted.contains("'old_sync_read' is scheduled for removal in 2.0.0"));
}

#[test]
fn test_13_resolver_graph_deprecation_scanning() {
    let mut graph = DependencyGraph {
        root_name: "app".to_string(),
        nodes: HashMap::new(),
        build_order: vec!["dep_a".to_string(), "app".to_string()],
    };

    let root_node = ResolvedNode {
        name: "app".to_string(),
        version: "1.0.0".to_string(),
        manifest: Manifest {
            package: Some(PackageManifest {
                name: "app".to_string(),
                version: "1.0.0".to_string(),
                edition: None,
                authors: None,
                description: None,
                license: None,
                repository: None,
                keywords: None,
                categories: None,
                salivo_version: None,
                package_type: None,
                deprecation: None,
                api_stability: Some(ApiStability::Stable),
            }),
            ..Default::default()
        },
        path: PathBuf::from("."),
        dependencies: vec!["dep_a".to_string()],
        active_features: std::collections::HashSet::new(),
        is_dev_dependency: false,
    };
    graph.nodes.insert("app".to_string(), root_node);

    let dep_a_node = ResolvedNode {
        name: "dep_a".to_string(),
        version: "1.0.0".to_string(),
        manifest: Manifest {
            package: Some(PackageManifest {
                name: "dep_a".to_string(),
                version: "1.0.0".to_string(),
                edition: None,
                authors: None,
                description: None,
                license: None,
                repository: None,
                keywords: None,
                categories: None,
                salivo_version: None,
                package_type: None,
                deprecation: Some(PackageDeprecation {
                    is_deprecated: true,
                    reason: DeprecationReason::Deprecated,
                    message: "Use dep_b instead".to_string(),
                    replacement: Some("dep_b".to_string()),
                    deprecated_since: Some("1.0.0".to_string()),
                    removal_version: Some("2.0.0".to_string()),
                }),
                api_stability: Some(ApiStability::Deprecated),
            }),
            ..Default::default()
        },
        path: PathBuf::from("dep_a"),
        dependencies: Vec::new(),
        active_features: std::collections::HashSet::new(),
        is_dev_dependency: false,
    };
    graph.nodes.insert("dep_a".to_string(), dep_a_node);

    let diags = check_graph_deprecations(&graph, false);
    assert_eq!(diags.len(), 1);
    assert_eq!(diags[0].package_name, "dep_a");
    assert_eq!(
        diags[0].dependency_chain,
        vec!["app".to_string(), "dep_a".to_string()]
    );
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 5: Removal Version Boundary Enforcement
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_14_fresh_resolution_past_removal_version_is_error() {
    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Superseded,
        message: "Removed feature".to_string(),
        replacement: Some("new-pkg".to_string()),
        deprecated_since: Some("1.0.0".to_string()),
        removal_version: Some("2.0.0".to_string()),
    };
    let chain = vec!["app".to_string(), "old-pkg".to_string()];

    // Current version 2.0.0 is AT the removal version 2.0.0
    let diag = MigrationDiagnostic::new("old-pkg", "2.0.0", &dep, &chain, false);
    assert_eq!(diag.severity, DeprecationSeverity::Error);
    assert!(diag
        .to_string()
        .contains("error: package 'old-pkg@2.0.0' is deprecated"));
    assert!(diag
        .to_string()
        .contains("EXCEEDED declared removal version '2.0.0'"));
}

#[test]
fn test_15_fresh_resolution_before_removal_version_is_future_incompatible() {
    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Superseded,
        message: "Approaching removal".to_string(),
        replacement: Some("new-pkg".to_string()),
        deprecated_since: Some("1.0.0".to_string()),
        removal_version: Some("2.0.0".to_string()),
    };
    let chain = vec!["app".to_string(), "old-pkg".to_string()];

    // Current version 1.5.0 is BEFORE removal version 2.0.0
    let diag = MigrationDiagnostic::new("old-pkg", "1.5.0", &dep, &chain, false);
    assert_eq!(diag.severity, DeprecationSeverity::FutureIncompatible);
}

#[test]
fn test_16_locked_resolution_past_removal_version_is_warning_preserving_lockfile_reproducibility() {
    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Superseded,
        message: "Locked build".to_string(),
        replacement: Some("new-pkg".to_string()),
        deprecated_since: Some("1.0.0".to_string()),
        removal_version: Some("2.0.0".to_string()),
    };
    let chain = vec!["app".to_string(), "old-pkg".to_string()];

    // is_locked_resolution = true preserves reproducibility
    let diag = MigrationDiagnostic::new("old-pkg", "2.0.0", &dep, &chain, true);
    assert_eq!(diag.severity, DeprecationSeverity::Warning);
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 6: API Stability Levels & Transitions
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_17_api_stability_string_display_and_ordering() {
    assert_eq!(ApiStability::Experimental.to_string(), "experimental");
    assert_eq!(ApiStability::Stable.to_string(), "stable");
    assert_eq!(ApiStability::Deprecated.to_string(), "deprecated");
    assert_eq!(ApiStability::Internal.to_string(), "internal");
}

#[test]
fn test_18_stability_transition_stable_to_experimental_is_breaking() {
    let old_snap = ApiSnapshot {
        package_name: "test-lib".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Function {
            name: "compute".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec![],
            return_type: None,
        }],
    };
    let new_snap = ApiSnapshot {
        package_name: "test-lib".to_string(),
        version: "1.1.0".to_string(),
        stability: ApiStability::Experimental,
        items: vec![ApiItem::Function {
            name: "compute".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec![],
            return_type: None,
        }],
    };

    let diff = ApiDiff::diff(&old_snap, &new_snap);
    assert!(diff.compatibility.is_breaking());
}

#[test]
fn test_19_stability_transition_experimental_to_stable_is_non_breaking() {
    let old_snap = ApiSnapshot {
        package_name: "test-lib".to_string(),
        version: "0.9.0".to_string(),
        stability: ApiStability::Experimental,
        items: vec![ApiItem::Function {
            name: "compute".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec![],
            return_type: None,
        }],
    };
    let new_snap = ApiSnapshot {
        package_name: "test-lib".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Function {
            name: "compute".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec![],
            return_type: None,
        }],
    };

    let diff = ApiDiff::diff(&old_snap, &new_snap);
    assert_eq!(diff.compatibility, ApiCompatibility::Compatible);
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 7: Deterministic Public API Snapshots
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_20_api_snapshot_extracts_pub_items_and_ignores_private_items() {
    let source = r#"
        module my_math;

        pub func add(a: int, b: int) -> int {
            return a + b;
        }

        func internal_helper(x: int) -> int {
            return x;
        }

        pub struct Point {
            int x;
            int y;
        }

        struct SecretKey {
            int key;
        }

        pub enum Status {
            Active,
            Inactive
        }
    "#;

    let snapshot =
        ApiSnapshot::generate_from_source(source, "my-math", "1.0.0", ApiStability::Stable)
            .unwrap();
    assert_eq!(snapshot.items.len(), 3);

    let has_add = snapshot
        .items
        .iter()
        .any(|item| matches!(item, ApiItem::Function { name, .. } if name == "add"));
    let has_point = snapshot
        .items
        .iter()
        .any(|item| matches!(item, ApiItem::Struct { name, .. } if name == "Point"));
    let has_status = snapshot
        .items
        .iter()
        .any(|item| matches!(item, ApiItem::Enum { name, .. } if name == "Status"));

    assert!(has_add);
    assert!(has_point);
    assert!(has_status);

    let has_internal = snapshot
        .items
        .iter()
        .any(|item| item.name() == "internal_helper");
    let has_secret = snapshot.items.iter().any(|item| item.name() == "SecretKey");
    assert!(
        !has_internal,
        "Private functions must not appear in public API snapshot"
    );
    assert!(
        !has_secret,
        "Private structs must not appear in public API snapshot"
    );
}

#[test]
fn test_21_api_snapshot_is_canonically_sorted_and_deterministic() {
    let source = r#"
        module ordering_test;

        pub func zebra() {}
        pub func alpha() {}
        pub struct Beta {}
        pub enum Gamma {}
    "#;

    let snap1 =
        ApiSnapshot::generate_from_source(source, "ord", "1.0.0", ApiStability::Stable).unwrap();
    let snap2 =
        ApiSnapshot::generate_from_source(source, "ord", "1.0.0", ApiStability::Stable).unwrap();

    let json1 = serde_json::to_string_pretty(&snap1).unwrap();
    let json2 = serde_json::to_string_pretty(&snap2).unwrap();
    assert_eq!(
        json1, json2,
        "API snapshots must be bit-for-bit identical across runs"
    );

    // Items must be sorted canonically (Function, Struct, Enum)
    let names: Vec<&str> = snap1.items.iter().map(|i| i.name()).collect();
    assert_eq!(names, vec!["alpha", "zebra", "Beta", "Gamma"]);
}

#[test]
fn test_22_api_snapshot_disk_persistence_and_fail_closed_recovery() {
    let tmp = create_test_dir("snap_persistence");
    let file_path = tmp.join("api_snapshot.json");

    let snap = ApiSnapshot {
        package_name: "disk-pkg".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Constant {
            name: "MAX_SIZE".to_string(),
            ty: Some("u64".to_string()),
        }],
    };

    snap.save_to_file(&file_path).unwrap();
    assert!(file_path.exists());

    let loaded = ApiSnapshot::load_from_file(&file_path).unwrap();
    assert_eq!(loaded.package_name, "disk-pkg");
    assert_eq!(loaded.items.len(), 1);

    // Corrupt file -> must fail closed
    fs::write(&file_path, b"CORRUPTED").unwrap();
    let corrupt_res = ApiSnapshot::load_from_file(&file_path);
    assert!(
        corrupt_res.is_err(),
        "Corrupted snapshot load must fail closed"
    );
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 8: Semantic API Diffing & Breaking Change Classification
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_23_api_diff_added_items_are_non_breaking() {
    let old_snap = ApiSnapshot {
        package_name: "calc".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Function {
            name: "add".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec!["a: i32".to_string(), "b: i32".to_string()],
            return_type: Some("i32".to_string()),
        }],
    };
    let new_snap = ApiSnapshot {
        package_name: "calc".to_string(),
        version: "1.1.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![
            ApiItem::Function {
                name: "add".to_string(),
                is_async: false,
                type_params: vec![],
                params: vec!["a: i32".to_string(), "b: i32".to_string()],
                return_type: Some("i32".to_string()),
            },
            ApiItem::Function {
                name: "multiply".to_string(),
                is_async: false,
                type_params: vec![],
                params: vec!["a: i32".to_string(), "b: i32".to_string()],
                return_type: Some("i32".to_string()),
            },
        ],
    };

    let diff = ApiDiff::diff(&old_snap, &new_snap);
    assert_eq!(diff.compatibility, ApiCompatibility::Compatible);
    assert_eq!(diff.changes.len(), 1);
    assert_eq!(diff.changes[0].change_kind, ApiChangeKind::Added);
    assert!(!diff.changes[0].is_breaking);
}

#[test]
fn test_24_api_diff_removed_item_is_breaking() {
    let old_snap = ApiSnapshot {
        package_name: "calc".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![
            ApiItem::Function {
                name: "add".to_string(),
                is_async: false,
                type_params: vec![],
                params: vec![],
                return_type: None,
            },
            ApiItem::Function {
                name: "deprecated_sub".to_string(),
                is_async: false,
                type_params: vec![],
                params: vec![],
                return_type: None,
            },
        ],
    };
    let new_snap = ApiSnapshot {
        package_name: "calc".to_string(),
        version: "2.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Function {
            name: "add".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec![],
            return_type: None,
        }],
    };

    let diff = ApiDiff::diff(&old_snap, &new_snap);
    assert!(diff.compatibility.is_breaking());
    assert_eq!(diff.changes.len(), 1);
    assert_eq!(diff.changes[0].change_kind, ApiChangeKind::Removed);
    assert!(diff.changes[0].is_breaking);
}

#[test]
fn test_25_api_diff_function_signature_change_is_breaking() {
    let old_snap = ApiSnapshot {
        package_name: "crypto".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Function {
            name: "hash".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec!["data: string".to_string()],
            return_type: Some("string".to_string()),
        }],
    };
    let new_snap = ApiSnapshot {
        package_name: "crypto".to_string(),
        version: "1.1.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Function {
            name: "hash".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec!["data: bytes".to_string(), "salt: bytes".to_string()],
            return_type: Some("bytes".to_string()),
        }],
    };

    let diff = ApiDiff::diff(&old_snap, &new_snap);
    assert!(diff.compatibility.is_breaking());
}

#[test]
fn test_26_api_diff_enum_variant_removed_is_breaking() {
    let old_snap = ApiSnapshot {
        package_name: "enums".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Enum {
            name: "Status".to_string(),
            variants: vec![
                "Active".to_string(),
                "Pending".to_string(),
                "Cancelled".to_string(),
            ],
        }],
    };
    let new_snap = ApiSnapshot {
        package_name: "enums".to_string(),
        version: "2.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Enum {
            name: "Status".to_string(),
            variants: vec!["Active".to_string(), "Pending".to_string()],
        }],
    };

    let diff = ApiDiff::diff(&old_snap, &new_snap);
    assert!(diff.compatibility.is_breaking());
}

#[test]
fn test_27_api_diff_struct_field_modified_is_breaking() {
    let old_snap = ApiSnapshot {
        package_name: "types".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Struct {
            name: "Config".to_string(),
            type_params: vec![],
            fields: vec!["timeout: u32".to_string()],
            methods: vec![],
        }],
    };
    let new_snap = ApiSnapshot {
        package_name: "types".to_string(),
        version: "1.1.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Struct {
            name: "Config".to_string(),
            type_params: vec![],
            fields: vec!["timeout: u64".to_string()],
            methods: vec![],
        }],
    };

    let diff = ApiDiff::diff(&old_snap, &new_snap);
    assert!(diff.compatibility.is_breaking());
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 9: ABI Boundary Verification
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_28_abi_metadata_matching_is_compatible() {
    let abi1 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![AbiSymbol {
            name: "salivo_core_init".to_string(),
            mangled_symbol: "_salivo_core_init".to_string(),
            signature: "fn() -> ()".to_string(),
            calling_convention: "C".to_string(),
        }],
        type_layouts: vec![AbiTypeLayout {
            type_name: "Header".to_string(),
            size_bytes: 16,
            align_bytes: 8,
            field_offsets: vec![("magic".to_string(), 0), ("length".to_string(), 8)],
        }],
    };
    let abi2 = abi1.clone();

    let compat = AbiMetadata::verify_compatibility(&abi1, &abi2);
    assert_eq!(compat, AbiCompatibility::Compatible);
}

#[test]
fn test_29_abi_target_triple_mismatch_reports_unknown() {
    let abi1 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![],
        type_layouts: vec![],
    };
    let abi2 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "aarch64-unknown-linux-gnu".to_string(),
        exported_symbols: vec![],
        type_layouts: vec![],
    };

    let compat = AbiMetadata::verify_compatibility(&abi1, &abi2);
    assert!(matches!(compat, AbiCompatibility::Unknown { .. }));
}

#[test]
fn test_30_abi_symbol_removed_or_signature_changed_is_breaking() {
    let abi1 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![AbiSymbol {
            name: "compute_hash".to_string(),
            mangled_symbol: "_compute_hash".to_string(),
            signature: "fn(ptr, u64) -> u64".to_string(),
            calling_convention: "C".to_string(),
        }],
        type_layouts: vec![],
    };
    let abi2 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![AbiSymbol {
            name: "compute_hash".to_string(),
            mangled_symbol: "_compute_hash".to_string(),
            signature: "fn(ptr, u64, u32) -> u64".to_string(), // signature changed
            calling_convention: "C".to_string(),
        }],
        type_layouts: vec![],
    };

    let compat = AbiMetadata::verify_compatibility(&abi1, &abi2);
    assert!(compat.is_breaking());
}

#[test]
fn test_31_abi_struct_layout_or_field_offset_changed_is_breaking() {
    let abi1 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![],
        type_layouts: vec![AbiTypeLayout {
            type_name: "Packet".to_string(),
            size_bytes: 24,
            align_bytes: 8,
            field_offsets: vec![("id".to_string(), 0), ("payload_len".to_string(), 8)],
        }],
    };
    let abi2 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![],
        type_layouts: vec![AbiTypeLayout {
            type_name: "Packet".to_string(),
            size_bytes: 32, // size expanded
            align_bytes: 8,
            field_offsets: vec![("id".to_string(), 0), ("payload_len".to_string(), 16)], // offset shifted
        }],
    };

    let compat = AbiMetadata::verify_compatibility(&abi1, &abi2);
    assert!(compat.is_breaking());
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 10: LTS Readiness & Release Promotion Validation Gates
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_32_lts_readiness_rejects_unresolved_critical_deprecations() {
    let release = ReleaseRecord {
        release_id: "rel-lts-1".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Lts,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo.tar.gz".to_string(),
        artifact_sha256: "sha256:111".to_string(),
        manifest_sha256: "sha256:222".to_string(),
        provenance_sha256: "sha256:333".to_string(),
        publisher_key: "pubkey".to_string(),
        published_at_unix: 1700000000,
        source_commit_sha: "abcdef".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    let res = validate_lts_readiness(&release, None, None, None, true);
    assert!(
        res.is_err(),
        "LTS promotion must reject unresolved critical deprecations"
    );
}

#[test]
fn test_33_lts_readiness_rejects_breaking_public_api_changes() {
    let release = ReleaseRecord {
        release_id: "rel-lts-2".to_string(),
        version: "1.1.0".to_string(),
        channel: ReleaseChannel::Lts,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo.tar.gz".to_string(),
        artifact_sha256: "sha256:111".to_string(),
        manifest_sha256: "sha256:222".to_string(),
        provenance_sha256: "sha256:333".to_string(),
        publisher_key: "pubkey".to_string(),
        published_at_unix: 1700000000,
        source_commit_sha: "abcdef".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    let breaking_diff = ApiDiff {
        package_name: "salivo-std".to_string(),
        old_version: "1.0.0".to_string(),
        new_version: "1.1.0".to_string(),
        changes: vec![ApiChange {
            item_kind: "function".to_string(),
            item_name: "std_print".to_string(),
            change_kind: ApiChangeKind::Removed,
            is_breaking: true,
        }],
        compatibility: ApiCompatibility::Breaking {
            reasons: vec!["Removed function 'std_print'".to_string()],
        },
    };

    let res = validate_lts_readiness(&release, None, Some(&breaking_diff), None, false);
    assert!(
        res.is_err(),
        "LTS promotion must reject breaking API changes in minor releases"
    );
}

#[test]
fn test_34_lts_readiness_rejects_breaking_or_unknown_abi_compatibility() {
    let release = ReleaseRecord {
        release_id: "rel-lts-3".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Lts,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo.tar.gz".to_string(),
        artifact_sha256: "sha256:111".to_string(),
        manifest_sha256: "sha256:222".to_string(),
        provenance_sha256: "sha256:333".to_string(),
        publisher_key: "pubkey".to_string(),
        published_at_unix: 1700000000,
        source_commit_sha: "abcdef".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    let unknown_abi = AbiCompatibility::Unknown {
        reason: "Target triple mismatch".to_string(),
    };
    let res_unknown = validate_lts_readiness(&release, None, None, Some(&unknown_abi), false);
    assert!(
        res_unknown.is_err(),
        "LTS promotion must reject Unknown ABI status"
    );

    let breaking_abi = AbiCompatibility::Breaking {
        reasons: vec!["Symbol removed".to_string()],
    };
    let res_breaking = validate_lts_readiness(&release, None, None, Some(&breaking_abi), false);
    assert!(
        res_breaking.is_err(),
        "LTS promotion must reject Breaking ABI status"
    );
}

#[test]
fn test_35_lts_readiness_accepts_clean_compatible_release() {
    let release = ReleaseRecord {
        release_id: "rel-lts-4".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Lts,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo.tar.gz".to_string(),
        artifact_sha256: "sha256:111".to_string(),
        manifest_sha256: "sha256:222".to_string(),
        provenance_sha256: "sha256:333".to_string(),
        publisher_key: "pubkey".to_string(),
        published_at_unix: 1700000000,
        source_commit_sha: "abcdef".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    let compat_diff = ApiDiff {
        package_name: "salivo-std".to_string(),
        old_version: "1.0.0".to_string(),
        new_version: "1.0.0".to_string(),
        changes: vec![],
        compatibility: ApiCompatibility::Compatible,
    };
    let compat_abi = AbiCompatibility::Compatible;

    let res = validate_lts_readiness(&release, None, Some(&compat_diff), Some(&compat_abi), false);
    assert!(
        res.is_ok(),
        "LTS promotion must succeed on clean, verified compatibility"
    );
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 11: CLI Commands Integration & UX
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_36_api_snapshot_cmd_creates_snapshot_file() {
    let tmp = create_test_dir("cli_snapshot");
    let src_file = tmp.join("lib.sal");
    let out_file = tmp.join("api.json");

    fs::write(
        &src_file,
        "module cli_lib;\n\npub func compute(x: int) -> int { return x; }\n",
    )
    .unwrap();

    let snap = salivo_cli::spm_commands::api_snapshot_cmd(
        &src_file,
        Some(&out_file),
        Some("cli-pkg"),
        Some("1.0.0"),
        Some(ApiStability::Stable),
    )
    .unwrap();

    assert_eq!(snap.package_name, "cli-pkg");
    assert!(out_file.exists());
}

#[test]
fn test_37_api_diff_cmd_compares_snapshots_and_classifies_changes() {
    let tmp = create_test_dir("cli_diff");
    let f1 = tmp.join("v1.json");
    let f2 = tmp.join("v2.json");

    let s1 = ApiSnapshot {
        package_name: "cli-pkg".to_string(),
        version: "1.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Function {
            name: "fn_a".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec![],
            return_type: None,
        }],
    };
    let s2 = ApiSnapshot {
        package_name: "cli-pkg".to_string(),
        version: "2.0.0".to_string(),
        stability: ApiStability::Stable,
        items: vec![ApiItem::Function {
            name: "fn_b".to_string(),
            is_async: false,
            type_params: vec![],
            params: vec![],
            return_type: None,
        }],
    };

    s1.save_to_file(&f1).unwrap();
    s2.save_to_file(&f2).unwrap();

    let diff = salivo_cli::spm_commands::api_diff_cmd(&f1, &f2).unwrap();
    assert!(diff.compatibility.is_breaking());
    assert_eq!(diff.changes.len(), 2);
}

#[test]
fn test_38_abi_check_cmd_verifies_abi_files_on_disk() {
    let tmp = create_test_dir("cli_abi");
    let f1 = tmp.join("abi1.json");
    let f2 = tmp.join("abi2.json");

    let abi = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![AbiSymbol {
            name: "init".to_string(),
            mangled_symbol: "_init".to_string(),
            signature: "fn() -> ()".to_string(),
            calling_convention: "C".to_string(),
        }],
        type_layouts: vec![],
    };

    abi.save_to_file(&f1).unwrap();
    abi.save_to_file(&f2).unwrap();

    let compat = salivo_cli::spm_commands::abi_check_cmd(&f1, &f2).unwrap();
    assert_eq!(compat, AbiCompatibility::Compatible);
}

// ══════════════════════════════════════════════════════════════════════════
// SECTION 12: Search Index & Discovery with Deprecations
// ══════════════════════════════════════════════════════════════════════════

#[test]
fn test_39_search_index_reflects_deprecated_packages_without_exclusion() {
    let (_db_dir, reg_url, token, kp, running, _port) = setup_test_registry("search_dep_pkg");
    publish_dummy_package(&reg_url, &token, &kp, "searchable-legacy", "1.0.0");

    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Superseded,
        message: "Legacy package".to_string(),
        replacement: Some("searchable-modern".to_string()),
        ..Default::default()
    };
    RegistryHttpClient::deprecate(&reg_url, &token, "searchable-legacy", "1.0.0", &dep).unwrap();

    // Package MUST still be discoverable in search
    let results = RegistryHttpClient::search(&reg_url, "searchable-legacy").unwrap();
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "searchable-legacy");

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_40_corrupted_abi_file_fails_closed_without_silent_defaults() {
    let tmp = create_test_dir("corrupted_abi");
    let bad_abi_file = tmp.join("bad_abi.json");
    fs::write(&bad_abi_file, b"MALFORMED_ABI_JSON").unwrap();

    let res = AbiMetadata::load_from_file(&bad_abi_file);
    assert!(
        res.is_err(),
        "Loading corrupted ABI metadata must fail closed"
    );
}

#[test]
fn test_41_struct_methods_extracted_from_impl_blocks_into_api_snapshot() {
    let source = r#"
        module my_geom;

        pub struct Point {
            int x;
            int y;
        }

        impl Point {
            func distance(self, other: Point) -> int {
                return 0;
            }

            async func async_render(self) {
            }
        }
    "#;

    let snapshot =
        ApiSnapshot::generate_from_source(source, "my-geom", "1.0.0", ApiStability::Stable)
            .unwrap();
    let point_item = snapshot.items.iter().find(|i| i.name() == "Point").unwrap();
    if let ApiItem::Struct { methods, .. } = point_item {
        assert_eq!(methods.len(), 2);
        assert!(methods.iter().any(|m| m.contains("distance")));
        assert!(methods.iter().any(|m| m.contains("async_render")));
    } else {
        panic!("Expected Struct ApiItem");
    }
}

#[test]
fn test_42_enum_variant_payloads_differentiated_and_diff_breaking() {
    let source1 = r#"
        module my_res;

        pub enum Result {
            Ok(int),
            Err(int)
        }
    "#;
    let source2 = r#"
        module my_res;

        pub enum Result {
            Ok(string),
            Err(int)
        }
    "#;

    let snap1 = ApiSnapshot::generate_from_source(source1, "my-res", "1.0.0", ApiStability::Stable)
        .unwrap();
    let snap2 = ApiSnapshot::generate_from_source(source2, "my-res", "1.1.0", ApiStability::Stable)
        .unwrap();

    let diff = ApiDiff::diff(&snap1, &snap2);
    assert!(
        diff.compatibility.is_breaking(),
        "Modifying enum variant payload from int to string must be breaking"
    );
}

#[test]
fn test_43_abi_mangled_symbol_change_detected_as_breaking() {
    let abi1 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![AbiSymbol {
            name: "compute_hash".to_string(),
            mangled_symbol: "_ZN7compute4hashE".to_string(),
            signature: "fn(ptr, u64) -> u64".to_string(),
            calling_convention: "C".to_string(),
        }],
        type_layouts: vec![],
    };
    let abi2 = AbiMetadata {
        abi_version: "salivo.abi.v1".to_string(),
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        exported_symbols: vec![AbiSymbol {
            name: "compute_hash".to_string(),
            mangled_symbol: "_ZN7compute4hash_v2E".to_string(), // mangled name changed
            signature: "fn(ptr, u64) -> u64".to_string(),
            calling_convention: "C".to_string(),
        }],
        type_layouts: vec![],
    };

    let compat = AbiMetadata::verify_compatibility(&abi1, &abi2);
    assert!(
        compat.is_breaking(),
        "Changing mangled symbol name must be detected as breaking ABI"
    );
}

#[test]
fn test_44_lts_readiness_requires_evidence_when_previous_release_exists() {
    let release1 = ReleaseRecord {
        release_id: "rel-lts-1".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Lts,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo.tar.gz".to_string(),
        artifact_sha256: "sha256:111".to_string(),
        manifest_sha256: "sha256:222".to_string(),
        provenance_sha256: "sha256:333".to_string(),
        publisher_key: "pubkey".to_string(),
        published_at_unix: 1700000000,
        source_commit_sha: "abcdef".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };
    let release2 = ReleaseRecord {
        release_id: "rel-lts-2".to_string(),
        version: "1.1.0".to_string(),
        channel: ReleaseChannel::Lts,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo.tar.gz".to_string(),
        artifact_sha256: "sha256:444".to_string(),
        manifest_sha256: "sha256:555".to_string(),
        provenance_sha256: "sha256:666".to_string(),
        publisher_key: "pubkey".to_string(),
        published_at_unix: 1700001000,
        source_commit_sha: "abcdef2".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    // Calling validate_lts_readiness without diff or abi evidence when prev_release is provided MUST fail
    let res = validate_lts_readiness(&release2, Some(&release1), None, None, false);
    assert!(
        res.is_err(),
        "LTS validation must reject when evidence is missing against baseline release"
    );
}

#[test]
fn test_45_lts_promotion_flow_enforces_readiness_gate() {
    let mut ledger = salivo_cli::distribution::ReleaseLedger::new();

    let rel_stable = ReleaseRecord {
        release_id: "rel-stable-1".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo.tar.gz".to_string(),
        artifact_sha256: "sha256:111".to_string(),
        manifest_sha256: "sha256:222".to_string(),
        provenance_sha256: "sha256:333".to_string(),
        publisher_key: "pubkey".to_string(),
        published_at_unix: 1700000000,
        source_commit_sha: "abcdef".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };
    ledger.publish_release(rel_stable).unwrap();

    // Promoting to LTS channel invokes validate_lts_readiness
    let promoted = ledger.promote_metadata_only(
        "rel-stable-1",
        ReleaseChannel::Lts,
        Some(salivo_cli::distribution::LtsDesignation::new_2year_support(
            "2026-LTS", "1.0.0", 1700000000,
        )),
    );
    assert!(
        promoted.is_ok(),
        "Initial LTS promotion with no previous baseline must succeed"
    );
}

#[test]
fn test_46_ordinary_deprecation_severity_is_warning() {
    let dep = PackageDeprecation {
        is_deprecated: true,
        reason: DeprecationReason::Deprecated,
        message: "General deprecation notice".to_string(),
        replacement: None,
        deprecated_since: None,
        removal_version: None,
    };
    let chain = vec!["app".to_string(), "old-pkg".to_string()];

    let diag = MigrationDiagnostic::new("old-pkg", "1.0.0", &dep, &chain, false);
    assert_eq!(
        diag.severity,
        DeprecationSeverity::Warning,
        "Ordinary deprecation without scheduled removal version must have Warning severity"
    );
}

#[test]
fn test_47_spm_cli_commands_execute_end_to_end() {
    let tmp = create_test_dir("cli_e2e_test");
    let src = tmp.join("lib.sal");
    fs::write(
        &src,
        "module test_pkg;\n\npub func run_test() -> int { return 42; }\n",
    )
    .unwrap();

    let snap_out = tmp.join("api.json");
    let res = salivo_cli::spm_commands::api_snapshot_cmd(
        &src,
        Some(&snap_out),
        Some("test-pkg"),
        Some("1.0.0"),
        Some(ApiStability::Stable),
    );
    assert!(res.is_ok());
    assert!(snap_out.exists());

    let snap_out_v2 = tmp.join("api_v2.json");
    let res2 = salivo_cli::spm_commands::api_snapshot_cmd(
        &src,
        Some(&snap_out_v2),
        Some("test-pkg"),
        Some("1.0.1"),
        Some(ApiStability::Stable),
    );
    assert!(res2.is_ok());

    let diff = salivo_cli::spm_commands::api_diff_cmd(&snap_out, &snap_out_v2).unwrap();
    assert_eq!(diff.compatibility, ApiCompatibility::Identical);
    assert!(!diff.compatibility.is_breaking());
}
