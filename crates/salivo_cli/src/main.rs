#![allow(
// SPDX-License-Identifier: FSL-1.1-ALv2
    clippy::enum_variant_names,
    clippy::too_many_arguments,
    clippy::manual_strip,
    clippy::io_other_error,
    clippy::if_same_then_else,
    clippy::unnecessary_map_or,
    clippy::needless_borrows_for_generic_args,
    clippy::new_without_default,
    dead_code,
    unused_variables,
    unused_assignments
)]

use clap::{Parser, Subcommand};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod api_stability;
pub mod archive;
pub mod bootstrap;
pub mod build_plan;
pub mod cache;
mod commands;
pub mod deprecation;
mod diagnostics;
pub mod distribution;
pub mod doc_generator;
pub mod exec_cache;
pub mod federation;
pub mod formatter;
pub mod incremental;
pub mod key_manager;
pub mod linter;
pub mod lockfile;
pub mod lsp;
pub mod manifest;
mod memlimit;
pub mod pipeline;
pub mod project;
pub mod registry;
pub mod registry_http_client;
pub mod registry_server;
pub mod resolver;
pub mod semver;
pub mod spm_commands;
pub mod spm_templates;
mod stage3_driver;
pub mod supply_chain;

pub const SALIVO_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Parser, Debug)]
#[command(name = "salivo")]
#[command(version = env!("CARGO_PKG_VERSION"))]
#[command(about = "Salivo Compiler Driver", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Build a Salivo source file into a native executable
    Build {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        keep_temp: bool,
        #[arg(long)]
        verbose: bool,
        #[arg(short = 'O', long = "opt-level", default_value = "default")]
        opt_level: String,
        /// Code for this machine's CPU (default). `--native=false` builds a portable binary: Kiln's
        /// vectorized loops then pick SSE2, AVX2 or AVX-512 at run time.
        #[arg(long, default_value_t = true, num_args = 0..=1, require_equals = true, default_missing_value = "true", action = clap::ArgAction::Set)]
        native: bool,
        /// Code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
        /// Native backend: llvm (default) or kiln (Kiln's own codegen and linker: Windows x64, Linux x86-64 and arm64, macOS arm64). Also SALIVO_BACKEND.
        #[arg(long)]
        backend: Option<String>,
        /// Fail the build if reachable code can use these capabilities (comma-separated: net, process,
        /// thread, fs, env, registry, service, dynload, gpu, ui, time). Implies --backend kiln.
        #[arg(long)]
        deny: Option<String>,
        /// Write the program's capability manifest to this file. Implies --backend kiln.
        #[arg(long)]
        caps: Option<String>,
        /// Write the Ledger certificate (proven stack and heap budgets, machine-code safety check) to
        /// this file and embed it in the binary. Implies --backend kiln.
        #[arg(long)]
        budget: Option<String>,
        /// Check Kiln's machine code (frames, jumps, stack bound) and embed the certificate. Implies --backend kiln.
        #[arg(long)]
        certify: bool,
        /// Fail the build unless Kiln proves main runs at most N instructions (instructions in C code are
        /// not counted). Implies --certify. Also SALIVO_SLA_INSNS.
        #[arg(long)]
        sla: Option<u64>,
        /// Debug information: source lines for debuggers and panic backtraces (DWARF on Linux, a PDB
        /// next to the executable on Windows). Also SALIVO_DEBUG=1.
        #[arg(short = 'g', long = "debug")]
        debug: bool,
        /// Leave the symbol table and debug information out of the executable. Also SALIVO_STRIP=1.
        #[arg(long)]
        strip: bool,
        /// Kiln's objective: speed (default) or cost (smaller code: less inlining, no loop copies or
        /// vectorized loops). Also SALIVO_OPTIMIZE.
        #[arg(long)]
        optimize: Option<String>,
        /// Target: native (default) or wasm32 (WebAssembly module, Stage 3 compiler only)
        #[arg(long)]
        target: Option<String>,
    },
    /// Build and immediately run the resulting executable
    Run {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        verbose: bool,
        #[arg(short = 'O', long = "opt-level", default_value = "default")]
        opt_level: String,
        /// Code for this machine's CPU (default). `--native=false` builds a portable binary: Kiln's
        /// vectorized loops then pick SSE2, AVX2 or AVX-512 at run time.
        #[arg(long, default_value_t = true, num_args = 0..=1, require_equals = true, default_missing_value = "true", action = clap::ArgAction::Set)]
        native: bool,
        /// Code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
        /// Native backend: llvm (default) or kiln (Kiln's own codegen and linker: Windows x64, Linux x86-64 and arm64, macOS arm64). Also SALIVO_BACKEND.
        #[arg(long)]
        backend: Option<String>,
        /// Fail the build if reachable code can use these capabilities (comma-separated: net, process,
        /// thread, fs, env, registry, service, dynload, gpu, ui, time). Implies --backend kiln.
        #[arg(long)]
        deny: Option<String>,
        /// Write the program's capability manifest to this file. Implies --backend kiln.
        #[arg(long)]
        caps: Option<String>,
        /// Write the Ledger certificate (proven stack and heap budgets, machine-code safety check) to
        /// this file and embed it in the binary. Implies --backend kiln.
        #[arg(long)]
        budget: Option<String>,
        /// Check Kiln's machine code (frames, jumps, stack bound) and embed the certificate. Implies --backend kiln.
        #[arg(long)]
        certify: bool,
        /// Fail the build unless Kiln proves main runs at most N instructions (instructions in C code are
        /// not counted). Implies --certify. Also SALIVO_SLA_INSNS.
        #[arg(long)]
        sla: Option<u64>,
        /// Debug information: source lines for debuggers and panic backtraces (DWARF on Linux, a PDB
        /// next to the executable on Windows). Also SALIVO_DEBUG=1.
        #[arg(short = 'g', long = "debug")]
        debug: bool,
        /// Leave the symbol table and debug information out of the executable. Also SALIVO_STRIP=1.
        #[arg(long)]
        strip: bool,
        /// Kiln's objective: speed (default) or cost (smaller code: less inlining, no loop copies or
        /// vectorized loops). Also SALIVO_OPTIMIZE.
        #[arg(long)]
        optimize: Option<String>,
        /// Arguments for the program, after `--` (sf run app.sal -- --name Ada)
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Check syntax and semantics without codegen
    Check {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        verbose: bool,
        /// Front end and code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
    },
    /// Print lexer tokens
    Tokens {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        verbose: bool,
        /// Front end and code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
    },
    /// Print AST
    Ast {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        verbose: bool,
        /// Front end and code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
    },
    /// Print HIR
    Hir {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        verbose: bool,
        /// Front end and code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
    },
    /// Print MIR
    Mir {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        verbose: bool,
        /// Front end and code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
    },
    /// Print SSA
    Ssa {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        verbose: bool,
        /// Front end and code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
    },
    /// Print LLVM IR
    Ir {
        #[arg(default_value = ".")]
        file: String,
        #[arg(long)]
        verbose: bool,
        /// Front end and code generator: stage3 (default, the self-hosted compiler) or rust. Also SALIVO_COMPILER.
        #[arg(long)]
        compiler: Option<String>,
    },
    /// Print compiler version
    Version,
    /// Stage-3 self-hosting compiler bootstrap and freeze verification
    Bootstrap {
        /// Perform clean bootstrap removing previous bootstrap caches/artifacts
        #[arg(long)]
        clean: bool,
        /// Verify existing bootstrap chain without rebuilding
        #[arg(long)]
        verify: bool,
        /// Compare Bootstrap 1 and Bootstrap 2 compiler artifacts
        #[arg(long)]
        compare: bool,
        /// Enforce Stage-3 freeze gates, fail-closed on any discrepancy
        #[arg(long)]
        freeze: bool,
        /// Output freeze verification report in JSON format
        #[arg(long)]
        json: bool,
        /// Custom output directory for bootstrap artifacts (default: target/bootstrap)
        #[arg(long)]
        out_dir: Option<String>,
        /// Compiler that builds C1: `rust` (the Rust pipeline) or a Stage 3 compiler path
        /// (default: the installed Stage 3 compiler, else the Rust pipeline)
        #[arg(long)]
        seed: Option<String>,
    },
    /// Build cross-platform distribution package
    Dist {
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        out_dir: Option<String>,
        #[arg(long)]
        allow_debug: bool,
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        key_file: Option<String>,
        #[arg(long, aliases = ["official"])]
        require_official_key: bool,
    },
    /// Production release engineering commands (build, promote, rollback, verify, list, status)
    Release {
        #[command(subcommand)]
        cmd: ReleaseSubcommand,
    },
}

