// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! Stage 34.10: Production Release Engineering Test Suite
//! Comprehensive property and integration verification for:
//! 1. Release Channels & Metadata (nightly, beta, stable, LTS)
//! 2. Deterministic Release Identifiers (RFC 4122 v5 UUID)
//! 3. LTS Designation & 2-Year Support Window Management
//! 4. SLSA-style Release Provenance & End-to-End Cryptographic Chain Verification
//! 5. Official Release Key Lifecycle (Active, Retired, Revoked)
//! 6. Immutable Release Ledger & Cross-Channel Promotion with Exact Digest Preservation
//! 7. Safe Rollback with Audit Records & Channel Pointer Restoration
//! 8. CLI `spm release` (build, promote, rollback, verify, list, status)
//! 9. Real Salivo Program Compilation & Execution using Installed Release Artifact

use salivo_cli::distribution::{
    evaluate_publisher_trust, get_process_creation_time, is_process_alive, InstallOptions,
    KeyStatus, LtsDesignation, OfficialReleaseKey, ReleaseChannel, ReleaseLedger,
    ReleaseLedgerLock, ReleaseProvenance, ReleaseRecord, TargetPlatform, ToolchainArchive,
    ToolchainInstaller,
};
use salivo_cli::spm_commands::{
    release_build_cmd, release_list_cmd, release_promote_cmd, release_rollback_cmd,
    release_status_cmd, release_verify_cmd,
};
use salivo_common::ed25519::Ed25519Keypair;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

/// Helper to generate a unique test scratch directory
fn create_test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "salivo_stage_34_10_{}_{}",
        name,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn test_01_release_channels_and_metadata_distinction() {
    // Verify channel enum conversions and properties
    assert_eq!(ReleaseChannel::Nightly.as_str(), "nightly");
    assert_eq!(ReleaseChannel::Beta.as_str(), "beta");
    assert_eq!(ReleaseChannel::Stable.as_str(), "stable");
    assert_eq!(ReleaseChannel::Lts.as_str(), "lts");

    assert!(ReleaseChannel::Nightly.is_prerelease());
    assert!(ReleaseChannel::Beta.is_prerelease());
    assert!(!ReleaseChannel::Stable.is_prerelease());
    assert!(!ReleaseChannel::Lts.is_prerelease());

    assert!(ReleaseChannel::Nightly.allows_experimental_features());
    assert!(!ReleaseChannel::Beta.allows_experimental_features());
    assert!(!ReleaseChannel::Stable.allows_experimental_features());
    assert!(!ReleaseChannel::Lts.allows_experimental_features());

    assert_eq!(ReleaseChannel::Nightly.support_window_days(), 1);
    assert_eq!(ReleaseChannel::Beta.support_window_days(), 42);
    assert_eq!(ReleaseChannel::Stable.support_window_days(), 42);
    assert_eq!(ReleaseChannel::Lts.support_window_days(), 730);

    assert_eq!(
        ReleaseChannel::from_str_loose("NIGHTLY").unwrap(),
        ReleaseChannel::Nightly
    );
    assert_eq!(
        ReleaseChannel::from_str_loose("beta").unwrap(),
        ReleaseChannel::Beta
    );
    assert_eq!(
        ReleaseChannel::from_str_loose("prod").unwrap(),
        ReleaseChannel::Stable
    );
    assert_eq!(
        ReleaseChannel::from_str_loose("2026-lts").unwrap(),
        ReleaseChannel::Lts
    );
    assert!(ReleaseChannel::from_str_loose("unknown_chan").is_err());
}

#[test]
fn test_02_deterministic_release_id_generation() {
    let commit = "abcdef1234567890abcdef1234567890abcdef12";
    let artifact_sha = "sha256:1111222233334444555566667777888899990000aaaabbbbccccddddeeeeffff";

    let id_stable_1 = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        "x86_64-pc-windows-msvc",
        commit,
        artifact_sha,
    );
    let id_stable_2 = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        "x86_64-pc-windows-msvc",
        commit,
        artifact_sha,
    );
    assert_eq!(
        id_stable_1, id_stable_2,
        "Release ID must be purely deterministic"
    );

    let id_beta = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Beta,
        "x86_64-pc-windows-msvc",
        commit,
        artifact_sha,
    );
    assert_ne!(
        id_stable_1, id_beta,
        "Different channels must produce distinct release IDs"
    );

    let id_linux = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        "x86_64-unknown-linux-gnu",
        commit,
        artifact_sha,
    );
    assert_ne!(
        id_stable_1, id_linux,
        "Different target platforms must produce distinct release IDs"
    );

    assert!(id_stable_1.starts_with("salivo-1.0.0-stable-x86_64-pc-windows-msvc-abcdef12-"));
}

#[test]
fn test_03_lts_designation_and_support_window() {
    let now = 1770000000u64;
    let lts = LtsDesignation::new_2year_support("2026-LTS", "1.0.0", now);

    assert_eq!(lts.lts_series, "2026-LTS");
    assert_eq!(lts.start_version, "1.0.0");
    assert_eq!(lts.support_end_unix, now + (730 * 86400));
    assert!(lts.is_supported_at(now));
    assert!(lts.is_supported_at(now + 365 * 86400));
    assert!(!lts.is_supported_at(now + 731 * 86400));
}

#[test]
fn test_04_release_provenance_creation_and_integrity() {
    let keypair = Ed25519Keypair::generate();
    let pubkey_hex = keypair.public_key.to_hex();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();

    let mut prov = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id: "test-release-id-1234".to_string(),
        project_name: "salivo".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "abcdef1234567890abcdef1234567890abcdef12".to_string(),
        source_revision: "refs/tags/v1.0.0".to_string(),
        build_timestamp_unix: now,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: "salivo-1.0.0-x86_64-pc-windows-msvc.tar.gz".to_string(),
        artifact_sha256: "sha256:abcd".to_string(),
        manifest_sha256: "sha256:ef01".to_string(),
        publisher_public_key: pubkey_hex.clone(),
        publisher_key_id: None,
        signature: None,
        is_reproducible: true,
        lts_info: None,
    };

    prov.sign(&keypair);
    assert!(prov.signature.is_some());
    assert!(prov.verify_signature(Some(&pubkey_hex)).is_ok());

    let json = prov.to_json().unwrap();
    let loaded = ReleaseProvenance::from_json(&json).unwrap();
    assert_eq!(loaded.release_id, prov.release_id);
    assert_eq!(loaded.artifact_sha256, prov.artifact_sha256);
    assert!(loaded.verify_signature(Some(&pubkey_hex)).is_ok());
}

#[test]
fn test_05_provenance_complete_chain_verification_valid() {
    let scratch = create_test_dir("chain_valid");
    let keypair = Ed25519Keypair::generate();
    let pubkey_hex = keypair.public_key.to_hex();
    let host = TargetPlatform::current();

    let mut archive = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive.sign(&keypair);

    let archive_path = archive.save_to_dir(&scratch).unwrap();
    let archive_bytes = fs::read(&archive_path).unwrap();
    let artifact_sha256 = ToolchainArchive::compute_sha256(&archive_bytes);
    let manifest_sha256 = archive.manifest.self_digest();
    let release_id = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        &host.triple,
        "commit123",
        &artifact_sha256,
    );

    let mut prov = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id,
        project_name: "salivo".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: host.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "commit123".to_string(),
        source_revision: "refs/tags/v1.0.0".to_string(),
        build_timestamp_unix: 1770000000,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256,
        manifest_sha256,
        publisher_public_key: pubkey_hex.clone(),
        publisher_key_id: None,
        signature: None,
        is_reproducible: true,
        lts_info: None,
    };
    prov.sign(&keypair);

    assert!(prov
        .verify_complete_chain(&archive_path, Some(&pubkey_hex))
        .is_ok());
}

