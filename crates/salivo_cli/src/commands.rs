// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::diagnostics::CompilerError;
use crate::pipeline::CompilationPipeline;
use crate::project::{load_workspace, Package};
use crate::stage3_driver::{CompilerChoice, Joined, Stage3Outcome, Stage3Tool, Stage3Toolchain};
use inkwell::context::Context;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

static STD_FILE_CACHE: Mutex<Option<HashMap<PathBuf, String>>> = Mutex::new(None);

pub(crate) fn read_std_file_cached(path: &Path) -> Result<String, CompilerError> {
    let mut cache_guard = STD_FILE_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    let cache = cache_guard.get_or_insert_with(HashMap::new);
    if let Some(content) = cache.get(path) {
        return Ok(content.clone());
    }
    let content = fs::read_to_string(path).map_err(CompilerError::from)?;
    cache.insert(path.to_path_buf(), content.clone());
    Ok(content)
}

pub(crate) fn find_std_dir() -> PathBuf {
    if let Ok(env_std) = std::env::var("SALIVO_STD_PATH") {
        let p = PathBuf::from(env_std);
        if p.is_dir() {
            return p;
        }
    }

    if let Ok(exe_path) = std::env::current_exe() {
        if let Some(exe_dir) = exe_path.parent() {
            let candidate_paths = [
                exe_dir.join("..").join("lib").join("salivo").join("std"),
                exe_dir.join("std"),
                exe_dir.join("..").join("std"),
            ];
            for cand in &candidate_paths {
                if cand.is_dir() {
                    return cand.clone();
                }
            }
        }
        let mut climb = exe_path;
        while climb.pop() {
            let std_path = climb.join("std");
            if std_path.is_dir() {
                return std_path;
            }
            let lib_std = climb.join("lib").join("salivo").join("std");
            if lib_std.is_dir() {
                return lib_std;
            }
        }
    }

    let mut current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    loop {
        let std_path = current.join("std");
        if std_path.is_dir() {
            return std_path;
        }
        if !current.pop() {
            break;
        }
    }

    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".to_string());
    let user_std = Path::new(&home)
        .join(".salivo")
        .join("lib")
        .join("salivo")
        .join("std");
    if user_std.is_dir() {
        return user_std;
    }
    let user_std_direct = Path::new(&home).join(".salivo").join("std");
    if user_std_direct.is_dir() {
        return user_std_direct;
    }

    PathBuf::from("std")
}

/// The `.sal` files of a package rooted at `dir` (see `is_non_source_dir`).
fn discover_project_files(dir: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
    discover_sal_files(dir, true)
}

fn discover_sal_files(dir: &Path, at_root: bool) -> Result<Vec<PathBuf>, std::io::Error> {
    let mut files = Vec::new();
    if dir.is_dir() {
        let mut entries: Vec<_> = fs::read_dir(dir)?.collect::<Result<_, _>>()?;
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                let name = entry.file_name().to_string_lossy().to_string();
                if salivo_common::source::is_non_source_dir(&name, at_root) {
                    continue;
                }
                files.extend(discover_sal_files(&path, false)?);
            } else if path.extension().and_then(|s| s.to_str()) == Some("sal") {
                files.push(path);
            }
        }
    }
    Ok(files)
}

fn extract_header_imports(source: &str) -> Vec<String> {
    let mut headers = Vec::new();
    let mut in_block_comment = false;
    let mut cleaned = String::new();

    for line in source.lines() {
        let mut line_str = line;

        // Handle block comments across multiple lines
        if in_block_comment {
            if let Some(end_idx) = line_str.find("*/") {
                line_str = &line_str[end_idx + 2..];
                in_block_comment = false;
            } else {
                cleaned.push('\n');
                continue;
            }
        }

        // Strip single-line block comments /* ... */
        let mut cleaned_line = String::new();
        let mut remainder = line_str;
        while let Some(start_idx) = remainder.find("/*") {
            cleaned_line.push_str(&remainder[..start_idx]);
            if let Some(end_idx) = remainder[start_idx + 2..].find("*/") {
                let actual_end = start_idx + 2 + end_idx + 2;
                remainder = &remainder[actual_end..];
            } else {
                in_block_comment = true;
                remainder = "";
                break;
            }
        }
        cleaned_line.push_str(remainder);

        // Strip single-line comments //
        let code_part = if let Some(comment_idx) = cleaned_line.find("//") {
            &cleaned_line[..comment_idx]
        } else {
            &cleaned_line
        };

        cleaned.push_str(code_part);
        cleaned.push('\n');
    }

    // Extract all >< header imports across the entire source (supports multi-line)
    let mut code_remainder = cleaned.as_str();
    while let Some(start_pos) = code_remainder.find("><") {
        let after_prefix = &code_remainder[start_pos + 2..];
        // a declaration ends at its `;`, or, when it opens no `{ }` group, at the end of its line
        // (the parser takes the `;` as optional)
        let semi = after_prefix.find(';');
        let line_end = after_prefix
            .find('\n')
            .filter(|&n| after_prefix.find('{').map_or(true, |b| n < b));
        let decl_end = match (semi, line_end) {
            (Some(s), Some(n)) if n < s => Some(n),
            (None, Some(n)) => Some(n),
            (s, _) => s,
        };
        if let Some(semi_pos) = decl_end {
            let decl = after_prefix[..semi_pos].trim();
            if let Some(idx) = decl.find("::{") {
                let prefix = decl[..idx].trim();
                if !prefix.is_empty() {
                    headers.push(prefix.to_string());
                }
            } else if let Some(idx) = decl.find(".{") {
                let prefix = decl[..idx].trim();
                if !prefix.is_empty() {
                    headers.push(prefix.to_string());
                }
            } else {
                let mod_name = decl.split_whitespace().next().unwrap_or("").trim();
                if !mod_name.is_empty() {
                    headers.push(mod_name.to_string());
                }
            }
            code_remainder = &after_prefix[semi_pos + 1..];
        } else {
            break;
        }
    }
    headers
}

fn has_module_declaration(content: &str) -> bool {
    let mut in_block_comment = false;
    for line in content.lines() {
        let mut line_str = line;

        if in_block_comment {
            if let Some(end_idx) = line_str.find("*/") {
                line_str = &line_str[end_idx + 2..];
                in_block_comment = false;
            } else {
                continue;
            }
        }

        let mut cleaned_line = String::new();
        let mut remainder = line_str;
        while let Some(start_idx) = remainder.find("/*") {
            cleaned_line.push_str(&remainder[..start_idx]);
            if let Some(end_idx) = remainder[start_idx + 2..].find("*/") {
                let actual_end = start_idx + 2 + end_idx + 2;
                remainder = &remainder[actual_end..];
            } else {
                in_block_comment = true;
                remainder = "";
                break;
            }
        }
        cleaned_line.push_str(remainder);

        let code_part = if let Some(comment_idx) = cleaned_line.find("//") {
            &cleaned_line[..comment_idx]
        } else {
            &cleaned_line
        };

        // a leading UTF-8 byte order mark (U+FEFF) is not whitespace to `trim`
        let trimmed = code_part.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
        if trimmed.starts_with("module ") {
            return true;
        }
    }
    false
}

/// The package stem a `><header` names, with the official prefixes removed (`salivoasync` -> `async`)
fn package_header_stem(header: &str) -> &str {
    if let Some(suffix) = header.strip_prefix("salivo_") {
        suffix
    } else if let Some(suffix) = header.strip_prefix("@salivo/") {
        suffix
    } else if let Some(suffix) = header.strip_prefix("@salivostd/") {
        suffix
    } else if let Some(suffix) = header.strip_prefix("salivostd_") {
        suffix
    } else if let Some(suffix) = header.strip_prefix("salivo.") {
        suffix
    } else if let Some(suffix) = header.strip_prefix("salivo") {
        if suffix.is_empty() {
            header
        } else {
            suffix
        }
    } else {
        header
    }
}

/// Marks the packages whose source is already joined (their `module` declarations) as loaded, so
/// the header resolver does not add them a second time from packages/
fn mark_joined_packages(src: &str, loaded: &mut HashSet<String>) {
    for line in src.lines() {
        if let Some(rest) = line.trim().strip_prefix("module ") {
            if let Some(name) = rest.trim().strip_suffix(';') {
                loaded.insert(format!("pkg_{}", package_header_stem(name.trim())));
            }
        }
    }
}

