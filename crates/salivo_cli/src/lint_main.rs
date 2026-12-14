#![allow(
// SPDX-License-Identifier: FSL-1.1-ALv2
    dead_code,
    unused_variables,
    unused_assignments,
    clippy::enum_variant_names,
    clippy::io_other_error,
    clippy::if_same_then_else,
    clippy::unnecessary_map_or,
    clippy::needless_borrows_for_generic_args,
    clippy::manual_strip
)]

use clap::Parser;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

mod diagnostics;
mod linter;
mod pipeline;

#[derive(Parser, Debug)]
#[command(name = "salivolint")]
#[command(version = "1.0")]
#[command(about = "Salivo Official Static Analysis & Linter", long_about = None)]
struct LintCli {
    /// Files or directories to lint
    #[arg(default_value = ".")]
    paths: Vec<String>,

    /// Treat warnings as errors (exit with non-zero code on any warning)
    #[arg(long, aliases = ["deny", "warnings-as-errors"])]
    deny: bool,

    /// Output diagnostics in JSON format
    #[arg(long)]
    json: bool,

    /// Read source code from stdin
    #[arg(long)]
    stdin: bool,

    /// Path to custom salivolint.toml configuration
    #[arg(long)]
    config: Option<String>,
}

fn main() {
    let cli = LintCli::parse();

    let config = if let Some(cfg_path) = &cli.config {
        linter::LinterConfig::load_from_file(Path::new(cfg_path))
    } else {
        let cwd_config = Path::new("salivolint.toml");
        if cwd_config.exists() {
            linter::LinterConfig::load_from_file(cwd_config)
        } else {
            linter::LinterConfig::default()
        }
    };

    if cli.stdin {
        let mut source = String::new();
        io::stdin()
            .read_to_string(&mut source)
            .expect("Failed to read from stdin");
        let diagnostics = lint_source(
            "<stdin>",
            salivo_common::source::strip_bom(&source),
            &config,
        );
        output_diagnostics("<stdin>", &diagnostics, cli.json, cli.deny);
        return;
    }

    let mut total_errors = 0;
    let mut total_warnings = 0;
    let mut all_diagnostics = Vec::new();

    for path_str in &cli.paths {
        let path = Path::new(path_str);
        if path.is_file() {
            lint_file(path, &config, &mut all_diagnostics);
        } else if path.is_dir() {
            let files = collect_sal_files(path);
            for f in &files {
                lint_file(f, &config, &mut all_diagnostics);
            }
        } else {
            eprintln!("salivolint: path not found: {}", path_str);
        }
    }

    for diag in &all_diagnostics {
        match diag.severity {
            linter::LintSeverity::Deny => total_errors += 1,
            linter::LintSeverity::Warn => total_warnings += 1,
            linter::LintSeverity::Allow => {}
        }
    }

    if cli.json {
        let json_output = serde_json::to_string_pretty(&all_diagnostics).unwrap_or_default();
        println!("{}", json_output);
    } else {
        for diag in &all_diagnostics {
            let sev_str = match diag.severity {
                linter::LintSeverity::Deny => "error",
                linter::LintSeverity::Warn => "warning",
                linter::LintSeverity::Allow => "allow",
            };
            println!(
                "{}:{}:{}: {} [{}]: {}",
                diag.file, diag.line, diag.column, sev_str, diag.rule_id, diag.message
            );
            if let Some(fix) = &diag.suggested_fix {
                println!("  --> Fix suggestion: {}", fix);
            }
        }
        println!(
            "\nsalivolint summary: {} warning(s), {} error(s)",
            total_warnings, total_errors
        );
    }

    if total_errors > 0 || (cli.deny && total_warnings > 0) {
        std::process::exit(1);
    }
}

fn lint_file(
    path: &Path,
    config: &linter::LinterConfig,
    out_diags: &mut Vec<linter::LintDiagnostic>,
) {
    let source = match salivo_common::source::read_source(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("salivolint: cannot read {}: {}", path.display(), e);
            return;
        }
    };

    let diags = lint_source(&path.to_string_lossy(), &source, config);
    out_diags.extend(diags);
}

fn lint_source(
    file_name: &str,
    source: &str,
    config: &linter::LinterConfig,
) -> Vec<linter::LintDiagnostic> {
    let pipe = pipeline::CompilationPipeline::new(source, false);
    let program = match pipe.run_frontend() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("salivolint: parse error in {}: {:?}", file_name, e);
            return Vec::new();
        }
    };

    let model = match pipe.run_semantic(&program) {
        Ok(m) => m,
        Err(_) => salivo_semantic::analyzer::SemanticModel::new(),
    };

    let mut engine = linter::LinterEngine::new(config.clone(), source, file_name);
    engine.lint(&program, &model);
    engine.diagnostics
}

fn output_diagnostics(
    file_name: &str,
    diagnostics: &[linter::LintDiagnostic],
    json: bool,
    deny: bool,
) {
    let mut warnings = 0;
    let mut errors = 0;

    for diag in diagnostics {
        match diag.severity {
            linter::LintSeverity::Deny => errors += 1,
            linter::LintSeverity::Warn => warnings += 1,
            linter::LintSeverity::Allow => {}
        }
    }

    if json {
        println!(
            "{}",
            serde_json::to_string_pretty(diagnostics).unwrap_or_default()
        );
    } else {
        for diag in diagnostics {
            let sev_str = match diag.severity {
                linter::LintSeverity::Deny => "error",
                linter::LintSeverity::Warn => "warning",
                linter::LintSeverity::Allow => "allow",
            };
            println!(
                "{}:{}:{}: {} [{}]: {}",
                diag.file, diag.line, diag.column, sev_str, diag.rule_id, diag.message
            );
            if let Some(fix) = &diag.suggested_fix {
                println!("  --> Fix suggestion: {}", fix);
            }
        }
        println!(
            "\nsalivolint [{}]: {} warning(s), {} error(s)",
            file_name, warnings, errors
        );
    }

    if errors > 0 || (deny && warnings > 0) {
        std::process::exit(1);
    }
}

fn collect_sal_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().is_some_and(|e| e == "sal") {
                files.push(path);
            } else if path.is_dir() {
                files.extend(collect_sal_files(&path));
            }
        }
    }
    files.sort();
    files
}
