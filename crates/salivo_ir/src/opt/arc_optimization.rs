// SPDX-License-Identifier: FSL-1.1-Apache-2.0
/// Automatic Reference Counting (ARC) Optimization for Salivo's SSA IR.
///
/// This pass optimizes reference counting operations (`retain` and `release`) using metadata
/// computed by the Escape Analysis pass.
///
/// # Optimization Passes
///
/// 1. **Stack Allocation ARC Elision**:
///    If an object is proven to be non-escaping (`NoEscape` or `Local`), its lifetime is strictly
///    bound to the current stack frame. All `retain` and `release` calls on non-escaping variables
///    are completely removed.
///
/// 2. **Retain-Release Pair Elimination**:
///    If a `retain(v)` is followed by a `release(v)` for the same variable `v` within the same
///    basic block (with no intervening side-effecting operations or reassignments of `v`), both
///    operations cancel each other out and are removed.
///
/// 3. **Redundant Retain Cleanup**:
///    Eliminates consecutive duplicate `retain(v)` instructions on the same variable without intervening uses.
use crate::opt::escape_analysis::{EscapeAnalysis, EscapeState};
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{SsaFunction, SsaInstruction, SsaOperand, SsaProgram};
use std::time::Instant;

pub struct ArcOptimization;

impl OptimizationPass for ArcOptimization {
    fn name(&self) -> &'static str {
        "ARC Optimization"
    }

    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats {
        let start = Instant::now();
        let mut stats = OptimizationStats::default();

        for func in &mut program.functions {
            Self::optimize_function(func, &mut stats);
        }

        stats.time = start.elapsed();
        stats
    }
}

