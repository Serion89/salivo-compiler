// SPDX-License-Identifier: FSL-1.1-ALv2
#[path = "common/stage3_compiler.rs"]
mod stage3_compiler;
use salivo_cli::distribution::{
    get_salivo_version, DistArch, DistOs, InstallOptions, TargetPlatform, ToolchainArchive,
    ToolchainInstaller, ToolchainStatus, ToolchainUninstaller,
};
use std::fs::{self, File};
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;

fn get_workspace_root() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn create_temp_test_dir(prefix: &str) -> PathBuf {
    let unique = format!(
        "salivo_dist_test_{}_{}_{}",
        prefix,
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let path = std::env::temp_dir().join(unique);
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    path
}

// ---------------------------------------------------------------------------
// TEST 1: Toolchain Bundle Packaging, Genuine Gzip Header, and Manifest Generation
// ---------------------------------------------------------------------------
#[test]
fn test_01_toolchain_bundle_packaging_and_manifest_generation() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive = ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true)
        .expect("Failed to create toolchain archive from workspace");

    assert_eq!(archive.manifest.name, "salivo");
    assert_eq!(archive.manifest.version, version);
    assert_eq!(archive.manifest.target_triple, target.triple);
    assert!(
        !archive.manifest.files.is_empty(),
        "Manifest files must not be empty"
    );
    assert!(archive
        .manifest
        .components
        .contains(&"compiler".to_string()));
    assert!(archive.manifest.components.contains(&"std".to_string()));
    assert!(archive.manifest.components.contains(&"runtime".to_string()));

    let out_dir = create_temp_test_dir("pkg_gen");
    let archive_path = archive
        .save_to_dir(&out_dir)
        .expect("Failed to save archive to dist dir");

    assert!(archive_path.exists(), "Archive file must exist");
    assert!(archive_path.metadata().unwrap().len() > 0);

    // Verify genuine standard gzip header (0x1f, 0x8b)
    let mut file = File::open(&archive_path).expect("Must open archive file");
    let mut header = [0u8; 2];
    file.read_exact(&mut header)
        .expect("Must read archive header");
    assert_eq!(
        header,
        [0x1f, 0x8b],
        "Archive MUST have standard gzip magic bytes 0x1f, 0x8b"
    );

    let manifest_path = out_dir.join(format!(
        "salivo-{}-{}.manifest.json",
        version, target.triple
    ));
    assert!(manifest_path.exists(), "Manifest file must exist");

    let sha_path = out_dir.join(format!("salivo-{}-{}.sha256", version, target.triple));
    assert!(sha_path.exists(), "SHA256 file must exist");

    let sha_content = fs::read_to_string(&sha_path).unwrap();
    assert!(sha_content.contains(
        &archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string()
    ));

    let _ = fs::remove_dir_all(out_dir);
}

// ---------------------------------------------------------------------------
// TEST 2: Archive Integrity Verification and Tamper Detection
// ---------------------------------------------------------------------------
#[test]
fn test_02_archive_integrity_verification_and_tamper_detection() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();

    let out_dir = create_temp_test_dir("tamper_test");
    let archive_path = archive.save_to_dir(&out_dir).unwrap();

    // 1. Loading untampered archive succeeds
    let loaded = ToolchainArchive::load_from_file(&archive_path)
        .expect("Untampered archive must load successfully");
    assert!(loaded.verify_integrity().is_ok());

    // 2. Tampering with an in-memory file content triggers checksum mismatch
    let mut tampered_archive = loaded.clone();
    if let Some(first_file) = tampered_archive.files.first_mut() {
        first_file.content.push(0xFF); // Alter file bytes
    }
    let verify_res = tampered_archive.verify_integrity();
    assert!(
        verify_res.is_err(),
        "Tampered file content must fail integrity verification"
    );

    let _ = fs::remove_dir_all(out_dir);
}

// ---------------------------------------------------------------------------
// TEST 3: Target and Architecture Mismatch Rejection
// ---------------------------------------------------------------------------
#[test]
fn test_03_target_and_architecture_mismatch_rejection() {
    let ws_root = get_workspace_root();
    let version = get_salivo_version();
    // Intentionally create an incompatible platform target
    let fake_target = if cfg!(target_os = "windows") {
        TargetPlatform {
            os: DistOs::Linux,
            arch: DistArch::AArch64,
            triple: "aarch64-unknown-linux-gnu".to_string(),
        }
    } else {
        TargetPlatform {
            os: DistOs::Windows,
            arch: DistArch::X86_64,
            triple: "x86_64-pc-windows-msvc".to_string(),
        }
    };

    let mut archive = ToolchainArchive::create_from_workspace(
        &ws_root,
        &TargetPlatform::current(),
        &version,
        true,
    )
    .unwrap();
    archive.manifest.target_triple = fake_target.triple.clone();
    archive.manifest.os = fake_target.os.as_str().to_string();
    archive.manifest.arch = fake_target.arch.as_str().to_string();

    let install_dir = create_temp_test_dir("mismatch_install");
    let opts = InstallOptions {
        prefix: install_dir.clone(),
        force: false,
        verify_checksums: false,
        require_signature: false,
        trusted_public_key: None,
    };

    let install_res = ToolchainInstaller::install(&archive, &opts);
    assert!(
        install_res.is_err(),
        "Installer must reject mismatched architecture/OS target when --force is false"
    );

    // With force = true, installation is permitted
    let force_opts = InstallOptions {
        prefix: install_dir.clone(),
        force: true,
        verify_checksums: false,
        require_signature: false,
        trusted_public_key: None,
    };
    let force_res = ToolchainInstaller::install(&archive, &force_opts);
    assert!(
        force_res.is_ok(),
        "Installer must allow installation when --force is true"
    );

    let _ = fs::remove_dir_all(install_dir);
}

