// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::diagnostics::CompilerError;
use crate::resolver::resolve_workspace_dependencies;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Workspace Cargo.toml of the source tree this spm was built from. Used only by the developer
/// fallback that runs sf through cargo when no sf binary sits next to spm.
const WORKSPACE_MANIFEST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../Cargo.toml");

pub fn new_package(
    path_str: &str,
    is_lib: bool,
    template_opt: Option<&str>,
) -> Result<(), CompilerError> {
    // Validate path safety to prevent directory traversal
    let path_buf = PathBuf::from(path_str);
    for comp in path_buf.components() {
        if matches!(comp, std::path::Component::ParentDir) {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Invalid package path '{}': parent directory traversal ('..') is rejected",
                    path_str
                ),
            )));
        }
    }

    validate_template(template_opt)?; // before anything is created on disk
    let path = Path::new(path_str);
    if path.exists() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!("Directory or file '{}' already exists", path_str),
        )));
    }

    if is_fullstack(template_opt) {
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        return new_fullstack(path, &name, path_str);
    }
    fs::create_dir_all(path).map_err(CompilerError::IoError)?;
    init_package_in_dir(path, is_lib, template_opt)?;
    let template_display = if is_lib {
        "library"
    } else {
        template_opt.unwrap_or("binary")
    };
    println!(
        "Created {} ({}) package '{}'",
        template_display,
        path_str,
        path.file_name().unwrap_or_default().to_string_lossy()
    );
    Ok(())
}

fn is_fullstack(template_opt: Option<&str>) -> bool {
    matches!(
        template_opt.map(|t| t.to_lowercase()).as_deref(),
        Some("fullstack") | Some("full-stack")
    )
}

/// `spm new <dir> --template fullstack`: backend/ (native web server) + frontend/ (wasm UI) + the
/// layout guide every contributor and AI agent follows (AGENTS.md)
fn new_fullstack(path: &Path, name: &str, shown: &str) -> Result<(), CompilerError> {
    if !crate::spm_templates::valid_project_name(name) {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "Invalid project name '{}': use letters, digits, '-', '_' or spaces (64 at most)",
                name
            ),
        )));
    }
    if path.exists()
        && (path.join("backend").exists()
            || path.join("frontend").exists()
            || path.join("AGENTS.md").exists())
    {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            format!(
                "'{}' already holds a backend/, frontend/ or AGENTS.md",
                shown
            ),
        )));
    }
    fs::create_dir_all(path).map_err(CompilerError::IoError)?;
    crate::spm_templates::write_fullstack(path, name)?;
    println!("Created fullstack project '{}' in {}", name, shown);
    println!(
        "  backend/   native HTTP server (salivo.std.web): API under /api, serves the frontend"
    );
    println!("  frontend/  WebAssembly UI (salivo.std.ui)");
    println!("  AGENTS.md  where each kind of file goes (CLAUDE.md points to it)");
    println!("Next:");
    println!("  cd {}/frontend && sf build . --target wasm32", shown);
    println!("  cd ../backend && spm run      then open http://127.0.0.1:8080");
    Ok(())
}

pub fn init_package(is_lib: bool, template_opt: Option<&str>) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    if is_fullstack(template_opt) {
        let name = cwd
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        return new_fullstack(&cwd, &name, &cwd.display().to_string());
    }
    init_package_in_dir(&cwd, is_lib, template_opt)?;
    let template_display = if is_lib {
        "library"
    } else {
        template_opt.unwrap_or("binary")
    };
    println!(
        "Initialized {} package in '{}'",
        template_display,
        cwd.display()
    );
    Ok(())
}

fn validate_template(template_opt: Option<&str>) -> Result<(), CompilerError> {
    let valid_templates = [
        "cli",
        "app",
        "bin",
        "binary",
        "lib",
        "library",
        "web",
        "game",
        "fullstack",
        "full-stack",
    ];
    if let Some(t) = template_opt {
        if !valid_templates.contains(&t.to_lowercase().as_str()) {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                format!(
                    "Unknown template '{}'. Supported templates: cli (or app), lib, web, game, fullstack",
                    t
                ),
            )));
        }
    }
    Ok(())
}

fn init_package_in_dir(
    path: &Path,
    is_lib: bool,
    template_opt: Option<&str>,
) -> Result<(), CompilerError> {
    validate_template(template_opt)?;

    let pkg_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "my_package".to_string());

    let src_dir = path.join("src");
    let tests_dir = path.join("tests");
    let examples_dir = path.join("examples");
    let bench_dir = path.join("bench");
    let docs_dir = path.join("docs");
    let assets_dir = path.join("assets");

    fs::create_dir_all(&src_dir).map_err(CompilerError::IoError)?;
    fs::create_dir_all(&tests_dir).map_err(CompilerError::IoError)?;
    fs::create_dir_all(&examples_dir).map_err(CompilerError::IoError)?;
    fs::create_dir_all(&bench_dir).map_err(CompilerError::IoError)?;
    fs::create_dir_all(&docs_dir).map_err(CompilerError::IoError)?;
    fs::create_dir_all(&assets_dir).map_err(CompilerError::IoError)?;

    let is_library = is_lib
        || matches!(
            template_opt.map(|s| s.to_lowercase()).as_deref(),
            Some("lib") | Some("library")
        );

    let toml_path = path.join("salivo.toml");
    if !toml_path.exists() {
        let template_key = template_opt
            .unwrap_or(if is_library { "lib" } else { "cli" })
            .to_lowercase();
        // web and game use the standard library (salivo.std.web, salivo.std.game): no dependencies
        let deps_str = "";
        let desc = match template_key.as_str() {
            "web" => "A Salivo Web Application",
            "game" => "A Salivo Game Engine Application",
            "lib" | "library" => "A Salivo Library",
            _ => "A Salivo Application",
        };
        let manifest_content = format!(
            r#"[package]
name = "{}"
version = "0.1.0"
edition = "2026"
authors = ["Salivo Developer"]
description = "{}"
license = "MIT"
type = "{}"

[dependencies]
{}"#,
            pkg_name,
            desc,
            if is_library { "lib" } else { "bin" },
            deps_str
        );
        fs::write(&toml_path, manifest_content).map_err(CompilerError::IoError)?;
    }

    if is_library {
        let lib_path = src_dir.join("lib.sal");
        if !lib_path.exists() {
            fs::write(
                &lib_path,
                format!(
                    "module {};\n\npub func hello() -> int {{\n    return 42;\n}}\n",
                    pkg_name
                ),
            )
            .map_err(CompilerError::IoError)?;
        }
    } else {
        let main_path = src_dir.join("main.sal");
        if !main_path.exists() {
            let template_key = template_opt.unwrap_or("cli").to_lowercase();
            let content = match template_key.as_str() {
                "web" => {
                    fs::write(
                        src_dir.join("api.sal"),
                        crate::spm_templates::API.replace("__MODULE__", "app"),
                    )
                    .map_err(CompilerError::IoError)?;
                    crate::spm_templates::WEB_MAIN.to_string()
                }
                "game" => crate::spm_templates::GAME_MAIN.replace("__NAME__", &pkg_name),
                _ => format!(
                    "module {};\n\nfunc main() -> int {{\n    outln(\"Salivo CLI App v0.1.0 initialized\");\n    return 0;\n}}\n",
                    pkg_name
                ),
            };
            fs::write(&main_path, content).map_err(CompilerError::IoError)?;
        }
    }

    Ok(())
}

#[derive(Debug, Clone, Default)]
pub struct BuildOptions {
    pub release: bool,
    pub reproducible: bool,
    pub direct_minimal_versions: bool,
    pub features: Vec<String>,
    pub all_features: bool,
    pub no_default_features: bool,
    pub bin: Option<String>,
    pub lib: bool,
}

