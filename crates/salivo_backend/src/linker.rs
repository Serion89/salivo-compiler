// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// System linker driver for producing native executables.
///
/// Invokes platform C compilers/linkers (clang, gcc, cc) to link generated
/// Linker implementation for Salivo target backends. into native executables (.exe / ELF / Mach-O).
use crate::diagnostics::BackendError;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Configuration options for linking.
#[derive(Debug, Clone, Default)]
pub struct LinkerConfig {
    /// Explicit path to the linker binary, if specified.
    pub custom_linker: Option<PathBuf>,
    /// Additional arguments to pass to the linker.
    pub extra_args: Vec<String>,
}

/// Driver responsible for locating the platform linker and building native executables.
pub struct LinkerDriver {
    config: LinkerConfig,
}

impl LinkerDriver {
    pub fn new(config: LinkerConfig) -> Self {
        Self { config }
    }

    /// Returns the host executable extension (".exe" on Windows, "" on Unix).
    pub fn executable_extension() -> &'static str {
        if cfg!(target_os = "windows") {
            ".exe"
        } else {
            ""
        }
    }

    /// Appends the target OS executable extension if missing.
    pub fn format_executable_path(path: &Path) -> PathBuf {
        let ext = Self::executable_extension();
        if ext.is_empty() {
            path.to_path_buf()
        } else if path.extension().is_none_or(|e| e != "exe") {
            let mut p = path.to_path_buf();
            p.set_extension("exe");
            p
        } else {
            path.to_path_buf()
        }
    }

    /// Discovers the best available system linker command by querying candidate binaries.
    pub fn discover_linker(&self) -> Result<PathBuf, BackendError> {
        if let Some(ref custom) = self.config.custom_linker {
            if custom.exists() || Command::new(custom).arg("--version").output().is_ok() {
                return Ok(custom.clone());
            } else {
                return Err(BackendError::LinkerError(format!(
                    "Custom linker '{}' not found or invalid",
                    custom.display()
                )));
            }
        }

        static CACHED_LINKER: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

        if let Some(cached) = CACHED_LINKER.get() {
            return Ok(cached.clone());
        }

        // Search candidates in order of preference
        let candidates = if cfg!(target_os = "windows") {
            vec!["clang", "gcc", "cc", "cl"]
        } else {
            vec!["clang", "gcc", "cc"]
        };

        for candidate in candidates {
            if Command::new(candidate).arg("--version").output().is_ok() {
                let bin_path = PathBuf::from(candidate);
                let _ = CACHED_LINKER.set(bin_path.clone());
                return Ok(bin_path);
            }
        }

        Err(BackendError::LinkerError(
            "No supported system linker found (clang, gcc, cc). Please install a C toolchain."
                .to_string(),
        ))
    }

    /// Links an object file and optional runtime libraries into a native executable.
    pub fn link(
        &self,
        object_file: &Path,
        runtime_lib: Option<&Path>,
        output_executable: &Path,
    ) -> Result<PathBuf, BackendError> {
        if !object_file.exists() {
            return Err(BackendError::ObjectEmissionFailed(format!(
                "Object file '{}' does not exist",
                object_file.display()
            )));
        }

        if let Some(rt) = runtime_lib {
            if !rt.exists() {
                return Err(BackendError::LinkerError(format!(
                    "Runtime library '{}' does not exist",
                    rt.display()
                )));
            }
        }

        let formatted_output = Self::format_executable_path(output_executable);

        // Ensure parent directory exists
        if let Some(parent) = formatted_output.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    BackendError::LinkerError(format!(
                        "Failed to create output directory '{}': {}",
                        parent.display(),
                        e
                    ))
                })?;
            }
        }

        let linker_bin = self.discover_linker()?;

        let mut cmd = Command::new(&linker_bin);
        cmd.arg(object_file);

        if let Some(rt) = runtime_lib {
            cmd.arg(rt);
        }

        cmd.arg("-o").arg(&formatted_output);

        for arg in &self.config.extra_args {
            cmd.arg(arg);
        }

        let needs_net = object_contains_any_symbol(
            object_file,
            &[b"salivo_net", b"socket", b"connect", b"listen"],
        );
        let needs_sqlite = object_contains_any_symbol(object_file, &[b"sqlite", b"salivo_sqlite"]);

        if needs_net {
            let net_runtime_obj = get_or_compile_runtime_object(
                "salivo_net_runtime",
                "salivo_net_runtime.c",
                &linker_bin,
            );
            if net_runtime_obj.exists() {
                cmd.arg(net_runtime_obj);
            }
            if cfg!(target_os = "windows") {
                cmd.arg("-lws2_32").arg("-lwsock32");
            }
        }

        if needs_sqlite {
            let sqlite3_obj = get_or_compile_runtime_object("sqlite3", "sqlite3.c", &linker_bin);
            if sqlite3_obj.exists() {
                cmd.arg(sqlite3_obj);
            }

            let sqlite_runtime_obj = get_or_compile_runtime_object(
                "salivo_sqlite_runtime",
                "salivo_sqlite_runtime.c",
                &linker_bin,
            );
            if sqlite_runtime_obj.exists() {
                cmd.arg(sqlite_runtime_obj);
            }
        }

        // Stage 36.1 async runtime (IOCP reactor, workers, fibers)
        if object_contains_any_symbol(object_file, &[b"salivo_aio_"]) {
            let aio_obj = get_or_compile_runtime_object(
                "salivo_aio_runtime",
                "salivo_aio_runtime.c",
                &linker_bin,
            );
            if aio_obj.exists() {
                cmd.arg(aio_obj);
            }
            if cfg!(target_os = "windows") && !needs_net {
                cmd.arg("-lws2_32");
            }
        }

        // Stage 38 system telemetry (processes, PDH counters, services, registry, icons)
        if object_contains_any_symbol(object_file, &[b"salivo_sys_"]) {
            let sys_obj = get_or_compile_runtime_object(
                "salivo_sys_runtime",
                "salivo_sys_runtime.c",
                &linker_bin,
            );
            if sys_obj.exists() {
                cmd.arg(sys_obj);
            }
            if cfg!(target_os = "windows") {
                for lib in [
                    "-lpdh",
                    "-liphlpapi",
                    "-lshell32",
                    "-lgdi32",
                    "-lversion",
                    "-lws2_32",
                ] {
                    cmd.arg(lib);
                }
            }
        }

        // Stage 36.4 database pooling (PostgreSQL/MySQL wire drivers + SQLite)
        if object_contains_any_symbol(object_file, &[b"salivo_db_"]) {
            let db_obj = get_or_compile_runtime_object(
                "salivo_db_runtime",
                "salivo_db_runtime.c",
                &linker_bin,
            );
            if db_obj.exists() {
                cmd.arg(db_obj);
            }
            if !object_contains_any_symbol(object_file, &[b"salivo_sqlite_"]) {
                let sqlite3_obj =
                    get_or_compile_runtime_object("sqlite3", "sqlite3.c", &linker_bin);
                if sqlite3_obj.exists() {
                    cmd.arg(sqlite3_obj);
                }
            }
            if cfg!(target_os = "windows") {
                cmd.arg("-lws2_32").arg("-lbcrypt");
            }
        }

        let task_runtime_obj = get_or_compile_runtime_object(
            "salivo_task_runtime",
            "salivo_task_runtime.c",
            &linker_bin,
        );
        if task_runtime_obj.exists() {
            cmd.arg(task_runtime_obj);
        }

        if cfg!(target_os = "windows") {
            cmd.arg("-luser32");
        }
        if cfg!(target_os = "linux") {
            // libm for the desktop renderer (salivo_gfx_linux.inc); only linked when used
            cmd.arg("-Wl,--as-needed").arg("-lm");
        }

        let linker_str = linker_bin.to_string_lossy();
        if linker_str.ends_with("cl")
            || linker_str.ends_with("cl.exe")
            || linker_str.ends_with("link")
            || linker_str.ends_with("link.exe")
        {
            cmd.arg("/OPT:REF").arg("/OPT:ICF");
        } else if cfg!(target_os = "windows") {
            cmd.arg("-Wl,/OPT:REF,/OPT:ICF");
        } else if cfg!(target_os = "macos") {
            // Apple ld64 does not support --gc-sections; use -dead_strip instead.
            cmd.arg("-Wl,-dead_strip");
        } else {
            cmd.arg("-Wl,--gc-sections");
        }

        if std::env::var("SOURCE_DATE_EPOCH").is_ok()
            || std::env::var("SALIVO_REPRODUCIBLE").is_ok()
            || self.config.extra_args.iter().any(|a| a.contains("repro"))
        {
            if cfg!(target_os = "windows") {
                cmd.arg("-Wl,/Brepro");
            } else if cfg!(target_os = "macos") {
                // Apple ld64 does not support --build-id=none
            } else {
                cmd.arg("-Wl,--build-id=none");
            }
        }

        let output = cmd.output().map_err(|e| {
            BackendError::LinkerError(format!(
                "Failed to execute linker binary '{}': {}",
                linker_bin.display(),
                e
            ))
        })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let stdout = String::from_utf8_lossy(&output.stdout);
            return Err(BackendError::LinkerError(format!(
                "Linker failed with exit code {:?}:\nStderr: {}\nStdout: {}",
                output.status.code(),
                stderr.trim(),
                stdout.trim()
            )));
        }

        if !formatted_output.exists() {
            return Err(BackendError::LinkerError(format!(
                "Linker claimed success, but output executable '{}' was not created",
                formatted_output.display()
            )));
        }

        Ok(formatted_output)
    }
}