// ---------------------------------------------------------------------------
// TEST 4: Clean Installation into Isolated Prefix and Toolchain Status
// ---------------------------------------------------------------------------
#[test]
fn test_04_clean_installation_into_isolated_prefix_and_status() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();

    let out_dir = create_temp_test_dir("install_src");
    let archive_path = archive.save_to_dir(&out_dir).unwrap();

    let install_prefix = create_temp_test_dir("clean_prefix");
    let opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };

    let report = ToolchainInstaller::install_from_archive_file(&archive_path, &opts)
        .expect("Clean installation from archive file must succeed");

    assert_eq!(report.version, version);
    assert_eq!(report.target_triple, target.triple);
    assert!(report.installed_files.len() >= 10);
    assert!(report.path_instruction.contains("PATH"));

    let exe_ext = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    assert!(install_prefix
        .join("bin")
        .join(format!("sf{}", exe_ext))
        .exists());
    assert!(install_prefix
        .join("bin")
        .join(format!("salivo{}", exe_ext))
        .exists());
    assert!(install_prefix
        .join("bin")
        .join(format!("spm{}", exe_ext))
        .exists());
    assert!(install_prefix
        .join("lib")
        .join("salivo")
        .join("std")
        .join("core.sal")
        .exists());
    assert!(install_prefix
        .join("lib")
        .join("salivo")
        .join("rt")
        .join("salivo_task_runtime.c")
        .exists());
    assert!(install_prefix.join("dist_manifest.json").exists());

    // Verify ToolchainStatus reports healthy installation
    let status = ToolchainStatus::inspect(&install_prefix);
    assert!(status.installed);
    assert_eq!(status.version.as_deref(), Some(version.as_str()));
    assert!(status.compiler_available);
    assert!(status.spm_available);
    assert!(status.std_available);
    assert!(status.runtime_available);
    assert!(status.integrity_verified);
    assert!(status.corrupted_files.is_empty());

    let _ = fs::remove_dir_all(out_dir);
    let _ = fs::remove_dir_all(install_prefix);
}

// ---------------------------------------------------------------------------
// TEST 5: Version Reporting Consistency Across Distributed Toolchain
// ---------------------------------------------------------------------------
#[test]
fn test_05_version_reporting_consistency() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();

    let install_prefix = create_temp_test_dir("version_check_prefix");
    let opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };
    ToolchainInstaller::install(&archive, &opts).unwrap();

    let exe_ext = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    let sf_bin = install_prefix.join("bin").join(format!("sf{}", exe_ext));
    let salivo_bin = install_prefix
        .join("bin")
        .join(format!("salivo{}", exe_ext));
    let spm_bin = install_prefix.join("bin").join(format!("spm{}", exe_ext));

    if sf_bin.exists() {
        let out = Command::new(&sf_bin).arg("--version").output().unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(
            s.contains(&version),
            "sf --version output '{}' must contain canonical version '{}'",
            s,
            version
        );
    }

    if salivo_bin.exists() {
        let out = Command::new(&salivo_bin).arg("--version").output().unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(
            s.contains(&version),
            "salivo --version output '{}' must contain canonical version '{}'",
            s,
            version
        );
    }

    if spm_bin.exists() {
        let out = Command::new(&spm_bin).arg("--version").output().unwrap();
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(
            s.contains(&version),
            "spm --version output '{}' must contain canonical version '{}'",
            s,
            version
        );
    }

    let _ = fs::remove_dir_all(install_prefix);
}

// ---------------------------------------------------------------------------
// TEST 6: Clean Environment Standalone Compilation and Program Execution
// ---------------------------------------------------------------------------
#[test]
fn test_06_clean_environment_standalone_compilation_and_execution() {
    stage3_compiler::ensure();
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();

    let install_prefix = create_temp_test_dir("standalone_compiler_prefix");
    let opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };
    ToolchainInstaller::install(&archive, &opts).unwrap();

    let exe_ext = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    let installed_sf = install_prefix.join("bin").join(format!("sf{}", exe_ext));

    // Create standalone test program in an isolated directory
    let app_dir = create_temp_test_dir("standalone_app");
    let main_sal = app_dir.join("main.sal");
    fs::write(
        &main_sal,
        r#"
><salivo.std.math;

pub func main() -> int {
    let a = 20;
    let b = 22;
    let sum = a + b;
    outln("STANDALONE_SALIVO_SUCCESS");
    return 0;
}
"#,
    )
    .unwrap();

    // Compile program using ONLY the installed compiler with scrubbed environment
    let mut compile_cmd = Command::new(&installed_sf);
    compile_cmd.current_dir(&app_dir);
    compile_cmd.args(["build", "main.sal"]);
    // Scrub repository path environment variables
    compile_cmd.env_remove("SALIVO_STD_PATH");
    compile_cmd.env_remove("SALIVO_RT_DIR");
    compile_cmd.env_remove("SALIVO_CACHE_DIR");

    let compile_out = compile_cmd
        .output()
        .expect("Failed to execute installed compiler");
    let stderr = String::from_utf8_lossy(&compile_out.stderr);
    let stdout = String::from_utf8_lossy(&compile_out.stdout);
    assert!(
        compile_out.status.success(),
        "Standalone compiler failed!\nStdout: {}\nStderr: {}",
        stdout,
        stderr
    );

    let output_bin = app_dir.join("build").join(format!("main{}", exe_ext));
    assert!(
        output_bin.exists(),
        "Compiled binary must exist at {}",
        output_bin.display()
    );

    // Execute generated program
    let run_out = Command::new(&output_bin)
        .output()
        .expect("Failed to run compiled binary");
    let run_stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(
        run_stdout.contains("STANDALONE_SALIVO_SUCCESS"),
        "Program output mismatch: {}",
        run_stdout
    );

    let _ = fs::remove_dir_all(install_prefix);
    let _ = fs::remove_dir_all(app_dir);
}

// ---------------------------------------------------------------------------
// TEST 7: Clean Environment SPM Package Creation, Build, and Run
// ---------------------------------------------------------------------------
#[test]
fn test_07_clean_environment_spm_package_build_and_run() {
    stage3_compiler::ensure();
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();

    let install_prefix = create_temp_test_dir("spm_env_prefix");
    let opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };
    ToolchainInstaller::install(&archive, &opts).unwrap();

    let exe_ext = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    let installed_spm = install_prefix.join("bin").join(format!("spm{}", exe_ext));

    let pkg_root = create_temp_test_dir("my_spm_project");

    // 1. Initialize SPM project using installed spm
    let init_out = Command::new(&installed_spm)
        .current_dir(&pkg_root)
        .args(["init", "--template", "cli"])
        .output()
        .expect("Failed to run installed spm init");
    assert!(init_out.status.success(), "spm init must succeed");

    // 2. Build SPM project using installed spm with scrubbed environment
    let mut build_cmd = Command::new(&installed_spm);
    build_cmd.current_dir(&pkg_root);
    build_cmd.args(["build"]);
    build_cmd.env_remove("SALIVO_STD_PATH");
    build_cmd.env_remove("SALIVO_RT_DIR");

    let build_out = build_cmd
        .output()
        .expect("Failed to run installed spm build");
    let build_stdout = String::from_utf8_lossy(&build_out.stdout);
    let build_stderr = String::from_utf8_lossy(&build_out.stderr);
    assert!(
        build_out.status.success(),
        "Installed spm build failed!\nStdout: {}\nStderr: {}",
        build_stdout,
        build_stderr
    );

    // 3. Run SPM project using installed spm
    let mut run_cmd = Command::new(&installed_spm);
    run_cmd.current_dir(&pkg_root);
    run_cmd.args(["run"]);
    run_cmd.env_remove("SALIVO_STD_PATH");
    run_cmd.env_remove("SALIVO_RT_DIR");

    let run_out = run_cmd.output().expect("Failed to run installed spm run");
    assert!(run_out.status.success(), "Installed spm run must succeed");

    let _ = fs::remove_dir_all(install_prefix);
    let _ = fs::remove_dir_all(pkg_root);
}