fn find_sf_bin() -> Option<PathBuf> {
    if let Ok(env_bin) = std::env::var("SALIVO_SF_BIN") {
        let p = PathBuf::from(env_bin);
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(env_dir) = std::env::var("SALIVO_BIN_DIR") {
        let p = PathBuf::from(env_dir);
        let sf = p.join(if cfg!(windows) { "sf.exe" } else { "sf" });
        if sf.exists() {
            return Some(sf);
        }
        let salivo = p.join(if cfg!(windows) {
            "salivo.exe"
        } else {
            "salivo"
        });
        if salivo.exists() {
            return Some(salivo);
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let names = if cfg!(windows) {
                vec!["sf.exe", "salivo.exe"]
            } else {
                vec!["sf", "salivo"]
            };
            for name in &names {
                let candidate = parent.join(name);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
            if let Some(grandparent) = parent.parent() {
                for name in &names {
                    let candidate2 = grandparent.join(name);
                    if candidate2.exists() {
                        return Some(candidate2);
                    }
                    let bin_candidate = grandparent.join("bin").join(name);
                    if bin_candidate.exists() {
                        return Some(bin_candidate);
                    }
                }
            }
        }
    }

    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    let user_bin_sf = Path::new(&home)
        .join(".salivo")
        .join("bin")
        .join(if cfg!(windows) { "sf.exe" } else { "sf" });
    if user_bin_sf.exists() {
        return Some(user_bin_sf);
    }
    let user_bin_salivo = Path::new(&home)
        .join(".salivo")
        .join("bin")
        .join(if cfg!(windows) {
            "salivo.exe"
        } else {
            "salivo"
        });
    if user_bin_salivo.exists() {
        return Some(user_bin_salivo);
    }

    if let Ok(path_var) = std::env::var("PATH") {
        let sep = if cfg!(windows) { ';' } else { ':' };
        for dir in path_var.split(sep) {
            let dir_path = Path::new(dir);
            let sf_path = dir_path.join(if cfg!(windows) { "sf.exe" } else { "sf" });
            if sf_path.exists() && sf_path.is_file() {
                return Some(sf_path);
            }
            let salivo_path = dir_path.join(if cfg!(windows) {
                "salivo.exe"
            } else {
                "salivo"
            });
            if salivo_path.exists() && salivo_path.is_file() {
                return Some(salivo_path);
            }
        }
    }

    // Check local target directory if in workspace
    let local_debug = PathBuf::from(if cfg!(windows) {
        "target\\debug\\sf.exe"
    } else {
        "target/debug/sf"
    });
    if local_debug.exists() {
        return Some(local_debug);
    }
    let local_release = PathBuf::from(if cfg!(windows) {
        "target\\release\\sf.exe"
    } else {
        "target/release/sf"
    });
    if local_release.exists() {
        return Some(local_release);
    }

    None
}

pub fn build_package(release: bool) -> Result<(), CompilerError> {
    build_package_with_options(&BuildOptions {
        release,
        ..Default::default()
    })
}

pub fn build_package_with_options(opts: &BuildOptions) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    build_package_in_dir(&cwd, opts)
}

pub fn build_package_in_dir(dir: &Path, opts: &BuildOptions) -> Result<(), CompilerError> {
    let cwd = dir.to_path_buf();
    let resolve_opts = crate::resolver::ResolveOptions {
        include_dev_deps: false,
        direct_minimal_versions: opts.direct_minimal_versions,
        active_features: opts.features.iter().cloned().collect(),
        all_features: opts.all_features,
        no_default_features: opts.no_default_features,
        target_platform: None,
    };
    let (graph, lockfile) =
        crate::resolver::resolve_workspace_dependencies_with_options(&cwd, &resolve_opts)?;

    let lock_path = cwd.join("salivo.lock");
    lockfile.save_to_file(&lock_path)?;

    let mode_dir = if opts.release { "release" } else { "debug" };
    let target_dir = cwd.join("target").join(mode_dir);
    fs::create_dir_all(&target_dir).map_err(CompilerError::IoError)?;

    if opts.reproducible {
        println!("    Running hermetic reproducible build mode");
        let mut hasher = salivo_common::sha256::Sha256::new();
        hasher.update(b"salivo_hermetic_manifest_v1:");
        for node_name in &graph.build_order {
            if let Some(node) = graph.nodes.get(node_name) {
                let mut files = Vec::new();
                layout_sal_files(&node.path, &mut files);
                files.sort();
                for f in files {
                    if let Ok(content) = fs::read(&f) {
                        hasher.update(node_name.as_bytes());
                        hasher.update(&content);
                    }
                }
            }
        }
        let digest = hasher.finalize();
        println!("    Reproducible Build Digest: sha256:{}", digest);
        println!("    Sanitized environment and normalized file path prefixes");
    }

    println!(
        "    Compiling workspace '{}' ({})",
        graph.root_name, mode_dir
    );

    let mut last_bin_path: Option<PathBuf> = None;

    for node_name in &graph.build_order {
        if let Some(node) = graph.nodes.get(node_name) {
            println!("   Compiling {} v{}", node.name, node.version);
            let entry_main = node.path.join("src").join("main.sal");
            let entry_lib = node.path.join("src").join("lib.sal");
            let is_lib_only = !entry_main.exists() && entry_lib.exists();
            let entry = if opts.lib && entry_lib.exists() {
                entry_lib
            } else if entry_main.exists() {
                entry_main
            } else {
                entry_lib
            };

            if entry.exists() {
                let subcmd = if is_lib_only { "check" } else { "build" };
                // the package directory, not src/main.sal: sf then joins the package's modules and
                // its dependencies (a lone main.sal cannot see them)
                let target_arg = if node.path.join("salivo.toml").exists() {
                    node.path.clone()
                } else {
                    entry.clone()
                };
                let opt_flag = if opts.release { "3" } else { "2" };
                let status = if let Some(sf_exe) = find_sf_bin() {
                    let mut cmd = Command::new(sf_exe);
                    cmd.current_dir(&cwd);
                    if let Ok(std_p) = std::env::var("SALIVO_STD_PATH") {
                        cmd.env("SALIVO_STD_PATH", std_p);
                    }
                    if let Ok(cache_p) = std::env::var("SALIVO_CACHE_DIR") {
                        cmd.env("SALIVO_CACHE_DIR", cache_p);
                    }
                    if let Ok(reg_p) = std::env::var("SALIVO_REGISTRY_URL") {
                        cmd.env("SALIVO_REGISTRY_URL", reg_p);
                    }
                    if is_lib_only {
                        cmd.args([subcmd, target_arg.to_str().unwrap()]);
                    } else {
                        cmd.args([subcmd, target_arg.to_str().unwrap(), "-O", opt_flag]);
                    }
                    if opts.reproducible {
                        cmd.env("SOURCE_DATE_EPOCH", "0");
                        cmd.env("ZERO_AR_DATE", "1");
                        cmd.env("SALIVO_REPRODUCIBLE", "1");
                        cmd.env("LC_ALL", "C");
                    }
                    cmd.status().map_err(CompilerError::IoError)?
                } else {
                    let mut cmd = Command::new("cargo");
                    cmd.current_dir(&cwd);
                    if let Ok(std_p) = std::env::var("SALIVO_STD_PATH") {
                        cmd.env("SALIVO_STD_PATH", std_p);
                    }
                    if let Ok(cache_p) = std::env::var("SALIVO_CACHE_DIR") {
                        cmd.env("SALIVO_CACHE_DIR", cache_p);
                    }
                    if let Ok(reg_p) = std::env::var("SALIVO_REGISTRY_URL") {
                        cmd.env("SALIVO_REGISTRY_URL", reg_p);
                    }
                    if is_lib_only {
                        cmd.args([
                            "run",
                            "--manifest-path",
                            WORKSPACE_MANIFEST,
                            "--bin",
                            "sf",
                            "--",
                            "check",
                            target_arg.to_str().unwrap(),
                        ]);
                    } else {
                        cmd.args([
                            "run",
                            "--manifest-path",
                            WORKSPACE_MANIFEST,
                            "--bin",
                            "sf",
                            "--",
                            "build",
                            target_arg.to_str().unwrap(),
                            "-O",
                            opt_flag,
                        ]);
                    }
                    if opts.reproducible {
                        cmd.env("SOURCE_DATE_EPOCH", "0");
                        cmd.env("ZERO_AR_DATE", "1");
                        cmd.env("SALIVO_REPRODUCIBLE", "1");
                        cmd.env("LC_ALL", "C");
                    }
                    cmd.status().map_err(CompilerError::IoError)?
                };

                if !status.success() {
                    return Err(CompilerError::IoError(std::io::Error::other(format!(
                        "Failed to build package {}",
                        node_name
                    ))));
                }

                let stem = entry.file_stem().and_then(|s| s.to_str()).unwrap_or("main");
                // sf names a program with .exe on Windows only
                let exe = std::env::consts::EXE_SUFFIX;
                let pkg_exe = node
                    .path
                    .join("target")
                    .join("debug")
                    .join(format!("{}{}", node.name, exe));
                let built_exe = if pkg_exe.exists() {
                    pkg_exe
                } else {
                    cwd.join("build").join(format!("{}{}", stem, exe))
                };
                if built_exe.exists() {
                    let target_exe = target_dir.join(format!("{}{}", node.name, exe));
                    // a debug build of this package is in place already; copying it onto itself would empty it
                    let in_place = fs::canonicalize(&target_exe)
                        .is_ok_and(|t| fs::canonicalize(&built_exe).is_ok_and(|b| b == t));
                    if !in_place {
                        fs::copy(&built_exe, &target_exe).map_err(CompilerError::IoError)?;
                    }
                    last_bin_path = Some(built_exe);
                }
            }
        }
    }

    if opts.reproducible {
        if let Some(ref bin_p) = last_bin_path {
            if let Ok(bin_bytes) = fs::read(bin_p) {
                let mut bin_hasher = salivo_common::sha256::Sha256::new();
                bin_hasher.update(&bin_bytes);
                let bin_digest = bin_hasher.finalize();
                println!("    Reproducible Binary Hash: sha256:{}", bin_digest);
            }
        }
    }

    println!(
        "    Finished {} target(s) in {}",
        mode_dir,
        target_dir.display()
    );
    Ok(())
}

pub fn run_package(release: bool, args: &[String]) -> Result<(), CompilerError> {
    run_package_with_options(
        &BuildOptions {
            release,
            ..Default::default()
        },
        args,
    )
}

/// The `[scripts]` table of the salivo.toml in the current directory (never a dependency's).
fn root_scripts() -> Result<std::collections::BTreeMap<String, String>, CompilerError> {
    let toml_path = std::env::current_dir()
        .map_err(CompilerError::IoError)?
        .join("salivo.toml");
    if !toml_path.exists() {
        return Ok(Default::default());
    }
    let content = fs::read_to_string(&toml_path).map_err(CompilerError::IoError)?;
    let manifest: crate::manifest::Manifest = toml::from_str(&content).map_err(|e| {
        CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Failed to parse {}: {}", toml_path.display(), e),
        ))
    })?;
    Ok(manifest.scripts.unwrap_or_default())
}

pub fn list_scripts() -> Result<(), CompilerError> {
    let scripts = root_scripts()?;
    if scripts.is_empty() {
        println!("No [scripts] in salivo.toml");
    } else {
        println!("Scripts in salivo.toml:");
        let width = scripts.keys().map(|k| k.len()).max().unwrap_or(0);
        for (name, command) in &scripts {
            println!("  {:width$}  {}", name, command, width = width);
        }
    }
    Ok(())
}

/// Runs a `[scripts]` command through the platform shell, appending `extra` as arguments,
/// and exits with the script's exit code if it fails.
fn run_script(name: &str, script: &str, extra: &[String]) -> Result<(), CompilerError> {
    println!("     Running script `{}`: {}", name, script);
    #[cfg(windows)]
    let status = {
        use std::os::windows::process::CommandExt;
        let mut line = script.to_string();
        for arg in extra {
            line.push(' ');
            if arg.is_empty() || arg.contains([' ', '\t', '"']) {
                line.push_str(&format!("\"{}\"", arg.replace('"', "\\\"")));
            } else {
                line.push_str(arg);
            }
        }
        // /S: cmd strips exactly the outer quotes, leaving the line's own quoting intact.
        Command::new("cmd")
            .raw_arg(format!("/S /C \"{}\"", line))
            .status()
    };
    #[cfg(not(windows))]
    let status = Command::new("sh")
        .arg("-c")
        .arg(format!("{} \"$@\"", script))
        .arg("sh")
        .args(extra)
        .status();
    let status = status.map_err(CompilerError::IoError)?;
    if !status.success() {
        std::process::exit(status.code().unwrap_or(1));
    }
    Ok(())
}

pub fn run_package_with_options(opts: &BuildOptions, args: &[String]) -> Result<(), CompilerError> {
    // A [scripts] name wins over the binary; `--bin <name>` forces a binary.
    if opts.bin.is_none() {
        if let Some(name) = args.first() {
            if let Some(script) = root_scripts()?.get(name) {
                let extra = &args[1..];
                let extra = extra.strip_prefix(&["--".to_string()]).unwrap_or(extra);
                return run_script(name, script, extra);
            }
        }
    }

    build_package_with_options(opts)?;

    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let resolve_opts = crate::resolver::ResolveOptions {
        include_dev_deps: false,
        direct_minimal_versions: opts.direct_minimal_versions,
        active_features: opts.features.iter().cloned().collect(),
        all_features: opts.all_features,
        no_default_features: opts.no_default_features,
        target_platform: None,
    };
    let (graph, _) =
        crate::resolver::resolve_workspace_dependencies_with_options(&cwd, &resolve_opts)?;

    if let Some(root_node) = graph.nodes.get(&graph.root_name) {
        let entry = if let Some(bin_name) = &opts.bin {
            root_node.path.join("src").join(format!("{}.sal", bin_name))
        } else {
            root_node.path.join("src").join("main.sal")
        };

        if entry.exists() {
            println!("     Running `{}`", entry.display());
            // the package directory so its modules and dependencies are joined (--bin: that file)
            let run_target = if opts.bin.is_none() && root_node.path.join("salivo.toml").exists() {
                root_node.path.clone()
            } else {
                entry.clone()
            };
            let mut cmd = if let Some(sf_exe) = find_sf_bin() {
                let mut c = Command::new(sf_exe);
                c.args(["run", run_target.to_str().unwrap()]);
                c
            } else {
                let mut c = Command::new("cargo");
                c.args([
                    "run",
                    "--manifest-path",
                    WORKSPACE_MANIFEST,
                    "--bin",
                    "sf",
                    "--",
                    "run",
                    run_target.to_str().unwrap(),
                ]);
                c
            };
            if !args.is_empty() {
                cmd.arg("--");
            }
            for arg in args {
                cmd.arg(arg);
            }
            let status = cmd.status().map_err(CompilerError::IoError)?;
            if !status.success() {
                std::process::exit(status.code().unwrap_or(1));
            }
        } else {
            let scripts = root_scripts()?;
            if let Some(name) = args.first().filter(|_| opts.bin.is_none()) {
                eprintln!("error: no script `{}` in salivo.toml", name);
            }
            if scripts.is_empty() {
                eprintln!(
                    "error: nothing to run: {} not found and salivo.toml has no [scripts]",
                    entry.display()
                );
            } else {
                list_scripts()?;
            }
            std::process::exit(1);
        }
    }
    Ok(())
}

/// The test programs of a package: the `.sal` files directly in `tests/`. Subfolders hold
/// fixtures and helpers, not tests (the cargo rule).
fn collect_sal_files(dir: &Path, files: &mut Vec<PathBuf>) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() && p.extension().is_some_and(|ext| ext == "sal") {
                files.push(p);
            }
        }
    }
}

pub fn test_package(filter: Option<&str>) -> Result<(), CompilerError> {
    test_package_with_options(filter, &BuildOptions::default())
}