fn resolve_on_demand_headers(
    headers: &[String],
    std_dir: &Path,
    workspace_dir: Option<&Path>,
    loaded: &mut HashSet<String>,
    output: &mut String,
) -> Result<(), CompilerError> {
    for header in headers {
        // Strictly reject any legacy std_ headers
        if header.starts_with("std_") || header.starts_with("std.") || header == "std" {
            let suggested = header
                .strip_prefix("std_")
                .or_else(|| header.strip_prefix("std."))
                .unwrap_or(header);
            return Err(CompilerError::SemanticError(vec![format!(
                "Banned legacy header import '><{}'. Standard library headers must strictly use the canonical '><salivo.std.{}' format.",
                header,
                suggested
            )]));
        }

        // 1. Resolve standard library modules (canonical salivo.std.<mod> ONLY)
        let mod_stem_opt = if let Some(suffix) = header.strip_prefix("salivo.std.") {
            Some(suffix.split('.').next().unwrap_or(suffix))
        } else {
            None
        };

        if let Some(mod_stem) = mod_stem_opt {
            let std_file = std_dir.join(format!("{}.sal", mod_stem));
            if std_file.exists() && std_file.is_file() {
                let mod_key = format!("salivo.std.{}", mod_stem);
                if loaded.insert(mod_key) {
                    let content = read_std_file_cached(&std_file)?;
                    let nested_headers = extract_header_imports(&content);
                    resolve_on_demand_headers(
                        &nested_headers,
                        std_dir,
                        workspace_dir,
                        loaded,
                        output,
                    )?;
                    if !has_module_declaration(&content) {
                        output.push_str(&format!("module salivo.std.{};\n", mod_stem));
                    }
                    output.push_str(&content);
                    output.push_str("\n\n");
                }
                continue;
            }
        }

        // 2. Check if it's an official package header
        let pkg_stem = package_header_stem(header);

        let pkg_stem_hyphen = pkg_stem.replace('_', "-");

        let mut roots = Vec::new();
        if let Some(base_dir) = workspace_dir {
            roots.push(base_dir.join("packages"));
        }
        if let Ok(cache_env) = std::env::var("SALIVO_CACHE_DIR") {
            roots.push(PathBuf::from(cache_env).join("packages"));
        } else {
            let home = std::env::var("USERPROFILE")
                .or_else(|_| std::env::var("HOME"))
                .unwrap_or_else(|_| ".".to_string());
            roots.push(
                Path::new(&home)
                    .join(".salivo")
                    .join("cache")
                    .join("packages"),
            );
        }

        for pkgs_root in roots {
            if !pkgs_root.is_dir() {
                continue;
            }

            let mut pkg_dirs = vec![
                pkgs_root.join("@salivostd").join(pkg_stem),
                pkgs_root.join("@salivostd").join(&pkg_stem_hyphen),
                pkgs_root.join("@salivo").join(pkg_stem),
                pkgs_root.join("@salivo").join(&pkg_stem_hyphen),
                pkgs_root.join(pkg_stem),
                pkgs_root.join(&pkg_stem_hyphen),
                pkgs_root.join(format!("{}-framework", pkg_stem)),
                pkgs_root.join(format!("{}-framework", pkg_stem_hyphen)),
                pkgs_root.join(format!("salivo_{}", pkg_stem)),
                pkgs_root.join(format!("salivo-{}", pkg_stem)),
                pkgs_root.join(format!("salivo-{}", pkg_stem_hyphen)),
            ];

            if pkg_stem == "cliframework" {
                pkg_dirs.push(pkgs_root.join("cli-framework"));
                pkg_dirs.push(pkgs_root.join("cli-framework-framework"));
                pkg_dirs.push(pkgs_root.join("@salivo").join("cli-framework"));
            }

            if let Ok(entries) = fs::read_dir(&pkgs_root) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        let dirname = entry.file_name().to_string_lossy().to_string();
                        if dirname.starts_with('@') {
                            // Scoped directory e.g. @salivostd/math
                            pkg_dirs.push(path.join(pkg_stem));
                            pkg_dirs.push(path.join(&pkg_stem_hyphen));
                            if pkg_stem == "cliframework" {
                                pkg_dirs.push(path.join("cli-framework"));
                            }
                        }
                        let norm_dir = dirname.replace('-', "_").replace("_framework", "");
                        let norm_stem = pkg_stem
                            .replace('-', "_")
                            .replace("_framework", "")
                            .replace("framework", "");
                        if norm_dir == norm_stem
                            || norm_dir == format!("{}_framework", norm_stem)
                            || norm_dir == format!("salivo_{}", norm_stem)
                            || norm_dir == format!("salivo_{}_framework", norm_stem)
                        {
                            pkg_dirs.push(path);
                        }
                    }
                }
            }

            let mut found = false;
            for p in &pkg_dirs {
                if !p.exists() || !p.is_dir() {
                    continue;
                }

                let pkg_key = format!("pkg_{}", pkg_stem);
                if loaded.insert(pkg_key) {
                    let mut src_dir = if p.join("src").exists() {
                        p.join("src")
                    } else {
                        p.clone()
                    };

                    // If version subdirectories exist (e.g. packages/@org/pkg/1.0.0/src)
                    if !src_dir.join("lib.sal").exists() && !src_dir.join("main.sal").exists() {
                        if let Ok(sub_entries) = fs::read_dir(p) {
                            for sub in sub_entries.flatten() {
                                let sub_p = sub.path();
                                if sub_p.is_dir() && sub_p.join("src").exists() {
                                    src_dir = sub_p.join("src");
                                    break;
                                }
                            }
                        }
                    }

                    if let Ok(pkg_files) = discover_sal_files(&src_dir, false) {
                        for pf in pkg_files {
                            if pf.file_name().and_then(|n| n.to_str()) == Some("main.sal") {
                                continue;
                            }
                            let content = salivo_common::source::read_source(&pf)
                                .map_err(CompilerError::from)?;
                            let nested = extract_header_imports(&content);
                            resolve_on_demand_headers(
                                &nested,
                                std_dir,
                                workspace_dir,
                                loaded,
                                output,
                            )?;
                            let stem = pf.file_stem().unwrap().to_str().unwrap();
                            if !has_module_declaration(&content) {
                                let mod_name = if stem == "lib" {
                                    header.clone()
                                } else {
                                    format!("{}_{}", header, stem)
                                };
                                output.push_str(&format!("module {};\n", mod_name));
                            }
                            output.push_str(&content);
                            output.push_str("\n\n");
                        }
                    }
                }
                found = true;
                break;
            }
            if found {
                break;
            }
        }
    }
    Ok(())
}

