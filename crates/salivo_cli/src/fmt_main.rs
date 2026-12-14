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

mod formatter;

#[derive(Parser, Debug)]
#[command(name = "salivofmt")]
#[command(version = "1.0")]
#[command(about = "Salivo Source Code Formatter", long_about = None)]
struct FmtCli {
    /// Files or directories to format
    #[arg(default_value = ".")]
    paths: Vec<String>,

    /// Check if files are already formatted (exit code 1 if not)
    #[arg(long)]
    check: bool,

    /// Show diff of formatting changes
    #[arg(long)]
    diff: bool,

    /// Format files in-place
    #[arg(long, short)]
    write: bool,

    /// Read from stdin and write to stdout
    #[arg(long)]
    stdin: bool,

    /// Path to salivofmt.toml configuration file
    #[arg(long)]
    config: Option<String>,
}

fn main() {
    let cli = FmtCli::parse();

    let config = if let Some(cfg_path) = &cli.config {
        formatter::FormatterConfig::load_from_file(Path::new(cfg_path))
    } else {
        // Check current directory for salivofmt.toml
        let cwd_config = Path::new("salivofmt.toml");
        if cwd_config.exists() {
            formatter::FormatterConfig::load_from_file(cwd_config)
        } else {
            formatter::FormatterConfig::default()
        }
    };

    if cli.stdin {
        let mut source = String::new();
        io::stdin()
            .read_to_string(&mut source)
            .expect("Failed to read from stdin");
        match formatter::Formatter::format_source(salivo_common::source::strip_bom(&source), config)
        {
            Ok(formatted) => print!("{}", formatted),
            Err(e) => {
                eprintln!("salivofmt error: {}", e);
                std::process::exit(1);
            }
        }
        return;
    }

    let mut all_formatted = true;
    let mut file_count = 0;

    for path_str in &cli.paths {
        let path = Path::new(path_str);
        if path.is_file() {
            let ok = process_file(path, &config, cli.check, cli.diff, cli.write);
            if !ok {
                all_formatted = false;
            }
            file_count += 1;
        } else if path.is_dir() {
            let files = collect_sal_files(path);
            for f in &files {
                let ok = process_file(f, &config, cli.check, cli.diff, cli.write);
                if !ok {
                    all_formatted = false;
                }
                file_count += 1;
            }
        } else {
            eprintln!("salivofmt: path not found: {}", path_str);
            all_formatted = false;
        }
    }

    if cli.check {
        if all_formatted {
            println!("salivofmt: {} file(s) already formatted", file_count);
        } else {
            eprintln!("salivofmt: formatting differences found");
            std::process::exit(1);
        }
    } else if cli.write {
        println!("salivofmt: formatted {} file(s)", file_count);
    } else {
        // stdout mode — already printed
    }
}

fn process_file(
    path: &Path,
    config: &formatter::FormatterConfig,
    check: bool,
    diff: bool,
    write: bool,
) -> bool {
    let source = match salivo_common::source::read_source(path) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("salivofmt: cannot read {}: {}", path.display(), e);
            return false;
        }
    };

    let formatted = match formatter::Formatter::format_source(&source, config.clone()) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("salivofmt: error formatting {}: {}", path.display(), e);
            return false;
        }
    };

    if check {
        return source == formatted;
    }

    if diff && source != formatted {
        println!("--- {}", path.display());
        println!("+++ {} (formatted)", path.display());
        // Simple diff: show that they differ
        let orig_lines: Vec<&str> = source.lines().collect();
        let fmt_lines: Vec<&str> = formatted.lines().collect();
        let max = orig_lines.len().max(fmt_lines.len());
        for i in 0..max {
            let orig = orig_lines.get(i).unwrap_or(&"");
            let fmt = fmt_lines.get(i).unwrap_or(&"");
            if orig != fmt {
                println!("-{}", orig);
                println!("+{}", fmt);
            }
        }
    }

    if write {
        if source != formatted {
            if let Err(e) = fs::write(path, &formatted) {
                eprintln!("salivofmt: cannot write {}: {}", path.display(), e);
                return false;
            }
        }
    } else if !check && !diff {
        // stdout mode
        print!("{}", formatted);
    }

    true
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