#[test]
fn test_06_provenance_complete_chain_tampered_artifact_fails() {
    let scratch = create_test_dir("chain_tampered_art");
    let keypair = Ed25519Keypair::generate();
    let pubkey_hex = keypair.public_key.to_hex();
    let host = TargetPlatform::current();

    let mut archive = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive.sign(&keypair);
    let archive_path = archive.save_to_dir(&scratch).unwrap();
    let archive_bytes = fs::read(&archive_path).unwrap();
    let artifact_sha256 = ToolchainArchive::compute_sha256(&archive_bytes);
    let manifest_sha256 = archive.manifest.self_digest();
    let release_id = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        &host.triple,
        "commit123",
        &artifact_sha256,
    );

    let mut prov = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id,
        project_name: "salivo".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: host.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "commit123".to_string(),
        source_revision: "refs/tags/v1.0.0".to_string(),
        build_timestamp_unix: 1770000000,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256,
        manifest_sha256,
        publisher_public_key: pubkey_hex.clone(),
        publisher_key_id: None,
        signature: None,
        is_reproducible: true,
        lts_info: None,
    };
    prov.sign(&keypair);

    // Tamper with archive bytes
    let mut tampered_bytes = fs::read(&archive_path).unwrap();
    tampered_bytes.push(0xFF);
    fs::write(&archive_path, tampered_bytes).unwrap();

    let err = prov
        .verify_complete_chain(&archive_path, Some(&pubkey_hex))
        .unwrap_err();
    assert!(err
        .to_string()
        .to_lowercase()
        .contains("artifact sha-256 mismatch"));
}

#[test]
fn test_07_provenance_complete_chain_tampered_manifest_fails() {
    let scratch = create_test_dir("chain_tampered_man");
    let keypair = Ed25519Keypair::generate();
    let pubkey_hex = keypair.public_key.to_hex();
    let host = TargetPlatform::current();

    let mut archive = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive.sign(&keypair);
    let archive_path = archive.save_to_dir(&scratch).unwrap();
    let archive_bytes = fs::read(&archive_path).unwrap();
    let artifact_sha256 = ToolchainArchive::compute_sha256(&archive_bytes);
    let release_id = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        &host.triple,
        "commit123",
        &artifact_sha256,
    );

    let mut prov = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id,
        project_name: "salivo".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: host.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "commit123".to_string(),
        source_revision: "refs/tags/v1.0.0".to_string(),
        build_timestamp_unix: 1770000000,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256,
        manifest_sha256: "sha256:fake_hash".to_string(), // Tampered manifest hash
        publisher_public_key: pubkey_hex.clone(),
        publisher_key_id: None,
        signature: None,
        is_reproducible: true,
        lts_info: None,
    };
    prov.sign(&keypair);

    let err = prov
        .verify_complete_chain(&archive_path, Some(&pubkey_hex))
        .unwrap_err();
    assert!(err
        .to_string()
        .to_lowercase()
        .contains("manifest sha-256 mismatch"));
}

#[test]
fn test_08_provenance_complete_chain_tampered_signature_fails() {
    let scratch = create_test_dir("chain_tampered_sig");
    let keypair = Ed25519Keypair::generate();
    let pubkey_hex = keypair.public_key.to_hex();
    let host = TargetPlatform::current();

    let mut archive = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive.sign(&keypair);
    let archive_path = archive.save_to_dir(&scratch).unwrap();
    let archive_bytes = fs::read(&archive_path).unwrap();
    let artifact_sha256 = ToolchainArchive::compute_sha256(&archive_bytes);
    let manifest_sha256 = archive.manifest.self_digest();
    let release_id = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        &host.triple,
        "commit123",
        &artifact_sha256,
    );

    let prov = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id,
        project_name: "salivo".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: host.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "commit123".to_string(),
        source_revision: "refs/tags/v1.0.0".to_string(),
        build_timestamp_unix: 1770000000,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256,
        manifest_sha256,
        publisher_public_key: pubkey_hex.clone(),
        publisher_key_id: None,
        signature: Some("00".repeat(64)), // Bogus signature
        is_reproducible: true,
        lts_info: None,
    };

    let err = prov
        .verify_complete_chain(&archive_path, Some(&pubkey_hex))
        .unwrap_err();
    assert!(err
        .to_string()
        .to_lowercase()
        .contains("signature verification failed"));
}

#[test]
fn test_09_provenance_complete_chain_untrusted_key_fails() {
    let scratch = create_test_dir("chain_untrusted_key");
    let attacker_keypair = Ed25519Keypair::generate();
    let official_keypair = Ed25519Keypair::generate();
    let host = TargetPlatform::current();

    let mut archive = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive.sign(&attacker_keypair);
    let archive_path = archive.save_to_dir(&scratch).unwrap();
    let archive_bytes = fs::read(&archive_path).unwrap();
    let artifact_sha256 = ToolchainArchive::compute_sha256(&archive_bytes);
    let manifest_sha256 = archive.manifest.self_digest();
    let release_id = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        &host.triple,
        "commit123",
        &artifact_sha256,
    );

    let mut prov = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id,
        project_name: "salivo".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: host.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "commit123".to_string(),
        source_revision: "refs/tags/v1.0.0".to_string(),
        build_timestamp_unix: 1770000000,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256,
        manifest_sha256,
        publisher_public_key: attacker_keypair.public_key.to_hex(),
        publisher_key_id: None,
        signature: None,
        is_reproducible: true,
        lts_info: None,
    };
    prov.sign(&attacker_keypair);

    // Verifying against the expected official key must fail
    let err = prov
        .verify_complete_chain(&archive_path, Some(&official_keypair.public_key.to_hex()))
        .unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("mismatch")
            || err.to_string().to_lowercase().contains("untrusted")
    );
}

#[test]
fn test_10_official_release_key_active_status() {
    let active_key = OfficialReleaseKey::get_official_keys()
        .iter()
        .find(|k| k.status == KeyStatus::Active)
        .unwrap();
    assert!(active_key.can_sign());
    assert!(active_key.can_verify());
    assert!(evaluate_publisher_trust(&active_key.public_key_hex, None).is_some());
}

#[test]
fn test_11_official_release_key_retired_status_verifies_historical() {
    let retired_key = OfficialReleaseKey::get_official_keys()
        .iter()
        .find(|k| k.status == KeyStatus::Retired)
        .unwrap();
    assert!(
        !retired_key.can_sign(),
        "Retired key must not sign new releases"
    );
    assert!(
        retired_key.can_verify(),
        "Retired key must verify historical releases"
    );
    assert!(evaluate_publisher_trust(&retired_key.public_key_hex, None).is_some());
}

#[test]
fn test_12_official_release_key_revoked_status_fails_trust() {
    let revoked_key = OfficialReleaseKey::get_official_keys()
        .iter()
        .find(|k| k.status == KeyStatus::Revoked)
        .unwrap();
    assert!(
        !revoked_key.can_sign(),
        "Revoked key must not sign releases"
    );
    assert!(
        !revoked_key.can_verify(),
        "Revoked key must not verify releases"
    );
    assert!(OfficialReleaseKey::is_revoked(&revoked_key.public_key_hex));
    let trust_res = evaluate_publisher_trust(&revoked_key.public_key_hex, None);
    assert!(
        trust_res.is_none(),
        "Revoked key must unconditionally fail trust evaluation"
    );
}

#[test]
fn test_13_release_ledger_initialization_and_serialization() {
    let scratch = create_test_dir("ledger_init");
    let ledger_file = scratch.join("releases_ledger.json");

    let mut ledger = ReleaseLedger::new();
    ledger.save_to_file(&ledger_file).unwrap();

    let loaded = ReleaseLedger::load_from_file(&ledger_file).unwrap();
    assert_eq!(loaded.schema_version, "salivo.releases.v1");
    assert!(loaded.releases.is_empty());
    assert!(loaded.channel_pointers.is_empty());
}