/// The package that owns `file` (nearest `salivo.toml` with a `[package]` name) and its `src/`
fn own_package(file: &Path) -> Option<(String, PathBuf)> {
    let mut dir = file.parent()?.to_path_buf();
    loop {
        if let Ok(text) = fs::read_to_string(dir.join("salivo.toml")) {
            let name = toml::from_str::<toml::Value>(&text).ok().and_then(|v| {
                let n = v.get("package")?.get("name")?.as_str()?;
                Some(n.to_string())
            });
            if let Some(name) = name {
                return Some((name, dir.join("src")));
            }
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// One module of the package that owns a source file: its file, the `module` line `sf` added (empty when
/// the file has its own) and its text
struct OwnModule {
    file: PathBuf,
    added: String,
    content: String,
}

impl OwnModule {
    fn text(&self) -> String {
        format!("{}{}", self.added, self.content)
    }
}

/// The `src/` of every package the package at `dir` depends on by path, directly or not, by name.
/// A dependency that cannot be read is left for the front end to report as unresolved.
fn collect_path_dependencies(dir: &Path, pkgs: &mut HashMap<String, PathBuf>) {
    let Some(manifest) = fs::read_to_string(dir.join("salivo.toml"))
        .ok()
        .and_then(|t| toml::from_str::<toml::Value>(&t).ok())
    else {
        return;
    };
    let Some(deps) = manifest.get("dependencies").and_then(|d| d.as_table()) else {
        return;
    };
    for (name, dep) in deps {
        let Some(path) = dep.get("path").and_then(|p| p.as_str()) else {
            continue;
        };
        if !pkgs.contains_key(name) {
            let dep_dir = dir.join(path);
            pkgs.insert(name.clone(), dep_dir.join("src"));
            collect_path_dependencies(&dep_dir, pkgs);
        }
    }
}

/// The modules `file` imports from its own package and that package's path dependencies, dependencies
/// first, each as source with its `module` line: `><name.a.b` is `src/a/b.sal` (the layout rule);
/// `name` alone is `src/main.sal`, which is never imported. A missing file is left for the front end
/// to report as unresolved.
fn own_package_modules(
    file: &Path,
    headers: &[String],
    desugar: bool,
) -> Result<Vec<OwnModule>, CompilerError> {
    let mut out = Vec::new();
    if let Some((name, src)) = own_package(file) {
        let mut pkgs = HashMap::new();
        let root = src.parent().map(Path::to_path_buf).unwrap_or_default();
        pkgs.insert(name, src);
        collect_path_dependencies(&root, &mut pkgs);
        let mut seen = HashSet::new();
        collect_own_modules(&pkgs, headers, desugar, &mut seen, &mut out)?;
    }
    Ok(out)
}

fn collect_own_modules(
    pkgs: &HashMap<String, PathBuf>,
    headers: &[String],
    desugar: bool,
    seen: &mut HashSet<String>,
    out: &mut Vec<OwnModule>,
) -> Result<(), CompilerError> {
    for h in headers {
        let Some((name, rest)) = h.split_once('.') else {
            continue;
        };
        let Some(src) = pkgs.get(name) else {
            continue;
        };
        let path = src.join(format!("{}.sal", rest.replace('.', "/")));
        if rest == "main" || !path.is_file() || !seen.insert(h.clone()) {
            continue;
        }
        let content = if desugar {
            read_desugared(&path)?
        } else {
            salivo_common::source::read_source(&path).map_err(CompilerError::from)?
        };
        collect_own_modules(pkgs, &extract_header_imports(&content), desugar, seen, out)?;
        let added = if has_module_declaration(&content) {
            String::new()
        } else {
            format!("module {};\n", h)
        };
        out.push(OwnModule {
            file: path,
            added,
            content,
        });
    }
    Ok(())
}

/// Reads a project source file with async syntax desugared (salivo_frontend::desugar), so the
/// imports it adds are resolved like the file's own.
fn read_desugared(file: &Path) -> Result<String, CompilerError> {
    let content = salivo_common::source::read_source(file).map_err(CompilerError::from)?;
    salivo_frontend::desugar::desugar_async(&content)
        .map_err(|e| CompilerError::ParseError(vec![format!("{}: {}", file.display(), e)]))
}

fn get_package_source(pkg: &Package) -> Result<String, CompilerError> {
    package_source(pkg, true)
}

/// A package's modules in one source; `desugar` rewrites async syntax for the Rust pipeline
/// (Stage 3 reads it natively)
fn package_source(pkg: &Package, desugar: bool) -> Result<String, CompilerError> {
    let mut combined = Joined::default();
    push_package(pkg, desugar, &mut combined)?;
    Ok(combined.text)
}

/// Appends a package's files to `out`, each with the `module` line `sf` gives it when it has none
fn push_package(pkg: &Package, desugar: bool, out: &mut Joined) -> Result<(), CompilerError> {
    let project_files = discover_project_files(&pkg.path).unwrap_or_default();

    for file in project_files {
        let content = if desugar {
            read_desugared(&file)?
        } else {
            salivo_common::source::read_source(&file).map_err(CompilerError::from)?
        };
        let stem = file.file_stem().unwrap().to_str().unwrap();
        let added = if has_module_declaration(&content) {
            String::new()
        } else {
            format!("module {};\n", stem)
        };
        out.push(&file, &added, &content, "\n\n");
    }
    Ok(())
}

/// A package as Stage 3 compiles it: its direct dependencies' files, then its own
fn package_program(
    workspace: &crate::project::Workspace,
    pkg: &Package,
) -> Result<Joined, CompilerError> {
    let mut j = Joined::default();
    for dep_name in &pkg.dependencies {
        if let Some(dep_pkg) = workspace.packages.get(dep_name) {
            push_package(dep_pkg, false, &mut j)?;
        }
    }
    push_package(pkg, false, &mut j)?;
    Ok(j)
}

/// The program of one source file: the file as it is, or, when it imports modules of its own package (a
/// test, `sf build src/main.sal`), those modules and then the file, joined as a package build joins them
fn file_program(p: &Path, entry: &str) -> Result<Joined, CompilerError> {
    let entry_abs = fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let mods = own_package_modules(&entry_abs, &extract_header_imports(entry), false)?;
    if mods.is_empty() {
        return Ok(Joined::single(p));
    }
    let mut j = Joined::default();
    for m in &mods {
        j.push(&m.file, &m.added, &m.content, "\n\n");
    }
    let added = if has_module_declaration(entry) {
        ""
    } else {
        "module main;\n"
    };
    j.push(p, added, entry, "");
    Ok(j)
}

/// A joined source in a temp file, deleted on drop
struct TempSource(PathBuf);

impl TempSource {
    fn write(text: &str) -> Result<Self, CompilerError> {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "salivo_program_{}_{}.sal",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::write(&path, text).map_err(CompilerError::IoError)?;
        Ok(Self(path))
    }
}

impl Drop for TempSource {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// One run of a Stage 3 tool on `prog`: `file` itself, or the joined source in a temp file
fn run_program(
    tools: &Stage3Toolchain,
    file: &Path,
    prog: &Joined,
    tool: Stage3Tool,
) -> Result<String, CompilerError> {
    let temp = if prog.is_joined() {
        Some(TempSource::write(&prog.text)?)
    } else {
        None
    };
    let source = temp.as_ref().map(|t| t.0.as_path()).unwrap_or(file);
    crate::stage3_driver::run_tool(tools, source, &find_std_dir(), prog, tool)
}

fn stage3_missing(rust_hint: &str) -> CompilerError {
    CompilerError::BackendError(format!(
        "the Stage 3 compiler (salivoc) was not found next to sf or through SALIVO_STAGE3_COMPILER / SALIVO_STAGE3_DIR; reinstall the SDK, or {}",
        rust_hint
    ))
}

fn get_legacy_source(file_path: &str) -> Result<(String, usize), CompilerError> {
    let std_dir = find_std_dir();
    let prelude_path = std_dir.join("prelude.sal");
    let mut combined = String::new();
    let mut loaded_modules = HashSet::new();
    if prelude_path.exists() {
        let content = fs::read_to_string(&prelude_path).map_err(CompilerError::from)?;
        combined.push_str(&content);
        combined.push_str("\n\n");
        loaded_modules.insert("salivo.std.prelude".to_string());
    }
    let core_path = std_dir.join("core.sal");
    if core_path.exists() {
        let content = fs::read_to_string(&core_path).map_err(CompilerError::from)?;
        if !has_module_declaration(&content) {
            combined.push_str("module salivo.std.core;\n");
        }
        combined.push_str(&content);
        combined.push_str("\n\n");
        loaded_modules.insert("salivo.std.core".to_string());
    }

    let entry_path = if Path::new(file_path).is_absolute() {
        Path::new(file_path).to_path_buf()
    } else {
        std::env::current_dir().unwrap().join(file_path)
    };

    let project_files = if entry_path.is_dir() {
        discover_project_files(&entry_path)?
    } else {
        vec![entry_path.to_path_buf()]
    };

    let mut current_dir_opt = if entry_path.is_dir() {
        Some(entry_path.to_path_buf())
    } else {
        entry_path.parent().map(|p| p.to_path_buf())
    };

    let mut workspace_dir = None;
    while let Some(mut current) = current_dir_opt.clone() {
        if current.join("salivo.toml").exists() || current.join("packages").exists() {
            workspace_dir = Some(current);
            break;
        }
        if !current.pop() {
            break;
        }
        current_dir_opt = Some(current);
    }

    // 2. Scan entry files for all header imports and resolve on-demand!
    let mut all_headers = Vec::new();
    let mut project_file_contents = Vec::new();
    for file in &project_files {
        let content = read_desugared(file)?;
        all_headers.extend(extract_header_imports(&content));
        project_file_contents.push((file.clone(), content));
    }

    // The package's own modules a single file imports (a test in tests/ imports src/ modules)
    let own_modules = if entry_path.is_file() {
        own_package_modules(&entry_path, &all_headers, true)?
    } else {
        Vec::new()
    };
    for m in &own_modules {
        all_headers.extend(extract_header_imports(&m.content));
    }

    resolve_on_demand_headers(
        &all_headers,
        &std_dir,
        workspace_dir.as_deref(),
        &mut loaded_modules,
        &mut combined,
    )?;
    for m in &own_modules {
        combined.push_str(&m.text());
        combined.push_str("\n\n");
    }

    // 3. Append project files
    let header_lines = combined.lines().count();
    let mut line_offset = header_lines;
    let single_file_entry = project_file_contents.len() == 1;
    for (file, content) in project_file_contents {
        let stem = file.file_stem().unwrap().to_str().unwrap();
        if !has_module_declaration(&content) {
            let contains_main_func = content.contains("func main(")
                || content.contains("func main (")
                || content.contains("func main<")
                || content.contains("func main <");
            let mod_name = if stem == "main" || single_file_entry || contains_main_func {
                "main"
            } else {
                stem
            };
            combined.push_str(&format!("module {};\n", mod_name));
            line_offset += 1;
        }
        combined.push_str(&content);
        combined.push_str("\n\n");
    }

    Ok((combined, line_offset))
}

fn compile_source(
    source: &str,
    out_path: &Path,
    keep_temp: bool,
    verbose: bool,
    is_bin: bool,
    opt_level: salivo_backend::target::SalivoOptLevel,
    native_cpu: bool,
    line_offset: usize,
) -> Result<(), CompilerError> {
    let mut pipeline = CompilationPipeline::new(source, verbose);
    pipeline.opt_level = opt_level;
    pipeline.native_cpu = native_cpu;
    pipeline.line_offset = line_offset;
    let meta = pipeline.compile("main", out_path, keep_temp, is_bin)?;
    if verbose && meta.is_some() {
        println!(
            "Compilation Successful. Executable at {}",
            out_path.display()
        );
    }
    Ok(())
}

fn get_out_path(file_path: &Path) -> PathBuf {
    let stem = file_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("out");
    let bin_name = if cfg!(target_os = "windows") {
        format!("{}.exe", stem)
    } else {
        stem.to_string()
    };
    let build_dir = Path::new("build");
    let _ = fs::create_dir_all(build_dir);
    build_dir.join(bin_name)
}

/// Stage 37.1: cross-compiles one source file for a non-native target. Only `wasm32` exists; it
/// needs the Stage 3 compiler and never falls back to a native build.
pub fn build_target(
    file: &str,
    target: &str,
    verbose: bool,
    opt_level: salivo_backend::target::SalivoOptLevel,
    compiler: Option<&str>,
) -> Result<(), CompilerError> {
    let fail = |msg: String| {
        Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            msg,
        )))
    };
    if target != "wasm32" {
        return fail(format!(
            "unknown target '{}' (supported: native, wasm32)",
            target
        ));
    }
    if CompilerChoice::resolve(compiler)? != CompilerChoice::Stage3 {
        return fail("the wasm32 target is implemented by the Stage 3 compiler only".into());
    }
    let p = Path::new(file);
    let is_package = p.is_dir() && p.join("salivo.toml").exists();
    if !p.is_file() && !is_package {
        return fail(format!(
            "{} is neither a source file nor a package directory (salivo.toml)",
            file
        ));
    }
    let tools = Stage3Toolchain::locate().ok_or_else(|| {
        CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "Stage 3 compiler not found",
        ))
    })?;
    // A binary package compiles as one source (its modules after its dependencies' modules), like
    // a native package build, into <package>/build/<name>.wasm; Stage 3 reports the errors
    let (src_path, out_path, joined, map) = if is_package {
        let workspace = load_workspace(p)?;
        let here = fs::canonicalize(p).map_err(CompilerError::IoError)?;
        let bins: Vec<&Package> = workspace
            .packages
            .values()
            .filter(|k| k.package_type == crate::manifest::PackageType::Bin)
            .collect();
        let pkg = bins
            .iter()
            .find(|k| fs::canonicalize(&k.path).ok().as_deref() == Some(here.as_path()))
            .or(if bins.len() == 1 { bins.first() } else { None })
            .copied();
        let Some(pkg) = pkg else {
            return fail(format!(
                "{}: the wasm32 target builds one binary package (type = \"bin\")",
                file
            ));
        };
        let map = package_program(&workspace, pkg)?;
        let build_dir = pkg.path.join("build");
        fs::create_dir_all(&build_dir).map_err(CompilerError::IoError)?;
        let joined = build_dir.join(format!("{}.stage3.sal", pkg.name));
        fs::write(&joined, &map.text).map_err(CompilerError::IoError)?;
        let out = build_dir.join(format!("{}.wasm", pkg.name));
        (joined.clone(), out, Some(joined), map)
    } else {
        (
            p.to_path_buf(),
            get_out_path(p).with_extension("wasm"),
            None,
            Joined::single(p),
        )
    };
    let _ = fs::remove_file(&out_path);
    std::env::set_var("SALIVO_TARGET_TRIPLE", "wasm32-unknown-unknown");
    let outcome = crate::stage3_driver::compile(
        &tools,
        &src_path,
        &out_path,
        &find_std_dir(),
        opt_level,
        false,
        false,
        verbose,
        &map,
    );
    if let Some(j) = joined {
        let _ = fs::remove_file(j);
    }
    let outcome = outcome?;
    match outcome {
        Stage3Outcome::Built => {
            println!("wasm32 module: {}", out_path.display());
            Ok(())
        }
        Stage3Outcome::Rejected(text) => Err(CompilerError::BackendError(text)),
        Stage3Outcome::Unsupported(reason) => match reason.split("undefined symbol: ").nth(1) {
            Some(sym) => fail(format!(
                "{} uses '{}', a runtime API not available on wasm32",
                file,
                sym.trim()
            )),
            None => fail(format!("wasm32 compilation of {} failed: {}", file, reason)),
        },
    }
}

