// SPDX-License-Identifier: FSL-1.1-ALv2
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

// ---- D9.5 registry security: password, token, https, file-permission behaviour ----

fn raw_post(port: u16, path: &str, body: &str) -> String {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
    write!(
        s,
        "POST {} HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        path,
        body.len(),
        body
    )
    .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    out
}

fn register_user(url: &str, name: &str, pass: &str) -> String {
    let kp = KeyManager::generate_key(Some(name)).unwrap();
    RegistryHttpClient::register(url, name, pass, &kp.public_key.to_hex()).unwrap()
}

#[test]
fn test_sec_6_login_wrong_and_missing_password() {
    let (tmp_dir, port, running) = setup_sec_env("sec_login_pw");
    let url = format!("http://127.0.0.1:{}", port);
    register_user(&url, "pw_user", "RightPass1!");

    let wrong = RegistryHttpClient::login(&url, "pw_user", "WrongPass1!").unwrap_err();
    assert!(format!("{:?}", wrong).contains("401"), "{:?}", wrong);
    assert!(RegistryHttpClient::login(&url, "pw_user", "RightPass1!").is_ok());

    let empty = RegistryHttpClient::login(&url, "pw_user", "").unwrap_err();
    assert!(format!("{:?}", empty).contains("400"), "{:?}", empty);
    let missing = raw_post(port, "/api/v1/auth/login", "{\"username\":\"pw_user\"}");
    assert!(missing.starts_with("HTTP/1.1 400"), "{}", missing);
    assert!(missing.contains("password is required"), "{}", missing);

    running.store(false, Ordering::Relaxed);
    let _ = fs::remove_dir_all(tmp_dir);
}

#[test]
fn test_sec_7_literal_hash_never_matches() {
    let (tmp_dir, port, running) = setup_sec_env("sec_literal_hash");
    let url = format!("http://127.0.0.1:{}", port);
    let users = serde_json::json!([{
        "username": "seeded", "password_hash": "hash", "token": "salivo_token_seed",
        "pubkeys": [], "role": "Developer"
    }]);
    fs::write(
        tmp_dir.join("db").join("users.json"),
        serde_json::to_vec(&users).unwrap(),
    )
    .unwrap();
    for pass in ["hash", "anything", "default_pass"] {
        let err = RegistryHttpClient::login(&url, "seeded", pass).unwrap_err();
        assert!(format!("{:?}", err).contains("401"), "{:?}", err);
    }
    running.store(false, Ordering::Relaxed);
    let _ = fs::remove_dir_all(tmp_dir);
}

#[test]
fn test_sec_8_tokens_are_random_and_hashes_are_pbkdf2() {
    let (tmp_dir, port, running) = setup_sec_env("sec_tokens");
    let url = format!("http://127.0.0.1:{}", port);
    let t1 = register_user(&url, "tok_a", "PassOne123!");
    let t2 = register_user(&url, "tok_b", "PassOne123!");
    for t in [&t1, &t2] {
        let hex = t.strip_prefix("salivo_token_").expect("token prefix");
        assert_eq!(hex.len(), 64, "{}", t);
        assert!(hex.bytes().all(|b| b.is_ascii_hexdigit()), "{}", t);
    }
    assert_ne!(t1, t2);
    let login1 = RegistryHttpClient::login(&url, "tok_a", "PassOne123!").unwrap();
    assert_ne!(login1, t1, "login must issue a fresh token");

    let stored = fs::read_to_string(tmp_dir.join("db").join("users.json")).unwrap();
    let users: serde_json::Value = serde_json::from_str(&stored).unwrap();
    let hashes: Vec<&str> = users
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["password_hash"].as_str().unwrap())
        .collect();
    for h in &hashes {
        let parts: Vec<&str> = h.split('$').collect();
        assert_eq!(parts.len(), 4, "{}", h);
        assert_eq!(parts[0], "pbkdf2-sha256");
        assert_eq!(parts[1], "100000");
        assert_eq!(parts[2].len(), 32);
        assert_eq!(parts[3].len(), 64);
    }
    assert_ne!(
        hashes[0], hashes[1],
        "same password must get different salts"
    );
    running.store(false, Ordering::Relaxed);
    let _ = fs::remove_dir_all(tmp_dir);
}