pub fn test_package_with_options(
    filter: Option<&str>,
    opts: &BuildOptions,
) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let resolve_opts = crate::resolver::ResolveOptions {
        include_dev_deps: true,
        direct_minimal_versions: opts.direct_minimal_versions,
        active_features: opts.features.iter().cloned().collect(),
        all_features: opts.all_features,
        no_default_features: opts.no_default_features,
        target_platform: None,
    };
    let _ = crate::resolver::resolve_workspace_dependencies_with_options(&cwd, &resolve_opts)?;
    let tests_dir = cwd.join("tests");

    println!("     Running unit & integration tests");
    let mut total = 0;
    let mut passed = 0;

    let mut test_files = Vec::new();
    if tests_dir.exists() {
        collect_sal_files(&tests_dir, &mut test_files);
    }
    test_files.sort();

    if test_files.is_empty() {
        println!("No tests found in {}", tests_dir.display());
        return Ok(());
    }

    let sf_exe = find_sf_bin().ok_or_else(|| {
        CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Salivo compiler binary ('sf' or 'salivo') not found in toolchain, PATH, or environment",
        ))
    })?;

    for path in test_files {
        let file_name = path.file_name().unwrap().to_string_lossy();
        if let Some(pat) = filter {
            if !file_name.contains(pat) {
                continue;
            }
        }

        total += 1;
        let is_negative_test = file_name.contains("failure") || file_name.contains("error");
        print!("test {} ... ", file_name);

        let check_res = Command::new(&sf_exe)
            .args(["check", path.to_str().unwrap()])
            .output();

        let test_passed = match check_res {
            Ok(output) => {
                let check_failed = !output.status.success();
                if is_negative_test {
                    check_failed
                } else if check_failed {
                    false
                } else {
                    let run_res = Command::new(&sf_exe)
                        .args(["run", path.to_str().unwrap()])
                        .output();
                    match run_res {
                        Ok(run_out) => {
                            let stderr = String::from_utf8_lossy(&run_out.stderr);
                            let stdout = String::from_utf8_lossy(&run_out.stdout);
                            run_out.status.success()
                                && !stderr.contains("Semantic Error")
                                && !stderr.contains("InternalCompilerError")
                                && !stderr.contains("panic:")
                                && !stdout.contains("panic:")
                        }
                        Err(_) => false,
                    }
                }
            }
            Err(_) => false,
        };

        if test_passed {
            println!("ok");
            passed += 1;
        } else {
            println!("FAILED");
        }
    }

    println!(
        "\ntest result: {}. {} passed; {} failed",
        if passed == total { "ok" } else { "FAILED" },
        passed,
        total - passed
    );
    if passed < total {
        return Err(CompilerError::IoError(std::io::Error::other(
            "One or more tests failed",
        )));
    }
    Ok(())
}

pub fn clean_package() -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let target_dir = cwd.join("target");
    if target_dir.exists() {
        let _ = fs::remove_dir_all(&target_dir);
        println!("     Cleaned target artifacts");
    } else {
        println!("     Target directory is clean");
    }

    let mut cache = crate::incremental::BuildCache::new(&cwd);
    let _ = cache.clear();
    println!("     Purged incremental build cache (.salivo/cache/)");

    Ok(())
}

pub fn check_package() -> Result<(), CompilerError> {
    check_package_with_options(&BuildOptions::default())
}

pub fn check_package_with_options(opts: &BuildOptions) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let resolve_opts = crate::resolver::ResolveOptions {
        include_dev_deps: false,
        direct_minimal_versions: opts.direct_minimal_versions,
        active_features: opts.features.iter().cloned().collect(),
        all_features: opts.all_features,
        no_default_features: opts.no_default_features,
        target_platform: None,
    };
    let (graph, _) =
        crate::resolver::resolve_workspace_dependencies_with_options(&cwd, &resolve_opts)?;

    println!("    Checking workspace '{}'", graph.root_name);
    for node_name in &graph.build_order {
        if let Some(node) = graph.nodes.get(node_name) {
            let entry_main = node.path.join("src").join("main.sal");
            let entry_lib = node.path.join("src").join("lib.sal");
            let entry = if entry_main.exists() {
                entry_main
            } else {
                entry_lib
            };

            if entry.exists() {
                println!("    Checking {} v{}", node.name, node.version);
                let status = if let Some(sf_exe) = find_sf_bin() {
                    Command::new(sf_exe)
                        .args(["check", entry.to_str().unwrap()])
                        .status()
                        .map_err(CompilerError::IoError)?
                } else {
                    Command::new("cargo")
                        .args([
                            "run",
                            "--manifest-path",
                            WORKSPACE_MANIFEST,
                            "--bin",
                            "sf",
                            "--",
                            "check",
                            entry.to_str().unwrap(),
                        ])
                        .status()
                        .map_err(CompilerError::IoError)?
                };

                if !status.success() {
                    return Err(CompilerError::IoError(std::io::Error::other(format!(
                        "Check failed for package {}",
                        node_name
                    ))));
                }
            }
        }
    }
    println!("    Finished checking");
    Ok(())
}

pub fn update_package() -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let lock_path = cwd.join("salivo.lock");
    if lock_path.exists() {
        let _ = fs::remove_file(&lock_path);
    }
    let (graph, lockfile) = resolve_workspace_dependencies(&cwd)?;
    lockfile.save_to_file(&lock_path)?;
    println!(
        "    Updated salivo.lock across {} dependencies",
        graph.nodes.len() - 1
    );
    Ok(())
}

pub fn add_dependency(
    dep_name: &str,
    path_opt: Option<&str>,
    ver_opt: Option<&str>,
) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let toml_path = cwd.join("salivo.toml");
    if !toml_path.exists() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "salivo.toml not found in current directory",
        )));
    }

    let mut content = fs::read_to_string(&toml_path).map_err(CompilerError::IoError)?;
    if !content.contains("[dependencies]") {
        content.push_str("\n[dependencies]\n");
    }

    let dep_line = if let Some(p) = path_opt {
        format!("{} = {{ path = \"{}\" }}\n", dep_name, p)
    } else if let Some(v) = ver_opt {
        format!("{} = \"{}\"\n", dep_name, v)
    } else {
        format!("{} = \"*\"\n", dep_name)
    };

    content.push_str(&dep_line);
    fs::write(&toml_path, content).map_err(CompilerError::IoError)?;

    println!("      Adding {} to dependencies", dep_name);
    update_package()?;
    Ok(())
}

pub fn remove_dependency(dep_name: &str) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let toml_path = cwd.join("salivo.toml");
    if !toml_path.exists() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "salivo.toml not found in current directory",
        )));
    }

    let content = fs::read_to_string(&toml_path).map_err(CompilerError::IoError)?;
    let new_lines: Vec<&str> = content
        .lines()
        .filter(|line| !line.trim_start().starts_with(dep_name))
        .collect();

    fs::write(&toml_path, new_lines.join("\n")).map_err(CompilerError::IoError)?;
    println!("    Removing {} from dependencies", dep_name);
    update_package()?;
    Ok(())
}

pub fn tree_package() -> Result<(), CompilerError> {
    tree_package_with_options(&crate::resolver::ResolveOptions::default())
}

pub fn format_dependency_tree(graph: &crate::resolver::DependencyGraph) -> String {
    let mut output = String::new();
    let mut visited = std::collections::HashSet::new();

    if let Some(root) = graph.nodes.get(&graph.root_name) {
        let feat_str = if !root.active_features.is_empty() {
            let mut sorted: Vec<_> = root.active_features.iter().collect();
            sorted.sort();
            format!(
                " [features: {}]",
                sorted.into_iter().cloned().collect::<Vec<_>>().join(", ")
            )
        } else {
            String::new()
        };
        output.push_str(&format!("{} v{}{}\n", root.name, root.version, feat_str));

        let deps = &root.dependencies;
        let count = deps.len();
        for (i, dep) in deps.iter().enumerate() {
            let is_last = i == count - 1;
            format_tree_child(graph, dep, "", is_last, &mut visited, &mut output);
        }
    } else {
        output.push_str(&format!("{} v1.0.0\n", graph.root_name));
    }

    output
}

fn format_tree_child(
    graph: &crate::resolver::DependencyGraph,
    node_name: &str,
    prefix: &str,
    is_last: bool,
    visited: &mut std::collections::HashSet<String>,
    output: &mut String,
) {
    let branch = if is_last { "└── " } else { "├── " };
    let child_prefix = if is_last { "    " } else { "│   " };
    let next_prefix = format!("{}{}", prefix, child_prefix);

    if let Some(node) = graph.nodes.get(node_name) {
        let dev_tag = if node.is_dev_dependency { " (dev)" } else { "" };
        let feat_str = if !node.active_features.is_empty() {
            let mut sorted: Vec<_> = node.active_features.iter().collect();
            sorted.sort();
            format!(
                " [features: {}]",
                sorted.into_iter().cloned().collect::<Vec<_>>().join(", ")
            )
        } else {
            String::new()
        };

        if visited.contains(node_name) {
            output.push_str(&format!(
                "{}{}{} v{}{}{} (*)\n",
                prefix, branch, node.name, node.version, feat_str, dev_tag
            ));
            return;
        }
        visited.insert(node_name.to_string());

        output.push_str(&format!(
            "{}{}{} v{}{}{}\n",
            prefix, branch, node.name, node.version, feat_str, dev_tag
        ));
        let deps = &node.dependencies;
        let count = deps.len();
        for (i, dep) in deps.iter().enumerate() {
            let dep_is_last = i == count - 1;
            format_tree_child(graph, dep, &next_prefix, dep_is_last, visited, output);
        }
    } else {
        output.push_str(&format!("{}{}{} (*)\n", prefix, branch, node_name));
    }
}

pub fn tree_package_with_options(
    opts: &crate::resolver::ResolveOptions,
) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let (graph, _) = crate::resolver::resolve_workspace_dependencies_with_options(&cwd, opts)?;

    let formatted = format_dependency_tree(&graph);
    print!("{}", formatted);
    Ok(())
}

pub fn metadata_package() -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let (graph, lockfile) = resolve_workspace_dependencies(&cwd)?;

    let json_meta = format!(
        "{{\n  \"root\": \"{}\",\n  \"packages\": {},\n  \"lockfile\": {}\n}}",
        graph.root_name,
        graph.nodes.len(),
        lockfile.package.len()
    );
    println!("{}", json_meta);
    Ok(())
}

pub fn fmt_package(check: bool) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let (graph, _) = resolve_workspace_dependencies(&cwd)?;

    if check {
        println!(
            "    Checking formatting across package '{}'",
            graph.root_name
        );
    } else {
        println!("    Formatting package '{}' sources", graph.root_name);
    }

    let mut args = vec!["run", "--bin", "salivofmt", "--"];
    if check {
        args.push("--check");
    } else {
        args.push("--write");
    }
    args.push(".");

    let status = Command::new("cargo").args(&args).status();

    match status {
        Ok(st) => {
            if st.success() {
                Ok(())
            } else {
                Err(CompilerError::IoError(std::io::Error::other(
                    "salivofmt encountered errors or formatting differences",
                )))
            }
        }
        Err(e) => Err(CompilerError::IoError(e)),
    }
}

pub fn lint_package(deny: bool) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let (graph, _) = resolve_workspace_dependencies(&cwd)?;

    println!("    Linting package '{}' sources", graph.root_name);

    let mut args = vec!["run", "--bin", "salivolint", "--"];
    if deny {
        args.push("--deny");
    }
    args.push(".");

    let status = Command::new("cargo").args(&args).status();

    match status {
        Ok(st) => {
            if st.success() {
                Ok(())
            } else {
                Err(CompilerError::IoError(std::io::Error::other(
                    "salivolint encountered static analysis errors or warnings",
                )))
            }
        }
        Err(e) => Err(CompilerError::IoError(e)),
    }
}