pub fn build(
    file: &str,
    keep_temp: bool,
    verbose: bool,
    opt_level: salivo_backend::target::SalivoOptLevel,
    native_cpu: bool,
    compiler: CompilerChoice,
) -> Result<(), CompilerError> {
    let p = Path::new(file);
    let is_dir = p.is_dir();

    let entry_src = if p.is_file() {
        salivo_common::source::read_source(p).ok()
    } else {
        None
    };

    // Stage 37.2/37.3: the browser bridge exists only in wasm32 modules; never build a native
    // binary that would link (or fake) it
    if let Some(api) = entry_src.as_deref().and_then(browser_api_use) {
        return Err(CompilerError::IoError(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            format!(
                "{} uses {}, which is only available in the browser: build it with --target wasm32",
                file, api
            ),
        )));
    }

    // A capability policy is enforced only by Kiln's linker (Stage 3: single files and binary
    // packages): refuse every route that would build without it instead of silently skipping the check
    let policy = crate::stage3_driver::capability_policy();
    let is_package = is_dir && p.join("salivo.toml").exists();
    if policy
        && (compiler != CompilerChoice::Stage3
            || !(p.is_file() || is_package)
            || Stage3Toolchain::locate().is_none())
    {
        return Err(CompilerError::LinkerError(
            "--deny/--caps/--budget/--certify/--sla need the Stage 3 compiler with the Kiln backend and a source file or package".to_string(),
        ));
    }

    // The Rust pipeline frees almost nothing (no ownership analysis), so it is never used unless asked
    // for (`--compiler rust` / SALIVO_COMPILER=rust, Salivo developers): Stage 3 builds files and
    // packages, and a program it cannot compile is an error naming the gap, not a silent Rust build.
    let rust_hint = "pass --compiler rust to build with the Rust pipeline (Salivo developers only: it frees almost no memory)";
    if compiler == CompilerChoice::Stage3 && Stage3Toolchain::locate().is_none() {
        return Err(stage3_missing(rust_hint));
    }
    if compiler == CompilerChoice::Stage3 && is_dir && !is_package {
        return Err(CompilerError::BackendError(format!(
            "{} has no salivo.toml: create a package with `spm new`, or {}",
            file, rust_hint
        )));
    }

    // Single files go to the self-hosted Stage 3 compiler (packages: see the salivo.toml branch below),
    // whose own front end reports the errors, with lines in the user's files
    if compiler == CompilerChoice::Stage3 && p.is_file() {
        if let Some(tools) = Stage3Toolchain::locate() {
            let entry = entry_src.as_deref().unwrap_or_default();
            // A file that imports its own package's modules is compiled joined with them, as a
            // package build does
            let prog = file_program(p, entry)?;
            if entry_src.is_some() {
                if let Err(e) = require_main(entry, file) {
                    // a program with errors and no main: the errors first
                    run_program(&tools, p, &prog, Stage3Tool::Check)?;
                    return Err(e);
                }
            }
            let out_path = get_out_path(p);
            let joined = if prog.is_joined() {
                let path = out_path.with_extension("stage3.sal");
                fs::write(&path, &prog.text).map_err(CompilerError::IoError)?;
                Some(path)
            } else {
                None
            };
            let outcome = crate::stage3_driver::compile(
                &tools,
                joined.as_deref().unwrap_or(p),
                &out_path,
                &find_std_dir(),
                opt_level,
                native_cpu,
                keep_temp,
                verbose,
                &prog,
            );
            if let (Some(path), false) = (&joined, keep_temp) {
                let _ = fs::remove_file(path);
            }
            match outcome? {
                Stage3Outcome::Built => return Ok(()),
                Stage3Outcome::Rejected(text) => return Err(CompilerError::BackendError(text)),
                Stage3Outcome::Unsupported(reason) => {
                    return Err(CompilerError::BackendError(format!(
                        "Stage 3 cannot compile {} yet: {}\n{}",
                        file, reason, rust_hint
                    )))
                }
            }
        }
    }

    if is_package {
        let workspace = load_workspace(p)?;
        if verbose {
            println!(
                "Found workspace/package. Build order: {:?}",
                workspace.build_order
            );
        }
        let (dep_graph, _lock) = crate::resolver::resolve_workspace_dependencies(p)?;
        let build_plan = crate::build_plan::BuildPlan::create(&dep_graph, p, false)?;
        if verbose {
            println!(
                "Incremental Build Plan created with {} step(s).",
                build_plan.steps.len()
            );
        }
        let std_dir = find_std_dir();
        let base_prelude = get_base_prelude(&std_dir)?;
        // Binary packages go to Stage 3 too: their modules and dependencies in one source, with
        // the std imports left for Stage 3 to resolve. Same diagnostics as the Rust compiler first.
        let stage3 = if compiler == CompilerChoice::Stage3 {
            Stage3Toolchain::locate()
        } else {
            None
        };
        // Libraries no binary joins in are checked on their own (the binaries' compiles report the rest)
        let joined_deps: HashSet<&String> = workspace
            .packages
            .values()
            .filter(|k| k.package_type == crate::manifest::PackageType::Bin)
            .flat_map(|k| k.dependencies.iter())
            .collect();

        // With a policy, every binary is relinked (an up-to-date one never went through the check),
        // and with several binaries each gets its own manifest: <caps>.<package>
        let manifest = std::env::var("SALIVO_CAP_MANIFEST").unwrap_or_default();
        let bins = workspace
            .packages
            .values()
            .filter(|pkg| pkg.package_type == crate::manifest::PackageType::Bin)
            .count();
        let settings = format!(
            "{:?}|{}|{:?}|{:?}",
            opt_level,
            native_cpu,
            compiler,
            stage3.as_ref().map(|t| file_identity(&t.compiler))
        );
        for step in &build_plan.steps {
            let stamp_path = PathBuf::from(format!("{}.stamp", step.output_binary.display()));
            let fingerprint = workspace
                .packages
                .get(&step.package_name)
                .map(|pkg| package_build_fingerprint(&workspace, pkg, &std_dir, &settings))
                .unwrap_or_default();
            if !policy
                && step.output_binary.exists()
                && fs::read_to_string(&stamp_path).ok().as_deref() == Some(fingerprint.as_str())
            {
                if verbose {
                    println!("Skipping package {} (up to date)", step.package_name);
                }
                continue;
            }
            // A failed build must not leave the old stamp next to the old binary
            let _ = fs::remove_file(&stamp_path);
            if let Some(pkg) = workspace.packages.get(&step.package_name) {
                // A library has no code of its own to emit: its source is compiled into every binary
                // that depends on it, and one nobody depends on is only checked
                if let (Some(tools), false) = (
                    &stage3,
                    pkg.package_type == crate::manifest::PackageType::Bin,
                ) {
                    if !joined_deps.contains(&pkg.name) {
                        run_program(
                            tools,
                            Path::new(""),
                            &package_program(&workspace, pkg)?,
                            Stage3Tool::Check,
                        )?;
                    }
                    continue;
                }
                if let (Some(tools), crate::manifest::PackageType::Bin) =
                    (&stage3, &pkg.package_type)
                {
                    let prog = package_program(&workspace, pkg)?;
                    if let Err(e) = require_main(&prog.text, &pkg.name) {
                        run_program(tools, Path::new(""), &prog, Stage3Tool::Check)?;
                        return Err(e);
                    }
                    let joined = step
                        .output_binary
                        .with_file_name(format!("{}.stage3.sal", step.package_name));
                    if let Some(parent) = joined.parent() {
                        fs::create_dir_all(parent).map_err(CompilerError::IoError)?;
                    }
                    fs::write(&joined, &prog.text).map_err(CompilerError::IoError)?;
                    if !manifest.is_empty() && bins > 1 {
                        std::env::set_var(
                            "SALIVO_CAP_MANIFEST",
                            format!("{}.{}", manifest, pkg.name),
                        );
                    }
                    let outcome = crate::stage3_driver::compile(
                        tools,
                        &joined,
                        &step.output_binary,
                        &std_dir,
                        opt_level,
                        native_cpu,
                        keep_temp,
                        verbose,
                        &prog,
                    );
                    if !keep_temp {
                        let _ = fs::remove_file(&joined);
                    }
                    match outcome? {
                        Stage3Outcome::Built => {
                            let _ = fs::write(&stamp_path, &fingerprint);
                            continue;
                        }
                        Stage3Outcome::Rejected(text) => {
                            return Err(CompilerError::BackendError(text))
                        }
                        Stage3Outcome::Unsupported(reason) => {
                            return Err(CompilerError::BackendError(format!(
                                "Stage 3 cannot compile package {} yet: {}
{}",
                                pkg.name, reason, rust_hint
                            )))
                        }
                    }
                }
                let mut combined = base_prelude.clone();
                let mut loaded_modules = HashSet::from([
                    "salivo.std.prelude".to_string(),
                    "salivo.std.core".to_string(),
                    "std_prelude".to_string(),
                    "std_core".to_string(),
                ]);
                let mut all_headers = Vec::new();

                for dep_name in &pkg.dependencies {
                    if let Some(dep_pkg) = workspace.packages.get(dep_name) {
                        let dep_src = get_package_source(dep_pkg)?;
                        mark_joined_packages(&dep_src, &mut loaded_modules);
                        all_headers.extend(extract_header_imports(&dep_src));
                        combined.push_str(&dep_src);
                    }
                }
                let pkg_src = get_package_source(pkg)?;
                all_headers.extend(extract_header_imports(&pkg_src));

                let mut on_demand_headers_src = String::new();
                resolve_on_demand_headers(
                    &all_headers,
                    &std_dir,
                    Some(p),
                    &mut loaded_modules,
                    &mut on_demand_headers_src,
                )?;

                combined.insert_str(base_prelude.len(), &on_demand_headers_src);
                combined.push_str(&pkg_src);

                let is_bin = pkg.package_type == crate::manifest::PackageType::Bin;
                let out_path = &step.output_binary;
                if verbose {
                    println!("Compiling package {}...", pkg.name);
                }
                let line_offset =
                    base_prelude.lines().count() + on_demand_headers_src.lines().count();
                compile_source(
                    &combined,
                    out_path,
                    keep_temp,
                    verbose,
                    is_bin,
                    opt_level,
                    native_cpu,
                    line_offset,
                )?;
                let _ = fs::write(&stamp_path, &fingerprint);
            }
        }
    } else {
        // Legacy
        let (source, line_offset) = get_legacy_source(file)?;
        let out_path = get_out_path(p);
        compile_source(
            &source,
            &out_path,
            keep_temp,
            verbose,
            true,
            opt_level,
            native_cpu,
            line_offset,
        )?;
    }

    Ok(())
}

