#![allow(
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
    clippy::enum_variant_names,
    clippy::io_other_error,
    clippy::if_same_then_else,
    clippy::unnecessary_map_or,
    clippy::needless_borrows_for_generic_args,
    clippy::manual_strip,
    clippy::new_without_default
)]

pub mod api_stability;
pub mod archive;
pub mod build_plan;
pub mod cache;
pub mod commands;
pub mod deprecation;
pub mod diagnostics;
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
pub mod pipeline;
pub mod project;
pub mod registry;
pub mod registry_http_client;
pub mod registry_server;
pub mod resolver;
pub mod semver;
pub mod spm_commands;
pub mod spm_templates;
pub mod stage3_driver;
pub mod supply_chain;

pub const SALIVO_VERSION: &str = "1.0.0";
