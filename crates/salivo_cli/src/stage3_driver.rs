// SPDX-License-Identifier: FSL-1.1-ALv2
//! Drives the self-hosted Stage 3 compiler for `sf build` and `sf run`.
//!
//! Stage 3 is the default compiler for single-file programs. `sf` first runs its own front end and
//! semantic analysis, so both compilers accept exactly the same programs and report the same
//! diagnostics; Stage 3 then generates the executable. A program that Stage 3 cannot compile yet is
//! built by the Rust pipeline instead, with a note on stderr. `--compiler rust` or
//! `SALIVO_COMPILER=rust` selects the Rust pipeline outright.

use crate::diagnostics::CompilerError;
use salivo_backend::target::SalivoOptLevel;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Which compiler generates code for `sf build` / `sf run`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompilerChoice {
    Stage3,
    Rust,
}

impl CompilerChoice {
    /// `--compiler` wins over `SALIVO_COMPILER`; Stage 3 is the default
    pub fn resolve(flag: Option<&str>) -> Result<Self, CompilerError> {
        let env = std::env::var("SALIVO_COMPILER").ok();
        let choice = flag
            .or(env.as_deref())
            .map(|s| s.trim().to_ascii_lowercase());
        match choice.as_deref() {
            None | Some("") | Some("stage3") => Ok(Self::Stage3),
            Some("rust") => Ok(Self::Rust),
            Some(other) => Err(CompilerError::BackendError(format!(
                "unknown compiler '{}' (expected 'stage3' or 'rust')",
                other
            ))),
        }
    }
}

/// The Stage 3 compiler binary and the directory whose runtime sources it links
/// A Stage 3 directory with its runtime: the C sources (a source checkout) or the prebuilt objects
/// next to it (an installed SDK, which ships no runtime sources)
fn has_stage3_runtime(dir: &Path) -> bool {
    dir.join("runtime_shims.c").is_file()
        || dir
            .join("..")
            .join("..")
            .join("target")
            .join("stage3_runtime_shims.o")
            .is_file()
}

pub struct Stage3Toolchain {
    pub compiler: PathBuf,
    pub stage3_dir: PathBuf,
}

impl Stage3Toolchain {
    /// `SALIVO_STAGE3_COMPILER` / `SALIVO_STAGE3_DIR`, else next to `sf`: an installed toolchain has
    /// `bin/salivoc` and `stage3/compiler/stage3`, a source checkout `target/bootstrap/salivoc_gen2`
    /// and `compiler/stage3`. None when Stage 3 is not available.
    pub fn locate() -> Option<Self> {
        let exe_dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let suffix = std::env::consts::EXE_SUFFIX;
        let compiler = match std::env::var_os("SALIVO_STAGE3_COMPILER") {
            Some(p) => PathBuf::from(p),
            None => [
                exe_dir.join(format!("salivoc{}", suffix)),
                exe_dir
                    .join("..")
                    .join("bootstrap")
                    .join(format!("salivoc_gen2{}", suffix)),
            ]
            .into_iter()
            .find(|p| p.is_file())?,
        };
        let stage3_dir = match std::env::var_os("SALIVO_STAGE3_DIR") {
            Some(p) => PathBuf::from(p),
            None => [
                exe_dir
                    .join("..")
                    .join("stage3")
                    .join("compiler")
                    .join("stage3"),
                exe_dir
                    .join("..")
                    .join("..")
                    .join("compiler")
                    .join("stage3"),
            ]
            .into_iter()
            .find(|d| has_stage3_runtime(d))?,
        };
        if !compiler.is_file() {
            return None;
        }
        Some(Self {
            compiler,
            stage3_dir,
        })
    }

