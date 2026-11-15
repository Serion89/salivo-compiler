#![allow(
// SPDX-License-Identifier: FSL-1.1-Apache-2.0
    clippy::module_inception,
    clippy::enum_variant_names,
    clippy::too_many_arguments,
    clippy::manual_strip
)]

//! # Salivo Frontend
//!
//! This crate handles the initial stages of compilation: from raw source text
//! to an Abstract Syntax Tree (AST).
//!
//! **Why it exists**: It isolates syntax processing from semantic logic.
//! This allows us to potentially swap parsers or write tools (like formatters)
//! that only depend on the frontend.

pub mod ast;
pub mod desugar;
pub mod lexer;
pub mod parser;
