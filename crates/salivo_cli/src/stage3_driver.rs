// SPDX-License-Identifier: FSL-1.1-ALv2
//! Drives the self-hosted Stage 3 compiler for `sf build` and `sf run`.
//!
//! Stage 3 is the default compiler. Its own front end reads, checks and compiles the program, and
//! `sf` shows its diagnostics with the lines mapped back to the user's files ([`Joined`]). A program
//! Stage 3 cannot compile yet is a build error, never a silent Rust build. `--compiler rust` or
//! `SALIVO_COMPILER=rust` selects the Rust pipeline (Salivo developers only).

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
    /// Stage 3 cannot compile the program yet; the text says why
    Unsupported(String),
    /// The program is wrong (syntax, semantic or ownership errors): the diagnostic lines, mapped to the user's files
    Rejected(String),
}

/// A program source joined from several files, with the table that maps its lines back to them.
/// Every place that joins files (a package with its dependencies, a file with the modules of its own
/// package) builds one, so a Stage 3 diagnostic names the user's file and line.
#[derive(Default, Clone)]
pub struct Joined {
    /// The joined source (empty for [`Joined::single`]: the file is compiled as it is)
    pub text: String,
    newlines: usize,
    segs: Vec<Seg>,
}

#[derive(Clone)]
struct Seg {
    /// Joined line (1-based) where the segment starts
    first: usize,
    /// Lines `sf` put before the file's own text (`module x;`): they map to line 1 of the file
    added: usize,
    /// Lines of the file's own text (the blank separator lines after it map to its last line)
    own: usize,
    file: String,
}

/// `p` for messages: forward slashes, no `\\?\` prefix, relative to the current directory when inside it
fn display_path(p: &Path) -> String {
    fn plain(p: &Path) -> String {
        let s = p.to_string_lossy().replace('\\', "/");
        s.strip_prefix("//?/").map(str::to_string).unwrap_or(s)
    }
    let s = plain(p);
    if let Ok(cwd) = std::env::current_dir() {
        let c = plain(&cwd);
        if let Some(rest) = s.strip_prefix(&format!("{}/", c.trim_end_matches('/'))) {
            return rest.to_string();
        }
    }
    s
}

impl Joined {
    /// One file compiled as it is: lines map to the same lines of `file`
    pub fn single(file: &Path) -> Self {
        Joined {
            text: String::new(),
            newlines: 0,
            segs: vec![Seg {
                first: 1,
                added: 0,
                own: usize::MAX,
                file: display_path(file),
            }],
        }
    }

    /// True when more than one file went into `text`
    pub fn is_joined(&self) -> bool {
        !self.text.is_empty()
    }

    /// Appends `file`: `added` (lines `sf` wrote, no part of the file), its `content`, then `tail` (the
    /// separator). Each piece must start on a line start, so `tail` of the previous push ends in `\n`.
    pub fn push(&mut self, file: &Path, added: &str, content: &str, tail: &str) {
        let own = content.matches('\n').count()
            + usize::from(!content.is_empty() && !content.ends_with('\n'));
        self.segs.push(Seg {
            first: self.newlines + 1,
            added: added.matches('\n').count(),
            own,
            file: display_path(file),
        });
        for piece in [added, content, tail] {
            self.text.push_str(piece);
            self.newlines += piece.matches('\n').count();
        }
    }

    /// The user's file and line of joined line `line`
    fn locate(&self, line: usize) -> Option<(&str, usize)> {
        let seg = self.segs.iter().rev().find(|s| s.first <= line)?;
        let off = line - seg.first;
        let own_line = if off < seg.added {
            1
        } else {
            (off - seg.added + 1).min(seg.own.max(1))
        };
        Some((&seg.file, own_line))
    }

    /// `(line N, column M)` of Stage 3 becomes `(path/to/file.sal:N:M)` with N the line of that file
    pub fn rewrite(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(at) = rest.find("(line ") {
            out.push_str(&rest[..at]);
            let tail = &rest[at + 6..];
            let digits = |s: &str| s.bytes().take_while(u8::is_ascii_digit).count();
            let n = digits(tail);
            let after = &tail[n..];
            let mapped = (n > 0 && after.starts_with(", column "))
                .then(|| {
                    let col = &after[9..];
                    let m = digits(col);
                    (m > 0 && col[m..].starts_with(')')).then(|| (&col[..m], &col[m + 1..]))
                })
                .flatten()
                .and_then(|(col, remainder)| {
                    let line: usize = tail[..n].parse().ok()?;
                    let (file, l) = self.locate(line)?;
                    Some((format!("({}:{}:{})", file, l, col), remainder))
                });
            match mapped {
                Some((piece, remainder)) => {
                    out.push_str(&piece);
                    rest = remainder;
                }
                None => {
                    out.push_str("(line ");
                    rest = tail;
                }
            }
        }
        out.push_str(rest);
        out
    }
}