/// Content digest of a runtime source, including the platform files the async runtime
/// `#include`s (salivo_aio_*), so any edit selects a different cached object.
fn runtime_source_digest(source: &Path) -> Option<String> {
    let mut hasher = salivo_common::sha256::Sha256::new();
    let text = std::fs::read(source).ok()?;
    hasher.update(&text);
    // Local `#include "x.inc"` files are part of the object too
    for line in String::from_utf8_lossy(&text).lines() {
        if let Some(name) = line
            .trim()
            .strip_prefix("#include \"")
            .and_then(|r| r.strip_suffix('"'))
        {
            if let Ok(bytes) = std::fs::read(source.parent()?.join(name)) {
                hasher.update(name.as_bytes());
                hasher.update(&bytes);
            }
        }
    }
    let is_aio = source
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("salivo_aio_"));
    if is_aio {
        let mut deps: Vec<PathBuf> = std::fs::read_dir(source.parent()?)
            .ok()?
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().starts_with("salivo_aio_"))
            })
            .collect();
        deps.sort();
        for dep in deps {
            hasher.update(dep.file_name()?.to_string_lossy().as_bytes());
            hasher.update(&std::fs::read(&dep).ok()?);
        }
    }
    Some(hasher.finalize())
}

/// Discovers, caches, or compiles target-native runtime object files (.o / .obj).
fn get_or_compile_runtime_object(base_name: &str, c_file_name: &str, linker_bin: &Path) -> PathBuf {
    let target_triple = format!("{}-{}", std::env::consts::ARCH, std::env::consts::OS);
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    let rt_cache_dir = Path::new(&home)
        .join(".salivo")
        .join("rt")
        .join(&target_triple);
    let cached_o = rt_cache_dir.join(format!("{}.o", base_name));
    let development_source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(c_file_name);

    // 1. Check custom runtime directory override via SALIVO_RT_DIR
    if let Ok(env_rt) = std::env::var("SALIVO_RT_DIR") {
        let env_path = PathBuf::from(env_rt);
        let triple_o = env_path
            .join(&target_triple)
            .join(format!("{}.o", base_name));
        if triple_o.exists() {
            return triple_o;
        }
        let direct_o = env_path.join(format!("{}.o", base_name));
        if direct_o.exists() {
            return direct_o;
        }
    }

    // 2. A source checkout must rebuild its runtime after the C source changes.
    // Otherwise a stale per-user cache takes precedence and new runtime symbols
    // fail at link time (or, worse, old runtime behaviour is silently used).
    if development_source.exists() {
        // The per-user cache is shared by every checkout and installed compiler, so a source
        // checkout keys its objects by content: another tree can never hand this one an object
        // built from different runtime sources (an mtime check cannot tell them apart).
        let keyed_o = runtime_source_digest(&development_source)
            .map(|digest| rt_cache_dir.join(format!("{}-{}.o", base_name, &digest[..16])));
        let Some(keyed_o) = keyed_o else {
            return development_source;
        };
        let mut cache_is_usable = keyed_o.exists();
        if !cache_is_usable && std::fs::create_dir_all(&rt_cache_dir).is_ok() {
            // Compile to a private name first so a concurrent build never links a partial object.
            let partial = keyed_o.with_extension(format!("{}.tmp.o", std::process::id()));
            let mut cc_cmd = Command::new(linker_bin);
            cc_cmd
                .arg("-c")
                .arg(&development_source)
                .arg("-o")
                .arg(&partial)
                .arg("-O3")
                .arg("-ffunction-sections")
                .arg("-fdata-sections");
            if !cfg!(target_os = "windows") {
                cc_cmd.arg("-fPIC");
            }
            if base_name.contains("sqlite") {
                cc_cmd.arg("-DSQLITE_THREADSAFE=1");
            }
            let built = cc_cmd
                .output()
                .map(|output| output.status.success() && partial.exists())
                .unwrap_or(false);
            cache_is_usable =
                built && (std::fs::rename(&partial, &keyed_o).is_ok() || keyed_o.exists());
            let _ = std::fs::remove_file(&partial);
        }

        if cache_is_usable {
            return keyed_o;
        }
        return development_source;
    }

    // 3. Check executable directory hierarchy (e.g. <exe_dir>/rt/ or <exe_dir>/../lib/salivo/rt/)
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let candidate_paths = [
                exe_dir
                    .join("rt")
                    .join(&target_triple)
                    .join(format!("{}.o", base_name)),
                exe_dir.join("rt").join(format!("{}.o", base_name)),
                exe_dir
                    .join("..")
                    .join("lib")
                    .join("salivo")
                    .join("rt")
                    .join(&target_triple)
                    .join(format!("{}.o", base_name)),
                exe_dir
                    .join("..")
                    .join("lib")
                    .join("salivo")
                    .join("rt")
                    .join(format!("{}.o", base_name)),
                exe_dir
                    .join("..")
                    .join("rt")
                    .join(format!("{}.o", base_name)),
            ];
            for cand in &candidate_paths {
                if cand.exists() {
                    return cand.clone();
                }
            }
        }
    }

    // 4. Check target-native runtime cache directory
    if cached_o.exists() {
        return cached_o;
    }

    // 5. Check user home toolchain directory (~/.salivo/rt/)
    let user_home_o = Path::new(&home)
        .join(".salivo")
        .join("rt")
        .join(format!("{}.o", base_name));
    if user_home_o.exists() {
        return user_home_o;
    }

    // 6. Locate C source file across toolchain directories
    let mut candidate_c_sources = Vec::new();
    if let Ok(env_rt) = std::env::var("SALIVO_RT_DIR") {
        candidate_c_sources.push(PathBuf::from(env_rt).join(c_file_name));
    }
    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            candidate_c_sources.push(exe_dir.join("rt").join(c_file_name));
            candidate_c_sources.push(
                exe_dir
                    .join("..")
                    .join("lib")
                    .join("salivo")
                    .join("rt")
                    .join(c_file_name),
            );
        }
    }
    candidate_c_sources.push(
        Path::new(&home)
            .join(".salivo")
            .join("rt")
            .join(c_file_name),
    );
    candidate_c_sources.push(development_source);

    let c_path_opt = candidate_c_sources.into_iter().find(|p| p.exists());

    if let Some(c_path) = c_path_opt {
        if std::fs::create_dir_all(&rt_cache_dir).is_ok() {
            let mut cc_cmd = Command::new(linker_bin);
            cc_cmd
                .arg("-c")
                .arg(&c_path)
                .arg("-o")
                .arg(&cached_o)
                .arg("-O3");
            if !cfg!(target_os = "windows") {
                cc_cmd.arg("-fPIC");
            }
            if base_name.contains("sqlite") {
                cc_cmd.arg("-DSQLITE_THREADSAFE=1");
            }
            if cc_cmd.output().map(|o| o.status.success()).unwrap_or(false) && cached_o.exists() {
                return cached_o;
            }
        }
        return c_path;
    }

    cached_o
}

/// Helper to check if an object file mentions any of the given symbol substrings
fn object_contains_any_symbol(object_file: &Path, patterns: &[&[u8]]) -> bool {
    if let Ok(bytes) = std::fs::read(object_file) {
        patterns.iter().any(|pattern| {
            bytes
                .windows(pattern.len())
                .any(|window| window == *pattern)
        })
    } else {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn test_format_executable_path() {
        let path = Path::new("my_program");
        let formatted = LinkerDriver::format_executable_path(path);
        if cfg!(target_os = "windows") {
            assert_eq!(formatted.extension().unwrap(), "exe");
        } else {
            assert_eq!(formatted, path);
        }
    }

    #[test]
    fn test_nonexistent_object_file() {
        let driver = LinkerDriver::new(LinkerConfig::default());
        let bogus_obj = Path::new("non_existent_file.o");
        let out_exe = Path::new("output_app");
        let result = driver.link(bogus_obj, None, out_exe);
        assert!(result.is_err());
    }
}
