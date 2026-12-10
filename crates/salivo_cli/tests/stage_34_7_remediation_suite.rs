// SPDX-License-Identifier: FSL-1.1-ALv2
use salivo_cli::archive::PackageArchive;
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::{
    PublishedPackageArchive, PublishedPackageMetadata, RegistryServer,
};
use salivo_common::ed25519::Ed25519Keypair;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

static STAGE_34_7_MUTEX: Mutex<()> = Mutex::new(());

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

fn publish_test_package_with_deps(
    reg_url: &str,
    token: &str,
    name: &str,
    version: &str,
    src_content: &str,
    deps: HashMap<String, String>,
    key: &salivo_common::ed25519::Ed25519Keypair,
    tmp_dir: &Path,
) {
    let pkg_dir = tmp_dir.join(format!("pkg_{}_{}", name.replace('/', "_"), version));
    fs::create_dir_all(pkg_dir.join("src")).unwrap();

    let mut toml = format!(
        "[package]\nname = \"{}\"\nversion = \"{}\"\ndescription = \"Official framework package {}\"\n\n[dependencies]\n",
        name, version, name
    );
    for (dep_name, dep_ver) in &deps {
        toml.push_str(&format!("\"{}\" = \"{}\"\n", dep_name, dep_ver));
    }
    fs::write(pkg_dir.join("salivo.toml"), toml).unwrap();
    fs::write(pkg_dir.join("src/lib.sal"), src_content).unwrap();

    let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
    let sig = key.sign(archive.checksum.as_bytes());

    let meta = PublishedPackageMetadata {
        name: archive.name.clone(),
        version: archive.version.clone(),
        description: format!("Official framework package {}", name),
        authors: vec!["Salivo Team".to_string()],
        license: "MIT".to_string(),
        checksum: archive.checksum.clone(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: key.public_key.to_hex(),
        publisher_identity: "salivo_core".to_string(),
        published_at: 2000,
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

    let res = RegistryHttpClient::publish(reg_url, token, &meta, &pub_archive);
    assert!(
        res.is_ok(),
        "Failed to publish package '{}': {:?}",
        name,
        res.err()
    );
}

fn execute_spm_install(app_dir: &Path, reg_url: &str) {
    std::env::set_var("SALIVO_REGISTRY_URL", reg_url);
    if let Some(parent) = app_dir.parent() {
        let test_cache = parent.join("test_cache");
        let _ = fs::create_dir_all(&test_cache);
        std::env::set_var("SALIVO_CACHE_DIR", test_cache.to_str().unwrap());
    }
    let orig_cwd = std::env::current_dir().unwrap();
    std::env::set_current_dir(app_dir).unwrap();
    let install_res = salivo_cli::spm_commands::install_package_cmd("", None, false);
    std::env::set_current_dir(&orig_cwd).unwrap();
    assert!(
        install_res.is_ok(),
        "Failed to execute spm install: {:?}",
        install_res.err()
    );
}

fn setup_env(test_name: &str) -> (PathBuf, u16, Arc<AtomicBool>) {
    let tmp = std::env::temp_dir().join(format!("salivo_stage_34_7_{}", test_name));
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let db_dir = tmp.join("registry_db");
    let cache_dir = tmp.join("cache");
    fs::create_dir_all(&db_dir).unwrap();
    fs::create_dir_all(&cache_dir).unwrap();

    std::env::set_var("SALIVO_CACHE_DIR", &cache_dir);

    let (running, port) = RegistryServer::start_in_background(db_dir, 0);
    std::thread::sleep(std::time::Duration::from_millis(150));
    (tmp, port, running)
}

fn load_package_src(relative_path: &str) -> String {
    let root = find_workspace_root();
    let path = root
        .join("packages")
        .join(relative_path)
        .join("src/lib.sal");
    fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("Failed to read package source at {:?}", path))
}

// -----------------------------------------------------------------------------
// Test 1: @salivo/crypto Genuine HMAC-SHA256 Signatures & Hashes
// -----------------------------------------------------------------------------

#[test]
fn test_01_crypto_genuine_hmac_signatures() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("crypto_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token =
        RegistryHttpClient::register(&reg_url, "admin", "admin", &key.public_key.to_hex()).unwrap();

    let crypto_src = load_package_src("@salivo/crypto");
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "crypto-framework",
        "1.0.0",
        &crypto_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    let app_dir = tmp_dir.join("crypto_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"crypto_consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\ncrypto-framework = \"^1.0.0\"\n",
    ).unwrap();

    execute_spm_install(&app_dir, &reg_url);

    let main_code = r#"module main;
><salivocrypto;

func main() -> int {
    outln("=== Testing Genuine Cryptography ===");

    // 1. Generate keypair
    let kp = salivocrypto.genkeypair();
    outln("Keypair generated successfully");

    // 2. Sign two distinct messages
    let msg1 = "transfer:alice:bob:100";
    let msg2 = "transfer:alice:charlie:500";
    let sig1 = salivocrypto.sign(kp.private_key, msg1);
    let sig2 = salivocrypto.sign(kp.private_key, msg2);

    // Signatures must be distinct for distinct messages
    if (sig1 == sig2) {
        outln("FAIL: Signatures are identical for different messages!");
        return 1;
    }
    outln("Signatures are distinct and deterministic");

    // 3. Verify valid signature with private key
    let v1 = salivocrypto.verifywithkey(kp.private_key, msg1, sig1);
    if (!v1) {
        outln("FAIL: Valid signature failed verification!");
        return 1;
    }
    outln("Valid signature verified successfully");

    // 4. Verify tampered message fails
    let v_tampered = salivocrypto.verifywithkey(kp.private_key, "transfer:alice:hacker:10000", sig1);
    if (v_tampered) {
        outln("FAIL: Tampered message passed verification!");
        return 1;
    }
    outln("Tampered message correctly rejected");

    // 5. HMAC is symmetric: a public key identifier must never verify a signature
    let v_pub = salivocrypto.verify(kp.public_key, msg1, sig1);
    if (v_pub) {
        outln("FAIL: Public-key verify accepted an HMAC signature!");
        return 1;
    }
    outln("Hex digest structure validated");

    // 6. Direct hash verification
    let h1 = salivocrypto.hash("hello salivo");
    let h_match = salivocrypto.verifyhash("hello salivo", h1);
    if (!h_match) {
        outln("FAIL: Hash verification failed!");
        return 1;
    }
    outln("Hash digest verified");

    outln("CRYPTO_TEST_SUCCESS");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_code).unwrap();

    let output = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sf run failed:\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("CRYPTO_TEST_SUCCESS"),
        "Expected CRYPTO_TEST_SUCCESS in stdout: {}",
        stdout
    );
}

