// SPDX-License-Identifier: FSL-1.1-ALv2
#[path = "common/stage3_compiler.rs"]
mod stage3_compiler;
use salivo_cli::archive::{ArchiveFile, PackageArchive};
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::{
    PublishedPackageArchive, PublishedPackageMetadata, RegistryServer,
};
use salivo_cli::resolver::resolve_workspace_dependencies;
use salivo_cli::spm_commands::build_package_in_dir;
use salivo_common::ed25519::Ed25519Keypair;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

static STAGE_34_6_MUTEX: Mutex<()> = Mutex::new(());

fn find_workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn find_sf_executable() -> PathBuf {
    let ws = find_workspace_root();
    let exe = ws
        .join("target/debug")
        .join(format!("sf{}", std::env::consts::EXE_SUFFIX));
    if exe.exists() {
        return exe;
    }
    let nix = ws.join("target/debug/sf");
    if nix.exists() {
        return nix;
    }
    exe
}

fn run_sf(app_dir: &Path) -> std::process::Output {
    let sf_exe = find_sf_executable();
    assert!(sf_exe.exists(), "sf.exe compiler binary must exist");
    let ws_root = find_workspace_root();
    let std_dir = ws_root.join("std");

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

    let mut cmd = Command::new(&sf_exe);
    cmd.arg("run")
        .arg(app_dir)
        .current_dir(app_dir)
        .env("SALIVO_STD_PATH", &std_dir)
        .env("PATH", &llvm_path);

    if let Ok(cache_dir) = std::env::var("SALIVO_CACHE_DIR") {
        cmd.env("SALIVO_CACHE_DIR", cache_dir);
    }
    if let Ok(reg_url) = std::env::var("SALIVO_REGISTRY_URL") {
        cmd.env("SALIVO_REGISTRY_URL", reg_url);
    }

    cmd.output().expect("Failed to launch sf compiler")
}

fn setup_env(test_name: &str) -> (PathBuf, u16, Arc<AtomicBool>) {
    let tmp_dir = std::env::temp_dir()
        .join("salivo_stage_34_6_suite")
        .join(test_name);
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let db_dir = tmp_dir.join("db");
    let (running, port) = RegistryServer::start_in_background(db_dir, 0);
    std::thread::sleep(std::time::Duration::from_millis(150));

    (tmp_dir, port, running)
}

#[allow(clippy::too_many_arguments)]
fn publish_package_helper(
    reg_url: &str,
    token: &str,
    name: &str,
    version: &str,
    src_content: &str,
    deps: HashMap<String, String>,
    key: &Ed25519Keypair,
    tmp_dir: &Path,
    extra_files: Vec<(String, Vec<u8>)>,
) -> Result<(), salivo_cli::diagnostics::CompilerError> {
    let safe_name = name.replace(['/', '@'], "_");
    let pkg_dir = tmp_dir.join(format!("pkg_{}_{}", safe_name, version));
    fs::create_dir_all(pkg_dir.join("src")).unwrap();

    let mut toml = format!(
        "[package]\nname = \"{}\"\nversion = \"{}\"\ndescription = \"Package {}\"\n\n[dependencies]\n",
        name, version, name
    );
    for (dep_name, dep_ver) in &deps {
        toml.push_str(&format!("\"{}\" = \"{}\"\n", dep_name, dep_ver));
    }
    fs::write(pkg_dir.join("salivo.toml"), toml).unwrap();
    fs::write(pkg_dir.join("src/lib.sal"), src_content).unwrap();

    let mut archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
    for (fpath, fcontent) in extra_files {
        archive.files.push(ArchiveFile {
            relative_path: fpath,
            content: fcontent,
        });
    }

    // Recompute checksum if extra files were injected
    let mut hasher = salivo_common::sha256::Sha256::new();
    let mut sorted = archive.files.clone();
    sorted.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    for f in &sorted {
        let pb = f.relative_path.as_bytes();
        hasher.update(&(pb.len() as u64).to_be_bytes());
        hasher.update(pb);
        hasher.update(&(f.content.len() as u64).to_be_bytes());
        hasher.update(&f.content);
    }
    let checksum = format!("sha256:{}", hasher.finalize());

    let sig = key.sign(checksum.as_bytes());

    let meta = PublishedPackageMetadata {
        name: name.to_string(),
        version: version.to_string(),
        description: format!("Package {}", name),
        authors: vec!["Salivo Author".to_string()],
        license: "MIT".to_string(),
        checksum,
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: key.public_key.to_hex(),
        publisher_identity: "developer".to_string(),
        published_at: 2026,
        is_yanked: false,
        dependencies: deps,
        ..Default::default()
    };

    let pub_archive = PublishedPackageArchive {
        files: archive
            .files
            .into_iter()
            .map(|f| (f.relative_path, f.content))
            .collect(),
    };

    RegistryHttpClient::publish(reg_url, token, &meta, &pub_archive)
}

