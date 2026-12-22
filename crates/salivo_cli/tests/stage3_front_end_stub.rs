// SPDX-License-Identifier: FSL-1.1-ALv2
//! F7: `sf build`, `sf run` and `sf check` leave the front end to the Stage 3 compiler and show its
//! diagnostics with lines in the user's files. A stub compiler stands in for salivoc (compiled here with
//! rustc), so these tests need no Stage 3 build: it reads the program from SALIVO_SOURCE_FILE, reports
//! `[Stage 3 Semantic Error] SEM003: bad (line N, column 3)` for each line containing `ERR`, and logs
//! how it was called to STUB_LOG.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::OnceLock;

const STUB: &str = r#"
use std::io::Write;
fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let src = std::fs::read_to_string(env("SALIVO_SOURCE_FILE")).unwrap_or_default();
    let mode = if env("SALIVO_CHECK_ONLY") == "1" { "check".to_string() }
        else if !env("SALIVO_DUMP").is_empty() { format!("dump:{}", env("SALIVO_DUMP")) }
        else { "build".to_string() };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(env("STUB_LOG")) {
        let _ = writeln!(f, "{}", mode);
    }
    let mut bad = false;
    for (i, l) in src.lines().enumerate() {
        if l.contains("ERR") {
            println!("[Stage 3 Semantic Error] SEM003: bad (line {}, column 3)", i + 1);
            bad = true;
        }
    }
    if bad {
        println!("[Stage 3 Self-Hosted Compiler] Fatal Error: Semantic analysis failed");
        std::process::exit(1);
    }
    if src.contains("DENIED") {
        println!("[Stage 3 Backend Error] BE012: denied capability net");
        std::process::exit(1);
    }
    match mode.as_str() {
        "check" => {}
        "dump:ir" => { let _ = std::fs::write(format!("{}.ll", env("SALIVO_BOOTSTRAP_OUTPUT")), "; ModuleID = 'stub'\n"); }
        m if m.starts_with("dump:") => println!("stub {}", m),
        _ => { let _ = std::fs::write(env("SALIVO_BOOTSTRAP_OUTPUT"), "stub"); }
    }
}
"#;

