// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// LLVM module verification and validation.
use crate::diagnostics::BackendError;
use inkwell::module::Module;

/// Responsible for running LLVM's built-in module verifier.
pub struct ModuleVerifier;

impl ModuleVerifier {
    /// Verifies an LLVM module using LLVM's built-in verifier.
    ///
    /// Returns `Ok(())` if the module is structurally valid.
    /// Returns `Err(BackendError::LlvmVerificationFailed)` with details if invalid.
    pub fn verify_module(module: &Module<'_>) -> Result<(), BackendError> {
        module
            .verify()
            .map_err(|msg| BackendError::LlvmVerificationFailed(msg.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkwell::context::Context;

    #[test]
    fn test_valid_module_verification() {
        let ctx = Context::create();
        let module = ctx.create_module("test");
        let func_type = ctx.void_type().fn_type(&[], false);
        let func = module.add_function("valid_fn", func_type, None);
        let bb = ctx.append_basic_block(func, "entry");
        let builder = ctx.create_builder();
        builder.position_at_end(bb);
        builder.build_return(None).unwrap();

        assert!(ModuleVerifier::verify_module(&module).is_ok());
    }
}
