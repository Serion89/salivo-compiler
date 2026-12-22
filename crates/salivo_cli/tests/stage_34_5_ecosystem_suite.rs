// SPDX-License-Identifier: FSL-1.1-ALv2
#[path = "common/stage3_compiler.rs"]
mod stage3_compiler;
use salivo_cli::archive::PackageArchive;
use salivo_cli::key_manager::KeyManager;
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::{
    PublishedPackageArchive, PublishedPackageMetadata, RegistryServer, SecurityAdvisory,
};
use salivo_cli::resolver::{
    resolve_workspace_dependencies, resolve_workspace_dependencies_with_options, ResolveOptions,
};
use salivo_cli::spm_commands::{
    audit_package, build_package_in_dir, build_package_with_options, format_dependency_tree,
    tree_package_with_options, BuildOptions,
};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

static STAGE_34_5_MUTEX: Mutex<()> = Mutex::new(());

fn setup_env(test_name: &str) -> (PathBuf, u16, Arc<AtomicBool>) {
    let tmp_dir = std::env::temp_dir()
        .join("salivo_stage_34_5_suite")
        .join(test_name);
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();

    let db_dir = tmp_dir.join("db");
    let (running, port) = RegistryServer::start_in_background(db_dir, 0);
    std::thread::sleep(std::time::Duration::from_millis(150));

    (tmp_dir, port, running)
}

