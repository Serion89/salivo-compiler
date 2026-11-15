// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_cli::archive::PackageArchive;
use salivo_cli::key_manager::KeyManager;
use salivo_cli::manifest::validate_package_name;
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::RegistryServer;
use std::fs;
use std::sync::atomic::Ordering;

fn setup_sec_env(
    test_name: &str,
) -> (
    std::path::PathBuf,
    u16,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let tmp_dir = std::env::temp_dir()
        .join("salivo_sec_suite")
        .join(test_name);
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let db_dir = tmp_dir.join("db");
    let (running, port) = RegistryServer::start_in_background(db_dir, 0);
    std::thread::sleep(std::time::Duration::from_millis(100));

    (tmp_dir, port, running)
}

#[test]
fn test_sec_1_path_traversal_variations_rejected() {
    let tmp_dir = std::env::temp_dir()
        .join("salivo_sec_suite")
        .join("sec_path_traversal");
    let _ = fs::remove_dir_all(&tmp_dir);
    let dest_dir = tmp_dir.join("extract");
    fs::create_dir_all(&dest_dir).unwrap();

    let malicious_paths = vec![
        "../../etc/passwd",
        "../../../windows/system32/cmd.exe",
        "..\\..\\evil.txt",
        "C:\\Windows\\System32\\calc.exe",
        "/etc/passwd",
        "/usr/bin/evil",
        "nested/../../outside.txt",
    ];

    for bad_path in malicious_paths {
        let arch = PackageArchive {
            name: "evil-pkg".to_string(),
            version: "1.0.0".to_string(),
            files: vec![salivo_cli::archive::ArchiveFile {
                relative_path: bad_path.to_string(),
                content: b"malicious content".to_vec(),
            }],
            checksum: "sha256:12345".to_string(),
        };

        let res = arch.extract_to(&dest_dir);
        assert!(
            res.is_err(),
            "Security violation! Path '{}' was not rejected by extractor!",
            bad_path
        );
    }
}

#[test]
fn test_sec_2_package_name_validation_rejected() {
    let invalid_names = vec![
        "",
        "   ",
        "MyPackage",
        "pkg name",
        "pkg/name",
        "pkg\\name",
        "../evil",
        ".",
        "..",
        "-start-hyphen",
        "_start-underscore",
        "end-hyphen-",
        "end-underscore_",
        "exceedingly_long_package_name_that_goes_far_beyond_the_sixty_four_character_limit_established_by_spec",
    ];

    for bad_name in invalid_names {
        let res = validate_package_name(bad_name);
        assert!(
            res.is_err(),
            "Security violation! Invalid package name '{}' was incorrectly accepted!",
            bad_name
        );
    }

    let valid_names = vec!["hello-world", "my_lib", "pkg123", "a-b-c"];
    for good_name in valid_names {
        assert!(
            validate_package_name(good_name).is_ok(),
            "Valid package name '{}' was rejected!",
            good_name
        );
    }
}

#[test]
fn test_sec_3_checksum_and_signature_tampering_rejected() {
    let (tmp_dir, port, running) = setup_sec_env("sec_tamper");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let keypair = KeyManager::generate_key(Some("sec_key")).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "sec_user",
        "sec_pass",
        &keypair.public_key.to_hex(),
    )
    .unwrap();

    let pkg_dir = tmp_dir.join("pkg");
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(
        pkg_dir.join("salivo.toml"),
        "[package]\nname = \"tamper-pkg\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(pkg_dir.join("src/lib.sal"), "module tamper;\n").unwrap();

    let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
    let sig = keypair.sign(archive.checksum.as_bytes());

    // 1. Checksum tampering during publish MUST fail
    let mut bad_checksum_meta = salivo_cli::registry_server::PublishedPackageMetadata {
        name: archive.name.clone(),
        version: archive.version.clone(),
        description: "Tamper test".to_string(),
        authors: vec!["sec_user".to_string()],
        license: "MIT".to_string(),
        checksum: "sha256:0000000000000000000000000000000000000000000000000000000000000000"
            .to_string(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: keypair.public_key.to_hex(),
        publisher_identity: "sec_user".to_string(),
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

    let bad_chk_res =
        RegistryHttpClient::publish(&reg_url, &token, &bad_checksum_meta, &pub_archive);
    assert!(
        bad_chk_res.is_err(),
        "Publishing tampered checksum was incorrectly accepted!"
    );

    // 2. Valid publish succeeds
    bad_checksum_meta.checksum = archive.checksum.clone();
    let valid_res = RegistryHttpClient::publish(&reg_url, &token, &bad_checksum_meta, &pub_archive);
    assert!(valid_res.is_ok(), "Valid publication failed!");

    // 3. Duplicate version publish MUST fail (immutability rule)
    let dup_res = RegistryHttpClient::publish(&reg_url, &token, &bad_checksum_meta, &pub_archive);
    assert!(
        dup_res.is_err(),
        "Duplicate publication of version 1.0.0 was incorrectly accepted!"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_sec_4_unauthorized_publish_and_fake_token_rejected() {
    let (tmp_dir, port, running) = setup_sec_env("sec_auth");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let keypair = KeyManager::generate_key(Some("auth_key")).unwrap();

    let pkg_dir = tmp_dir.join("auth_pkg");
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(
        pkg_dir.join("salivo.toml"),
        "[package]\nname = \"unauth-pkg\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(pkg_dir.join("src/lib.sal"), "module unauth;\n").unwrap();

    let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
    let sig = keypair.sign(archive.checksum.as_bytes());

    let meta = salivo_cli::registry_server::PublishedPackageMetadata {
        name: archive.name.clone(),
        version: archive.version.clone(),
        description: "Auth test".to_string(),
        authors: vec!["anon".to_string()],
        license: "MIT".to_string(),
        checksum: archive.checksum.clone(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: keypair.public_key.to_hex(),
        publisher_identity: "anon".to_string(),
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

    let unauth_res =
        RegistryHttpClient::publish(&reg_url, "salivo_token_invalid999", &meta, &pub_archive);
    assert!(
        unauth_res.is_err(),
        "Publishing with invalid bearer token was incorrectly accepted!"
    );
    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_sec_5_hardened_mode_blocks_auto_admin_bootstrap() {
    std::env::set_var("SALIVO_DISABLE_AUTO_ADMIN_BOOTSTRAP", "1");
    let (_tmp_dir, port, running) = setup_sec_env("sec_hardened_bootstrap");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let keypair = KeyManager::generate_key(Some("first_user")).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "first_user",
        "ValidPass123!",
        &keypair.public_key.to_hex(),
    )
    .unwrap();

    // In hardened mode, even the first user is only Developer, not Admin.
    // Attempting an administrative role promotion must fail with 403 Forbidden.
    let update_res =
        RegistryHttpClient::update_user_role(&reg_url, &token, "first_user", "SecurityOfficer");
    assert!(
        update_res.is_err(),
        "In hardened mode, first registered user must NOT receive Admin privileges!"
    );

    std::env::remove_var("SALIVO_DISABLE_AUTO_ADMIN_BOOTSTRAP");
    running.store(false, Ordering::Relaxed);
}
