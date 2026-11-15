// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{
    SsaFunction, SsaInstruction, SsaOperand, SsaProgram, SsaTerminator, SsaVariableId,
};
use std::collections::HashSet;
use std::time::Instant;

pub struct DeadCodeElimination;

impl OptimizationPass for DeadCodeElimination {
    fn name(&self) -> &'static str {
        "Dead Code Elimination"
    }

    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats {
        let start = Instant::now();
        let mut stats = OptimizationStats::default();

        for func in &mut program.functions {
            Self::eliminate_in_function(func, &mut stats);
        }

        stats.time = start.elapsed();
        stats
    }
}

impl DeadCodeElimination {
    fn eliminate_in_function(func: &mut SsaFunction, stats: &mut OptimizationStats) {
        let mut changed = true;

        while changed {
            changed = false;

            // 1. Compute all used variables
            let mut used_vars: HashSet<SsaVariableId> = HashSet::new();

            for block in &func.blocks {
                // Uses in Terminators
                match &block.terminator {
                    SsaTerminator::Return(Some(SsaOperand::Variable(v))) => {
                        used_vars.insert(*v);
                    }
                    SsaTerminator::Branch {
                        condition: SsaOperand::Variable(v),
                        ..
                    } => {
                        used_vars.insert(*v);
                    }
                    _ => {}
                }

                // Uses in Phi nodes
                for phi in &block.phi_nodes {
                    for (_, operand) in &phi.incoming {
                        used_vars.insert(*operand);
                    }
                }

                // Uses in Instructions
                for inst in &block.instructions {
                    stats.instructions_examined += 1; // Technically examined per iteration, but fine for stats

                    let mut add_use = |op: &SsaOperand| {
                        if let SsaOperand::Variable(v) = op {
                            used_vars.insert(*v);
                        }
                    };

                    match inst {
                        SsaInstruction::Assign(_, op) => add_use(op),
                        SsaInstruction::BinaryOp { left, right, .. } => {
                            add_use(left);
                            add_use(right);
                        }
                        SsaInstruction::UnaryOp { right, .. } => add_use(right),
                        SsaInstruction::Call { args, .. } => {
                            for arg in args {
                                add_use(arg);
                            }
                        }
                        SsaInstruction::Tuple { elements, .. } => {
                            for elem in elements {
                                add_use(elem);
                            }
                        }
                        SsaInstruction::Struct { fields, .. } => {
                            for op in fields.values() {
                                add_use(op);
                            }
                        }
                        SsaInstruction::Enum { payload, .. } => {
                            if let Some(p) = payload {
                                match p {
                                    crate::ssa::SsaVariantPayload::Tuple(args) => {
                                        for arg in args {
                                            add_use(arg);
                                        }
                                    }
                                    crate::ssa::SsaVariantPayload::Struct(fields) => {
                                        for op in fields.values() {
                                            add_use(op);
                                        }
                                    }
                                }
                            }
                        }
                        SsaInstruction::FieldAccess { object, .. } => add_use(object),
                        SsaInstruction::Discriminant { object, .. } => add_use(object),
                        SsaInstruction::DiscriminantTest { object, .. } => add_use(object),
                        SsaInstruction::VariantPayload { object, .. } => add_use(object),
                        SsaInstruction::TupleExtract { object, .. } => add_use(object),
                        SsaInstruction::Await { future, .. } => add_use(future),
                        SsaInstruction::Suspend { state, .. } => add_use(state),
                        SsaInstruction::Resume { state, .. } => add_use(state),
                        SsaInstruction::FieldAssign { object, value, .. } => {
                            add_use(object);
                            add_use(value);
                        }
                        SsaInstruction::LoadGlobal { .. } => {}
                        SsaInstruction::StoreGlobal(_, value) => add_use(value),

                        SsaInstruction::Format { segments, .. } => {
                            for seg in segments {
                                match seg {
                                    crate::ssa::SsaFormatSegment::Literal(_) => {}
                                    crate::ssa::SsaFormatSegment::Display { operand, .. } => {
                                        add_use(operand)
                                    }
                                    crate::ssa::SsaFormatSegment::Debug { operand, .. } => {
                                        add_use(operand)
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 2. Remove dead instructions and phi nodes
            for block in &mut func.blocks {
                // Remove dead Phi nodes
                let original_phi_count = block.phi_nodes.len();
                block
                    .phi_nodes
                    .retain(|phi| used_vars.contains(&phi.target));
                let phis_removed = original_phi_count - block.phi_nodes.len();
                if phis_removed > 0 {
                    stats.instructions_removed += phis_removed; // Count phi nodes as instructions removed
                    changed = true;
                }

                // Remove dead instructions
                let original_inst_count = block.instructions.len();
                block.instructions.retain(|inst| {
                    if inst.has_side_effect() {
                        return true;
                    }

                    // For instructions without side effects, check if their target is used
                    let target = match inst {
                        SsaInstruction::Assign(t, _) => Some(*t),
                        SsaInstruction::BinaryOp { target, .. } => Some(*target),
                        SsaInstruction::UnaryOp { target, .. } => Some(*target),
                        SsaInstruction::Call { target, .. } => *target,
                        SsaInstruction::Tuple { target, .. } => Some(*target),
                        SsaInstruction::Struct { target, .. } => Some(*target),
                        SsaInstruction::Enum { target, .. } => Some(*target),
                        SsaInstruction::FieldAccess { target, .. } => Some(*target),
                        SsaInstruction::Discriminant { target, .. } => Some(*target),
                        SsaInstruction::DiscriminantTest { target, .. } => Some(*target),
                        SsaInstruction::VariantPayload { target, .. } => Some(*target),
                        SsaInstruction::TupleExtract { target, .. } => Some(*target),
                        SsaInstruction::Await { target, .. } => Some(*target),
                        SsaInstruction::Suspend { .. } | SsaInstruction::Resume { .. } => None,
                        SsaInstruction::FieldAssign { .. } => None,
                        SsaInstruction::LoadGlobal { target, .. } => Some(*target),
                        SsaInstruction::StoreGlobal(_, _) => None,

                        SsaInstruction::Format { target, .. } => Some(*target),
                    };

                    if let Some(t) = target {
                        used_vars.contains(&t)
                    } else {
                        // If an instruction has no target AND no side effects, it is completely dead
                        false
                    }
                });

                let insts_removed = original_inst_count - block.instructions.len();
                if insts_removed > 0 {
                    stats.instructions_removed += insts_removed;
                    stats.blocks_affected += 1;
                    changed = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::CfgBuilder;
    use crate::dom::DominatorTree;
    use crate::dom_frontier::DominanceFrontier;
    use crate::hir_lowering::HirLowering;
    use crate::mir_lowering::MirLowering;
    use crate::opt::OptimizationPipeline;
    use crate::phi::PhiPlacement;
    use crate::renamer::VariableRenamer;
    use crate::ssa_validator::SsaValidator;
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;
    use salivo_semantic::analyzer::SemanticAnalyzer;

    fn compile_to_ssa(source: &str) -> SsaProgram {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().unwrap();

        let analyzer = SemanticAnalyzer::new();
        let model = analyzer.analyze(&program).unwrap();

        let hir_lowering = HirLowering::new(&model);
        let hir = hir_lowering.lower(&program).unwrap();

        let mut mir_lowering = MirLowering::new();
        let mir = mir_lowering.lower(&hir).unwrap();

        let mut ssa_funcs = Vec::new();

        for func in mir.functions {
            let cfg = CfgBuilder::build(&func).unwrap();
            let dom = DominatorTree::build(&cfg).unwrap();
            let dom_frontier = DominanceFrontier::build(&cfg, &dom).unwrap();
            let placement = PhiPlacement::build(&cfg, &dom_frontier, &func).unwrap();

            let ssa_func = VariableRenamer::rename(&cfg, &dom, &placement, &func).unwrap();
            SsaValidator::validate(&ssa_func, &cfg).unwrap();

            ssa_funcs.push(ssa_func);
        }

        SsaProgram {
            functions: ssa_funcs,
        }
    }

    #[test]
    fn test_dead_code_elimination() {
        let ssa = compile_to_ssa(
            r#"
            func main() -> int {
                int a = 10;
                int b = 20; // Dead
                int c = a + 5;
                int d = b + 10; // Dead because it's unused
                return c;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(DeadCodeElimination));

        let opt_ssa = pipeline.optimize(ssa).ssa;
        let func = &opt_ssa.functions[0];

        // Count total instructions. We should only have `a = 10` and `c = a + 5`.
        // The return is a terminator.
        let mut inst_count = 0;
        for block in &func.blocks {
            inst_count += block.instructions.len();
        }

        assert_eq!(
            inst_count, 3,
            "Expected exactly 3 instructions remaining (a=10, t1=5, c=a+t1), got {}",
            inst_count
        );
    }
}
