// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_cli::archive::PackageArchive;
use salivo_cli::key_manager::KeyManager;
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::RegistryServer;
use std::fs;
use std::sync::atomic::Ordering;

fn setup_stress_env(
    test_name: &str,
) -> (
    std::path::PathBuf,
    u16,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    let tmp_dir = std::env::temp_dir()
        .join("salivo_stress_suite")
        .join(test_name);
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let db_dir = tmp_dir.join("db");
    let (running, port) = RegistryServer::start_in_background(db_dir, 0);
    std::thread::sleep(std::time::Duration::from_millis(150));

    (tmp_dir, port, running)
}

#[test]
fn test_stress_1_rapid_multi_package_publication_and_search() {
    let (tmp_dir, port, running) = setup_stress_env("rapid_pub");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let keypair = KeyManager::generate_key(Some("stress_dev")).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "stress_user",
        "stress_pass",
        &keypair.public_key.to_hex(),
    )
    .unwrap();

    for i in 1..=20 {
        let pkg_name = format!("stress-pkg-{}", i);
        let pkg_dir = tmp_dir.join(&pkg_name);
        fs::create_dir_all(pkg_dir.join("src")).unwrap();
        fs::write(
            pkg_dir.join("salivo.toml"),
            format!("[package]\nname = \"{}\"\nversion = \"1.0.0\"\ndescription = \"Stress test package {}\"\n", pkg_name, i),
        )
        .unwrap();
        fs::write(
            pkg_dir.join("src/lib.sal"),
            format!(
                "module {};\npub func get_id() -> int {{ return {}; }}\n",
                pkg_name.replace('-', "_"),
                i
            ),
        )
        .unwrap();

        let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
        let sig = keypair.sign(archive.checksum.as_bytes());

        let meta = salivo_cli::registry_server::PublishedPackageMetadata {
            name: archive.name.clone(),
            version: archive.version.clone(),
            description: format!("Stress test package {}", i),
            authors: vec!["stress_user".to_string()],
            license: "MIT".to_string(),
            checksum: archive.checksum.clone(),
            signature_hex: sig.to_hex(),
            publisher_pubkey_hex: keypair.public_key.to_hex(),
            publisher_identity: "stress_user".to_string(),
            published_at: 1000 + i as u64,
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

        let pub_res = RegistryHttpClient::publish(&reg_url, &token, &meta, &pub_archive);
        assert!(pub_res.is_ok(), "Failed to publish package {}", pkg_name);
    }

    // Search query stress
    let search_res = RegistryHttpClient::search(&reg_url, "stress-pkg").unwrap();
    assert_eq!(
        search_res.len(),
        20,
        "Search did not return all 20 published stress packages!"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_stress_2_version_range_resolution() {
    let semver_req = salivo_cli::semver::VersionReq::parse("^1.2.0").unwrap();
    assert!(semver_req.matches(&salivo_cli::semver::SemVer::parse("1.2.0").unwrap()));
    assert!(semver_req.matches(&salivo_cli::semver::SemVer::parse("1.5.9").unwrap()));
    assert!(!semver_req.matches(&salivo_cli::semver::SemVer::parse("2.0.0").unwrap()));
    assert!(!semver_req.matches(&salivo_cli::semver::SemVer::parse("1.1.9").unwrap()));
}

#[test]
fn test_stress_3_concurrent_same_package_publication() {
    let (tmp_dir, port, running) = setup_stress_env("concurrent_same_pkg");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // 1. Two different users publishing the same new package concurrently
    let key_a = KeyManager::generate_key(Some("stress_alice")).unwrap();
    let token_a = RegistryHttpClient::register(
        &reg_url,
        "stress_alice",
        "pass_a",
        &key_a.public_key.to_hex(),
    )
    .unwrap();

    let key_b = KeyManager::generate_key(Some("stress_bob")).unwrap();
    let token_b =
        RegistryHttpClient::register(&reg_url, "stress_bob", "pass_b", &key_b.public_key.to_hex())
            .unwrap();

    let pkg_name = "race-pkg-1".to_string();

    let create_payload = |name: &str,
                          user: &str,
                          key: &salivo_common::ed25519::Ed25519Keypair,
                          tmp_dir: &std::path::Path| {
        let pkg_dir = tmp_dir.join(name);
        if !pkg_dir.exists() {
            std::fs::create_dir_all(pkg_dir.join("src")).unwrap();
            std::fs::write(
                pkg_dir.join("salivo.toml"),
                format!("[package]\nname = \"{}\"\nversion = \"1.0.0\"\ndescription = \"Race test package\"\n", name),
            ).unwrap();
            std::fs::write(pkg_dir.join("src/lib.sal"), "module race_pkg;\n").unwrap();
        }

        let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
        let sig = key.sign(archive.checksum.as_bytes());

        let meta = salivo_cli::registry_server::PublishedPackageMetadata {
            name: archive.name.clone(),
            version: archive.version.clone(),
            description: "Race test package".to_string(),
            authors: vec![user.to_string()],
            license: "MIT".to_string(),
            checksum: archive.checksum.clone(),
            signature_hex: sig.to_hex(),
            publisher_pubkey_hex: key.public_key.to_hex(),
            publisher_identity: user.to_string(),
            published_at: 2000,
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
    };

    let (meta_a, arch_a) = create_payload(&pkg_name, "stress_alice", &key_a, &tmp_dir);
    let (meta_b, arch_b) = create_payload(&pkg_name, "stress_bob", &key_b, &tmp_dir);

    // Spawn Alice thread
    let reg_url_a = reg_url.clone();
    let tok_a = token_a.clone();
    let t1 = std::thread::spawn(move || {
        RegistryHttpClient::publish(&reg_url_a, &tok_a, &meta_a, &arch_a)
    });

    // Spawn Bob thread
    let reg_url_b = reg_url.clone();
    let tok_b = token_b.clone();
    let t2 = std::thread::spawn(move || {
        RegistryHttpClient::publish(&reg_url_b, &tok_b, &meta_b, &arch_b)
    });

    let res_a = t1.join().unwrap();
    let res_b = t2.join().unwrap();

    // One must succeed, one must fail with 403 Forbidden because they are not the first owner
    let success_count = [res_a.is_ok(), res_b.is_ok()]
        .into_iter()
        .filter(|&x| x)
        .count();

    if let Err(e) = &res_a {
        println!("Alice err: {}", e);
    }
    if let Err(e) = &res_b {
        println!("Bob err: {}", e);
    }

    assert_eq!(
        success_count, 1,
        "Exactly one publisher should succeed in claiming the first-owner race"
    );

    if let Err(e) = res_a {
        let err_str = e.to_string();
        assert!(err_str.contains("403 Forbidden") || err_str.contains("409 Conflict"));
    }
    if let Err(e) = res_b {
        let err_str = e.to_string();
        assert!(err_str.contains("403 Forbidden") || err_str.contains("409 Conflict"));
    }

    // 2. Same user publishing the exact same version concurrently (Testing atomic persistence/rename conflict)
    let pkg_name2 = "race-pkg-2".to_string();
    let (meta_a2_1, arch_a2_1) = create_payload(&pkg_name2, "stress_alice", &key_a, &tmp_dir);
    let (meta_a2_2, arch_a2_2) = create_payload(&pkg_name2, "stress_alice", &key_a, &tmp_dir);

    let reg_url_a2_1 = reg_url.clone();
    let tok_1 = token_a.clone();
    let t3 = std::thread::spawn(move || {
        RegistryHttpClient::publish(&reg_url_a2_1, &tok_1, &meta_a2_1, &arch_a2_1)
    });

    let reg_url_a2_2 = reg_url.clone();
    let tok_2 = token_a.clone();
    let t4 = std::thread::spawn(move || {
        RegistryHttpClient::publish(&reg_url_a2_2, &tok_2, &meta_a2_2, &arch_a2_2)
    });

    let res_3 = t3.join().unwrap();
    let res_4 = t4.join().unwrap();

    let success_count_2 = [res_3.is_ok(), res_4.is_ok()]
        .into_iter()
        .filter(|&x| x)
        .count();
    assert_eq!(
        success_count_2, 1,
        "Exactly one thread should successfully publish the version"
    );

    if let Err(e) = res_3 {
        let err_str = e.to_string();
        assert!(
            err_str.contains("409 Conflict"),
            "Loser thread must receive 409 Conflict, got: {}",
            err_str
        );
    }
    if let Err(e) = res_4 {
        let err_str = e.to_string();
        assert!(
            err_str.contains("409 Conflict"),
            "Loser thread must receive 409 Conflict, got: {}",
            err_str
        );
    }

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}
