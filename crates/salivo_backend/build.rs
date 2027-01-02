// SPDX-License-Identifier: FSL-1.1-ALv2
// Build script for salivo_backend.
//
// Bypasses `llvm-config.exe` discovery failures on Windows by performing direct
// library and search path discovery for LLVM 16 across Windows, Linux, and macOS.
// Also compiles target initialization wrappers required by Inkwell when no-llvm-linking is used.
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    // Rerun build script if LLVM environment paths change
    println!("cargo:rerun-if-env-changed=LLVM_SYS_160_PREFIX");
    println!("cargo:rerun-if-env-changed=LLVM_HOME");
    println!("cargo:rerun-if-env-changed=LLVM_DIR");
    println!("cargo:rerun-if-changed=src/salivo_task_runtime.c");
    println!("cargo:rerun-if-changed=src/salivo_net_runtime.c");
    println!("cargo:rerun-if-changed=src/salivo_sqlite_runtime.c");
    println!("cargo:rerun-if-changed=src/salivo_db_runtime.c");
    println!("cargo:rerun-if-changed=src/salivo_sys_runtime.c");
    println!("cargo:rerun-if-changed=src/salivo_gfx_runtime.inc");
    println!("cargo:rerun-if-changed=src/salivo_gfx_linux.inc");
    println!("cargo:rerun-if-changed=src/salivo_gfx_x11.inc");
    println!("cargo:rerun-if-changed=src/salivo_rsa.inc");
    println!("cargo:rerun-if-changed=src/salivo_compress.inc");
    println!("cargo:rerun-if-changed=src/salivo_fsx.inc");
    println!("cargo:rerun-if-changed=src/salivo_hacl.inc");
    println!("cargo:rerun-if-changed=src/salivo_argon2.inc");
    println!("cargo:rerun-if-changed=src/salivo_aesgcm.inc");
    println!("cargo:rerun-if-changed=src/salivo_crypto_ext.inc");
    println!("cargo:rerun-if-changed=src/salivo_tls.inc");
    println!("cargo:rerun-if-changed=src/salivo_tls_openssl.inc");
    println!("cargo:rerun-if-changed=src/salivo_tls_schannel.inc");
    println!("cargo:rerun-if-changed=src/salivo_tls_mac.inc");
    println!("cargo:rerun-if-changed=src/salivo_posix_exec.inc");
    println!("cargo:rerun-if-changed=build.rs");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();

    if target_os == "windows" {
        link_windows();
    } else {
        link_posix(&target_os);
    }

    compile_target_wrappers();
}

/// Compiles C shims for target initialization macros expected by Inkwell/llvm-sys.
fn compile_target_wrappers() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let wrapper_c = out_dir.join("target_wrappers.c");

    let c_code = r#"
void LLVMInitializeX86TargetInfo(void);
void LLVMInitializeX86Target(void);
void LLVMInitializeX86TargetMC(void);
void LLVMInitializeX86AsmPrinter(void);
void LLVMInitializeX86AsmParser(void);
void LLVMInitializeX86Disassembler(void);

void LLVM_InitializeAllTargetInfos(void) { LLVMInitializeX86TargetInfo(); }
void LLVM_InitializeAllTargets(void) { LLVMInitializeX86Target(); }
void LLVM_InitializeAllTargetMCs(void) { LLVMInitializeX86TargetMC(); }
void LLVM_InitializeAllAsmPrinters(void) { LLVMInitializeX86AsmPrinter(); }
void LLVM_InitializeAllAsmParsers(void) { LLVMInitializeX86AsmParser(); }
void LLVM_InitializeAllDisassemblers(void) { LLVMInitializeX86Disassembler(); }

void LLVM_InitializeNativeTarget(void) {
    LLVMInitializeX86TargetInfo();
    LLVMInitializeX86Target();
    LLVMInitializeX86TargetMC();
}
void LLVM_InitializeNativeAsmPrinter(void) { LLVMInitializeX86AsmPrinter(); }
void LLVM_InitializeNativeAsmParser(void) { LLVMInitializeX86AsmParser(); }
void LLVM_InitializeNativeDisassembler(void) { LLVMInitializeX86Disassembler(); }
"#;

    fs::write(&wrapper_c, c_code).expect("Failed to write target_wrappers.c");

    cc::Build::new().file(wrapper_c).compile("target_wrappers");

    cc::Build::new()
        .file("src/salivo_net_runtime.c")
        .compile("salivo_net_runtime");

    cc::Build::new()
        .file("src/sqlite3.c")
        .file("src/salivo_sqlite_runtime.c")
        .file("src/salivo_db_runtime.c")
        .define("SQLITE_THREADSAFE", "1")
        .compile("salivo_sqlite_runtime");

    cc::Build::new()
        .file("src/salivo_task_runtime.c")
        .compile("salivo_task_runtime");

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os == "windows" {
        println!("cargo:rustc-link-lib=user32");
        println!("cargo:rustc-link-lib=ws2_32");
    }
}

/// Direct library discovery for Windows environments where `llvm-config.exe` is absent.
fn link_windows() {
    // 1. Check user-defined prefix environment variables
    let prefix = env::var("LLVM_SYS_160_PREFIX")
        .or_else(|_| env::var("LLVM_HOME"))
        .or_else(|_| env::var("LLVM_DIR"))
        .map(PathBuf::from)
        .ok();

    // 2. Discover LLVM installation path or default to standard installation path
    let llvm_dir = prefix
        .or_else(find_windows_llvm_install)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files\LLVM"));

    let lib_dir = llvm_dir.join("lib");
    let search_dir = if lib_dir.exists() { lib_dir } else { llvm_dir };

    println!("cargo:rustc-link-search=native={}", search_dir.display());

    // 3. Select appropriate LLVM C-API library
    if search_dir.join("LLVM-C.lib").exists() {
        println!("cargo:rustc-link-lib=dylib=LLVM-C");
    } else if search_dir.join("LLVM.lib").exists() {
        println!("cargo:rustc-link-lib=dylib=LLVM");
    } else {
        // Fallback for standard Windows LLVM installer
        println!("cargo:rustc-link-lib=dylib=LLVM-C");
    }
}