    /// Identity of the compiler binary and the runtime C sources it links (size and modification
    /// time), for cache keys
    pub fn fingerprint(&self) -> String {
        fn stamp(path: &Path) -> String {
            match std::fs::metadata(path) {
                Ok(meta) => {
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_nanos())
                        .unwrap_or(0);
                    format!("{}:{}", meta.len(), modified)
                }
                Err(_) => String::new(),
            }
        }
        let mut out = stamp(&self.compiler);
        out.push_str(&format!(
            "|{}",
            stamp(&self.stage3_dir.join("runtime_shims.c"))
        ));
        let backend = self
            .stage3_dir
            .join("..")
            .join("..")
            .join("crates")
            .join("salivo_backend")
            .join("src");
        let mut files: Vec<PathBuf> = std::fs::read_dir(&backend)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                matches!(
                    p.extension().and_then(|e| e.to_str()),
                    Some("c" | "h" | "inc" | "def")
                )
            })
            .collect();
        // An installed SDK has prebuilt runtime objects instead of the C sources
        files.extend(
            std::fs::read_dir(self.stage3_dir.join("..").join("..").join("target"))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("o")),
        );
        files.sort();
        for f in files {
            out.push_str(&format!("|{}", stamp(&f)));
        }
        out
    }
}

/// Result of a Stage 3 build
/// True when a capability policy (SALIVO_DENY or SALIVO_CAP_MANIFEST, set by `--deny`/`--caps`) is
/// in force. Only Kiln's linker enforces it, so such builds never fall back to the Rust pipeline.
pub fn capability_policy() -> bool {
    [
        "SALIVO_DENY",
        "SALIVO_CAP_MANIFEST",
        "SALIVO_BUDGET",
        "SALIVO_CERTIFY",
        "SALIVO_SLA_INSNS",
    ]
    .iter()
    .any(|k| std::env::var(k).map(|v| !v.is_empty()).unwrap_or(false))
}

pub enum Stage3Outcome {
    Built,
    /// Stage 3 rejected the program; the text says why
    Unsupported(String),
}

fn absolute(p: &Path) -> PathBuf {
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|d| d.join(p))
            .unwrap_or_else(|_| p.to_path_buf())
    }
}

/// Stage 3 takes forward-slash paths without the Windows verbatim prefix
fn stage3_path(p: &Path) -> String {
    let s = p.to_string_lossy().replace('\\', "/");
    s.strip_prefix("//?/").map(str::to_string).unwrap_or(s)
}