pub fn doc_package(open: bool) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let (graph, _) = resolve_workspace_dependencies(&cwd)?;

    println!("    Documenting package '{}'", graph.root_name);

    let mut args = vec!["run", "--bin", "salivodoc", "--"];
    if open {
        args.push("--open");
    }
    args.push(".");

    let status = Command::new("cargo").args(&args).status();

    match status {
        Ok(st) => {
            if st.success() {
                Ok(())
            } else {
                Err(CompilerError::IoError(std::io::Error::other(
                    "salivodoc encountered errors during documentation generation",
                )))
            }
        }
        Err(e) => Err(CompilerError::IoError(e)),
    }
}

pub fn install_package_cmd(
    name: &str,
    ver_opt: Option<&str>,
    _offline: bool,
) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;

    if !name.trim().is_empty() {
        let ver_req = ver_opt.unwrap_or("^1.0.0");
        add_dependency(name, None, Some(ver_req))?;
    } else {
        println!("    Resolving dependencies for workspace...");
        let (graph, lockfile) = resolve_workspace_dependencies(&cwd)?;
        let lock_path = cwd.join("salivo.lock");
        lockfile.save_to_file(&lock_path)?;
        println!(
            "    Installed {} package dependency node(s)",
            graph.nodes.len() - 1
        );
    }
    Ok(())
}

pub fn publish_package_cmd(dry_run: bool, offline: bool) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let client = crate::registry::RegistryClient::new(offline);
    client.publish_package(&cwd, dry_run)?;
    Ok(())
}

pub fn register_cmd(
    username_opt: Option<&str>,
    password_opt: Option<&str>,
) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let username = username_opt.unwrap_or("developer");
    let password = password_opt.unwrap_or("password123");

    let keypair = crate::key_manager::KeyManager::load_default_key()?;
    let pubkey_hex = keypair.public_key.to_hex();

    client.register(username, password, &pubkey_hex)?;
    Ok(())
}

pub fn login_cmd(
    username_opt: Option<&str>,
    password_opt: Option<&str>,
) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let username = username_opt.unwrap_or("developer");
    let password = password_opt.unwrap_or("password123");
    client.login(username, password)?;
    Ok(())
}

pub fn logout_cmd() -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    client.logout()
}

pub fn whoami_cmd() -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    if let Some(creds) = client.whoami()? {
        println!("   Authenticated as: {}", creds.username);
        println!("   Registry URL:    {}", creds.registry);
    } else {
        println!("   Not logged in to any registry");
    }
    Ok(())
}

pub fn yank_package_cmd(name: &str, version: &str) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    client.yank_package(name, version)
}

pub fn unyank_package_cmd(name: &str, version: &str) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    client.unyank_package(name, version)
}

pub fn search_package_cmd(
    query: &str,
    page: Option<usize>,
    limit: Option<usize>,
) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let page_num = page.unwrap_or(1);
    let limit_num = limit.unwrap_or(20);
    let paged = crate::registry_http_client::RegistryHttpClient::search_paged(
        &client.config.default_registry,
        query,
        page_num,
        limit_num,
    )?;
    println!(
        "Search results for '{}' (Page {}/{}, Total: {}):",
        query, paged.page, paged.total_pages, paged.total
    );
    if paged.results.is_empty() {
        println!("  (no matching packages found)");
    }
    for item in paged.results {
        let auth_str = if item.authors.is_empty() {
            if item.publisher.is_empty() {
                "unknown".to_string()
            } else {
                item.publisher
            }
        } else {
            item.authors.join(", ")
        };
        println!(
            "  - {} v{} (by: {}) [{}]",
            item.name, item.latest_version, auth_str, item.license
        );
        println!("    Description: {}", item.description);
    }
    Ok(())
}

pub fn versions_package_cmd(name: &str) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let mut all_vers = crate::registry_http_client::RegistryHttpClient::get_package_versions(
        &client.config.default_registry,
        name,
    )?;
    if all_vers.is_empty() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("No versions found for package '{}'", name),
        )));
    }

    all_vers.sort_by(|a, b| {
        let va = crate::semver::SemVer::parse(&a.version).ok();
        let vb = crate::semver::SemVer::parse(&b.version).ok();
        match (va, vb) {
            (Some(sa), Some(sb)) => sa.cmp(&sb),
            _ => a.version.cmp(&b.version),
        }
    });

    let latest_ver = all_vers
        .iter()
        .rev()
        .find(|v| !v.is_yanked)
        .map(|v| v.version.clone())
        .unwrap_or_else(|| {
            all_vers
                .last()
                .map(|v| v.version.clone())
                .unwrap_or_default()
        });

    println!("Available versions for '{}':", name);
    for v in &all_vers {
        let mut tags = Vec::new();
        if v.is_yanked {
            tags.push("YANKED");
        }
        if v.version == latest_ver {
            tags.push("LATEST");
        }
        let tag_str = if tags.is_empty() {
            String::new()
        } else {
            format!(" [{}]", tags.join(", "))
        };
        println!("  - v{}{}", v.version, tag_str);
        println!("    Publisher: {}", v.publisher_identity);
        println!("    License:   {}", v.license);
    }
    Ok(())
}

pub fn info_package_cmd(
    name: &str,
    ver_opt: Option<&str>,
    show_doc: bool,
) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let mut all_vers = crate::registry_http_client::RegistryHttpClient::get_package_versions(
        &client.config.default_registry,
        name,
    )?;
    if all_vers.is_empty() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("No versions found for package '{}'", name),
        )));
    }

    all_vers.sort_by(|a, b| {
        let va = crate::semver::SemVer::parse(&a.version).ok();
        let vb = crate::semver::SemVer::parse(&b.version).ok();
        match (va, vb) {
            (Some(sa), Some(sb)) => sa.cmp(&sb),
            _ => a.version.cmp(&b.version),
        }
    });

    let target_version = match ver_opt {
        Some(v) => v.to_string(),
        None => all_vers
            .iter()
            .rev()
            .find(|v| !v.is_yanked)
            .map(|v| v.version.clone())
            .unwrap_or_else(|| all_vers.last().unwrap().version.clone()),
    };

    let meta = crate::registry_http_client::RegistryHttpClient::get_metadata(
        &client.config.default_registry,
        name,
        &target_version,
    )?;

    println!("Package Metadata for {} v{}:", meta.name, meta.version);
    println!("  Description:  {}", meta.description);
    println!("  Authors:      {}", meta.authors.join(", "));
    println!("  License:      {}", meta.license);
    println!("  Publisher:    {}", meta.publisher_identity);
    println!("  Checksum:     {}", meta.checksum);
    println!("  Pubkey (hex): {}", meta.publisher_pubkey_hex);
    println!("  Stability:    {}", meta.api_stability);
    if let Some(ref dep) = meta.deprecation {
        if dep.is_deprecated {
            println!("  Status:       DEPRECATED");
            println!("  Reason:       {}", dep.reason);
            if let Some(ref repl) = dep.replacement {
                println!("  Replacement:  {}", repl);
            }
            if let Some(ref since) = dep.deprecated_since {
                println!("  Deprecated:   since {}", since);
            }
            if let Some(ref removal) = dep.removal_version {
                println!("  Removal:      planned for {}", removal);
            }
            if !dep.message.is_empty() {
                println!("  Note:         {}", dep.message);
            }
        } else {
            println!("  Status:       ACTIVE");
        }
    } else if meta.is_yanked {
        println!("  Status:       YANKED");
    } else {
        println!("  Status:       ACTIVE");
    }
    println!(
        "  Yanked:       {}",
        if meta.is_yanked { "yes" } else { "no" }
    );
    let ver_list: Vec<String> = all_vers
        .iter()
        .map(|v| {
            if v.is_yanked {
                format!("{} (yanked)", v.version)
            } else {
                v.version.clone()
            }
        })
        .collect();
    println!("  Versions:     {}", ver_list.join(", "));

    if !meta.dependencies.is_empty() {
        println!("  Dependencies:");
        for (dname, dreq) in &meta.dependencies {
            println!("    - {} = \"{}\"", dname, dreq);
        }
    }

    if show_doc {
        match crate::registry_http_client::RegistryHttpClient::get_package_readme(
            &client.config.default_registry,
            name,
            &target_version,
        ) {
            Ok(doc_info) => {
                println!("\n--- Documentation ({}) ---", doc_info.filename);
                println!("{}", doc_info.content);
            }
            Err(_) => {
                println!(
                    "\n  Documentation: (no README or documentation available for this version)"
                );
            }
        }
    }

    Ok(())
}

pub fn doc_package_cmd(
    package_opt: Option<&str>,
    ver_opt: Option<&str>,
    open: bool,
) -> Result<(), CompilerError> {
    if let Some(pkg_name) = package_opt {
        let client = crate::registry::RegistryClient::new(false);
        let target_ver = match ver_opt {
            Some(v) => v.to_string(),
            None => {
                let all_vers =
                    crate::registry_http_client::RegistryHttpClient::get_package_versions(
                        &client.config.default_registry,
                        pkg_name,
                    )?;
                if all_vers.is_empty() {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::NotFound,
                        format!("Package '{}' not found on registry", pkg_name),
                    )));
                }
                all_vers
                    .iter()
                    .rev()
                    .find(|v| !v.is_yanked)
                    .map(|v| v.version.clone())
                    .unwrap_or_else(|| all_vers.last().unwrap().version.clone())
            }
        };

        let doc_info = crate::registry_http_client::RegistryHttpClient::get_package_readme(
            &client.config.default_registry,
            pkg_name,
            &target_ver,
        )?;

        println!(
            "=== Documentation for {} v{} ({}) ===\n",
            doc_info.name, doc_info.version, doc_info.filename
        );
        println!("{}", doc_info.content);
        Ok(())
    } else {
        doc_package(open)
    }
}

pub fn key_cmd(action: &str, name_opt: Option<&str>) -> Result<(), CompilerError> {
    match action {
        "generate" => {
            crate::key_manager::KeyManager::generate_key(name_opt)?;
        }
        "list" => {
            let keys = crate::key_manager::KeyManager::list_keys()?;
            println!("Developer Ed25519 Keys:");
            if keys.is_empty() {
                println!("  (no keys generated yet - run 'spm key generate')");
            }
            for (kname, kpub) in keys {
                println!("  - {} (Public key: {})", kname, kpub);
            }
        }
        "export" => {
            let key = crate::key_manager::KeyManager::load_key(name_opt.unwrap_or("default"))?;
            println!("Public key hex for '{}':", name_opt.unwrap_or("default"));
            println!("{}", key.public_key.to_hex());
        }
        "revoke" => {
            let client = crate::registry::RegistryClient::new(false);
            let target_key = name_opt.unwrap_or("default");
            let pubkey_hex = if let Ok(key) = crate::key_manager::KeyManager::load_key(target_key) {
                key.public_key.to_hex()
            } else {
                target_key.to_string()
            };
            client.revoke_key(&pubkey_hex, Some("Revoked via spm key revoke"))?;
            println!("Successfully revoked public key '{}'", pubkey_hex);
        }
        _ => {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Unknown key action. Valid actions: generate, list, export, revoke",
            )));
        }
    }
    Ok(())
}

pub fn health_cmd() -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let health = client.get_health()?;
    println!(
        "Registry Health Status ({}):",
        client.config.default_registry
    );
    println!("  Status:       {}", health.status);
    println!("  Database:     {}", health.database);
    println!("  Redis:        {}", health.redis);
    println!("  Storage:      {}", health.storage);
    println!("  Worker Queue: {}", health.worker_queue);
    println!("  Uptime:       {}s", health.uptime_seconds);
    Ok(())
}

pub fn stats_cmd() -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let stats = client.get_stats()?;
    println!(
        "Registry Platform Statistics ({}):",
        client.config.default_registry
    );
    println!("  Total Packages:    {}", stats.total_packages);
    println!("  Total Versions:    {}", stats.total_versions);
    println!("  Total Downloads:   {}", stats.total_downloads);
    println!("  Active Publishers: {}", stats.active_publishers);
    Ok(())
}