/// What a failed Stage 3 run reports: whether the user's program is at fault, and the diagnostic lines
/// (all of them, positions mapped through `map`; the generic "Semantic analysis failed" line only when
/// no specific line exists). Output without a tagged line still shows its error lines or its last lines.
pub fn diagnose(text: &str, map: &Joined) -> (bool, String) {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if let Some(l) = lines.iter().find(|l| l.contains("undefined symbol: ")) {
        return (false, l.to_string());
    }
    let tagged: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|l| l.starts_with("[Stage 3") && l.contains("Error"))
        .collect();
    let specific: Vec<&str> = tagged
        .iter()
        .copied()
        .filter(|l| !l.contains("Semantic analysis failed"))
        .collect();
    let user = tagged.len() != specific.len()
        || specific.iter().any(|l| {
            ["Syntax", "Semantic", "Ownership"]
                .iter()
                .any(|k| l.starts_with(&format!("[Stage 3 {} Error]", k)))
        });
    let shown: Vec<&str> = if !specific.is_empty() {
        specific
    } else if !tagged.is_empty() {
        tagged
    } else {
        let errs: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|l| l.contains("Error") || l.contains("error"))
            .take(10)
            .collect();
        if errs.is_empty() {
            lines.iter().copied().rev().take(5).rev().collect()
        } else {
            errs
        }
    };
    let text = if shown.is_empty() {
        "no diagnostic".to_string()
    } else {
        shown.join("\n")
    };
    (user, map.rewrite(&text))
}

