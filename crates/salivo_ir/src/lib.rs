#![allow(
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
    clippy::too_many_arguments,
    clippy::module_inception,
    clippy::enum_variant_names,
    clippy::needless_range_loop,
    clippy::collapsible_match
)]

//! Salivo Semantic Analysis (Middle End)
//!
//! This crate is responsible for verifying the AST, resolving symbols,
//! enforcing scope rules, and checking types.

pub mod cfg;
pub mod dom;
pub mod dom_frontier;
pub mod hir;
pub mod hir_lowering;
pub mod mir;
pub mod mir_lowering;
pub mod mir_state_machine;
pub mod opt;
pub mod phi;
pub mod renamer;
pub mod scope_drops;
pub mod ssa;
pub mod ssa_validator;
