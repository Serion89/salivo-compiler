// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::cfg::ControlFlowGraph;
use crate::dom_frontier::DominanceFrontier;
use crate::mir::{BasicBlockId, Instruction, LocalId, MirFunction};
use std::collections::{HashMap, HashSet};

/// Represents an unresolved Phi Node inserted during the SSA Phi Placement phase.
/// At this stage, it only knows which original variable it represents and which
/// blocks it merges control flow from. The actual SSA variable renaming (subscripts)
/// happens in a later phase.
#[derive(Debug, Clone)]
pub struct PhiNode {
    /// The original MIR local variable that needs to be merged.
    pub variable: LocalId,
    /// The predecessor blocks whose paths merge into this Phi node.
    pub incoming_blocks: Vec<BasicBlockId>,
}

/// Contains the mapping of Basic Blocks to the Phi Nodes they require.
#[derive(Debug, Clone)]
pub struct PhiPlacement {
    /// Maps a BasicBlockId to its list of required Phi nodes.
    pub placements: HashMap<BasicBlockId, Vec<PhiNode>>,
}

impl PhiPlacement {
    /// Executes the standard Cytron Work-list algorithm for Phi Node placement.
    /// This algorithm guarantees minimal and correct placement of Phi nodes.
    pub fn build(
        cfg: &ControlFlowGraph,
        dom_frontier: &DominanceFrontier,
        func: &MirFunction,
    ) -> Result<Self, String> {
        let mut defs: HashMap<LocalId, HashSet<BasicBlockId>> = HashMap::new();

        // 0. Parameters are defined at the entry block
        for i in 0..func.param_count {
            defs.entry(LocalId(i)).or_default().insert(BasicBlockId(0));
        }

        // 1. Gather all definition sites for every variable
        for block in &func.blocks {
            for inst in &block.instructions {
                let target = match inst {
                    Instruction::Assign(target, _) => Some(*target),
                    Instruction::BinaryOp { target, .. } => Some(*target),
                    Instruction::UnaryOp { target, .. } => Some(*target),
                    Instruction::Call {
                        target: Some(target),
                        ..
                    } => Some(*target),
                    Instruction::Call { target: None, .. } => None,
                    Instruction::Tuple { target, .. } => Some(*target),
                    Instruction::Struct { target, .. } => Some(*target),
                    Instruction::Enum { target, .. } => Some(*target),
                    Instruction::FieldAccess { target, .. } => Some(*target),
                    Instruction::Discriminant { target, .. } => Some(*target),
                    Instruction::DiscriminantTest { target, .. } => Some(*target),
                    Instruction::VariantPayload { target, .. } => Some(*target),
                    Instruction::TupleExtract { target, .. } => Some(*target),
                    Instruction::Await { target, .. } => Some(*target),
                    Instruction::Suspend { .. } | Instruction::Resume { .. } => None,
                    Instruction::FieldAssign { .. } => None,
                    Instruction::LoadGlobal { target, .. } => Some(*target),
                    Instruction::StoreGlobal(_, _) => None,

                    Instruction::Format { target, .. } => Some(*target),
                };

                if let Some(t) = target {
                    defs.entry(t).or_default().insert(block.id);
                }
            }
        }

        let mut placements: HashMap<BasicBlockId, Vec<PhiNode>> = HashMap::new();

        // 2. Cytron's Phi Placement Algorithm
        // For each variable V, we propagate its definition sites through the dominance frontiers.
        let mut sorted_defs: Vec<_> = defs.iter().collect();
        sorted_defs.sort_by_key(|(v, _)| v.0);

        for (var, var_defs) in sorted_defs {
            if var_defs.len() <= 1 {
                continue;
            }

            // W: The work-list of blocks whose dominance frontiers need to be evaluated for V
            let mut worklist: Vec<BasicBlockId> = var_defs.iter().copied().collect();
            worklist.sort_by_key(|b| b.0);

            // F: The set of blocks where a Phi node for V has already been placed
            let mut has_phi: HashSet<BasicBlockId> = HashSet::new();

            // W_set: The set of blocks that have ever been added to the work-list for V
            let mut in_worklist: HashSet<BasicBlockId> = var_defs.iter().copied().collect();

            while let Some(x) = worklist.pop() {
                // For every block Y in the dominance frontier of X
                let mut df_blocks: Vec<BasicBlockId> = dom_frontier.iter(x).copied().collect();
                df_blocks.sort_by_key(|b| b.0);

                for &y in &df_blocks {
                    if !has_phi.contains(&y) {
                        // Place a Phi node for V in Y
                        // Because Y is in the dominance frontier of a definition of V,
                        // control flow merges at Y, meaning multiple definitions of V could reach Y.
                        let phi = PhiNode {
                            variable: *var,
                            incoming_blocks: cfg.blocks[&y].predecessors.clone(),
                        };
                        placements.entry(y).or_default().push(phi);
                        has_phi.insert(y);

                        // If Y itself wasn't in the work-list, we must add it because the new Phi node
                        // inside Y acts as a *new* definition site for V that might require its own
                        // propagated Phi nodes in Y's dominance frontier!
                        if !in_worklist.contains(&y) {
                            worklist.push(y);
                            in_worklist.insert(y);
                        }
                    }
                }
            }
        }

        for phis in placements.values_mut() {
            phis.sort_by_key(|p| p.variable.0);
        }

        // Sort the phi nodes in each block by variable ID to ensure deterministic output (crucial for testing and reliable binary emission)
        for phis in placements.values_mut() {
            phis.sort_by_key(|phi| phi.variable.0);
        }

        Ok(Self { placements })
    }

