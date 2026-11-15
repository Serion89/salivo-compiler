// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::mir::*;

pub struct StateMachineLowering;

impl Default for StateMachineLowering {
    fn default() -> Self {
        Self::new()
    }
}

impl StateMachineLowering {
    pub fn new() -> Self {
        Self
    }

    pub fn lower(&self, program: &MirProgram) -> Result<MirProgram, String> {
        for func in &program.functions {
            if func.is_async {
                return Err(
                    "Async/await state machine lowering is not yet implemented by this compiler backend".to_string(),
                );
            }
            for block in &func.blocks {
                for inst in &block.instructions {
                    if matches!(inst, Instruction::Await { .. }) {
                        return Err(
                            "Async/await state machine lowering is not yet implemented by this compiler backend".to_string(),
                        );
                    }
                }
            }
        }
        Ok(program.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use salivo_semantic::types::SemanticType;

    #[test]
    fn test_async_function_emits_unsupported_error() {
        let async_fn = MirFunction::new("async_test".to_string(), true, SemanticType::Void, 0);
        let program = MirProgram {
            functions: vec![async_fn],
        };

        let lowering = StateMachineLowering::new();
        let result = lowering.lower(&program);
        assert!(result.is_err());
        let err_msg = result.unwrap_err();
        assert!(err_msg.contains("Async/await state machine lowering is not yet implemented"));
    }

    #[test]
    fn test_sync_function_passes_through() {
        let sync_fn = MirFunction::new("sync_test".to_string(), false, SemanticType::Void, 0);
        let program = MirProgram {
            functions: vec![sync_fn],
        };

        let lowering = StateMachineLowering::new();
        let result = lowering.lower(&program);
        assert!(result.is_ok());
    }
}