impl ArcOptimization {
    fn optimize_function(func: &mut SsaFunction, stats: &mut OptimizationStats) {
        // Ensure Escape Analysis metadata is present; fallback to analyzing if None
        let escape_states = if let Some(ref res) = func.escape_analysis {
            res.variable_states.clone()
        } else {
            // Run analysis fallback
            let res = EscapeAnalysis::analyze_function(func);
            res.variable_states
        };

        for block in &mut func.blocks {
            stats.blocks_examined += 1;
            stats.instructions_examined += block.instructions.len();

            // --- Step 1: Stack Allocation ARC Elision ---
            // Remove retain/release calls on non-escaping variables
            let mut i = 0;
            while i < block.instructions.len() {
                let remove = match &block.instructions[i] {
                    SsaInstruction::Call { callee, args, .. } => {
                        if Self::is_retain_call(callee) && args.len() == 1 {
                            if let SsaOperand::Variable(v) = &args[0] {
                                let state = escape_states
                                    .get(v)
                                    .copied()
                                    .unwrap_or(EscapeState::Unknown);
                                if state.is_non_escaping() {
                                    stats.retains_removed += 1;
                                    stats.stack_allocs_enabled += 1;
                                    stats.instructions_removed += 1;
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        } else if Self::is_release_call(callee) && args.len() == 1 {
                            if let SsaOperand::Variable(v) = &args[0] {
                                let state = escape_states
                                    .get(v)
                                    .copied()
                                    .unwrap_or(EscapeState::Unknown);
                                if state.is_non_escaping() {
                                    stats.releases_removed += 1;
                                    stats.stack_allocs_enabled += 1;
                                    stats.instructions_removed += 1;
                                    true
                                } else {
                                    false
                                }
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    }
                    _ => false,
                };

                if remove {
                    block.instructions.remove(i);
                } else {
                    i += 1;
                }
            }

            // --- Step 2: Retain-Release Pair Elimination within Block ---
            let mut i = 0;
            while i < block.instructions.len() {
                if let SsaInstruction::Call { callee, args, .. } = &block.instructions[i] {
                    if Self::is_retain_call(callee) && args.len() == 1 {
                        if let SsaOperand::Variable(retain_var) = args[0] {
                            // Search forward for matching release(retain_var)
                            let mut target_release_idx = None;
                            for j in (i + 1)..block.instructions.len() {
                                match &block.instructions[j] {
                                    SsaInstruction::Call {
                                        callee: rel_callee,
                                        args: rel_args,
                                        ..
                                    } => {
                                        if Self::is_release_call(rel_callee) && rel_args.len() == 1
                                        {
                                            if let SsaOperand::Variable(rel_var) = rel_args[0] {
                                                if rel_var == retain_var {
                                                    target_release_idx = Some(j);
                                                    break;
                                                }
                                            }
                                        }
                                        // If there's an intervening call that isn't retain/release, stop searching
                                        if !Self::is_retain_call(rel_callee)
                                            && !Self::is_release_call(rel_callee)
                                        {
                                            break;
                                        }
                                    }
                                    SsaInstruction::Assign(target, _) if *target == retain_var => {
                                        break; // Reassigned
                                    }
                                    _ => {}
                                }
                            }

                            if let Some(rel_idx) = target_release_idx {
                                // Remove both release (higher index) and retain (lower index)
                                block.instructions.remove(rel_idx);
                                block.instructions.remove(i);
                                stats.pairs_eliminated += 1;
                                stats.retains_removed += 1;
                                stats.releases_removed += 1;
                                stats.instructions_removed += 2;
                                continue;
                            }
                        }
                    }
                }
                i += 1;
            }

            // --- Step 3: Redundant Consecutive Retain Cleanup ---
            let mut i = 0;
            while i + 1 < block.instructions.len() {
                let mut is_dup = false;
                if let SsaInstruction::Call {
                    callee: c1,
                    args: a1,
                    ..
                } = &block.instructions[i]
                {
                    if Self::is_retain_call(c1) && a1.len() == 1 {
                        if let SsaInstruction::Call {
                            callee: c2,
                            args: a2,
                            ..
                        } = &block.instructions[i + 1]
                        {
                            if Self::is_retain_call(c2) && a2.len() == 1 && a1[0] == a2[0] {
                                is_dup = true;
                            }
                        }
                    }
                }

                if is_dup {
                    block.instructions.remove(i + 1);
                    stats.retains_removed += 1;
                    stats.instructions_removed += 1;
                } else {
                    i += 1;
                }
            }
        }
    }

    fn is_retain_call(callee: &str) -> bool {
        callee == "arc_retain"
            || callee == "retain"
            || callee == "salivo_arc_retain"
            || callee == "salivo_retain"
            || callee == "rt_arc_retain"
            || callee.ends_with(".retain")
            || callee.ends_with(".arc_retain")
    }

    fn is_release_call(callee: &str) -> bool {
        callee == "arc_release"
            || callee == "release"
            || callee == "salivo_arc_release"
            || callee == "salivo_release"
            || callee == "rt_arc_release"
            || callee.ends_with(".release")
            || callee.ends_with(".arc_release")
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
    use crate::opt::escape_analysis::EscapeAnalysis;
    use crate::opt::OptimizationPipeline;
    use crate::phi::PhiPlacement;
    use crate::renamer::VariableRenamer;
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
            ssa_funcs.push(ssa_func);
        }

        SsaProgram {
            functions: ssa_funcs,
        }
    }

    #[test]
    fn test_arc_stack_elision() {
        let mut ssa = compile_to_ssa(
            r#"
            func main() -> int {
                int a = 5;
                int b = a + 1;
                return b;
            }
        "#,
        );

        // Manually inject retain and release on variable a (which is NoEscape)
        let func = &mut ssa.functions[0];
        let var_a = func.variables[0].id;
        func.blocks[0].instructions.insert(
            0,
            SsaInstruction::Call {
                target: None,
                callee: "arc_retain".to_string(),
                args: vec![SsaOperand::Variable(var_a)],
            },
        );
        func.blocks[0].instructions.push(SsaInstruction::Call {
            target: None,
            callee: "arc_release".to_string(),
            args: vec![SsaOperand::Variable(var_a)],
        });

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(EscapeAnalysis));
        pipeline.add_pass(Box::new(ArcOptimization));
        let opt = pipeline.optimize(ssa).ssa;

        let opt_func = &opt.functions[0];
        let mut has_retain_or_release = false;
        for inst in &opt_func.blocks[0].instructions {
            if let SsaInstruction::Call { callee, .. } = inst {
                if callee == "arc_retain" || callee == "arc_release" {
                    has_retain_or_release = true;
                }
            }
        }

        assert!(
            !has_retain_or_release,
            "Retain/Release calls on stack-allocated objects should be elided!"
        );
    }

    #[test]
    fn test_arc_pair_elimination() {
        let mut ssa = compile_to_ssa(
            r#"
            func foo(int x) -> int {
                return x;
            }
        "#,
        );

        // Inject retain(x) and release(x) on an escaping parameter variable x
        let func = &mut ssa.functions[0];
        let var_x = func.variables[0].id;
        func.blocks[0].instructions.insert(
            0,
            SsaInstruction::Call {
                target: None,
                callee: "retain".to_string(),
                args: vec![SsaOperand::Variable(var_x)],
            },
        );
        func.blocks[0].instructions.insert(
            1,
            SsaInstruction::Call {
                target: None,
                callee: "release".to_string(),
                args: vec![SsaOperand::Variable(var_x)],
            },
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(EscapeAnalysis));
        pipeline.add_pass(Box::new(ArcOptimization));
        let opt = pipeline.optimize(ssa).ssa;

        let opt_func = &opt.functions[0];
        let mut retain_release_count = 0;
        for inst in &opt_func.blocks[0].instructions {
            if let SsaInstruction::Call { callee, .. } = inst {
                if callee == "retain" || callee == "release" {
                    retain_release_count += 1;
                }
            }
        }

        assert_eq!(
            retain_release_count, 0,
            "Retain-release pair should be eliminated!"
        );
    }
}