#[derive(Subcommand, Debug)]
pub enum ReleaseSubcommand {
    /// Build and publish a signed production release with provenance
    Build {
        #[arg(long, default_value = "stable")]
        channel: String,
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        out_dir: Option<String>,
        #[arg(long)]
        commit: Option<String>,
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        key_file: Option<String>,
        #[arg(long, aliases = ["official"])]
        require_official_key: bool,
        #[arg(long)]
        lts_series: Option<String>,
        #[arg(long)]
        ledger_dir: Option<String>,
        #[arg(long)]
        allow_debug: bool,
    },
    /// Promote an already validated release across channels (e.g. beta -> stable)
    Promote {
        #[arg(long)]
        release_id: String,
        #[arg(long)]
        to_channel: String,
        #[arg(long)]
        lts_series: Option<String>,
        #[arg(long)]
        ledger_dir: Option<String>,
        #[arg(long)]
        key: Option<String>,
    },
    /// Rollback the active release for a channel to previous valid release
    Rollback {
        #[arg(long)]
        channel: String,
        #[arg(long)]
        target: Option<String>,
        #[arg(long)]
        reason: String,
        #[arg(long)]
        ledger_dir: Option<String>,
        #[arg(long)]
        key: Option<String>,
    },
    /// Verify cryptographic provenance and supply chain integrity of a release
    Verify {
        path: String,
        #[arg(long)]
        key: Option<String>,
    },
    /// List all published releases in the release ledger
    List {
        #[arg(long)]
        channel: Option<String>,
        #[arg(long)]
        ledger_dir: Option<String>,
    },
    /// Inspect active release channel status
    Status {
        #[arg(long)]
        ledger_dir: Option<String>,
    },
}