#[test]
fn test_01_telemetry_health_and_stats_endpoint() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("test_01_telemetry");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // 1. Check health
    let health = RegistryHttpClient::get_health(&reg_url).expect("Failed to get health");
    assert_eq!(health.status, "healthy");
    assert_eq!(health.database, "connected");
    assert_eq!(health.redis, "not_configured");
    assert_eq!(health.storage, "connected");
    assert_eq!(health.worker_queue, "inline");

    // 2. Check initial stats
    let stats1 = RegistryHttpClient::get_stats(&reg_url).expect("Failed to get stats");
    assert_eq!(stats1.total_packages, 0);
    assert_eq!(stats1.total_versions, 0);
    assert_eq!(stats1.active_publishers, 0);
    assert_eq!(stats1.total_downloads, 0);

    // 3. Register three users: Alice (publisher), Bob (maintainer), Charlie (owner)
    let kp_alice = Ed25519Keypair::generate();
    let token_alice = RegistryHttpClient::register(
        &reg_url,
        "alice_telemetry",
        "secret123",
        &kp_alice.public_key.to_hex(),
    )
    .expect("Failed to register alice");

    let kp_bob = Ed25519Keypair::generate();
    let token_bob = RegistryHttpClient::register(
        &reg_url,
        "bob_telemetry",
        "secret123",
        &kp_bob.public_key.to_hex(),
    )
    .expect("Failed to register bob");

    let kp_charlie = Ed25519Keypair::generate();
    let _token_charlie = RegistryHttpClient::register(
        &reg_url,
        "charlie_telemetry",
        "secret123",
        &kp_charlie.public_key.to_hex(),
    )
    .expect("Failed to register charlie");

    // Before publishing, registered users exist but active_publishers must be 0
    let stats_pre =
        RegistryHttpClient::get_stats(&reg_url).expect("Failed to get pre-publish stats");
    assert_eq!(stats_pre.active_publishers, 0);

    // Alice publishes "telemetry-pkg" v1.0.0
    publish_package_helper(
        &reg_url,
        &token_alice,
        "telemetry-pkg",
        "1.0.0",
        "pub fn run() -> int { return 42; }",
        HashMap::new(),
        &kp_alice,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Failed to publish");

    // Check stats updated: active_publishers must be 1 (only Alice published)
    let stats_after_pub =
        RegistryHttpClient::get_stats(&reg_url).expect("Failed to get stats after publish");
    assert_eq!(stats_after_pub.total_packages, 1);
    assert_eq!(stats_after_pub.total_versions, 1);
    assert_eq!(stats_after_pub.active_publishers, 1);
    assert_eq!(stats_after_pub.total_downloads, 0);

    // 4. Governance addition: Alice adds Bob as Maintainer, and Charlie as Owner
    RegistryHttpClient::add_package_owner(
        &reg_url,
        &token_alice,
        "telemetry-pkg",
        "bob_telemetry",
        "maintainer",
    )
    .expect("Add Bob as maintainer");
    RegistryHttpClient::add_package_owner(
        &reg_url,
        &token_alice,
        "telemetry-pkg",
        "charlie_telemetry",
        "owner",
    )
    .expect("Add Charlie as owner");

    // CRITICAL: active_publishers MUST STILL BE 1 because neither Bob nor Charlie have published any packages!
    let stats_gov =
        RegistryHttpClient::get_stats(&reg_url).expect("Failed to get stats after adding owners");
    assert_eq!(
        stats_gov.active_publishers, 1,
        "active_publishers must count actual publishers, not merely package owners/maintainers"
    );

    // 5. Bob now publishes a separate package "bob-lib" v1.0.0
    publish_package_helper(
        &reg_url,
        &token_bob,
        "bob-lib",
        "1.0.0",
        "pub fn run_bob() -> int { return 100; }",
        HashMap::new(),
        &kp_bob,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Bob publish bob-lib");

    // Now active_publishers must be 2 (Alice and Bob have published; Charlie has not)
    let stats_after_bob =
        RegistryHttpClient::get_stats(&reg_url).expect("Failed to get stats after bob publish");
    assert_eq!(stats_after_bob.total_packages, 2);
    assert_eq!(stats_after_bob.total_versions, 2);
    assert_eq!(stats_after_bob.active_publishers, 2);

    // 6. Download package archive and verify download counter increments
    let downloaded_archive =
        RegistryHttpClient::download_archive(&reg_url, "telemetry-pkg", "1.0.0")
            .expect("Download package archive");
    assert!(!downloaded_archive.files.is_empty());

    let stats3 =
        RegistryHttpClient::get_stats(&reg_url).expect("Failed to get stats after download");
    assert_eq!(stats3.total_downloads, 1);
    assert_eq!(stats3.active_publishers, 2);
}

#[test]
fn test_02_auth_whoami_and_role_resolution() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (_tmp_dir, port, _running) = setup_env("test_02_whoami");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // 1. Unauthenticated whoami fails
    let unauth = RegistryHttpClient::whoami(&reg_url, "invalid_token");
    assert!(unauth.is_err());

    // 2. Register first user (root admin bootstrap)
    let kp_root = Ed25519Keypair::generate();
    let token_root = RegistryHttpClient::register(
        &reg_url,
        "root_admin",
        "pass123",
        &kp_root.public_key.to_hex(),
    )
    .expect("Failed to register root");

    let who_root = RegistryHttpClient::whoami(&reg_url, &token_root).expect("Failed whoami root");
    assert_eq!(who_root.username, "root_admin");
    assert_eq!(who_root.role, "Admin");

    // 3. Register second user (standard developer)
    let kp = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(&reg_url, "alice", "pass123", &kp.public_key.to_hex())
        .expect("Failed to register");

    let who = RegistryHttpClient::whoami(&reg_url, &token).expect("Failed whoami");
    assert_eq!(who.username, "alice");
    assert_eq!(who.role, "Developer");
    assert_eq!(who.pubkeys, vec![kp.public_key.to_hex()]);

    // 4. Non-admin attempting to promote user via HTTP endpoint -> 403 Forbidden
    let unauth_promote =
        RegistryHttpClient::update_user_role(&reg_url, &token, "alice", "SecurityOfficer");
    assert!(
        unauth_promote.is_err(),
        "Standard developer cannot update user roles"
    );

    // 5. Admin promotes user to SecurityOfficer via real HTTP endpoint
    RegistryHttpClient::update_user_role(&reg_url, &token_root, "alice", "SecurityOfficer")
        .expect("Admin update user role via HTTP API");

    let who_sec = RegistryHttpClient::whoami(&reg_url, &token).expect("Failed whoami 2");
    assert_eq!(who_sec.role, "SecurityOfficer");
}