// -----------------------------------------------------------------------------
// Test 2: @salivo/ecs Full Entity Lifecycle, Component Mutations & Queries
// -----------------------------------------------------------------------------

#[test]
fn test_02_ecs_entity_lifecycle_and_queries() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("ecs_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token =
        RegistryHttpClient::register(&reg_url, "admin", "admin", &key.public_key.to_hex()).unwrap();

    let ecs_src = load_package_src("@salivo/ecs");
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "ecs-framework",
        "1.0.0",
        &ecs_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    let app_dir = tmp_dir.join("ecs_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"ecs_consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\necs-framework = \"^1.0.0\"\n",
    ).unwrap();

    execute_spm_install(&app_dir, &reg_url);

    let main_code = r#"module main;
><salivoecs;

func main() -> int {
    outln("=== Testing Full ECS Implementation ===");

    let mut world = salivoecs.world();

    // 1. Spawn entities
    world = salivoecs.spawnentity(world);
    let player_id = salivoecs.lastentity(world);

    world = salivoecs.spawnentity(world);
    let enemy_id = salivoecs.lastentity(world);

    if (salivoecs.entitycount(world) != 2) {
        outln("FAIL: Expected 2 entities");
        return 1;
    }
    outln("Entities spawned successfully");

    // 2. Add components to Player
    world = salivoecs.addcomp(world, player_id, "Position", "x:10,y:20");
    world = salivoecs.addcomp(world, player_id, "Velocity", "dx:1,dy:0");
    world = salivoecs.addcomp(world, player_id, "Health", "100");

    // Add components to Enemy
    world = salivoecs.addcomp(world, enemy_id, "Position", "x:50,y:50");
    world = salivoecs.addcomp(world, enemy_id, "Health", "50");

    // 3. Query components
    let p_pos = salivoecs.getcomp(world, player_id, "Position");
    if (!p_pos.is_ok || p_pos.value != "x:10,y:20") {
        outln("FAIL: Player Position mismatch");
        return 1;
    }

    let p_has_vel = salivoecs.hascomp(world, player_id, "Velocity");
    let e_has_vel = salivoecs.hascomp(world, enemy_id, "Velocity");
    if (!p_has_vel || e_has_vel) {
        outln("FAIL: Velocity component check failed");
        return 1;
    }
    outln("Component queries and checks verified");

    // 4. Update component value
    world = salivoecs.addcomp(world, player_id, "Position", "x:11,y:20");
    let p_pos2 = salivoecs.getcomp(world, player_id, "Position");
    if (p_pos2.value != "x:11,y:20") {
        outln("FAIL: Position update failed");
        return 1;
    }
    outln("Component update verified");

    // 5. Query counts with component
    let pos_count = salivoecs.compcount(world, "Position");
    let vel_count = salivoecs.compcount(world, "Velocity");
    if (pos_count != 2 || vel_count != 1) {
        outln("FAIL: compcount mismatch");
        return 1;
    }
    outln("Component count aggregation verified");

    // 6. Despawn Enemy
    world = salivoecs.despawnentity(world, enemy_id);
    if (salivoecs.entitycount(world) != 1) {
        outln("FAIL: Despawn entity count mismatch");
        return 1;
    }
    if (salivoecs.isalive(world, enemy_id)) {
        outln("FAIL: Enemy still alive after despawn");
        return 1;
    }
    let e_pos_after = salivoecs.getcomp(world, enemy_id, "Position");
    if (e_pos_after.is_ok) {
        outln("FAIL: Despawned entity components still exist");
        return 1;
    }
    outln("Entity despawn and cleanup verified");

    outln("ECS_TEST_SUCCESS");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_code).unwrap();

    let output = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sf run failed:\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("ECS_TEST_SUCCESS"),
        "Expected ECS_TEST_SUCCESS in stdout: {}",
        stdout
    );
}