fn parse_opt_level(s: &str) -> salivo_backend::target::SalivoOptLevel {
    match s.to_lowercase().as_str() {
        "0" | "debug" | "none" => salivo_backend::target::SalivoOptLevel::Debug,
        "1" | "less" => salivo_backend::target::SalivoOptLevel::Less,
        "2" | "default" => salivo_backend::target::SalivoOptLevel::Default,
        "3" | "release" | "speed" | "aggressive" | "high" | "max" => {
            salivo_backend::target::SalivoOptLevel::Aggressive
        }
        _ => salivo_backend::target::SalivoOptLevel::Default,
    }
}

/// Turns --backend/--deny/--caps/--budget/--certify/--sla into the environment the Stage 3 compiler reads
/// (SALIVO_BACKEND, SALIVO_DENY, SALIVO_CAP_MANIFEST, SALIVO_BUDGET, SALIVO_CERTIFY, SALIVO_SLA_INSNS). A capability
/// policy or a certificate needs Kiln, so it selects it and refuses an explicit other backend.
fn apply_backend_flags(
    backend: Option<String>,
    deny: Option<String>,
    caps: Option<String>,
    budget: Option<String>,
    certify: bool,
    sla: Option<u64>,
) -> Result<(), diagnostics::CompilerError> {
    let policy = deny.is_some() || caps.is_some() || budget.is_some() || certify || sla.is_some();
    match backend.as_deref() {
        Some("kiln") | None => {}
        Some("llvm") if !policy => {}
        Some(other) => {
            let why = if policy {
                format!("--deny/--caps/--budget/--certify/--sla come from Kiln; they cannot be used with --backend {}", other)
            } else {
                format!("unknown backend '{}' (expected llvm or kiln)", other)
            };
            return Err(diagnostics::CompilerError::LinkerError(why));
        }
    }
    if policy || backend.as_deref() == Some("kiln") {
        std::env::set_var("SALIVO_BACKEND", "kiln");
    }
    if let Some(d) = deny {
        std::env::set_var("SALIVO_DENY", d);
    }
    if let Some(c) = caps {
        let abs = std::env::current_dir()
            .map(|d| d.join(&c))
            .unwrap_or_else(|_| std::path::PathBuf::from(&c));
        std::env::set_var("SALIVO_CAP_MANIFEST", abs);
    }
    if let Some(b) = budget {
        let abs = std::env::current_dir()
            .map(|d| d.join(&b))
            .unwrap_or_else(|_| std::path::PathBuf::from(&b));
        std::env::set_var("SALIVO_BUDGET", abs);
    }
    if certify || sla.is_some() {
        std::env::set_var("SALIVO_CERTIFY", "1");
    }
    if let Some(n) = sla {
        std::env::set_var("SALIVO_SLA_INSNS", n.to_string());
    }
    Ok(())
}