    /// Returns the slice of Phi Nodes assigned to the given block.
    pub fn phis_in_block(&self, block: BasicBlockId) -> &[PhiNode] {
        self.placements
            .get(&block)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::CfgBuilder;
    use crate::dom::DominatorTree;
    use crate::hir_lowering::HirLowering;
    use crate::mir_lowering::MirLowering;
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;
    use salivo_semantic::analyzer::SemanticAnalyzer;

    fn parse_and_build(
        source: &str,
    ) -> (
        ControlFlowGraph,
        DominanceFrontier,
        MirFunction,
        PhiPlacement,
    ) {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().unwrap();

        let analyzer = SemanticAnalyzer::new();
        let model = analyzer.analyze(&program).unwrap();

        let hir_lowering = HirLowering::new(&model);
        let hir = hir_lowering.lower(&program).unwrap();

        let mut mir_lowering = MirLowering::new();
        let mut mir = mir_lowering.lower(&hir).unwrap();

        let func = mir.functions.remove(0);
        let cfg = CfgBuilder::build(&func).unwrap();
        let dom = DominatorTree::build(&cfg).unwrap();
        let dom_frontier = DominanceFrontier::build(&cfg, &dom).unwrap();
        let placement = PhiPlacement::build(&cfg, &dom_frontier, &func).unwrap();

        (cfg, dom_frontier, func, placement)
    }

    #[test]
    fn test_linear_phi_placement() {
        let (_, _, _, placement) = parse_and_build(
            r#"
            func main() -> int {
                int x = 10;
                x = 20;
                x = 30;
                return x;
            }
        "#,
        );

        // Linear code has no join points, so no dominance frontiers, and thus ZERO phi nodes.
        assert!(placement.placements.is_empty());
    }

    #[test]
    fn test_if_else_phi_placement() {
        let (cfg, _, _, placement) = parse_and_build(
            r#"
            func test(bool cond) -> int {
                int x = 0;
                if (cond) {
                    x = 1;
                } else {
                    x = 2;
                }
                return x;
            }
        "#,
        );

        // Find the merge block (exit)
        let mut merge_block = None;
        for &block in &cfg.reverse_post_order() {
            if block != cfg.entry && cfg.blocks[&block].predecessors.len() > 1 {
                merge_block = Some(block);
            }
        }
        let merge = merge_block.unwrap();

        // The merge block should contain exactly one phi node (for 'x')
        let phis = placement.phis_in_block(merge);
        assert_eq!(phis.len(), 1);

        // The phi node should have 2 incoming blocks (the then-branch and the else-branch)
        assert_eq!(phis[0].incoming_blocks.len(), 2);
    }

    #[test]
    fn test_loop_phi_placement() {
        let (cfg, _, _func, placement) = parse_and_build(
            r#"
            func count() {
                int i = 0;
                while (i < 10) {
                    i = i + 1;
                }
            }
        "#,
        );

        // In a while loop, the condition block (header) merges control flow from the entry block and the latch (end of loop body).
        let mut header_block = None;
        for &block in &cfg.reverse_post_order() {
            if cfg.blocks[&block].predecessors.len() > 1 {
                header_block = Some(block);
            }
        }
        let header = header_block.unwrap();

        // The header block should contain a phi node for 'i' since it's defined before the loop and inside the loop.
        let phis = placement.phis_in_block(header);
        assert!(!phis.is_empty());

        // Verify 'i' actually gets a phi node
        // In Salivo MIR, variable 'i' is the first local (LocalId(0)) or second depending on if params exist.
        // It has 2 incoming blocks.
        assert_eq!(phis[0].incoming_blocks.len(), 2);
    }
}
