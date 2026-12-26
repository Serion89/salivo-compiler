// SPDX-License-Identifier: FSL-1.1-ALv2
// `spm build --release` puts the program into target/release under the name it has on this system. On Linux and macOS
// it looked for <name>.exe, found nothing and still reported success. A debug build leaves the program as it is.
// sf is a stand-in that only succeeds: the program it would write is already there.
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[test]
fn release_build_writes_the_program() {
    let pkg = std::env::temp_dir().join(format!("salivo_spm_release_{}", std::process::id()));
    let _ = fs::remove_dir_all(&pkg);
    fs::create_dir_all(pkg.join("src")).unwrap();
    fs::create_dir_all(pkg.join("target").join("debug")).unwrap();
    fs::write(
        pkg.join("salivo.toml"),
        "[package]\nname = \"relpkg\"\nversion = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(
        pkg.join("src").join("main.sal"),
        "module relpkg;\npub func main() -> int { return 0; }\n",
    )
    .unwrap();
    let program = format!("relpkg{}", std::env::consts::EXE_SUFFIX);
    fs::write(pkg.join("target").join("debug").join(&program), "program").unwrap();
    let sf = if cfg!(windows) {
        let cmd = pkg.join("sf.cmd");
        fs::write(&cmd, "@exit /b 0\r\n").unwrap();
        cmd
    } else {
        PathBuf::from("/usr/bin/true") // macOS has no /bin/true, and spm runs the real sf when this one is missing
    };
    assert!(sf.exists(), "no stand-in for sf at {}", sf.display());

    for (mode, args) in [
        ("debug", vec!["build"]),
        ("release", vec!["build", "--release"]),
    ] {
        let out = Command::new(env!("CARGO_BIN_EXE_spm"))
            .current_dir(&pkg)
            .env("SALIVO_SF_BIN", &sf)
            .args(&args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let built = fs::read_to_string(pkg.join("target").join(mode).join(&program));
        assert_eq!(built.unwrap_or_default(), "program", "{}", mode);
    }
    let _ = fs::remove_dir_all(&pkg);
}
