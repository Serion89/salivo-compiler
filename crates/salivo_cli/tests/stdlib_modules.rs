// SPDX-License-Identifier: FSL-1.1-ALv2
//! Runs the std library module tests in tests/stdlib (text, encoding, uuid, stats, datetime, json,
//! csv, ini, template, log, regex, MongoDB offline). Each program asserts internally and prints
//! "<name> ok". The live MongoDB test runs only when SALIVO_MONGO_URL is set.
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn run(file: &str, expect: &str) {
    run_with(file, &[], expect);
}

/// Like run, and fails when Stage 3 could not compile the program (sf fell back to the Rust compiler)
fn run_stage3(file: &str, expect: &str) {
    let stderr = run_out(file, &[], expect);
    assert!(
        !stderr.contains("Stage 3 cannot compile"),
        "{file} fell back from Stage 3:\n{stderr}"
    );
}

fn run_with(file: &str, args: &[&str], expect: &str) {
    run_out(file, args, expect);
}

fn run_out(file: &str, args: &[&str], expect: &str) -> String {
    let root = repo_root();
    let dir = std::env::temp_dir().join(format!("salivo_stdlib_{}", file.replace('.', "_")));
    std::fs::create_dir_all(&dir).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_sf"))
        .current_dir(&dir)
        .env("SALIVO_STD_PATH", root.join("std"))
        .arg("run")
        .arg(root.join("tests/stdlib").join(file))
        .arg("--")
        .args(args)
        .output()
        .expect("sf run failed to start");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains(expect),
        "{file}\nSTDOUT: {stdout}\nSTDERR: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn text() {
    run("text_test.sal", "text ok");
}

#[test]
fn encoding_uuid_stats_datetime() {
    run("misc_test.sal", "misc ok");
}

#[test]
fn json() {
    run("json_test.sal", "json ok");
}

#[test]
fn csv_ini_template_log() {
    run("data_test.sal", "data ok");
}

#[test]
fn regex() {
    run("regex_test.sal", "regex ok");
}

#[test]
fn compress() {
    run_stage3("compress_test.sal", "compress ok");
}

#[test]
fn fs_env_watch_mmap() {
    run_stage3("fsx_test.sal", "fsx ok");
}

#[test]
fn stage3_const_shadowing() {
    run_stage3("const_shadow_test.sal", "const shadow ok");
}

#[test]
fn stage3_regressions() {
    run_stage3("stage3_regress_test.sal", "stage3 regress ok");
}

#[test]
fn strings_owned_by_aggregates() {
    run_stage3("string_owner_test.sal", "string owner ok");
}

#[test]
fn args_and_process() {
    run_with(
        "sys_test.sal",
        &["--name", "Ada", "-v", "--count=3", "input.txt"],
        "sys ok",
    );
}

#[test]
fn mongo_offline() {
    run("mongo_offline_test.sal", "mongo offline ok");
}

#[test]
fn mongo_live() {
    if std::env::var("SALIVO_MONGO_URL").is_err() {
        eprintln!("skipped: set SALIVO_MONGO_URL to run against a MongoDB server");
        return;
    }
    run("mongo_live_test.sal", "mongo live ok");
}