pub fn owner_cmd(
    action: &str,
    package: &str,
    username_opt: Option<&str>,
    role_opt: Option<&str>,
) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    match action {
        "list" => {
            let owners = client.list_owners(package)?;
            println!("Owners and maintainers for package '{}':", package);
            for o in owners {
                println!("  - {} (Role: {})", o.username, o.role);
            }
        }
        "add" => {
            let username = username_opt.ok_or_else(|| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Usage: spm owner add <package> <username> [--role <owner|maintainer>]",
                ))
            })?;
            let role = role_opt.unwrap_or("owner");
            client.add_owner(package, username, role)?;
            println!(
                "Added user '{}' as '{}' to package '{}'",
                username, role, package
            );
        }
        "remove" => {
            let username = username_opt.ok_or_else(|| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Usage: spm owner remove <package> <username>",
                ))
            })?;
            client.remove_owner(package, username)?;
            println!("Removed user '{}' from package '{}'", username, package);
        }
        _ => {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Unknown owner action. Valid actions: list, add, remove",
            )));
        }
    }
    Ok(())
}

pub fn org_cmd(
    action: &str,
    org: &str,
    username_opt: Option<&str>,
    role_opt: Option<&str>,
    display_name: Option<&str>,
    description: Option<&str>,
) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    match action {
        "create" => {
            let info = client.create_org(org, display_name, description)?;
            println!(
                "Created organization '{}' (Display: {:?})",
                info.name, info.display_name
            );
        }
        "info" | "get" => {
            let info = client.get_org(org)?;
            println!("Organization: {}", info.name);
            if let Some(dn) = info.display_name {
                println!("  Display Name: {}", dn);
            }
            if let Some(desc) = info.description {
                println!("  Description:  {}", desc);
            }
            println!("  Members:");
            for m in info.members {
                println!("    - {} (Role: {})", m.username, m.role);
            }
        }
        "add-member" => {
            let username = username_opt.ok_or_else(|| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Usage: spm org add-member <org> <username> [--role <role>]",
                ))
            })?;
            let role = role_opt.unwrap_or("member");
            client.add_org_member(org, username, role)?;
            println!(
                "Added member '{}' ({}) to organization '{}'",
                username, role, org
            );
        }
        "remove-member" => {
            let username = username_opt.ok_or_else(|| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Usage: spm org remove-member <org> <username>",
                ))
            })?;
            client.remove_org_member(org, username)?;
            println!("Removed member '{}' from organization '{}'", username, org);
        }
        "packages" => {
            let pkgs = client.get_org_packages(org)?;
            println!("Packages in organization '@{}':", org);
            for p in pkgs {
                println!("  - {}", p);
            }
        }
        _ => {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Unknown org action. Valid actions: create, info, add-member, remove-member, packages",
            )));
        }
    }
    Ok(())
}

pub fn registry_cmd(
    action: &str,
    name_opt: Option<&str>,
    url_opt: Option<&str>,
) -> Result<(), CompilerError> {
    let mut config = crate::registry::RegistryConfig::load();
    match action {
        "list" => {
            println!("Registries:");
            for r in &config.registries {
                println!("  - {} ({}) priority: {}", r.name, r.url, r.priority);
            }
        }
        "add" => {
            if let (Some(name), Some(url)) = (name_opt, url_opt) {
                config.registries.push(crate::registry::RegistryEndpoint {
                    name: name.to_string(),
                    url: url.to_string(),
                    priority: (config.registries.len() + 1) as u32,
                });
                config.save()?;
                println!("Added registry '{}' ({})", name, url);
            } else {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Usage: spm registry add <name> <url>",
                )));
            }
        }
        "remove" => {
            if let Some(name) = name_opt {
                config.registries.retain(|r| r.name != name);
                config.save()?;
                println!("Removed registry '{}'", name);
            } else {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Usage: spm registry remove <name>",
                )));
            }
        }
        "start" => {
            let port = url_opt.and_then(|s| s.parse::<u16>().ok()).unwrap_or(8090);
            let db_dir = crate::registry_server::RegistryServer::default_db_dir();
            let (running, bound_port) =
                crate::registry_server::RegistryServer::start_in_background(db_dir.clone(), port);
            println!(
                "   Started local registry server on 127.0.0.1:{}",
                bound_port
            );
            println!("   Database directory: {}", db_dir.display());
            // Keep process running if executed directly
            while running.load(std::sync::atomic::Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        _ => {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Unknown registry action. Valid actions: list, add, remove, start",
            )));
        }
    }
    Ok(())
}

pub fn mirror_cmd(
    action: &str,
    name_opt: Option<&str>,
    url_opt: Option<&str>,
    priority_opt: Option<u32>,
    region_opt: Option<&str>,
) -> Result<(), CompilerError> {
    let mut fed_cfg = crate::federation::FederationConfig::load()?;
    match action {
        "list" => {
            println!("Configured Federation Mirrors:");
            if fed_cfg.mirrors.is_empty() {
                println!("  (No mirrors configured)");
            } else {
                for m in &fed_cfg.mirrors {
                    println!(
                        "  - {} ({}) [priority: {}, region: {}, enabled: {}]",
                        m.name, m.url, m.priority, m.region, m.enabled
                    );
                }
            }
        }
        "add" => {
            if let (Some(name), Some(url)) = (name_opt, url_opt) {
                let priority = priority_opt.unwrap_or((fed_cfg.mirrors.len() + 1) as u32);
                let region = region_opt.unwrap_or("default").to_string();
                fed_cfg.mirrors.retain(|m| m.name != name);
                fed_cfg.mirrors.push(crate::federation::MirrorConfig {
                    name: name.to_string(),
                    url: url.to_string(),
                    priority,
                    region,
                    enabled: true,
                });
                fed_cfg.save()?;
                println!("Added mirror '{}' ({})", name, url);
            } else {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Usage: spm mirror add <name> <url> [--priority <n>] [--region <reg>]",
                )));
            }
        }
        "remove" => {
            if let Some(name) = name_opt {
                fed_cfg.mirrors.retain(|m| m.name != name);
                fed_cfg.save()?;
                println!("Removed mirror '{}'", name);
            } else {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Usage: spm mirror remove <name>",
                )));
            }
        }
        "health" => {
            println!("Evaluating Mirror Health:");
            for m in &fed_cfg.mirrors {
                match crate::registry_http_client::RegistryHttpClient::get_federation_health(&m.url)
                {
                    Ok(h) => println!("  - {}: {:?}", m.name, h),
                    Err(e) => println!("  - {}: Unavailable ({})", m.name, e),
                }
            }
        }
        "sync" => {
            println!("Synchronizing from upstream authoritative registry...");
            let auth_url = &fed_cfg.authoritative_registry;
            let ident =
                crate::registry_http_client::RegistryHttpClient::get_federation_identity(auth_url)?;
            let events =
                crate::registry_http_client::RegistryHttpClient::get_federation_sync_events(
                    auth_url, 0, 100,
                )?;
            let db_dir = crate::registry_server::RegistryServer::default_db_dir();
            let mut checkpoint = crate::federation::MirrorSyncCheckpoint::load_from_file(
                &crate::federation::MirrorSyncCheckpoint::checkpoint_path(&db_dir),
            )?;
            let applied = crate::federation::MirrorSyncEngine::apply_events(
                &events,
                &ident.public_key,
                &db_dir,
                &mut checkpoint,
            )?;
            println!(
                "Applied {} new replication events. Latest sequence: #{}",
                applied, checkpoint.last_applied_sequence
            );
        }
        _ => {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "Unknown mirror action. Valid actions: list, add, remove, health, sync",
            )));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditFinding {
    pub id: String,
    pub package: String,
    pub version: String,
    pub severity: String,
    pub title: String,
    pub description: String,
    pub advisory_url: String,
    pub affected_versions: String,
    pub patched_versions: Vec<String>,
}

pub fn audit_package(json_output: bool, deny: bool) -> Result<(), CompilerError> {
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let (graph, _) = resolve_workspace_dependencies(&cwd)?;

    let client = crate::registry::RegistryClient::new(false);
    let all_advisories = match client.get_advisories(None) {
        Ok(advs) => advs,
        Err(e) => {
            if json_output {
                let err_obj = serde_json::json!({
                    "error": format!("Failed to retrieve security advisory database from registry: {}", e)
                });
                eprintln!(
                    "{}",
                    serde_json::to_string_pretty(&err_obj).unwrap_or_default()
                );
            } else {
                eprintln!(
                    "⚠️  Security Audit Error: Could not connect to advisory registry to obtain security database: {}",
                    e
                );
            }
            return Err(e);
        }
    };

    let mut findings = Vec::new();

    for (node_name, node) in &graph.nodes {
        for adv in &all_advisories {
            if adv.package == *node_name
                && crate::resolver::semver_matches(&node.version, &adv.affected_versions)
            {
                findings.push(AuditFinding {
                    id: adv.id.clone(),
                    package: node_name.clone(),
                    version: node.version.clone(),
                    severity: adv.severity.clone(),
                    title: adv.title.clone(),
                    description: adv.description.clone(),
                    advisory_url: adv.advisory_url.clone(),
                    affected_versions: adv.affected_versions.clone(),
                    patched_versions: adv.patched_versions.clone(),
                });
            }
        }
    }

    if json_output {
        let json_str = serde_json::to_string_pretty(&findings).unwrap_or_else(|_| "[]".to_string());
        println!("{}", json_str);
    } else {
        println!(
            "    Auditing dependencies for security advisories across workspace '{}'...",
            graph.root_name
        );
        println!(
            "    Evaluated {} dependencies against {} registry advisories",
            graph.nodes.len(),
            all_advisories.len()
        );
        if findings.is_empty() {
            println!("    Audit status: clean (0 known vulnerabilities found)");
        } else {
            eprintln!(
                "\n⚠️  Security Audit Alert: {} vulnerability/vulnerabilities detected!\n",
                findings.len()
            );
            for f in &findings {
                eprintln!(
                    "  [{}] {} v{} (Severity: {})",
                    f.id,
                    f.package,
                    f.version,
                    f.severity.to_uppercase()
                );
                eprintln!("    Title:        {}", f.title);
                eprintln!("    Affected:     {}", f.affected_versions);
                eprintln!("    Advisory URL: {}", f.advisory_url);
                if !f.patched_versions.is_empty() {
                    eprintln!("    Patched in:   {}", f.patched_versions.join(", "));
                }
                eprintln!();
            }
        }
    }

    if deny && !findings.is_empty() {
        return Err(CompilerError::IoError(std::io::Error::other(format!(
            "Security audit check failed: {} vulnerability/vulnerabilities detected with --deny enabled",
            findings.len()
        ))));
    }

    Ok(())
}