/// True when the source declares `func main(` (a program needs one; a library does not)
fn source_has_main(src: &str) -> bool {
    src.lines().any(|l| {
        let t = l.trim_start();
        let t = t.strip_prefix("pub ").unwrap_or(t);
        let t = t.strip_prefix("async ").unwrap_or(t);
        t.starts_with("func main(") || t.starts_with("func main (")
    })
}

/// A program build without `main` is an error (library packages are checked, not built to a binary)
fn require_main(src: &str, what: &str) -> Result<(), CompilerError> {
    if source_has_main(src) {
        return Ok(());
    }
    Err(CompilerError::BackendError(format!(
        "{} has no 'main' function: a program needs 'func main() -> int' (a library has no main: build it as a library package)",
        what
    )))
}

/// Path, size and modification time of a file: changes when the file is replaced (an SDK update).
fn file_identity(path: &Path) -> String {
    let meta = fs::metadata(path).ok();
    format!(
        "{}:{:?}:{:?}",
        path.display(),
        meta.as_ref().map(|m| m.len()),
        meta.and_then(|m| m.modified().ok())
    )
}

/// Fingerprint of everything a package build reads: the `.sal` files and manifests of the package and of
/// the dependencies joined into it, the standard library, the `sf` and Stage 3 executables and the build
/// settings. A package is up to date only when its output exists and its `.stamp` file holds this value.
fn package_build_fingerprint(
    workspace: &crate::project::Workspace,
    pkg: &crate::project::Package,
    std_dir: &Path,
    settings: &str,
) -> String {
    let mut h = salivo_common::sha256::Sha256::new();
    h.update(settings.as_bytes());
    for key in [
        "SALIVO_BACKEND",
        "SALIVO_COMPILER",
        "SALIVO_DEBUG",
        "SALIVO_STRIP",
        "SALIVO_OPTIMIZE",
        "SALIVO_DENY",
        "SALIVO_TARGET_TRIPLE",
        "SALIVO_SYSROOT",
        "SALIVO_REPRODUCIBLE",
    ] {
        h.update(format!("\n{}={}", key, std::env::var(key).unwrap_or_default()).as_bytes());
    }
    if let Ok(exe) = std::env::current_exe() {
        h.update(file_identity(&exe).as_bytes());
    }
    let mut dirs = vec![pkg.path.clone()];
    for dep in &pkg.dependencies {
        if let Some(dep_pkg) = workspace.packages.get(dep) {
            dirs.push(dep_pkg.path.clone());
        }
    }
    dirs.push(std_dir.to_path_buf());
    for dir in dirs {
        let mut files = Vec::new();
        collect_build_inputs(&dir, &mut files);
        files.sort();
        for f in files {
            if let Ok(bytes) = fs::read(&f) {
                h.update(f.to_string_lossy().as_bytes());
                h.update(&(bytes.len() as u64).to_le_bytes());
                h.update(&bytes);
            }
        }
    }
    h.finalize()
}