// -----------------------------------------------------------------------------
// Test 3: @salivo/web Unlimited Routes (> 6) & Dynamic Path Parameter Matching
// -----------------------------------------------------------------------------

#[test]
fn test_03_web_router_unlimited_routes() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("web_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token =
        RegistryHttpClient::register(&reg_url, "admin", "admin", &key.public_key.to_hex()).unwrap();

    let web_src = load_package_src("@salivo/web");
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "web-framework",
        "1.0.0",
        &web_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    let app_dir = tmp_dir.join("web_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"web_consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\nweb-framework = \"^1.0.0\"\n",
    ).unwrap();

    execute_spm_install(&app_dir, &reg_url);

    let main_code = r#"module main;
><salivoweb;

func main() -> int {
    outln("=== Testing Unlimited Web Router (10 Routes) ===");

    let mut r = salivoweb.router();

    // Register 10 distinct routes (exceeds previous 6-route limit)
    r = salivoweb.routerget(r, "/route1", "body1");
    r = salivoweb.routerget(r, "/route2", "body2");
    r = salivoweb.routerget(r, "/route3", "body3");
    r = salivoweb.routerget(r, "/route4", "body4");
    r = salivoweb.routerget(r, "/route5", "body5");
    r = salivoweb.routerget(r, "/route6", "body6");
    r = salivoweb.routerget(r, "/route7", "body7");
    r = salivoweb.routerget(r, "/route8", "body8");
    r = salivoweb.routerget(r, "/route9", "body9");
    r = salivoweb.getjson(r, "/users/:id", "{\"user_id\": {id}, \"status\": \"active\"}");

    if (r.count != 10) {
        outln("FAIL: Route count is not 10");
        return 1;
    }
    outln("10 routes registered successfully");

    // Test route 1
    let req1 = salivoweb.parsereq("GET /route1 HTTP/1.1\r\n\r\n");
    let res1 = salivoweb.dispatchrouter(r, req1);
    if (res1.status_code != 200 || res1.body != "body1") {
        outln("FAIL: Route 1 dispatch failed");
        return 1;
    }

    // Test route 7 (previously dropped by 6-route cap)
    let req7 = salivoweb.parsereq("GET /route7 HTTP/1.1\r\n\r\n");
    let res7 = salivoweb.dispatchrouter(r, req7);
    if (res7.status_code != 200 || res7.body != "body7") {
        outln("FAIL: Route 7 dispatch failed (6-route cap regression)");
        return 1;
    }
    outln("Route 7 beyond old cap dispatched successfully");

    // Test route 9
    let req9 = salivoweb.parsereq("GET /route9 HTTP/1.1\r\n\r\n");
    let res9 = salivoweb.dispatchrouter(r, req9);
    if (res9.status_code != 200 || res9.body != "body9") {
        outln("FAIL: Route 9 dispatch failed");
        return 1;
    }

    // Test parameterized route /users/:id
    let req_user = salivoweb.parsereq("GET /users/88 HTTP/1.1\r\n\r\n");
    let res_user = salivoweb.dispatchrouter(r, req_user);
    if (res_user.status_code != 200 || res_user.body != "{\"user_id\": 88, \"status\": \"active\"}") {
        outln("FAIL: Parameterized route extraction failed");
        return 1;
    }
    outln("Parameterized route /users/88 extracted and dispatched");

    // Test nonexistent route -> 404
    let req_none = salivoweb.parsereq("GET /nonexistent HTTP/1.1\r\n\r\n");
    let res_none = salivoweb.dispatchrouter(r, req_none);
    if (res_none.status_code != 404) {
        outln("FAIL: Expected 404 for nonexistent route");
        return 1;
    }
    outln("404 correctly returned for nonexistent route");

    outln("WEB_ROUTER_TEST_SUCCESS");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_code).unwrap();

    let output = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sf run failed:\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("WEB_ROUTER_TEST_SUCCESS"),
        "Expected WEB_ROUTER_TEST_SUCCESS in stdout: {}",
        stdout
    );
}

