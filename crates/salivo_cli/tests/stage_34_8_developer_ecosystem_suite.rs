// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_cli::archive::PackageArchive;
use salivo_cli::registry_http_client::RegistryHttpClient;
use salivo_cli::registry_server::{
    PublishedPackageArchive, PublishedPackageMetadata, RegistryServer,
};
use salivo_common::ed25519::Ed25519Keypair;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

static STAGE_34_8_MUTEX: Mutex<()> = Mutex::new(());

fn setup_env(test_name: &str) -> (PathBuf, u16, Arc<AtomicBool>) {
    let tmp = std::env::temp_dir().join(format!("salivo_stage_34_8_{}", test_name));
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

fn publish_test_package_with_readme(
    reg_url: &str,
    token: &str,
    name: &str,
    version: &str,
    description: &str,
    authors: Vec<String>,
    license: &str,
    src_content: &str,
    readme_content: Option<&str>,
    deps: HashMap<String, String>,
    key: &Ed25519Keypair,
    tmp_dir: &Path,
) {
    let pkg_dir = tmp_dir.join(format!("pkg_{}_{}", name.replace('/', "_"), version));
    fs::create_dir_all(pkg_dir.join("src")).unwrap();

    let mut toml = format!(
        "[package]\nname = \"{}\"\nversion = \"{}\"\ndescription = \"{}\"\nlicense = \"{}\"\n\n[dependencies]\n",
        name, version, description, license
    );
    for (dep_name, dep_ver) in &deps {
        toml.push_str(&format!("\"{}\" = \"{}\"\n", dep_name, dep_ver));
    }
    fs::write(pkg_dir.join("salivo.toml"), toml).unwrap();
    fs::write(pkg_dir.join("src/lib.sal"), src_content).unwrap();

    if let Some(readme) = readme_content {
        fs::write(pkg_dir.join("README.md"), readme).unwrap();
    }

    let archive = PackageArchive::create_from_dir(&pkg_dir).unwrap();
    let sig = key.sign(archive.checksum.as_bytes());

    let meta = PublishedPackageMetadata {
        name: archive.name.clone(),
        version: archive.version.clone(),
        description: description.to_string(),
        authors,
        license: license.to_string(),
        checksum: archive.checksum.clone(),
        signature_hex: sig.to_hex(),
        publisher_pubkey_hex: key.public_key.to_hex(),
        publisher_identity: "developer".to_string(),
        is_yanked: false,
        dependencies: deps,
        published_at: 1700000000,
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
        "Failed to publish package {}: {:?}",
        name,
        res.err()
    );
}

#[test]
fn test_01_package_search_rich_metadata() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("search_rich_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // 1. Publish math_utils
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "math_utils",
        "1.0.0",
        "High performance linear algebra and arithmetic",
        vec!["Alice Wonder".to_string(), "Bob Builder".to_string()],
        "Apache-2.0",
        "module math_utils;\npub func calc() -> int { return 42; }\n",
        Some("# Math Utils\nLinear algebra library for Salivo.\n"),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // 2. Publish @salivo/web_framework
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "@salivo/web_framework",
        "0.5.0",
        "Modern reactive web backend framework",
        vec!["Salivo Core Team".to_string()],
        "MIT",
        "module web_framework;\npub func start_server() -> int { return 8080; }\n",
        Some("# Web Framework\nFast reactive web microframework.\n"),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // 3. Publish audio_dsp
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "audio_dsp",
        "2.1.0",
        "Digital signal processing routines",
        vec!["Charlie Sound".to_string()],
        "BSD-3-Clause",
        "module audio_dsp;\npub func dsp_init() -> int { return 1; }\n",
        None,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Verify search matching by description keyword
    let r1 = RegistryHttpClient::search(&reg_url, "linear").unwrap();
    assert_eq!(r1.len(), 1);
    assert_eq!(r1[0].name, "math_utils");
    assert_eq!(r1[0].latest_version, "1.0.0");
    assert_eq!(r1[0].license, "Apache-2.0");

    // Verify search matching by author
    let r2 = RegistryHttpClient::search(&reg_url, "Builder").unwrap();
    assert_eq!(r2.len(), 1);
    assert_eq!(r2[0].name, "math_utils");
    assert!(r2[0].authors.contains(&"Bob Builder".to_string()));

    // Verify search matching by scoped prefix
    let r3 = RegistryHttpClient::search(&reg_url, "@salivo").unwrap();
    assert_eq!(r3.len(), 1);
    assert_eq!(r3[0].name, "@salivo/web_framework");
    assert_eq!(r3[0].latest_version, "0.5.0");

    // Verify search matching by license
    let r4 = RegistryHttpClient::search(&reg_url, "BSD-3").unwrap();
    assert_eq!(r4.len(), 1);
    assert_eq!(r4[0].name, "audio_dsp");

    // Verify non-matching search returns empty list
    let r5 = RegistryHttpClient::search(&reg_url, "nonexistent_query_xyz").unwrap();
    assert_eq!(r5.len(), 0);
}

#[test]
fn test_02_spm_info_comprehensive_metadata() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("info_comprehensive_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    let mut deps = HashMap::new();
    deps.insert("core_sys".to_string(), "^1.0.0".to_string());

    publish_test_package_with_readme(
        &reg_url,
        &token,
        "engine_core",
        "1.2.3",
        "Low-level core runtime engine",
        vec!["Alice Developer".to_string()],
        "MIT",
        "module engine_core;\npub func init_core() -> int { return 0; }\n",
        Some("# Engine Core\nLow-level runtime documentation.\n"),
        deps.clone(),
        &key,
        &tmp_dir,
    );

    // Retrieve metadata directly
    let meta = RegistryHttpClient::get_metadata(&reg_url, "engine_core", "1.2.3").unwrap();
    assert_eq!(meta.name, "engine_core");
    assert_eq!(meta.version, "1.2.3");
    assert_eq!(meta.description, "Low-level core runtime engine");
    assert_eq!(meta.license, "MIT");
    assert_eq!(meta.authors, vec!["Alice Developer"]);
    assert_eq!(meta.publisher_pubkey_hex, key.public_key.to_hex());
    assert_eq!(meta.dependencies.get("core_sys").unwrap(), "^1.0.0");
    assert!(!meta.is_yanked);

    // Verify nonexistent package returns 404
    let err = RegistryHttpClient::get_metadata(&reg_url, "nonexistent_pkg", "1.0.0").unwrap_err();
    assert!(format!("{}", err).contains("404") || format!("{}", err).contains("not found"));
}

#[test]
fn test_03_spm_versions_discovery_and_semver_sorting() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("versions_discovery_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // Publish multiple versions out of chronological order: 1.0.0, 0.9.0, 1.2.0, 1.1.0
    for ver in &["1.0.0", "0.9.0", "1.2.0", "1.1.0"] {
        publish_test_package_with_readme(
            &reg_url,
            &token,
            "versioned_pkg",
            ver,
            "A versioned library",
            vec!["Developer".to_string()],
            "MIT",
            "module versioned_pkg;\npub func v() -> int { return 1; }\n",
            None,
            HashMap::new(),
            &key,
            &tmp_dir,
        );
    }

    // Yank version 1.0.0
    RegistryHttpClient::yank(&reg_url, &token, "versioned_pkg", "1.0.0").unwrap();

    let mut versions = RegistryHttpClient::get_package_versions(&reg_url, "versioned_pkg").unwrap();
    assert_eq!(versions.len(), 4);

    // Sort with SemVer
    versions.sort_by(|a, b| {
        let va = salivo_cli::semver::SemVer::parse(&a.version).ok();
        let vb = salivo_cli::semver::SemVer::parse(&b.version).ok();
        match (va, vb) {
            (Some(sa), Some(sb)) => sa.cmp(&sb),
            _ => a.version.cmp(&b.version),
        }
    });

    let ver_strs: Vec<&str> = versions.iter().map(|v| v.version.as_str()).collect();
    assert_eq!(ver_strs, vec!["0.9.0", "1.0.0", "1.1.0", "1.2.0"]);

    // Verify 1.0.0 is yanked, 1.2.0 is not yanked
    let v1_0 = versions.iter().find(|v| v.version == "1.0.0").unwrap();
    assert!(v1_0.is_yanked);

    let v1_2 = versions.iter().find(|v| v.version == "1.2.0").unwrap();
    assert!(!v1_2.is_yanked);
}

#[test]
fn test_04_documentation_integration_and_versioning() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("doc_versioning_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    let v1_readme = "# Documentation for v1.0.0\nOld legacy API reference.\n";
    let v2_readme =
        "# Documentation for v2.0.0\nNew modern API reference with zero-cost abstractions.\n";

    publish_test_package_with_readme(
        &reg_url,
        &token,
        "doc_service",
        "1.0.0",
        "Documented library v1",
        vec!["Docs Author".to_string()],
        "MIT",
        "module doc_service;\npub func doc_v1() -> int { return 1; }\n",
        Some(v1_readme),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    publish_test_package_with_readme(
        &reg_url,
        &token,
        "doc_service",
        "2.0.0",
        "Documented library v2",
        vec!["Docs Author".to_string()],
        "MIT",
        "module doc_service;\npub func doc_v2() -> int { return 2; }\n",
        Some(v2_readme),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Fetch v1.0.0 README
    let doc_v1 = RegistryHttpClient::get_package_readme(&reg_url, "doc_service", "1.0.0").unwrap();
    assert_eq!(doc_v1.version, "1.0.0");
    assert_eq!(doc_v1.filename, "README.md");
    assert_eq!(doc_v1.content, v1_readme);

    // Fetch v2.0.0 README
    let doc_v2 = RegistryHttpClient::get_package_readme(&reg_url, "doc_service", "2.0.0").unwrap();
    assert_eq!(doc_v2.version, "2.0.0");
    assert_eq!(doc_v2.filename, "README.md");
    assert_eq!(doc_v2.content, v2_readme);

    // Package without README returns 404
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "no_doc_service",
        "1.0.0",
        "Undocumented library",
        vec!["Author".to_string()],
        "MIT",
        "module no_doc_service;\npub func no_doc() -> int { return 0; }\n",
        None,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    let doc_err =
        RegistryHttpClient::get_package_readme(&reg_url, "no_doc_service", "1.0.0").unwrap_err();
    assert!(format!("{}", doc_err).contains("404") || format!("{}", doc_err).contains("not found"));
}

fn assert_source_compiles(src: &str) {
    let tokens = salivo_frontend::lexer::core::Lexer::new(src)
        .lex()
        .expect("Lexing failed");
    let mut parser = salivo_frontend::parser::Parser::new(tokens);
    let ast = parser.parse();
    assert!(ast.is_ok(), "Parsing failed: {:?}", ast.err());
}

#[test]
fn test_05_project_templates_cli_and_lib_compilation() {
    let tmp = std::env::temp_dir().join("salivo_stage_34_8_templates_cli_lib");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // 1. Test CLI template
    let cli_path = tmp.join("my_cli_tool");
    salivo_cli::spm_commands::new_package(cli_path.to_str().unwrap(), false, Some("cli")).unwrap();

    assert!(cli_path.join("salivo.toml").exists());
    assert!(cli_path.join("src/main.sal").exists());

    let cli_toml = fs::read_to_string(cli_path.join("salivo.toml")).unwrap();
    assert!(cli_toml.contains("type = \"bin\""));
    assert!(cli_toml.contains("name = \"my_cli_tool\""));

    let cli_main = fs::read_to_string(cli_path.join("src/main.sal")).unwrap();
    assert_source_compiles(&cli_main);

    // 2. Test Lib template
    let lib_path = tmp.join("my_math_lib");
    salivo_cli::spm_commands::new_package(lib_path.to_str().unwrap(), true, Some("lib")).unwrap();

    assert!(lib_path.join("salivo.toml").exists());
    assert!(lib_path.join("src/lib.sal").exists());

    let lib_toml = fs::read_to_string(lib_path.join("salivo.toml")).unwrap();
    assert!(lib_toml.contains("type = \"lib\""));
    assert!(lib_toml.contains("name = \"my_math_lib\""));

    let lib_src = fs::read_to_string(lib_path.join("src/lib.sal")).unwrap();
    assert_source_compiles(&lib_src);
}

#[test]
fn test_06_project_templates_web_and_game_generation() {
    let tmp = std::env::temp_dir().join("salivo_stage_34_8_templates_web_game");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // 1. Test Web template
    let web_path = tmp.join("my_web_service");
    salivo_cli::spm_commands::new_package(web_path.to_str().unwrap(), false, Some("web")).unwrap();

    // web and game build on the standard library (salivo.std.web / salivo.std.game), not packages;
    // scripts/scaffold_e2e.py builds and runs what these generate
    let web_toml = fs::read_to_string(web_path.join("salivo.toml")).unwrap();
    assert!(!web_toml.contains("@salivo/"));
    assert!(web_toml.contains("description = \"A Salivo Web Application\""));

    let web_main = fs::read_to_string(web_path.join("src/main.sal")).unwrap();
    assert!(web_main.contains("><salivo.std.web::{"));
    assert_source_compiles(&web_main);
    let web_api = fs::read_to_string(web_path.join("src/api.sal")).unwrap();
    assert!(web_api.starts_with("module app.api;"));
    assert_source_compiles(&web_api);

    // 2. Test Game template
    let game_path = tmp.join("my_2d_game");
    salivo_cli::spm_commands::new_package(game_path.to_str().unwrap(), false, Some("game"))
        .unwrap();

    let game_toml = fs::read_to_string(game_path.join("salivo.toml")).unwrap();
    assert!(!game_toml.contains("@salivo/"));
    assert!(game_toml.contains("description = \"A Salivo Game Engine Application\""));

    let game_main = fs::read_to_string(game_path.join("src/main.sal")).unwrap();
    assert!(game_main.contains("><salivo.std.game::{") && game_main.contains("\"my_2d_game\""));
    assert_source_compiles(&game_main);

    // 3. Fullstack: backend/ and frontend/ packages plus the layout guide for agents
    let app_path = tmp.join("my_shop");
    salivo_cli::spm_commands::new_package(app_path.to_str().unwrap(), false, Some("fullstack"))
        .unwrap();
    for f in [
        "AGENTS.md",
        "CLAUDE.md",
        "README.md",
        "backend/salivo.toml",
        "frontend/salivo.toml",
        "frontend/public/index.html",
        "frontend/public/salivo_browser.mjs",
    ] {
        assert!(app_path.join(f).is_file(), "{} missing", f);
    }
    for (f, module) in [
        ("backend/src/main.sal", "module backend;"),
        ("backend/src/api.sal", "module backend.api;"),
        ("frontend/src/main.sal", "module frontend;"),
        ("frontend/src/app.sal", "module frontend.app;"),
    ] {
        let src = fs::read_to_string(app_path.join(f)).unwrap();
        assert!(src.starts_with(module), "{} must start with {}", f, module);
        assert_source_compiles(&src);
    }
    assert!(fs::read_to_string(app_path.join("CLAUDE.md"))
        .unwrap()
        .contains("@AGENTS.md"));
    // never over an existing project, never with a name that would break generated sources
    assert!(salivo_cli::spm_commands::new_package(
        app_path.to_str().unwrap(),
        false,
        Some("fullstack")
    )
    .is_err());
    assert!(salivo_cli::spm_commands::new_package(
        tmp.join("bad\"name").to_str().unwrap(),
        false,
        Some("fullstack")
    )
    .is_err());
}

#[test]
fn test_07_template_and_path_traversal_safety_rejection() {
    let tmp = std::env::temp_dir().join("salivo_stage_34_8_traversal_test");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    // 1. Reject invalid template
    let invalid_proj = tmp.join("invalid_proj");
    let err_template = salivo_cli::spm_commands::new_package(
        invalid_proj.to_str().unwrap(),
        false,
        Some("unsupported_template_xyz"),
    )
    .unwrap_err();

    assert!(
        format!("{}", err_template).contains("Unknown template"),
        "Must reject unknown template: {}",
        err_template
    );
    assert!(
        !invalid_proj.exists(),
        "A rejected template must not leave a folder behind"
    );

    // 2. Reject parent directory traversal
    let err_traversal =
        salivo_cli::spm_commands::new_package("../escaped_directory_target", false, Some("cli"))
            .unwrap_err();

    assert!(
        format!("{}", err_traversal).contains("traversal"),
        "Must reject path traversal: {}",
        err_traversal
    );

    let err_traversal_nested = salivo_cli::spm_commands::new_package(
        "subfolder/../../escaped_directory",
        false,
        Some("cli"),
    )
    .unwrap_err();

    assert!(
        format!("{}", err_traversal_nested).contains("traversal"),
        "Must reject nested path traversal: {}",
        err_traversal_nested
    );
}

#[test]
fn test_08_end_to_end_developer_workflow() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("e2e_workflow_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // 1. Developer inits new library project
    let proj_dir = tmp_dir.join("quantum_math");
    salivo_cli::spm_commands::new_package(proj_dir.to_str().unwrap(), true, Some("lib")).unwrap();

    // 2. Add documentation
    let readme_text = "# Quantum Math\nHigh performance quantum state simulations.\n";
    fs::write(proj_dir.join("README.md"), readme_text).unwrap();

    // 3. Publish to registry
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "quantum_math",
        "0.1.0",
        "High performance quantum state simulations",
        vec!["Quantum Dev".to_string()],
        "MIT",
        "module quantum_math;\npub func simulate() -> int { return 100; }\n",
        Some(readme_text),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // 4. Discover via search
    let search_res = RegistryHttpClient::search(&reg_url, "quantum").unwrap();
    assert_eq!(search_res.len(), 1);
    assert_eq!(search_res[0].name, "quantum_math");
    assert_eq!(search_res[0].latest_version, "0.1.0");

    // 5. Query version list
    let ver_res = RegistryHttpClient::get_package_versions(&reg_url, "quantum_math").unwrap();
    assert_eq!(ver_res.len(), 1);
    assert_eq!(ver_res[0].version, "0.1.0");

    // 6. Fetch documentation
    let doc_res =
        RegistryHttpClient::get_package_readme(&reg_url, "quantum_math", "0.1.0").unwrap();
    assert_eq!(doc_res.content, readme_text);
}

#[test]
fn test_09_spm_info_with_doc_flag_and_owners() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("info_doc_owners_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    let key_bob = Ed25519Keypair::generate();
    let _token_bob = RegistryHttpClient::register(
        &reg_url,
        "bob_maintainer",
        "password123",
        &key_bob.public_key.to_hex(),
    )
    .unwrap();

    let readme = "# Analytics SDK\nRealtime telemetry engine for Salivo.\n";
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "analytics_sdk",
        "1.0.0",
        "Realtime telemetry engine",
        vec!["Lead Dev".to_string()],
        "MIT",
        "module analytics_sdk;\npub func track() -> int { return 1; }\n",
        Some(readme),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Add bob as maintainer
    RegistryHttpClient::add_package_owner(
        &reg_url,
        &token,
        "analytics_sdk",
        "bob_maintainer",
        "maintainer",
    )
    .unwrap();

    // Verify package owners
    let owners = RegistryHttpClient::get_package_owners(&reg_url, "analytics_sdk").unwrap();
    assert_eq!(owners.len(), 2);
    let usernames: Vec<&str> = owners.iter().map(|o| o.username.as_str()).collect();
    assert!(usernames.contains(&"developer"));
    assert!(usernames.contains(&"bob_maintainer"));

    // Verify doc retrieval
    let doc_info =
        RegistryHttpClient::get_package_readme(&reg_url, "analytics_sdk", "1.0.0").unwrap();
    assert_eq!(doc_info.filename, "README.md");
    assert_eq!(doc_info.content, readme);
}

#[test]
fn test_10_doc_command_version_selection_and_errors() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("doc_cmd_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    publish_test_package_with_readme(
        &reg_url,
        &token,
        "multi_doc_pkg",
        "1.0.0",
        "Multi-version doc package v1",
        vec!["Docs Writer".to_string()],
        "Apache-2.0",
        "module multi_doc_pkg;\npub func test() -> int { return 1; }\n",
        Some("# Multi Doc v1.0.0\n"),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    publish_test_package_with_readme(
        &reg_url,
        &token,
        "multi_doc_pkg",
        "2.0.0",
        "Multi-version doc package v2",
        vec!["Docs Writer".to_string()],
        "Apache-2.0",
        "module multi_doc_pkg;\npub func test() -> int { return 2; }\n",
        Some("# Multi Doc v2.0.0\n"),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Fetch v1.0.0 doc
    let doc_v1 =
        RegistryHttpClient::get_package_readme(&reg_url, "multi_doc_pkg", "1.0.0").unwrap();
    assert_eq!(doc_v1.content, "# Multi Doc v1.0.0\n");

    // Fetch v2.0.0 doc
    let doc_v2 =
        RegistryHttpClient::get_package_readme(&reg_url, "multi_doc_pkg", "2.0.0").unwrap();
    assert_eq!(doc_v2.content, "# Multi Doc v2.0.0\n");

    // Error for nonexistent version
    let err_ver =
        RegistryHttpClient::get_package_readme(&reg_url, "multi_doc_pkg", "3.0.0").unwrap_err();
    assert!(format!("{}", err_ver).contains("404") || format!("{}", err_ver).contains("not found"));
}

#[test]
fn test_11_search_scoped_packages_and_author_filter() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("search_scoped_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // Publish @cloud/compute
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "@cloud/compute",
        "1.0.0",
        "Cloud virtualization and compute engine",
        vec!["Cloud Ops".to_string()],
        "MIT",
        "module compute;\npub func run() -> int { return 1; }\n",
        None,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Publish @cloud/storage
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "@cloud/storage",
        "1.0.0",
        "Object storage client library",
        vec!["Storage Team".to_string()],
        "MIT",
        "module storage;\npub func store() -> int { return 1; }\n",
        None,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Publish @ai/models
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "@ai/models",
        "0.1.0",
        "Transformer and deep neural network models",
        vec!["ML Research".to_string()],
        "Apache-2.0",
        "module models;\npub func infer() -> int { return 1; }\n",
        None,
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Search by scope "@cloud"
    let cloud_pkgs = RegistryHttpClient::search(&reg_url, "@cloud").unwrap();
    assert_eq!(cloud_pkgs.len(), 2);
    let names: Vec<&str> = cloud_pkgs.iter().map(|p| p.name.as_str()).collect();
    assert!(names.contains(&"@cloud/compute"));
    assert!(names.contains(&"@cloud/storage"));

    // Search by scope "@ai"
    let ai_pkgs = RegistryHttpClient::search(&reg_url, "@ai").unwrap();
    assert_eq!(ai_pkgs.len(), 1);
    assert_eq!(ai_pkgs[0].name, "@ai/models");

    // Search by author "Storage Team"
    let storage_res = RegistryHttpClient::search(&reg_url, "Storage Team").unwrap();
    assert_eq!(storage_res.len(), 1);
    assert_eq!(storage_res[0].name, "@cloud/storage");
}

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

    let mut cmd = std::process::Command::new(&sf_exe);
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

#[test]
fn test_12_template_generated_projects_compile_and_run_end_to_end() {
    let tmp = std::env::temp_dir().join("salivo_stage_34_8_cli_run_test");
    let _ = fs::remove_dir_all(&tmp);
    fs::create_dir_all(&tmp).unwrap();

    let app_dir = tmp.join("generated_cli_app");
    salivo_cli::spm_commands::new_package(app_dir.to_str().unwrap(), false, Some("cli")).unwrap();

    let out = run_sf(&app_dir);
    assert!(
        out.status.success(),
        "sf run failed on generated CLI project: {:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("Salivo CLI App v0.1.0 initialized"),
        "stdout must contain CLI initialization message. Got: {}",
        stdout
    );
}

#[test]
fn test_13_yanked_version_excluded_from_latest_in_search_and_index() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("yanked_latest_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // 1. Publish 1.0.0, 1.1.0, 1.2.0
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "salivo-math",
        "1.0.0",
        "Math library",
        vec!["Dev".to_string()],
        "MIT",
        "pub fn add(a: i64, b: i64) -> i64 { a + b }",
        Some("# Math v1.0.0"),
        HashMap::new(),
        &key,
        &tmp_dir,
    );
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "salivo-math",
        "1.1.0",
        "Math library v1.1",
        vec!["Dev".to_string()],
        "MIT",
        "pub fn add(a: i64, b: i64) -> i64 { a + b }",
        Some("# Math v1.1.0"),
        HashMap::new(),
        &key,
        &tmp_dir,
    );
    publish_test_package_with_readme(
        &reg_url,
        &token,
        "salivo-math",
        "1.2.0",
        "Math library v1.2",
        vec!["Dev".to_string()],
        "MIT",
        "pub fn add(a: i64, b: i64) -> i64 { a + b }",
        Some("# Math v1.2.0"),
        HashMap::new(),
        &key,
        &tmp_dir,
    );

    // Initial search should report 1.2.0 as latest
    let res = RegistryHttpClient::search(&reg_url, "salivo-math").unwrap();
    assert_eq!(res.len(), 1);
    assert_eq!(res[0].latest_version, "1.2.0");

    // 2. Yank 1.2.0
    RegistryHttpClient::yank(&reg_url, &token, "salivo-math", "1.2.0").unwrap();

    // 3. Search must now report 1.1.0 as the active latest version!
    let res_after_yank = RegistryHttpClient::search(&reg_url, "salivo-math").unwrap();
    assert_eq!(res_after_yank.len(), 1);
    assert_eq!(
        res_after_yank[0].latest_version, "1.1.0",
        "Latest version must ignore yanked 1.2.0 and point to 1.1.0"
    );

    // 4. Unyank 1.2.0
    RegistryHttpClient::unyank(&reg_url, &token, "salivo-math", "1.2.0").unwrap();

    // 5. Search must now report 1.2.0 again as latest
    let res_after_unyank = RegistryHttpClient::search(&reg_url, "salivo-math").unwrap();
    assert_eq!(res_after_unyank.len(), 1);
    assert_eq!(res_after_unyank[0].latest_version, "1.2.0");
}

#[test]
fn test_14_search_pagination_and_persistent_index() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("search_paged_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    let pkgs = vec![
        ("alpha-core", "1.0.0", "Alpha package"),
        ("beta-utils", "1.0.0", "Beta package"),
        ("delta-flow", "1.0.0", "Delta package"),
        ("epsilon-net", "1.0.0", "Epsilon package"),
        ("gamma-math", "1.0.0", "Gamma package"),
    ];

    for (name, ver, desc) in &pkgs {
        publish_test_package_with_readme(
            &reg_url,
            &token,
            name,
            ver,
            desc,
            vec!["Dev".to_string()],
            "MIT",
            "pub fn test() {}",
            None,
            HashMap::new(),
            &key,
            &tmp_dir,
        );
    }

    // Verify search_index.json exists
    let index_file = tmp_dir.join("registry_db").join("search_index.json");
    assert!(index_file.exists(), "search_index.json should be persisted");

    // Page 1 with limit 2 -> [alpha-core, beta-utils]
    let p1 = RegistryHttpClient::search_paged(&reg_url, "", 1, 2).unwrap();
    assert_eq!(p1.total, 5);
    assert_eq!(p1.page, 1);
    assert_eq!(p1.limit, 2);
    assert_eq!(p1.total_pages, 3);
    assert_eq!(p1.results.len(), 2);
    assert_eq!(p1.results[0].name, "alpha-core");
    assert_eq!(p1.results[1].name, "beta-utils");

    // Page 2 with limit 2 -> [delta-flow, epsilon-net]
    let p2 = RegistryHttpClient::search_paged(&reg_url, "", 2, 2).unwrap();
    assert_eq!(p2.total, 5);
    assert_eq!(p2.page, 2);
    assert_eq!(p2.limit, 2);
    assert_eq!(p2.total_pages, 3);
    assert_eq!(p2.results.len(), 2);
    assert_eq!(p2.results[0].name, "delta-flow");
    assert_eq!(p2.results[1].name, "epsilon-net");

    // Page 3 with limit 2 -> [gamma-math]
    let p3 = RegistryHttpClient::search_paged(&reg_url, "", 3, 2).unwrap();
    assert_eq!(p3.total, 5);
    assert_eq!(p3.page, 3);
    assert_eq!(p3.limit, 2);
    assert_eq!(p3.total_pages, 3);
    assert_eq!(p3.results.len(), 1);
    assert_eq!(p3.results[0].name, "gamma-math");

    // Page 4 with limit 2 -> empty
    let p4 = RegistryHttpClient::search_paged(&reg_url, "", 4, 2).unwrap();
    assert_eq!(p4.total, 5);
    assert_eq!(p4.results.len(), 0);
}

#[test]
fn test_15_concurrent_search_index_updates_and_error_propagation() {
    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let (tmp_dir, port, _running) = setup_env("search_index_concurrency_test");
    let reg_url = format!("http://127.0.0.1:{}", port);
    std::env::set_var("SALIVO_REGISTRY_URL", &reg_url);

    let key = Ed25519Keypair::generate();
    let token = RegistryHttpClient::register(
        &reg_url,
        "developer",
        "password123",
        &key.public_key.to_hex(),
    )
    .unwrap();

    // Concurrently publish 8 distinct packages across 8 threads
    let mut handles = Vec::new();
    for i in 0..8 {
        let r_url = reg_url.clone();
        let tok = token.clone();
        let k = key.clone();
        let t_dir = tmp_dir.clone();
        handles.push(std::thread::spawn(move || {
            let pkg_name = format!("concurrent-pkg-{}", i);
            publish_test_package_with_readme(
                &r_url,
                &tok,
                &pkg_name,
                "1.0.0",
                &format!("Concurrent description {}", i),
                vec![format!("Author {}", i)],
                "MIT",
                "pub fn run() {}",
                Some(&format!("# Concurrent README {}", i)),
                HashMap::new(),
                &k,
                &t_dir,
            );
        }));
    }

    for h in handles {
        h.join().unwrap();
    }

    // Verify that ALL 8 packages are indexed with ZERO lost updates
    let results = RegistryHttpClient::search(&reg_url, "concurrent-pkg-").unwrap();
    assert_eq!(
        results.len(),
        8,
        "All 8 concurrently published packages must be in the search index"
    );

    for i in 0..8 {
        let expected_name = format!("concurrent-pkg-{}", i);
        assert!(
            results.iter().any(|r| r.name == expected_name),
            "Package '{}' must be found in search index results",
            expected_name
        );
    }

    // Test search index auto-recovery if index file is removed
    let index_file = tmp_dir.join("registry_db").join("search_index.json");
    assert!(index_file.exists());
    fs::remove_file(&index_file).unwrap();
    assert!(!index_file.exists());

    // Search query should rebuild the index cleanly
    let recovered_results = RegistryHttpClient::search(&reg_url, "concurrent-pkg-").unwrap();
    assert_eq!(recovered_results.len(), 8);
    assert!(index_file.exists(), "search_index.json should be rebuilt");
}

#[test]
fn test_16_transaction_journal_commit_failure_and_rollback_recovery() {
    use salivo_cli::registry_server::{
        PackageOwners, PublishedPackageMetadata, SearchIndexStore, TransactionJournal, TxIntent,
    };

    let _lock = STAGE_34_8_MUTEX.lock().unwrap();
    let tmp_dir =
        std::env::temp_dir().join(format!("salivo_test_tx_journal_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_dir);
    fs::create_dir_all(&tmp_dir).unwrap();
    let db_dir = tmp_dir.join("registry_db");
    fs::create_dir_all(&db_dir).unwrap();

    let pkg_name = "tx-rollback-pkg";
    let pkg_dir = db_dir.join("packages").join(pkg_name).join("1.0.0");
    fs::create_dir_all(&pkg_dir).unwrap();

    let meta = PublishedPackageMetadata {
        name: pkg_name.to_string(),
        version: "1.0.0".to_string(),
        description: "Uncommitted test package".to_string(),
        authors: vec!["Tester".to_string()],
        license: "MIT".to_string(),
        checksum: "sha256:abc12345".to_string(),
        signature_hex: "sig123".to_string(),
        publisher_pubkey_hex: "pub123".to_string(),
        publisher_identity: "tester".to_string(),
        published_at: 1000,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    let meta_json = serde_json::to_string_pretty(&meta).unwrap();
    fs::write(pkg_dir.join("metadata.json"), meta_json.as_bytes()).unwrap();

    // 1. Add ownership and search index entry
    let mut owners = PackageOwners::default();
    owners
        .owners
        .insert(pkg_name.to_string(), vec!["tester".to_string()]);
    owners.save(&db_dir).unwrap();

    SearchIndexStore::update_package_entry(&db_dir, pkg_name).unwrap();
    let initial_index = SearchIndexStore::load(&db_dir);
    assert!(initial_index.packages.contains_key(pkg_name));

    // 2. Begin transaction journal
    let intent = TxIntent::PublishPackage {
        name: pkg_name.to_string(),
        version: "1.0.0".to_string(),
        is_new_package: true,
        publisher: "tester".to_string(),
    };
    let tx_id = TransactionJournal::begin(&db_dir, intent).unwrap();

    // 3. Rollback the transaction (simulating failure before/during commit)
    TransactionJournal::rollback(&db_dir, &tx_id).unwrap();

    // 4. Verify package directory, ownership, AND search index are all cleaned up
    assert!(
        !pkg_dir.exists(),
        "Package directory must be removed on rollback"
    );
    let after_rollback_owners = PackageOwners::load(&db_dir);
    assert!(
        !after_rollback_owners.owners.contains_key(pkg_name),
        "Ownership must be reverted on rollback"
    );

    let after_rollback_index = SearchIndexStore::load(&db_dir);
    assert!(
        !after_rollback_index.packages.contains_key(pkg_name),
        "Search index must NOT contain rolled-back package"
    );

    // 5. Test crash recovery on startup: create another uncommitted transaction
    let crashed_pkg = "crashed-recovery-pkg";
    let crashed_pkg_dir = db_dir.join("packages").join(crashed_pkg).join("1.0.0");
    fs::create_dir_all(&crashed_pkg_dir).unwrap();
    let crashed_meta = PublishedPackageMetadata {
        name: crashed_pkg.to_string(),
        version: "1.0.0".to_string(),
        description: "Crashed uncommitted package".to_string(),
        authors: vec!["CrashAuthor".to_string()],
        license: "MIT".to_string(),
        checksum: "sha256:crash123".to_string(),
        signature_hex: "sig123".to_string(),
        publisher_pubkey_hex: "pub123".to_string(),
        publisher_identity: "crash_author".to_string(),
        published_at: 1000,
        is_yanked: false,
        dependencies: HashMap::new(),
        ..Default::default()
    };
    fs::write(
        crashed_pkg_dir.join("metadata.json"),
        serde_json::to_string_pretty(&crashed_meta)
            .unwrap()
            .as_bytes(),
    )
    .unwrap();

    let mut owners2 = PackageOwners::load(&db_dir);
    owners2
        .owners
        .insert(crashed_pkg.to_string(), vec!["crash_author".to_string()]);
    owners2.save(&db_dir).unwrap();

    SearchIndexStore::update_package_entry(&db_dir, crashed_pkg).unwrap();
    assert!(SearchIndexStore::load(&db_dir)
        .packages
        .contains_key(crashed_pkg));

    let crash_intent = TxIntent::PublishPackage {
        name: crashed_pkg.to_string(),
        version: "1.0.0".to_string(),
        is_new_package: true,
        publisher: "crash_author".to_string(),
    };
    let _tx_crash_id = TransactionJournal::begin(&db_dir, crash_intent).unwrap();

    // Trigger recover_pending_on_startup
    TransactionJournal::recover_pending_on_startup(&db_dir);

    // Verify crashed package is rolled back from filesystem, ownership, and search index
    assert!(
        !crashed_pkg_dir.exists(),
        "Crashed package directory must be rolled back on recovery"
    );
    let recovered_owners = PackageOwners::load(&db_dir);
    assert!(
        !recovered_owners.owners.contains_key(crashed_pkg),
        "Crashed package ownership must be reverted"
    );
    let recovered_index = SearchIndexStore::load(&db_dir);
    assert!(
        !recovered_index.packages.contains_key(crashed_pkg),
        "Search index must be synchronized on crash recovery"
    );

    let _ = fs::remove_dir_all(&tmp_dir);
}