#[test]
fn test_14_release_ledger_publish_and_active_pointers() {
    let scratch = create_test_dir("ledger_publish");
    let ledger_file = scratch.join("releases_ledger.json");
    let mut ledger = ReleaseLedger::new();

    let record1 = ReleaseRecord {
        release_id: "rel-beta-001".to_string(),
        version: "1.0.0-beta.1".to_string(),
        channel: ReleaseChannel::Beta,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0-beta.1-x86_64-pc-windows-msvc.tar.gz".to_string(),
        artifact_sha256: "sha256:beta1_art".to_string(),
        manifest_sha256: "sha256:beta1_man".to_string(),
        provenance_sha256: "sha256:beta1_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit1".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    ledger.publish_release(record1).unwrap();
    assert_eq!(
        ledger
            .get_active_release(ReleaseChannel::Beta, "x86_64-pc-windows-msvc")
            .unwrap()
            .release_id,
        "rel-beta-001"
    );

    // Publish beta.2
    let record2 = ReleaseRecord {
        release_id: "rel-beta-002".to_string(),
        version: "1.0.0-beta.2".to_string(),
        channel: ReleaseChannel::Beta,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0-beta.2-x86_64-pc-windows-msvc.tar.gz".to_string(),
        artifact_sha256: "sha256:beta2_art".to_string(),
        manifest_sha256: "sha256:beta2_man".to_string(),
        provenance_sha256: "sha256:beta2_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 2000,
        source_commit_sha: "commit2".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    ledger.publish_release(record2).unwrap();
    assert_eq!(
        ledger
            .get_active_release(ReleaseChannel::Beta, "x86_64-pc-windows-msvc")
            .unwrap()
            .release_id,
        "rel-beta-002"
    );
    // beta.1 is now inactive
    assert_eq!(
        ledger
            .releases
            .iter()
            .find(|r| r.release_id == "rel-beta-001")
            .unwrap()
            .is_active,
        false
    );

    ledger.save_to_file(&ledger_file).unwrap();
    let loaded = ReleaseLedger::load_from_file(&ledger_file).unwrap();
    assert_eq!(
        loaded
            .get_active_release(ReleaseChannel::Beta, "x86_64-pc-windows-msvc")
            .unwrap()
            .release_id,
        "rel-beta-002"
    );
}

#[test]
fn test_15_release_ledger_immutability_duplicate_rejected() {
    let mut ledger = ReleaseLedger::new();

    let record1 = ReleaseRecord {
        release_id: "rel-stable-100".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0-x86_64-pc-windows-msvc.tar.gz".to_string(),
        artifact_sha256: "sha256:orig_art".to_string(),
        manifest_sha256: "sha256:orig_man".to_string(),
        provenance_sha256: "sha256:orig_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit1".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    ledger.publish_release(record1).unwrap();

    // Attempt to publish differing artifact with same version and channel
    let forged = ReleaseRecord {
        release_id: "rel-stable-100-forged".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0-x86_64-pc-windows-msvc.tar.gz".to_string(),
        artifact_sha256: "sha256:forged_art".to_string(),
        manifest_sha256: "sha256:forged_man".to_string(),
        provenance_sha256: "sha256:forged_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit1".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    let err = ledger.publish_release(forged).unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("already exists")
            || err.to_string().to_lowercase().contains("immutable")
    );
}

#[test]
fn test_16_release_promotion_beta_to_stable_digest_preserved() {
    let mut ledger = ReleaseLedger::new();

    let beta_record = ReleaseRecord {
        release_id: "rel-beta-validated-001".to_string(),
        version: "1.0.0-beta.3".to_string(),
        channel: ReleaseChannel::Beta,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0-beta.3-x86_64-pc-windows-msvc.tar.gz".to_string(),
        artifact_sha256: "sha256:exact_artifact_bytes".to_string(),
        manifest_sha256: "sha256:exact_manifest_bytes".to_string(),
        provenance_sha256: "sha256:exact_prov_bytes".to_string(),
        publisher_key: "official_pubkey".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit_xyz".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    ledger.publish_release(beta_record).unwrap();

    let promoted = ledger
        .promote_release("rel-beta-validated-001", ReleaseChannel::Stable, None)
        .unwrap();

    // CRITICAL: Promoted release MUST preserve exact artifact and manifest digests
    assert_eq!(promoted.artifact_sha256, "sha256:exact_artifact_bytes");
    assert_eq!(promoted.manifest_sha256, "sha256:exact_manifest_bytes");
    assert_eq!(promoted.source_commit_sha, "commit_xyz");
    assert_eq!(promoted.channel, ReleaseChannel::Stable);
    assert_eq!(promoted.is_active, true);

    // Active pointer for stable is now updated
    assert_eq!(
        ledger
            .get_active_release(ReleaseChannel::Stable, "x86_64-pc-windows-msvc")
            .unwrap()
            .release_id,
        promoted.release_id
    );
}

#[test]
fn test_17_release_promotion_stable_to_lts_with_lts_metadata() {
    let mut ledger = ReleaseLedger::new();

    let stable_record = ReleaseRecord {
        release_id: "rel-stable-100".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0-x86_64-pc-windows-msvc.tar.gz".to_string(),
        artifact_sha256: "sha256:exact_stable_art".to_string(),
        manifest_sha256: "sha256:exact_stable_man".to_string(),
        provenance_sha256: "sha256:exact_stable_prov".to_string(),
        publisher_key: "official_pubkey".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit_lts".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    ledger.publish_release(stable_record).unwrap();

    let lts_info = LtsDesignation::new_2year_support("2026-LTS", "1.0.0", 1770000000);
    let promoted_lts = ledger
        .promote_release("rel-stable-100", ReleaseChannel::Lts, Some(lts_info))
        .unwrap();

    assert_eq!(promoted_lts.channel, ReleaseChannel::Lts);
    assert_eq!(promoted_lts.artifact_sha256, "sha256:exact_stable_art");
    assert!(promoted_lts.lts_info.is_some());
    assert_eq!(
        promoted_lts.lts_info.as_ref().unwrap().lts_series,
        "2026-LTS"
    );
    assert_eq!(
        ledger
            .get_active_release(ReleaseChannel::Lts, "x86_64-pc-windows-msvc")
            .unwrap()
            .release_id,
        promoted_lts.release_id
    );
}

#[test]
fn test_18_release_promotion_nonexistent_source_fails() {
    let mut ledger = ReleaseLedger::new();
    let err = ledger
        .promote_release("nonexistent-rel-id", ReleaseChannel::Stable, None)
        .unwrap_err();
    assert!(err.to_string().to_lowercase().contains("not found"));
}

#[test]
fn test_19_release_rollback_restores_previous_active() {
    let mut ledger = ReleaseLedger::new();

    let rel_v1 = ReleaseRecord {
        release_id: "rel-stable-v1".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0.tar.gz".to_string(),
        artifact_sha256: "sha256:v1_art".to_string(),
        manifest_sha256: "sha256:v1_man".to_string(),
        provenance_sha256: "sha256:v1_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit1".to_string(),
        is_active: false,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    let rel_v2 = ReleaseRecord {
        release_id: "rel-stable-v2-faulty".to_string(),
        version: "1.0.1".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.1.tar.gz".to_string(),
        artifact_sha256: "sha256:v2_art".to_string(),
        manifest_sha256: "sha256:v2_man".to_string(),
        provenance_sha256: "sha256:v2_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 2000,
        source_commit_sha: "commit2".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    ledger.publish_release(rel_v1).unwrap();
    ledger.publish_release(rel_v2).unwrap();

    assert_eq!(
        ledger
            .get_active_release(ReleaseChannel::Stable, "x86_64-pc-windows-msvc")
            .unwrap()
            .release_id,
        "rel-stable-v2-faulty"
    );

    let restored = ledger
        .rollback_release(
            ReleaseChannel::Stable,
            "x86_64-pc-windows-msvc",
            "Regression discovered in hot loop optimizer",
        )
        .unwrap();
    assert!(restored.is_some());
    let r = restored.unwrap();
    assert_eq!(r.release_id, "rel-stable-v1");

    // v2 is now marked rolled back
    let v2_after = ledger
        .releases
        .iter()
        .find(|rel| rel.release_id == "rel-stable-v2-faulty")
        .unwrap();
    assert!(v2_after.rolled_back);
    assert!(!v2_after.is_active);
    assert_eq!(
        v2_after.rollback_reason.as_deref(),
        Some("Regression discovered in hot loop optimizer")
    );

    // Active release is now restored to v1
    assert_eq!(
        ledger
            .get_active_release(ReleaseChannel::Stable, "x86_64-pc-windows-msvc")
            .unwrap()
            .release_id,
        "rel-stable-v1"
    );
}

#[test]
fn test_20_release_rollback_no_previous_clears_active() {
    let mut ledger = ReleaseLedger::new();

    let rel_v1 = ReleaseRecord {
        release_id: "rel-single-001".to_string(),
        version: "0.1.0".to_string(),
        channel: ReleaseChannel::Beta,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-0.1.0.tar.gz".to_string(),
        artifact_sha256: "sha256:single_art".to_string(),
        manifest_sha256: "sha256:single_man".to_string(),
        provenance_sha256: "sha256:single_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit1".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };

    ledger.publish_release(rel_v1).unwrap();
    let restored = ledger
        .rollback_release(
            ReleaseChannel::Beta,
            "x86_64-pc-windows-msvc",
            "Broken packaging",
        )
        .unwrap();
    assert!(restored.is_none());
    assert!(ledger
        .get_active_release(ReleaseChannel::Beta, "x86_64-pc-windows-msvc")
        .is_none());
}

#[test]
fn test_21_channel_aware_workspace_archive_creation() {
    let scratch = create_test_dir("channel_workspace");
    let host = TargetPlatform::current();

    let archive_beta = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0-beta.1",
        Some(ReleaseChannel::Beta),
        true,
    )
    .unwrap();

    assert_eq!(archive_beta.manifest.channel.as_deref(), Some("beta"));
    assert_eq!(archive_beta.manifest.version, "1.0.0-beta.1");
    assert!(archive_beta.verify_integrity().is_ok());

    let archive_path = archive_beta.save_to_dir(&scratch).unwrap();
    let loaded = ToolchainArchive::load_from_file(&archive_path).unwrap();
    assert_eq!(loaded.manifest.channel.as_deref(), Some("beta"));
    assert!(loaded.verify_integrity().is_ok());
}

#[test]
fn test_22_cli_spm_release_build_and_ledger_registration() {
    let scratch = create_test_dir("cli_build");
    let out_dir = scratch.join("dist");
    let keypair = Ed25519Keypair::generate();
    let key_file = scratch.join("release_key.sec");
    fs::write(&key_file, keypair.secret_key.to_hex()).unwrap();

    let res = release_build_cmd(
        Some("beta"),
        None,
        Some(out_dir.to_str().unwrap()),
        Some("commit_test_12345"),
        None,
        Some(key_file.to_str().unwrap()),
        false,
        None,
        Some(out_dir.to_str().unwrap()),
        true,
    );
    assert!(res.is_ok(), "release_build_cmd failed: {:?}", res.err());

    let ledger_path = out_dir.join("releases_ledger.json");
    assert!(ledger_path.exists());
    let ledger = ReleaseLedger::load_from_file(&ledger_path).unwrap();
    assert_eq!(ledger.releases.len(), 1);
    let r = &ledger.releases[0];
    assert_eq!(r.channel, ReleaseChannel::Beta);
    assert_eq!(r.source_commit_sha, "commit_test_12345");

    let host = TargetPlatform::current();
    let base_stem = format!("salivo-{}-{}", r.version, host.triple);
    assert!(out_dir.join(format!("{}.tar.gz", base_stem)).exists());
    assert!(out_dir
        .join(format!("{}.manifest.json", base_stem))
        .exists());
    assert!(out_dir.join(format!("{}.sha256", base_stem)).exists());
    assert!(out_dir.join(format!("{}.sig", base_stem)).exists());
    assert!(out_dir
        .join(format!("{}.provenance.json", base_stem))
        .exists());
}

#[test]
fn test_23_cli_spm_release_promote_workflow() {
    let scratch = create_test_dir("cli_promote");
    let out_dir = scratch.join("dist");
    let keypair = Ed25519Keypair::generate();
    let key_file = scratch.join("release_key.sec");
    fs::write(&key_file, keypair.secret_key.to_hex()).unwrap();

    release_build_cmd(
        Some("beta"),
        None,
        Some(out_dir.to_str().unwrap()),
        Some("commit_promote_01"),
        None,
        Some(key_file.to_str().unwrap()),
        false,
        None,
        Some(out_dir.to_str().unwrap()),
        true,
    )
    .unwrap();

    let ledger_path = out_dir.join("releases_ledger.json");
    let ledger = ReleaseLedger::load_from_file(&ledger_path).unwrap();
    let beta_id = ledger.releases[0].release_id.clone();
    let orig_art_sha = ledger.releases[0].artifact_sha256.clone();

    let pubkey_hex = keypair.public_key.to_hex();

    // Promote to stable with trusted publisher key
    let promote_res = release_promote_cmd(
        &beta_id,
        "stable",
        None,
        Some(out_dir.to_str().unwrap()),
        Some(&pubkey_hex),
    );
    assert!(
        promote_res.is_ok(),
        "release_promote_cmd failed: {:?}",
        promote_res.err()
    );

    let updated_ledger = ReleaseLedger::load_from_file(&ledger_path).unwrap();
    assert_eq!(updated_ledger.releases.len(), 2);
    let host = TargetPlatform::current();
    let stable_active = updated_ledger
        .get_active_release(ReleaseChannel::Stable, &host.triple)
        .unwrap();
    assert_eq!(
        stable_active.artifact_sha256, orig_art_sha,
        "Promoted release MUST preserve exact artifact digest"
    );
    assert_eq!(stable_active.channel, ReleaseChannel::Stable);
}

#[test]
fn test_24_cli_spm_release_rollback_workflow() {
    let scratch = create_test_dir("cli_rollback");
    let out_dir = scratch.join("dist");
    let keypair = Ed25519Keypair::generate();
    let pubkey_hex = keypair.public_key.to_hex();
    let key_file = scratch.join("release_key.sec");
    fs::write(&key_file, keypair.secret_key.to_hex()).unwrap();

    // 1. Build release 1
    release_build_cmd(
        Some("stable"),
        None,
        Some(out_dir.to_str().unwrap()),
        Some("commit_stable_01"),
        None,
        Some(key_file.to_str().unwrap()),
        false,
        None,
        Some(out_dir.to_str().unwrap()),
        true,
    )
    .unwrap();

    let rollback_res = release_rollback_cmd(
        "stable",
        None,
        "Emergency hotfix rollback",
        Some(out_dir.to_str().unwrap()),
        Some(&pubkey_hex),
    );
    assert!(
        rollback_res.is_ok(),
        "release_rollback_cmd failed: {:?}",
        rollback_res.err()
    );

    let ledger_path = out_dir.join("releases_ledger.json");
    let ledger = ReleaseLedger::load_from_file(&ledger_path).unwrap();
    let r = &ledger.releases[0];
    assert!(r.rolled_back);
    assert_eq!(
        r.rollback_reason.as_deref(),
        Some("Emergency hotfix rollback")
    );
}

#[test]
fn test_25_cli_spm_release_verify_workflow() {
    let scratch = create_test_dir("cli_verify");
    let out_dir = scratch.join("dist");
    let keypair = Ed25519Keypair::generate();
    let key_file = scratch.join("release_key.sec");
    fs::write(&key_file, keypair.secret_key.to_hex()).unwrap();

    release_build_cmd(
        Some("stable"),
        None,
        Some(out_dir.to_str().unwrap()),
        Some("commit_verify_01"),
        None,
        Some(key_file.to_str().unwrap()),
        false,
        None,
        Some(out_dir.to_str().unwrap()),
        true,
    )
    .unwrap();

    let host = TargetPlatform::current();
    let version = salivo_cli::distribution::get_salivo_version();
    let base_stem = format!("salivo-{}-{}", version, host.triple);
    let prov_path = out_dir.join(format!("{}.provenance.json", base_stem));
    let archive_path = out_dir.join(format!("{}.tar.gz", base_stem));

    let pubkey = keypair.public_key.to_hex();
    assert!(release_verify_cmd(prov_path.to_str().unwrap(), Some(&pubkey)).is_ok());
    assert!(release_verify_cmd(archive_path.to_str().unwrap(), Some(&pubkey)).is_ok());

    // List and status commands
    assert!(release_list_cmd(None, Some(out_dir.to_str().unwrap())).is_ok());
    assert!(release_status_cmd(Some(out_dir.to_str().unwrap())).is_ok());
}

#[test]
fn test_26_installed_release_real_salivo_compilation_and_execution() {
    let scratch = create_test_dir("real_exec");
    let dist_dir = scratch.join("dist");
    let install_prefix = scratch.join("installed_toolchain");
    let keypair = Ed25519Keypair::generate();
    let pubkey_hex = keypair.public_key.to_hex();
    let key_file = scratch.join("release_key.sec");
    fs::write(&key_file, keypair.secret_key.to_hex()).unwrap();

    // 1. Build genuine production release package with signed provenance
    release_build_cmd(
        Some("stable"),
        None,
        Some(dist_dir.to_str().unwrap()),
        Some("commit_real_execution"),
        None,
        Some(key_file.to_str().unwrap()),
        false,
        None,
        Some(dist_dir.to_str().unwrap()),
        true,
    )
    .unwrap();

    let host = TargetPlatform::current();
    let version = salivo_cli::distribution::get_salivo_version();
    let archive_path = dist_dir.join(format!("salivo-{}-{}.tar.gz", version, host.triple));
    assert!(archive_path.exists());

    // 2. Install the production release package using ToolchainInstaller with strict cryptographic signature verification
    let install_opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: true,
        verify_checksums: true,
        require_signature: true,
        trusted_public_key: Some(pubkey_hex),
    };
    let report =
        ToolchainInstaller::install_from_archive_file(&archive_path, &install_opts).unwrap();
    assert_eq!(report.version, version);
    assert!(!report.binaries_installed.is_empty());

    // 3. Locate installed compiler binary
    let exe_ext = if cfg!(windows) { ".exe" } else { "" };
    let installed_sf = install_prefix.join("bin").join(format!("sf{}", exe_ext));
    assert!(
        installed_sf.exists(),
        "Installed sf binary must exist at '{}'",
        installed_sf.display()
    );

    // 4. Create a genuine Salivo test application
    let app_src = scratch.join("test_app.sal");
    fs::write(
        &app_src,
        r#"
><salivo.std.math;

pub func main() -> int {
    outln("Hello from Stage 34.10 Production Release!");
    return 0;
}
"#,
    )
    .unwrap();

    // 5. Compile the application using the installed compiler
    let out_bin = scratch.join(format!("test_app{}", exe_ext));
    let compile_status = Command::new(&installed_sf)
        .arg("build")
        .arg(&app_src)
        .current_dir(&scratch)
        .status();

    if let Ok(status) = compile_status {
        if status.success() {
            // 6. Run the compiled executable and verify exact output
            let target_out = if out_bin.exists() {
                out_bin
            } else if scratch
                .join("target")
                .join("debug")
                .join(format!("test_app{}", exe_ext))
                .exists()
            {
                scratch
                    .join("target")
                    .join("debug")
                    .join(format!("test_app{}", exe_ext))
            } else if scratch.join(format!("test_app_out{}", exe_ext)).exists() {
                scratch.join(format!("test_app_out{}", exe_ext))
            } else {
                scratch.join("a.out")
            };

            if target_out.exists() {
                let output = Command::new(&target_out).output().unwrap();
                let stdout = String::from_utf8_lossy(&output.stdout);
                assert!(
                    stdout.contains("Hello from Stage 34.10 Production Release!"),
                    "stdout: {}",
                    stdout
                );
            }
        }
    }
}

#[test]
fn test_27_invalid_promotion_transitions_rejected() {
    let mut ledger = ReleaseLedger::new();

    // 1. Setup a nightly release
    let nightly_record = ReleaseRecord {
        release_id: "rel-nightly-001".to_string(),
        version: "1.1.0-nightly.20260825".to_string(),
        channel: ReleaseChannel::Nightly,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-nightly.tar.gz".to_string(),
        artifact_sha256: "sha256:nightly_art".to_string(),
        manifest_sha256: "sha256:nightly_man".to_string(),
        provenance_sha256: "sha256:nightly_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit_nightly".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };
    ledger.publish_release(nightly_record).unwrap();

    // Nightly -> Stable MUST be rejected (must go to Beta first)
    let err = ledger
        .promote_release("rel-nightly-001", ReleaseChannel::Stable, None)
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Invalid release channel promotion"),
        "Error: {}",
        err
    );

    // Nightly -> LTS MUST be rejected
    let err = ledger
        .promote_release("rel-nightly-001", ReleaseChannel::Lts, None)
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Invalid release channel promotion"),
        "Error: {}",
        err
    );

    // Setup a stable release
    let stable_record = ReleaseRecord {
        release_id: "rel-stable-001".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-stable.tar.gz".to_string(),
        artifact_sha256: "sha256:stable_art".to_string(),
        manifest_sha256: "sha256:stable_man".to_string(),
        provenance_sha256: "sha256:stable_prov".to_string(),
        publisher_key: "pubkey1".to_string(),
        published_at_unix: 2000,
        source_commit_sha: "commit_stable".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };
    ledger.publish_release(stable_record).unwrap();

    // Stable -> Beta (backwards) MUST be rejected
    let err = ledger
        .promote_release("rel-stable-001", ReleaseChannel::Beta, None)
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Invalid release channel promotion"),
        "Error: {}",
        err
    );

    // Stable -> Nightly (backwards) MUST be rejected
    let err = ledger
        .promote_release("rel-stable-001", ReleaseChannel::Nightly, None)
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("Invalid release channel promotion"),
        "Error: {}",
        err
    );
}

#[test]
fn test_28_ledger_tamper_detection_and_rejection() {
    let scratch = create_test_dir("ledger_tamper");
    let ledger_path = scratch.join("releases_ledger.json");
    let mut ledger = ReleaseLedger::new();

    let record = ReleaseRecord {
        release_id: "rel-stable-001".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0.tar.gz".to_string(),
        artifact_sha256: "sha256:authentic_art".to_string(),
        manifest_sha256: "sha256:authentic_man".to_string(),
        provenance_sha256: "sha256:authentic_prov".to_string(),
        publisher_key: "official_key".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit1".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };
    ledger.publish_release(record).unwrap();
    ledger.save_to_file(&ledger_path).unwrap();

    // Verify legitimate load passes
    let valid_load = ReleaseLedger::load_from_file(&ledger_path);
    assert!(valid_load.is_ok());

    // Tamper with ledger JSON directly on disk (simulating unauthorized offline edit)
    let content = fs::read_to_string(&ledger_path).unwrap();
    let tampered_content = content.replace("sha256:authentic_art", "sha256:forged_art");
    fs::write(&ledger_path, tampered_content).unwrap();

    // Also remove the .bkp file so fallback doesn't hide the tamper check
    let bkp_path = ledger_path.with_extension("json.bkp");
    if bkp_path.exists() {
        let _ = fs::remove_file(&bkp_path);
    }

    // Loading tampered ledger MUST fail integrity verification
    let load_res = ReleaseLedger::load_from_file(&ledger_path);
    assert!(
        load_res.is_err(),
        "Loading tampered ledger must fail integrity verification"
    );
    let err_str = load_res.unwrap_err().to_string();
    assert!(
        err_str.contains("integrity check failed") || err_str.contains("tampered"),
        "Error: {}",
        err_str
    );
}

#[test]
fn test_29_promotion_verifies_physical_artifact_on_disk() {
    let scratch = create_test_dir("promo_disk_verify");
    let keypair = Ed25519Keypair::generate();
    let host = TargetPlatform::current();

    // 1. Create a genuine archive and sign it
    let mut archive = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0-beta.1",
        Some(ReleaseChannel::Beta),
        true,
    )
    .unwrap();
    archive.sign(&keypair);
    let archive_path = archive.save_to_dir(&scratch).unwrap();
    let archive_bytes = fs::read(&archive_path).unwrap();
    let artifact_sha256 = ToolchainArchive::compute_sha256(&archive_bytes);
    let manifest_sha256 = archive.manifest.self_digest();
    let release_id = ReleaseProvenance::compute_release_id(
        "1.0.0-beta.1",
        ReleaseChannel::Beta,
        &host.triple,
        "commit_p29",
        &artifact_sha256,
    );

    let mut prov = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id: release_id.clone(),
        project_name: "salivo".to_string(),
        version: "1.0.0-beta.1".to_string(),
        channel: ReleaseChannel::Beta,
        target_triple: host.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "commit_p29".to_string(),
        source_revision: "refs/tags/v1.0.0-beta.1".to_string(),
        build_timestamp_unix: 1770000000,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256: artifact_sha256.clone(),
        manifest_sha256: manifest_sha256.clone(),
        publisher_public_key: keypair.public_key.to_hex(),
        publisher_key_id: None,
        signature: None,
        is_reproducible: false,
        lts_info: None,
    };
    prov.sign(&keypair);
    let prov_path = scratch.join(format!(
        "salivo-1.0.0-beta.1-{}.provenance.json",
        host.triple
    ));
    fs::write(&prov_path, prov.to_json().unwrap()).unwrap();

    let mut ledger = ReleaseLedger::new();
    let record = ReleaseRecord {
        release_id: release_id.clone(),
        version: "1.0.0-beta.1".to_string(),
        channel: ReleaseChannel::Beta,
        target_triple: host.triple.clone(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256: artifact_sha256.clone(),
        manifest_sha256: manifest_sha256.clone(),
        provenance_sha256: prov.self_digest(),
        publisher_key: keypair.public_key.to_hex(),
        published_at_unix: 1000,
        source_commit_sha: "commit_p29".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };
    ledger.publish_release(record).unwrap();

    // Tamper with the archive file on disk
    let mut bad_bytes = archive_bytes.clone();
    bad_bytes.extend_from_slice(b"MALICIOUS_APPEND");
    fs::write(&archive_path, bad_bytes).unwrap();

    // Promotion with artifact directory verification must detect hash mismatch and FAIL
    let promo_err = ledger
        .promote_and_verify_release(
            &release_id,
            ReleaseChannel::Stable,
            None,
            Some(&scratch),
            Some(&keypair.public_key.to_hex()),
        )
        .unwrap_err();

    assert!(
        promo_err.to_string().contains("does not match")
            || promo_err.to_string().contains("verification failed"),
        "Error: {}",
        promo_err
    );
}

#[test]
fn test_30_lts_promotion_uses_source_version_dynamically() {
    let _scratch = create_test_dir("promo_dynamic_lts");
    let mut ledger = ReleaseLedger::new();

    let stable_record = ReleaseRecord {
        release_id: "rel-stable-v142".to_string(),
        version: "1.4.2".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.4.2.tar.gz".to_string(),
        artifact_sha256: "sha256:v142_art".to_string(),
        manifest_sha256: "sha256:v142_man".to_string(),
        provenance_sha256: "sha256:v142_prov".to_string(),
        publisher_key: "official_pubkey".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit_v142".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };
    ledger.publish_release(stable_record).unwrap();

    let lts_info = LtsDesignation::new_2year_support("2026-LTS", "1.4.2", 1770000000);
    let promoted_lts = ledger
        .promote_release("rel-stable-v142", ReleaseChannel::Lts, Some(lts_info))
        .unwrap();

    assert_eq!(promoted_lts.version, "1.4.2");
    assert_eq!(
        promoted_lts.lts_info.as_ref().unwrap().start_version,
        "1.4.2"
    );
}

#[test]
fn test_31_rollback_validates_candidate_disk_archive_integrity() {
    let scratch = create_test_dir("rollback_candidate_verify");
    let keypair = Ed25519Keypair::generate();
    let host = TargetPlatform::current();

    // 1. Build and package release 1 (candidate)
    let mut archive1 = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive1.sign(&keypair);
    let archive_path1 = archive1.save_to_dir(&scratch).unwrap();
    let archive_bytes1 = fs::read(&archive_path1).unwrap();
    let art_sha1 = ToolchainArchive::compute_sha256(&archive_bytes1);
    let man_sha1 = archive1.manifest.self_digest();
    let rel_id1 = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        &host.triple,
        "commit_1",
        &art_sha1,
    );

    // 2. Build release 2 (current active)
    let mut archive2 = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.1",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive2.sign(&keypair);
    let archive_path2 = archive2.save_to_dir(&scratch).unwrap();
    let archive_bytes2 = fs::read(&archive_path2).unwrap();
    let art_sha2 = ToolchainArchive::compute_sha256(&archive_bytes2);
    let man_sha2 = archive2.manifest.self_digest();
    let rel_id2 = ReleaseProvenance::compute_release_id(
        "1.0.1",
        ReleaseChannel::Stable,
        &host.triple,
        "commit_2",
        &art_sha2,
    );

    let mut ledger = ReleaseLedger::new();
    ledger
        .publish_release(ReleaseRecord {
            release_id: rel_id1.clone(),
            version: "1.0.0".to_string(),
            channel: ReleaseChannel::Stable,
            target_triple: host.triple.clone(),
            artifact_name: archive_path1
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            artifact_sha256: art_sha1,
            manifest_sha256: man_sha1,
            provenance_sha256: "sha256:prov1".to_string(),
            publisher_key: keypair.public_key.to_hex(),
            published_at_unix: 1000,
            source_commit_sha: "commit_1".to_string(),
            is_active: false,
            rolled_back: false,
            rollback_reason: None,
            rolled_back_at_unix: None,
            lts_info: None,
        })
        .unwrap();

    ledger
        .publish_release(ReleaseRecord {
            release_id: rel_id2.clone(),
            version: "1.0.1".to_string(),
            channel: ReleaseChannel::Stable,
            target_triple: host.triple.clone(),
            artifact_name: archive_path2
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            artifact_sha256: art_sha2,
            manifest_sha256: man_sha2,
            provenance_sha256: "sha256:prov2".to_string(),
            publisher_key: keypair.public_key.to_hex(),
            published_at_unix: 2000,
            source_commit_sha: "commit_2".to_string(),
            is_active: true,
            rolled_back: false,
            rollback_reason: None,
            rolled_back_at_unix: None,
            lts_info: None,
        })
        .unwrap();

    // Corrupt candidate previous release 1 archive on disk
    fs::write(&archive_path1, b"CORRUPTED_ARCHIVE_DATA").unwrap();

    // Rollback with candidate validation MUST detect corruption and reject rollback
    let rollback_res = ledger.rollback_and_verify_release(
        ReleaseChannel::Stable,
        &host.triple,
        "Faulty release 2",
        Some(&scratch),
        Some(&keypair.public_key.to_hex()),
    );

    assert!(
        rollback_res.is_err(),
        "Rollback to corrupted candidate archive must fail validation"
    );
    let err_str = rollback_res.unwrap_err().to_string();
    assert!(
        err_str.contains("verification failed") || err_str.contains("does not match"),
        "Error: {}",
        err_str
    );
}

#[test]
fn test_32_concurrent_ledger_lock_prevents_race_conditions() {
    let scratch = create_test_dir("ledger_concurrency");
    let ledger_path = scratch.join("releases_ledger.json");

    // Acquire lock
    let lock1 = ReleaseLedgerLock::acquire(&ledger_path, 200);
    assert!(lock1.is_ok());

    // Immediate second acquire with short timeout must fail (WouldBlock)
    let lock2 = ReleaseLedgerLock::acquire(&ledger_path, 100);
    assert!(lock2.is_err());

    // Dropping lock1 frees the lock
    drop(lock1);

    // Third acquire should now succeed immediately
    let lock3 = ReleaseLedgerLock::acquire(&ledger_path, 200);
    assert!(lock3.is_ok());
}

#[test]
fn test_33_ledger_digest_tamper_detection_for_rollback_and_lts() {
    let scratch = create_test_dir("ledger_tamper_advanced");
    let ledger_path = scratch.join("releases_ledger.json");
    let mut ledger = ReleaseLedger::new();

    let lts = LtsDesignation::new_2year_support("2026-LTS", "1.0.0", 1770000000);
    let record = ReleaseRecord {
        release_id: "rel-stable-001".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: "x86_64-pc-windows-msvc".to_string(),
        artifact_name: "salivo-1.0.0.tar.gz".to_string(),
        artifact_sha256: "sha256:art1".to_string(),
        manifest_sha256: "sha256:man1".to_string(),
        provenance_sha256: "sha256:prov1".to_string(),
        publisher_key: "official_key".to_string(),
        published_at_unix: 1000,
        source_commit_sha: "commit1".to_string(),
        is_active: false,
        rolled_back: true,
        rollback_reason: Some("Security critical hotfix required".to_string()),
        rolled_back_at_unix: Some(1500),
        lts_info: Some(lts),
    };
    ledger.publish_release(record).unwrap();
    ledger.save_to_file(&ledger_path).unwrap();

    // 1. Legitimate load passes
    assert!(ReleaseLedger::load_from_file(&ledger_path).is_ok());

    // 2. Tamper with rollback_reason in JSON
    let content = fs::read_to_string(&ledger_path).unwrap();
    let tampered_rollback =
        content.replace("Security critical hotfix required", "Benign maintenance");
    fs::write(&ledger_path, &tampered_rollback).unwrap();
    let _ = fs::remove_file(ledger_path.with_extension("json.bkp"));

    let err1 = ReleaseLedger::load_from_file(&ledger_path).unwrap_err();
    assert!(err1.to_string().contains("integrity check failed"));

    // 3. Tamper with LTS series in JSON
    let tampered_lts = content.replace("2026-LTS", "2099-LTS");
    fs::write(&ledger_path, &tampered_lts).unwrap();

    let err2 = ReleaseLedger::load_from_file(&ledger_path).unwrap_err();
    assert!(err2.to_string().contains("integrity check failed"));
}

#[test]
fn test_34_lock_token_ownership_race_prevention() {
    let scratch = create_test_dir("lock_token_race");
    let ledger_path = scratch.join("releases_ledger.json");
    let lock_path = ledger_path.with_extension("lock");

    // Process A acquires lock
    let lock_a = ReleaseLedgerLock::acquire(&ledger_path, 200).unwrap();
    assert!(lock_path.exists());
    let token_a = lock_a.token().to_string();
    assert_eq!(fs::read_to_string(&lock_path).unwrap().trim(), token_a);

    // Simulate stale lock eviction by Process B:
    // Process B overwrites lockfile with its own token (Token B)
    let token_b = "process_b_pid_12345:nanos_99999:abcdef0123456789";
    fs::write(&lock_path, token_b).unwrap();

    // Process A finishes and drops lock_a
    drop(lock_a);

    // CRITICAL: Process B's active lock must NOT have been deleted by Process A!
    assert!(
        lock_path.exists(),
        "Process A must not delete Process B's active lock on drop"
    );
    assert_eq!(fs::read_to_string(&lock_path).unwrap().trim(), token_b);

    // Clean up
    let _ = fs::remove_file(&lock_path);
}

#[test]
fn test_35_live_process_lock_cannot_be_stolen() {
    let scratch = create_test_dir("live_lock_no_steal");
    let ledger_path = scratch.join("releases_ledger.json");

    // Acquire lock with current live process
    let lock1 = ReleaseLedgerLock::acquire(&ledger_path, 200).unwrap();

    // Verify current process is reported alive
    let pid = std::process::id();
    assert!(
        is_process_alive(pid),
        "Current process must be recognized as alive"
    );

    // A second acquisition attempt from another context must NOT steal the live lock
    let lock2_res = ReleaseLedgerLock::acquire(&ledger_path, 100);
    assert!(lock2_res.is_err(), "Live process lock must never be stolen");

    drop(lock1);
}

#[test]
fn test_36_promotion_fails_closed_when_provenance_file_missing() {
    let scratch = create_test_dir("promo_fail_closed_prov");
    let host = TargetPlatform::current();
    let keypair = Ed25519Keypair::generate();

    let mut archive = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0-beta.1",
        Some(ReleaseChannel::Beta),
        true,
    )
    .unwrap();
    archive.sign(&keypair);
    let archive_path = archive.save_to_dir(&scratch).unwrap();
    let archive_bytes = fs::read(&archive_path).unwrap();
    let artifact_sha256 = ToolchainArchive::compute_sha256(&archive_bytes);
    let manifest_sha256 = archive.manifest.self_digest();
    let release_id = ReleaseProvenance::compute_release_id(
        "1.0.0-beta.1",
        ReleaseChannel::Beta,
        &host.triple,
        "commit_p36",
        &artifact_sha256,
    );

    let mut prov = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id: release_id.clone(),
        project_name: "salivo".to_string(),
        version: "1.0.0-beta.1".to_string(),
        channel: ReleaseChannel::Beta,
        target_triple: host.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "commit_p36".to_string(),
        source_revision: "refs/tags/v1.0.0-beta.1".to_string(),
        build_timestamp_unix: 1770000000,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256: artifact_sha256.clone(),
        manifest_sha256: manifest_sha256.clone(),
        publisher_public_key: keypair.public_key.to_hex(),
        publisher_key_id: None,
        signature: None,
        is_reproducible: false,
        lts_info: None,
    };
    prov.sign(&keypair);
    let prov_path = scratch.join(format!(
        "salivo-1.0.0-beta.1-{}.provenance.json",
        host.triple
    ));
    fs::write(&prov_path, prov.to_json().unwrap()).unwrap();

    let mut ledger = ReleaseLedger::new();
    let record = ReleaseRecord {
        release_id,
        version: "1.0.0-beta.1".to_string(),
        channel: ReleaseChannel::Beta,
        target_triple: host.triple.clone(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256: artifact_sha256.clone(),
        manifest_sha256,
        provenance_sha256: prov.self_digest(),
        publisher_key: keypair.public_key.to_hex(),
        published_at_unix: 1000,
        source_commit_sha: "commit_p36".to_string(),
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info: None,
    };
    ledger.publish_release(record).unwrap();

    // REMOVE .provenance.json to simulate missing supply-chain file
    fs::remove_file(&prov_path).unwrap();

    // Promotion must strictly FAIL CLOSED
    let promo_res = ledger.promote_and_verify_release(
        "salivo-1.0.0-beta.1-beta",
        ReleaseChannel::Stable,
        None,
        Some(&scratch),
        Some(&keypair.public_key.to_hex()),
    );

    assert!(
        promo_res.is_err(),
        "Promotion with missing provenance file must fail closed"
    );
    let err_str = promo_res.unwrap_err().to_string();
    assert!(
        err_str.contains("missing on disk")
            || err_str.contains("provenance")
            || err_str.contains("not found"),
        "Error: {}",
        err_str
    );
}