/// `.sal` files, `salivo.toml` manifests and `salivo.lock` files under `dir`, skipping build output (`target/`) and hidden folders.
fn collect_build_inputs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if name != "target" && !name.starts_with('.') {
                collect_build_inputs(&path, out);
            }
        } else if name.ends_with(".sal") || name == "salivo.toml" || name == "salivo.lock" {
            out.push(path);
        }
    }
}

fn get_base_prelude(std_dir: &Path) -> Result<String, CompilerError> {
    let mut base = String::new();
    let prelude_path = std_dir.join("prelude.sal");
    if prelude_path.exists() {
        base.push_str(&read_std_file_cached(&prelude_path)?);
        base.push_str("\n\n");
    }
    let core_path = std_dir.join("core.sal");
    if core_path.exists() {
        let core_c = read_std_file_cached(&core_path)?;
        if !core_c.contains("module ") {
            base.push_str("module salivo.std.core;\n");
        }
        base.push_str(&core_c);
        base.push_str("\n\n");
    }
    Ok(base)
}

pub fn run(
    file: &str,
    verbose: bool,
    opt_level: salivo_backend::target::SalivoOptLevel,
    native_cpu: bool,
    compiler: CompilerChoice,
    program_args: &[String],
) -> Result<(), CompilerError> {
    let started = std::time::Instant::now();
    let p = Path::new(file);

    let source = if p.is_dir() && p.join("salivo.toml").exists() {
        let workspace = load_workspace(p)?;
        let std_dir = find_std_dir();
        let mut combined = get_base_prelude(&std_dir)?;
        let mut loaded_modules = HashSet::from([
            "salivo.std.prelude".to_string(),
            "salivo.std.core".to_string(),
            "std_prelude".to_string(),
            "std_core".to_string(),
        ]);
        let mut all_headers = Vec::new();
        let mut pkg_sources = String::new();

        for pkg_name in &workspace.build_order {
            if let Some(pkg) = workspace.packages.get(pkg_name) {
                let pkg_src = get_package_source(pkg)?;
                all_headers.extend(extract_header_imports(&pkg_src));
                pkg_sources.push_str(&pkg_src);
            }
        }

        resolve_on_demand_headers(
            &all_headers,
            &std_dir,
            Some(p),
            &mut loaded_modules,
            &mut combined,
        )?;
        combined.push_str(&pkg_sources);
        combined
    } else {
        get_legacy_source(file).map(|(s, _)| s).unwrap_or_default()
    };

    // Binaries from the two compilers are cached apart, and a new Stage 3 binary invalidates its entries
    let cache_source = match compiler {
        CompilerChoice::Stage3 => match Stage3Toolchain::locate() {
            Some(tools) => format!("{}\0stage3:{}", source, tools.fingerprint()),
            None => source.clone(),
        },
        CompilerChoice::Rust => source.clone(),
    };
    // The backend and the capability policy decide what binary (or build failure) a source gives, so
    // they are part of the key; a manifest request must reach the linker, so it skips the cache
    let cache_source = format!(
        "{} backend:{} deny:{} certify:{} sla:{} strip:{} optimize:{}",
        cache_source,
        std::env::var("SALIVO_BACKEND").unwrap_or_default(),
        std::env::var("SALIVO_DENY").unwrap_or_default(),
        std::env::var("SALIVO_CERTIFY").unwrap_or_default(),
        std::env::var("SALIVO_SLA_INSNS").unwrap_or_default(),
        std::env::var("SALIVO_STRIP").unwrap_or_default(),
        std::env::var("SALIVO_OPTIMIZE").unwrap_or_default()
    );
    // a debug build's PDB stays next to the build output, so -g runs are never served from the cache
    let use_cache = ["SALIVO_CAP_MANIFEST", "SALIVO_BUDGET", "SALIVO_DEBUG"]
        .iter()
        .all(|k| std::env::var(k).map(|v| v.is_empty()).unwrap_or(true));

    // 1. Check Executable Cache
    let cache_key = crate::exec_cache::ExecCache::compute_cache_key(&cache_source, p, opt_level);
    if let Some(cached_exe) =
        crate::exec_cache::ExecCache::cached_executable(&cache_key).filter(|_| use_cache)
    {
        if verbose {
            println!(
                "Cache hit! Executing cached binary {}...",
                cached_exe.display()
            );
        }
        let compile = started.elapsed();
        let ran = std::time::Instant::now();
        let status = Command::new(&cached_exe)
            .args(program_args)
            .stdin(std::process::Stdio::inherit())
            .status()
            .map_err(CompilerError::IoError)?;
        report_run_time(compile, true, ran.elapsed(), status.code());
        std::process::exit(status.code().unwrap_or(1));
    }

    // 2. Cache Miss — Build and link binary to output directory
    build(file, false, verbose, opt_level, native_cpu, compiler)?;

    let out_path = if p.is_dir() && p.join("salivo.toml").exists() {
        let workspace = load_workspace(p)?;
        let mut last_bin = None;
        for pkg_name in workspace.build_order {
            if let Some(pkg) = workspace.packages.get(&pkg_name) {
                if pkg.package_type == crate::manifest::PackageType::Bin {
                    last_bin = Some(pkg_name);
                }
            }
        }
        if let Some(name) = last_bin {
            let target_dir = p.join("target").join("debug");
            let bin_name = if cfg!(windows) {
                format!("{}.exe", name)
            } else {
                name
            };
            target_dir.join(bin_name)
        } else {
            return Err(CompilerError::IoError(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "No executable package found in workspace to run",
            )));
        }
    } else {
        get_out_path(p)
    };

    // Store compiled executable in cache for future instant runs
    if use_cache {
        let _ = crate::exec_cache::ExecCache::store_built(&cache_key, &out_path);
    }

    if verbose {
        println!("Executing {}...", out_path.display());
    }

    let compile = started.elapsed();
    let ran = std::time::Instant::now();
    let status = Command::new(&out_path)
        .args(program_args)
        .stdin(std::process::Stdio::inherit())
        .status()
        .map_err(CompilerError::IoError)?;
    report_run_time(compile, false, ran.elapsed(), status.code());

    std::process::exit(status.code().unwrap_or(1));
}

