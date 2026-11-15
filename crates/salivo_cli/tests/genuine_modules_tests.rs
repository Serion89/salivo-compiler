// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn llvm_path() -> String {
    let mut paths = Vec::<PathBuf>::new();

    if cfg!(target_os = "windows") {
        if let Ok(prefix) = std::env::var("LLVM_SYS_160_PREFIX") {
            paths.push(PathBuf::from(prefix).join("bin"));
        } else {
            paths.push(PathBuf::from(r"C:\Program Files\LLVM\bin"));
        }
    }

    if let Some(existing) = std::env::var_os("PATH") {
        paths.extend(std::env::split_paths(&existing));
    }

    std::env::join_paths(paths)
        .expect("failed to construct PATH")
        .to_string_lossy()
        .into_owned()
}

fn run_test(test_name: &str, source: &str, expected_stdout: &str, expected_exit_code: i32) {
    let test_dir = std::env::temp_dir().join(format!(
        "salivo_genuine_test_dir_{}_{}",
        std::process::id(),
        test_name
    ));
    fs::create_dir_all(&test_dir).unwrap();
    let test_file = test_dir.join(format!("{}.sal", test_name));
    fs::write(&test_file, source).unwrap();
    let llvm_path = llvm_path();

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
    let output = cmd
        .env("PATH", &llvm_path)
        .arg("run")
        .arg(&test_file)
        .output()
        .unwrap();

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let exit_code = output.status.code().unwrap_or(-1);

    assert_eq!(
        exit_code, expected_exit_code,
        "Exit code mismatch on {}\nSTDOUT: {}\nSTDERR: {}",
        test_name, stdout, stderr
    );

    assert!(
        stdout.contains(expected_stdout.trim()),
        "Stdout mismatch on {}\nEXPECTED: {}\nGOT STDOUT: {}\nSTDERR: {}",
        test_name,
        expected_stdout,
        stdout,
        stderr
    );
}

#[test]
fn test_genuine_crypto_module() {
    let source = r#"
module main;
><salivo.std.crypto;

func main() -> int {
    let ok = crypto.testcrypto();
    if (ok) {
        outln("CRYPTO_TESTS_OK");
        return 0;
    }
    return 1;
}
"#;
    run_test("genuine_crypto", source, "CRYPTO_TESTS_OK", 0);
}

#[test]
fn test_genuine_sync_module() {
    let source = r#"
module main;
><salivo.std.sync;

func main() -> int {
    let ok = sync.testsync();
    if (ok) {
        outln("SYNC_TESTS_OK");
        return 0;
    }
    return 1;
}
"#;
    run_test("genuine_sync", source, "SYNC_TESTS_OK", 0);
}

#[test]
fn test_genuine_time_module() {
    let source = r#"
module main;
><salivo.std.time;

func main() -> int {
    let ok = time.testtime();
    if (ok) {
        outln("TIME_TESTS_OK");
        return 0;
    }
    return 1;
}
"#;
    run_test("genuine_time", source, "TIME_TESTS_OK", 0);
}

#[test]
fn test_genuine_collections_module() {
    let source = r#"
module main;
><salivo.std.collections;

func main() -> int {
    let ok = collections.testcollections();
    if (ok) {
        outln("COLLECTIONS_TESTS_OK");
        return 0;
    }
    return 1;
}
"#;
    run_test("genuine_collections", source, "COLLECTIONS_TESTS_OK", 0);
}

#[test]
fn test_genuine_fs_module() {
    let source = r#"
module main;
><salivo.std.fs;

func main() -> int {
    let p = fs.pathjoin("a/b", "c.txt");
    if (p == "a/b/c.txt") {
        outln("FS_TESTS_OK");
        return 0;
    }
    return 1;
}
"#;
    run_test("genuine_fs", source, "FS_TESTS_OK", 0);
}
