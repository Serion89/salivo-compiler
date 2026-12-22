// SPDX-License-Identifier: FSL-1.1-ALv2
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
pub mod secure;
pub mod sha256;
pub mod span;

// The `span` module handles source code locations.
// **Why it exists**: Precise source locations (line, column, byte offset)
// are required for excellent developer experience in error reporting.
pub mod source {
    use std::{fs, io, path::Path};

    /// Folders that hold no sources of a package's build. Installed dependencies, build output and
    /// hidden folders are skipped at any depth. The tests, examples and benchmarks `spm new`
    /// scaffolds (each has its own `main`) and `build/` are skipped only directly under the package
    /// root (`at_root`), so a module folder such as `src/build/` stays part of the build. The one
    /// rule for every place that collects a package's files.
    pub fn is_non_source_dir(name: &str, at_root: bool) -> bool {
        name == "packages"
            || name == "target"
            || name.starts_with('.')
            || (at_root && matches!(name, "build" | "tests" | "examples" | "bench" | "benches"))
    }

    /// Drops one leading UTF-8 byte-order mark (Notepad and PowerShell 5.1 write it); a BOM
    /// anywhere else is left alone. The BOM is one char, so line numbers do not change.
    pub fn strip_bom(s: &str) -> &str {
        s.strip_prefix('\u{FEFF}').unwrap_or(s)
    }

    /// `fs::read_to_string` for a Salivo source file: no leading BOM.
    pub fn read_source(path: &Path) -> io::Result<String> {
        let s = fs::read_to_string(path)?;
        Ok(match s.strip_prefix('\u{FEFF}') {
            Some(rest) => rest.to_string(),
            None => s,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::source::strip_bom;

    #[test]
    fn strip_bom_drops_only_a_leading_mark() {
        assert_eq!(strip_bom("\u{FEFF}module a;"), "module a;");
        assert_eq!(strip_bom("module a;"), "module a;");
        assert_eq!(strip_bom("a\u{FEFF}b"), "a\u{FEFF}b");
    }
}