/// Whether this machine runs AVX2 (Kiln's 256-bit vector code under `--native`).
fn host_avx2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Whether this machine runs AVX-512 F, DQ, BW and VL (Kiln's 512-bit vector code under `--native`; DQ for vpmullq).
fn host_avx512() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("avx512f")
            && std::is_x86_feature_detected!("avx512dq")
            && std::is_x86_feature_detected!("avx512bw")
            && std::is_x86_feature_detected!("avx512vl")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Whether this machine runs BMI2 (Kiln's `mulx` in unsigned division by a constant under `--native`).
fn host_bmi2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        std::is_x86_feature_detected!("bmi2")
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

/// Whether this machine is an Intel CPU (Kiln pads against the JCC erratum only there under `--native`).
fn host_intel() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        // SAFETY: cpuid is available on every x86_64 CPU
        let r = unsafe { std::arch::x86_64::__cpuid(0) };
        r.ebx == 0x756e_6547 && r.edx == 0x4965_6e69 && r.ecx == 0x6c65_746e
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn opt_digit(level: SalivoOptLevel) -> &'static str {
    match level {
        SalivoOptLevel::Debug => "0",
        SalivoOptLevel::Less => "1",
        SalivoOptLevel::Aggressive => "3",
        _ => "2",
    }
}

/// Compiles one source file (already accepted by `sf`'s own semantic analysis) to `out`
pub fn compile(
    tools: &Stage3Toolchain,
    source: &Path,
    out: &Path,
    std_dir: &Path,
    opt_level: SalivoOptLevel,
    native_cpu: bool,
    keep_temp: bool,
    verbose: bool,
) -> Result<Stage3Outcome, CompilerError> {
    let out_abs = absolute(out);
    if let Some(parent) = out_abs.parent() {
        std::fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
    }
    let mut cmd = Command::new(&tools.compiler);
    cmd.env("SALIVO_SOURCE_FILE", stage3_path(&absolute(source)))
        .env("SALIVO_BOOTSTRAP_OUTPUT", stage3_path(&out_abs))
        .env(
            "SALIVO_STAGE3_DIR",
            stage3_path(&absolute(&tools.stage3_dir)),
        )
        .env("SALIVO_STD_DIR", stage3_path(&absolute(std_dir)))
        .env("SALIVO_OPT", opt_digit(opt_level))
        .env("SALIVO_NATIVE", if native_cpu { "1" } else { "0" })
        // Kiln's vectorizer uses 256-bit AVX2 code only for the CPU it runs on
        .env(
            "SALIVO_CPU_AVX2",
            if native_cpu && host_avx2() { "1" } else { "0" },
        )
        .env(
            "SALIVO_CPU_AVX512",
            if native_cpu && host_avx512() {
                "1"
            } else {
                "0"
            },
        )
        .env(
            "SALIVO_CPU_BMI2",
            if native_cpu && host_bmi2() { "1" } else { "0" },
        )
        .env(
            "SALIVO_CPU_INTEL",
            if native_cpu && host_intel() { "1" } else { "0" },
        )
        .env_remove("SALIVO_BOOTSTRAP_SELF");
    // Stage 3 runs clang through the shell; make a default LLVM install reachable like `sf` itself
    if cfg!(windows) {
        let llvm = Path::new(r"C:\Program Files\LLVM\bin");
        if llvm.is_dir() {
            let mut paths: Vec<PathBuf> = std::env::var_os("PATH")
                .map(|p| std::env::split_paths(&p).collect())
                .unwrap_or_default();
            paths.push(llvm.to_path_buf());
            if let Ok(joined) = std::env::join_paths(paths) {
                cmd.env("PATH", joined);
            }
        }
    }
    if verbose {
        println!(
            "Compiling {} with Stage 3 ({})...",
            source.display(),
            tools.compiler.display()
        );
    }
    let output = cmd.output().map_err(CompilerError::IoError)?;
    // Stage 3 leaves its LLVM IR next to the binary
    let ll = PathBuf::from(format!("{}.ll", out_abs.display()));
    if !keep_temp {
        let _ = std::fs::remove_file(&ll);
    }
    if output.status.success() && out_abs.is_file() {
        // SALIVO_KILN_REPORT=1: Kiln's per-loop report lines (folded loops) go to stderr
        if std::env::var("SALIVO_KILN_REPORT").as_deref() == Ok("1") {
            for l in String::from_utf8_lossy(&output.stdout)
                .lines()
                .filter(|l| l.starts_with("kiln: "))
            {
                eprintln!("{l}");
            }
        }
        return Ok(Stage3Outcome::Built);
    }
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    // Under a capability policy a failed build is final (it may be the policy rejecting the program):
    // falling back to the Rust pipeline would build it without the check
    if capability_policy() {
        let detail: Vec<&str> = text
            .lines()
            .map(str::trim)
            .filter(|l| l.contains("BE0") || l.contains("denied capability") || l.contains("Kiln"))
            .collect();
        let msg = if detail.is_empty() {
            text.trim().to_string()
        } else {
            detail.join(
                "
",
            )
        };
        return Err(CompilerError::LinkerError(msg));
    }
    let lines = || text.lines().map(str::trim);
    // A wasm32 link names the missing runtime API; report that rather than the generic failure
    let reason = lines()
        .find(|l| l.contains("undefined symbol: "))
        .or_else(|| lines().find(|l| l.contains("Error") || l.contains("error")))
        .unwrap_or("no diagnostic")
        .to_string();
    Ok(Stage3Outcome::Unsupported(reason))
}
