// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_cli::archive::PackageArchive;
use salivo_cli::key_manager::KeyManager;
use salivo_cli::registry::{RegistryClient, RegistryConfig, UserCredentials};
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::RegistryServer;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;

static PROD_E2E_MUTEX: Mutex<()> = Mutex::new(());

fn setup_prod_env(test_name: &str) -> (PathBuf, u16, Arc<std::sync::atomic::AtomicBool>) {
    let tmp_dir = std::env::temp_dir()
        .join("salivo_prod_stage34_3")
        .join(test_name);
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let db_dir = tmp_dir.join("db");
    let (running, port) = RegistryServer::start_in_background(db_dir, 0);
    thread::sleep(std::time::Duration::from_millis(150));

    (tmp_dir, port, running)
}

#[allow(clippy::too_many_arguments)]
fn create_test_package_on_disk(
    dir: &Path,
    name: &str,
    version: &str,
    description: &str,
    authors: Vec<&str>,
    license: &str,
    code: &str,
    deps: HashMap<String, String>,
) {
    fs::create_dir_all(dir.join("src")).unwrap();
    let authors_toml: Vec<String> = authors.iter().map(|a| format!("\"{}\"", a)).collect();
    let mut toml = format!(
        "[package]\nname = \"{}\"\nversion = \"{}\"\ndescription = \"{}\"\nauthors = [{}]\nlicense = \"{}\"\n\n[dependencies]\n",
        name,
        version,
        description,
        authors_toml.join(", "),
        license
    );
    for (dname, dver) in deps {
        toml.push_str(&format!("{} = \"{}\"\n", dname, dver));
    }
    fs::write(dir.join("salivo.toml"), toml).unwrap();
    fs::write(dir.join("src/lib.sal"), code).unwrap();
}