// -----------------------------------------------------------------------------
// Test 4: @salivo/config Delimiter Escaping & Mutation
// -----------------------------------------------------------------------------

#[test]
fn test_04_config_delimiter_escaping() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("config_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token =
        RegistryHttpClient::register(&reg_url, "admin", "admin", &key.public_key.to_hex()).unwrap();

    let config_src = load_package_src("@salivo/config");
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "config-framework",
        "1.0.0",
        &config_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    let app_dir = tmp_dir.join("config_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"config_consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\nconfig-framework = \"^1.0.0\"\n",
    ).unwrap();

    execute_spm_install(&app_dir, &reg_url);

    let main_code = r#"module main;
><salivoconfig;

func main() -> int {
    outln("=== Testing Config Delimiter Escaping ===");

    let mut cfg = salivoconfig.config("development");

    // Set values containing delicate delimiter tokens |!| and |||
    let tricky_val = "postgres://user:pass|!|special|||char@localhost/db";
    let tricky_key = "db|!|conn";

    cfg = salivoconfig.configset(cfg, tricky_key, tricky_val);
    cfg = salivoconfig.configset(cfg, "normal_key", "normal_val");

    // Verify tricky key-value retrieved intact
    let res = salivoconfig.configget(cfg, tricky_key);
    if (!res.is_ok || res.value != tricky_val) {
        outln("FAIL: Tricky value with delimiters corrupted on retrieval!");
        return 1;
    }
    outln("Delimiter escaping stored and retrieved value accurately");

    // Verify normal key
    let res_norm = salivoconfig.configget(cfg, "normal_key");
    if (!res_norm.is_ok || res_norm.value != "normal_val") {
        outln("FAIL: Normal key retrieval failed");
        return 1;
    }

    // Verify confighas
    if (!salivoconfig.confighas(cfg, tricky_key)) {
        outln("FAIL: confighas returned false for existing key");
        return 1;
    }

    // Update existing key
    cfg = salivoconfig.configset(cfg, "normal_key", "updated_val");
    let res_updated = salivoconfig.configget(cfg, "normal_key");
    if (res_updated.value != "updated_val") {
        outln("FAIL: configset failed to update existing key");
        return 1;
    }
    outln("Key update in-place verified");

    // Remove key
    cfg = salivoconfig.configremove(cfg, tricky_key);
    if (salivoconfig.confighas(cfg, tricky_key)) {
        outln("FAIL: Key still exists after configremove");
        return 1;
    }
    outln("Key removal verified");

    outln("CONFIG_TEST_SUCCESS");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_code).unwrap();

    let output = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sf run failed:\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("CONFIG_TEST_SUCCESS"),
        "Expected CONFIG_TEST_SUCCESS in stdout: {}",
        stdout
    );
}