pub fn dist_cmd(
    target: Option<&str>,
    out_dir: Option<&str>,
    allow_debug: bool,
    key_name_or_hex: Option<&str>,
    key_file: Option<&str>,
    require_official_key: bool,
) -> Result<(), CompilerError> {
    let plat = match target {
        Some(t) => crate::distribution::TargetPlatform::from_triple(t),
        None => crate::distribution::TargetPlatform::current(),
    };
    let out = out_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("dist"));
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let version = crate::distribution::get_salivo_version();
    let mut archive = crate::distribution::ToolchainArchive::create_from_workspace(
        &cwd,
        &plat,
        &version,
        allow_debug,
    )?;

    // Resolve signing key: 1. key_file, 2. key_name_or_hex, 3. env var SALIVO_RELEASE_SIGNING_KEY
    let signing_keypair = if let Some(kf) = key_file {
        let content = fs::read_to_string(kf).map_err(CompilerError::IoError)?;
        let trimmed = content.trim();
        Some(
            salivo_common::ed25519::Ed25519Keypair::from_secret_hex(trimmed).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Invalid Ed25519 secret key in file '{}': {}", kf, e),
                ))
            })?,
        )
    } else if let Some(key_str) = key_name_or_hex {
        if Path::new(key_str).exists() && Path::new(key_str).is_file() {
            let content = fs::read_to_string(key_str).map_err(CompilerError::IoError)?;
            let trimmed = content.trim();
            Some(
                salivo_common::ed25519::Ed25519Keypair::from_secret_hex(trimmed).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Invalid Ed25519 secret key in file '{}': {}", key_str, e),
                    ))
                })?,
            )
        } else if key_str.len() == 64 {
            eprintln!("Warning: Passing raw private keys via '--key' CLI argument is discouraged. Use '--key-file <PATH>' or 'SALIVO_RELEASE_SIGNING_KEY' environment variable to prevent process inspection leaks.");
            Some(
                salivo_common::ed25519::Ed25519Keypair::from_secret_hex(key_str).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Invalid Ed25519 secret key: {}", e),
                    ))
                })?,
            )
        } else {
            Some(crate::key_manager::KeyManager::load_key(key_str)?)
        }
    } else if let Ok(env_key) = std::env::var("SALIVO_RELEASE_SIGNING_KEY") {
        let trimmed = env_key.trim();
        if !trimmed.is_empty() {
            if trimmed.len() == 64 {
                Some(
                    salivo_common::ed25519::Ed25519Keypair::from_secret_hex(trimmed).map_err(
                        |e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Invalid Ed25519 secret key in SALIVO_RELEASE_SIGNING_KEY: {}",
                                    e
                                ),
                            ))
                        },
                    )?,
                )
            } else {
                Some(crate::key_manager::KeyManager::load_key(trimmed)?)
            }
        } else {
            None
        }
    } else {
        None
    };

    let enforce_official = require_official_key
        || std::env::var("SALIVO_REQUIRE_OFFICIAL_RELEASE_KEY")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

    if enforce_official {
        match signing_keypair.as_ref() {
            Some(kp) => {
                let pub_hex = kp.public_key.to_hex();
                if !crate::distribution::OfficialReleaseKey::is_official_root(&pub_hex) {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!(
                            "Release signing validation failed: derived public key '{}' is not registered in OFFICIAL_SALIVO_RELEASE_KEYS.",
                            pub_hex
                        ),
                    )));
                }
            }
            None => {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "Official release distribution packaging requires an authoritative release signing key (--key-file or SALIVO_RELEASE_SIGNING_KEY).",
                )));
            }
        }
    }

    if let Some(ref keypair) = signing_keypair {
        archive.sign(keypair);
        println!(
            "   Signed release manifest with Ed25519 key (public key: {})",
            keypair.public_key.to_hex()
        );
    }

    let path = archive.save_to_dir(&out)?;
    println!(
        "Distribution package created successfully:\n  Archive: {}\n  Target:  {}\n  Version: {}",
        path.display(),
        plat.triple,
        version
    );
    Ok(())
}

pub fn toolchain_cmd(
    action: &str,
    path: Option<&str>,
    prefix: Option<&str>,
    force: bool,
    trusted_key: Option<&str>,
    require_signature: bool,
) -> Result<(), CompilerError> {
    let prefix_path = prefix.map(PathBuf::from).unwrap_or_else(|| {
        let home = std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .unwrap_or_else(|_| ".".to_string());
        PathBuf::from(home).join(".salivo")
    });

    match action.to_lowercase().as_str() {
        "install" => {
            let src_path = path.ok_or_else(|| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "Missing archive file path for toolchain install (usage: spm toolchain install <path/to/archive.tar.gz> [--prefix <dir>] [--key <trusted_pubkey>])",
                ))
            })?;
            let opts = crate::distribution::InstallOptions {
                prefix: prefix_path,
                force,
                verify_checksums: true,
                require_signature: require_signature || trusted_key.is_some(),
                trusted_public_key: trusted_key.map(|s| s.to_string()),
            };
            let report = crate::distribution::ToolchainInstaller::install_from_archive_file(
                Path::new(src_path),
                &opts,
            )?;
            println!(
                "Salivo toolchain v{} ({}) installed successfully to '{}'\n  Installed binaries: {}\n  Total files: {}\n  {}",
                report.version,
                report.target_triple,
                report.installed_prefix.display(),
                report.binaries_installed.len(),
                report.installed_files.len(),
                report.path_instruction
            );
            Ok(())
        }
        "uninstall" => {
            let report = crate::distribution::ToolchainUninstaller::uninstall(&prefix_path)?;
            println!(
                "Salivo toolchain v{} uninstalled successfully from '{}'\n  Removed files: {}\n  Preserved user directories: {}",
                report.uninstalled_version,
                prefix_path.display(),
                report.removed_files_count,
                report.preserved_directories.len()
            );
            Ok(())
        }
        "status" | "doctor" => {
            let report = crate::distribution::ToolchainStatus::inspect(&prefix_path);
            println!("Salivo Toolchain Status at '{}':", prefix_path.display());
            println!("  Installed:           {}", report.installed);
            if let Some(v) = report.version {
                println!("  Version:             {}", v);
            }
            if let Some(t) = report.target_triple {
                println!("  Target:              {}", t);
            }
            println!(
                "  Compiler (sf):       {} (Operational: {})",
                if report.compiler_available {
                    "OK"
                } else {
                    "MISSING"
                },
                if report.compiler_operational {
                    "YES"
                } else {
                    "NO"
                }
            );
            println!(
                "  Package Manager:     {} (Operational: {})",
                if report.spm_available {
                    "OK"
                } else {
                    "MISSING"
                },
                if report.spm_operational { "YES" } else { "NO" }
            );
            println!(
                "  Standard Library:    {}",
                if report.std_available {
                    "OK"
                } else {
                    "MISSING"
                }
            );
            println!(
                "  Runtime Components:  {}",
                if report.runtime_available {
                    "OK"
                } else {
                    "MISSING"
                }
            );
            println!(
                "  Integrity Verified:  {}",
                if report.integrity_verified {
                    "PASSED"
                } else {
                    "FAILED"
                }
            );
            println!(
                "  Authenticity:        {}",
                if report.signature_verified && report.publisher_trusted {
                    format!(
                        "OFFICIALLY AUTHENTICATED (Publisher: {})",
                        report.publisher_key.as_deref().unwrap_or("unknown")
                    )
                } else if report.signature_verified {
                    format!(
                        "VALID SIGNATURE (Untrusted Root: {})",
                        report.publisher_key.as_deref().unwrap_or("unknown")
                    )
                } else {
                    "UNSIGNED / UNVERIFIED".to_string()
                }
            );
            if !report.corrupted_files.is_empty() {
                println!("  Issues Detected:");
                for issue in &report.corrupted_files {
                    println!("    - {}", issue);
                }
            }
            Ok(())
        }
        _ => Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            format!(
                "Unknown toolchain action '{}'. Supported actions: install, uninstall, status",
                action
            ),
        ))),
    }
}