// ---------------------------------------------------------------------------
// TEST 8: Atomic Toolchain Upgrade and Staging Workflow
// ---------------------------------------------------------------------------
#[test]
fn test_08_atomic_toolchain_upgrade_and_staging_workflow() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let install_prefix = create_temp_test_dir("upgrade_prefix");

    // 1. Initial Installation (v1.0.0)
    let archive_v1 =
        ToolchainArchive::create_from_workspace(&ws_root, &target, "1.0.0", true).unwrap();
    let opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };
    let rep1 = ToolchainInstaller::install(&archive_v1, &opts).unwrap();
    assert_eq!(rep1.version, "1.0.0");

    // 2. Perform Atomic Upgrade to v1.1.0
    let mut archive_v2 =
        ToolchainArchive::create_from_workspace(&ws_root, &target, "1.1.0", true).unwrap();
    archive_v2.manifest.version = "1.1.0".to_string();

    let rep2 =
        ToolchainInstaller::install(&archive_v2, &opts).expect("Atomic upgrade must succeed");
    assert_eq!(rep2.version, "1.1.0");

    let status = ToolchainStatus::inspect(&install_prefix);
    assert_eq!(status.version.as_deref(), Some("1.1.0"));
    assert!(status.integrity_verified);

    // Verify no lingering staging or backup directories remain
    if let Ok(entries) = fs::read_dir(&install_prefix) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            assert!(
                !name.starts_with(".staging"),
                "Staging directory '{}' must be cleaned up",
                name
            );
            assert!(
                !name.starts_with(".backup"),
                "Backup directory '{}' must be cleaned up",
                name
            );
        }
    }

    let _ = fs::remove_dir_all(install_prefix);
}

// ---------------------------------------------------------------------------
// TEST 9: Upgrade Failure and Automatic Rollback Recovery
// ---------------------------------------------------------------------------
#[test]
fn test_09_upgrade_failure_and_automatic_rollback_recovery() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let install_prefix = create_temp_test_dir("rollback_prefix");

    // 1. Install initial healthy toolchain v1.0.0
    let archive_v1 =
        ToolchainArchive::create_from_workspace(&ws_root, &target, "1.0.0", true).unwrap();
    let opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };
    ToolchainInstaller::install(&archive_v1, &opts).unwrap();

    let status_before = ToolchainStatus::inspect(&install_prefix);
    assert_eq!(status_before.version.as_deref(), Some("1.0.0"));

    // 2. Prepare corrupted v2 archive (tampered file content)
    let mut corrupted_archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, "2.0.0", true).unwrap();
    if let Some(f) = corrupted_archive.files.first_mut() {
        f.content = b"corrupted bytes".to_vec(); // Tamper with bytes without updating manifest
    }

    // 3. Attempt upgrade with checksum verification enabled
    let failed_upgrade = ToolchainInstaller::install(&corrupted_archive, &opts);
    assert!(failed_upgrade.is_err(), "Corrupted upgrade must fail");

    // 4. Verify system rolled back to original v1.0.0 installation
    let status_after = ToolchainStatus::inspect(&install_prefix);
    assert!(status_after.installed);
    assert_eq!(
        status_after.version.as_deref(),
        Some("1.0.0"),
        "System must remain at v1.0.0 after failed upgrade"
    );
    assert!(status_after.integrity_verified);

    let _ = fs::remove_dir_all(install_prefix);
}

// ---------------------------------------------------------------------------
// TEST 10: Clean Uninstallation Preserves User Projects and Caches
// ---------------------------------------------------------------------------
#[test]
fn test_10_clean_uninstallation_preserves_user_data() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let install_prefix = create_temp_test_dir("uninstall_prefix");

    // 1. Install toolchain
    let archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();
    let opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };
    ToolchainInstaller::install(&archive, &opts).unwrap();

    // 2. Create user data in the same directory tree
    let user_pkg_dir = install_prefix.join("packages").join("my_user_pkg");
    fs::create_dir_all(&user_pkg_dir).unwrap();
    fs::write(user_pkg_dir.join("salivo.toml"), "# user manifest").unwrap();

    let user_cache = install_prefix.join("registry_cache");
    fs::create_dir_all(&user_cache).unwrap();
    fs::write(user_cache.join("cached_meta.json"), "{}").unwrap();

    let user_config = install_prefix.join("config.toml");
    fs::write(&user_config, "[user]\nname = 'tester'").unwrap();

    // 3. Execute uninstallation
    let uninst_rep =
        ToolchainUninstaller::uninstall(&install_prefix).expect("Uninstallation must succeed");
    assert_eq!(uninst_rep.uninstalled_version, version);
    assert!(uninst_rep.removed_files_count >= 10);

    // 4. Verify toolchain binaries and manifests are removed
    let exe_ext = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    assert!(!install_prefix
        .join("bin")
        .join(format!("sf{}", exe_ext))
        .exists());
    assert!(!install_prefix.join("dist_manifest.json").exists());
    assert!(!install_prefix
        .join("lib")
        .join("salivo")
        .join("std")
        .exists());

    // 5. Verify user directories and files are fully preserved
    assert!(
        user_pkg_dir.join("salivo.toml").exists(),
        "User package files must be preserved!"
    );
    assert!(
        user_cache.join("cached_meta.json").exists(),
        "User cache must be preserved!"
    );
    assert!(user_config.exists(), "User config.toml must be preserved!");

    let _ = fs::remove_dir_all(install_prefix);
}

// ---------------------------------------------------------------------------
// TEST 11: SPM CLI Toolchain Commands Integration (dist, status, install, uninstall)
// ---------------------------------------------------------------------------
#[test]
fn test_11_spm_cli_toolchain_commands_integration() {
    let out_dir = create_temp_test_dir("spm_dist_cli_out");
    let dist_res = salivo_cli::spm_commands::dist_cmd(
        None,
        Some(out_dir.to_str().unwrap()),
        true,
        None,
        None,
        false,
    );
    assert!(dist_res.is_ok(), "spm dist must succeed");

    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive_path = out_dir.join(format!("salivo-{}-{}.tar.gz", version, target.triple));
    assert!(
        archive_path.exists(),
        "Distribution archive must exist at {}",
        archive_path.display()
    );

    let prefix_dir = create_temp_test_dir("spm_toolchain_prefix");
    let install_res = salivo_cli::spm_commands::toolchain_cmd(
        "install",
        Some(archive_path.to_str().unwrap()),
        Some(prefix_dir.to_str().unwrap()),
        false,
        None,
        false,
    );
    assert!(install_res.is_ok(), "spm toolchain install must succeed");

    let status_res = salivo_cli::spm_commands::toolchain_cmd(
        "status",
        None,
        Some(prefix_dir.to_str().unwrap()),
        false,
        None,
        false,
    );
    assert!(status_res.is_ok(), "spm toolchain status must succeed");

    let uninstall_res = salivo_cli::spm_commands::toolchain_cmd(
        "uninstall",
        None,
        Some(prefix_dir.to_str().unwrap()),
        false,
        None,
        false,
    );
    assert!(
        uninstall_res.is_ok(),
        "spm toolchain uninstall must succeed"
    );

    let _ = fs::remove_dir_all(out_dir);
    let _ = fs::remove_dir_all(prefix_dir);
}

