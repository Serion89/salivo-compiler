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
use std::path::{Path, PathBuf};
use std::process::Command;

mod diagnostics;
mod doc_generator;
mod pipeline;

#[derive(Parser, Debug)]
#[command(name = "salivodoc")]
#[command(version = "1.0")]
#[command(about = "Salivo Official Documentation Generator", long_about = None)]
struct DocCli {
    /// Files or directories to document
    #[arg(default_value = ".")]
    paths: Vec<String>,

    /// Output directory for generated documentation
    #[arg(short = 'o', long = "output", default_value = "target/doc")]
    output: String,

    /// Generate HTML documentation
    #[arg(long)]
    html: bool,

    /// Generate Markdown documentation
    #[arg(long, aliases = ["md"])]
    markdown: bool,

    /// Generate JSON schema documentation
    #[arg(long)]
    json: bool,

    /// Open generated documentation in web browser
    #[arg(long)]
    open: bool,

    /// Path to custom salivodoc.toml configuration
    #[arg(long)]
    config: Option<String>,
}

fn main() {
    let cli = DocCli::parse();

    let mut config = if let Some(cfg_path) = &cli.config {
        doc_generator::DocConfig::load_from_file(Path::new(cfg_path))
    } else {
        let cwd_config = Path::new("salivodoc.toml");
        if cwd_config.exists() {
            doc_generator::DocConfig::load_from_file(cwd_config)
        } else {
            doc_generator::DocConfig::default()
        }
    };

    config.output_dir = cli.output.clone();
    if cli.html {
        config.format = "html".to_string();
    }
    if cli.markdown {
        config.format = "markdown".to_string();
    }
    if cli.json {
        config.format = "json".to_string();
    }

    let out_dir = PathBuf::from(&config.output_dir);
    let generator = doc_generator::DocGenerator::new(config);

    for path_str in &cli.paths {
        let path = Path::new(path_str);
        if path.is_file() {
            document_file(path, &generator, &out_dir);
        } else if path.is_dir() {
            let files = collect_sal_files(path);
            for f in &files {
                document_file(f, &generator, &out_dir);
            }
        } else {
            eprintln!("salivodoc: path not found: {}", path_str);
        }
    }

    println!(
        "salivodoc: generated documentation in {}",
        out_dir.display()
    );

    if cli.open {
        let index_path = out_dir.join("index.html");
        if index_path.exists() {
            println!("Opening {} in default web browser...", index_path.display());
            open_in_browser(&index_path);
        }
    }
}

fn document_file(path: &Path, generator: &doc_generator::DocGenerator, out_dir: &Path) {
    let source = match salivo_common::source::read_source(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("salivodoc: cannot read {}: {}", path.display(), e);
            return;
        }
    };

    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let pipe = pipeline::CompilationPipeline::new(&source, false);
    let program = match pipe.run_frontend() {
        Ok(p) => p,
        Err(_e) => {
            eprintln!(
                "salivodoc: warning: skipping {} due to syntax issues",
                path.display()
            );
            return;
        }
    };

    let model = match pipe.run_semantic(&program) {
        Ok(m) => m,
        Err(e) => {
            eprintln!(
                "salivodoc: error during semantic analysis of {}: {}",
                path.display(),
                e
            );
            return;
        }
    };

    match generator.generate_from_program(&stem, &program, &source, &model) {
        Ok(pkg) => {
            if let Err(e) = generator.render(&pkg, out_dir) {
                eprintln!("salivodoc: error rendering documentation: {}", e);
            }
        }
        Err(e) => eprintln!("salivodoc: error extracting documentation: {}", e),
    }
}

fn open_in_browser(path: &Path) {
    #[cfg(target_os = "windows")]
    let _ = Command::new("cmd")
        .args(["/C", "start", "", path.to_str().unwrap()])
        .spawn();

    #[cfg(target_os = "macos")]
    let _ = Command::new("open").arg(path).spawn();

    #[cfg(target_os = "linux")]
    let _ = Command::new("xdg-open").arg(path).spawn();
}

fn collect_sal_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name == "target"
                || name == ".git"
                || name == "scratch"
                || name == ".gemini"
                || name == "crates"
            {
                continue;
            }
            if name.starts_with("scratch")
                || name.starts_with("dump")
                || name.starts_with("combined")
                || name.starts_with("fmt_")
                || name.starts_with("test_")
            {
                // If it's a root file like test_explicit_generics.sal, skip unless in tests/ directory
                if dir == Path::new(".") && path.is_file() {
                    continue;
                }
            }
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
