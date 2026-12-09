// SPDX-License-Identifier: FSL-1.1-ALv2
use salivo_common::error::{LexError, SemanticError};
use std::fmt;
// If ParseError is exposed from parser, we can import it, else we'll map on the fly.
use salivo_backend::diagnostics::BackendError;

#[derive(Debug)]
pub enum CompilerError {
    IoError(std::io::Error),
    LexError(Vec<String>),
    ParseError(Vec<String>),
    SemanticError(Vec<String>),
    HirError(String),
    MirError(String),
    BackendError(String),
    LinkerError(String),
}

impl fmt::Display for CompilerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IoError(e) => write!(f, "File Error: {}", e),
            Self::LexError(errors) => {
                writeln!(f, "Lexer Error(s):")?;
                for err in errors {
                    writeln!(f, "  {}", err)?;
                }
                Ok(())
            }
            Self::ParseError(errors) => {
                writeln!(f, "Parser Error(s):")?;
                for err in errors {
                    writeln!(f, "  {}", err)?;
                }
                Ok(())
            }
            Self::SemanticError(errors) => {
                writeln!(f, "Semantic Error(s):")?;
                for err in errors {
                    writeln!(f, "  {}", err)?;
                }
                Ok(())
            }
            Self::HirError(e) => write!(f, "HIR Generation Error: {}", e),
            Self::MirError(e) => write!(f, "MIR Generation Error: {}", e),
            Self::BackendError(e) => write!(f, "Build Error: {}", e),
            Self::LinkerError(e) => write!(f, "Linker Error: {}", e),
        }
    }
}

impl From<std::io::Error> for CompilerError {
    fn from(err: std::io::Error) -> Self {
        CompilerError::IoError(err)
    }
}

impl From<BackendError> for CompilerError {
    fn from(err: BackendError) -> Self {
        CompilerError::BackendError(format!("{:?}", err))
    }
}

pub fn format_lex_error(source: &str, err: &LexError, line_offset: usize) -> String {
    let raw_line = err.span.line;
    let actual_line = if raw_line > line_offset {
        raw_line - line_offset
    } else {
        raw_line
    };
    let line_snippet = source.lines().nth(raw_line.saturating_sub(1)).unwrap_or("");
    format!(
        "Line {}, Col {}: {:?}\n    --> {}\n",
        actual_line,
        err.span.column,
        err.kind,
        line_snippet.trim()
    )
}

pub fn format_parse_error(
    source: &str,
    err: &salivo_common::error::ParseError,
    line_offset: usize,
) -> String {
    let raw_line = err.span.line;
    let actual_line = if raw_line > line_offset {
        raw_line - line_offset
    } else {
        raw_line
    };
    let line_snippet = source.lines().nth(raw_line.saturating_sub(1)).unwrap_or("");
    format!(
        "Line {}, Col {}: {:?}: {}\n    --> {}\n",
        actual_line,
        err.span.column,
        err.kind,
        err.kind,
        line_snippet.trim()
    )
}

pub fn format_semantic_error(source: &str, err: &SemanticError, line_offset: usize) -> String {
    let raw_line = err.span.line;
    let actual_line = if raw_line > line_offset {
        raw_line - line_offset
    } else {
        raw_line
    };
    let line_snippet = source.lines().nth(raw_line.saturating_sub(1)).unwrap_or("");
    let msg = match &err.kind {
        salivo_common::error::SemanticErrorKind::ImmutableLetReassignment { name, decl_line } => {
            let actual_decl = if *decl_line > line_offset {
                *decl_line - line_offset
            } else {
                *decl_line
            };
            format!(
                "'{}' is reassigned here but declared immutable: declare it 'let mut {}' (declared on line {})",
                name, name, actual_decl
            )
        }
        salivo_common::error::SemanticErrorKind::ImmutableLetFieldWrite { name, decl_line } => {
            let actual_decl = if *decl_line > line_offset {
                *decl_line - line_offset
            } else {
                *decl_line
            };
            format!(
                "a field of '{}' is assigned here but '{}' is declared immutable: declare it 'let mut {}' (declared on line {})",
                name, name, name, actual_decl
            )
        }
        _ => err.kind.to_string(),
    };
    format!(
        "Line {}, Col {}: {}\n    --> {}\n",
        actual_line,
        err.span.column,
        msg,
        line_snippet.trim()
    )
}