#[test]
fn test_03_multi_owner_and_maintainer_governance() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (tmp_dir, port, _running) = setup_env("test_03_multi_owner");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // Register User A (Alice) and User B (Bob) and User C (Charlie)
    let kp_a = Ed25519Keypair::generate();
    let token_a =
        RegistryHttpClient::register(&reg_url, "alice_own", "pass123", &kp_a.public_key.to_hex())
            .expect("Alice register");

    let kp_b = Ed25519Keypair::generate();
    let token_b =
        RegistryHttpClient::register(&reg_url, "bob_own", "pass123", &kp_b.public_key.to_hex())
            .expect("Bob register");

    let kp_c = Ed25519Keypair::generate();
    let _token_c = RegistryHttpClient::register(
        &reg_url,
        "charlie_own",
        "pass123",
        &kp_c.public_key.to_hex(),
    )
    .expect("Charlie register");

    // Alice publishes v1.0.0
    publish_package_helper(
        &reg_url,
        &token_a,
        "gov-lib",
        "1.0.0",
        "pub fn v() -> int { return 1; }",
        HashMap::new(),
        &kp_a,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Alice publish v1.0.0");

    // Bob attempts to publish v1.1.0 -> 403 Forbidden
    let bob_pub_fail = publish_package_helper(
        &reg_url,
        &token_b,
        "gov-lib",
        "1.1.0",
        "pub fn v() -> int { return 2; }",
        HashMap::new(),
        &kp_b,
        &tmp_dir,
        Vec::new(),
    );
    assert!(
        bob_pub_fail.is_err(),
        "Unauthorized user Bob must not be able to publish"
    );

    // Alice adds Bob as Maintainer
    RegistryHttpClient::add_package_owner(&reg_url, &token_a, "gov-lib", "bob_own", "maintainer")
        .expect("Add Bob as maintainer");

    // Now Bob publishes v1.1.0 -> Success
    publish_package_helper(
        &reg_url,
        &token_b,
        "gov-lib",
        "1.1.0",
        "pub fn v() -> int { return 2; }",
        HashMap::new(),
        &kp_b,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Bob publish v1.1.0 as maintainer");

    // Maintainer Bob attempts to add Charlie as owner -> 403 Forbidden
    let bob_add_c = RegistryHttpClient::add_package_owner(
        &reg_url,
        &token_b,
        "gov-lib",
        "charlie_own",
        "owner",
    );
    assert!(
        bob_add_c.is_err(),
        "Maintainer must not be allowed to add package owners"
    );

    // Maintainer Bob attempts to remove Owner Alice -> 403 Forbidden
    let bob_remove_alice =
        RegistryHttpClient::remove_package_owner(&reg_url, &token_b, "gov-lib", "alice_own");
    assert!(
        bob_remove_alice.is_err(),
        "Maintainer must not be allowed to remove package owner"
    );

    // Maintainer Bob removes himself (self-removal) -> Success
    RegistryHttpClient::remove_package_owner(&reg_url, &token_b, "gov-lib", "bob_own")
        .expect("Maintainer can remove themselves from package");

    // Bob can no longer publish v1.2.0
    let bob_pub_fail2 = publish_package_helper(
        &reg_url,
        &token_b,
        "gov-lib",
        "1.2.0",
        "pub fn v() -> int { return 3; }",
        HashMap::new(),
        &kp_b,
        &tmp_dir,
        Vec::new(),
    );
    assert!(
        bob_pub_fail2.is_err(),
        "Removed user Bob must not be able to publish"
    );

    // Alice attempts to remove herself (the last owner) -> Must fail
    let remove_last =
        RegistryHttpClient::remove_package_owner(&reg_url, &token_a, "gov-lib", "alice_own");
    assert!(
        remove_last.is_err(),
        "Removing last owner must be rejected to prevent orphaned packages"
    );
}

#[test]
fn test_04_organizations_and_team_namespaces() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (tmp_dir, port, _running) = setup_env("test_04_orgs");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // Register User A (Alice), User B (Bob)
    let kp_a = Ed25519Keypair::generate();
    let token_a =
        RegistryHttpClient::register(&reg_url, "alice_org", "pass123", &kp_a.public_key.to_hex())
            .expect("Alice register");

    let kp_b = Ed25519Keypair::generate();
    let token_b =
        RegistryHttpClient::register(&reg_url, "bob_org", "pass123", &kp_b.public_key.to_hex())
            .expect("Bob register");

    // Alice creates organization "salivolabs"
    let org_info = RegistryHttpClient::create_organization(
        &reg_url,
        &token_a,
        "salivolabs",
        Some("Salivo Labs"),
        Some("Official core team org"),
    )
    .expect("Create organization");
    assert_eq!(org_info.name, "salivolabs");
    assert_eq!(org_info.members.len(), 1);
    assert_eq!(org_info.members[0].username, "alice_org");
    assert_eq!(org_info.members[0].role, "Owner");

    // Alice adds Bob as Member
    RegistryHttpClient::add_org_member(&reg_url, &token_a, "salivolabs", "bob_org", "member")
        .expect("Add Bob as member");

    // Bob (Member) attempts to publish @salivolabs/core -> 403 Forbidden
    let bob_pub_fail = publish_package_helper(
        &reg_url,
        &token_b,
        "@salivolabs/core",
        "1.0.0",
        "pub fn core() -> int { return 100; }",
        HashMap::new(),
        &kp_b,
        &tmp_dir,
        Vec::new(),
    );
    assert!(
        bob_pub_fail.is_err(),
        "Standard member should not have publish permissions on org package"
    );

    // Alice promotes Bob to Admin in org
    RegistryHttpClient::add_org_member(&reg_url, &token_a, "salivolabs", "bob_org", "admin")
        .expect("Promote Bob to admin");

    // Bob now publishes @salivolabs/core -> Success
    publish_package_helper(
        &reg_url,
        &token_b,
        "@salivolabs/core",
        "1.0.0",
        "pub fn core() -> int { return 100; }",
        HashMap::new(),
        &kp_b,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Admin Bob can publish org package");

    // Verify org packages list
    let pkgs =
        RegistryHttpClient::get_org_packages(&reg_url, "salivolabs").expect("Get org packages");
    assert_eq!(pkgs, vec!["@salivolabs/core".to_string()]);

    // Register User Charlie
    let kp_c = Ed25519Keypair::generate();
    let _token_c = RegistryHttpClient::register(
        &reg_url,
        "charlie_org",
        "pass123",
        &kp_c.public_key.to_hex(),
    )
    .expect("Register Charlie");

    // Org Admin Bob attempts to promote Charlie to Owner -> 403 Forbidden
    let admin_promote_owner_fail = RegistryHttpClient::add_org_member(
        &reg_url,
        &token_b,
        "salivolabs",
        "charlie_org",
        "owner",
    );
    assert!(
        admin_promote_owner_fail.is_err(),
        "Org Admin must NOT be allowed to promote members to Owner"
    );

    // Org Admin Bob attempts to remove Owner Alice -> 403 Forbidden
    let admin_remove_owner_fail =
        RegistryHttpClient::remove_org_member(&reg_url, &token_b, "salivolabs", "alice_org");
    assert!(
        admin_remove_owner_fail.is_err(),
        "Org Admin must NOT be allowed to remove an Owner"
    );

    // Org Admin Bob adds Charlie as regular Member -> Success
    RegistryHttpClient::add_org_member(&reg_url, &token_b, "salivolabs", "charlie_org", "member")
        .expect("Org Admin can add regular members");

    // Org Admin Bob removes regular Member Charlie -> Success
    RegistryHttpClient::remove_org_member(&reg_url, &token_b, "salivolabs", "charlie_org")
        .expect("Org Admin can remove regular members");

    // Verify last owner protection in org
    let remove_owner_fail =
        RegistryHttpClient::remove_org_member(&reg_url, &token_a, "salivolabs", "alice_org");
    assert!(
        remove_owner_fail.is_err(),
        "Removing last org owner must be rejected"
    );
}

#[test]
fn test_05_ed25519_key_revocation_lifecycle() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (tmp_dir, port, _running) = setup_env("test_05_key_revocation");
    let reg_url = format!("http://127.0.0.1:{}", port);
    let db_dir = tmp_dir.join("db");

    let kp1 = Ed25519Keypair::generate();
    let kp2 = Ed25519Keypair::generate();

    let token =
        RegistryHttpClient::register(&reg_url, "dev_revoker", "pass123", &kp1.public_key.to_hex())
            .expect("Register dev");

    // Add kp2 to user's registered pubkeys
    {
        let _user_lock = salivo_cli::registry_server::PackageOwners::load(&db_dir);
        let users_file = db_dir.join("users.json");
        let mut users: Vec<salivo_cli::registry_server::RegistryUser> =
            serde_json::from_str(&fs::read_to_string(&users_file).unwrap()).unwrap();
        users[0].pubkeys.push(kp2.public_key.to_hex());
        salivo_cli::registry_server::atomic_write_file(
            &users_file,
            serde_json::to_string_pretty(&users).unwrap().as_bytes(),
        )
        .unwrap();
    }

    // Publish v1.0.0 with Key 1 -> Success
    publish_package_helper(
        &reg_url,
        &token,
        "crypto-module",
        "1.0.0",
        "pub fn init() -> int { return 1; }",
        HashMap::new(),
        &kp1,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Publish with Key 1");

    // Revoke Key 1
    RegistryHttpClient::revoke_key(
        &reg_url,
        &token,
        &kp1.public_key.to_hex(),
        Some("Private key compromised"),
    )
    .expect("Revoke Key 1");

    // Attempt to publish v1.1.0 with revoked Key 1 -> 403 Forbidden
    let revoked_pub = publish_package_helper(
        &reg_url,
        &token,
        "crypto-module",
        "1.1.0",
        "pub fn init() -> int { return 2; }",
        HashMap::new(),
        &kp1,
        &tmp_dir,
        Vec::new(),
    );
    assert!(
        revoked_pub.is_err(),
        "Publishing with revoked key must fail closed"
    );

    // Publish v1.1.0 with valid Key 2 -> Success
    publish_package_helper(
        &reg_url,
        &token,
        "crypto-module",
        "1.1.0",
        "pub fn init() -> int { return 2; }",
        HashMap::new(),
        &kp2,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Publish with valid Key 2");
}

#[test]
fn test_06_malware_and_binary_rejection() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (tmp_dir, port, _running) = setup_env("test_06_malware");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let kp = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "malware_tester",
        "pass123",
        &kp.public_key.to_hex(),
    )
    .expect("Register user");

    // 1. Reject .exe file
    let exe_fail = publish_package_helper(
        &reg_url,
        &token,
        "bad-pkg-1",
        "1.0.0",
        "pub fn safe() -> int { return 0; }",
        HashMap::new(),
        &kp,
        &tmp_dir,
        vec![("bin/trojan.exe".to_string(), vec![0x4D, 0x5A, 0x90, 0x00])],
    );
    assert!(
        exe_fail.is_err(),
        "Must reject .exe file in package archive"
    );

    // 2. Reject .dll file
    let dll_fail = publish_package_helper(
        &reg_url,
        &token,
        "bad-pkg-2",
        "1.0.0",
        "pub fn safe() -> int { return 0; }",
        HashMap::new(),
        &kp,
        &tmp_dir,
        vec![("lib/hook.dll".to_string(), vec![0x4D, 0x5A, 0x90, 0x00])],
    );
    assert!(
        dll_fail.is_err(),
        "Must reject .dll file in package archive"
    );

    // 3. Reject .bat script
    let bat_fail = publish_package_helper(
        &reg_url,
        &token,
        "bad-pkg-3",
        "1.0.0",
        "pub fn safe() -> int { return 0; }",
        HashMap::new(),
        &kp,
        &tmp_dir,
        vec![(
            "scripts/run.bat".to_string(),
            b"@echo off\r\ncalc.exe".to_vec(),
        )],
    );
    assert!(
        bat_fail.is_err(),
        "Must reject .bat file in package archive"
    );

    // 4. Reject path traversal
    let trav_fail = publish_package_helper(
        &reg_url,
        &token,
        "bad-pkg-4",
        "1.0.0",
        "pub fn safe() -> int { return 0; }",
        HashMap::new(),
        &kp,
        &tmp_dir,
        vec![("../../../etc/shadow".to_string(), b"root:x:0:0".to_vec())],
    );
    assert!(
        trav_fail.is_err(),
        "Must reject path traversal in package archive"
    );

    // 5. Allow safe double-dots in filenames that are NOT directory traversal
    let safe_dot_pkg = publish_package_helper(
        &reg_url,
        &token,
        "safe-pkg-dots",
        "1.0.0",
        "pub fn safe() -> int { return 0; }",
        HashMap::new(),
        &kp,
        &tmp_dir,
        vec![(
            "docs/guide..v2.sal".to_string(),
            b"// documentation..v2".to_vec(),
        )],
    );
    assert!(
        safe_dot_pkg.is_ok(),
        "Safe filenames with double dots like 'docs/guide..v2.sal' must be accepted: {:?}",
        safe_dot_pkg
    );

    // 6. Reject normalized inner path traversal
    let inner_trav = publish_package_helper(
        &reg_url,
        &token,
        "bad-pkg-5",
        "1.0.0",
        "pub fn safe() -> int { return 0; }",
        HashMap::new(),
        &kp,
        &tmp_dir,
        vec![("src/../secret.sal".to_string(), b"secret".to_vec())],
    );
    assert!(
        inner_trav.is_err(),
        "Must reject inner component path traversal 'src/../secret.sal'"
    );
}

