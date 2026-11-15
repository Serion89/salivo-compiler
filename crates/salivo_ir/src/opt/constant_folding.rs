// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::hir::{HirBinaryOp, HirUnaryOp};
use crate::mir::MirConstant;
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{SsaFunction, SsaInstruction, SsaOperand, SsaProgram};
use std::time::Instant;

pub struct ConstantFolder;

impl OptimizationPass for ConstantFolder {
    fn name(&self) -> &'static str {
        "Constant Folding"
    }

    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats {
        let start = Instant::now();
        let mut stats = OptimizationStats::default();

        // We process each function individually
        for func in &mut program.functions {
            Self::fold_function(func, &mut stats);
        }

        stats.time = start.elapsed();
        stats
    }
}

impl ConstantFolder {
    fn fold_function(func: &mut SsaFunction, stats: &mut OptimizationStats) {
        // Since we are in SSA form, we can simply propagate constants as we find them.
        // If an instruction is folded into a constant, we record that value.
        // We do not replace the use sites (that's Constant Propagation).
        // We ONLY replace the instruction itself with an Assignment to the constant.

        // let mut constant_values: HashMap<u32, MirConstant> = HashMap::new();

        for block in &mut func.blocks {
            for inst in &mut block.instructions {
                stats.instructions_examined += 1;

                if let Some((target, new_constant)) = Self::try_fold(inst) {
                    stats.expressions_folded += 1;
                    stats.constants_created += 1;

                    // Update the instruction to just be a simple assignment of the constant
                    *inst =
                        SsaInstruction::Assign(target, SsaOperand::Constant(new_constant.clone()));

                    // Track this constant so later instructions in this block (or downstream if we propagated, but we don't)
                    // Wait, the instructions say "Do NOT implement Constant Propagation".
                    // That means we ONLY fold expressions whose operands are *already* constants in the IR.
                    // For example, if the MIR contains `a = add 1, 2`, we fold it.
                    // But if it's `a = 1; b = 2; c = add a, b`, we do NOT fold it unless we do constant propagation.
                    // Let's strictly only fold if the *operands* in the `SsaInstruction` are `SsaOperand::Constant`.
                    // We will NOT use a hashmap to track variables.
                }
            }
        }
    }

    fn try_fold(inst: &SsaInstruction) -> Option<(crate::ssa::SsaVariableId, MirConstant)> {
        match inst {
            SsaInstruction::BinaryOp {
                target,
                op,
                left,
                right,
            } => {
                if let (SsaOperand::Constant(l_c), SsaOperand::Constant(r_c)) = (left, right) {
                    Self::fold_binary(*op, l_c, r_c).map(|c| (*target, c))
                } else {
                    None
                }
            }
            SsaInstruction::UnaryOp { target, op, right } => {
                if let SsaOperand::Constant(r_c) = right {
                    Self::fold_unary(*op, r_c).map(|c| (*target, c))
                } else {
                    None
                }
            }

            SsaInstruction::Format { target, segments } => {
                let mut full_str = String::new();
                for seg in segments {
                    if let crate::ssa::SsaFormatSegment::Literal(s) = seg {
                        full_str.push_str(s);
                    } else {
                        return None;
                    }
                }
                Some((*target, MirConstant::String(full_str)))
            }
            _ => None,
        }
    }