// ---------------------------------------------------------------------------
// TEST 12: Full Distribution Lifecycle End-to-End
// ---------------------------------------------------------------------------
#[test]
fn test_12_full_distribution_lifecycle_end_to_end() {
    stage3_compiler::ensure();
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();

    // 1. Create Distribution Bundle
    let archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();
    let dist_dir = create_temp_test_dir("e2e_dist_dir");
    let archive_path = archive.save_to_dir(&dist_dir).unwrap();

    // 2. Verify SHA-256 Digest against SHA256 file
    let sha_path = dist_dir.join(format!("salivo-{}-{}.sha256", version, target.triple));
    let sha_text = fs::read_to_string(&sha_path).unwrap();
    let archive_bytes = fs::read(&archive_path).unwrap();
    let computed_hash = ToolchainArchive::compute_sha256(&archive_bytes);
    assert!(sha_text.contains(computed_hash.strip_prefix("sha256:").unwrap()));

    // 3. Install to Clean Room Prefix
    let prefix = create_temp_test_dir("e2e_install_prefix");
    let opts = InstallOptions {
        prefix: prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };
    ToolchainInstaller::install_from_archive_file(&archive_path, &opts).unwrap();

    // 4. Compile and Run Multi-Module Salivo App in Clean Environment
    let app_dir = create_temp_test_dir("e2e_app");
    fs::write(
        app_dir.join("main.sal"),
        r#"
><salivo.std.math;
><salivo.std.fs;

pub func main() -> int {
    let x = 100;
    let y = 250;
    let result = x + y;
    outln("E2E_LIFECYCLE_SUCCESS");
    return 0;
}
"#,
    )
    .unwrap();

    let exe_ext = if cfg!(target_os = "windows") {
        ".exe"
    } else {
        ""
    };
    let compiler = prefix.join("bin").join(format!("sf{}", exe_ext));

    let mut cmd = Command::new(&compiler);
    cmd.current_dir(&app_dir);
    cmd.args(["build", "main.sal"]);
    cmd.env_remove("SALIVO_STD_PATH");
    cmd.env_remove("SALIVO_RT_DIR");

    let build_out = cmd
        .output()
        .expect("Failed to build e2e app with distributed compiler");
    assert!(
        build_out.status.success(),
        "E2E compilation failed: {}",
        String::from_utf8_lossy(&build_out.stderr)
    );

    let output_bin = app_dir.join("build").join(format!("main{}", exe_ext));
    let run_out = Command::new(&output_bin)
        .output()
        .expect("Failed to execute e2e app");
    let stdout = String::from_utf8_lossy(&run_out.stdout);
    assert!(
        stdout.contains("E2E_LIFECYCLE_SUCCESS"),
        "Output mismatch: {}",
        stdout
    );

    let _ = fs::remove_dir_all(dist_dir);
    let _ = fs::remove_dir_all(prefix);
    let _ = fs::remove_dir_all(app_dir);
}

// ---------------------------------------------------------------------------
// TEST 13: Cross-Target Packaging Refuses to Package Host Binaries
// ---------------------------------------------------------------------------
#[test]
fn test_13_cross_target_refuses_to_package_host_binaries() {
    let ws_root = get_workspace_root();
    // Request a target that does not match host architecture
    let cross_target = if cfg!(target_arch = "x86_64") {
        TargetPlatform::from_triple("aarch64-unknown-linux-gnu")
    } else {
        TargetPlatform::from_triple("x86_64-unknown-linux-gnu")
    };
    let version = get_salivo_version();

    // Calling create_from_workspace for unbuilt cross target must fail rather than packaging host binary!
    let res = ToolchainArchive::create_from_workspace(&ws_root, &cross_target, &version, false);
    assert!(
        res.is_err(),
        "Cross-target packaging MUST fail when target-specific binary is missing, refusing to package host binary"
    );
    let err_str = res.err().unwrap().to_string();
    assert!(
        err_str.contains("Cross-target release binary") || err_str.contains("not found"),
        "Error message should clearly explain missing cross-target binary, got: {}",
        err_str
    );
}

// ---------------------------------------------------------------------------
// TEST 14: Manifest Self-Integrity Digest and Comprehensive Field Tampering Detection
// ---------------------------------------------------------------------------
#[test]
fn test_14_manifest_self_integrity_digest_and_tampering_detection() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive = ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true)
        .expect("Failed to create toolchain archive");

    assert!(
        archive.manifest.manifest_sha256.is_some(),
        "Manifest MUST include self-integrity digest"
    );
    assert!(
        archive.verify_integrity().is_ok(),
        "Initial archive integrity must be valid"
    );

    // 1. Tamper with OS
    let mut tampered_os = archive.clone();
    tampered_os.manifest.os = "hacked_os".to_string();
    assert!(
        tampered_os.verify_integrity().is_err(),
        "verify_integrity MUST fail when os field is tampered"
    );

    // 2. Tamper with Arch
    let mut tampered_arch = archive.clone();
    tampered_arch.manifest.arch = "riscv64".to_string();
    assert!(
        tampered_arch.verify_integrity().is_err(),
        "verify_integrity MUST fail when arch field is tampered"
    );

    // 3. Tamper with Components
    let mut tampered_comp = archive.clone();
    tampered_comp
        .manifest
        .components
        .push("backdoor".to_string());
    assert!(
        tampered_comp.verify_integrity().is_err(),
        "verify_integrity MUST fail when components list is tampered"
    );

    // 4. Tamper with Created At Unix
    let mut tampered_time = archive.clone();
    tampered_time.manifest.created_at_unix += 1000;
    assert!(
        tampered_time.verify_integrity().is_err(),
        "verify_integrity MUST fail when created_at_unix is tampered"
    );
}