/// Helper to scan standard Windows paths for LLVM 16.
fn find_windows_llvm_install() -> Option<PathBuf> {
    let standard_paths = [
        r"C:\Program Files\LLVM",
        r"C:\Program Files (x86)\LLVM",
        r"C:\LLVM",
        r"D:\LLVM",
    ];

    for path in &standard_paths {
        let p = Path::new(path);
        if p.exists() {
            return Some(p.to_path_buf());
        }
    }

    None
}

/// Library discovery for Linux and macOS environments.
fn link_posix(target_os: &str) {
    let config_bin = find_posix_llvm_config();

    // SALIVO_LLVM_STATIC=1 (SDK and release builds) links LLVM into the binary, so the tools run on
    // machines without LLVM 16 installed; everyday builds link the shared library, which is faster
    println!("cargo:rerun-if-env-changed=SALIVO_LLVM_STATIC");
    if env::var("SALIVO_LLVM_STATIC")
        .map(|v| v == "1")
        .unwrap_or(false)
    {
        match config_bin.as_deref() {
            Some(bin) if link_llvm_static(bin, target_os) => return,
            _ => panic!("SALIVO_LLVM_STATIC=1 needs llvm-config and LLVM 16's static libraries"),
        }
    }

    if let Some(ref bin) = config_bin {
        if let Ok(output) = Command::new(bin).arg("--libdir").output() {
            if output.status.success() {
                let libdir = String::from_utf8_lossy(&output.stdout).trim().to_string();
                if !libdir.is_empty() {
                    println!("cargo:rustc-link-search=native={}", libdir);
                }
            }
        }
        println!("cargo:rustc-link-lib=dylib=LLVM");
    } else {
        // Standard fallback search paths
        if target_os == "macos" {
            println!("cargo:rustc-link-search=native=/opt/homebrew/opt/llvm@16/lib");
            println!("cargo:rustc-link-search=native=/usr/local/opt/llvm@16/lib");
        } else {
            println!("cargo:rustc-link-search=native=/usr/lib/llvm-16/lib");
            println!("cargo:rustc-link-search=native=/usr/local/lib");
        }
        println!("cargo:rustc-link-lib=dylib=LLVM");
    }
}

/// Links every static LLVM library (in llvm-config's dependency order) plus the system libraries they
/// need. Returns false when llvm-config reports no static libraries.
fn link_llvm_static(bin: &str, target_os: &str) -> bool {
    let query = |args: &[&str]| -> Option<String> {
        let out = Command::new(bin).args(args).output().ok()?;
        if !out.status.success() {
            return None;
        }
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let (Some(libdir), Some(names), Some(system)) = (
        query(&["--libdir"]),
        query(&["--link-static", "--libnames"]),
        query(&["--link-static", "--system-libs"]),
    ) else {
        return false;
    };
    if names.is_empty() {
        return false;
    }
    println!("cargo:rustc-link-search=native={}", libdir);
    for name in names.split_whitespace() {
        let lib = name.trim_start_matches("lib").trim_end_matches(".a");
        println!("cargo:rustc-link-lib=static:-bundle={}", lib);
    }
    for flag in system.split_whitespace() {
        if let Some(lib) = flag.strip_prefix("-l") {
            // Compression and terminal libraries go in statically when their archives exist: their
            // shared versions differ between distributions (Fedora's libtinfo has no Debian symbol versions)
            let archive = [
                "/usr/lib/x86_64-linux-gnu",
                "/usr/lib/aarch64-linux-gnu",
                "/usr/lib64",
                "/usr/lib",
            ]
            .iter()
            .map(|d| Path::new(d).join(format!("lib{}.a", lib)))
            .find(|p| p.is_file());
            match archive {
                Some(a)
                    if target_os == "linux" && matches!(lib, "tinfo" | "z" | "zstd" | "ffi") =>
                {
                    println!(
                        "cargo:rustc-link-search=native={}",
                        a.parent().unwrap().display()
                    );
                    println!("cargo:rustc-link-lib=static:-bundle={}", lib);
                }
                _ => println!("cargo:rustc-link-lib=dylib={}", lib),
            }
        } else if flag.starts_with('/') {
            // A full library path (for example Homebrew's libzstd on macOS)
            let path = Path::new(flag);
            if let (Some(dir), Some(stem)) = (path.parent(), path.file_stem()) {
                println!("cargo:rustc-link-search=native={}", dir.display());
                let stem = stem.to_string_lossy();
                println!(
                    "cargo:rustc-link-lib=dylib={}",
                    stem.trim_start_matches("lib")
                );
            }
        }
    }
    // Static LLVM is C++: link the platform's C++ runtime
    if target_os == "macos" {
        println!("cargo:rustc-link-lib=dylib=c++");
    } else {
        println!("cargo:rustc-link-lib=dylib=stdc++");
    }
    true
}

/// Helper to probe posix `llvm-config` binary candidates.
fn find_posix_llvm_config() -> Option<String> {
    for candidate in &["llvm-config-16", "llvm-config"] {
        if Command::new(candidate).arg("--version").output().is_ok() {
            return Some(candidate.to_string());
        }
    }
    None
}