    fn fold_binary(
        op: HirBinaryOp,
        left: &MirConstant,
        right: &MirConstant,
    ) -> Option<MirConstant> {
        match (left, right) {
            (MirConstant::Int(l), MirConstant::Int(r)) => match op {
                HirBinaryOp::Add => l.checked_add(*r).map(MirConstant::Int),
                HirBinaryOp::Sub => l.checked_sub(*r).map(MirConstant::Int),
                HirBinaryOp::Mul => l.checked_mul(*r).map(MirConstant::Int),
                HirBinaryOp::Div => {
                    if *r == 0 {
                        None
                    } else {
                        l.checked_div(*r).map(MirConstant::Int)
                    }
                }
                HirBinaryOp::Mod => {
                    if *r == 0 {
                        None
                    } else {
                        l.checked_rem(*r).map(MirConstant::Int)
                    }
                }
                HirBinaryOp::Equal => Some(MirConstant::Bool(l == r)),
                HirBinaryOp::NotEqual => Some(MirConstant::Bool(l != r)),
                HirBinaryOp::Less => Some(MirConstant::Bool(l < r)),
                HirBinaryOp::LessEqual => Some(MirConstant::Bool(l <= r)),
                HirBinaryOp::Greater => Some(MirConstant::Bool(l > r)),
                HirBinaryOp::GreaterEqual => Some(MirConstant::Bool(l >= r)),
                HirBinaryOp::BitOr => Some(MirConstant::Int(l | r)),
                HirBinaryOp::BitXor => Some(MirConstant::Int(l ^ r)),
                HirBinaryOp::BitAnd => Some(MirConstant::Int(l & r)),
                HirBinaryOp::Shl => {
                    if *r >= 0 && *r < 64 {
                        Some(MirConstant::Int(l << r))
                    } else {
                        None
                    }
                }
                HirBinaryOp::Shr => {
                    if *r >= 0 && *r < 64 {
                        Some(MirConstant::Int(l >> r))
                    } else {
                        None
                    }
                }
                _ => None,
            },
            (MirConstant::Float(l), MirConstant::Float(r)) => match op {
                HirBinaryOp::Add => Some(MirConstant::Float(l + r)),
                HirBinaryOp::Sub => Some(MirConstant::Float(l - r)),
                HirBinaryOp::Mul => Some(MirConstant::Float(l * r)),
                HirBinaryOp::Div => {
                    if *r == 0.0 {
                        None
                    } else {
                        Some(MirConstant::Float(l / r))
                    }
                }
                HirBinaryOp::Equal => Some(MirConstant::Bool(l == r)),
                HirBinaryOp::NotEqual => Some(MirConstant::Bool(l != r)),
                HirBinaryOp::Less => Some(MirConstant::Bool(l < r)),
                HirBinaryOp::LessEqual => Some(MirConstant::Bool(l <= r)),
                HirBinaryOp::Greater => Some(MirConstant::Bool(l > r)),
                HirBinaryOp::GreaterEqual => Some(MirConstant::Bool(l >= r)),
                _ => None,
            },
            (MirConstant::Bool(l), MirConstant::Bool(r)) => match op {
                HirBinaryOp::And => Some(MirConstant::Bool(*l && *r)),
                HirBinaryOp::Or => Some(MirConstant::Bool(*l || *r)),
                HirBinaryOp::BitAnd => Some(MirConstant::Bool(*l && *r)),
                HirBinaryOp::BitOr => Some(MirConstant::Bool(*l || *r)),
                HirBinaryOp::BitXor => Some(MirConstant::Bool(*l ^ *r)),
                HirBinaryOp::Equal => Some(MirConstant::Bool(l == r)),
                HirBinaryOp::NotEqual => Some(MirConstant::Bool(l != r)),
                _ => None,
            },
            (MirConstant::Char(l), MirConstant::Char(r)) => match op {
                HirBinaryOp::Equal => Some(MirConstant::Bool(l == r)),
                HirBinaryOp::NotEqual => Some(MirConstant::Bool(l != r)),
                HirBinaryOp::Less => Some(MirConstant::Bool(l < r)),
                HirBinaryOp::LessEqual => Some(MirConstant::Bool(l <= r)),
                HirBinaryOp::Greater => Some(MirConstant::Bool(l > r)),
                HirBinaryOp::GreaterEqual => Some(MirConstant::Bool(l >= r)),
                _ => None,
            },
            (MirConstant::String(l), MirConstant::String(r)) => match op {
                HirBinaryOp::Add => {
                    let mut new_str = l.clone();
                    new_str.push_str(r);
                    Some(MirConstant::String(new_str))
                }
                HirBinaryOp::Equal => Some(MirConstant::Bool(l == r)),
                HirBinaryOp::NotEqual => Some(MirConstant::Bool(l != r)),
                _ => None,
            },
            _ => None,
        }
    }

    fn fold_unary(op: HirUnaryOp, right: &MirConstant) -> Option<MirConstant> {
        match (op, right) {
            (HirUnaryOp::Negate, MirConstant::Int(v)) => v.checked_neg().map(MirConstant::Int),
            (HirUnaryOp::BitNot, MirConstant::Int(v)) => Some(MirConstant::Int(!v)),
            (HirUnaryOp::Negate, MirConstant::Float(v)) => Some(MirConstant::Float(-v)),
            (HirUnaryOp::Not, MirConstant::Bool(v)) => Some(MirConstant::Bool(!v)),
            _ => None,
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
    use crate::ssa::SsaProgram;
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
    fn test_constant_folding_arithmetic() {
        // Salivo frontend likely folds 10 + 20 in AST or HIR, but let's assume it reached MIR as an operation.
        // To force MIR to have operands as constants, we might need to rely on the HIR lowering leaving it alone,
        // which it currently does (Salivo semantic analyzer doesn't fold AST).
        let ssa = compile_to_ssa(
            r#"
            func main() -> int {
                int x = 10 + 20;
                return x;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(ConstantFolder));

        let opt_ssa = pipeline.optimize(ssa).ssa;

        // Find the block and the assignment
        let block = &opt_ssa.functions[0].blocks[0];

        // The first instruction was likely a binary op. It should now be an assignment of 30.
        // It might be the first instruction.
        let mut folded = false;
        for inst in &block.instructions {
            if let SsaInstruction::Assign(_, SsaOperand::Constant(MirConstant::Int(30))) = inst {
                folded = true;
            }
        }

        assert!(
            folded,
            "Expected constant folded instruction 'Assign(..., Int(30))'"
        );
    }

    #[test]
    fn test_constant_folding_div_by_zero() {
        let ssa = compile_to_ssa(
            r#"
            func bad() -> int {
                int x = 10 / 0;
                return x;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(ConstantFolder));

        let opt_ssa = pipeline.optimize(ssa).ssa;

        // It should NOT fold division by zero
        let block = &opt_ssa.functions[0].blocks[0];
        let mut folded = false;
        for inst in &block.instructions {
            if let SsaInstruction::Assign(_, SsaOperand::Constant(_)) = inst {
                folded = true;
            }
        }

        // It should remain a BinaryOp
        assert!(!folded, "Expected division by zero to NOT fold");
    }
}