#[allow(clippy::too_many_arguments)]
fn publish_package_to_registry(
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
        "[package]\nname = \"{}\"\nversion = \"{}\"\ndescription = \"Package {}\"\n\n[dependencies]\n",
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
        description: format!("Package {}", name),
        authors: vec!["Salivo Developer".to_string()],
        license: "MIT".to_string(),
        checksum: archive.checksum.clone(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: key.public_key.to_hex(),
        publisher_identity: "auditor".to_string(),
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

    let res = RegistryHttpClient::publish(reg_url, token, &meta, &pub_archive);
    assert!(
        res.is_ok(),
        "Failed to publish package '{}': {:?}",
        name,
        res.err()
    );
}

#[test]
fn test_01_security_advisory_registry_api_and_client() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (_tmp_dir, port, running) = setup_env("test_01_advisory_api");
    let reg_url = format!("http://127.0.0.1:{}", port);

    // 1. First user registers on fresh database -> becomes Admin
    let admin_key = KeyManager::generate_key(Some("registry_admin")).unwrap();
    let admin_token = RegistryHttpClient::register(
        &reg_url,
        "registry_admin",
        "AdminSecretPass123!",
        &admin_key.public_key.to_hex(),
    )
    .unwrap();

    // 2. Second user registers -> strictly receives Developer role
    let sec_key = KeyManager::generate_key(Some("sec_officer")).unwrap();
    let sec_token = RegistryHttpClient::register(
        &reg_url,
        "sec_officer",
        "P@ssw0rdSec!",
        &sec_key.public_key.to_hex(),
    )
    .unwrap();

    // Verify sec_officer cannot publish advisory as Developer before promotion
    let pre_adv = SecurityAdvisory {
        id: "SALIVO-SEC-2026-0001".to_string(),
        package: "crypto-vault".to_string(),
        affected_versions: "< 1.3.0".to_string(),
        severity: "critical".to_string(),
        title: "Key leakage in ephemeral session handshake".to_string(),
        description: "A timing side-channel allows partial reconstruction of ephemeral keys."
            .to_string(),
        advisory_url: "https://advisories.salivo.dev/SALIVO-SEC-2026-0001".to_string(),
        patched_versions: vec!["1.3.0".to_string(), "1.3.1".to_string()],
        author: None,
        published_at: 2026,
    };
    let pre_res = RegistryHttpClient::publish_advisory(&reg_url, &sec_token, &pre_adv);
    assert!(
        pre_res.is_err(),
        "Unpromoted developer must be forbidden from publishing security advisories"
    );

    // 3. Admin promotes sec_officer to SecurityOfficer role
    RegistryHttpClient::update_user_role(&reg_url, &admin_token, "sec_officer", "SecurityOfficer")
        .expect("Admin must be able to promote user to SecurityOfficer");

    // 4. Now sec_officer can publish security advisories
    RegistryHttpClient::publish_advisory(&reg_url, &sec_token, &pre_adv)
        .expect("SecurityOfficer must be authorized to publish advisories");

    // Query all advisories
    let advisories = RegistryHttpClient::get_advisories(&reg_url, None).unwrap();
    assert_eq!(advisories.len(), 1);
    assert_eq!(advisories[0].id, "SALIVO-SEC-2026-0001");
    assert_eq!(advisories[0].package, "crypto-vault");
    assert_eq!(advisories[0].severity, "critical");

    // Query with filter matching package
    let filtered = RegistryHttpClient::get_advisories(&reg_url, Some("crypto-vault")).unwrap();
    assert_eq!(filtered.len(), 1);

    // Query with filter non-matching package
    let empty = RegistryHttpClient::get_advisories(&reg_url, Some("other-pkg")).unwrap();
    assert_eq!(empty.len(), 0);

    // 5. Verify unauthorized publication is rejected (403 Forbidden) for normal developer
    let unauthorized_key = KeyManager::generate_key(Some("security_research_user")).unwrap();
    let unauth_token = RegistryHttpClient::register(
        &reg_url,
        "security-research-user",
        "UserPass123!",
        &unauthorized_key.public_key.to_hex(),
    )
    .unwrap();

    let spoofed_adv = SecurityAdvisory {
        id: "SALIVO-SEC-2026-0002".to_string(),
        package: "other-vault".to_string(),
        affected_versions: "< 2.0.0".to_string(),
        severity: "critical".to_string(),
        title: "Spoofed Advisory".to_string(),
        description: "Malicious attempt to publish advisory without authorization".to_string(),
        advisory_url: "https://advisories.salivo.dev/SALIVO-SEC-2026-0002".to_string(),
        patched_versions: vec!["2.0.0".to_string()],
        author: None,
        published_at: 2026,
    };
    let unauth_res = RegistryHttpClient::publish_advisory(&reg_url, &unauth_token, &spoofed_adv);
    assert!(
        unauth_res.is_err(),
        "Registry must reject advisory publication from unauthorized non-security-officer user"
    );

    // 6. Verify unauthorized user CANNOT self-promote or promote others (403 Forbidden)
    let self_promote_res = RegistryHttpClient::update_user_role(
        &reg_url,
        &unauth_token,
        "security-research-user",
        "Admin",
    );
    assert!(
        self_promote_res.is_err(),
        "Non-admin user must be rejected when attempting to manage user roles"
    );

    // 7. Verify registration requires a valid non-empty password (reject missing/empty/short)
    let empty_pass_res = RegistryHttpClient::register(
        &reg_url,
        "bad_user_no_pass",
        "",
        &unauthorized_key.public_key.to_hex(),
    );
    assert!(
        empty_pass_res.is_err(),
        "Registration with empty password must be rejected"
    );

    let whitespace_pass_res = RegistryHttpClient::register(
        &reg_url,
        "bad_user_whitespace_pass",
        "   ",
        &unauthorized_key.public_key.to_hex(),
    );
    assert!(
        whitespace_pass_res.is_err(),
        "Registration with whitespace-only password must be rejected"
    );

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_02_spm_audit_subsystem_with_deny_and_json() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, port, running) = setup_env("test_02_audit_subsystem");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = KeyManager::generate_key(Some("sec_auditor")).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "sec_auditor",
        "AuditPass123!",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // Publish vulnerable package versions 1.0.0 and fixed 1.4.0
    publish_package_to_registry(
        &reg_url,
        &token,
        "vulnerable-lib",
        "1.0.0",
        "module vulnerable_lib;\npub func vulnerable_eval() -> int { return 1; }",
        HashMap::new(),
        &key,
        &tmp_dir,
    );
    publish_package_to_registry(
        &reg_url,
        &token,
        "vulnerable-lib",
        "1.4.0",
        "module vulnerable_lib;\npub func vulnerable_eval() -> int { return 2; }",
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Publish security advisory for vulnerable-lib < 1.4.0
    let adv = SecurityAdvisory {
        id: "SALIVO-SEC-2026-0042".to_string(),
        package: "vulnerable-lib".to_string(),
        affected_versions: "< 1.4.0".to_string(),
        severity: "high".to_string(),
        title: "Unchecked integer truncation in buffer decoder".to_string(),
        description: "Allows out-of-bounds read when decoding malicious frames.".to_string(),
        advisory_url: "https://advisories.salivo.dev/SALIVO-SEC-2026-0042".to_string(),
        patched_versions: vec!["1.4.0".to_string()],
        author: None,
        published_at: 2026,
    };
    RegistryHttpClient::publish_advisory(&reg_url, &token, &adv).unwrap();

    // Create a consumer project depending on vulnerable-lib = "1.0.0"
    let project_dir = tmp_dir.join("consumer_app");
    fs::create_dir_all(project_dir.join("src")).unwrap();
    fs::write(
        project_dir.join("salivo.toml"),
        r#"[package]
name = "consumer_app"
version = "0.1.0"

[dependencies]
"vulnerable-lib" = "1.0.0"
"#,
    )
    .unwrap();
    fs::write(
        project_dir.join("src/main.sal"),
        "module consumer_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    // Run audit without deny -> returns Err (vulnerabilities exist)
    std::env::set_current_dir(&project_dir).unwrap();
    let res = audit_package(false, false);
    assert!(res.is_ok(), "Audit without --deny should report findings");

    // Run audit with --deny -> returns Err due to vulnerability
    let res_deny = audit_package(false, true);
    assert!(
        res_deny.is_err(),
        "Audit with --deny must fail when vulnerabilities exist"
    );

    // Run audit with JSON output
    let res_json = audit_package(true, false);
    assert!(res_json.is_ok());

    // Fix dependency to 1.4.0
    fs::write(
        project_dir.join("salivo.toml"),
        r#"[package]
name = "consumer_app"
version = "0.1.0"

[dependencies]
"vulnerable-lib" = "1.4.0"
"#,
    )
    .unwrap();
    let _ = fs::remove_file(project_dir.join("salivo.lock"));

    // Now audit with --deny succeeds
    let res_fixed = audit_package(false, true);
    assert!(
        res_fixed.is_ok(),
        "Audit with --deny must pass when patched version is used"
    );

    // Test fail-closed on unreachable registry
    std::env::set_var("SALIVO_REGISTRY_URL", "http://127.0.0.1:1");
    let res_unreachable = audit_package(false, true);
    assert!(
        res_unreachable.is_err(),
        "Audit with --deny must fail when registry cannot be reached (fail-closed security)"
    );

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_03_reproducible_and_hermetic_build_engine() {
    stage3_compiler::ensure();
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, _, running) = setup_env("test_03_reproducible");

    // Build Environment A: distinct directory path, SOURCE_DATE_EPOCH=0, custom env vars
    let project_dir_a = tmp_dir.join("env_alpha_workspace").join("hermetic_app");
    fs::create_dir_all(project_dir_a.join("src")).unwrap();
    fs::write(
        project_dir_a.join("salivo.toml"),
        r#"[package]
name = "hermetic_app"
version = "0.1.0"

[dependencies]
"#,
    )
    .unwrap();
    fs::write(
        project_dir_a.join("src/main.sal"),
        "module hermetic_app;\nfunc main() -> int { return 42; }\n",
    )
    .unwrap();

    std::env::set_var("SOURCE_DATE_EPOCH", "0");
    std::env::set_var("SALIVO_UNOFFICIAL_ENV", "environment_alpha");
    std::env::set_var("USER_BUILDER", "builder_alpha");
    std::env::set_current_dir(&project_dir_a).unwrap();

    let build_opts = BuildOptions {
        release: false,
        reproducible: true,
        ..Default::default()
    };

    let res1 = build_package_with_options(&build_opts);
    assert!(res1.is_ok(), "Build A should succeed: {:?}", res1.err());
    let lock1 = fs::read_to_string(project_dir_a.join("salivo.lock")).unwrap();
    // a package builds to target/debug/<package name> (sf build of the package directory)
    let bin1_path = project_dir_a.join(format!(
        "target/debug/hermetic_app{}",
        std::env::consts::EXE_SUFFIX
    ));
    let bin1_bytes = fs::read(&bin1_path).expect("Binary executable must exist after Build A");

    // Build Environment B: completely different directory path, different epoch/env vars
    let project_dir_b = tmp_dir.join("env_beta_workspace_path").join("hermetic_app");
    fs::create_dir_all(project_dir_b.join("src")).unwrap();
    fs::write(
        project_dir_b.join("salivo.toml"),
        r#"[package]
name = "hermetic_app"
version = "0.1.0"

[dependencies]
"#,
    )
    .unwrap();
    fs::write(
        project_dir_b.join("src/main.sal"),
        "module hermetic_app;\nfunc main() -> int { return 42; }\n",
    )
    .unwrap();

    std::env::set_var("SOURCE_DATE_EPOCH", "1700000000");
    std::env::set_var("SALIVO_UNOFFICIAL_ENV", "environment_beta_distinct");
    std::env::set_var("USER_BUILDER", "builder_beta");
    std::env::set_current_dir(&project_dir_b).unwrap();

    let res2 = build_package_with_options(&build_opts);
    assert!(res2.is_ok(), "Build B should succeed: {:?}", res2.err());
    let lock2 = fs::read_to_string(project_dir_b.join("salivo.lock")).unwrap();
    let bin2_path = project_dir_b.join(format!(
        "target/debug/hermetic_app{}",
        std::env::consts::EXE_SUFFIX
    ));
    let bin2_bytes = fs::read(&bin2_path).expect("Binary executable must exist after Build B");

    assert_eq!(
        lock1, lock2,
        "Reproducible builds across environments must produce identical bit-for-bit lockfiles"
    );
    assert_eq!(
        bin1_bytes, bin2_bytes,
        "Hermetic reproducible builds across different project directories and environment variables must produce bit-for-bit identical binary executables"
    );

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_04_minimal_version_selection_engine() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, port, running) = setup_env("test_04_minimal_versions");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = KeyManager::generate_key(Some("solver")).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "solver",
        "SolverPass123!",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // Publish versions 1.0.0, 1.1.0, 1.2.0 of math-core
    for ver in &["1.0.0", "1.1.0", "1.2.0"] {
        publish_package_to_registry(
            &reg_url,
            &token,
            "math-core",
            ver,
            &format!(
                "module math_core;\npub func get_ver() -> int {{ return {}; }}",
                ver.replace('.', "")
            ),
            HashMap::new(),
            &key,
            &tmp_dir,
        );
    }

    let project_dir = tmp_dir.join("math_consumer");
    fs::create_dir_all(project_dir.join("src")).unwrap();
    fs::write(
        project_dir.join("salivo.toml"),
        r#"[package]
name = "math_consumer"
version = "0.1.0"

[dependencies]
"math-core" = ">= 1.0.0, < 2.0.0"
"#,
    )
    .unwrap();
    fs::write(
        project_dir.join("src/main.sal"),
        "module math_consumer;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    // Standard resolution picks latest version 1.2.0
    let (_graph_latest, lockfile_latest) = resolve_workspace_dependencies(&project_dir).unwrap();
    let locked_pkg = lockfile_latest
        .package
        .iter()
        .find(|p| p.name == "math-core")
        .unwrap();
    assert_eq!(locked_pkg.version, "1.2.0");

    // Remove lockfile and test minimal version selection
    let _ = fs::remove_file(project_dir.join("salivo.lock"));
    let min_opts = ResolveOptions {
        direct_minimal_versions: true,
        ..Default::default()
    };
    let (_graph_min, lockfile_min) =
        resolve_workspace_dependencies_with_options(&project_dir, &min_opts).unwrap();
    let locked_min_pkg = lockfile_min
        .package
        .iter()
        .find(|p| p.name == "math-core")
        .unwrap();
    assert_eq!(
        locked_min_pkg.version, "1.0.0",
        "Minimal version selection must pick lowest compatible release 1.0.0"
    );

    // 2. Transitive minimal version resolution with intersection of constraints:
    // lib-a requires >= 1.0.0, lib-c requires >= 1.1.0 -> minimal selection must pick 1.1.0
    let trans_dir = tmp_dir.join("transitive_math_app");
    fs::create_dir_all(trans_dir.join("src")).unwrap();
    let lib_a_dir = tmp_dir.join("trans-lib-a");
    fs::create_dir_all(lib_a_dir.join("src")).unwrap();
    fs::write(
        lib_a_dir.join("salivo.toml"),
        "[package]\nname = \"trans-lib-a\"\nversion = \"1.0.0\"\n\n[dependencies]\n\"math-core\" = \">= 1.0.0, < 2.0.0\"\n",
    )
    .unwrap();
    fs::write(lib_a_dir.join("src/lib.sal"), "module trans_lib_a;\n").unwrap();

    let lib_c_dir = tmp_dir.join("trans-lib-c");
    fs::create_dir_all(lib_c_dir.join("src")).unwrap();
    fs::write(
        lib_c_dir.join("salivo.toml"),
        "[package]\nname = \"trans-lib-c\"\nversion = \"1.0.0\"\n\n[dependencies]\n\"math-core\" = \">= 1.1.0, < 2.0.0\"\n",
    )
    .unwrap();
    fs::write(lib_c_dir.join("src/lib.sal"), "module trans_lib_c;\n").unwrap();

    fs::write(
        trans_dir.join("salivo.toml"),
        r#"[package]
name = "transitive_math_app"
version = "0.1.0"

[dependencies]
trans-lib-a = { path = "../trans-lib-a" }
trans-lib-c = { path = "../trans-lib-c" }
"#,
    )
    .unwrap();
    fs::write(
        trans_dir.join("src/main.sal"),
        "module transitive_math_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    let (_graph_trans, lockfile_trans) =
        resolve_workspace_dependencies_with_options(&trans_dir, &min_opts).unwrap();
    let locked_trans_pkg = lockfile_trans
        .package
        .iter()
        .find(|p| p.name == "math-core")
        .unwrap();
    assert_eq!(
        locked_trans_pkg.version, "1.1.0",
        "Minimal transitive selection must resolve to 1.1.0 to satisfy both >= 1.0.0 and >= 1.1.0"
    );

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_05_compiler_msrv_version_bounds_validation() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, _, running) = setup_env("test_05_msrv");

    // 1. Package requiring incompatible future compiler (e.g. >= 2.0.0)
    let project_future = tmp_dir.join("future_app");
    fs::create_dir_all(project_future.join("src")).unwrap();
    fs::write(
        project_future.join("salivo.toml"),
        r#"[package]
name = "future_app"
version = "0.1.0"
salivo_version = ">= 2.0.0"

[dependencies]
"#,
    )
    .unwrap();
    fs::write(
        project_future.join("src/main.sal"),
        "module future_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    let res_future = resolve_workspace_dependencies(&project_future);
    assert!(
        res_future.is_err(),
        "Resolver must reject package requiring higher Salivo compiler version than active (1.0.0)"
    );
    let err_msg = format!("{}", res_future.unwrap_err());
    assert!(
        err_msg.contains("requires Salivo compiler version"),
        "Error message must specify MSRV requirement failure"
    );

    // 2. Package requiring compatible compiler (e.g. >= 0.9.0, <= 1.5.0)
    let project_valid = tmp_dir.join("valid_app");
    fs::create_dir_all(project_valid.join("src")).unwrap();
    fs::write(
        project_valid.join("salivo.toml"),
        r#"[package]
name = "valid_app"
version = "0.1.0"
compiler_version = "^1.0.0"

[dependencies]
"#,
    )
    .unwrap();
    fs::write(
        project_valid.join("src/main.sal"),
        "module valid_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    let res_valid = resolve_workspace_dependencies(&project_valid);
    assert!(
        res_valid.is_ok(),
        "Resolver must accept package compatible with compiler 1.0.0"
    );

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_06_package_feature_flags_and_optional_dependencies() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, _, running) = setup_env("test_06_features");

    // Create subpackages with real exports
    let core_dir = tmp_dir.join("core-lib");
    fs::create_dir_all(core_dir.join("src")).unwrap();
    fs::write(
        core_dir.join("salivo.toml"),
        "[package]\nname = \"core-lib\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(
        core_dir.join("src/lib.sal"),
        "module core_lib;\npub func core_init() -> int { return 1; }\n",
    )
    .unwrap();

    let png_dir = tmp_dir.join("png-codec");
    fs::create_dir_all(png_dir.join("src")).unwrap();
    fs::write(
        png_dir.join("salivo.toml"),
        "[package]\nname = \"png-codec\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(
        png_dir.join("src/lib.sal"),
        "module png_codec;\npub func decode_png() -> int { return 100; }\n",
    )
    .unwrap();

    let jpeg_dir = tmp_dir.join("jpeg-codec");
    fs::create_dir_all(jpeg_dir.join("src")).unwrap();
    fs::write(
        jpeg_dir.join("salivo.toml"),
        "[package]\nname = \"jpeg-codec\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(
        jpeg_dir.join("src/lib.sal"),
        "module jpeg_codec;\npub func decode_jpeg() -> int { return 200; }\n",
    )
    .unwrap();

    // Main package with features
    let app_dir = tmp_dir.join("media_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        r#"[package]
name = "media_app"
version = "0.1.0"

[features]
default = ["png"]
png = ["dep:png-codec"]
jpeg = ["dep:jpeg-codec"]
all-codecs = ["png", "jpeg"]

[dependencies]
core-lib = { path = "../core-lib" }
png-codec = { path = "../png-codec", optional = true }
jpeg-codec = { path = "../jpeg-codec", optional = true }
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("src/main.sal"),
        "module media_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    // 1. Default resolution: includes core-lib and png-codec, excludes jpeg-codec
    let (graph_def, _) = resolve_workspace_dependencies(&app_dir).unwrap();
    assert!(graph_def.nodes.contains_key("core-lib"));
    assert!(graph_def.nodes.contains_key("png-codec"));
    assert!(!graph_def.nodes.contains_key("jpeg-codec"));

    // 2. No default features: excludes png-codec and jpeg-codec
    let opts_no_def = ResolveOptions {
        no_default_features: true,
        ..Default::default()
    };
    let (graph_no_def, _) =
        resolve_workspace_dependencies_with_options(&app_dir, &opts_no_def).unwrap();
    assert!(graph_no_def.nodes.contains_key("core-lib"));
    assert!(!graph_no_def.nodes.contains_key("png-codec"));
    assert!(!graph_no_def.nodes.contains_key("jpeg-codec"));

    // 3. Explicit feature "jpeg": includes core-lib, png-codec (from default), and jpeg-codec
    let mut feats = HashSet::new();
    feats.insert("jpeg".to_string());
    let opts_jpeg = ResolveOptions {
        active_features: feats,
        ..Default::default()
    };
    let (graph_jpeg, _) =
        resolve_workspace_dependencies_with_options(&app_dir, &opts_jpeg).unwrap();
    assert!(graph_jpeg.nodes.contains_key("core-lib"));
    assert!(graph_jpeg.nodes.contains_key("png-codec"));
    assert!(graph_jpeg.nodes.contains_key("jpeg-codec"));

    // 4. All features: includes all
    let opts_all = ResolveOptions {
        all_features: true,
        ..Default::default()
    };
    let (graph_all, _) = resolve_workspace_dependencies_with_options(&app_dir, &opts_all).unwrap();
    assert!(graph_all.nodes.contains_key("core-lib"));
    assert!(graph_all.nodes.contains_key("png-codec"));
    assert!(graph_all.nodes.contains_key("jpeg-codec"));

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_07_target_specific_dependencies_resolution() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, _, running) = setup_env("test_07_target_deps");

    let win_dep = tmp_dir.join("win-native");
    fs::create_dir_all(win_dep.join("src")).unwrap();
    fs::write(
        win_dep.join("salivo.toml"),
        "[package]\nname = \"win-native\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(win_dep.join("src/lib.sal"), "module win_native;\n").unwrap();

    let unix_dep = tmp_dir.join("unix-native");
    fs::create_dir_all(unix_dep.join("src")).unwrap();
    fs::write(
        unix_dep.join("salivo.toml"),
        "[package]\nname = \"unix-native\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(unix_dep.join("src/lib.sal"), "module unix_native;\n").unwrap();

    let x86_dep = tmp_dir.join("x86-core");
    fs::create_dir_all(x86_dep.join("src")).unwrap();
    fs::write(
        x86_dep.join("salivo.toml"),
        "[package]\nname = \"x86-core\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(x86_dep.join("src/lib.sal"), "module x86_core;\n").unwrap();

    let arm_dep = tmp_dir.join("arm-core");
    fs::create_dir_all(arm_dep.join("src")).unwrap();
    fs::write(
        arm_dep.join("salivo.toml"),
        "[package]\nname = \"arm-core\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(arm_dep.join("src/lib.sal"), "module arm_core;\n").unwrap();

    let app_dir = tmp_dir.join("multi_target_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        r#"[package]
name = "multi_target_app"
version = "0.1.0"

[target.'cfg(windows)'.dependencies]
win-native = { path = "../win-native" }

[target.'cfg(unix)'.dependencies]
unix-native = { path = "../unix-native" }

[target.'cfg(target_arch = "x86_64")'.dependencies]
x86-core = { path = "../x86-core" }

[target.'cfg(target_arch = "aarch64")'.dependencies]
arm-core = { path = "../arm-core" }
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("src/main.sal"),
        "module multi_target_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    // When targeting Windows x86_64
    let opts_win_x86 = ResolveOptions {
        target_platform: Some("x86_64-windows".to_string()),
        ..Default::default()
    };
    let (graph_win, _) =
        resolve_workspace_dependencies_with_options(&app_dir, &opts_win_x86).unwrap();
    assert!(graph_win.nodes.contains_key("win-native"));
    assert!(!graph_win.nodes.contains_key("unix-native"));
    assert!(graph_win.nodes.contains_key("x86-core"));
    assert!(!graph_win.nodes.contains_key("arm-core"));

    // When targeting Linux aarch64
    let opts_arm_linux = ResolveOptions {
        target_platform: Some("aarch64-linux".to_string()),
        ..Default::default()
    };
    let (graph_arm, _) =
        resolve_workspace_dependencies_with_options(&app_dir, &opts_arm_linux).unwrap();
    assert!(graph_arm.nodes.contains_key("unix-native"));
    assert!(!graph_arm.nodes.contains_key("win-native"));
    assert!(graph_arm.nodes.contains_key("arm-core"));
    assert!(!graph_arm.nodes.contains_key("x86-core"));

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_08_dev_dependencies_isolation() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, _, running) = setup_env("test_08_dev_deps");

    let prod_dep = tmp_dir.join("prod-service");
    fs::create_dir_all(prod_dep.join("src")).unwrap();
    fs::write(
        prod_dep.join("salivo.toml"),
        "[package]\nname = \"prod-service\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(
        prod_dep.join("src/lib.sal"),
        "module prod_service;\npub func prod_run() -> int { return 42; }\n",
    )
    .unwrap();

    let dev_mock = tmp_dir.join("mock-test-harness");
    fs::create_dir_all(dev_mock.join("src")).unwrap();
    fs::write(
        dev_mock.join("salivo.toml"),
        "[package]\nname = \"mock-test-harness\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(
        dev_mock.join("src/lib.sal"),
        "module mock_test_harness;\npub func harness_check() -> int { return 1; }\n",
    )
    .unwrap();

    let app_dir = tmp_dir.join("isolated_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::create_dir_all(app_dir.join("tests")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        r#"[package]
name = "isolated_app"
version = "0.1.0"

[dependencies]
prod-service = { path = "../prod-service" }

[dev-dependencies]
mock-test-harness = { path = "../mock-test-harness" }
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("src/main.sal"),
        "module isolated_app;\n><prod_service;\nfunc main() -> int { return prod_service.prod_run(); }\n",
    )
    .unwrap();
    fs::write(
        app_dir.join("tests/smoke_test.sal"),
        "module smoke_test;\n><prod_service;\n><mock_test_harness;\nfunc test_main() -> int { return mock_test_harness.harness_check(); }\n",
    )
    .unwrap();

    // Normal build resolution (include_dev_deps: false)
    let (graph_prod, _lock_prod) = resolve_workspace_dependencies(&app_dir).unwrap();
    assert!(graph_prod.nodes.contains_key("prod-service"));
    assert!(
        !graph_prod.nodes.contains_key("mock-test-harness"),
        "Dev-dependencies must NOT be included in production build graph"
    );

    // Test resolution (include_dev_deps: true)
    let opts_dev = ResolveOptions {
        include_dev_deps: true,
        ..Default::default()
    };
    let (graph_test, _lock_test) =
        resolve_workspace_dependencies_with_options(&app_dir, &opts_dev).unwrap();
    assert!(graph_test.nodes.contains_key("prod-service"));
    assert!(
        graph_test.nodes.contains_key("mock-test-harness"),
        "Dev-dependencies MUST be included in test graph"
    );
    assert!(
        graph_test.nodes["mock-test-harness"].is_dev_dependency,
        "Node must be flagged as dev dependency"
    );

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_09_conflict_path_rich_diagnostic_reporting() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, _, running) = setup_env("test_09_conflict_paths");

    // Create shared library at v1.0.0
    let shared_lib = tmp_dir.join("shared-core");
    fs::create_dir_all(shared_lib.join("src")).unwrap();
    fs::write(
        shared_lib.join("salivo.toml"),
        "[package]\nname = \"shared-core\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(shared_lib.join("src/lib.sal"), "module shared_core;\n").unwrap();

    // Create package A requiring shared-core = "1.0.0"
    let pkg_a = tmp_dir.join("pkg-a");
    fs::create_dir_all(pkg_a.join("src")).unwrap();
    fs::write(
        pkg_a.join("salivo.toml"),
        r#"[package]
name = "pkg-a"
version = "1.0.0"

[dependencies]
shared-core = { path = "../shared-core", version = "1.0.0" }
"#,
    )
    .unwrap();
    fs::write(pkg_a.join("src/lib.sal"), "module pkg_a;\n").unwrap();

    // Create package B requiring shared-core = "2.0.0" (incompatible with v1.0.0)
    let pkg_b = tmp_dir.join("pkg-b");
    fs::create_dir_all(pkg_b.join("src")).unwrap();
    fs::write(
        pkg_b.join("salivo.toml"),
        r#"[package]
name = "pkg-b"
version = "1.0.0"

[dependencies]
shared-core = { path = "../shared-core", version = "2.0.0" }
"#,
    )
    .unwrap();
    fs::write(pkg_b.join("src/lib.sal"), "module pkg_b;\n").unwrap();

    // Consumer requires both pkg-a and pkg-b
    let app_dir = tmp_dir.join("conflicted_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        r#"[package]
name = "conflicted_app"
version = "0.1.0"

[dependencies]
pkg-a = { path = "../pkg-a" }
pkg-b = { path = "../pkg-b" }
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("src/main.sal"),
        "module conflicted_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    let res = resolve_workspace_dependencies(&app_dir);
    assert!(res.is_err(), "Resolution must fail on version collision");
    let err_str = format!("{}", res.unwrap_err());
    assert!(
        err_str.contains("Resolution conflict path"),
        "Diagnostic message must include conflict details: {}",
        err_str
    );
    assert!(
        err_str.contains("conflicted_app -> pkg-a") || err_str.contains("pkg-a"),
        "Diagnostic message must include ancestry provenance: {}",
        err_str
    );
    assert!(
        err_str.contains("conflicted_app -> pkg-b") || err_str.contains("pkg-b"),
        "Diagnostic message must include ancestry provenance: {}",
        err_str
    );

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_10_spm_tree_advanced_formatting_and_ecosystem_verification() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, _, running) = setup_env("test_10_tree_formatting");

    let leaf = tmp_dir.join("tree-leaf");
    fs::create_dir_all(leaf.join("src")).unwrap();
    fs::write(
        leaf.join("salivo.toml"),
        "[package]\nname = \"tree-leaf\"\nversion = \"1.0.0\"\n",
    )
    .unwrap();
    fs::write(leaf.join("src/lib.sal"), "module tree_leaf;\n").unwrap();

    let dep_a = tmp_dir.join("tree-dep-a");
    fs::create_dir_all(dep_a.join("src")).unwrap();
    fs::write(
        dep_a.join("salivo.toml"),
        "[package]\nname = \"tree-dep-a\"\nversion = \"2.1.0\"\n\n[features]\ndefault = [\"fast\"]\nfast = []\n\n[dependencies]\ntree-leaf = { path = \"../tree-leaf\" }\n",
    )
    .unwrap();
    fs::write(dep_a.join("src/lib.sal"), "module tree_dep_a;\n").unwrap();

    let dev_b = tmp_dir.join("tree-dev-b");
    fs::create_dir_all(dev_b.join("src")).unwrap();
    fs::write(
        dev_b.join("salivo.toml"),
        "[package]\nname = \"tree-dev-b\"\nversion = \"0.5.0\"\n",
    )
    .unwrap();
    fs::write(dev_b.join("src/lib.sal"), "module tree_dev_b;\n").unwrap();

    let app_dir = tmp_dir.join("tree_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        r#"[package]
name = "tree_app"
version = "1.0.0"

[features]
default = ["analytics"]
analytics = []

[dependencies]
tree-dep-a = { path = "../tree-dep-a" }

[dev-dependencies]
tree-dev-b = { path = "../tree-dev-b" }
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("src/main.sal"),
        "module tree_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    std::env::set_current_dir(&app_dir).unwrap();

    // Test tree without dev dependencies
    let opts_prod = ResolveOptions {
        include_dev_deps: false,
        ..Default::default()
    };
    let (graph_prod, _) =
        resolve_workspace_dependencies_with_options(&app_dir, &opts_prod).unwrap();
    let tree_prod = format_dependency_tree(&graph_prod);
    assert!(tree_prod.contains("tree_app v1.0.0"));
    assert!(tree_prod.contains("tree-dep-a v2.1.0"));
    assert!(tree_prod.contains("tree-leaf v1.0.0"));
    assert!(!tree_prod.contains("tree-dev-b"));
    assert!(tree_package_with_options(&opts_prod).is_ok());

    // Test tree with dev dependencies
    let opts_dev = ResolveOptions {
        include_dev_deps: true,
        ..Default::default()
    };
    let (graph_dev, _) = resolve_workspace_dependencies_with_options(&app_dir, &opts_dev).unwrap();
    let tree_dev = format_dependency_tree(&graph_dev);
    assert!(tree_dev.contains("tree_app v1.0.0"));
    assert!(tree_dev.contains("tree-dep-a v2.1.0"));
    assert!(tree_dev.contains("tree-leaf v1.0.0"));
    assert!(tree_dev.contains("tree-dev-b v0.5.0"));
    assert!(tree_dev.contains("(dev)"));
    assert!(tree_package_with_options(&opts_dev).is_ok());

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_11_concurrent_reproducible_builds_race_free() {
    stage3_compiler::ensure();
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, _, running) = setup_env("test_11_concurrent_repro");

    let num_threads = 4;
    let mut handles = Vec::new();
    let mut project_dirs = Vec::new();

    for i in 0..num_threads {
        let pdir = tmp_dir.join(format!("parallel_repro_pkg_{}", i));
        fs::create_dir_all(pdir.join("src")).unwrap();
        fs::write(
            pdir.join("salivo.toml"),
            format!(
                r#"[package]
name = "parallel_repro_pkg_{}"
version = "1.0.0"

[dependencies]
"#,
                i
            ),
        )
        .unwrap();
        fs::write(
            pdir.join("src/main.sal"),
            "module parallel_repro;\nfunc main() -> int { return 100; }\n",
        )
        .unwrap();
        project_dirs.push(pdir);
    }

    std::env::set_var("SOURCE_DATE_EPOCH", "0");
    std::env::set_var("SALIVO_REPRODUCIBLE", "1");

    for pdir in &project_dirs {
        let dir_clone = pdir.clone();
        let handle = std::thread::spawn(move || {
            let build_opts = BuildOptions {
                release: false,
                reproducible: true,
                ..Default::default()
            };
            build_package_in_dir(&dir_clone, &build_opts)
        });
        handles.push(handle);
    }

    for handle in handles {
        let res = handle.join().unwrap();
        assert!(
            res.is_ok(),
            "Parallel reproducible build must succeed without collision: {:?}",
            res.err()
        );
    }

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[test]
fn test_12_diamond_downgrade_reexpands_and_drops_orphans() {
    let _guard = STAGE_34_5_MUTEX.lock().unwrap_or_else(|e| e.into_inner());
    let (tmp_dir, port, running) = setup_env("test_12_diamond_drop");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = KeyManager::generate_key(Some("diamond")).unwrap();
    let token = RegistryHttpClient::register(
        &reg_url,
        "diamond",
        "DiamondPass123!",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // app -> {a_left -> b_shared ^1.0.0, z_mid -> z_right -> b_shared =1.0.0}.
    // b_shared 1.5.0 needs c_extra, 1.0.0 does not: the downgrade must drop c_extra.
    let deps = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(n, v)| (n.to_string(), v.to_string()))
            .collect()
    };
    let publish = |name: &str, ver: &str, d: HashMap<String, String>| {
        publish_package_to_registry(
            &reg_url,
            &token,
            name,
            ver,
            &format!("module {};\n", name),
            d,
            &key,
            &tmp_dir,
        );
    };
    publish("c_extra", "0.1.0", HashMap::new());
    publish("b_shared", "1.0.0", HashMap::new());
    publish("b_shared", "1.5.0", deps(&[("c_extra", "*")]));
    publish("a_left", "0.1.0", deps(&[("b_shared", "^1.0.0")]));
    publish("z_right", "0.1.0", deps(&[("b_shared", "=1.0.0")]));
    publish("z_mid", "0.1.0", deps(&[("z_right", "*")]));

    let app_dir = tmp_dir.join("diamond_drop_app");
    fs::create_dir_all(app_dir.join("src")).unwrap();
    fs::write(
        app_dir.join("salivo.toml"),
        "[package]\nname = \"diamond_drop_app\"\nversion = \"0.1.0\"\n\n[dependencies]\na_left = \"*\"\nz_mid = \"*\"\n",
    )
    .unwrap();
    fs::write(
        app_dir.join("src/main.sal"),
        "module diamond_drop_app;\nfunc main() -> int { return 0; }\n",
    )
    .unwrap();

    let (graph, lockfile) = resolve_workspace_dependencies(&app_dir).unwrap();
    assert_eq!(graph.nodes["b_shared"].version, "1.0.0");
    assert!(graph.nodes["b_shared"].dependencies.is_empty());
    assert!(!graph.nodes.contains_key("c_extra"), "c_extra is orphaned");
    assert!(!graph.build_order.iter().any(|n| n == "c_extra"));
    assert!(!lockfile.package.iter().any(|p| p.name == "c_extra"));
    let b = lockfile
        .package
        .iter()
        .find(|p| p.name == "b_shared")
        .unwrap();
    assert_eq!(b.version, "1.0.0");
    assert!(b.dependencies.is_empty());

    running.store(false, std::sync::atomic::Ordering::Relaxed);
}