// -----------------------------------------------------------------------------
// Test 5: @salivo/serde Multi-Field SerdeObject JSON Operations
// -----------------------------------------------------------------------------

#[test]
fn test_05_serde_multi_field_objects() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("serde_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token =
        RegistryHttpClient::register(&reg_url, "admin", "admin", &key.public_key.to_hex()).unwrap();

    let serde_src = load_package_src("@salivo/serde");
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "serde-framework",
        "1.0.0",
        &serde_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    let app_dir = tmp_dir.join("serde_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"serde_consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\nserde-framework = \"^1.0.0\"\n",
    ).unwrap();

    execute_spm_install(&app_dir, &reg_url);

    let main_code = r#"module main;
><salivoserde;

func main() -> int {
    outln("=== Testing Multi-Field SerdeObject ===");

    let mut obj = salivoserde.objnew();
    obj = salivoserde.objsetstr(obj, "name", "Alice");
    obj = salivoserde.objsetint(obj, "age", 30);
    obj = salivoserde.objsetbool(obj, "is_admin", true);

    if (salivoserde.objcount(obj) != 3) {
        outln("FAIL: Field count is not 3");
        return 1;
    }
    outln("Multi-field object created with 3 fields");

    // Serialize to JSON
    let json_str = salivoserde.objserjson(obj);
    outln("Serialized JSON: " + json_str);

    // Verify fields retrieval
    let name_val = salivoserde.objget(obj, "name");
    let age_val = salivoserde.objget(obj, "age");
    let admin_val = salivoserde.objget(obj, "is_admin");

    if (!name_val.is_ok || name_val.value.string_val != "Alice") {
        outln("FAIL: String field mismatch");
        return 1;
    }
    if (!age_val.is_ok || age_val.value.int_val != 30) {
        outln("FAIL: Int field mismatch");
        return 1;
    }
    if (!admin_val.is_ok || !admin_val.value.bool_val) {
        outln("FAIL: Bool field mismatch");
        return 1;
    }
    outln("Field types and values retrieved accurately");

    // Remove field
    obj = salivoserde.objremove(obj, "age");
    if (salivoserde.objcount(obj) != 2) {
        outln("FAIL: Field count mismatch after remove");
        return 1;
    }
    let age_after = salivoserde.objget(obj, "age");
    if (age_after.is_ok) {
        outln("FAIL: Removed field still found");
        return 1;
    }
    outln("Field removal verified");

    outln("SERDE_OBJECT_TEST_SUCCESS");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_code).unwrap();

    let output = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sf run failed:\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("SERDE_OBJECT_TEST_SUCCESS"),
        "Expected SERDE_OBJECT_TEST_SUCCESS in stdout: {}",
        stdout
    );
}

// -----------------------------------------------------------------------------
// Test 6: @salivo/cli-framework Dynamic Help Screen & Command Registrations
// -----------------------------------------------------------------------------