fn stub() -> &'static Path {
    static STUB_EXE: OnceLock<PathBuf> = OnceLock::new();
    STUB_EXE.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("salivo_f7_stub_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let rs = dir.join("stub.rs");
        fs::write(&rs, STUB).unwrap();
        let exe = dir.join(format!("salivoc{}", std::env::consts::EXE_SUFFIX));
        let status = Command::new("rustc")
            .arg(&rs)
            .arg("-o")
            .arg(&exe)
            .status()
            .expect("rustc is needed to build the stub compiler");
        assert!(status.success());
        exe
    })
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("salivo_f7_{}_{}", std::process::id(), name));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Runs `sf args...` in `dir` with the stub as the Stage 3 compiler; returns the output and the stub's call log
fn sf(dir: &Path, args: &[&str], envs: &[(&str, &str)]) -> (Output, Vec<String>) {
    let log = dir.join("stub.log");
    let _ = fs::remove_file(&log);
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
    cmd.current_dir(dir)
        .args(args)
        .env("SALIVO_STAGE3_COMPILER", stub())
        .env(
            "SALIVO_STAGE3_DIR",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../compiler/stage3"),
        )
        .env("STUB_LOG", &log)
        .env_remove("SALIVO_COMPILER")
        .env_remove("SALIVO_DUMP")
        .env_remove("SALIVO_CHECK_ONLY");
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd.output().unwrap();
    let calls = fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect();
    (out, calls)
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

const GOOD: &str = "func main() -> int {\n    return 0;\n}\n";

#[test]
fn a_build_runs_stage3_once_and_shows_its_errors_with_the_file_and_line() {
    let dir = scratch("build_err");
    put(
        &dir.join("bad.sal"),
        "func main() -> int {\n    let x = ERR;\n    return 0;\n}\n",
    );
    let (out, calls) = sf(&dir, &["build", "bad.sal"], &[]);
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(t.contains("Build Error:"), "{t}");
    assert!(t.contains("SEM003: bad (bad.sal:2:3)"), "{t}");
    assert!(!t.contains("Semantic analysis failed"), "{t}");
    assert_eq!(calls, ["build"]);
}

#[test]
fn a_good_build_runs_stage3_once() {
    let dir = scratch("build_ok");
    put(&dir.join("ok.sal"), GOOD);
    let (out, calls) = sf(&dir, &["build", "ok.sal"], &[]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(calls, ["build"]);
}

#[test]
fn check_is_one_check_only_run_and_shows_every_error() {
    let dir = scratch("check_err");
    put(
        &dir.join("bad.sal"),
        "func main() -> int {\n    let x = ERR;\n    let y = ERR;\n    return 0;\n}\n",
    );
    let (out, calls) = sf(&dir, &["check", "bad.sal"], &[]);
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains("bad.sal:2:3") && t.contains("bad.sal:3:3"),
        "{t}"
    );
    assert_eq!(calls, ["check"]);
    let (out, calls) = sf(&dir, &["check", "bad.sal", "--compiler", "rust"], &[]);
    assert!(calls.is_empty(), "--compiler rust must not call Stage 3");
    assert!(!out.status.success());
}

#[test]
fn a_good_check_prints_nothing_and_exits_0() {
    let dir = scratch("check_ok");
    put(&dir.join("ok.sal"), GOOD);
    let (out, calls) = sf(&dir, &["check", "ok.sal"], &[]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(calls, ["check"]);
}

#[test]
fn an_error_in_the_second_module_of_a_package_names_that_file_and_line() {
    let dir = scratch("pkg_err");
    put(
        &dir.join("salivo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    put(
        &dir.join("src/main.sal"),
        "module demo;\nfunc main() -> int {\n    return 0;\n}\n",
    );
    put(
        &dir.join("src/util.sal"),
        "module demo.util;\npub func f() -> int {\n    return ERR;\n}\n",
    );
    let (out, calls) = sf(&dir, &["check", "."], &[]);
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains("src/util.sal:3:3") || t.contains("src\\util.sal:3:3"),
        "{t}"
    );
    // one check-only run for the one (binary) package, and a build does not run it a second time
    assert_eq!(calls, ["check"]);
    let (out, calls) = sf(&dir, &["build", "."], &[]);
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(t.contains("util.sal:3:3"), "{t}");
    assert_eq!(calls, ["build"]);
}

#[test]
fn a_file_with_no_module_line_maps_to_its_own_lines() {
    let dir = scratch("pkg_nomodule");
    put(
        &dir.join("salivo.toml"),
        "[package]\nname = \"demo\"\nversion = \"0.1.0\"\n",
    );
    put(
        &dir.join("src/main.sal"),
        "func main() -> int {\n    return 0;\n}\n",
    );
    put(
        &dir.join("src/aaa.sal"),
        "pub func f() -> int {\n    return ERR;\n}\n",
    );
    let (out, _) = sf(&dir, &["check", "."], &[]);
    let t = text(&out);
    assert!(t.contains("aaa.sal:2:3"), "{t}");
}

#[test]
fn a_program_with_errors_and_no_main_reports_the_errors() {
    let dir = scratch("nomain");
    put(
        &dir.join("lib.sal"),
        "func f() -> int {\n    return ERR;\n}\n",
    );
    let (out, calls) = sf(&dir, &["build", "lib.sal"], &[]);
    let t = text(&out);
    assert!(t.contains("lib.sal:2:3"), "{t}");
    assert_eq!(calls, ["check"]);
    put(
        &dir.join("lib.sal"),
        "func f() -> int {\n    return 1;\n}\n",
    );
    let (out, _) = sf(&dir, &["build", "lib.sal"], &[]);
    assert!(
        text(&out).contains("has no 'main' function"),
        "{}",
        text(&out)
    );
}

#[test]
fn the_dump_commands_use_stage3() {
    let dir = scratch("dump");
    put(&dir.join("ok.sal"), GOOD);
    let (out, calls) = sf(&dir, &["tokens", "ok.sal"], &[]);
    assert!(text(&out).contains("stub dump:tokens"), "{}", text(&out));
    assert_eq!(calls, ["dump:tokens"]);
    let (out, calls) = sf(&dir, &["ir", "ok.sal"], &[]);
    assert!(text(&out).contains("ModuleID = 'stub'"), "{}", text(&out));
    assert_eq!(calls, ["dump:ir"]);
    let (out, _) = sf(&dir, &["mir", "ok.sal"], &[]);
    assert!(!out.status.success());
    assert!(text(&out).contains("sf ssa"), "{}", text(&out));
}

#[test]
fn a_denied_capability_still_fails_the_build_with_its_text() {
    let dir = scratch("deny");
    put(
        &dir.join("d.sal"),
        "func main() -> int {\n    // DENIED\n    return 0;\n}\n",
    );
    let (out, _) = sf(&dir, &["build", "d.sal", "--deny", "net"], &[]);
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(
        t.contains("Linker Error:") && t.contains("denied capability net"),
        "{t}"
    );
}

#[test]
fn a_semantic_error_under_a_capability_policy_is_still_shown() {
    let dir = scratch("deny_err");
    put(
        &dir.join("e.sal"),
        "func main() -> int {\n    let x = ERR;\n    return 0;\n}\n",
    );
    let (out, _) = sf(&dir, &["build", "e.sal", "--deny", "net"], &[]);
    let t = text(&out);
    assert!(!out.status.success(), "{t}");
    assert!(t.contains("e.sal:2:3"), "{t}");
}
