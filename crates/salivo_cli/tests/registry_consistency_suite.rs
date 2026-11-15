// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_cli::archive::PackageArchive;
use salivo_cli::key_manager::KeyManager;
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::{PackageOwners, RegistryServer};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn setup_env(test_name: &str) -> (PathBuf, u16, Arc<AtomicBool>) {
    let tmp_dir = std::env::temp_dir()
        .join("salivo_consistency_suite")
        .join(test_name);
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let db_dir = tmp_dir.join("db");
    let (running, port) = RegistryServer::start_in_background(db_dir, 0);
    std::thread::sleep(std::time::Duration::from_millis(150));

    (tmp_dir, port, running)
}

fn create_package_payload(
    name: &str,
    version: &str,
    user: &str,
    key: &salivo_common::ed25519::Ed25519Keypair,
    tmp_dir: &Path,
) -> (
    salivo_cli::registry_server::PublishedPackageMetadata,
    salivo_cli::registry_server::PublishedPackageArchive,
) {
    let pkg_dir = tmp_dir.join(format!("{}_{}", name, version));
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(
        pkg_dir.join("salivo.toml"),
        format!(
            "[package]\nname = \"{}\"\nversion = \"{}\"\ndescription = \"Consistency test package\"\n",
            name, version
        ),
    )
    .unwrap();
    fs::write(
        pkg_dir.join("src/lib.sal"),
        format!(
            "module {};\npub func get_version() -> string {{ return \"{}\"; }}\n",
            name.replace('-', "_"),
            version
        ),
    )
    .unwrap();

    let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
    let sig = key.sign(archive.checksum.as_bytes());

    let meta = salivo_cli::registry_server::PublishedPackageMetadata {
        name: archive.name.clone(),
        version: archive.version.clone(),
        description: "Consistency test package".to_string(),
        authors: vec![user.to_string()],
        license: "MIT".to_string(),
        checksum: archive.checksum.clone(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: key.public_key.to_hex(),
        publisher_identity: user.to_string(),
        published_at: 1000,
        is_yanked: false,
        dependencies: std::collections::HashMap::new(),
        ..Default::default()
    };

    let pub_archive = salivo_cli::registry_server::PublishedPackageArchive {
        files: archive
            .files
            .into_iter()
            .map(|f| (f.relative_path, f.content))
            .collect(),
    };

    (meta, pub_archive)
}

#[test]
fn test_ownership_not_claimed_on_failed_initial_publish_checksum() {
    let (tmp_dir, port, running) = setup_env("fail_checksum");
    let reg_url = format!("http://127.0.0.1:{}", port);
    let db_dir = tmp_dir.join("db");

    let alice_key = KeyManager::generate_key(Some("alice_ck")).unwrap();
    let alice_token = RegistryHttpClient::register(
        &reg_url,
        "alice_ck",
        "pass_alice",
        &alice_key.public_key.to_hex(),
    )
    .unwrap();

    let bob_key = KeyManager::generate_key(Some("bob_ck")).unwrap();
    let bob_token =
        RegistryHttpClient::register(&reg_url, "bob_ck", "pass_bob", &bob_key.public_key.to_hex())
            .unwrap();

    let (mut meta, arch) = create_package_payload(
        "pkg-fail-checksum",
        "1.0.0",
        "alice_ck",
        &alice_key,
        &tmp_dir,
    );

    // Tamper checksum so publication fails
    meta.checksum =
        "sha256:0000000000000000000000000000000000000000000000000000000000000000".to_string();
    meta.signature_hex = alice_key.sign(meta.checksum.as_bytes()).to_hex();

    let res = RegistryHttpClient::publish(&reg_url, &alice_token, &meta, &arch);
    assert!(res.is_err(), "Publish with invalid checksum must fail");
    let err_msg = res.unwrap_err().to_string();
    assert!(
        err_msg.contains("400 Bad") || err_msg.contains("Checksum"),
        "Expected checksum error, got: {}",
        err_msg
    );

    // Verify package is NOT in package_owners.json
    let owners = PackageOwners::load(&db_dir);
    assert!(
        !owners.owners.contains_key("pkg-fail-checksum"),
        "Package must NOT be claimed in package_owners.json after failed initial publish"
    );

    // Verify package version does NOT exist on disk
    let pkg_path = db_dir
        .join("packages")
        .join("pkg-fail-checksum")
        .join("1.0.0");
    assert!(
        !pkg_path.exists(),
        "Package version directory must NOT exist on disk after failed publish"
    );

    // Now Bob publishes validly and becomes the rightful initial owner
    let (meta_bob, arch_bob) =
        create_package_payload("pkg-fail-checksum", "1.0.0", "bob_ck", &bob_key, &tmp_dir);
    let res_bob = RegistryHttpClient::publish(&reg_url, &bob_token, &meta_bob, &arch_bob);
    assert!(
        res_bob.is_ok(),
        "Bob must be able to claim initial ownership after Alice's failed publish: {:?}",
        res_bob.err()
    );

    let owners_after = PackageOwners::load(&db_dir);
    let owners_list = owners_after.owners.get("pkg-fail-checksum").unwrap();
    assert_eq!(owners_list, &vec!["bob_ck".to_string()]);

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_ownership_not_claimed_on_failed_initial_publish_signature() {
    let (tmp_dir, port, running) = setup_env("fail_signature");
    let reg_url = format!("http://127.0.0.1:{}", port);
    let db_dir = tmp_dir.join("db");

    let alice_key = KeyManager::generate_key(Some("alice_sig")).unwrap();
    let alice_token = RegistryHttpClient::register(
        &reg_url,
        "alice_sig",
        "pass_alice",
        &alice_key.public_key.to_hex(),
    )
    .unwrap();

    let bob_key = KeyManager::generate_key(Some("bob_sig")).unwrap();
    let bob_token = RegistryHttpClient::register(
        &reg_url,
        "bob_sig",
        "pass_bob",
        &bob_key.public_key.to_hex(),
    )
    .unwrap();

    let (mut meta, arch) =
        create_package_payload("pkg-fail-sig", "1.0.0", "alice_sig", &alice_key, &tmp_dir);

    // Corrupt signature
    meta.signature_hex = "11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff11223344556677889900aabbccddeeff".to_string();

    let res = RegistryHttpClient::publish(&reg_url, &alice_token, &meta, &arch);
    assert!(res.is_err(), "Publish with invalid signature must fail");

    // Verify package is NOT in package_owners.json
    let owners = PackageOwners::load(&db_dir);
    assert!(
        !owners.owners.contains_key("pkg-fail-sig"),
        "Package must NOT be claimed in package_owners.json after failed signature verification"
    );

    // Now Bob publishes validly
    let (meta_bob, arch_bob) =
        create_package_payload("pkg-fail-sig", "1.0.0", "bob_sig", &bob_key, &tmp_dir);
    let res_bob = RegistryHttpClient::publish(&reg_url, &bob_token, &meta_bob, &arch_bob);
    assert!(
        res_bob.is_ok(),
        "Bob must be able to claim initial ownership after Alice's failed signature: {:?}",
        res_bob.err()
    );

    let owners_after = PackageOwners::load(&db_dir);
    assert_eq!(
        owners_after.owners.get("pkg-fail-sig").unwrap(),
        &vec!["bob_sig".to_string()]
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_ownership_retained_on_subsequent_version_failure() {
    let (tmp_dir, port, running) = setup_env("retain_owner");
    let reg_url = format!("http://127.0.0.1:{}", port);
    let db_dir = tmp_dir.join("db");

    let alice_key = KeyManager::generate_key(Some("alice_ret")).unwrap();
    let alice_token = RegistryHttpClient::register(
        &reg_url,
        "alice_ret",
        "pass_alice",
        &alice_key.public_key.to_hex(),
    )
    .unwrap();

    let bob_key = KeyManager::generate_key(Some("bob_ret")).unwrap();
    let bob_token = RegistryHttpClient::register(
        &reg_url,
        "bob_ret",
        "pass_bob",
        &bob_key.public_key.to_hex(),
    )
    .unwrap();

    // 1. Alice successfully publishes 1.0.0
    let (meta_1, arch_1) =
        create_package_payload("pkg-retain", "1.0.0", "alice_ret", &alice_key, &tmp_dir);
    let res_1 = RegistryHttpClient::publish(&reg_url, &alice_token, &meta_1, &arch_1);
    assert!(res_1.is_ok(), "Initial publish v1.0.0 must succeed");

    let owners_1 = PackageOwners::load(&db_dir);
    assert_eq!(
        owners_1.owners.get("pkg-retain").unwrap(),
        &vec!["alice_ret".to_string()]
    );

    // 2. Alice attempts to publish 1.1.0 with corrupted signature
    let (mut meta_2, arch_2) =
        create_package_payload("pkg-retain", "1.1.0", "alice_ret", &alice_key, &tmp_dir);
    meta_2.signature_hex = "00".repeat(64);
    let res_2 = RegistryHttpClient::publish(&reg_url, &alice_token, &meta_2, &arch_2);
    assert!(
        res_2.is_err(),
        "Publish v1.1.0 with bad signature must fail"
    );

    // 3. Verify Alice is STILL the legitimate owner of pkg-retain
    let owners_2 = PackageOwners::load(&db_dir);
    assert_eq!(
        owners_2.owners.get("pkg-retain").unwrap(),
        &vec!["alice_ret".to_string()],
        "Ownership must not be removed or altered when subsequent version fails"
    );

    // 4. Verify v1.0.0 is still present and intact
    let versions = RegistryHttpClient::get_package_versions(&reg_url, "pkg-retain").unwrap();
    assert!(
        versions.iter().any(|v| v.version == "1.0.0"),
        "v1.0.0 must remain available"
    );

    // 5. Verify Bob cannot publish v1.1.0 (unauthorized owner)
    let (meta_bob, arch_bob) =
        create_package_payload("pkg-retain", "1.1.0", "bob_ret", &bob_key, &tmp_dir);
    let res_bob = RegistryHttpClient::publish(&reg_url, &bob_token, &meta_bob, &arch_bob);
    assert!(
        res_bob.is_err(),
        "Bob must be rejected when publishing to Alice's package"
    );
    let bob_err = res_bob.unwrap_err().to_string();
    assert!(
        bob_err.contains("403 Forbidden") || bob_err.contains("not an authorized owner"),
        "Expected 403 Forbidden for non-owner Bob, got: {}",
        bob_err
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_users_database_atomic_persistence_and_reload() {
    let (tmp_dir, port, running) = setup_env("user_db_atomic");
    let reg_url = format!("http://127.0.0.1:{}", port);
    let db_dir = tmp_dir.join("db");

    // Register 10 users sequentially and verify users.json remains valid JSON throughout
    for i in 1..=10 {
        let key = KeyManager::generate_key(Some(&format!("user_{}", i))).unwrap();
        let tok = RegistryHttpClient::register(
            &reg_url,
            &format!("user_{}", i),
            &format!("pass_{}", i),
            &key.public_key.to_hex(),
        )
        .unwrap();
        assert!(tok.starts_with("salivo_token_"));

        let users_file = db_dir.join("users.json");
        assert!(users_file.exists());
        let content = fs::read_to_string(&users_file).unwrap();
        let parsed: serde_json::Value =
            serde_json::from_str(&content).expect("users.json must always be valid JSON");
        assert_eq!(parsed.as_array().unwrap().len(), i);
    }

    // Attempt duplicate registration -> must return 409 Conflict
    let dup_key = KeyManager::generate_key(Some("user_dup")).unwrap();
    let dup_res =
        RegistryHttpClient::register(&reg_url, "user_1", "pass_new", &dup_key.public_key.to_hex());
    assert!(dup_res.is_err(), "Duplicate registration must fail");
    let dup_err = dup_res.unwrap_err().to_string();
    assert!(dup_err.contains("409 Conflict") || dup_err.contains("already registered"));

    // Verify login works for existing user
    let login_tok = RegistryHttpClient::login(&reg_url, "user_1", "pass_1").unwrap();
    assert!(login_tok.starts_with("salivo_token_"));

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_ownership_not_claimed_on_path_traversal_failure() {
    let (tmp_dir, port, running) = setup_env("fail_traversal");
    let reg_url = format!("http://127.0.0.1:{}", port);
    let db_dir = tmp_dir.join("db");

    let alice_key = KeyManager::generate_key(Some("alice_trav")).unwrap();
    let alice_token = RegistryHttpClient::register(
        &reg_url,
        "alice_trav",
        "pass_alice",
        &alice_key.public_key.to_hex(),
    )
    .unwrap();

    let (meta, mut arch) =
        create_package_payload("pkg-fail-trav", "1.0.0", "alice_trav", &alice_key, &tmp_dir);

    // Inject path traversal
    arch.files
        .push(("..\\evil.txt".to_string(), b"evil".to_vec()));

    let res = RegistryHttpClient::publish(&reg_url, &alice_token, &meta, &arch);
    assert!(res.is_err(), "Publish with path traversal must fail");

    let owners = PackageOwners::load(&db_dir);
    assert!(
        !owners.owners.contains_key("pkg-fail-trav"),
        "Package must NOT be claimed in package_owners.json after path traversal failure"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_concurrent_user_registrations_under_load() {
    let (tmp_dir, port, running) = setup_env("concurrent_reg_load");
    let reg_url = format!("http://127.0.0.1:{}", port);
    let db_dir = tmp_dir.join("db");

    let mut handles = Vec::new();
    for i in 0..16 {
        let url = reg_url.clone();
        let handle = std::thread::spawn(move || {
            let user = format!("conc_user_{}", i);
            let key = KeyManager::generate_key(Some(&user)).unwrap();
            RegistryHttpClient::register(&url, &user, "pass123", &key.public_key.to_hex())
        });
        handles.push(handle);
    }

    for handle in handles {
        let res = handle.join().unwrap();
        assert!(
            res.is_ok(),
            "Concurrent registration must succeed: {:?}",
            res.err()
        );
    }

    let users_file = db_dir.join("users.json");
    let content = fs::read_to_string(&users_file).unwrap();
    let parsed: Vec<salivo_cli::registry_server::RegistryUser> = serde_json::from_str(&content)
        .expect("users.json must be valid JSON after concurrent registrations");
    assert_eq!(
        parsed.len(),
        16,
        "All 16 users must be present and uncorrupted"
    );

    running.store(false, Ordering::Relaxed);
}