#[test]
fn test_sec_9_legacy_sha256_hash_logs_in_once_and_is_upgraded() {
    let (tmp_dir, port, running) = setup_sec_env("sec_legacy_hash");
    let url = format!("http://127.0.0.1:{}", port);
    let legacy = salivo_common::sha256::digest(b"salivo_pass_salt:LegacyPass1!");
    let users = serde_json::json!([{
        "username": "old_user", "password_hash": legacy, "token": "salivo_token_old",
        "pubkeys": [], "role": "Developer"
    }]);
    let file = tmp_dir.join("db").join("users.json");
    fs::write(&file, serde_json::to_vec(&users).unwrap()).unwrap();

    let bad = RegistryHttpClient::login(&url, "old_user", "nope").unwrap_err();
    assert!(format!("{:?}", bad).contains("401"), "{:?}", bad);
    assert!(fs::read_to_string(&file).unwrap().contains(&legacy));

    assert!(RegistryHttpClient::login(&url, "old_user", "LegacyPass1!").is_ok());
    let after = fs::read_to_string(&file).unwrap();
    assert!(after.contains("pbkdf2-sha256$100000$"), "{}", after);
    assert!(!after.contains(&legacy));
    // the upgraded hash still verifies, and a wrong password still fails
    assert!(RegistryHttpClient::login(&url, "old_user", "LegacyPass1!").is_ok());
    assert!(RegistryHttpClient::login(&url, "old_user", "nope").is_err());
    running.store(false, Ordering::Relaxed);
    let _ = fs::remove_dir_all(tmp_dir);
}

#[test]
fn test_sec_10_https_registry_url_refused_without_connecting() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!(
        "https://127.0.0.1:{}",
        listener.local_addr().unwrap().port()
    );
    let err = RegistryHttpClient::login(&url, "u", "p").unwrap_err();
    assert!(
        format!("{:?}", err).contains("uses https, which spm does not support yet (no TLS)"),
        "{:?}",
        err
    );
    let err = RegistryHttpClient::register(&url, "u", "p", "00").unwrap_err();
    assert!(format!("{:?}", err).contains("uses https"), "{:?}", err);
    assert!(
        listener.accept().is_err(),
        "https URL must not open a connection"
    );
}

#[test]
fn test_sec_11_bad_port_rejected() {
    let err = RegistryHttpClient::login("http://127.0.0.1:notaport", "u", "p").unwrap_err();
    assert!(format!("{:?}", err).contains("invalid port"), "{:?}", err);
}

#[cfg(unix)]
#[test]
fn test_sec_12_secret_files_are_private() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp_dir, port, running) = setup_sec_env("sec_private_files");
    let url = format!("http://127.0.0.1:{}", port);
    let home = tmp_dir.join("home");
    fs::create_dir_all(&home).unwrap();
    let old = (std::env::var("HOME"), std::env::var("USERPROFILE"));
    std::env::set_var("HOME", &home);
    std::env::set_var("USERPROFILE", &home);

    KeyManager::generate_key(Some("priv_key")).unwrap();
    salivo_cli::registry::UserCredentials {
        username: "u".into(),
        token: "t".into(),
        registry: url.clone(),
    }
    .save()
    .unwrap();
    let mode = |p: std::path::PathBuf| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(home.join(".salivo/keys/priv_key.key")), 0o600);
    assert_eq!(mode(home.join(".salivo/credentials.toml")), 0o600);
    // an existing world-readable file is tightened on rewrite
    fs::set_permissions(
        home.join(".salivo/credentials.toml"),
        fs::Permissions::from_mode(0o644),
    )
    .unwrap();
    salivo_cli::registry::UserCredentials {
        username: "u".into(),
        token: "t2".into(),
        registry: url.clone(),
    }
    .save()
    .unwrap();
    assert_eq!(mode(home.join(".salivo/credentials.toml")), 0o600);

    register_user(&url, "priv_user", "PrivPass123!");
    assert_eq!(mode(tmp_dir.join("db/users.json")), 0o600);

    match old.0 {
        Ok(v) => std::env::set_var("HOME", v),
        Err(_) => std::env::remove_var("HOME"),
    }
    match old.1 {
        Ok(v) => std::env::set_var("USERPROFILE", v),
        Err(_) => std::env::remove_var("USERPROFILE"),
    }
    running.store(false, Ordering::Relaxed);
}

// ---------------------------------------------------------------------------
// HTTP response parsing against a mock registry (no RegistryServer): the client must keep the
// whole reason phrase, and read a body with no Content-Length until the server closes.
// ---------------------------------------------------------------------------