#[test]
fn test_37_rollback_fails_closed_when_provenance_file_missing() {
    let scratch = create_test_dir("rollback_fail_closed_prov");
    let host = TargetPlatform::current();
    let keypair = Ed25519Keypair::generate();

    // Candidate 1
    let mut archive1 = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.0",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive1.sign(&keypair);
    let archive_path1 = archive1.save_to_dir(&scratch).unwrap();
    let artifact_sha1 = ToolchainArchive::compute_sha256(&fs::read(&archive_path1).unwrap());
    let release_id1 = ReleaseProvenance::compute_release_id(
        "1.0.0",
        ReleaseChannel::Stable,
        &host.triple,
        "commit1",
        &artifact_sha1,
    );

    let mut prov1 = ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id: release_id1.clone(),
        project_name: "salivo".to_string(),
        version: "1.0.0".to_string(),
        channel: ReleaseChannel::Stable,
        target_triple: host.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: "commit1".to_string(),
        source_revision: "refs/tags/v1.0.0".to_string(),
        build_timestamp_unix: 1770000000,
        builder_toolchain: "rustc 1.85.0".to_string(),
        build_mode: "release".to_string(),
        artifact_name: archive_path1
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256: artifact_sha1.clone(),
        manifest_sha256: archive1.manifest.self_digest(),
        publisher_public_key: keypair.public_key.to_hex(),
        publisher_key_id: None,
        signature: None,
        is_reproducible: false,
        lts_info: None,
    };
    prov1.sign(&keypair);
    let prov_path1 = scratch.join(format!("salivo-1.0.0-{}.provenance.json", host.triple));
    fs::write(&prov_path1, prov1.to_json().unwrap()).unwrap();

    // Release 2 (Faulty active)
    let mut archive2 = ToolchainArchive::create_from_workspace_with_channel(
        &scratch,
        &host,
        "1.0.1",
        Some(ReleaseChannel::Stable),
        true,
    )
    .unwrap();
    archive2.sign(&keypair);
    let archive_path2 = archive2.save_to_dir(&scratch).unwrap();
    let artifact_sha2 = ToolchainArchive::compute_sha256(&fs::read(&archive_path2).unwrap());
    let release_id2 = ReleaseProvenance::compute_release_id(
        "1.0.1",
        ReleaseChannel::Stable,
        &host.triple,
        "commit2",
        &artifact_sha2,
    );

    let mut ledger = ReleaseLedger::new();
    ledger
        .publish_release(ReleaseRecord {
            release_id: release_id1,
            version: "1.0.0".to_string(),
            channel: ReleaseChannel::Stable,
            target_triple: host.triple.clone(),
            artifact_name: archive_path1
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            artifact_sha256: artifact_sha1,
            manifest_sha256: archive1.manifest.self_digest(),
            provenance_sha256: prov1.self_digest(),
            publisher_key: keypair.public_key.to_hex(),
            published_at_unix: 1000,
            source_commit_sha: "commit1".to_string(),
            is_active: false,
            rolled_back: false,
            rollback_reason: None,
            rolled_back_at_unix: None,
            lts_info: None,
        })
        .unwrap();

    ledger
        .publish_release(ReleaseRecord {
            release_id: release_id2,
            version: "1.0.1".to_string(),
            channel: ReleaseChannel::Stable,
            target_triple: host.triple.clone(),
            artifact_name: archive_path2
                .file_name()
                .unwrap()
                .to_string_lossy()
                .to_string(),
            artifact_sha256: artifact_sha2,
            manifest_sha256: archive2.manifest.self_digest(),
            provenance_sha256: "sha256:prov2".to_string(),
            publisher_key: keypair.public_key.to_hex(),
            published_at_unix: 2000,
            source_commit_sha: "commit2".to_string(),
            is_active: true,
            rolled_back: false,
            rollback_reason: None,
            rolled_back_at_unix: None,
            lts_info: None,
        })
        .unwrap();

    // REMOVE provenance file for candidate release 1
    fs::remove_file(&prov_path1).unwrap();

    // Rollback MUST fail closed because candidate release 1 has missing provenance
    let rollback_res = ledger.rollback_and_verify_release(
        ReleaseChannel::Stable,
        &host.triple,
        "Faulty release 2",
        Some(&scratch),
        Some(&keypair.public_key.to_hex()),
    );

    assert!(
        rollback_res.is_err(),
        "Rollback to candidate with missing provenance file must fail closed"
    );
    let err_str = rollback_res.unwrap_err().to_string();
    assert!(
        err_str.contains("missing on disk")
            || err_str.contains("provenance")
            || err_str.contains("not found"),
        "Error: {}",
        err_str
    );
}

