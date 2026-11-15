// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// BasicBlockId → LLVM BasicBlock mapping and block skeleton creation.
///
/// The `BlockCache` maintains a per-function mapping from Salivo `BasicBlockId`
/// to LLVM `BasicBlock`. It is populated during the skeleton allocation pass
/// (Pass 1) and consumed during instruction emission (Pass 2).
///
/// ## Backend Invariant
/// Every `BasicBlockId` in the SSA function MUST have exactly one entry.
/// Missing entries produce a `BackendError::BlockNotFound`.
use crate::context::SalivoCodegenContext;
use crate::diagnostics::BackendError;
use inkwell::basic_block::BasicBlock;
use inkwell::values::FunctionValue;
use salivo_ir::mir::BasicBlockId;
use salivo_ir::ssa::SsaBlock;
use std::collections::HashMap;

/// Maps Salivo BasicBlockIds to their corresponding LLVM BasicBlocks.
pub struct BlockCache<'ctx> {
    entry_blocks: HashMap<BasicBlockId, BasicBlock<'ctx>>,
    exit_blocks: HashMap<BasicBlockId, BasicBlock<'ctx>>,
}

impl<'ctx> Default for BlockCache<'ctx> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'ctx> BlockCache<'ctx> {
    pub fn new() -> Self {
        Self {
            entry_blocks: HashMap::new(),
            exit_blocks: HashMap::new(),
        }
    }

    /// Register an LLVM BasicBlock for a Salivo BasicBlockId.
    pub fn insert(&mut self, id: BasicBlockId, bb: BasicBlock<'ctx>) {
        debug_assert!(
            !self.entry_blocks.contains_key(&id),
            "Backend invariant violation: BasicBlockId({}) already mapped in BlockCache",
            id.0
        );
        self.entry_blocks.insert(id, bb);
        self.exit_blocks.insert(id, bb);
    }

    /// Look up the LLVM BasicBlock for a Salivo BasicBlockId.
    pub fn get(&self, id: BasicBlockId) -> Result<BasicBlock<'ctx>, BackendError> {
        self.entry_blocks
            .get(&id)
            .copied()
            .ok_or(BackendError::InternalCompilerError {
                message: format!("Unmapped BasicBlockId: {}", id.0),
                location: "blocks.rs",
            })
    }

    pub fn get_exit(&self, id: BasicBlockId) -> Result<BasicBlock<'ctx>, BackendError> {
        self.exit_blocks
            .get(&id)
            .copied()
            .ok_or(BackendError::InternalCompilerError {
                message: format!("Unmapped BasicBlockId: {}", id.0),
                location: "blocks.rs",
            })
    }

    pub fn update(&mut self, id: BasicBlockId, bb: BasicBlock<'ctx>) {
        self.exit_blocks.insert(id, bb);
    }

    pub fn update_current_block(&mut self, current: BasicBlock<'ctx>, new_bb: BasicBlock<'ctx>) {
        let mut target_id = None;
        for (id, bb) in &self.exit_blocks {
            if *bb == current {
                target_id = Some(*id);
                break;
            }
        }
        if let Some(id) = target_id {
            self.exit_blocks.insert(id, new_bb);
        }
    }

    pub fn contains_key(&self, id: &BasicBlockId) -> bool {
        self.entry_blocks.contains_key(id)
    }

    /// Clear all mappings. Called between function lowerings.
    pub fn clear(&mut self) {
        self.entry_blocks.clear();
        self.exit_blocks.clear();
    }
}

/// Responsible for allocating the LLVM basic block skeleton for an SSA function.
pub struct BlockLowerer<'a, 'ctx> {
    pub codegen_ctx: &'a mut SalivoCodegenContext<'ctx>,
}

impl<'a, 'ctx> BlockLowerer<'a, 'ctx> {
    pub fn new(codegen_ctx: &'a mut SalivoCodegenContext<'ctx>) -> Self {
        Self { codegen_ctx }
    }