#[test]
fn test_07_immutable_audit_logging() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (tmp_dir, port, _running) = setup_env("test_07_audit");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // 1. Register root admin
    let kp_root = Ed25519Keypair::generate();
    let token_root = RegistryHttpClient::register(
        &reg_url,
        "root_admin_7",
        "pass123",
        &kp_root.public_key.to_hex(),
    )
    .expect("Register root admin");

    let kp_admin = Ed25519Keypair::generate();
    let token_admin = RegistryHttpClient::register(
        &reg_url,
        "admin_user",
        "pass123",
        &kp_admin.public_key.to_hex(),
    )
    .expect("Register admin");

    // Promote admin_user to Admin via root admin HTTP endpoint
    RegistryHttpClient::update_user_role(&reg_url, &token_root, "admin_user", "Admin")
        .expect("Promote admin_user via HTTP endpoint");

    let kp_dev = Ed25519Keypair::generate();
    let token_dev = RegistryHttpClient::register(
        &reg_url,
        "dev_audited",
        "pass123",
        &kp_dev.public_key.to_hex(),
    )
    .expect("Register dev");

    // Standard dev attempts to read audit logs -> 403 Forbidden
    let dev_audit = RegistryHttpClient::get_audit_logs(&reg_url, &token_dev, None, None);
    assert!(
        dev_audit.is_err(),
        "Developer must not be allowed to inspect registry audit logs"
    );

    // Dev publishes package
    publish_package_helper(
        &reg_url,
        &token_dev,
        "audited-pkg",
        "1.0.0",
        "pub fn val() -> int { return 7; }",
        HashMap::new(),
        &kp_dev,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Publish package");

    // Dev yanks package
    RegistryHttpClient::yank(&reg_url, &token_dev, "audited-pkg", "1.0.0").expect("Yank package");

    // Dev unyanks package
    RegistryHttpClient::unyank(&reg_url, &token_dev, "audited-pkg", "1.0.0")
        .expect("Unyank package");

    // Admin queries audit logs
    let logs = RegistryHttpClient::get_audit_logs(&reg_url, &token_admin, None, None)
        .expect("Admin get audit logs");

    assert!(
        logs.iter()
            .any(|e| e.action == "package.publish" && e.target_id == "audited-pkg"),
        "Must contain package.publish audit log"
    );
    assert!(
        logs.iter()
            .any(|e| e.action == "package.yank" && e.target_id == "audited-pkg"),
        "Must contain package.yank audit log"
    );
    assert!(
        logs.iter()
            .any(|e| e.action == "package.unyank" && e.target_id == "audited-pkg"),
        "Must contain package.unyank audit log"
    );

    // Verify cryptographic hash chaining
    assert!(!logs.is_empty());
    for entry in &logs {
        assert!(
            !entry.prev_hash.is_empty(),
            "Audit log entry must have non-empty prev_hash"
        );
        assert!(
            !entry.entry_hash.is_empty(),
            "Audit log entry must have non-empty entry_hash"
        );
    }

    // Verify cryptographic integrity endpoint
    let verify_res = RegistryHttpClient::verify_audit_logs(&reg_url, &token_admin)
        .expect("Verify audit logs cryptographic chain");
    assert_eq!(
        verify_res.get("verified").and_then(|v| v.as_bool()),
        Some(true),
        "Audit log cryptographic chain must be verified"
    );

    // Filter audit logs by action
    let yank_logs =
        RegistryHttpClient::get_audit_logs(&reg_url, &token_admin, None, Some("package.yank"))
            .expect("Filtered audit logs");
    assert!(!yank_logs.is_empty());
    assert!(yank_logs.iter().all(|e| e.action == "package.yank"));

    // =========================================================================
    // ADVERSARIAL TAMPERING TESTS
    // Verify that any direct file tampering in audit_logs.json is detected!
    // =========================================================================
    let audit_file = tmp_dir.join("db").join("audit_logs.json");
    let original_content = fs::read_to_string(&audit_file).expect("Read audit_logs.json");

    #[derive(serde::Serialize, serde::Deserialize, Clone)]
    struct AuditStoreForTest {
        entries: Vec<serde_json::Value>,
    }

    let parsed_store: AuditStoreForTest =
        serde_json::from_str(&original_content).expect("Parse audit_logs.json");
    assert!(
        parsed_store.entries.len() >= 3,
        "Expected at least 3 audit entries to test tampering"
    );

    // 1. Attack 1: Tampered actor in an entry
    {
        let mut tampered = parsed_store.clone();
        tampered.entries[1]["actor"] = serde_json::json!("malicious_intruder");
        fs::write(
            &audit_file,
            serde_json::to_string_pretty(&tampered).unwrap(),
        )
        .unwrap();

        let res = RegistryHttpClient::verify_audit_logs(&reg_url, &token_admin);
        match res {
            Ok(v) => assert_eq!(
                v.get("verified").and_then(|x| x.as_bool()),
                Some(false),
                "Tampered actor must cause verification failure"
            ),
            Err(e) => {
                // If it returns HTTP 409 conflict, that also proves tamper detection
                assert!(e.to_string().contains("409") || e.to_string().contains("Tamper"));
            }
        }
    }

    // 2. Attack 2: Tampered action in an entry
    {
        let mut tampered = parsed_store.clone();
        tampered.entries[1]["action"] = serde_json::json!("unauthorized.wipe");
        fs::write(
            &audit_file,
            serde_json::to_string_pretty(&tampered).unwrap(),
        )
        .unwrap();

        let res = RegistryHttpClient::verify_audit_logs(&reg_url, &token_admin);
        match res {
            Ok(v) => assert_eq!(
                v.get("verified").and_then(|x| x.as_bool()),
                Some(false),
                "Tampered action must cause verification failure"
            ),
            Err(e) => {
                assert!(e.to_string().contains("409") || e.to_string().contains("Tamper"));
            }
        }
    }

    // 3. Attack 3: Tampered target_id
    {
        let mut tampered = parsed_store.clone();
        tampered.entries[1]["target_id"] = serde_json::json!("compromised-target");
        fs::write(
            &audit_file,
            serde_json::to_string_pretty(&tampered).unwrap(),
        )
        .unwrap();

        let res = RegistryHttpClient::verify_audit_logs(&reg_url, &token_admin);
        match res {
            Ok(v) => assert_eq!(
                v.get("verified").and_then(|x| x.as_bool()),
                Some(false),
                "Tampered target_id must cause verification failure"
            ),
            Err(e) => {
                assert!(e.to_string().contains("409") || e.to_string().contains("Tamper"));
            }
        }
    }

    // 4. Attack 4: Deleted intermediate entry (chain broken)
    {
        let mut tampered = parsed_store.clone();
        tampered.entries.remove(1);
        fs::write(
            &audit_file,
            serde_json::to_string_pretty(&tampered).unwrap(),
        )
        .unwrap();

        let res = RegistryHttpClient::verify_audit_logs(&reg_url, &token_admin);
        match res {
            Ok(v) => assert_eq!(
                v.get("verified").and_then(|x| x.as_bool()),
                Some(false),
                "Deleted log entry must break hash chain"
            ),
            Err(e) => {
                assert!(e.to_string().contains("409") || e.to_string().contains("Tamper"));
            }
        }
    }

    // 5. Attack 5: Reordered entries (swap indices)
    {
        let mut tampered = parsed_store.clone();
        tampered.entries.swap(0, 1);
        fs::write(
            &audit_file,
            serde_json::to_string_pretty(&tampered).unwrap(),
        )
        .unwrap();

        let res = RegistryHttpClient::verify_audit_logs(&reg_url, &token_admin);
        match res {
            Ok(v) => assert_eq!(
                v.get("verified").and_then(|x| x.as_bool()),
                Some(false),
                "Reordered entries must break hash chain"
            ),
            Err(e) => {
                assert!(e.to_string().contains("409") || e.to_string().contains("Tamper"));
            }
        }
    }

    // 6. Restored valid log -> verified == true
    {
        fs::write(&audit_file, &original_content).unwrap();
        let restore_res = RegistryHttpClient::verify_audit_logs(&reg_url, &token_admin)
            .expect("Verify restored audit logs");
        assert_eq!(
            restore_res.get("verified").and_then(|v| v.as_bool()),
            Some(true),
            "Restored audit log must verify cleanly"
        );
    }
}