pub fn release_build_cmd(
    channel_str: Option<&str>,
    target: Option<&str>,
    out_dir: Option<&str>,
    commit: Option<&str>,
    key_name_or_hex: Option<&str>,
    key_file: Option<&str>,
    require_official_key: bool,
    lts_series: Option<&str>,
    ledger_dir: Option<&str>,
    allow_debug: bool,
) -> Result<(), CompilerError> {
    let channel =
        crate::distribution::ReleaseChannel::from_str_loose(channel_str.unwrap_or("stable"))?;
    let plat = match target {
        Some(t) => crate::distribution::TargetPlatform::from_triple(t),
        None => crate::distribution::TargetPlatform::current(),
    };
    let out = out_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("dist"));
    let cwd = std::env::current_dir().map_err(CompilerError::IoError)?;
    let version = crate::distribution::get_salivo_version();
    let mut archive = crate::distribution::ToolchainArchive::create_from_workspace_with_channel(
        &cwd,
        &plat,
        &version,
        Some(channel),
        allow_debug,
    )?;

    // Resolve commit SHA
    let source_commit = if let Some(c) = commit {
        c.to_string()
    } else if let Ok(sha) = std::env::var("GITHUB_SHA") {
        sha
    } else {
        let git_res = Command::new("git").args(["rev-parse", "HEAD"]).output();
        if let Ok(o) = git_res {
            if o.status.success() {
                String::from_utf8_lossy(&o.stdout).trim().to_string()
            } else {
                "0000000000000000000000000000000000000000".to_string()
            }
        } else {
            "0000000000000000000000000000000000000000".to_string()
        }
    };

    // Resolve signing key: 1. key_file, 2. key_name_or_hex, 3. env var SALIVO_RELEASE_SIGNING_KEY
    let signing_keypair = if let Some(kf) = key_file {
        let content = fs::read_to_string(kf).map_err(CompilerError::IoError)?;
        let trimmed = content.trim();
        Some(
            salivo_common::ed25519::Ed25519Keypair::from_secret_hex(trimmed).map_err(|e| {
                CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("Invalid Ed25519 secret key in file '{}': {}", kf, e),
                ))
            })?,
        )
    } else if let Some(key_str) = key_name_or_hex {
        if Path::new(key_str).exists() && Path::new(key_str).is_file() {
            let content = fs::read_to_string(key_str).map_err(CompilerError::IoError)?;
            let trimmed = content.trim();
            Some(
                salivo_common::ed25519::Ed25519Keypair::from_secret_hex(trimmed).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Invalid Ed25519 secret key in file '{}': {}", key_str, e),
                    ))
                })?,
            )
        } else if key_str.len() == 64 {
            eprintln!("Warning: Passing raw private keys via '--key' CLI argument is discouraged. Use '--key-file <PATH>' or 'SALIVO_RELEASE_SIGNING_KEY' environment variable to prevent process inspection leaks.");
            Some(
                salivo_common::ed25519::Ed25519Keypair::from_secret_hex(key_str).map_err(|e| {
                    CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        format!("Invalid Ed25519 secret key: {}", e),
                    ))
                })?,
            )
        } else {
            Some(crate::key_manager::KeyManager::load_key(key_str)?)
        }
    } else if let Ok(env_key) = std::env::var("SALIVO_RELEASE_SIGNING_KEY") {
        let trimmed = env_key.trim();
        if !trimmed.is_empty() {
            if trimmed.len() == 64 {
                Some(
                    salivo_common::ed25519::Ed25519Keypair::from_secret_hex(trimmed).map_err(
                        |e| {
                            CompilerError::IoError(std::io::Error::new(
                                std::io::ErrorKind::InvalidData,
                                format!(
                                    "Invalid Ed25519 secret key in SALIVO_RELEASE_SIGNING_KEY: {}",
                                    e
                                ),
                            ))
                        },
                    )?,
                )
            } else {
                Some(crate::key_manager::KeyManager::load_key(trimmed)?)
            }
        } else {
            None
        }
    } else {
        None
    };

    let enforce_official = require_official_key
        || std::env::var("SALIVO_REQUIRE_OFFICIAL_RELEASE_KEY")
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(false);

    if enforce_official {
        match signing_keypair.as_ref() {
            Some(kp) => {
                let pub_hex = kp.public_key.to_hex();
                if !crate::distribution::OfficialReleaseKey::is_official_root(&pub_hex) {
                    return Err(CompilerError::IoError(std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        format!(
                            "Release signing validation failed: derived public key '{}' is not registered in OFFICIAL_SALIVO_RELEASE_KEYS.",
                            pub_hex
                        ),
                    )));
                }
            }
            None => {
                return Err(CompilerError::IoError(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    "Official release distribution packaging requires an authoritative release signing key (--key-file or SALIVO_RELEASE_SIGNING_KEY).",
                )));
            }
        }
    }

    if let Some(ref keypair) = signing_keypair {
        archive.sign(keypair);
    }

    let archive_path = archive.save_to_dir(&out)?;
    let archive_bytes = fs::read(&archive_path).map_err(CompilerError::IoError)?;
    let artifact_sha256 = crate::distribution::ToolchainArchive::compute_sha256(&archive_bytes);
    let manifest_sha256 = archive.manifest.self_digest();
    let release_id = crate::distribution::ReleaseProvenance::compute_release_id(
        &version,
        channel,
        &plat.triple,
        &source_commit,
        &artifact_sha256,
    );

    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let lts_info = if channel == crate::distribution::ReleaseChannel::Lts || lts_series.is_some() {
        Some(crate::distribution::LtsDesignation::new_2year_support(
            lts_series.unwrap_or("2026-LTS"),
            &version,
            now_unix,
        ))
    } else {
        None
    };

    let publisher_public_key = signing_keypair
        .as_ref()
        .map(|kp| kp.public_key.to_hex())
        .unwrap_or_default();

    let publisher_key_id =
        crate::distribution::OfficialReleaseKey::find_by_pubkey(&publisher_public_key)
            .map(|k| k.key_id.to_string());

    // Introspect actual builder toolchain dynamically (SLSA attestation correctness)
    let builder_toolchain = if let Ok(out) = Command::new("rustc").arg("--version").output() {
        if out.status.success() {
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        } else {
            format!(
                "rustc {} (salivo release builder)",
                env!("CARGO_PKG_VERSION")
            )
        }
    } else {
        format!(
            "rustc {} (salivo release builder)",
            env!("CARGO_PKG_VERSION")
        )
    };

    // Verify actual git tag / ref instead of constructing assumed tag
    let source_revision = if let Ok(out) = Command::new("git")
        .args(["describe", "--tags", "--exact-match"])
        .output()
    {
        if out.status.success() {
            let tag = String::from_utf8_lossy(&out.stdout).trim().to_string();
            format!("refs/tags/{}", tag)
        } else if let Ok(out_branch) = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .output()
        {
            let branch = String::from_utf8_lossy(&out_branch.stdout)
                .trim()
                .to_string();
            if branch != "HEAD" && !branch.is_empty() {
                format!("refs/heads/{}", branch)
            } else {
                format!(
                    "refs/commits/{}",
                    if source_commit.len() >= 8 {
                        &source_commit[..8]
                    } else {
                        &source_commit
                    }
                )
            }
        } else {
            format!(
                "refs/commits/{}",
                if source_commit.len() >= 8 {
                    &source_commit[..8]
                } else {
                    &source_commit
                }
            )
        }
    } else {
        format!(
            "refs/commits/{}",
            if source_commit.len() >= 8 {
                &source_commit[..8]
            } else {
                &source_commit
            }
        )
    };

    let mut provenance = crate::distribution::ReleaseProvenance {
        schema_version: "salivo.provenance.v1".to_string(),
        release_id: release_id.clone(),
        project_name: "salivo".to_string(),
        version: version.clone(),
        channel,
        target_triple: plat.triple.clone(),
        source_repository: "https://github.com/salivo/salivo".to_string(),
        source_commit_sha: source_commit.clone(),
        source_revision,
        build_timestamp_unix: now_unix,
        builder_toolchain,
        build_mode: "release".to_string(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256: artifact_sha256.clone(),
        manifest_sha256: manifest_sha256.clone(),
        publisher_public_key: publisher_public_key.clone(),
        publisher_key_id,
        signature: None,
        is_reproducible: false, // Honest attestation: false until independently reproduced and verified
        lts_info: lts_info.clone(),
    };

    if let Some(ref keypair) = signing_keypair {
        provenance.sign(keypair);
    }

    let prov_json = provenance.to_json()?;
    let base_stem = format!("salivo-{}-{}", version, plat.triple);
    let prov_path = out.join(format!("{}.provenance.json", base_stem));
    fs::write(&prov_path, &prov_json).map_err(CompilerError::IoError)?;

    // Register release into release ledger with cross-process concurrency locking
    let l_dir = ledger_dir.map(PathBuf::from).unwrap_or_else(|| out.clone());
    let ledger_path = crate::distribution::ReleaseLedger::ledger_path(&l_dir);
    let _lock = crate::distribution::ReleaseLedgerLock::acquire(&ledger_path, 10000)?;
    let mut ledger = crate::distribution::ReleaseLedger::load_from_file(&ledger_path)?;

    let record = crate::distribution::ReleaseRecord {
        release_id: release_id.clone(),
        version: version.clone(),
        channel,
        target_triple: plat.triple.clone(),
        artifact_name: archive_path
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string(),
        artifact_sha256: artifact_sha256.clone(),
        manifest_sha256: manifest_sha256.clone(),
        provenance_sha256: provenance.self_digest(),
        publisher_key: publisher_public_key,
        published_at_unix: now_unix,
        source_commit_sha: source_commit,
        is_active: true,
        rolled_back: false,
        rollback_reason: None,
        rolled_back_at_unix: None,
        lts_info,
    };

    ledger.publish_release(record)?;
    ledger.save_to_file(&ledger_path)?;

    println!("Salivo Production Release Built & Registered Successfully:");
    println!("  Release ID:    {}", release_id);
    println!("  Channel:       {}", channel.as_str());
    println!("  Version:       {}", version);
    println!("  Target:        {}", plat.triple);
    println!("  Artifact:      {}", archive_path.display());
    println!("  Artifact SHA:  {}", artifact_sha256);
    println!("  Provenance:    {}", prov_path.display());
    println!("  Release Ledger:{}", ledger_path.display());
    Ok(())
}

pub fn release_promote_cmd(
    source_release_id: &str,
    to_channel: &str,
    lts_series: Option<&str>,
    ledger_dir: Option<&str>,
    key: Option<&str>,
) -> Result<(), CompilerError> {
    let target_channel = crate::distribution::ReleaseChannel::from_str_loose(to_channel)?;
    let l_dir = ledger_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("dist"));
    let ledger_path = crate::distribution::ReleaseLedger::ledger_path(&l_dir);

    // Acquire cross-process lock around ledger transaction
    let _lock = crate::distribution::ReleaseLedgerLock::acquire(&ledger_path, 10000)?;
    let mut ledger = crate::distribution::ReleaseLedger::load_from_file(&ledger_path)?;

    // Locate source release record dynamically to obtain exact source version for LTS metadata
    let source_record = ledger
        .releases
        .iter()
        .find(|r| r.release_id == source_release_id)
        .cloned()
        .ok_or_else(|| {
            CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!(
                    "Source release '{}' not found in release ledger for promotion",
                    source_release_id
                ),
            ))
        })?;

    let now_unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let lts_info =
        if target_channel == crate::distribution::ReleaseChannel::Lts || lts_series.is_some() {
            Some(crate::distribution::LtsDesignation::new_2year_support(
                lts_series.unwrap_or("2026-LTS"),
                &source_record.version,
                now_unix,
            ))
        } else {
            None
        };

    // Promote and cryptographically verify underlying artifact and provenance on disk if present
    let promoted = ledger.promote_and_verify_release(
        source_release_id,
        target_channel,
        lts_info,
        Some(&l_dir),
        key,
    )?;
    ledger.save_to_file(&ledger_path)?;

    println!("Release Promotion Succeeded:");
    println!("  Source ID:     {}", source_release_id);
    println!("  Promoted ID:   {}", promoted.release_id);
    println!("  Target Channel:{}", promoted.channel.as_str());
    println!("  Artifact Hash: {} (UNMODIFIED)", promoted.artifact_sha256);
    println!("  Manifest Hash: {} (UNMODIFIED)", promoted.manifest_sha256);
    println!("  Source Commit: {}", promoted.source_commit_sha);
    Ok(())
}

pub fn release_rollback_cmd(
    channel_str: &str,
    target: Option<&str>,
    reason: &str,
    ledger_dir: Option<&str>,
    key: Option<&str>,
) -> Result<(), CompilerError> {
    let channel = crate::distribution::ReleaseChannel::from_str_loose(channel_str)?;
    let plat = match target {
        Some(t) => crate::distribution::TargetPlatform::from_triple(t),
        None => crate::distribution::TargetPlatform::current(),
    };
    let l_dir = ledger_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("dist"));
    let ledger_path = crate::distribution::ReleaseLedger::ledger_path(&l_dir);

    // Acquire cross-process lock around ledger rollback transaction
    let _lock = crate::distribution::ReleaseLedgerLock::acquire(&ledger_path, 10000)?;
    let mut ledger = crate::distribution::ReleaseLedger::load_from_file(&ledger_path)?;

    // Perform rollback with disk candidate validation
    let restored =
        ledger.rollback_and_verify_release(channel, &plat.triple, reason, Some(&l_dir), key)?;
    ledger.save_to_file(&ledger_path)?;

    println!(
        "Release Rollback Succeeded for channel '{}' on target '{}':",
        channel.as_str(),
        plat.triple
    );
    println!("  Rollback Reason: {}", reason);
    if let Some(prev) = restored {
        println!(
            "  Restored Active Release: {} (v{})",
            prev.release_id, prev.version
        );
    } else {
        println!("  No previous release available; channel has no active release.");
    }
    Ok(())
}

pub fn release_verify_cmd(
    artifact_or_prov_path: &str,
    trusted_key: Option<&str>,
) -> Result<(), CompilerError> {
    let p = Path::new(artifact_or_prov_path);
    if !p.exists() {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("Path '{}' does not exist", artifact_or_prov_path),
        )));
    }

    if artifact_or_prov_path.ends_with(".provenance.json") {
        let content = fs::read_to_string(p).map_err(CompilerError::IoError)?;
        let prov = crate::distribution::ReleaseProvenance::from_json(&content)?;
        let parent = p.parent().unwrap_or_else(|| Path::new("."));
        let archive_path = parent.join(&prov.artifact_name);
        prov.verify_complete_chain(&archive_path, trusted_key)?;
        println!("Release Provenance & Cryptographic Chain Verified Successfully:");
        println!("  Release ID:    {}", prov.release_id);
        println!("  Channel:       {}", prov.channel.as_str());
        println!("  Target:        {}", prov.target_triple);
        println!("  Artifact:      {}", archive_path.display());
        println!("  Artifact SHA:  {}", prov.artifact_sha256);
        println!("  Manifest SHA:  {}", prov.manifest_sha256);
        println!("  Publisher Key: {}", prov.publisher_public_key);
        println!("  Authenticity:  VERIFIED");
    } else if artifact_or_prov_path.ends_with(".tar.gz") {
        let archive = crate::distribution::ToolchainArchive::load_from_file(p)?;
        archive.verify_integrity()?;
        archive.manifest.verify_signature(trusted_key, true)?;
        println!("Release Distribution Archive Verified Successfully:");
        println!("  Archive:       {}", p.display());
        println!("  Version:       {}", archive.manifest.version);
        println!("  Target:        {}", archive.manifest.target_triple);
        println!(
            "  Integrity:     PASSED ({} files verified)",
            archive.files.len()
        );
        println!(
            "  Publisher Key: {}",
            archive.manifest.publisher_key.as_deref().unwrap_or("none")
        );
        println!("  Authenticity:  VERIFIED");
    } else {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "Expected a .provenance.json or .tar.gz file for release verification",
        )));
    }
    Ok(())
}

pub fn release_list_cmd(
    channel_filter: Option<&str>,
    ledger_dir: Option<&str>,
) -> Result<(), CompilerError> {
    let ch = channel_filter
        .map(crate::distribution::ReleaseChannel::from_str_loose)
        .transpose()?;
    let l_dir = ledger_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("dist"));
    let ledger_path = crate::distribution::ReleaseLedger::ledger_path(&l_dir);
    let ledger = crate::distribution::ReleaseLedger::load_from_file(&ledger_path)?;
    let releases = ledger.list_releases(ch);

    println!("Published Salivo Releases (Total: {}):", releases.len());
    for r in releases {
        let status_str = if r.rolled_back {
            format!(
                "ROLLED_BACK ({})",
                r.rollback_reason.as_deref().unwrap_or("unknown")
            )
        } else if r.is_active {
            "ACTIVE".to_string()
        } else {
            "HISTORICAL".to_string()
        };
        println!(
            "  [{}] {} | v{} | {} | target: {} | commit: {} | artifact: {}",
            status_str,
            r.release_id,
            r.version,
            r.channel.as_str(),
            r.target_triple,
            if r.source_commit_sha.len() >= 8 {
                &r.source_commit_sha[..8]
            } else {
                &r.source_commit_sha
            },
            r.artifact_name
        );
    }
    Ok(())
}