    /// Pass 1: Allocate all basic blocks for the function.
    ///
    /// The first block maps to the entry block created during FunctionLowerer prep.
    /// Subsequent blocks are appended to the function.
    /// The `BlockCache` is populated, maintaining a strict 1:1 correspondence.
    pub fn create_blocks(
        &mut self,
        llvm_func: FunctionValue<'ctx>,
        blocks: &[SsaBlock],
    ) -> Result<(), BackendError> {
        if blocks.is_empty() {
            return Ok(());
        }

        // Fetch the entry block created by FunctionLowerer in Phase 9.3
        let entry_block = llvm_func.get_first_basic_block().ok_or_else(|| {
            crate::diagnostics::BackendError::InternalCompilerError {
                message: format!(
                    "Function {} is missing the prep-allocated entry block",
                    llvm_func.get_name().to_string_lossy()
                ),
                location: "blocks.rs",
            }
        })?;

        for (i, ssa_block) in blocks.iter().enumerate() {
            // Check for duplicate block IDs by simulating the debug assert gracefully
            if self.codegen_ctx.block_cache.contains_key(&ssa_block.id) {
                return Err(crate::diagnostics::BackendError::InternalCompilerError {
                    message: format!("Duplicate BasicBlockId({:?}) found in CFG", ssa_block.id),
                    location: "blocks.rs",
                });
            }

            let llvm_bb = if i == 0 {
                // The first SsaBlock is the entry block
                entry_block
            } else {
                // Create subsequent blocks
                let name = format!("bb{}", ssa_block.id.0);
                self.codegen_ctx
                    .context
                    .append_basic_block(llvm_func, &name)
            };

            self.codegen_ctx.block_cache.insert(ssa_block.id, llvm_bb);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::target::TargetConfig;
    use inkwell::context::Context;

    fn setup_context(ctx: &Context) -> SalivoCodegenContext<'_> {
        let config = TargetConfig::default();
        let model = Box::leak(Box::new(salivo_semantic::analyzer::SemanticModel::new()));
        SalivoCodegenContext::new(ctx, "test_module", &config, model).unwrap()
    }

    #[test]
    fn test_block_cache_lifecycle() {
        let ctx = Context::create();
        let mut cache = BlockCache::new();
        let id = BasicBlockId(0);

        let func_type = ctx.void_type().fn_type(&[], false);
        let module = ctx.create_module("test");
        let func = module.add_function("test", func_type, None);
        let bb = ctx.append_basic_block(func, "entry");

        // Should return error when not found
        assert!(cache.get(id).is_err());

        // Insert and retrieve
        cache.insert(id, bb);
        assert!(cache.get(id).is_ok());

        // Clear simulates crossing function boundaries
        cache.clear();
        assert!(cache.get(id).is_err());
    }

    #[test]
    fn test_block_lowerer_create_blocks() {
        let ctx = Context::create();
        let mut codegen = setup_context(&ctx);
        let mut lowerer = BlockLowerer::new(&mut codegen);

        let func_type = ctx.void_type().fn_type(&[], false);
        let func = lowerer
            .codegen_ctx
            .module
            .add_function("test_func", func_type, None);
        // Emulate Phase 9.3 entry prep
        ctx.append_basic_block(func, "entry");

        let ssa_blocks = vec![
            SsaBlock {
                id: BasicBlockId(0),
                phi_nodes: vec![],
                instructions: vec![],
                terminator: salivo_ir::ssa::SsaTerminator::Unreachable,
            },
            SsaBlock {
                id: BasicBlockId(1),
                phi_nodes: vec![],
                instructions: vec![],
                terminator: salivo_ir::ssa::SsaTerminator::Unreachable,
            },
        ];

        assert!(lowerer.create_blocks(func, &ssa_blocks).is_ok());

        // Assert 1:1 mapping in the cache
        assert!(lowerer.codegen_ctx.block_cache.get(BasicBlockId(0)).is_ok());
        assert!(lowerer.codegen_ctx.block_cache.get(BasicBlockId(1)).is_ok());

        // Ensure both basic blocks belong to the function
        let bb0 = lowerer
            .codegen_ctx
            .block_cache
            .get(BasicBlockId(0))
            .unwrap();
        let bb1 = lowerer
            .codegen_ctx
            .block_cache
            .get(BasicBlockId(1))
            .unwrap();

        assert_eq!(bb0.get_parent().unwrap(), func);
        assert_eq!(bb1.get_parent().unwrap(), func);

        // Verify names
        assert_eq!(bb0.get_name().to_str().unwrap(), "entry"); // First block reuses entry
        assert_eq!(bb1.get_name().to_str().unwrap(), "bb1"); // Successive blocks are named
    }
}