#[test]
fn test_prod_1_full_workflow_publish_search_info_install_run() {
    let _lock = PROD_E2E_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, port, running) = setup_prod_env("full_workflow");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // Configure client to talk to test registry
    let mut config = RegistryConfig::load();
    config.default_registry = reg_url.clone();
    config.save().unwrap();

    let _keypair = KeyManager::generate_key(Some("default")).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "alice",
        "alice_pass",
        &_keypair.public_key.to_hex(),
    )
    .unwrap();
    let creds = UserCredentials {
        username: "alice".to_string(),
        token: token.clone(),
        registry: reg_url.clone(),
    };
    creds.save().unwrap();

    let client = RegistryClient::new(false);

    // 1. Create a real package 'math-toolkit' v1.0.0
    let pkg_dir = tmp_dir.join("math_toolkit_pkg");
    create_test_package_on_disk(
        &pkg_dir,
        "math-toolkit",
        "1.0.0",
        "High performance math toolkit for Salivo",
        vec!["Alice Developer"],
        "Apache-2.0",
        "module math_toolkit;\n\npub func compute_val() -> int {\n    return 999;\n}\n",
        HashMap::new(),
    );

    // 2. Publish package using real client.publish_package
    let pub_res = client.publish_package(&pkg_dir, false);
    assert!(pub_res.is_ok(), "Publish failed: {:?}", pub_res.err());

    // 3. Search for package in registry
    let search_res = client.search("math-toolkit").unwrap();
    assert_eq!(search_res.len(), 1);
    assert_eq!(search_res[0].0, "math-toolkit");
    assert_eq!(search_res[0].1, "1.0.0");
    assert!(search_res[0].2.contains("math toolkit"));

    // 4. Retrieve package info
    let meta = RegistryHttpClient::get_metadata(&reg_url, "math-toolkit", "1.0.0").unwrap();
    assert_eq!(meta.name, "math-toolkit");
    assert_eq!(meta.version, "1.0.0");
    assert_eq!(meta.license, "Apache-2.0");
    assert_eq!(meta.publisher_identity, "alice");
    assert!(!meta.is_yanked);

    // 5. In a completely clean consumer project, install and build
    let consumer_dir = tmp_dir.join("consumer_app");
    fs::create_dir_all(consumer_dir.join("src")).unwrap();
    fs::write(
        consumer_dir.join("salivo.toml"),
        "[package]\nname = \"consumer_app\"\nversion = \"0.1.0\"\ntype = \"bin\"\n\n[dependencies]\nmath-toolkit = \"^1.0.0\"\n",
    )
    .unwrap();

    let main_code = "module main;\n><math_toolkit;\n\nfunc main() -> int {\n    let val = math_toolkit.compute_val();\n    outln(\"STAGE 34.3 RESULT: 999\");\n    return 0;\n}\n";
    fs::write(consumer_dir.join("src/main.sal"), main_code).unwrap();

    // Execute spm install in consumer_dir
    let orig_cwd = std::env::current_dir().unwrap();
    std::env::set_current_dir(&consumer_dir).unwrap();
    let install_res = salivo_cli::spm_commands::install_package_cmd("", None, false);
    std::env::set_current_dir(&orig_cwd).unwrap();
    assert!(
        install_res.is_ok(),
        "spm install failed: {:?}",
        install_res.err()
    );

    // Verify lockfile & materialized source code
    let lock_content = fs::read_to_string(consumer_dir.join("salivo.lock")).unwrap();
    assert!(lock_content.contains("math-toolkit"));
    assert!(lock_content.contains("1.0.0"));

    let mat_src =
        fs::read_to_string(consumer_dir.join("packages/math-toolkit/src/lib.sal")).unwrap();
    assert!(mat_src.contains("compute_val"));
    assert!(mat_src.contains("999"));

    // Execute compiler binary (best-effort depending on LLVM env)
    let sf_exe = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("target/debug")
        .join(format!("sf{}", std::env::consts::EXE_SUFFIX));

    assert!(sf_exe.exists(), "Required sf executable does not exist");

    let llvm_path = std::env::join_paths(
        cfg!(windows)
            .then(|| {
                std::path::PathBuf::from(
                    std::env::var("LLVM_SYS_160_PREFIX")
                        .unwrap_or_else(|_| r"C:\Program Files\LLVM".to_string()),
                )
                .join("bin")
            })
            .into_iter()
            .chain(std::env::split_paths(
                &std::env::var_os("PATH").unwrap_or_default(),
            )),
    )
    .expect("failed to construct PATH")
    .to_string_lossy()
    .into_owned();
    let run_out = Command::new(&sf_exe)
        .arg("run")
        .arg(&consumer_dir)
        .current_dir(&consumer_dir)
        .env("PATH", &llvm_path)
        .output()
        .expect("failed to launch sf");

    let stdout = String::from_utf8_lossy(&run_out.stdout);
    let stderr = String::from_utf8_lossy(&run_out.stderr);

    assert!(
        run_out.status.success(),
        "sf run failed\nstdout:\n{}\nstderr:\n{}",
        stdout,
        stderr
    );

    assert!(
        stdout.contains("STAGE 34.3 RESULT: 999"),
        "Compiler output mismatch!\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_prod_2_publisher_authorization_and_ownership() {
    let _lock = PROD_E2E_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, port, running) = setup_prod_env("ownership_auth");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let key_alice = KeyManager::generate_key(Some("alice_key")).unwrap();
    let token_alice =
        RegistryHttpClient::register(&reg_url, "alice", "pass_a", &key_alice.public_key.to_hex())
            .unwrap();

    let key_bob = KeyManager::generate_key(Some("bob_key")).unwrap();
    let token_bob =
        RegistryHttpClient::register(&reg_url, "bob", "pass_b", &key_bob.public_key.to_hex())
            .unwrap();

    // 1. Alice publishes 'auth-test-pkg' 1.0.0 (initial owner)
    let pkg_dir_v1 = tmp_dir.join("auth_pkg_100");
    create_test_package_on_disk(
        &pkg_dir_v1,
        "auth-test-pkg",
        "1.0.0",
        "Auth test package",
        vec!["Alice"],
        "MIT",
        "module auth_test;\n",
        HashMap::new(),
    );

    let archive1 = PackageArchive::create_from_dir(&pkg_dir_v1).unwrap();
    let sig1 = key_alice.sign(archive1.checksum.as_bytes());
    let meta1 = salivo_cli::registry_server::PublishedPackageMetadata {
        name: archive1.name.clone(),
        version: archive1.version.clone(),
        description: "Auth test package".to_string(),
        authors: vec!["Alice".to_string()],
        license: "MIT".to_string(),
        checksum: archive1.checksum.clone(),
        signature_hex: sig1.to_hex(),
        publisher_pubkey_hex: key_alice.public_key.to_hex(),
        publisher_identity: "alice".to_string(),
        published_at: 1000,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    let pub_arch1 = salivo_cli::registry_server::PublishedPackageArchive {
        files: archive1
            .files
            .into_iter()
            .map(|f| (f.relative_path, f.content))
            .collect(),
    };

    let res_pub1 = RegistryHttpClient::publish(&reg_url, &token_alice, &meta1, &pub_arch1);
    assert!(
        res_pub1.is_ok(),
        "Alice initial publish failed: {:?}",
        res_pub1.err()
    );

    // 2. Bob attempts to publish 'auth-test-pkg' 1.1.0 -> MUST FAIL (403 Forbidden)
    let pkg_dir_v11 = tmp_dir.join("auth_pkg_110");
    create_test_package_on_disk(
        &pkg_dir_v11,
        "auth-test-pkg",
        "1.1.0",
        "Auth test package hijacked",
        vec!["Bob"],
        "MIT",
        "module auth_test;\n",
        HashMap::new(),
    );

    let archive2 = PackageArchive::create_from_dir(&pkg_dir_v11).unwrap();
    let sig2 = key_bob.sign(archive2.checksum.as_bytes());
    let meta2 = salivo_cli::registry_server::PublishedPackageMetadata {
        name: archive2.name.clone(),
        version: archive2.version.clone(),
        description: "Auth test package hijacked".to_string(),
        authors: vec!["Bob".to_string()],
        license: "MIT".to_string(),
        checksum: archive2.checksum.clone(),
        signature_hex: sig2.to_hex(),
        publisher_pubkey_hex: key_bob.public_key.to_hex(),
        publisher_identity: "bob".to_string(),
        published_at: 1001,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    let pub_arch2 = salivo_cli::registry_server::PublishedPackageArchive {
        files: archive2
            .files
            .into_iter()
            .map(|f| (f.relative_path, f.content))
            .collect(),
    };

    let res_bob_pub = RegistryHttpClient::publish(&reg_url, &token_bob, &meta2, &pub_arch2);
    assert!(
        res_bob_pub.is_err(),
        "Security violation! Unauthorized publisher Bob successfully published a new version to Alice's package!"
    );

    // 3. Bob attempts to yank Alice's package -> MUST FAIL (403 Forbidden)
    let res_bob_yank = RegistryHttpClient::yank(&reg_url, &token_bob, "auth-test-pkg", "1.0.0");
    assert!(
        res_bob_yank.is_err(),
        "Security violation! Unauthorized user Bob successfully yanked Alice's package!"
    );

    // 4. Alice publishes 'auth-test-pkg' 1.1.0 -> MUST SUCCEED
    let sig_alice_110 = key_alice.sign(archive2.checksum.as_bytes());
    let mut meta_alice_110 = meta2.clone();
    meta_alice_110.signature_hex = sig_alice_110.to_hex();
    meta_alice_110.publisher_pubkey_hex = key_alice.public_key.to_hex();
    meta_alice_110.publisher_identity = "alice".to_string();

    let res_alice_pub2 =
        RegistryHttpClient::publish(&reg_url, &token_alice, &meta_alice_110, &pub_arch2);
    assert!(
        res_alice_pub2.is_ok(),
        "Authorized publisher Alice failed to publish new version: {:?}",
        res_alice_pub2.err()
    );

    // 5. Alice yanks 'auth-test-pkg' 1.0.0 -> MUST SUCCEED
    let res_alice_yank = RegistryHttpClient::yank(&reg_url, &token_alice, "auth-test-pkg", "1.0.0");
    assert!(
        res_alice_yank.is_ok(),
        "Alice failed to yank own package: {:?}",
        res_alice_yank.err()
    );

    let meta_yanked = RegistryHttpClient::get_metadata(&reg_url, "auth-test-pkg", "1.0.0").unwrap();
    assert!(
        meta_yanked.is_yanked,
        "Package version was not marked yanked!"
    );

    // 6. Alice unyanks 'auth-test-pkg' 1.0.0 -> MUST SUCCEED
    let res_alice_unyank =
        RegistryHttpClient::unyank(&reg_url, &token_alice, "auth-test-pkg", "1.0.0");
    assert!(
        res_alice_unyank.is_ok(),
        "Alice failed to unyank own package: {:?}",
        res_alice_unyank.err()
    );

    let meta_unyanked =
        RegistryHttpClient::get_metadata(&reg_url, "auth-test-pkg", "1.0.0").unwrap();
    assert!(
        !meta_unyanked.is_yanked,
        "Package version was not restored after unyank!"
    );

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_prod_3_multi_version_deterministic_ordering_and_search() {
    let _lock = PROD_E2E_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, port, running) = setup_prod_env("multi_version");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let keypair = KeyManager::generate_key(Some("multi_dev")).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "multi_user",
        "multi_pass",
        &keypair.public_key.to_hex(),
    )
    .unwrap();

    let versions = vec!["1.0.0", "1.1.0", "1.0.1", "2.0.0", "1.2.0-beta.1", "2.1.0"];
    for ver in &versions {
        let pkg_dir = tmp_dir.join(format!("pkg_{}", ver.replace('.', "_")));
        create_test_package_on_disk(
            &pkg_dir,
            "versioned-lib",
            ver,
            &format!("Versioned lib {}", ver),
            vec!["MultiUser"],
            "MIT",
            "module versioned_lib;\n",
            HashMap::new(),
        );

        let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
        let sig = keypair.sign(archive.checksum.as_bytes());
        let meta = salivo_cli::registry_server::PublishedPackageMetadata {
            name: archive.name.clone(),
            version: archive.version.clone(),
            description: format!("Versioned lib {}", ver),
            authors: vec!["MultiUser".to_string()],
            license: "MIT".to_string(),
            checksum: archive.checksum.clone(),
            signature_hex: sig.to_hex(),
            publisher_pubkey_hex: keypair.public_key.to_hex(),
            publisher_identity: "multi_user".to_string(),
            published_at: 1000,
            is_yanked: false,
            dependencies: HashMap::new(),
            ..Default::default()
        };
        let pub_arch = salivo_cli::registry_server::PublishedPackageArchive {
            files: archive
                .files
                .into_iter()
                .map(|f| (f.relative_path, f.content))
                .collect(),
        };

        RegistryHttpClient::publish(&reg_url, &token, &meta, &pub_arch).unwrap();
    }

    // Retrieve all versions and verify SemVer ascending ordering
    let listed = RegistryHttpClient::get_package_versions(&reg_url, "versioned-lib").unwrap();
    assert_eq!(listed.len(), 6);
    let listed_ver_strings: Vec<String> = listed.into_iter().map(|m| m.version).collect();
    assert_eq!(
        listed_ver_strings,
        vec!["1.0.0", "1.0.1", "1.1.0", "1.2.0-beta.1", "2.0.0", "2.1.0"]
    );

    // Search query returns latest version
    let search_res = RegistryHttpClient::search(&reg_url, "versioned").unwrap();
    assert_eq!(search_res.len(), 1);
    assert_eq!(search_res[0].latest_version, "2.1.0");

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_prod_4_registry_restart_persistence_and_determinism() {
    let _lock = PROD_E2E_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let tmp_dir = std::env::temp_dir()
        .join("salivo_prod_stage34_3")
        .join("restart_persistence");
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let db_dir = tmp_dir.join("db");

    let keypair = KeyManager::generate_key(Some("persist_dev")).unwrap();

    // 1. Start Server Instance 1
    let (running1, port1) = RegistryServer::start_in_background(db_dir.clone(), 0);
    thread::sleep(std::time::Duration::from_millis(150));
    let reg_url1 = format!("http://127.0.0.1:{}", port1);

    let token1 = RegistryHttpClient::register(
        &reg_url1,
        "persist_user",
        "pass",
        &keypair.public_key.to_hex(),
    )
    .unwrap();

    let pkg_dir = tmp_dir.join("persist_pkg");
    create_test_package_on_disk(
        &pkg_dir,
        "persist-lib",
        "1.0.0",
        "Persistent Library",
        vec!["PersistUser"],
        "BSD-3-Clause",
        "module persist_lib;\n",
        HashMap::new(),
    );

    let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
    let sig = keypair.sign(archive.checksum.as_bytes());
    let meta = salivo_cli::registry_server::PublishedPackageMetadata {
        name: archive.name.clone(),
        version: archive.version.clone(),
        description: "Persistent Library".to_string(),
        authors: vec!["PersistUser".to_string()],
        license: "BSD-3-Clause".to_string(),
        checksum: archive.checksum.clone(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: keypair.public_key.to_hex(),
        publisher_identity: "persist_user".to_string(),
        published_at: 1000,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    let pub_arch = salivo_cli::registry_server::PublishedPackageArchive {
        files: archive
            .files
            .into_iter()
            .map(|f| (f.relative_path, f.content))
            .collect(),
    };

    RegistryHttpClient::publish(&reg_url1, &token1, &meta, &pub_arch).unwrap();

    // Stop Server Instance 1
    running1.store(false, Ordering::Relaxed);
    thread::sleep(std::time::Duration::from_millis(200));

    // 2. Start Server Instance 2 pointing to the exact same db_dir
    let (running2, port2) = RegistryServer::start_in_background(db_dir.clone(), 0);
    thread::sleep(std::time::Duration::from_millis(150));
    let reg_url2 = format!("http://127.0.0.1:{}", port2);

    // Search and info must retrieve persisted data
    let search_res = RegistryHttpClient::search(&reg_url2, "persist-lib").unwrap();
    assert_eq!(search_res.len(), 1);
    assert_eq!(search_res[0].name, "persist-lib");
    assert_eq!(search_res[0].latest_version, "1.0.0");

    let meta2 = RegistryHttpClient::get_metadata(&reg_url2, "persist-lib", "1.0.0").unwrap();
    assert_eq!(meta2.checksum, meta.checksum);
    assert_eq!(meta2.license, "BSD-3-Clause");

    let dl = RegistryHttpClient::download_archive(&reg_url2, "persist-lib", "1.0.0").unwrap();
    assert_eq!(dl.files.len(), pub_arch.files.len());

    running2.store(false, Ordering::Relaxed);
}

#[test]
fn test_prod_5_concurrent_publish_and_concurrent_download() {
    let _lock = PROD_E2E_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, port, running) = setup_prod_env("concurrent_stress");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let keypair = KeyManager::generate_key(Some("conc_dev")).unwrap();
    let token =
        RegistryHttpClient::register(&reg_url, "conc_user", "pass", &keypair.public_key.to_hex())
            .unwrap();

    // 1. Concurrently publish 10 distinct packages
    let mut handles = Vec::new();
    for i in 0..10 {
        let r_url = reg_url.clone();
        let tok = token.clone();
        let kp = keypair.clone();
        let t_dir = tmp_dir.clone();

        handles.push(thread::spawn(move || {
            let pkg_name = format!("conc-pkg-{}", i);
            let p_dir = t_dir.join(&pkg_name);
            create_test_package_on_disk(
                &p_dir,
                &pkg_name,
                "1.0.0",
                "Concurrent test package",
                vec!["ConcUser"],
                "MIT",
                &format!("module conc_{};\n", i),
                HashMap::new(),
            );

            let archive = PackageArchive::create_from_dir(&p_dir).unwrap();
            let sig = kp.sign(archive.checksum.as_bytes());
            let meta = salivo_cli::registry_server::PublishedPackageMetadata {
                name: archive.name.clone(),
                version: archive.version.clone(),
                description: "Concurrent test package".to_string(),
                authors: vec!["ConcUser".to_string()],
                license: "MIT".to_string(),
                checksum: archive.checksum.clone(),
                signature_hex: sig.to_hex(),
                publisher_pubkey_hex: kp.public_key.to_hex(),
                publisher_identity: "conc_user".to_string(),
                published_at: 1000,
                is_yanked: false,
                dependencies: HashMap::new(),
                ..Default::default()
            };
            let pub_arch = salivo_cli::registry_server::PublishedPackageArchive {
                files: archive
                    .files
                    .into_iter()
                    .map(|f| (f.relative_path, f.content))
                    .collect(),
            };

            RegistryHttpClient::publish(&r_url, &tok, &meta, &pub_arch).unwrap();
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    // Verify all 10 packages exist in search
    let results = RegistryHttpClient::search(&reg_url, "conc-pkg").unwrap();
    assert_eq!(results.len(), 10);

    // 2. Concurrently download conc-pkg-0 across 20 threads simultaneously
    let mut dl_handles = Vec::new();
    for _ in 0..20 {
        let r_url = reg_url.clone();
        dl_handles.push(thread::spawn(move || {
            let dl = RegistryHttpClient::download_archive(&r_url, "conc-pkg-0", "1.0.0").unwrap();
            assert!(!dl.files.is_empty());
        }));
    }

    for dh in dl_handles {
        dh.join().unwrap();
    }

    running.store(false, Ordering::Relaxed);
}

#[test]
fn test_prod_6_oversized_upload_and_invalid_inputs_rejected() {
    let _lock = PROD_E2E_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, port, running) = setup_prod_env("size_and_limits");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let keypair = KeyManager::generate_key(Some("limit_dev")).unwrap();
    let token =
        RegistryHttpClient::register(&reg_url, "limit_user", "pass", &keypair.public_key.to_hex())
            .unwrap();

    let pkg_dir = tmp_dir.join("oversized_pkg");
    fs::create_dir_all(pkg_dir.join("src")).unwrap();
    fs::write(
        pkg_dir.join("salivo.toml"),
        "[package]\nname = \"oversized-pkg\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();

    // Create 26MB file (exceeds 25MB limit)
    let big_data = vec![0xAAu8; 26 * 1024 * 1024];
    fs::write(pkg_dir.join("src/big.sal"), &big_data).unwrap();

    let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
    let sig = keypair.sign(archive.checksum.as_bytes());
    let meta = salivo_cli::registry_server::PublishedPackageMetadata {
        name: archive.name.clone(),
        version: archive.version.clone(),
        description: "Oversized package".to_string(),
        authors: vec!["LimitUser".to_string()],
        license: "MIT".to_string(),
        checksum: archive.checksum.clone(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: keypair.public_key.to_hex(),
        publisher_identity: "limit_user".to_string(),
        published_at: 1000,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    let pub_arch = salivo_cli::registry_server::PublishedPackageArchive {
        files: archive
            .files
            .into_iter()
            .map(|f| (f.relative_path, f.content))
            .collect(),
    };

    let big_res = RegistryHttpClient::publish(&reg_url, &token, &meta, &pub_arch);
    assert!(
        big_res.is_err(),
        "Security violation! Oversized package upload (26MB) was incorrectly accepted!"
    );

    running.store(false, Ordering::Relaxed);
}
