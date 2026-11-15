// SPDX-License-Identifier: FSL-1.1-Apache-2.0
//! # Salivo Common
//!
//! This crate contains shared types, utilities, and infrastructure used across
//! all stages of the Salivo compiler (frontend, middle, backend).
//!
//! **Why it exists**: By centralizing shared logic here, we prevent circular
//! dependencies between the compiler passes. For example, both the parser (frontend)
//! and semantic analyzer (middle) need access to `Span` and `Diagnostic` structures.

pub mod aio_abi;
pub mod ed25519;
pub mod error;
pub mod sha256;
pub mod span;

// The `span` module handles source code locations.
// **Why it exists**: Precise source locations (line, column, byte offset)
// are required for excellent developer experience in error reporting.
pub mod source {
    // Placeholder for source maps and file management
}
