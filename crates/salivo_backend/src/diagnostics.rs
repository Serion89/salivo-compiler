// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Backend diagnostic and error reporting.
///
/// All backend errors are represented as structured `BackendError` values.
/// The backend NEVER panics for recoverable failures — it returns `Result<T, BackendError>`.
/// Internal Compiler Errors (ICEs) include the source location where the invariant was violated.
use salivo_ir::mir::BasicBlockId;
use salivo_ir::ssa::SsaVariableId;
use std::fmt;

/// Structured error type for all backend failures.
///
/// Every variant carries enough context to produce a useful diagnostic message
/// without requiring the caller to add information.
#[derive(Debug, Clone)]
pub enum BackendError {
    /// A SemanticType could not be lowered to an LLVM type.
    TypeLoweringError { type_name: String, reason: String },

    /// An SSA variable was referenced but has no corresponding LLVM value.
    VariableNotFound {
        var_id: SsaVariableId,
        func_name: Option<String>,
        stage: String,
    },

    /// A BasicBlockId was referenced but has no corresponding LLVM BasicBlock.
    BlockNotFound(BasicBlockId),

    /// A function was called but not declared in the LLVM module.
    FunctionNotFound(String),

    /// LLVM's built-in module verifier reported an error.
    LlvmVerificationFailed(String),

    /// Object file or assembly emission failed.
    ObjectEmissionFailed(String),

    /// The system linker returned a non-zero exit code.
    LinkerError(String),

    /// A backend invariant was violated. This is an Internal Compiler Error (ICE).
    /// The `location` field contains the Rust source location (file:line) where
    /// the invariant was checked.
    InternalCompilerError {
        message: String,
        location: &'static str,
    },
}

impl fmt::Display for BackendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BackendError::TypeLoweringError { type_name, reason } => {
                write!(f, "Type lowering error for '{}': {}", type_name, reason)
            }
            BackendError::VariableNotFound {
                var_id,
                func_name,
                stage,
            } => {
                if let Some(func) = func_name {
                    write!(
                        f,
                        "Missing SSA value {:?} while lowering function '{}' at stage '{}'",
                        var_id, func, stage
                    )
                } else {
                    write!(f, "Missing SSA value {:?} at stage '{}'", var_id, stage)
                }
            }
            BackendError::BlockNotFound(id) => {
                write!(f, "BasicBlock {:?} has no LLVM BasicBlock mapping", id)
            }
            BackendError::FunctionNotFound(name) => {
                write!(f, "Function '{}' not found in LLVM module", name)
            }
            BackendError::LlvmVerificationFailed(msg) => {
                write!(f, "LLVM module verification failed: {}", msg)
            }
            BackendError::ObjectEmissionFailed(msg) => {
                write!(f, "Object file emission failed: {}", msg)
            }
            BackendError::LinkerError(msg) => {
                write!(f, "Linker error: {}", msg)
            }
            BackendError::InternalCompilerError { message, location } => {
                write!(f, "Internal Compiler Error at {}: {}", location, message)
            }
        }
    }
}

impl std::error::Error for BackendError {}

impl From<inkwell::builder::BuilderError> for BackendError {
    fn from(err: inkwell::builder::BuilderError) -> Self {
        BackendError::InternalCompilerError {
            message: format!("LLVM Builder Error: {:?}", err),
            location: "inkwell::builder",
        }
    }
}

/// Centralized macro for creating Internal Compiler Errors (ICEs) with automatic source location.
///
/// This macro MUST be used for all backend invariant violations instead of constructing
/// `BackendError::InternalCompilerError` directly. It ensures identical formatting
/// and metadata (file/line number) across the entire backend.
#[macro_export]
macro_rules! ice {
    ($msg:expr) => {
        $crate::diagnostics::BackendError::InternalCompilerError {
            message: $msg.to_string(),
            location: concat!(file!(), ":", line!()),
        }
    };
    ($fmt:expr, $($arg:tt)*) => {
        $crate::diagnostics::BackendError::InternalCompilerError {
            message: format!($fmt, $($arg)*),
            location: concat!(file!(), ":", line!()),
        }
    };
}