// ---------------------------------------------------------------------------
// TEST 15: Companion .sha256 Checksum Consumed and Verified on Install
// ---------------------------------------------------------------------------
#[test]
fn test_15_companion_sha256_verification_and_tamper_rejection() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive = ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true)
        .expect("Failed to create toolchain archive");

    let dist_dir = create_temp_test_dir("companion_sha");
    let archive_path = archive
        .save_to_dir(&dist_dir)
        .expect("Failed to save archive");
    let companion_sha_path = dist_dir.join(format!("salivo-{}-{}.sha256", version, target.triple));
    assert!(
        companion_sha_path.exists(),
        "Companion .sha256 file must exist"
    );

    let prefix = create_temp_test_dir("companion_prefix");
    let opts = InstallOptions {
        prefix: prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };

    // Valid installation with correct companion .sha256
    let report = ToolchainInstaller::install_from_archive_file(&archive_path, &opts)
        .expect("Installation with valid companion sha256 must succeed");
    assert_eq!(report.version, version);

    // Tamper companion .sha256
    fs::write(
        &companion_sha_path,
        "deadbeefcafebabe000000000000000000000000000000000000000000000000  salivo.tar.gz\n",
    )
    .unwrap();
    let prefix_tampered = create_temp_test_dir("companion_tampered");
    let opts_tampered = InstallOptions {
        prefix: prefix_tampered.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };

    let fail_res = ToolchainInstaller::install_from_archive_file(&archive_path, &opts_tampered);
    assert!(
        fail_res.is_err(),
        "Installation MUST fail when companion .sha256 does not match physical archive file"
    );
    let err_str = fail_res.err().unwrap().to_string();
    assert!(
        err_str.contains("External archive SHA-256 checksum verification failed"),
        "Error message should mention external checksum mismatch, got: {}",
        err_str
    );

    let _ = fs::remove_dir_all(dist_dir);
    let _ = fs::remove_dir_all(prefix);
    let _ = fs::remove_dir_all(prefix_tampered);
}

// ---------------------------------------------------------------------------
// TEST 16: Duplicate Archive Entries Explicitly Rejected
// ---------------------------------------------------------------------------
#[test]
fn test_16_duplicate_archive_entries_rejected() {
    use flate2::write::GzEncoder;
    use flate2::Compression;

    let temp_dir = create_temp_test_dir("dup_archive_test");
    let tar_path = temp_dir.join("duplicate.tar.gz");

    let file = File::create(&tar_path).unwrap();
    let gz = GzEncoder::new(file, Compression::default());
    let mut builder = tar::Builder::new(gz);

    // Append manifest
    let manifest_bytes = b"{\"name\":\"salivo\",\"version\":\"1.0.0\",\"target_triple\":\"x86_64\",\"os\":\"linux\",\"arch\":\"x86_64\",\"created_at_unix\":0,\"components\":[],\"files\":{}}";
    let mut h1 = tar::Header::new_gnu();
    h1.set_size(manifest_bytes.len() as u64);
    h1.set_mode(0o644);
    h1.set_cksum();
    builder
        .append_data(&mut h1, "dist_manifest.json", &manifest_bytes[..])
        .unwrap();

    // Append duplicate file entry
    let payload = b"fn main() {}";
    let mut h2 = tar::Header::new_gnu();
    h2.set_size(payload.len() as u64);
    h2.set_mode(0o644);
    h2.set_cksum();
    builder
        .append_data(&mut h2, "std/core.sal", &payload[..])
        .unwrap();

    let mut h3 = tar::Header::new_gnu();
    h3.set_size(payload.len() as u64);
    h3.set_mode(0o644);
    h3.set_cksum();
    builder
        .append_data(&mut h3, "std/core.sal", &payload[..])
        .unwrap();

    let gz_inner = builder.into_inner().unwrap();
    gz_inner.finish().unwrap();

    let load_res = ToolchainArchive::load_from_file(&tar_path);
    assert!(
        load_res.is_err(),
        "Loading archive with duplicate file entries MUST fail"
    );
    let err_str = load_res.err().unwrap().to_string();
    assert!(
        err_str.contains("duplicate file entry"),
        "Error must report duplicate entry, got: {}",
        err_str
    );

    let _ = fs::remove_dir_all(temp_dir);
}

// ---------------------------------------------------------------------------
// TEST 17: Production Mode Strictness Rejects Missing Release Binaries
// ---------------------------------------------------------------------------
#[test]
fn test_17_production_mode_strictness_rejects_missing_release_binaries() {
    let temp_empty_ws = create_temp_test_dir("empty_ws");
    let target = TargetPlatform::current();
    let version = get_salivo_version();

    // In a directory without target/release binaries, allow_debug = false MUST fail immediately
    let res = ToolchainArchive::create_from_workspace(&temp_empty_ws, &target, &version, false);
    assert!(
        res.is_err(),
        "Production release packaging without release binaries MUST fail with allow_debug = false"
    );

    let _ = fs::remove_dir_all(temp_empty_ws);
}