/// The warnings of a build that succeeded, on stderr, with their positions in the user's files
fn show_warnings(stdout: &str, map: &Joined) {
    for l in stdout
        .lines()
        .filter(|l| l.starts_with("[Stage 3 Warning]"))
    {
        eprintln!(
            "{}",
            map.rewrite(l).replacen("[Stage 3 Warning]", "warning:", 1)
        );
    }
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
        #[allow(unused_unsafe)] // a safe function in newer Rust versions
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

/// The Stage 3 compiler run on `source`: what every use of it needs (the std directory, a reachable LLVM)
fn command(tools: &Stage3Toolchain, source: &Path, std_dir: &Path) -> Command {
    let mut cmd = Command::new(&tools.compiler);
    cmd.env("SALIVO_SOURCE_FILE", stage3_path(&absolute(source)))
        .env(
            "SALIVO_STAGE3_DIR",
            stage3_path(&absolute(&tools.stage3_dir)),
        )
        .env("SALIVO_STD_DIR", stage3_path(&absolute(std_dir)))
        .env_remove("SALIVO_BOOTSTRAP_SELF")
        .env_remove("SALIVO_CHECK_ONLY")
        .env_remove("SALIVO_DUMP");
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
    cmd
}

/// What `sf check` and the dump commands ask of Stage 3 (it stops after that and writes no binary)
pub enum Stage3Tool<'a> {
    /// SALIVO_CHECK_ONLY=1: every error a build would report, nothing written
    Check,
    /// SALIVO_DUMP=tokens|ast|hir|ssa|ir
    Dump(&'a str),
}

/// Runs a Stage 3 tool on `source` and returns what it printed. A failure is a `Build Error` with all the
/// diagnostic lines, positions mapped to the user's files through `map`.
pub fn run_tool(
    tools: &Stage3Toolchain,
    source: &Path,
    std_dir: &Path,
    map: &Joined,
    tool: Stage3Tool,
) -> Result<String, CompilerError> {
    let mut cmd = command(tools, source, std_dir);
    let mut ll = None;
    match tool {
        Stage3Tool::Check => {
            cmd.env("SALIVO_CHECK_ONLY", "1");
        }
        Stage3Tool::Dump(form) => {
            cmd.env("SALIVO_DUMP", form);
            if form == "ir" {
                // salivoc writes the LLVM text next to its (unused) output path
                static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let out = std::env::temp_dir().join(format!(
                    "salivo_dump_{}_{}",
                    std::process::id(),
                    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
                ));
                cmd.env("SALIVO_BOOTSTRAP_OUTPUT", stage3_path(&out));
                ll = Some(PathBuf::from(format!("{}.ll", out.display())));
            }
        }
    }
    let output = cmd.output().map_err(CompilerError::IoError)?;
    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let text = format!("{}{}", stdout, String::from_utf8_lossy(&output.stderr));
    let ir = ll.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
    if let Some(p) = &ll {
        let _ = std::fs::remove_file(p);
    }
    if output.status.success() {
        if matches!(tool, Stage3Tool::Check) {
            show_warnings(&stdout, map);
        }
        return Ok(ir.unwrap_or(stdout));
    }
    if matches!(tool, Stage3Tool::Check) && text.contains("Output path required") {
        return Err(CompilerError::BackendError(format!(
            "the Stage 3 compiler {} does not know SALIVO_CHECK_ONLY: install a newer salivoc",
            tools.compiler.display()
        )));
    }
    Err(CompilerError::BackendError(diagnose(&text, map).1))
}

/// Compiles one source file to `out`; `map` turns the diagnostics' lines back into the user's files
pub fn compile(
    tools: &Stage3Toolchain,
    source: &Path,
    out: &Path,
    std_dir: &Path,
    opt_level: SalivoOptLevel,
    native_cpu: bool,
    keep_temp: bool,
    verbose: bool,
    map: &Joined,
) -> Result<Stage3Outcome, CompilerError> {
    let out_abs = absolute(out);
    if let Some(parent) = out_abs.parent() {
        std::fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
    }
    let mut cmd = command(tools, source, std_dir);
    cmd.env("SALIVO_BOOTSTRAP_OUTPUT", stage3_path(&out_abs))
        .env("SALIVO_OPT", opt_digit(opt_level))
        // arm64: clang before 15 rejects the -march=native this asks for
        .env(
            "SALIVO_NATIVE",
            if native_cpu && cfg!(target_arch = "x86_64") {
                "1"
            } else {
                "0"
            },
        )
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
        );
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
        show_warnings(&String::from_utf8_lossy(&output.stdout), map);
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
    // The program's own errors come first: they are what to fix, with or without a policy
    let (user, shown) = diagnose(&text, map);
    if user {
        return Ok(Stage3Outcome::Rejected(shown));
    }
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
            detail.join("\n")
        };
        return Err(CompilerError::LinkerError(msg));
    }
    // A wasm32 link names the missing runtime API; `diagnose` keeps that line alone
    let reason = shown;
    Ok(Stage3Outcome::Unsupported(reason))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(code: &str, line: usize, col: usize) -> String {
        format!(
            "[Stage 3 Semantic Error] {}: bad thing (line {}, column {})",
            code, line, col
        )
    }

    /// dep.sal (3 lines, has its module line), a.sal (2 lines, sf adds `module a;`), b.sal (3 lines, CRLF, sf adds a line)
    fn three() -> Joined {
        let mut j = Joined::default();
        j.push(
            Path::new("dep/lib.sal"),
            "",
            "module dep;\nfunc x() {}\n// end\n",
            "\n\n",
        );
        j.push(
            Path::new("src/a.sal"),
            "module a;\n",
            "func a() {}\nfunc a2() {}\n",
            "\n\n",
        );
        j.push(
            Path::new("src/b.sal"),
            "module b;\n",
            "func b() {}\r\nlet x = 1;\r\nlet y = 2;\r\n",
            "\n\n",
        );
        j
    }

    #[test]
    fn an_error_in_a_dependency_names_the_dependency() {
        // dep: joined lines 1..3, then 2 blank lines
        assert_eq!(
            three().rewrite(&err("SEM003", 2, 9)),
            err_at("SEM003", "dep/lib.sal", 2, 9)
        );
    }

    #[test]
    fn an_error_in_the_second_module_names_that_file_and_line() {
        // a: first 6 (module line 6, own lines 7..8), blank 9..10; b: first 11 (module line 11, own 12..14)
        assert_eq!(
            three().rewrite(&err("SEM003", 8, 3)),
            err_at("SEM003", "src/a.sal", 2, 3)
        );
        assert_eq!(
            three().rewrite(&err("SEM003", 13, 5)),
            err_at("SEM003", "src/b.sal", 2, 5)
        );
    }

    #[test]
    fn the_first_line_of_a_file_and_the_line_sf_added() {
        assert_eq!(
            three().rewrite(&err("SEM003", 7, 1)),
            err_at("SEM003", "src/a.sal", 1, 1)
        );
        // the `module a;` line sf wrote maps to line 1 of the file
        assert_eq!(
            three().rewrite(&err("SEM043", 6, 1)),
            err_at("SEM043", "src/a.sal", 1, 1)
        );
        assert_eq!(
            three().rewrite(&err("SEM043", 11, 7)),
            err_at("SEM043", "src/b.sal", 1, 7)
        );
        // the first line of a file that has its own module line
        assert_eq!(
            three().rewrite(&err("SEM043", 1, 1)),
            err_at("SEM043", "dep/lib.sal", 1, 1)
        );
    }

    #[test]
    fn separator_lines_map_to_the_last_line_of_the_file() {
        assert_eq!(
            three().rewrite(&err("SEM003", 4, 1)),
            err_at("SEM003", "dep/lib.sal", 3, 1)
        );
    }

    #[test]
    fn crlf_lines_count_once() {
        // b's CRLF lines: own line 3 is joined line 14
        assert_eq!(
            three().rewrite(&err("SEM003", 14, 2)),
            err_at("SEM003", "src/b.sal", 3, 2)
        );
    }

    #[test]
    fn a_single_file_keeps_its_lines_and_gains_its_name() {
        let j = Joined::single(Path::new("demo/x.sal"));
        assert_eq!(
            j.rewrite(&err("SEM003", 4, 9)),
            err_at("SEM003", "demo/x.sal", 4, 9)
        );
        assert!(!j.is_joined());
    }

    #[test]
    fn rewrite_leaves_other_text_alone() {
        let j = Joined::single(Path::new("x.sal"));
        let t = "[Stage 3 Ownership Error] OWN001: moved (in function 'f')\n(line x, column 2) (line 3 column 4)";
        assert_eq!(j.rewrite(t), t);
    }

    fn err_at(code: &str, file: &str, line: usize, col: usize) -> String {
        format!(
            "[Stage 3 Semantic Error] {}: bad thing ({}:{}:{})",
            code, file, line, col
        )
    }

    #[test]
    fn diagnose_shows_every_line_and_drops_the_generic_one() {
        let out = "[Stage 3 Semantic Error] SEM003: a (line 4, column 9)\n\
                   [Stage 3 Semantic Error] SEM005: b (line 6, column 1)\n\
                   [Stage 3 Ownership Error] OWN002: c (in function 'f')\n\
                   [Stage 3 Self-Hosted Compiler] Fatal Error: Semantic analysis failed\n";
        let (user, text) = diagnose(out, &Joined::single(Path::new("p/x.sal")));
        assert!(user);
        assert_eq!(
            text,
            "[Stage 3 Semantic Error] SEM003: a (p/x.sal:4:9)\n[Stage 3 Semantic Error] SEM005: b (p/x.sal:6:1)\n[Stage 3 Ownership Error] OWN002: c (in function 'f')"
        );
    }

    #[test]
    fn diagnose_keeps_the_generic_line_when_it_is_alone() {
        let out = "[Stage 3 Self-Hosted Compiler] Fatal Error: Semantic analysis failed\n";
        let (user, text) = diagnose(out, &Joined::default());
        assert!(user);
        assert!(text.contains("Semantic analysis failed"));
    }

    #[test]
    fn diagnose_blames_the_compiler_for_backend_failures_and_always_shows_something() {
        let j = Joined::default();
        let (user, text) = diagnose("[Stage 3 Backend Error] BE012: denied capability net\n", &j);
        assert!(!user && text.contains("BE012"));
        let (user, text) = diagnose("clang: error: linker command failed\nmore\n", &j);
        assert!(!user && text == "clang: error: linker command failed");
        let (user, text) = diagnose("one\ntwo\n", &j);
        assert!(!user && text == "one\ntwo");
        assert_eq!(diagnose("", &j).1, "no diagnostic");
        let (user, text) = diagnose("lld: undefined symbol: rtbrfoo\nError x\n", &j);
        assert!(!user && text == "lld: undefined symbol: rtbrfoo");
    }
}
