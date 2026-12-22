// SPDX-License-Identifier: FSL-1.1-ALv2
use std::fs;
use std::process::Command;

fn run_workspace_test(
    test_name: &str,
    files: &[(&str, &str)],
    expected_exit_code: i32,
    expect_stdout: &str,
    expect_stderr: &str,
) {
    let test_dir = std::env::temp_dir().join(format!(
        "salivo_ws_test_{}_{}",
        std::process::id(),
        test_name
    ));
    if test_dir.exists() {
        let _ = fs::remove_dir_all(&test_dir);
    }
    fs::create_dir_all(&test_dir).unwrap();

    for (path, content) in files {
        let full_path = test_dir.join(path);
        if let Some(parent) = full_path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&full_path, content).unwrap();
    }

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

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
    let cmd_arg = if expected_exit_code == 0 && !expect_stdout.is_empty() {
        "run"
    } else {
        "check"
    };

    let output = cmd
        .env("PATH", &llvm_path)
        .current_dir(&test_dir)
        .arg(cmd_arg)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);

    let exit_code = output.status.code().unwrap_or(-1);

    if expected_exit_code != -1 && exit_code != expected_exit_code {
        println!("Test: {}", test_name);
        println!("STDOUT:\n{}", stdout);
        println!("STDERR:\n{}", stderr);
        assert_eq!(exit_code, expected_exit_code, "Exit code mismatch");
    }

    if !expect_stdout.is_empty() && !stdout.contains(expect_stdout) {
        println!("Test: {}", test_name);
        println!("STDOUT:\n{}", stdout);
        assert!(stdout.contains(expect_stdout), "Missing expected stdout");
    }

    if !expect_stderr.is_empty() && !stderr.contains(expect_stderr) {
        println!("Test: {}", test_name);
        println!("STDERR:\n{}", stderr);
        assert!(stderr.contains(expect_stderr), "Missing expected stderr");
    }

    // Cleanup after assertions
    for _ in 0..5 {
        if fs::remove_dir_all(&test_dir).is_ok() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn test_ws_single_package() {
    run_workspace_test(
        "single_pkg",
        &[
            (
                "salivo.toml",
                r#"
[package]
name = "my_app"
version = "0.1.0"
"#,
            ),
            (
                "src/main.sal",
                r#"
func main() -> int { return 42; }
"#,
            ),
        ],
        0,
        "",
        "",
    );
}

#[test]
fn test_ws_missing_manifest() {
    run_workspace_test(
        "missing_manifest",
        &[("src/main.sal", "func main() -> int { return 0; }")],
        1,
        "",
        "has no salivo.toml: create a package with `spm new`",
    ); // D8.5: a directory without a manifest is a build error naming the fix
}

#[test]
fn test_ws_missing_entry() {
    run_workspace_test(
        "missing_entry",
        &[
            (
                "salivo.toml",
                r#"
[package]
name = "my_app"
version = "0.1.0"
type = "bin"
"#,
            ),
            ("src/dummy.sal", ""),
        ],
        1,
        "",
        "missing src/main.sal",
    );
}

#[test]
fn test_ws_workspace() {
    run_workspace_test(
        "valid_workspace",
        &[
            (
                "salivo.toml",
                r#"
[workspace]
members = ["core", "app"]
"#,
            ),
            (
                "core/salivo.toml",
                r#"
[package]
name = "core"
version = "1.0.0"
type = "lib"
"#,
            ),
            (
                "core/src/lib.sal",
                r#"
module core;
pub func core_func() -> int { return 100; }
"#,
            ),
            (
                "app/salivo.toml",
                r#"
[package]
name = "app"
version = "1.0.0"
[dependencies]
core = { path = "../core" }
"#,
            ),
            (
                "app/src/main.sal",
                r#"
><core;
func main() -> int { return core.core_func(); }
"#,
            ),
        ],
        0,
        "",
        "",
    );
}

#[test]
fn test_ws_cycle() {
    run_workspace_test(
        "cycle",
        &[
            (
                "salivo.toml",
                r#"
[workspace]
members = ["a", "b"]
"#,
            ),
            (
                "a/salivo.toml",
                r#"
[package]
name = "a"
version = "1.0"
[dependencies]
b = { path = "../b" }
"#,
            ),
            ("a/src/lib.sal", ""),
            (
                "b/salivo.toml",
                r#"
[package]
name = "b"
version = "1.0"
[dependencies]
a = { path = "../a" }
"#,
            ),
            ("b/src/lib.sal", ""),
        ],
        1,
        "",
        "Circular dependency detected",
    );
}

#[test]
fn test_ws_multiple_entry_points() {
    run_workspace_test(
        "multiple_entry",
        &[
            (
                "salivo.toml",
                r#"
[package]
name = "lib_with_main"
version = "1.0.0"
type = "lib"
"#,
            ),
            ("src/lib.sal", ""),
            ("src/main.sal", ""),
        ],
        1,
        "",
        "contains multiple executable entry points",
    );
}