// ---------------------------------------------------------------------------
// TEST 18: Ed25519 Toolchain Signing, Trust Root Authority, and Signature Verification
// ---------------------------------------------------------------------------
#[test]
fn test_18_ed25519_toolchain_signing_and_signature_verification() {
    use salivo_common::ed25519::Ed25519Keypair;

    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let dist_dir = create_temp_test_dir("dist_signed");
    let install_prefix = create_temp_test_dir("prefix_signed");

    // 1. Generate publisher keypair
    let publisher_keypair = Ed25519Keypair::generate();
    let pubkey_hex = publisher_keypair.public_key.to_hex();

    let wrong_keypair = Ed25519Keypair::generate();
    let wrong_pubkey_hex = wrong_keypair.public_key.to_hex();

    // 2. Package and sign archive
    let mut archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();
    assert!(archive.manifest.signature.is_none());

    archive.sign(&publisher_keypair);
    assert_eq!(
        archive.manifest.publisher_key.as_deref(),
        Some(pubkey_hex.as_str())
    );
    assert!(archive.manifest.signature.is_some());

    // 3. In-memory authenticity verification
    assert!(
        archive.verify_authenticity(Some(&pubkey_hex)).is_ok(),
        "Verification with matching trusted public key must succeed"
    );

    // Verifying authenticity without a pinned key when publisher is NOT in trusted roots MUST fail
    let unpinned_untrusted_res = archive.verify_authenticity(None);
    assert!(
        unpinned_untrusted_res.is_err(),
        "Verification of self-signed archive from unknown publisher without pinned key MUST fail"
    );
    let unpinned_err = unpinned_untrusted_res.err().unwrap().to_string();
    assert!(
        unpinned_err.contains("Untrusted publisher public key"),
        "Error must report untrusted publisher key, got: {}",
        unpinned_err
    );

    let wrong_key_res = archive.verify_authenticity(Some(&wrong_pubkey_hex));
    assert!(
        wrong_key_res.is_err(),
        "Verification with non-matching trusted public key MUST fail"
    );
    let wrong_err = wrong_key_res.err().unwrap().to_string();
    assert!(
        wrong_err.contains("Publisher public key mismatch"),
        "Error must report publisher key mismatch, got: {}",
        wrong_err
    );

    // 4. Save archive to disk (writing .tar.gz, .manifest.json, .sha256, and .sig)
    let archive_path = archive.save_to_dir(&dist_dir).unwrap();
    let sig_path = dist_dir.join(format!("salivo-{}-{}.sig", version, target.triple));
    assert!(
        sig_path.exists(),
        "Companion .sig file must be written when signed"
    );

    let sig_content = fs::read_to_string(&sig_path).unwrap();
    assert!(sig_content.contains(&pubkey_hex));

    // 5. Test rejected installation when requiring signature without trusted root or pinned key
    let unpinned_opts = InstallOptions {
        prefix: create_temp_test_dir("prefix_untrusted"),
        force: false,
        verify_checksums: true,
        require_signature: true,
        trusted_public_key: None,
    };
    let unpinned_install_res =
        ToolchainInstaller::install_from_archive_file(&archive_path, &unpinned_opts);
    assert!(
        unpinned_install_res.is_err(),
        "Installation with require_signature=true on untrusted publisher key MUST fail"
    );

    // 6. Install from archive with explicitly pinned trusted key
    let install_opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: true,
        trusted_public_key: Some(pubkey_hex.clone()),
    };

    let report = ToolchainInstaller::install_from_archive_file(&archive_path, &install_opts)
        .expect("Toolchain installation with verified Ed25519 signature must succeed");
    assert_eq!(report.version, version);

    // 7. Inspect toolchain status
    let status = ToolchainStatus::inspect(&install_prefix);
    assert!(status.installed);
    assert!(status.integrity_verified);
    assert!(status.signature_verified);
    assert_eq!(status.publisher_key.as_deref(), Some(pubkey_hex.as_str()));

    // 8. Test rejected installation with untrusted key
    let bad_opts = InstallOptions {
        prefix: create_temp_test_dir("prefix_bad_key"),
        force: false,
        verify_checksums: true,
        require_signature: true,
        trusted_public_key: Some(wrong_pubkey_hex),
    };
    let bad_res = ToolchainInstaller::install_from_archive_file(&archive_path, &bad_opts);
    assert!(
        bad_res.is_err(),
        "Installation MUST fail when publisher key does not match trusted public key"
    );

    // 9. Test forged official release keypair is rejected (attacker has no private key)
    use salivo_cli::distribution::OFFICIAL_SALIVO_RELEASE_KEYS;
    let mut forged_archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();
    let attacker_keypair = Ed25519Keypair::generate();
    forged_archive.sign(&attacker_keypair);
    // Attacker tampers manifest to claim official trust root public key
    forged_archive.manifest.publisher_key =
        Some(OFFICIAL_SALIVO_RELEASE_KEYS[0].public_key_hex.to_string());
    assert!(
        forged_archive.verify_authenticity(None).is_err(),
        "Forged archive claiming official release key with non-matching signature MUST fail"
    );

    // 10. Test explicit TrustStore registration trusts custom release authorities
    use salivo_cli::distribution::TrustStore;
    let custom_keypair = Ed25519Keypair::generate();
    let custom_pubkey_hex = custom_keypair.public_key.to_hex();
    let mut custom_archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();
    custom_archive.sign(&custom_keypair);

    // Before adding to trust store, unpinned verification fails
    assert!(custom_archive.verify_authenticity(None).is_err());

    // Register into explicit trust store
    let added_path =
        TrustStore::add_trusted_key("test_custom_authority", &custom_pubkey_hex).unwrap();
    assert!(
        custom_archive.verify_authenticity(None).is_ok(),
        "Custom key registered in TrustStore MUST be authenticated"
    );
    let _ = fs::remove_file(added_path);

    // 11. Test SALIVO_TRUSTED_RELEASE_KEY environment variable override
    let env_keypair = Ed25519Keypair::generate();
    let env_pubkey_hex = env_keypair.public_key.to_hex();
    let mut env_archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();
    env_archive.sign(&env_keypair);

    assert!(env_archive.verify_authenticity(None).is_err());
    std::env::set_var("SALIVO_TRUSTED_RELEASE_KEY", &env_pubkey_hex);
    assert!(
        env_archive.verify_authenticity(None).is_ok(),
        "Key listed in SALIVO_TRUSTED_RELEASE_KEY MUST be authenticated"
    );
    std::env::remove_var("SALIVO_TRUSTED_RELEASE_KEY");

    // 12. Verify developer keys in KeyManager are NOT automatically trusted
    let dev_key_res =
        salivo_cli::key_manager::KeyManager::generate_key(Some("local_developer_only_key"));
    if let Ok(_) = dev_key_res {
        let mut dev_archive =
            ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();
        let dev_keypair =
            salivo_cli::key_manager::KeyManager::load_key("local_developer_only_key").unwrap();
        dev_archive.sign(&dev_keypair);
        assert!(
            dev_archive.verify_authenticity(None).is_err(),
            "Developer key in ~/.salivo/keys MUST NOT be implicitly trusted for toolchain releases"
        );
        let keys_dir = salivo_cli::key_manager::KeyManager::keys_dir();
        let _ = fs::remove_file(keys_dir.join("local_developer_only_key.key"));
        let _ = fs::remove_file(keys_dir.join("local_developer_only_key.pub"));
    }

    let _ = fs::remove_dir_all(dist_dir);
    let _ = fs::remove_dir_all(install_prefix);
    let _ = fs::remove_dir_all(unpinned_opts.prefix);
    let _ = fs::remove_dir_all(bad_opts.prefix);
}