/// Serves one connection: reads the request head, then writes each part with a pause after it,
/// then closes. The pauses make the client see the head before the body.
fn spawn_mock_http(parts: Vec<(Vec<u8>, u64)>) -> (u16, std::thread::JoinHandle<()>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut req = Vec::new();
        let mut buf = [0u8; 1024];
        while !req.windows(4).any(|w| w == b"\r\n\r\n") {
            match stream.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => req.extend_from_slice(&buf[..n]),
            }
        }
        for (bytes, pause_ms) in parts {
            if stream.write_all(&bytes).is_err() {
                return;
            }
            let _ = stream.flush();
            std::thread::sleep(std::time::Duration::from_millis(pause_ms));
        }
    });
    (port, handle)
}

#[test]
fn test_sec_13_http_status_keeps_whole_reason_phrase() {
    let (port, handle) = spawn_mock_http(vec![(
        b"HTTP/1.1 400 Bad Request\r\nContent-Length: 11\r\nConnection: close\r\n\r\nbad payload"
            .to_vec(),
        0,
    )]);
    let url = format!("http://127.0.0.1:{}", port);
    let err = RegistryHttpClient::get_health(&url)
        .expect_err("a 400 response must fail the health check")
        .to_string();
    handle.join().unwrap();
    assert!(
        err.contains("Health check failed (400 Bad Request): bad payload"),
        "the whole reason phrase must be kept, got: {}",
        err
    );
}

#[test]
fn test_sec_14_http_body_without_content_length_read_to_eof() {
    let body = br#"{"status":"ok","database":"up","redis":"up","storage":"up","worker_queue":"idle","uptime_seconds":42}"#;
    let (port, handle) = spawn_mock_http(vec![
        (
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n"
                .to_vec(),
            300,
        ),
        (body[..20].to_vec(), 200),
        (body[20..].to_vec(), 0),
    ]);
    let url = format!("http://127.0.0.1:{}", port);
    let health = RegistryHttpClient::get_health(&url);
    handle.join().unwrap();
    let health =
        health.expect("a body with no Content-Length must be read until the server closes");
    assert_eq!(health.status, "ok");
    assert_eq!(health.worker_queue, "idle");
    assert_eq!(health.uptime_seconds, 42);
}

#[test]
fn test_sec_15_http_body_without_content_length_still_capped() {
    // 256 MiB + 1 byte of body, no Content-Length: the read-to-EOF path keeps the size cap.
    let chunk = vec![b'x'; 1024 * 1024];
    let mut parts = vec![(
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n".to_vec(),
        300,
    )];
    for _ in 0..256 {
        parts.push((chunk.clone(), 0));
    }
    parts.push((b"x".to_vec(), 0));
    let (port, handle) = spawn_mock_http(parts);
    let url = format!("http://127.0.0.1:{}", port);
    let err = RegistryHttpClient::get_health(&url)
        .expect_err("a body over 256 MiB must be refused")
        .to_string();
    handle.join().unwrap();
    assert!(
        err.contains("registry response larger than 256 MiB"),
        "expected the size cap error, got: {}",
        err
    );
}

#[test]
fn test_sec_16_http_body_shorter_than_content_length_is_an_error() {
    let (port, handle) = spawn_mock_http(vec![(
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\nConnection: close\r\n\r\n{\"status\":"
            .to_vec(),
        0,
    )]);
    let url = format!("http://127.0.0.1:{}", port);
    let err = RegistryHttpClient::get_health(&url)
        .expect_err("a body cut short of its Content-Length must fail")
        .to_string();
    handle.join().unwrap();
    assert!(
        err.contains("registry response truncated: 10 of 100 bytes"),
        "expected the truncation error, got: {}",
        err
    );
}

#[test]
fn test_sec_17_http_body_without_content_length_stalled_past_timeout_is_an_error() {
    // No Content-Length, part of a body, then the server holds the connection open past the
    // client's 10 s read timeout: that is a truncated response, not a short body.
    let (port, handle) = spawn_mock_http(vec![
        (
            b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n"
                .to_vec(),
            200,
        ),
        (b"{\"status\":\"ok\"".to_vec(), 12_000),
    ]);
    let url = format!("http://127.0.0.1:{}", port);
    let err = RegistryHttpClient::get_health(&url)
        .expect_err("a body that stalls past the read timeout must fail")
        .to_string();
    handle.join().unwrap();
    assert!(
        err.contains("registry response truncated before end of stream"),
        "expected the truncation error, got: {}",
        err
    );
}