/// -g / --strip become SALIVO_DEBUG / SALIVO_STRIP, which the Stage 3 compiler and Kiln read
fn apply_debug_flags(debug: bool, strip: bool) {
    if debug {
        std::env::set_var("SALIVO_DEBUG", "1");
    }
    if strip {
        std::env::set_var("SALIVO_STRIP", "1");
    }
}

/// --optimize becomes SALIVO_OPTIMIZE, which Kiln reads
fn apply_optimize(optimize: Option<String>) -> Result<(), diagnostics::CompilerError> {
    if let Some(o) = optimize {
        if o != "speed" && o != "cost" {
            return Err(diagnostics::CompilerError::LinkerError(format!(
                "--optimize takes speed or cost, not '{}'",
                o
            )));
        }
        std::env::set_var("SALIVO_OPTIMIZE", o);
    }
    Ok(())
}

fn main() {
    memlimit::limit_process_tree_memory();
    let cli = Cli::parse();
    let result = match cli.command {
        Commands::Build {
            file,
            keep_temp,
            verbose,
            opt_level,
            native,
            compiler,
            backend: _,
            deny: _,
            caps: _,
            budget: _,
            certify: _,
            sla: _,
            debug: _,
            strip: _,
            optimize: _,
            target: Some(target),
        } if target != "native" => commands::build_target(
            &file,
            &target,
            verbose,
            parse_opt_level(&opt_level),
            compiler.as_deref(),
        ),
        Commands::Build {
            file,
            keep_temp,
            verbose,
            opt_level,
            native,
            compiler,
            backend,
            deny,
            caps,
            budget,
            certify,
            sla,
            debug,
            strip,
            optimize,
            target: _,
        } => apply_backend_flags(backend, deny, caps, budget.clone(), certify, sla)
            .map(|_| apply_debug_flags(debug, strip))
            .and_then(|_| apply_optimize(optimize))
            .and_then(|_| stage3_driver::CompilerChoice::resolve(compiler.as_deref()))
            .and_then(|choice| {
                commands::build(
                    &file,
                    keep_temp,
                    verbose,
                    parse_opt_level(&opt_level),
                    native,
                    choice,
                )
                .map(|_| {
                    // print the certificate the build wrote
                    if let Ok(path) = std::env::var("SALIVO_BUDGET") {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            println!("{}", text);
                        }
                    }
                })
            }),
        Commands::Run {
            file,
            verbose,
            opt_level,
            native,
            compiler,
            backend,
            deny,
            caps,
            budget,
            certify,
            sla,
            debug,
            strip,
            optimize,
            args,
        } => apply_backend_flags(backend, deny, caps, budget, certify, sla)
            .map(|_| apply_debug_flags(debug, strip))
            .and_then(|_| apply_optimize(optimize))
            .and_then(|_| stage3_driver::CompilerChoice::resolve(compiler.as_deref()))
            .and_then(|choice| {
                commands::run(
                    &file,
                    verbose,
                    parse_opt_level(&opt_level),
                    native,
                    choice,
                    &args,
                )
            }),
        Commands::Check {
            file,
            verbose,
            compiler,
        } => stage3_driver::CompilerChoice::resolve(compiler.as_deref())
            .and_then(|choice| commands::check(&file, verbose, choice)),
        Commands::Tokens {
            file,
            verbose,
            compiler,
        } => stage3_driver::CompilerChoice::resolve(compiler.as_deref())
            .and_then(|choice| commands::tokens(&file, verbose, choice)),
        Commands::Ast {
            file,
            verbose,
            compiler,
        } => stage3_driver::CompilerChoice::resolve(compiler.as_deref())
            .and_then(|choice| commands::ast(&file, verbose, choice)),
        Commands::Hir {
            file,
            verbose,
            compiler,
        } => stage3_driver::CompilerChoice::resolve(compiler.as_deref())
            .and_then(|choice| commands::hir(&file, verbose, choice)),
        Commands::Mir {
            file,
            verbose,
            compiler,
        } => stage3_driver::CompilerChoice::resolve(compiler.as_deref())
            .and_then(|choice| commands::mir(&file, verbose, choice)),
        Commands::Ssa {
            file,
            verbose,
            compiler,
        } => stage3_driver::CompilerChoice::resolve(compiler.as_deref())
            .and_then(|choice| commands::ssa(&file, verbose, choice)),
        Commands::Ir {
            file,
            verbose,
            compiler,
        } => stage3_driver::CompilerChoice::resolve(compiler.as_deref())
            .and_then(|choice| commands::ir(&file, verbose, choice)),
        Commands::Version => {
            println!("salivo {}", SALIVO_VERSION);
            Ok(())
        }
        Commands::Bootstrap {
            clean,
            verify,
            compare,
            freeze,
            json,
            out_dir,
            seed,
        } => {
            let opts = bootstrap::BootstrapOptions {
                clean,
                verify,
                compare,
                freeze,
                json,
                out_dir: out_dir.map(std::path::PathBuf::from),
                seed,
            };
            bootstrap::run_bootstrap(opts)
        }
        Commands::Dist {
            target,
            out_dir,
            allow_debug,
            key,
            key_file,
            require_official_key,
        } => spm_commands::dist_cmd(
            target.as_deref(),
            out_dir.as_deref(),
            allow_debug,
            key.as_deref(),
            key_file.as_deref(),
            require_official_key,
        ),
        Commands::Release { cmd } => match cmd {
            ReleaseSubcommand::Build {
                channel,
                target,
                out_dir,
                commit,
                key,
                key_file,
                require_official_key,
                lts_series,
                ledger_dir,
                allow_debug,
            } => spm_commands::release_build_cmd(
                Some(&channel),
                target.as_deref(),
                out_dir.as_deref(),
                commit.as_deref(),
                key.as_deref(),
                key_file.as_deref(),
                require_official_key,
                lts_series.as_deref(),
                ledger_dir.as_deref(),
                allow_debug,
            ),
            ReleaseSubcommand::Promote {
                release_id,
                to_channel,
                lts_series,
                ledger_dir,
                key,
            } => spm_commands::release_promote_cmd(
                &release_id,
                &to_channel,
                lts_series.as_deref(),
                ledger_dir.as_deref(),
                key.as_deref(),
            ),
            ReleaseSubcommand::Rollback {
                channel,
                target,
                reason,
                ledger_dir,
                key,
            } => spm_commands::release_rollback_cmd(
                &channel,
                target.as_deref(),
                &reason,
                ledger_dir.as_deref(),
                key.as_deref(),
            ),
            ReleaseSubcommand::Verify { path, key } => {
                spm_commands::release_verify_cmd(&path, key.as_deref())
            }
            ReleaseSubcommand::List {
                channel,
                ledger_dir,
            } => spm_commands::release_list_cmd(channel.as_deref(), ledger_dir.as_deref()),
            ReleaseSubcommand::Status { ledger_dir } => {
                spm_commands::release_status_cmd(ledger_dir.as_deref())
            }
        },
    };

    if let Err(e) = result {
        eprintln!("{}", e);
        std::process::exit(1);
    }
}