#[test]
fn test_08_concurrency_and_stress_testing() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (tmp_dir, port, _running) = setup_env("test_08_concurrency");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // 1. Root admin bootstrap
    let kp_root = Ed25519Keypair::generate();
    let token_root = RegistryHttpClient::register(
        &reg_url,
        "root_admin_stress",
        "pass123",
        &kp_root.public_key.to_hex(),
    )
    .expect("Register root admin");

    // 2. Publish base shared package
    let kp_base = Ed25519Keypair::generate();
    let token_base = RegistryHttpClient::register(
        &reg_url,
        "base_stress_user",
        "pass123",
        &kp_base.public_key.to_hex(),
    )
    .expect("Register base user");

    publish_package_helper(
        &reg_url,
        &token_base,
        "stress-lib",
        "1.0.0",
        "pub fn compute() -> int { return 1000; }",
        HashMap::new(),
        &kp_base,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Publish base stress lib");

    let mut handles = Vec::new();

    // Group 1: 4 Threads performing concurrent package publishing (v1.0.0 and v1.1.0)
    for thread_idx in 0..4 {
        let r_url = reg_url.clone();
        let t_dir = tmp_dir.clone();
        let handle = std::thread::spawn(move || {
            let kp = Ed25519Keypair::generate();
            let uname = format!("pub_user_{}", thread_idx);
            let token =
                RegistryHttpClient::register(&r_url, &uname, "pass123", &kp.public_key.to_hex())
                    .expect("Register pub user");

            let pkg_name = format!("stress-pkg-{}", thread_idx);

            // Publish v1.0.0
            publish_package_helper(
                &r_url,
                &token,
                &pkg_name,
                "1.0.0",
                "pub fn run() -> int { return 10; }",
                HashMap::new(),
                &kp,
                &t_dir,
                Vec::new(),
            )
            .expect("Concurrent publish v1.0.0");

            // Publish v1.1.0
            publish_package_helper(
                &r_url,
                &token,
                &pkg_name,
                "1.1.0",
                "pub fn run() -> int { return 11; }",
                HashMap::new(),
                &kp,
                &t_dir,
                Vec::new(),
            )
            .expect("Concurrent publish v1.1.0");
        });
        handles.push(handle);
    }

    // Group 2: 3 Threads performing concurrent owner modifications on stress-lib
    for thread_idx in 0..3 {
        let r_url = reg_url.clone();
        let t_base = token_base.clone();
        let handle = std::thread::spawn(move || {
            let kp = Ed25519Keypair::generate();
            let uname = format!("owner_target_{}", thread_idx);
            let _tok =
                RegistryHttpClient::register(&r_url, &uname, "pass123", &kp.public_key.to_hex())
                    .expect("Register owner target user");

            for _ in 0..3 {
                let add_res = RegistryHttpClient::add_package_owner(
                    &r_url,
                    &t_base,
                    "stress-lib",
                    &uname,
                    "maintainer",
                );
                assert!(
                    add_res.is_ok(),
                    "Concurrent add owner failed: {:?}",
                    add_res
                );

                let rem_res =
                    RegistryHttpClient::remove_package_owner(&r_url, &t_base, "stress-lib", &uname);
                assert!(
                    rem_res.is_ok(),
                    "Concurrent remove owner failed: {:?}",
                    rem_res
                );
            }
        });
        handles.push(handle);
    }

    // Group 3: 3 Threads performing concurrent organization creation and member operations
    for thread_idx in 0..3 {
        let r_url = reg_url.clone();
        let handle = std::thread::spawn(move || {
            let kp_org_owner = Ed25519Keypair::generate();
            let org_owner_name = format!("org_lead_{}", thread_idx);
            let t_org_owner = RegistryHttpClient::register(
                &r_url,
                &org_owner_name,
                "pass123",
                &kp_org_owner.public_key.to_hex(),
            )
            .expect("Register org lead");

            let org_name = format!("stress-org-{}", thread_idx);
            RegistryHttpClient::create_organization(
                &r_url,
                &t_org_owner,
                &org_name,
                Some("Stress Org"),
                Some("Stress testing org"),
            )
            .expect("Concurrent create org");

            let kp_member = Ed25519Keypair::generate();
            let member_name = format!("org_mem_{}", thread_idx);
            let _t_member = RegistryHttpClient::register(
                &r_url,
                &member_name,
                "pass123",
                &kp_member.public_key.to_hex(),
            )
            .expect("Register org member");

            RegistryHttpClient::add_org_member(
                &r_url,
                &t_org_owner,
                &org_name,
                &member_name,
                "admin",
            )
            .expect("Concurrent add org member");

            RegistryHttpClient::remove_org_member(&r_url, &t_org_owner, &org_name, &member_name)
                .expect("Concurrent remove org member");
        });
        handles.push(handle);
    }

    // Group 4: 2 Threads performing concurrent Ed25519 key revocation
    for thread_idx in 0..2 {
        let r_url = reg_url.clone();
        let handle = std::thread::spawn(move || {
            for sub_idx in 0..3 {
                let kp = Ed25519Keypair::generate();
                let uname = format!("key_user_{}_{}", thread_idx, sub_idx);
                let token = RegistryHttpClient::register(
                    &r_url,
                    &uname,
                    "pass123",
                    &kp.public_key.to_hex(),
                )
                .expect("Register key revocation user");

                let rev_res = RegistryHttpClient::revoke_key(
                    &r_url,
                    &token,
                    &kp.public_key.to_hex(),
                    Some("Key rotated during stress test"),
                );
                assert!(
                    rev_res.is_ok(),
                    "Concurrent revoke key failed: {:?}",
                    rev_res
                );
            }
        });
        handles.push(handle);
    }

    // Group 5: 4 Threads performing continuous read queries
    for _ in 0..4 {
        let r_url = reg_url.clone();
        let tok = token_base.clone();
        let handle = std::thread::spawn(move || {
            for _ in 0..10 {
                let h = RegistryHttpClient::get_health(&r_url).unwrap();
                assert_eq!(h.status, "healthy");

                let s = RegistryHttpClient::get_stats(&r_url).unwrap();
                assert!(s.total_packages >= 1);

                let w = RegistryHttpClient::whoami(&r_url, &tok).unwrap();
                assert_eq!(w.username, "base_stress_user");

                let search = RegistryHttpClient::search(&r_url, "stress").unwrap();
                assert!(!search.is_empty());
            }
        });
        handles.push(handle);
    }

    // Join all 16 concurrent threads
    for h in handles {
        h.join()
            .expect("Concurrent stress test worker thread crashed");
    }

    // 3. Cryptographic Audit Chain Integrity Verification under Concurrency
    let verify_res = RegistryHttpClient::verify_audit_logs(&reg_url, &token_root)
        .expect("Verify audit logs cryptographic hash chain");
    assert_eq!(
        verify_res.get("verified").and_then(|v| v.as_bool()),
        Some(true),
        "Audit log cryptographic hash chain must remain completely intact and valid under high concurrency"
    );

    let entries_count = verify_res
        .get("entry_count")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);
    assert!(
        entries_count >= 20,
        "Expected at least 20 audit entries verified, found {}",
        entries_count
    );
}