/// After `sf run`, one line on stderr with the compile and run times, when stderr is a terminal
/// (scripts and tests that capture output get exactly the program's own output)
fn report_run_time(
    compile: std::time::Duration,
    cached: bool,
    run: std::time::Duration,
    code: Option<i32>,
) {
    use std::io::IsTerminal;
    if !std::io::stderr().is_terminal() {
        return;
    }
    let fmt = |d: std::time::Duration| {
        if d.as_secs_f64() >= 1.0 {
            format!("{:.2}s", d.as_secs_f64())
        } else {
            format!("{}ms", d.as_millis())
        }
    };
    let compiled = if cached {
        format!("compiled {} (cached)", fmt(compile))
    } else {
        format!("compiled in {}", fmt(compile))
    };
    let exit = match code {
        Some(0) => String::new(),
        Some(c) => format!(", exit code {}", c),
        None => ", terminated".to_string(),
    };
    eprintln!(
        "
[sf] {}, ran in {}{}",
        compiled,
        fmt(run),
        exit
    );
}

const RUST_HINT: &str = "pass --compiler rust to use the Rust pipeline (Salivo developers only)";

/// The Stage 3 compiler and the program `file` names: one source file (joined with the modules of its
/// own package that it imports) or a package (its last binary, with its dependencies)
fn stage3_program(file: &str) -> Result<(Stage3Toolchain, PathBuf, Joined), CompilerError> {
    let tools = Stage3Toolchain::locate().ok_or_else(|| stage3_missing(RUST_HINT))?;
    let p = Path::new(file);
    if p.is_dir() {
        if !p.join("salivo.toml").exists() {
            return Err(CompilerError::BackendError(format!(
                "{} has no salivo.toml: create a package with `spm new`, or {}",
                file, RUST_HINT
            )));
        }
        let workspace = load_workspace(p)?;
        let last_bin = workspace
            .build_order
            .iter()
            .filter_map(|n| workspace.packages.get(n))
            .filter(|k| k.package_type == crate::manifest::PackageType::Bin)
            .last();
        let Some(pkg) = last_bin else {
            return Err(CompilerError::BackendError(format!(
                "{} has no binary package",
                file
            )));
        };
        return Ok((tools, PathBuf::new(), package_program(&workspace, pkg)?));
    }
    let entry = salivo_common::source::read_source(p).map_err(CompilerError::from)?;
    let prog = file_program(p, &entry)?;
    Ok((tools, p.to_path_buf(), prog))
}

/// `sf check`: Stage 3 front end only (SALIVO_CHECK_ONLY): one run on a file, and one per package of a
/// workspace (a binary with its dependencies' files joined in, a library on its own)
pub fn check(file: &str, verbose: bool, compiler: CompilerChoice) -> Result<(), CompilerError> {
    if compiler == CompilerChoice::Rust {
        return check_rust(file, verbose);
    }
    let p = Path::new(file);
    if p.is_dir() && p.join("salivo.toml").exists() {
        let tools = Stage3Toolchain::locate().ok_or_else(|| stage3_missing(RUST_HINT))?;
        let workspace = load_workspace(p)?;
        for pkg_name in &workspace.build_order {
            // a registry dependency that is not installed in packages/ is not a workspace package:
            // it is checked as part of the packages that import it
            let Some(pkg) = workspace.packages.get(pkg_name) else {
                continue;
            };
            run_program(
                &tools,
                Path::new(""),
                &package_program(&workspace, pkg)?,
                Stage3Tool::Check,
            )?;
        }
    } else {
        let (tools, path, prog) = stage3_program(file)?;
        run_program(&tools, &path, &prog, Stage3Tool::Check)?;
    }
    if verbose {
        println!("Check Successful.");
    }
    Ok(())
}

/// `sf tokens|ast|hir|ssa|ir` with Stage 3 (SALIVO_DUMP): prints the form Stage 3 builds for the program
fn dump(file: &str, form: &str) -> Result<(), CompilerError> {
    let (tools, path, prog) = stage3_program(file)?;
    print!(
        "{}",
        run_program(&tools, &path, &prog, Stage3Tool::Dump(form))?
    );
    Ok(())
}

fn check_rust(file: &str, verbose: bool) -> Result<(), CompilerError> {
    let p = Path::new(file);
    if p.is_dir() && p.join("salivo.toml").exists() {
        let workspace = load_workspace(p)?;
        let std_dir = find_std_dir();
        let base_prelude = get_base_prelude(&std_dir)?;

        for pkg_name in workspace.build_order {
            // a registry dependency that is not installed in packages/ is not a workspace package:
            // it is checked as part of the packages that import it (like the build loops)
            let Some(pkg) = workspace.packages.get(&pkg_name) else {
                continue;
            };
            let mut combined = base_prelude.clone();
            let mut loaded_modules = HashSet::from([
                "salivo.std.prelude".to_string(),
                "salivo.std.core".to_string(),
                "std_prelude".to_string(),
                "std_core".to_string(),
            ]);
            let mut all_headers = Vec::new();

            for dep_name in &pkg.dependencies {
                if let Some(dep_pkg) = workspace.packages.get(dep_name) {
                    let dep_src = get_package_source(dep_pkg)?;
                    mark_joined_packages(&dep_src, &mut loaded_modules);
                    all_headers.extend(extract_header_imports(&dep_src));
                    combined.push_str(&dep_src);
                }
            }
            let pkg_src = get_package_source(pkg)?;
            all_headers.extend(extract_header_imports(&pkg_src));

            let mut on_demand_headers_src = String::new();
            resolve_on_demand_headers(
                &all_headers,
                &std_dir,
                Some(p),
                &mut loaded_modules,
                &mut on_demand_headers_src,
            )?;

            combined.insert_str(base_prelude.len(), &on_demand_headers_src);
            combined.push_str(&pkg_src);

            let line_offset = base_prelude.lines().count() + on_demand_headers_src.lines().count();
            let mut pipeline = CompilationPipeline::new(&combined, verbose);
            pipeline.line_offset = line_offset;
            let ast = pipeline.run_frontend()?;
            let _ = pipeline.run_semantic(&ast)?;
        }
    } else {
        let (source, line_offset) = get_legacy_source(file)?;
        let mut pipeline = CompilationPipeline::new(&source, verbose);
        pipeline.line_offset = line_offset;
        let ast = pipeline.run_frontend()?;
        let _ = pipeline.run_semantic(&ast)?;
    }

    if verbose {
        println!("Check Successful.");
    }
    Ok(())
}