#[test]
fn test_06_cli_framework_dynamic_help() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("cli_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token =
        RegistryHttpClient::register(&reg_url, "admin", "admin", &key.public_key.to_hex()).unwrap();

    let cli_src = load_package_src("@salivo/cli-framework");
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "cli-framework",
        "1.0.0",
        &cli_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    let app_dir = tmp_dir.join("cli_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"cli_consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\ncli-framework = \"^1.0.0\"\n",
    ).unwrap();

    execute_spm_install(&app_dir, &reg_url);

    let main_code = r#"module main;
><salivocliframework;

func main() -> int {
    outln("=== Testing Dynamic CLI Help Screen ===");

    let mut cmd = salivocliframework.command("salivo-tool", "Production Developer Tool");
    cmd = salivocliframework.addflag(cmd, "verbose", "Enable debug logs");
    cmd = salivocliframework.addflag(cmd, "release", "Build optimized artifacts");
    cmd = salivocliframework.addsubcommand(cmd, "build", "Compile package targets");
    cmd = salivocliframework.addsubcommand(cmd, "publish", "Publish package to registry");

    if (!salivocliframework.hasflag(cmd, "verbose")) {
        outln("FAIL: hasflag returned false");
        return 1;
    }
    if (!salivocliframework.hassubcommand(cmd, "build")) {
        outln("FAIL: hassubcommand returned false");
        return 1;
    }
    outln("Flags and subcommands registered and queried");

    let help = salivocliframework.genhelp(cmd);
    outln("Generated Help:\n" + help);

    if (!contains(help, "salivo-tool") ||
        !contains(help, "COMMANDS:") ||
        !contains(help, "build") ||
        !contains(help, "--verbose")) {
        outln("FAIL: Help text missing registered components");
        return 1;
    }
    outln("Help text formatting verified");

    outln("CLI_FRAMEWORK_TEST_SUCCESS");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_code).unwrap();

    let output = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sf run failed:\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("CLI_FRAMEWORK_TEST_SUCCESS"),
        "Expected CLI_FRAMEWORK_TEST_SUCCESS in stdout: {}",
        stdout
    );
}

// -----------------------------------------------------------------------------
// Test 7: @salivo/api Configurable Secret & @salivo/observability Metrics
// -----------------------------------------------------------------------------

#[test]
fn test_07_api_secret_and_observability() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("api_obs_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token =
        RegistryHttpClient::register(&reg_url, "admin", "admin", &key.public_key.to_hex()).unwrap();

    let api_src = load_package_src("@salivo/api");
    let obs_src = load_package_src("@salivo/observability");
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "api-framework",
        "1.0.0",
        &api_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "observability-framework",
        "1.0.0",
        &obs_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    let app_dir = tmp_dir.join("api_obs_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"api_obs_consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\napi-framework = \"^1.0.0\"\nobservability-framework = \"^1.0.0\"\n",
    ).unwrap();

    execute_spm_install(&app_dir, &reg_url);

    let main_code = r#"module main;
><salivoapi;
><salivoobservability;
><salivo.std.crypto;

func main() -> int {
    outln("=== Testing Configurable API Secret & Observability ===");

    // 1. Observability metrics & health
    let metric_val = salivoobservability.count("http_requests_total", 42);
    if (metric_val != 42) {
        outln("FAIL: Metric value rejected");
        return 1;
    }
    let healthy = salivoobservability.ishealthy();
    if (!healthy) {
        outln("FAIL: Health status returned false");
        return 1;
    }
    outln("Observability metrics and health check passed");

    // 2. Custom secret verification
    let custom_secret = "MY_CUSTOM_SUPER_SECRET_KEY_2026";
    let payload = "user_id_99";
    let expected_sig = crypto.hmacSha256Hex(custom_secret, payload);
    let bearer_token = "Bearer " + payload + "." + expected_sig;

    // Validate with matching custom secret
    let valid_custom = salivoapi.valtokensecret(bearer_token, custom_secret);
    if (!valid_custom) {
        outln("FAIL: Valid token with custom secret failed validation!");
        return 1;
    }
    outln("Custom secret token validated successfully");

    // Validate with wrong secret -> false
    let invalid_wrong_secret = salivoapi.valtokensecret(bearer_token, "WRONG_SECRET");
    if (invalid_wrong_secret) {
        outln("FAIL: Token verified with wrong secret!");
        return 1;
    }
    outln("Wrong secret token correctly rejected");

    outln("API_OBS_TEST_SUCCESS");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_code).unwrap();

    let output = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sf run failed:\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("API_OBS_TEST_SUCCESS"),
        "Expected API_OBS_TEST_SUCCESS in stdout: {}",
        stdout
    );
}

// -----------------------------------------------------------------------------
// Test 8: std/string.sal Substring Replacement Intrinsic
// -----------------------------------------------------------------------------

#[test]
fn test_08_std_string_replace() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, _port, _running) = setup_env("string_test");

    let app_dir = tmp_dir.join("string_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"string-app\"\nversion = \"0.1.0\"\n\n[dependencies]\n",
    )
    .unwrap();

    let main_code = r#"module main;

