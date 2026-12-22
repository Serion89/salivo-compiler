// SPDX-License-Identifier: FSL-1.1-ALv2
//! A Stage 3 compiler for suites that build Salivo programs (issue #16).
//!
//! `sf` builds every program with Stage 3 and finds `salivoc` next to itself: `target/bootstrap/salivoc_gen2`
//! for `target/{debug,release}/sf`, and `bin/salivoc` in a toolchain archive, which bundles
//! `target/bootstrap/salivoc_gen2`. A checkout where `sf bootstrap` never ran, or where a `bootstrap --clean`
//! stopped before writing gen2 (the freeze suite's `--clean` tests do that when the Rust-built C1 fails),
//! has none, and every build fails with "the Stage 3 compiler (salivoc) was not found".
//!
//! `ensure()` puts one there when it is missing, from the same places `sf bootstrap` takes its seed
//! (`SALIVO_BOOTSTRAP_SEED`, `SALIVO_STAGE3_COMPILER`, `~/.salivo/bin/salivoc`), and fails the test with the
//! steps to get one when there is none. It never replaces a gen2 that exists.

use std::path::PathBuf;
use std::sync::Mutex;

static ENSURE: Mutex<()> = Mutex::new(());

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn candidates() -> Vec<PathBuf> {
    let suffix = std::env::consts::EXE_SUFFIX;
    let mut out = Vec::new();
    for var in ["SALIVO_BOOTSTRAP_SEED", "SALIVO_STAGE3_COMPILER"] {
        if let Some(p) = std::env::var_os(var) {
            if p != "rust" {
                out.push(PathBuf::from(p));
            }
        }
    }
    if let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")) {
        out.push(
            PathBuf::from(home)
                .join(".salivo")
                .join("bin")
                .join(format!("salivoc{}", suffix)),
        );
    }
    out
}

/// Makes sure `target/bootstrap/salivoc_gen2` exists, and returns its path. It also points the `sf` that the
/// build spawns at it (`SALIVO_STAGE3_COMPILER`, `SALIVO_STAGE3_DIR`, unless already set): on Windows cargo
/// puts a copy `sf.exe` in `target/debug/deps` next to the test binary, `find_sf_bin` picks that one, and it
/// looks for the compiler under `target/debug/bootstrap`, not `target/bootstrap`.
pub fn ensure() -> PathBuf {
    let gen2 = ensure_file();
    if std::env::var_os("SALIVO_STAGE3_COMPILER").is_none() {
        std::env::set_var("SALIVO_STAGE3_COMPILER", &gen2);
    }
    if std::env::var_os("SALIVO_STAGE3_DIR").is_none() {
        std::env::set_var(
            "SALIVO_STAGE3_DIR",
            workspace_root().join("compiler").join("stage3"),
        );
    }
    gen2
}

fn ensure_file() -> PathBuf {
    let _lock = ENSURE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = workspace_root().join("target").join("bootstrap");
    let gen2 = dir.join(format!("salivoc_gen2{}", std::env::consts::EXE_SUFFIX));
    if gen2.is_file() {
        return gen2;
    }
    let found = candidates().into_iter().find(|p| p.is_file());
    let Some(src) = found else {
        panic!(
            "no Stage 3 compiler: {} is missing (run `sf bootstrap`), and none of SALIVO_BOOTSTRAP_SEED, \
             SALIVO_STAGE3_COMPILER or ~/.salivo/bin/salivoc names one",
            gen2.display()
        );
    };
    std::fs::create_dir_all(&dir).unwrap();
    // copy beside the target and rename, so a concurrent reader never sees a partial file
    let tmp = dir.join(format!(
        "salivoc_gen2.copy{}{}",
        std::process::id(),
        std::env::consts::EXE_SUFFIX
    ));
    std::fs::copy(&src, &tmp).unwrap_or_else(|e| panic!("copy {}: {}", src.display(), e));
    std::fs::rename(&tmp, &gen2).unwrap();
    eprintln!(
        "stage3_compiler: {} was missing, copied from {}",
        gen2.display(),
        src.display()
    );
    gen2
}
