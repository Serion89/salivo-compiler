// SPDX-License-Identifier: FSL-1.1-ALv2
// `sf build` on a package rebuilds when a module other than the entry file changes, and skips an
// unchanged package. Before the fix only src/main.sal's modification time was compared with the binary.
use std::fs;
use std::path::{Path, PathBuf};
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
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

fn sf_build(pkg: &Path) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_sf"))
        .current_dir(pkg)
        .env("PATH", llvm_path())
        .env(
            "SALIVO_STD_PATH",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../std"),
        )
        .args(["build", ".", "--verbose"])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.status.success(), "sf build failed:\n{}", text);
    text
}

fn run_bin(pkg: &Path) -> String {
    let exe = pkg
        .join("target")
        .join("debug")
        .join(format!("cachepkg{}", std::env::consts::EXE_SUFFIX));
    let out = Command::new(&exe).output().unwrap();
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

#[test]
fn package_rebuilds_when_a_non_entry_module_changes() {
    let pkg = std::env::temp_dir().join(format!("salivo_pkg_build_cache_{}", std::process::id()));
    let _ = fs::remove_dir_all(&pkg);
    fs::create_dir_all(pkg.join("src")).unwrap();
    fs::write(
        pkg.join("salivo.toml"),
        "[package]\nname = \"cachepkg\"\nversion = \"0.1.0\"\ntype = \"bin\"\n\n[dependencies]\n",
    )
    .unwrap();
    fs::write(
        pkg.join("src").join("main.sal"),
        "module cachepkg;\n\n><cachepkg.text::{message};\n\nfunc main() -> int {\n    outln(message());\n    return 0;\n}\n",
    )
    .unwrap();
    let text_sal = pkg.join("src").join("text.sal");
    let module = |s: &str| {
        format!(
            "module cachepkg.text;\n\npub func message() -> string {{\n    return \"{}\";\n}}\n",
            s
        )
    };
    fs::write(&text_sal, module("first")).unwrap();

    sf_build(&pkg);
    assert_eq!(run_bin(&pkg), "first\n");

    // Unchanged: skipped
    let again = sf_build(&pkg);
    assert!(
        again.contains("up to date"),
        "an unchanged package was rebuilt:\n{}",
        again
    );

    // Only the second module changes: rebuilt, new output
    fs::write(&text_sal, module("second")).unwrap();
    let rebuilt = sf_build(&pkg);
    assert!(
        !rebuilt.contains("up to date"),
        "a changed module was skipped:\n{}",
        rebuilt
    );
    assert_eq!(run_bin(&pkg), "second\n");

    let _ = fs::remove_dir_all(&pkg);
}