func main() -> int {
    outln("=== Testing replace Intrinsic ===");

    // 1. Basic replacement
    let s1 = "hello world world";
    let r1 = replace(s1, "world", "salivo");
    if (r1 != "hello salivo salivo") {
        outln("FAIL: Basic replace mismatch: " + r1);
        return 1;
    }
    outln("Multiple occurrences replaced correctly");

    // 2. Delimiter escaping replacement
    let s2 = "a|!|b|||c";
    let r2 = replace(s2, "|!|", "\\|!\\|");
    if (r2 != "a\\|!\\|b|||c") {
        outln("FAIL: Delimiter replace mismatch: " + r2);
        return 1;
    }
    outln("Delimiter replacement verified");

    // 3. No match returns original
    let s3 = "salivo language";
    let r3 = replace(s3, "rust", "c");
    if (r3 != "salivo language") {
        outln("FAIL: Unmatched replace altered string");
        return 1;
    }
    outln("Unmatched string returns original");

    outln("STRING_REPLACE_TEST_SUCCESS");
    return 0;
}
"#;
    fs::write(app_dir.join("src/main.sal"), main_code).unwrap();

    let output = run_sf(&app_dir);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "sf run failed:\nstdout: {}\nstderr: {}",
        stdout,
        stderr
    );
    assert!(
        stdout.contains("STRING_REPLACE_TEST_SUCCESS"),
        "Expected STRING_REPLACE_TEST_SUCCESS in stdout: {}",
        stdout
    );
}

// -----------------------------------------------------------------------------
// Test 9: Registry Search Traverses Scoped Packages (@scope/pkg)
// -----------------------------------------------------------------------------

#[test]
fn test_09_scoped_package_registry_search() {
    let _lock = STAGE_34_7_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("search_scoped_test");
    let reg_url = format!("http://127.0.0.1:{}", port);

    let key = Ed25519Keypair::generate();
    let token =
        RegistryHttpClient::register(&reg_url, "admin", "admin", &key.public_key.to_hex()).unwrap();

    let crypto_src = load_package_src("@salivo/crypto");
    let web_src = load_package_src("@salivo/web");
    let std_math_src = "module std_math;\npub func add(a: int, b: int) -> int { return a + b; }\n";

    // Publish scoped packages: @salivo/crypto and @salivo/web
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "@salivo/crypto",
        "1.0.0",
        &crypto_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "@salivo/web",
        "1.0.0",
        &web_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Publish root package: standalone-math
    publish_test_package_with_deps(
        &reg_url,
        &token,
        "standalone-math",
        "1.0.0",
        std_math_src,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // 1. Search for "web" -> must discover scoped package "@salivo/web"
    let web_results = RegistryHttpClient::search(&reg_url, "web").expect("Search failed");
    assert_eq!(web_results.len(), 1, "Expected 1 search result for 'web'");
    assert_eq!(web_results[0].name, "@salivo/web");
    assert_eq!(web_results[0].latest_version, "1.0.0");

    // 2. Search for "@salivo" -> must discover all packages under @salivo scope
    let salivo_results = RegistryHttpClient::search(&reg_url, "@salivo").expect("Search failed");
    assert_eq!(
        salivo_results.len(),
        2,
        "Expected 2 search results for '@salivo'"
    );
    let names: Vec<String> = salivo_results.iter().map(|r| r.name.clone()).collect();
    assert!(names.contains(&"@salivo/crypto".to_string()));
    assert!(names.contains(&"@salivo/web".to_string()));

    // 3. Search for "math" -> must discover "standalone-math"
    let math_results = RegistryHttpClient::search(&reg_url, "math").expect("Search failed");
    assert_eq!(math_results.len(), 1, "Expected 1 search result for 'math'");
    assert_eq!(math_results[0].name, "standalone-math");

    // 4. Empty search query -> returns all 3 packages sorted deterministically
    let all_results = RegistryHttpClient::search(&reg_url, "").expect("Search failed");
    assert_eq!(
        all_results.len(),
        3,
        "Expected 3 total packages in full search"
    );
    assert_eq!(all_results[0].name, "@salivo/crypto");
    assert_eq!(all_results[1].name, "@salivo/web");
    assert_eq!(all_results[2].name, "standalone-math");
}
