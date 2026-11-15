// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Represents a program that has undergone SSA construction and optimization.
#[derive(Debug, Clone)]
pub struct OptimizedSsaProgram {
    pub ssa: SsaProgram,
}
pub mod arc_optimization;
pub mod bounds_check_elimination;
pub mod cfg_simplification;
pub mod common_subexpression_elimination;
pub mod constant_folding;
pub mod constant_propagation;
pub mod copy_propagation;
pub mod dead_code_elimination;
pub mod escape_analysis;
pub mod function_inlining;
pub mod loop_invariant_code_motion;

use crate::ssa::SsaProgram;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct OptimizationStats {
    pub instructions_examined: usize,
    pub expressions_folded: usize,
    pub constants_created: usize,
    pub variables_examined: usize,
    pub constants_discovered: usize,
    pub uses_replaced: usize,
    pub instructions_removed: usize,
    pub blocks_affected: usize,
    pub copies_eliminated: usize,
    pub blocks_examined: usize,
    pub blocks_removed: usize,
    pub blocks_merged: usize,
    pub branches_simplified: usize,
    pub jump_chains_removed: usize,
    pub duplicates_found: usize,
    pub eliminations_performed: usize,
    pub loops_analyzed: usize,
    pub loop_invariants_found: usize,
    pub instructions_hoisted: usize,
    pub preheaders_created: usize,
    pub calls_examined: usize,
    pub calls_inlined: usize,
    pub functions_skipped: usize,
    pub new_blocks_created: usize,
    pub new_variables_created: usize,
    pub allocations_analyzed: usize,
    pub stack_candidates: usize,
    pub heap_candidates: usize,
    pub escaping_values: usize,
    pub unknown_values: usize,
    pub retains_removed: usize,
    pub releases_removed: usize,
    pub pairs_eliminated: usize,
    pub stack_allocs_enabled: usize,
    pub time: Duration,
}

pub trait OptimizationPass {
    fn name(&self) -> &'static str;
    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats;
}

pub struct OptimizationPipeline {
    passes: Vec<Box<dyn OptimizationPass>>,
}

impl Default for OptimizationPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl OptimizationPipeline {
    pub fn new() -> Self {
        Self { passes: Vec::new() }
    }

    pub fn add_pass(&mut self, pass: Box<dyn OptimizationPass>) {
        self.passes.push(pass);
    }

    pub fn optimize(&mut self, mut program: SsaProgram) -> OptimizedSsaProgram {
        let verbose = std::env::var("SALIVO_VERBOSE").is_ok();
        for pass in &mut self.passes {
            if verbose {
                eprintln!("-->[OPT] Running pass: {}", pass.name());
            }
            let _stats = pass.run(&mut program);
        }

        // Restore Reverse Post-Order for backend instruction lowering
        for func in &mut program.functions {
            func.reorder_blocks_rpo();
        }

        OptimizedSsaProgram { ssa: program }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir::{BasicBlockId, LocalId, MirConstant};
    use crate::ssa::{
        SsaBlock, SsaFunction, SsaInstruction, SsaOperand, SsaTerminator, SsaVariable,
        SsaVariableId,
    };
    use salivo_semantic::types::SemanticType;

    #[test]
    fn test_optimization_differential_validation() {
        let var0 = SsaVariable {
            id: SsaVariableId(0),
            original_local: LocalId(0),
            version: 0,
            ty: SemanticType::Int,
        };
        let var1 = SsaVariable {
            id: SsaVariableId(1),
            original_local: LocalId(1),
            version: 0,
            ty: SemanticType::Int,
        };

        // v1 = 10 + 20
        let const_inst = SsaInstruction::BinaryOp {
            target: SsaVariableId(1),
            op: crate::hir::HirBinaryOp::Add,
            left: SsaOperand::Constant(MirConstant::Int(10)),
            right: SsaOperand::Constant(MirConstant::Int(20)),
        };

        let block0 = SsaBlock {
            id: BasicBlockId(0),
            phi_nodes: vec![],
            instructions: vec![const_inst],
            terminator: SsaTerminator::Return(Some(SsaOperand::Variable(SsaVariableId(1)))),
        };

        let ssa_func = SsaFunction {
            name: "opt_test".to_string(),
            is_async: false,
            blocks: vec![block0],
            variables: vec![var0, var1],
            return_type: SemanticType::Int,
            param_count: 0,
            escape_analysis: None,
        };

        let unopt_program = SsaProgram {
            functions: vec![ssa_func.clone()],
        };

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(constant_folding::ConstantFolder));
        pipeline.add_pass(Box::new(dead_code_elimination::DeadCodeElimination));

        let opt_program = pipeline.optimize(unopt_program.clone());

        assert_eq!(
            opt_program.ssa.functions.len(),
            unopt_program.functions.len()
        );
        assert_eq!(
            opt_program.ssa.functions[0].name,
            unopt_program.functions[0].name
        );
        assert_eq!(
            opt_program.ssa.functions[0].return_type,
            unopt_program.functions[0].return_type
        );
    }
}