// Stubs for the rest (can be improved later, but they're mostly for debugging so legacy mode is fine)
pub fn tokens(file: &str, _verbose: bool, compiler: CompilerChoice) -> Result<(), CompilerError> {
    if compiler == CompilerChoice::Stage3 {
        return dump(file, "tokens");
    }
    let (source, line_offset) = get_legacy_source(file)?;
    let lexer = salivo_frontend::lexer::Lexer::new(&source);
    match lexer.lex() {
        Ok(tokens) => {
            for t in tokens {
                println!("{:?}", t);
            }
            Ok(())
        }
        Err(e) => Err(CompilerError::LexError(vec![
            crate::diagnostics::format_lex_error(&source, &e, line_offset),
        ])),
    }
}
pub fn ast(file: &str, verbose: bool, compiler: CompilerChoice) -> Result<(), CompilerError> {
    if compiler == CompilerChoice::Stage3 {
        return dump(file, "ast");
    }
    let (source, line_offset) = get_legacy_source(file)?;
    let mut pipeline = CompilationPipeline::new(&source, verbose);
    pipeline.line_offset = line_offset;
    let ast = pipeline.run_frontend()?;
    println!("{:#?}", ast);
    Ok(())
}
pub fn hir(file: &str, verbose: bool, compiler: CompilerChoice) -> Result<(), CompilerError> {
    if compiler == CompilerChoice::Stage3 {
        return dump(file, "hir");
    }
    let (source, line_offset) = get_legacy_source(file)?;
    let mut pipeline = CompilationPipeline::new(&source, verbose);
    pipeline.line_offset = line_offset;
    let ast = pipeline.run_frontend()?;
    let sm = pipeline.run_semantic(&ast)?;
    println!("{:#?}", pipeline.run_hir(&ast, &sm)?);
    Ok(())
}
pub fn mir(file: &str, verbose: bool, compiler: CompilerChoice) -> Result<(), CompilerError> {
    if compiler == CompilerChoice::Stage3 {
        return Err(CompilerError::BackendError(
            "Stage 3 has no MIR dump: use `sf ssa`, or pass --compiler rust for the Rust pipeline's MIR"
                .to_string(),
        ));
    }
    let (source, line_offset) = get_legacy_source(file)?;
    let mut pipeline = CompilationPipeline::new(&source, verbose);
    pipeline.line_offset = line_offset;
    let ast = pipeline.run_frontend()?;
    let sm = pipeline.run_semantic(&ast)?;
    let hir = pipeline.run_hir(&ast, &sm)?;
    println!("{:#?}", pipeline.run_mir(&hir)?);
    Ok(())
}
pub fn ssa(file: &str, verbose: bool, compiler: CompilerChoice) -> Result<(), CompilerError> {
    if compiler == CompilerChoice::Stage3 {
        return dump(file, "ssa");
    }
    let (source, line_offset) = get_legacy_source(file)?;
    let mut pipeline = CompilationPipeline::new(&source, verbose);
    pipeline.line_offset = line_offset;
    let ast = pipeline.run_frontend()?;
    let sm = pipeline.run_semantic(&ast)?;
    let hir = pipeline.run_hir(&ast, &sm)?;
    let mir = pipeline.run_mir(&hir)?;
    println!("{:#?}", pipeline.run_ssa_and_optimize(&mir)?);
    Ok(())
}
pub fn ir(file: &str, verbose: bool, compiler: CompilerChoice) -> Result<(), CompilerError> {
    if compiler == CompilerChoice::Stage3 {
        return dump(file, "ir");
    }
    let (source, line_offset) = get_legacy_source(file)?;
    let mut pipeline = CompilationPipeline::new(&source, verbose);
    pipeline.line_offset = line_offset;
    let ast = pipeline.run_frontend()?;
    let sm = pipeline.run_semantic(&ast)?;
    let hir = pipeline.run_hir(&ast, &sm)?;
    let mir = pipeline.run_mir(&hir)?;
    let opt_ssa = pipeline.run_ssa_and_optimize(&mir)?;
    let ctx = Context::create();
    pipeline
        .generate_llvm(&ctx, &opt_ssa, &sm, "main")?
        .print_to_stderr();
    Ok(())
}

/// The browser-only API a source file uses (salivo.std.browser, salivo.std.ui or an `rtbr*`
/// intrinsic), if any
fn browser_api_use(src: &str) -> Option<&'static str> {
    if src.contains("><salivo.std.browser") {
        Some("salivo.std.browser")
    } else if src.contains("><salivo.std.ui") {
        Some("salivo.std.ui")
    } else if src
        .match_indices("rtbr")
        .any(|(i, _)| i == 0 || !src.as_bytes()[i - 1].is_ascii_alphanumeric())
    {
        Some("a browser intrinsic (rtbr*)")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("salivo_cmd_{}_{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn touch(path: &Path, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    #[test]
    fn discover_skips_scaffold_folders_only_at_the_package_root() {
        let root = scratch("discover");
        for keep in [
            "src/build/gen.sal",
            "src/main.sal",
            "src/net/http.sal",
            "src/tests/deep.sal",
        ] {
            touch(&root.join(keep), "");
        }
        for skip in [
            "tests/a_test.sal",
            "examples/ex.sal",
            "bench/b.sal",
            "benches/b.sal",
            "build/gen.sal",
            "src/target/t.sal",
            "target/t.sal",
            "packages/p.sal",
            ".hidden/h.sal",
        ] {
            touch(&root.join(skip), "");
        }
        let found: Vec<String> = discover_project_files(&root)
            .unwrap()
            .iter()
            .map(|p| {
                p.strip_prefix(&root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(
            found,
            [
                "src/build/gen.sal",
                "src/main.sal",
                "src/net/http.sal",
                "src/tests/deep.sal"
            ]
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn a_package_test_imports_its_own_modules() {
        let root = scratch("ownmods");
        touch(
            &root.join("salivo.toml"),
            "[package]\nname = \"demo\"\n[dependencies]\nsyn = { path = \"syn\" }\n",
        );
        // a path dependency that depends back on another one: both are found, once
        touch(
            &root.join("syn/salivo.toml"),
            "[package]\nname = \"syn\"\n[dependencies]\nbase = { path = \"../base\" }\n",
        );
        touch(
            &root.join("syn/src/lint.sal"),
            "module syn.lint;\n><base.x::{x};\n",
        );
        touch(
            &root.join("base/salivo.toml"),
            "[package]\nname = \"base\"\n[dependencies]\nsyn = { path = \"../syn\" }\n",
        );
        touch(&root.join("base/src/x.sal"), "module base.x;\n");
        touch(&root.join("src/main.sal"), "module demo;\n");
        touch(
            &root.join("src/util.sal"),
            "module demo.util;\n><demo.deep.leaf::{leaf};\n",
        );
        touch(&root.join("src/deep/leaf.sal"), "module demo.deep.leaf;\n");
        let test = root.join("tests/u_test.sal");
        touch(&test, "");
        let headers = |names: &[&str]| names.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mods = own_package_modules(
            &test,
            &headers(&["demo.util", "demo", "demo.main", "demo.gone", "other.util"]),
            false,
        )
        .unwrap();
        // dependencies first; `demo` and `demo.main` (src/main.sal) and other packages are not imported
        assert_eq!(mods.len(), 2);
        assert!(mods[0].text().starts_with("module demo.deep.leaf;"));
        assert!(mods[1].text().starts_with("module demo.util;"));
        let mods = own_package_modules(&test, &headers(&["syn.lint", "syn"]), false).unwrap();
        assert_eq!(mods.len(), 2);
        assert!(mods[0].text().starts_with("module base.x;"));
        assert!(mods[1].text().starts_with("module syn.lint;"));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn diagnostics_of_a_joined_file_name_the_users_files_and_lines() {
        let root = scratch("joined_lines");
        touch(&root.join("salivo.toml"), "[package]\nname = \"demo\"\n");
        touch(&root.join("src/main.sal"), "module demo;\n");
        // a BOM, CRLF lines and no `module` line: sf adds `module demo.util;`
        touch(
            &root.join("src/util.sal"),
            "\u{FEFF}func f() -> int {\r\n    return 1;\r\n}\r\n",
        );
        let test = root.join("tests/t_test.sal");
        touch(
            &test,
            "><demo.util::{f};\nfunc main() -> int {\n    return f();\n}\n",
        );
        let src = fs::read_to_string(&test).unwrap();
        let prog = file_program(&test, &src).unwrap();
        assert!(prog.is_joined());
        // the BOM is gone, the added `module demo.util;` is joined line 1, util's own lines follow
        assert!(prog.text.starts_with("module demo.util;\nfunc f()"));
        let at = |line: usize| {
            prog.rewrite(&format!(
                "[Stage 3 Semantic Error] SEM003: x (line {}, column 5)",
                line
            ))
        };
        assert!(at(1).ends_with("src/util.sal:1:5)"), "{}", at(1));
        assert!(at(3).ends_with("src/util.sal:2:5)"), "{}", at(3));
        // util: 1 added + 3 own lines + 2 separator lines, then `module main;` and the test file
        assert!(at(7).ends_with("t_test.sal:1:5)"), "{}", at(7));
        assert!(at(9).ends_with("t_test.sal:2:5)"), "{}", at(9));
        let _ = fs::remove_dir_all(&root);
    }
}