#[test]
fn test_09_clean_environment_e2e_workflow() {
    stage3_compiler::ensure();
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (tmp_dir, port, _running) = setup_env("test_09_e2e");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // 1. Register publisher and create organization "@salivostd"
    let kp_pub = Ed25519Keypair::generate();
    let token_pub = RegistryHttpClient::register(
        &reg_url,
        "org_publisher",
        "pass123",
        &kp_pub.public_key.to_hex(),
    )
    .expect("Register org publisher");

    RegistryHttpClient::create_organization(
        &reg_url,
        &token_pub,
        "salivostd",
        Some("Salivo Standard Library"),
        Some("Official packages"),
    )
    .expect("Create salivostd org");

    // 2. Publish "@salivostd/math" v1.0.0
    publish_package_helper(
        &reg_url,
        &token_pub,
        "@salivostd/math",
        "1.0.0",
        "module salivo_math;\n\npub func add(int a, int b) -> int { return a + b; }\npub func mul(int a, int b) -> int { return a * b; }\n",
        HashMap::new(),
        &kp_pub,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Publish @salivostd/math");

    // 3. Setup consumer app referencing "@salivostd/math"
    let app_dir = tmp_dir.join("consumer_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();

    let app_toml = r#"[package]
name = "consumer_app"
version = "0.1.0"

[dependencies]
"@salivostd/math" = "^1.0.0"
"#;
    fs::write(app_dir.join("salivo.toml"), app_toml).unwrap();

    let main_sal = r#"module main;
><salivo_math;

func main() -> int {
    let sum = salivo_math.add(20, 22);
    let prod = salivo_math.mul(6, 7);
    if (sum != 42 || prod != 42) {
        outln("FAIL: Math calculations unexpected");
        return 1;
    }
    outln("STAGE 34.6 E2E EXECUTION SUCCESS: MATH RUNTIME VERIFIED (42, 42)");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_sal).unwrap();

    // Set environment variables to point SPM to our test registry and test cache
    let cache_dir = tmp_dir.join("cache");
    std::env::set_var("SALIVO_CACHE_DIR", &cache_dir);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    // 4. Resolve dependencies
    let (graph, lockfile) =
        resolve_workspace_dependencies(&app_dir).expect("Resolve dependencies for consumer app");

    assert!(
        graph.nodes.contains_key("@salivostd/math"),
        "Dependency graph must contain resolved @salivostd/math"
    );

    lockfile
        .save_to_file(&app_dir.join("salivo.lock"))
        .expect("Save lockfile");

    // 5. Build application using build_package_in_dir
    let build_res = build_package_in_dir(
        &app_dir,
        &salivo_cli::spm_commands::BuildOptions {
            release: false,
            reproducible: false,
            direct_minimal_versions: false,
            features: Vec::new(),
            all_features: false,
            no_default_features: false,
            bin: None,
            lib: false,
        },
    );
    assert!(
        build_res.is_ok(),
        "Consumer app must build cleanly with org dependency: {:?}",
        build_res
    );

    // 6. Execute compiled application and verify genuine runtime behavior (registry -> resolver -> build -> runtime)
    let run_out = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    let stderr = String::from_utf8_lossy(&run_out.stderr);
    assert!(
        run_out.status.success(),
        "sf run failed\nstdout:\n{}\nstderr:\n{}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("STAGE 34.6 E2E EXECUTION SUCCESS: MATH RUNTIME VERIFIED (42, 42)"),
        "Expected output not found in stdout:\n{}\nstderr:\n{}",
        stdout,
        stderr
    );
}

#[test]
fn test_10_downloads_persistence_failure_resilience() {
    let _lock = STAGE_34_6_MUTEX.lock().unwrap_or_else(|p| p.into_inner());
    let (tmp_dir, port, _running) = setup_env("test_10_downloads_resilience");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // 1. Register Alice and publish a package
    let kp = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "alice_dl_test",
        "pass123",
        &kp.public_key.to_hex(),
    )
    .expect("Alice register");

    publish_package_helper(
        &reg_url,
        &token,
        "dl-resilience-pkg",
        "1.0.0",
        "pub fn foo() -> int { return 1; }",
        HashMap::new(),
        &kp,
        &tmp_dir,
        Vec::new(),
    )
    .expect("Publish package");

    // 2. Force downloads.json write failure by making downloads.json a directory
    let db_dir = tmp_dir.join("db");
    let dl_file = db_dir.join("downloads.json");
    if dl_file.exists() {
        let _ = fs::remove_file(&dl_file);
    }
    fs::create_dir_all(&dl_file).expect("Create directory blocking downloads.json");

    // 3. Attempt download: must fail with HTTP 500 error because DownloadsStore::increment explicitly propagates failure
    let dl_fail = RegistryHttpClient::download_archive(&reg_url, "dl-resilience-pkg", "1.0.0");
    assert!(
        dl_fail.is_err(),
        "Download must fail when downloads.json persistence fails"
    );

    // 4. Recover by removing the blocking directory
    fs::remove_dir_all(&dl_file).expect("Remove blocking directory");

    // 5. Download now succeeds
    let dl_success = RegistryHttpClient::download_archive(&reg_url, "dl-resilience-pkg", "1.0.0")
        .expect("Download package after recovering downloads persistence");
    assert!(!dl_success.files.is_empty());

    // 6. Verify stats total_downloads is 1
    let stats = RegistryHttpClient::get_stats(&reg_url).expect("Get stats");
    assert_eq!(stats.total_downloads, 1);
}