pub fn release_status_cmd(ledger_dir: Option<&str>) -> Result<(), CompilerError> {
    let l_dir = ledger_dir
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("dist"));
    let ledger_path = crate::distribution::ReleaseLedger::ledger_path(&l_dir);
    let ledger = crate::distribution::ReleaseLedger::load_from_file(&ledger_path)?;

    println!("Salivo Active Release Channel Status:");
    for ch in &[
        crate::distribution::ReleaseChannel::Stable,
        crate::distribution::ReleaseChannel::Beta,
        crate::distribution::ReleaseChannel::Nightly,
        crate::distribution::ReleaseChannel::Lts,
    ] {
        println!("\n  Channel: {}", ch.as_str().to_uppercase());
        let mut has_any = false;
        for (key, release_id) in &ledger.channel_pointers {
            if key.starts_with(&format!("{}:", ch.as_str())) {
                if let Some(r) = ledger
                    .releases
                    .iter()
                    .find(|r| &r.release_id == release_id && r.is_active)
                {
                    has_any = true;
                    println!(
                        "    Target {}: {} (v{}, artifact {})",
                        r.target_triple, r.release_id, r.version, r.artifact_name
                    );
                }
            }
        }
        if !has_any {
            println!("    (no active release currently published)");
        }
    }
    Ok(())
}

pub fn deprecate_package_cmd(
    name: &str,
    version: &str,
    reason: Option<crate::deprecation::DeprecationReason>,
    message: Option<&str>,
    replacement: Option<&str>,
    since: Option<&str>,
    removal: Option<&str>,
) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let token = client.get_active_token()?;
    let deprecation = crate::deprecation::PackageDeprecation {
        is_deprecated: true,
        reason: reason.unwrap_or(crate::deprecation::DeprecationReason::Deprecated),
        message: message
            .unwrap_or("This package version is deprecated.")
            .to_string(),
        replacement: replacement.map(|s| s.to_string()),
        deprecated_since: since.map(|s| s.to_string()),
        removal_version: removal.map(|s| s.to_string()),
    };

    crate::registry_http_client::RegistryHttpClient::deprecate(
        &client.config.default_registry,
        &token,
        name,
        version,
        &deprecation,
    )?;

    println!(
        "Package '{}@{}' has been successfully deprecated.",
        name, version
    );
    Ok(())
}

pub fn undeprecate_package_cmd(name: &str, version: &str) -> Result<(), CompilerError> {
    let client = crate::registry::RegistryClient::new(false);
    let token = client.get_active_token()?;

    crate::registry_http_client::RegistryHttpClient::undeprecate(
        &client.config.default_registry,
        &token,
        name,
        version,
    )?;

    println!(
        "Package '{}@{}' has been successfully undeprecated (restored to active).",
        name, version
    );
    Ok(())
}

pub fn api_snapshot_cmd(
    source_path: &Path,
    output_path: Option<&Path>,
    package_name: Option<&str>,
    version: Option<&str>,
    stability: Option<crate::api_stability::ApiStability>,
) -> Result<crate::api_stability::ApiSnapshot, CompilerError> {
    let content = fs::read_to_string(source_path).map_err(CompilerError::IoError)?;
    let pkg_name = package_name.unwrap_or("unnamed");
    let ver = version.unwrap_or("0.1.0");
    let stab = stability.unwrap_or(crate::api_stability::ApiStability::Stable);

    let snapshot =
        crate::api_stability::ApiSnapshot::generate_from_source(&content, pkg_name, ver, stab)?;

    if let Some(out_p) = output_path {
        snapshot.save_to_file(out_p)?;
        println!("Public API snapshot written to '{}'.", out_p.display());
    } else {
        let json = serde_json::to_string_pretty(&snapshot).unwrap_or_default();
        println!("{}", json);
    }

    Ok(snapshot)
}

pub fn api_diff_cmd(
    old_path: &Path,
    new_path: &Path,
) -> Result<crate::api_stability::ApiDiff, CompilerError> {
    let old_snap = crate::api_stability::ApiSnapshot::load_from_file(old_path)?;
    let new_snap = crate::api_stability::ApiSnapshot::load_from_file(new_path)?;

    let diff = crate::api_stability::ApiDiff::diff(&old_snap, &new_snap);

    println!(
        "=== Public API Comparison: {} (v{} -> v{}) ===",
        diff.package_name, diff.old_version, diff.new_version
    );
    println!("Compatibility Verdict: {:?}", diff.compatibility);

    if diff.changes.is_empty() {
        println!("No public API changes detected (Identical API).");
    } else {
        println!("\nChanges detected ({}):", diff.changes.len());
        for ch in &diff.changes {
            let breaking_tag = if ch.is_breaking { " [BREAKING]" } else { "" };
            match &ch.change_kind {
                crate::api_stability::ApiChangeKind::Added => {
                    println!(
                        "  + Added {} '{}'{}",
                        ch.item_kind, ch.item_name, breaking_tag
                    );
                }
                crate::api_stability::ApiChangeKind::Removed => {
                    println!(
                        "  - Removed {} '{}'{}",
                        ch.item_kind, ch.item_name, breaking_tag
                    );
                }
                crate::api_stability::ApiChangeKind::Modified {
                    old_signature,
                    new_signature,
                } => {
                    println!(
                        "  * Modified {} '{}'{}:",
                        ch.item_kind, ch.item_name, breaking_tag
                    );
                    println!("      old: {}", old_signature);
                    println!("      new: {}", new_signature);
                }
                crate::api_stability::ApiChangeKind::StabilityChanged { old, new } => {
                    println!(
                        "  ~ Stability changed for {} '{}': {} -> {}{}",
                        ch.item_kind, ch.item_name, old, new, breaking_tag
                    );
                }
            }
        }
    }

    Ok(diff)
}

pub fn abi_check_cmd(
    old_path: &Path,
    new_path: &Path,
) -> Result<crate::api_stability::AbiCompatibility, CompilerError> {
    let old_abi = crate::api_stability::AbiMetadata::load_from_file(old_path)?;
    let new_abi = crate::api_stability::AbiMetadata::load_from_file(new_path)?;

    let compat = crate::api_stability::AbiMetadata::verify_compatibility(&old_abi, &new_abi);
    println!("=== ABI Verification Verdict ===");
    match &compat {
        crate::api_stability::AbiCompatibility::Compatible => {
            println!(
                "ABI is fully COMPATIBLE (abi_version: {}).",
                new_abi.abi_version
            );
        }
        crate::api_stability::AbiCompatibility::Breaking { reasons } => {
            println!(
                "ABI is INCOMPATIBLE / BREAKING ({} reasons):",
                reasons.len()
            );
            for r in reasons {
                println!("  - {}", r);
            }
        }
        crate::api_stability::AbiCompatibility::Unknown { reason } => {
            println!("ABI status is UNKNOWN: {}", reason);
        }
    }

    Ok(compat)
}

/// Name in a package's salivo.toml (`name = "..."` under [package]), or the directory name.
fn layout_package_name(pkg: &Path) -> String {
    let text = fs::read_to_string(pkg.join("salivo.toml")).unwrap_or_default();
    text.lines()
        .map(str::trim)
        .find_map(|l| {
            l.strip_prefix("name")
                .and_then(|r| r.trim_start().strip_prefix('='))
        })
        .map(|v| v.trim().trim_matches('"').to_string())
        .unwrap_or_else(|| {
            pkg.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        })
}

fn layout_sal_files(dir: &Path, out: &mut Vec<PathBuf>) {
    layout_sal_files_at(dir, out, true);
}

fn layout_sal_files_at(dir: &Path, out: &mut Vec<PathBuf>, at_root: bool) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        if p.is_dir() {
            if !salivo_common::source::is_non_source_dir(&name, at_root) && name != "node_modules" {
                layout_sal_files_at(&p, out, false);
            }
        } else if name.ends_with(".sal") {
            out.push(p);
        }
    }
}

/// `spm check-layout [path]`: enforces the layout the scaffold's AGENTS.md describes, so a project
/// stays consistent whoever (or whatever) edits it. Returns an error listing every violation.
pub fn check_layout(path: &str) -> Result<(), CompilerError> {
    let root = Path::new(path);
    let mut pkgs = Vec::new();
    if root.join("salivo.toml").is_file() {
        pkgs.push(root.to_path_buf());
    }
    for e in fs::read_dir(root)
        .map_err(CompilerError::IoError)?
        .flatten()
    {
        if e.path().is_dir() && e.path().join("salivo.toml").is_file() {
            pkgs.push(e.path());
        }
    }
    if pkgs.is_empty() {
        return Err(CompilerError::SemanticError(vec![format!(
            "{}: no salivo.toml (not a Salivo project)",
            root.display()
        )]));
    }
    let mut issues = Vec::new();
    let fullstack = root.join("backend").join("salivo.toml").is_file()
        && root.join("frontend").join("salivo.toml").is_file();
    if fullstack {
        for e in fs::read_dir(root)
            .map_err(CompilerError::IoError)?
            .flatten()
        {
            let n = e.file_name().to_string_lossy().into_owned();
            if !matches!(
                n.as_str(),
                "backend"
                    | "frontend"
                    | "AGENTS.md"
                    | "CLAUDE.md"
                    | "README.md"
                    | ".gitignore"
                    | ".git"
                    | ".vscode"
            ) {
                issues.push(format!(
                    "{}: not part of the fullstack layout (keep code in backend/ or frontend/)",
                    n
                ));
            }
        }
    }
    for pkg in &pkgs {
        let name = layout_package_name(pkg);
        let side = pkg
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut files = Vec::new();
        layout_sal_files(pkg, &mut files);
        for f in files {
            let rel = f.strip_prefix(pkg).unwrap_or(&f);
            let shown = Path::new(&side).join(rel).display().to_string();
            let mut parts: Vec<String> = rel
                .with_extension("")
                .iter()
                .map(|c| c.to_string_lossy().into_owned())
                .collect();
            if parts.first().map(String::as_str) != Some("src") {
                issues.push(format!("{}: sources belong in {}/src/", shown, side));
                continue;
            }
            parts.remove(0);
            let expected = if parts.len() == 1 && (parts[0] == "main" || parts[0] == "lib") {
                name.clone()
            } else {
                format!("{}.{}", name, parts.join("."))
            };
            let text = fs::read_to_string(&f).unwrap_or_default();
            let first = text
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with("//"));
            if first != Some(format!("module {};", expected).as_str()) {
                issues.push(format!(
                    "{}: first line must be `module {};`",
                    shown, expected
                ));
            }
            if fullstack {
                let banned: &[&str] = match side.as_str() {
                    "frontend" => &[
                        "salivo.std.web",
                        "salivo.std.db",
                        "salivo.std.fs",
                        "salivo.std.io",
                    ],
                    "backend" => &["salivo.std.browser", "salivo.std.ui"],
                    _ => &[],
                };
                for line in text.lines().map(str::trim).filter(|l| l.starts_with("><")) {
                    if let Some(b) = banned.iter().find(|b| {
                        line[2..].starts_with(*b)
                            && line[2 + b.len()..].starts_with(|c: char| c == ':' || c == ';')
                    }) {
                        issues.push(format!("{}: the {} must not import {}", shown, side, b));
                    }
                }
            }
        }
    }
    if issues.is_empty() {
        println!(
            "layout OK ({} package{})",
            pkgs.len(),
            if pkgs.len() == 1 { "" } else { "s" }
        );
        return Ok(());
    }
    Err(CompilerError::SemanticError(issues))
}