// ---------------------------------------------------------------------------
// TEST 19: Crash Recovery Restores Broken Toolchain from Leftover Backup
// ---------------------------------------------------------------------------
#[test]
fn test_19_crash_recovery_restores_broken_install_from_backup() {
    let ws_root = get_workspace_root();
    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let install_prefix = create_temp_test_dir("crash_recovery_prefix");

    // 1. Install initial healthy toolchain
    let archive =
        ToolchainArchive::create_from_workspace(&ws_root, &target, &version, true).unwrap();
    let opts = InstallOptions {
        prefix: install_prefix.clone(),
        force: false,
        verify_checksums: true,
        require_signature: false,
        trusted_public_key: None,
    };
    ToolchainInstaller::install(&archive, &opts).unwrap();

    let status_initial = ToolchainStatus::inspect(&install_prefix);
    assert!(status_initial.installed);
    assert!(status_initial.integrity_verified);

    // 2. Simulate multiple interrupted upgrade commits:
    // Create older stale backup
    let older_backup_dir = install_prefix.join(".backup_11111_1000000000");
    fs::create_dir_all(&older_backup_dir).unwrap();
    fs::write(older_backup_dir.join("stale.tmp"), b"stale_content").unwrap();

    // Create newest backup containing genuine toolchain files
    let newest_backup_dir = install_prefix.join(".backup_12345_2000000000");
    fs::create_dir_all(&newest_backup_dir).unwrap();

    let entries: Vec<_> = fs::read_dir(&install_prefix).unwrap().flatten().collect();
    for entry in entries {
        let path = entry.path();
        let name = entry.file_name();
        if !name.to_string_lossy().starts_with(".backup_") {
            let target_p = newest_backup_dir.join(name);
            let mut renamed = false;
            for _ in 0..10 {
                if fs::rename(&path, &target_p).is_ok() {
                    renamed = true;
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            if !renamed {
                fs::rename(&path, &target_p).unwrap();
            }
        }
    }

    // Also leave an orphaned .staging directory to simulate an incomplete transaction
    let staging_dir = install_prefix.join(".staging_12345_2000000000");
    fs::create_dir_all(&staging_dir).unwrap();
    fs::write(staging_dir.join("partial.tmp"), b"incomplete").unwrap();

    // Verify prefix is currently broken
    let live_manifest = install_prefix.join("dist_manifest.json");
    assert!(
        !live_manifest.exists(),
        "Prefix should be broken before recovery"
    );

    // 3. Trigger automatic crash recovery
    let recovered = ToolchainInstaller::recover_interrupted_install(&install_prefix)
        .expect("Crash recovery must succeed");
    assert!(
        recovered,
        "Crash recovery must indicate that it restored from backup"
    );

    // 4. Verify live installation has been restored from the newest valid backup
    assert!(live_manifest.exists(), "Live manifest must be restored");
    assert!(
        !newest_backup_dir.exists(),
        "Newest backup directory must be cleaned up after restore"
    );
    assert!(
        !older_backup_dir.exists(),
        "Older backup directory must be cleaned up after restore"
    );
    assert!(
        !staging_dir.exists(),
        "Orphaned staging directory must be cleaned up"
    );

    // 5. Inspect status to verify complete operational integrity
    let status_after = ToolchainStatus::inspect(&install_prefix);
    assert!(status_after.installed);
    assert_eq!(status_after.version.as_deref(), Some(version.as_str()));
    assert!(status_after.integrity_verified);

    let _ = fs::remove_dir_all(install_prefix);
}

// ---------------------------------------------------------------------------
// TEST 20: Release Key File, require-official-key, and Environment Variable Signing Security
// ---------------------------------------------------------------------------
#[test]
fn test_20_key_file_and_env_var_signing() {
    use salivo_common::ed25519::Ed25519Keypair;

    let keypair = Ed25519Keypair::generate();
    let secret_hex = keypair.secret_key.to_hex();
    let pubkey_hex = keypair.public_key.to_hex();

    let temp_dir = create_temp_test_dir("key_file_test");
    let key_file_path = temp_dir.join("release.key");
    fs::write(&key_file_path, &secret_hex).unwrap();

    let out_dir = temp_dir.join("dist");
    let dist_res = salivo_cli::spm_commands::dist_cmd(
        None,
        Some(out_dir.to_str().unwrap()),
        true,
        None,
        Some(key_file_path.to_str().unwrap()),
        false,
    );
    assert!(dist_res.is_ok(), "spm dist with --key-file must succeed");

    let target = TargetPlatform::current();
    let version = get_salivo_version();
    let archive_path = out_dir.join(format!("salivo-{}-{}.tar.gz", version, target.triple));
    let archive = ToolchainArchive::load_from_file(&archive_path).unwrap();

    assert_eq!(
        archive.manifest.publisher_key.as_deref(),
        Some(pubkey_hex.as_str())
    );
    assert!(archive.verify_authenticity(Some(&pubkey_hex)).is_ok());

    // Verify that attempting official release packaging with an unauthorized key fails immediately
    let unauth_official_res = salivo_cli::spm_commands::dist_cmd(
        None,
        Some(out_dir.to_str().unwrap()),
        true,
        None,
        Some(key_file_path.to_str().unwrap()),
        true, // require_official_key
    );
    assert!(
        unauth_official_res.is_err(),
        "spm dist with --require-official-key using unauthorized key MUST fail"
    );
    let err_str = unauth_official_res.err().unwrap().to_string();
    assert!(
        err_str.contains("not registered in OFFICIAL_SALIVO_RELEASE_KEYS"),
        "Error message must indicate failure of official release root registration, got: {}",
        err_str
    );

    let _ = fs::remove_dir_all(temp_dir);
}

// ---------------------------------------------------------------------------
// TEST 21: Path Traversal And Absolute Entries Rejected Before Any Checksum Or Manifest Check
// ---------------------------------------------------------------------------

/// Appends a regular-file entry with a raw name, bypassing tar::Builder's own path checks,
/// so crafted names such as "../evil.txt" reach the archive as written.
fn append_raw_entry(
    builder: &mut tar::Builder<flate2::write::GzEncoder<File>>,
    name: &str,
    data: &[u8],
) {
    let mut header = tar::Header::new_gnu();
    {
        let field = &mut header.as_old_mut().name;
        assert!(
            name.len() < field.len(),
            "entry name too long for the test helper"
        );
        field.fill(0);
        field[..name.len()].copy_from_slice(name.as_bytes());
    }
    header.set_entry_type(tar::EntryType::Regular);
    header.set_size(data.len() as u64);
    header.set_mode(0o644);
    header.set_cksum();
    builder.append(&header, data).unwrap();
}

/// Writes a toolchain .tar.gz whose manifest lists `listed` (path -> checksum) and which holds
/// one payload entry named `entry`.
fn write_crafted_toolchain_archive(path: &std::path::Path, listed: &[(&str, &str)], entry: &str) {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    let target = TargetPlatform::current();
    let files: serde_json::Map<String, serde_json::Value> = listed
        .iter()
        .map(|(p, c)| (p.to_string(), serde_json::Value::String(c.to_string())))
        .collect();
    let manifest = serde_json::json!({
        "name": "salivo",
        "version": "1.0.0",
        "target_triple": target.triple,
        "os": target.os.as_str(),
        "arch": target.arch.as_str(),
        "created_at_unix": 0,
        "components": ["std"],
        "files": files,
    });
    let manifest_bytes = serde_json::to_vec(&manifest).unwrap();

    let file = File::create(path).unwrap();
    let mut builder = tar::Builder::new(GzEncoder::new(file, Compression::default()));
    append_raw_entry(&mut builder, "dist_manifest.json", &manifest_bytes);
    append_raw_entry(&mut builder, entry, b"owned\n");
    builder.into_inner().unwrap().finish().unwrap();
}

#[test]
fn test_21_path_traversal_rejected_before_checksum_and_manifest_checks() {
    let temp_dir = create_temp_test_dir("path_traversal");
    let wrong_sum = "sha256:0000000000000000000000000000000000000000000000000000000000000000";

    // (entry name, manifest listing, write a wrong companion .sha256?)
    let cases: Vec<(&str, Vec<(&str, &str)>, bool)> = vec![
        // Not in the manifest: today this reports an unindexed file.
        ("../evil.txt", vec![], false),
        // Listed with a wrong checksum: today this reports a checksum mismatch.
        ("../evil.txt", vec![("../evil.txt", wrong_sum)], false),
        // A wrong companion .sha256: today this reports the external checksum failure.
        ("../evil.txt", vec![], true),
        ("..\\evil.txt", vec![], false),
        ("std/../../evil.txt", vec![], false),
        ("/tmp/salivo_dist_abs_evil.txt", vec![], false),
    ];

    for (i, (entry, listed, bad_companion)) in cases.iter().enumerate() {
        let case_dir = temp_dir.join(format!("case_{}", i));
        fs::create_dir_all(&case_dir).unwrap();
        let archive_path = case_dir.join("salivo-crafted.tar.gz");
        write_crafted_toolchain_archive(&archive_path, listed, entry);
        if *bad_companion {
            fs::write(
                case_dir.join("salivo-crafted.sha256"),
                "0000000000000000000000000000000000000000000000000000000000000000  salivo-crafted.tar.gz\n",
            )
            .unwrap();
        }
        let expected = format!(
            "Security violation: Path traversal or absolute path in archive file: '{}'",
            entry
        );

        if !*bad_companion {
            let load_err = ToolchainArchive::load_from_file(&archive_path)
                .err()
                .unwrap_or_else(|| panic!("loading an archive with entry '{}' must fail", entry))
                .to_string();
            assert!(
                load_err.contains(&expected),
                "load of entry '{}' must report path traversal, got: {}",
                entry,
                load_err
            );
        }

        let prefix = case_dir.join("prefix").join("install");
        let opts = InstallOptions {
            prefix: prefix.clone(),
            force: true,
            verify_checksums: true,
            require_signature: false,
            trusted_public_key: None,
        };
        let install_err = ToolchainInstaller::install_from_archive_file(&archive_path, &opts)
            .err()
            .unwrap_or_else(|| panic!("installing an archive with entry '{}' must fail", entry))
            .to_string();
        assert!(
            install_err.contains(&expected),
            "install of entry '{}' must report path traversal, got: {}",
            entry,
            install_err
        );
        assert!(
            !install_err.contains("hecksum") && !install_err.contains("unindexed"),
            "entry '{}' must be rejected before any checksum or manifest check, got: {}",
            entry,
            install_err
        );
        assert!(!case_dir.join("prefix").join("evil.txt").exists());
        assert!(!case_dir.join("evil.txt").exists());
    }
    assert!(!std::path::Path::new("/tmp/salivo_dist_abs_evil.txt").exists());

    let _ = fs::remove_dir_all(temp_dir);
}

// ---------------------------------------------------------------------------
// TEST 22: Symlink And Hardlink Entries Rejected (Traversal Through A Link)
// ---------------------------------------------------------------------------

/// Appends a link entry (`kind` is Symlink or Link) with raw name and target bytes.
fn append_raw_link_entry(
    builder: &mut tar::Builder<flate2::write::GzEncoder<File>>,
    kind: tar::EntryType,
    name: &str,
    target: &str,
) {
    let mut header = tar::Header::new_gnu();
    {
        let old = header.as_old_mut();
        old.name.fill(0);
        old.name[..name.len()].copy_from_slice(name.as_bytes());
        old.linkname.fill(0);
        old.linkname[..target.len()].copy_from_slice(target.as_bytes());
    }
    header.set_entry_type(kind);
    header.set_size(0);
    header.set_mode(0o777);
    header.set_cksum();
    builder.append(&header, &[][..]).unwrap();
}

#[test]
fn test_22_symlink_and_hardlink_entries_rejected() {
    use flate2::write::GzEncoder;
    use flate2::Compression;
    let temp_dir = create_temp_test_dir("link_traversal");
    let target = TargetPlatform::current();
    let payload = b"owned\n";

    for (i, kind) in [tar::EntryType::Symlink, tar::EntryType::Link]
        .into_iter()
        .enumerate()
    {
        let case_dir = temp_dir.join(format!("case_{}", i));
        fs::create_dir_all(&case_dir).unwrap();
        let archive_path = case_dir.join("salivo-links.tar.gz");

        // Both names pass the name check, and the manifest lists both with their real checksums,
        // so only the link itself can stop `tc/x -> ../../..` followed by `tc/x/evil`.
        let manifest = serde_json::json!({
            "name": "salivo",
            "version": "1.0.0",
            "target_triple": target.triple,
            "os": target.os.as_str(),
            "arch": target.arch.as_str(),
            "created_at_unix": 0,
            "components": ["std"],
            "files": {
                "tc/x": ToolchainArchive::compute_sha256(b""),
                "tc/x/evil": ToolchainArchive::compute_sha256(payload),
            },
        });
        let manifest_bytes = serde_json::to_vec(&manifest).unwrap();
        let file = File::create(&archive_path).unwrap();
        let mut builder = tar::Builder::new(GzEncoder::new(file, Compression::default()));
        append_raw_entry(&mut builder, "dist_manifest.json", &manifest_bytes);
        append_raw_link_entry(&mut builder, kind, "tc/x", "../../..");
        append_raw_entry(&mut builder, "tc/x/evil", payload);
        builder.into_inner().unwrap().finish().unwrap();

        let expected =
            "Security violation: symlink or hardlink entry in archive file: 'tc/x' -> '../../..'";
        let load_err = ToolchainArchive::load_from_file(&archive_path)
            .err()
            .unwrap_or_else(|| panic!("loading an archive with a {:?} entry must fail", kind))
            .to_string();
        assert!(
            load_err.contains(expected),
            "load with a {:?} entry must report the link, got: {}",
            kind,
            load_err
        );

        let prefix = case_dir.join("a").join("b").join("prefix");
        let opts = InstallOptions {
            prefix: prefix.clone(),
            force: true,
            verify_checksums: true,
            require_signature: false,
            trusted_public_key: None,
        };
        let install_err = ToolchainInstaller::install_from_archive_file(&archive_path, &opts)
            .err()
            .unwrap_or_else(|| panic!("installing an archive with a {:?} entry must fail", kind))
            .to_string();
        assert!(
            install_err.contains(expected),
            "install with a {:?} entry must report the link, got: {}",
            kind,
            install_err
        );
        assert!(!case_dir.join("evil").exists());
        assert!(!case_dir.join("a").join("evil").exists());
        assert!(!case_dir.join("a").join("b").join("evil").exists());
    }

    let _ = fs::remove_dir_all(temp_dir);
}
