// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Physical output file emission (.ll, .bc, .o, .s).
///
/// Encapsulates LLVM file writer APIs, ensuring every module passes
/// LLVM verification before emitting any file format.
use crate::diagnostics::BackendError;
use crate::verification::ModuleVerifier;
use inkwell::module::Module;
use inkwell::targets::{FileType, TargetMachine};
use std::path::Path;

/// Requested output format for backend emission.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputFileType {
    /// Textual LLVM IR (.ll)
    LlvmIr,
    /// Binary LLVM Bitcode (.bc)
    Bitcode,
    /// Native Object File (.o / .obj)
    Object,
    /// Target Assembly Text (.s)
    Assembly,
}

/// Physical file writer for LLVM modules.
pub struct ObjectWriter;

impl ObjectWriter {
    /// Emits an LLVM module to a physical output file in the specified format.
    ///
    /// ## Invariants Enforced
    /// 1. The module MUST pass `ModuleVerifier::verify_module()` before emission.
    /// 2. Parent directory of `output_path` MUST exist or be created.
    pub fn emit_file(
        target_machine: &TargetMachine,
        module: &Module<'_>,
        output_path: &Path,
        file_type: OutputFileType,
    ) -> Result<(), BackendError> {
        // 1. Mandatory LLVM module verification before emission
        ModuleVerifier::verify_module(module)?;

        // 2. Ensure parent directory exists
        if let Some(parent) = output_path.parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    BackendError::ObjectEmissionFailed(format!(
                        "Failed to create directory '{}': {}",
                        parent.display(),
                        e
                    ))
                })?;
            }
        }

        // 3. Emit physical file according to requested format
        match file_type {
            OutputFileType::LlvmIr => {
                module
                    .print_to_file(output_path)
                    .map_err(|e| BackendError::ObjectEmissionFailed(e.to_string()))?;
            }
            OutputFileType::Bitcode => {
                if !module.write_bitcode_to_path(output_path) {
                    return Err(BackendError::ObjectEmissionFailed(format!(
                        "Failed to write bitcode to '{}'",
                        output_path.display()
                    )));
                }
            }
            OutputFileType::Object => {
                target_machine
                    .write_to_file(module, FileType::Object, output_path)
                    .map_err(|e| BackendError::ObjectEmissionFailed(e.to_string()))?;
            }
            OutputFileType::Assembly => {
                target_machine
                    .write_to_file(module, FileType::Assembly, output_path)
                    .map_err(|e| BackendError::ObjectEmissionFailed(e.to_string()))?;
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::{TargetConfig, TargetManager};
    use inkwell::context::Context;

    fn setup_module<'ctx>(ctx: &'ctx Context) -> (Module<'ctx>, TargetMachine) {
        let module = ctx.create_module("test_emit");
        let func_type = ctx.void_type().fn_type(&[], false);
        let func = module.add_function("main", func_type, None);
        let bb = ctx.append_basic_block(func, "entry");
        let builder = ctx.create_builder();
        builder.position_at_end(bb);
        builder.build_return(None).unwrap();

        let config = TargetConfig::default();
        let tm = TargetManager::create_target_machine(&config).unwrap();
        TargetManager::configure_module(&tm, &module);

        (module, tm)
    }

    #[test]
    fn test_emit_llvm_ir() {
        let ctx = Context::create();
        let (module, tm) = setup_module(&ctx);
        let ir_path = std::env::temp_dir().join("salivo_test_output.ll");

        assert!(ObjectWriter::emit_file(&tm, &module, &ir_path, OutputFileType::LlvmIr).is_ok());
        assert!(ir_path.exists());
        assert!(ir_path.metadata().unwrap().len() > 0);
        let _ = std::fs::remove_file(ir_path);
    }

    #[test]
    fn test_emit_bitcode() {
        let ctx = Context::create();
        let (module, tm) = setup_module(&ctx);
        let bc_path = std::env::temp_dir().join("salivo_test_output.bc");

        assert!(ObjectWriter::emit_file(&tm, &module, &bc_path, OutputFileType::Bitcode).is_ok());
        assert!(bc_path.exists());
        assert!(bc_path.metadata().unwrap().len() > 0);
        let _ = std::fs::remove_file(bc_path);
    }

    #[test]
    fn test_emit_object() {
        let ctx = Context::create();
        let (module, tm) = setup_module(&ctx);
        let obj_path = std::env::temp_dir().join("salivo_test_output.o");

        assert!(ObjectWriter::emit_file(&tm, &module, &obj_path, OutputFileType::Object).is_ok());
        assert!(obj_path.exists());
        assert!(obj_path.metadata().unwrap().len() > 0);
        let _ = std::fs::remove_file(obj_path);
    }

    #[test]
    fn test_emit_assembly() {
        let ctx = Context::create();
        let (module, tm) = setup_module(&ctx);
        let asm_path = std::env::temp_dir().join("salivo_test_output.s");

        assert!(ObjectWriter::emit_file(&tm, &module, &asm_path, OutputFileType::Assembly).is_ok());
        assert!(asm_path.exists());
        assert!(asm_path.metadata().unwrap().len() > 0);
        let _ = std::fs::remove_file(asm_path);
    }
}