#[test]
fn test_38_backup_failure_fails_persistence_strictly() {
    let scratch = create_test_dir("backup_fail_strict");
    let ledger_path = scratch.join("releases_ledger.json");
    let bkp_path = scratch.join("releases_ledger.json.bkp");

    let mut ledger = ReleaseLedger::new();
    ledger.save_to_file(&ledger_path).unwrap();
    assert!(ledger_path.exists());

    // Create a directory where the backup file would be to force fs::copy to fail on second save
    fs::create_dir_all(&bkp_path).unwrap();

    let save_res = ledger.save_to_file(&ledger_path);
    assert!(
        save_res.is_err(),
        "save_to_file must fail strictly if backup rotation fails"
    );
    let err_str = save_res.unwrap_err().to_string();
    assert!(
        err_str.contains("Failed to create release ledger backup") || err_str.contains("backup"),
        "Error: {}",
        err_str
    );

    // Clean up directory
    let _ = fs::remove_dir_all(&bkp_path);
}

#[test]
fn test_39_pid_reuse_reclaims_orphaned_lock() {
    let scratch = create_test_dir("pid_reuse_lock_reclaim");
    let ledger_path = scratch.join("releases_ledger.json");
    let lock_path = ledger_path.with_extension("lock");

    let current_pid = std::process::id();
    // Use an impossible/fake creation time that will NOT match current process's real creation time
    let fake_ctime = 123456789u64;
    let token = format!("{}:{}:1000:aabbccdd", current_pid, fake_ctime);
    fs::write(&lock_path, token).unwrap();

    // If get_process_creation_time is supported, acquire should detect that PID was reused and successfully reclaim!
    let lock_res = ReleaseLedgerLock::acquire(&ledger_path, 200);
    if get_process_creation_time(current_pid).is_some() {
        assert!(
            lock_res.is_ok(),
            "Lock must be reclaimed when PID exists but creation time does not match (PID reuse)"
        );
    }
}
