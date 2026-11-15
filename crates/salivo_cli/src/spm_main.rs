#![allow(
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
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

use clap::{Parser, Subcommand};

#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

pub mod api_stability;
pub mod archive;
pub mod build_plan;
pub mod cache;
pub mod deprecation;
pub mod diagnostics;
pub mod distribution;
pub mod federation;
pub mod incremental;
pub mod key_manager;
pub mod lockfile;
pub mod manifest;
mod memlimit;
pub mod registry;
pub mod registry_http_client;
pub mod registry_server;
pub mod resolver;
pub mod semver;
pub mod spm_commands;
pub mod spm_templates;
pub mod supply_chain;

#[derive(Parser, Debug)]
#[command(name = "spm")]
#[command(version = env!("CARGO_PKG_VERSION"))]
#[command(about = "Salivo Package Manager", long_about = None)]
struct SpmCli {
    #[command(subcommand)]
    command: Box<SpmSubcommand>,
}

#[derive(Subcommand, Debug)]
enum SpmSubcommand {
    /// Create a new Salivo package
    New {
        path: String,
        #[arg(long)]
        lib: bool,
        #[arg(long)]
        template: Option<String>,
    },
    /// Initialize a Salivo package in the current directory
    Init {
        #[arg(long)]
        lib: bool,
        #[arg(long)]
        template: Option<String>,
    },
    /// Register a new user in the registry and upload public key
    Register {
        #[arg(short, long)]
        username: Option<String>,
        #[arg(short, long)]
        password: Option<String>,
    },
    /// Authenticate with the package registry
    Login {
        username: Option<String>,
        password: Option<String>,
    },
    /// Clear active registry credentials
    Logout,
    /// Display active authenticated registry identity
    Whoami,
    /// Check registry health status
    Health,
    /// View registry platform statistics
    Stats,
    /// Manage package owners and maintainers
    Owner {
        action: String,
        package: String,
        username: Option<String>,
        #[arg(long)]
        role: Option<String>,
    },
    /// Manage organizations and namespaces
    Org {
        action: String,
        org: String,
        username: Option<String>,
        #[arg(long)]
        role: Option<String>,
        #[arg(long)]
        display_name: Option<String>,
        #[arg(long)]
        description: Option<String>,
    },
    /// View detailed package metadata from registry
    Info {
        name: String,
        #[arg(long)]
        ver: Option<String>,
        #[arg(long)]
        doc: bool,
    },
    /// List all published versions for a package
    Versions { name: String },
    /// Manage Ed25519 developer signing keys
    Key {
        action: String,
        name: Option<String>,
    },
    /// Compile the current package or workspace
    Build {
        #[arg(long)]
        release: bool,
        #[arg(long)]
        reproducible: bool,
        #[arg(long, aliases = ["minimal-versions", "direct-minimal-versions"])]
        direct_minimal_versions: bool,
        #[arg(short = 'F', long, value_delimiter = ',')]
        features: Vec<String>,
        #[arg(long)]
        all_features: bool,
        #[arg(long)]
        no_default_features: bool,
        #[arg(long)]
        bin: Option<String>,
        #[arg(long)]
        lib: bool,
    },
    /// Build and execute the binary target
    Run {
        #[arg(long)]
        release: bool,
        #[arg(long)]
        bin: Option<String>,
        #[arg(short = 'F', long, value_delimiter = ',')]
        features: Vec<String>,
        #[arg(long)]
        all_features: bool,
        #[arg(long)]
        no_default_features: bool,
        /// List the [scripts] in salivo.toml
        #[arg(long)]
        list: bool,
        /// A [scripts] name or arguments for the binary
        #[arg(trailing_var_arg = true)]
        args: Vec<String>,
    },
    /// Execute unit and integration tests
    Test {
        filter: Option<String>,
        #[arg(short = 'F', long, value_delimiter = ',')]
        features: Vec<String>,
        #[arg(long)]
        all_features: bool,
        #[arg(long)]
        no_default_features: bool,
    },
    /// Remove generated target artifacts
    Clean,
    /// Check the project layout rules of the scaffold (AGENTS.md): module lines match file paths,
    /// sources live in src/, the frontend/backend import bans, no stray files in a fullstack root
    CheckLayout {
        #[arg(default_value = ".")]
        path: String,
    },
    /// Format package source code
    Fmt {
        #[arg(long)]
        check: bool,
    },
    /// Perform static analysis and lint package sources
    Lint {
        #[arg(long, aliases = ["deny", "warnings-as-errors"])]
        deny: bool,
    },
    /// View package documentation from registry or build local package documentation
    Doc {
        package: Option<String>,
        #[arg(long)]
        ver: Option<String>,
        #[arg(long)]
        open: bool,
    },
    /// Analyze package syntax and semantics without codegen
    Check {
        #[arg(short = 'F', long, value_delimiter = ',')]
        features: Vec<String>,
        #[arg(long)]
        all_features: bool,
        #[arg(long)]
        no_default_features: bool,
    },
    /// Update dependencies in salivo.lock
    Update,
    /// Add a dependency to salivo.toml
    Add {
        name: String,
        #[arg(long)]
        path: Option<String>,
        #[arg(long)]
        ver: Option<String>,
    },
    /// Remove a dependency from salivo.toml
    Remove { name: String },
    /// Display dependency graph tree
    Tree {
        #[arg(short = 'F', long, value_delimiter = ',')]
        features: Vec<String>,
        #[arg(long)]
        all_features: bool,
        #[arg(long)]
        no_default_features: bool,
        #[arg(long)]
        dev: bool,
    },
    /// Run security audit across dependency graph against advisory database
    Audit {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        deny: bool,
    },
    /// Output package metadata in JSON format
    Metadata,
    /// Download and install a package into global cache and salivo.toml
    Install {
        name: String,
        #[arg(long)]
        ver: Option<String>,
        #[arg(long)]
        offline: bool,
    },
    /// Package and publish the current package to the registry
    Publish {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        offline: bool,
    },
    /// Yank a published package version from active distribution
    Yank { name: String, version: String },
    /// Restore a yanked package version to active distribution
    Unyank { name: String, version: String },
    /// Search for packages in the registry or local cache
    Search {
        query: String,
        #[arg(long)]
        page: Option<usize>,
        #[arg(long)]
        limit: Option<usize>,
    },
    /// Manage registry configuration or start local registry server
    Registry {
        action: String,
        name: Option<String>,
        url: Option<String>,
    },
    /// Manage federated geographic mirrors (list, add, remove, health, sync)
    Mirror {
        action: String,
        name: Option<String>,
        url: Option<String>,
        #[arg(long)]
        priority: Option<u32>,
        #[arg(long)]
        region: Option<String>,
    },
    /// Package a cross-platform distribution release archive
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
    /// Manage Salivo toolchain installations (install, uninstall, status)
    Toolchain {
        action: String,
        path: Option<String>,
        #[arg(long)]
        prefix: Option<String>,
        #[arg(long)]
        force: bool,
        #[arg(long)]
        key: Option<String>,
        #[arg(long)]
        require_signature: bool,
    },
    /// Production release engineering commands (build, promote, rollback, verify, list, status)
    Release {
        #[command(subcommand)]
        cmd: Box<ReleaseSubcommand>,
    },
    /// Deprecate a published package version with migration guidance
    Deprecate {
        package: String,
        version: String,
        #[arg(long)]
        reason: Option<String>,
        #[arg(long)]
        message: Option<String>,
        #[arg(long)]
        replacement: Option<String>,
        #[arg(long)]
        since: Option<String>,
        #[arg(long)]
        removal_version: Option<String>,
    },
    /// Undeprecate a previously deprecated package version
    Undeprecate { package: String, version: String },
    /// Extract deterministic public API snapshot from source code
    ApiSnapshot {
        #[arg(default_value = ".")]
        source: String,
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        package: Option<String>,
        #[arg(long)]
        ver: Option<String>,
        #[arg(long)]
        stability: Option<String>,
    },
    /// Compare two public API snapshots and classify breaking/non-breaking changes
    ApiDiff {
        old_snapshot: String,
        new_snapshot: String,
    },
    /// Verify ABI compatibility and memory layout between two ABI metadata files
    AbiCheck { old_abi: String, new_abi: String },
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

fn main() {
    memlimit::limit_process_tree_memory();
    let args: Vec<String> = std::env::args().collect();
    if args.len() > 1 && (args[1] == "--version" || args[1] == "-V") {
        println!("spm {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let builder = std::thread::Builder::new().stack_size(8 * 1024 * 1024);
    let handler = builder
        .spawn(|| {
            real_main();
        })
        .unwrap();
    if let Err(e) = handler.join() {
        eprintln!("spm thread error: {:?}", e);
        std::process::exit(1);
    }
}

fn real_main() {
    let cli = SpmCli::parse();
    let result = match *cli.command {
        SpmSubcommand::New {
            path,
            lib,
            template,
        } => spm_commands::new_package(&path, lib, template.as_deref()),
        SpmSubcommand::Init { lib, template } => {
            spm_commands::init_package(lib, template.as_deref())
        }
        SpmSubcommand::Register { username, password } => {
            spm_commands::register_cmd(username.as_deref(), password.as_deref())
        }
        SpmSubcommand::Login { username, password } => {
            spm_commands::login_cmd(username.as_deref(), password.as_deref())
        }
        SpmSubcommand::Logout => spm_commands::logout_cmd(),
        SpmSubcommand::Whoami => spm_commands::whoami_cmd(),
        SpmSubcommand::Health => spm_commands::health_cmd(),
        SpmSubcommand::Stats => spm_commands::stats_cmd(),
        SpmSubcommand::Owner {
            action,
            package,
            username,
            role,
        } => spm_commands::owner_cmd(&action, &package, username.as_deref(), role.as_deref()),
        SpmSubcommand::Org {
            action,
            org,
            username,
            role,
            display_name,
            description,
        } => spm_commands::org_cmd(
            &action,
            &org,
            username.as_deref(),
            role.as_deref(),
            display_name.as_deref(),
            description.as_deref(),
        ),
        SpmSubcommand::Info { name, ver, doc } => {
            spm_commands::info_package_cmd(&name, ver.as_deref(), doc)
        }
        SpmSubcommand::Versions { name } => spm_commands::versions_package_cmd(&name),
        SpmSubcommand::Key { action, name } => spm_commands::key_cmd(&action, name.as_deref()),
        SpmSubcommand::Build {
            release,
            reproducible,
            direct_minimal_versions,
            features,
            all_features,
            no_default_features,
            bin,
            lib,
        } => spm_commands::build_package_with_options(&spm_commands::BuildOptions {
            release,
            reproducible,
            direct_minimal_versions,
            features,
            all_features,
            no_default_features,
            bin,
            lib,
        }),
        SpmSubcommand::Run { list: true, .. } => spm_commands::list_scripts(),
        SpmSubcommand::Run {
            release,
            bin,
            features,
            all_features,
            no_default_features,
            args,
            ..
        } => spm_commands::run_package_with_options(
            &spm_commands::BuildOptions {
                release,
                reproducible: false,
                direct_minimal_versions: false,
                features,
                all_features,
                no_default_features,
                bin,
                lib: false,
            },
            &args,
        ),
        SpmSubcommand::Test {
            filter,
            features,
            all_features,
            no_default_features,
        } => spm_commands::test_package_with_options(
            filter.as_deref(),
            &spm_commands::BuildOptions {
                release: false,
                reproducible: false,
                direct_minimal_versions: false,
                features,
                all_features,
                no_default_features,
                bin: None,
                lib: false,
            },
        ),
        SpmSubcommand::Clean => spm_commands::clean_package(),
        SpmSubcommand::CheckLayout { path } => spm_commands::check_layout(&path),
        SpmSubcommand::Fmt { check } => spm_commands::fmt_package(check),
        SpmSubcommand::Lint { deny } => spm_commands::lint_package(deny),
        SpmSubcommand::Doc { package, ver, open } => {
            spm_commands::doc_package_cmd(package.as_deref(), ver.as_deref(), open)
        }
        SpmSubcommand::Check {
            features,
            all_features,
            no_default_features,
        } => spm_commands::check_package_with_options(&spm_commands::BuildOptions {
            release: false,
            reproducible: false,
            direct_minimal_versions: false,
            features,
            all_features,
            no_default_features,
            bin: None,
            lib: false,
        }),
        SpmSubcommand::Update => spm_commands::update_package(),
        SpmSubcommand::Add { name, path, ver } => {
            spm_commands::add_dependency(&name, path.as_deref(), ver.as_deref())
        }
        SpmSubcommand::Remove { name } => spm_commands::remove_dependency(&name),
        SpmSubcommand::Tree {
            features,
            all_features,
            no_default_features,
            dev,
        } => spm_commands::tree_package_with_options(&resolver::ResolveOptions {
            include_dev_deps: dev,
            direct_minimal_versions: false,
            active_features: features.into_iter().collect(),
            all_features,
            no_default_features,
            target_platform: None,
        }),
        SpmSubcommand::Audit { json, deny } => spm_commands::audit_package(json, deny),
        SpmSubcommand::Metadata => spm_commands::metadata_package(),
        SpmSubcommand::Install { name, ver, offline } => {
            spm_commands::install_package_cmd(&name, ver.as_deref(), offline)
        }
        SpmSubcommand::Publish { dry_run, offline } => {
            spm_commands::publish_package_cmd(dry_run, offline)
        }
        SpmSubcommand::Yank { name, version } => spm_commands::yank_package_cmd(&name, &version),
        SpmSubcommand::Unyank { name, version } => {
            spm_commands::unyank_package_cmd(&name, &version)
        }
        SpmSubcommand::Search { query, page, limit } => {
            spm_commands::search_package_cmd(&query, page, limit)
        }
        SpmSubcommand::Registry { action, name, url } => {
            spm_commands::registry_cmd(&action, name.as_deref(), url.as_deref())
        }
        SpmSubcommand::Mirror {
            action,
            name,
            url,
            priority,
            region,
        } => spm_commands::mirror_cmd(
            &action,
            name.as_deref(),
            url.as_deref(),
            priority,
            region.as_deref(),
        ),
        SpmSubcommand::Dist {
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
        SpmSubcommand::Toolchain {
            action,
            path,
            prefix,
            force,
            key,
            require_signature,
        } => spm_commands::toolchain_cmd(
            &action,
            path.as_deref(),
            prefix.as_deref(),
            force,
            key.as_deref(),
            require_signature,
        ),
        SpmSubcommand::Release { cmd } => match *cmd {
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
        SpmSubcommand::Deprecate {
            package,
            version,
            reason,
            message,
            replacement,
            since,
            removal_version,
        } => {
            let dep_reason = reason.and_then(|r| match r.to_lowercase().as_str() {
                "security" => Some(crate::deprecation::DeprecationReason::Security),
                "superseded" => Some(crate::deprecation::DeprecationReason::Superseded),
                "unsupported" => Some(crate::deprecation::DeprecationReason::Unsupported),
                "apireplacement" | "api_replacement" => {
                    Some(crate::deprecation::DeprecationReason::APIReplacement)
                }
                "maintenanceended" | "maintenance_ended" | "eol" => {
                    Some(crate::deprecation::DeprecationReason::MaintenanceEnded)
                }
                _ => Some(crate::deprecation::DeprecationReason::Deprecated),
            });
            spm_commands::deprecate_package_cmd(
                &package,
                &version,
                dep_reason,
                message.as_deref(),
                replacement.as_deref(),
                since.as_deref(),
                removal_version.as_deref(),
            )
        }
        SpmSubcommand::Undeprecate { package, version } => {
            spm_commands::undeprecate_package_cmd(&package, &version)
        }
        SpmSubcommand::ApiSnapshot {
            source,
            out,
            package,
            ver,
            stability,
        } => {
            let stab = stability.and_then(|s| match s.to_lowercase().as_str() {
                "experimental" => Some(crate::api_stability::ApiStability::Experimental),
                "deprecated" => Some(crate::api_stability::ApiStability::Deprecated),
                "internal" => Some(crate::api_stability::ApiStability::Internal),
                _ => Some(crate::api_stability::ApiStability::Stable),
            });
            let src_path = std::path::PathBuf::from(&source);
            let out_path = out.map(std::path::PathBuf::from);
            spm_commands::api_snapshot_cmd(
                &src_path,
                out_path.as_deref(),
                package.as_deref(),
                ver.as_deref(),
                stab,
            )
            .map(|_| ())
        }
        SpmSubcommand::ApiDiff {
            old_snapshot,
            new_snapshot,
        } => {
            let old_p = std::path::PathBuf::from(&old_snapshot);
            let new_p = std::path::PathBuf::from(&new_snapshot);
            spm_commands::api_diff_cmd(&old_p, &new_p).map(|_| ())
        }
        SpmSubcommand::AbiCheck { old_abi, new_abi } => {
            let old_p = std::path::PathBuf::from(&old_abi);
            let new_p = std::path::PathBuf::from(&new_abi);
            spm_commands::abi_check_cmd(&old_p, &new_p).map(|_| ())
        }
    };

    if let Err(e) = result {
        eprintln!("spm error: {}", e);
        std::process::exit(1);
    }
}
