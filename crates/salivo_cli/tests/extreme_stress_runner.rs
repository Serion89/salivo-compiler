// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use std::path::Path;
use std::process::Command;

#[test]
#[ignore = "benchmark; run with --ignored"]
fn test_extreme_verification_stress_suite() {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .unwrap_or(manifest_dir);
    let stress_file = workspace_root
        .join("tests")
        .join("stress")
        .join("extreme_verification_suite.sal");

    let mut cmd = Command::new(env!("CARGO_BIN_EXE_sf"));
    let output = cmd
        .current_dir(workspace_root)
        .arg("run")
        .arg(&stress_file)
        .output()
        .expect("Failed to execute sf run on extreme_verification_suite.sal");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let exit_code = output.status.code().unwrap_or(-1);

    assert_eq!(
        exit_code, 0,
        "Extreme stress suite failed with exit code {}\nSTDOUT: {}\nSTDERR: {}",
        exit_code, stdout, stderr
    );

    assert!(
        stdout.contains("ALL 6 EXTREME STRESS MODULES PASSED (100% GREEN)"),
        "Missing completion banner in output\nSTDOUT: {}\nSTDERR: {}",
        stdout,
        stderr
    );
}
