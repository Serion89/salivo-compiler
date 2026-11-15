// SPDX-License-Identifier: FSL-1.1-ALv2
//! `--optimize=speed|cost` (Kiln's objective, D7.21)
use std::process::Command;

fn program(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("salivo_optimize_flag_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join(name);
    std::fs::write(
        &file,
        "module main;\n><salivo.std.core::{outln};\nfunc sq(x: int) -> int { return x * x; }\npub func main() -> int {\n    let mut s = 0;\n    for (let mut i = 0; i < 1000; i = i + 1) { s = s + sq(i); }\n    outln($\"{s}\");\n    return 0;\n}\n",
    )
    .unwrap();
    file
}

#[test]
fn optimize_rejects_unknown_objective() {
    let out = Command::new(env!("CARGO_BIN_EXE_sf"))
        .args(["build", "--optimize=fast"])
        .arg(program("bad.sal"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("--optimize takes speed or cost"));
}

#[test]
fn optimize_cost_runs_with_kiln() {
    let out = Command::new(env!("CARGO_BIN_EXE_sf"))
        .args(["run", "--backend", "kiln", "--optimize=cost"])
        .arg(program("cost.sal"))
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "332833500");
}
