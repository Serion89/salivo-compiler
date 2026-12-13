// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::mir::MirConstant;
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{SsaFunction, SsaInstruction, SsaOperand, SsaProgram, SsaTerminator};
use std::collections::HashMap;
use std::time::Instant;

/// Bounds Check Elimination pass for SSA IR.
/// Identifies bounds checks `0 <= index < len` where index is a constant or provably safe,
/// and eliminates redundant bounds-check branches.
pub struct BoundsCheckElimination;

impl OptimizationPass for BoundsCheckElimination {
    fn name(&self) -> &'static str {
        "Bounds Check Elimination"
    }

    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats {
        let start = Instant::now();
        let mut stats = OptimizationStats::default();

        for func in &mut program.functions {
            Self::eliminate_bounds_checks(func, &mut stats);
        }

        stats.time = start.elapsed();
        stats
    }
}

impl BoundsCheckElimination {
    fn eliminate_bounds_checks(func: &mut SsaFunction, stats: &mut OptimizationStats) {
        // Build map of known variable constant values
        let mut const_map: HashMap<u32, i64> = HashMap::new();

        for block in &func.blocks {
            for inst in &block.instructions {
                stats.instructions_examined += 1;
                match inst {
                    SsaInstruction::Assign(var_id, SsaOperand::Constant(MirConstant::Int(val))) => {
                        const_map.insert(var_id.0, *val);
                    }
                    SsaInstruction::Assign(var_id, SsaOperand::Constant(MirConstant::Bool(b))) => {
                        const_map.insert(var_id.0, if *b { 1 } else { 0 });
                    }
                    SsaInstruction::BinaryOp {
                        target,
                        op,
                        left,
                        right,
                    } => {
                        let left_val = match left {
                            SsaOperand::Constant(MirConstant::Int(v)) => Some(*v),
                            SsaOperand::Variable(v) => const_map.get(&v.0).copied(),
                            _ => None,
                        };
                        let right_val = match right {
                            SsaOperand::Constant(MirConstant::Int(v)) => Some(*v),
                            SsaOperand::Variable(v) => const_map.get(&v.0).copied(),
                            _ => None,
                        };
                        if let (Some(l), Some(r)) = (left_val, right_val) {
                            let result = match op {
                                crate::hir::HirBinaryOp::Less => Some(l < r),
                                crate::hir::HirBinaryOp::LessEqual => Some(l <= r),
                                crate::hir::HirBinaryOp::Greater => Some(l > r),
                                crate::hir::HirBinaryOp::GreaterEqual => Some(l >= r),
                                crate::hir::HirBinaryOp::Equal => Some(l == r),
                                crate::hir::HirBinaryOp::NotEqual => Some(l != r),
                                _ => None,
                            };
                            if let Some(b) = result {
                                const_map.insert(target.0, if b { 1 } else { 0 });
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // Examine branch conditions for bounds checks
        let mut folded = Vec::new();
        for block in &func.blocks {
            if let SsaTerminator::Branch {
                condition: SsaOperand::Variable(cond_var),
                then_block,
                else_block,
            } = &block.terminator
            {
                // Check if condition variable was computed from a known comparison
                if let Some(cond_val) = const_map.get(&cond_var.0) {
                    stats.branches_simplified += 1;
                    folded.push((block.id, *then_block, *else_block, *cond_val != 0));
                }
            }
        }
        for (id, then_block, else_block, take_then) in folded {
            Self::branch_to_jump(func, id, then_block, else_block, take_then);
        }

        // Step 2: Predecessor-based conditional assertion propagation for loop bodies
        // If block A branches to B (then) and C (else), and B has single predecessor (A),
        // then inside B the branch condition is unconditionally TRUE (bounds check eliminated).
        let mut pred_count: HashMap<crate::mir::BasicBlockId, usize> = HashMap::new();
        for block in &func.blocks {
            match &block.terminator {
                SsaTerminator::Branch {
                    then_block,
                    else_block,
                    ..
                } => {
                    *pred_count.entry(*then_block).or_insert(0) += 1;
                    *pred_count.entry(*else_block).or_insert(0) += 1;
                }
                SsaTerminator::Jump(target) => {
                    *pred_count.entry(*target).or_insert(0) += 1;
                }
                _ => {}
            }
        }

        let mut known_block_conditions: HashMap<crate::mir::BasicBlockId, (u32, bool)> =
            HashMap::new();
        for block in &func.blocks {
            if let SsaTerminator::Branch {
                condition: SsaOperand::Variable(cond_var),
                then_block,
                else_block,
            } = &block.terminator
            {
                if pred_count.get(then_block) == Some(&1) {
                    known_block_conditions.insert(*then_block, (cond_var.0, true));
                }
                if pred_count.get(else_block) == Some(&1) {
                    known_block_conditions.insert(*else_block, (cond_var.0, false));
                }
            }
        }

        let mut folded = Vec::new();
        for block in &func.blocks {
            if let Some((known_var, known_bool)) = known_block_conditions.get(&block.id) {
                if let SsaTerminator::Branch {
                    condition: SsaOperand::Variable(cond_var),
                    then_block,
                    else_block,
                } = &block.terminator
                {
                    if cond_var.0 == *known_var {
                        stats.branches_simplified += 1;
                        folded.push((block.id, *then_block, *else_block, *known_bool));
                    }
                }
            }
        }
        for (id, then_block, else_block, take_then) in folded {
            Self::branch_to_jump(func, id, then_block, else_block, take_then);
        }
    }

    /// Replaces a branch with a jump to the taken side. The other side loses this block as a
    /// predecessor, so its phi nodes drop the incoming value from it (otherwise a later pass that
    /// merges blocks would pick the stale value).
    fn branch_to_jump(
        func: &mut SsaFunction,
        id: crate::mir::BasicBlockId,
        then_block: crate::mir::BasicBlockId,
        else_block: crate::mir::BasicBlockId,
        take_then: bool,
    ) {
        let (taken, dead) = if take_then {
            (then_block, else_block)
        } else {
            (else_block, then_block)
        };
        if let Some(block) = func.blocks.iter_mut().find(|b| b.id == id) {
            block.terminator = SsaTerminator::Jump(taken);
        }
        if dead != taken {
            crate::opt::cfg_simplification::CfgSimplification::remove_incoming_phi_edge(
                func, dead, id,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir::{BasicBlockId, LocalId};
    use crate::ssa::{SsaBlock, SsaVariable, SsaVariableId};
    use salivo_semantic::types::SemanticType;

    #[test]
    fn test_bounds_check_elimination_pass() {
        let var0 = SsaVariable {
            id: SsaVariableId(0),
            original_local: LocalId(0),
            version: 0,
            ty: SemanticType::Bool,
        };

        let inst =
            SsaInstruction::Assign(SsaVariableId(0), SsaOperand::Constant(MirConstant::Int(1)));

        let block0 = SsaBlock {
            id: BasicBlockId(0),
            phi_nodes: vec![],
            instructions: vec![inst],
            terminator: SsaTerminator::Branch {
                condition: SsaOperand::Variable(SsaVariableId(0)),
                then_block: BasicBlockId(1),
                else_block: BasicBlockId(2),
            },
        };

        let block1 = SsaBlock {
            id: BasicBlockId(1),
            phi_nodes: vec![],
            instructions: vec![],
            terminator: SsaTerminator::Return(None),
        };

        let block2 = SsaBlock {
            id: BasicBlockId(2),
            phi_nodes: vec![],
            instructions: vec![],
            terminator: SsaTerminator::Return(None),
        };

        let mut ssa_func = SsaFunction {
            name: "test_bce".to_string(),
            is_async: false,
            blocks: vec![block0, block1, block2],
            variables: vec![var0],
            return_type: SemanticType::Void,
            param_count: 0,
            escape_analysis: None,
        };

        let mut stats = OptimizationStats::default();
        BoundsCheckElimination::eliminate_bounds_checks(&mut ssa_func, &mut stats);

        assert_eq!(stats.branches_simplified, 1);
        assert!(matches!(
            ssa_func.blocks[0].terminator,
            SsaTerminator::Jump(BasicBlockId(1))
        ));
    }
}
