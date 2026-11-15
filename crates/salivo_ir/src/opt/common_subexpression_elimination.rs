// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::hir::{HirBinaryOp, HirUnaryOp};
use crate::mir::MirConstant;
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{SsaFunction, SsaInstruction, SsaOperand, SsaProgram, SsaVariableId};
use std::collections::HashMap;
use std::time::Instant;

pub struct CommonSubexpressionElimination;

impl OptimizationPass for CommonSubexpressionElimination {
    fn name(&self) -> &'static str {
        "Common Subexpression Elimination"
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

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum HashableConstant {
    Int(i64),
    Float(u64), // f64::to_bits()
    Bool(bool),
    Char(char),
    String(String),
}

impl From<&MirConstant> for HashableConstant {
    fn from(c: &MirConstant) -> Self {
        match c {
            MirConstant::Int(i) => HashableConstant::Int(*i),
            MirConstant::Float(f) => HashableConstant::Float(f.to_bits()),
            MirConstant::Bool(b) => HashableConstant::Bool(*b),
            MirConstant::Char(c) => HashableConstant::Char(*c),
            MirConstant::String(s) => HashableConstant::String(s.clone()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum HashableOperand {
    Variable(SsaVariableId),
    Constant(HashableConstant),
}

impl From<&SsaOperand> for HashableOperand {
    fn from(op: &SsaOperand) -> Self {
        match op {
            SsaOperand::Variable(v) => HashableOperand::Variable(*v),
            SsaOperand::Constant(c) => HashableOperand::Constant(HashableConstant::from(c)),
        }
    }
}

impl PartialOrd for HashableOperand {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for HashableOperand {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        // Just establish some deterministic ordering for commutative normalization
        match (self, other) {
            (HashableOperand::Variable(v1), HashableOperand::Variable(v2)) => v1.0.cmp(&v2.0),
            (HashableOperand::Variable(_), HashableOperand::Constant(_)) => {
                std::cmp::Ordering::Less
            }
            (HashableOperand::Constant(_), HashableOperand::Variable(_)) => {
                std::cmp::Ordering::Greater
            }
            (HashableOperand::Constant(c1), HashableOperand::Constant(c2)) => {
                // Not perfectly robust, but sufficient for CSE normalization.
                // Normally we'd do a full match, but it's easier to just compare their debug strings if they differ in type.
                let s1 = format!("{:?}", c1);
                let s2 = format!("{:?}", c2);
                s1.cmp(&s2)
            }
        }
    }
}

fn binop_to_u8(op: HirBinaryOp) -> u8 {
    match op {
        HirBinaryOp::Add => 0,
        HirBinaryOp::Sub => 1,
        HirBinaryOp::Mul => 2,
        HirBinaryOp::Div => 3,
        HirBinaryOp::Mod => 4,
        HirBinaryOp::Equal => 5,
        HirBinaryOp::NotEqual => 6,
        HirBinaryOp::Greater => 7,
        HirBinaryOp::Less => 8,
        HirBinaryOp::GreaterEqual => 9,
        HirBinaryOp::LessEqual => 10,
        HirBinaryOp::And => 11,
        HirBinaryOp::Or => 12,
        HirBinaryOp::BitOr => 13,
        HirBinaryOp::BitXor => 14,
        HirBinaryOp::BitAnd => 15,
        HirBinaryOp::Shl => 16,
        HirBinaryOp::Shr => 17,
    }
}

fn unary_to_u8(op: HirUnaryOp) -> u8 {
    match op {
        HirUnaryOp::Negate => 0,
        HirUnaryOp::Not => 1,
        HirUnaryOp::BitNot => 2,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum ExpressionKey {
    BinaryOp(u8, HashableOperand, HashableOperand),
    UnaryOp(u8, HashableOperand),
}

impl CommonSubexpressionElimination {
    fn eliminate_in_function(func: &mut SsaFunction, stats: &mut OptimizationStats) {
        // Local CSE: We process each basic block independently.
        for block in &mut func.blocks {
            let mut expr_table: HashMap<ExpressionKey, SsaVariableId> = HashMap::new();

            for inst in &mut block.instructions {
                stats.instructions_examined += 1;

                if inst.has_side_effect() {
                    continue; // Skip side-effecting operations (Calls, memory, etc.)
                }

                let key = match inst {
                    SsaInstruction::BinaryOp {
                        op, left, right, ..
                    } => {
                        let mut h_left = HashableOperand::from(left as &SsaOperand);
                        let mut h_right = HashableOperand::from(right as &SsaOperand);

                        // Normalize commutative operators
                        if Self::is_commutative(*op) && h_left > h_right {
                            std::mem::swap(&mut h_left, &mut h_right);
                        }

                        Some(ExpressionKey::BinaryOp(binop_to_u8(*op), h_left, h_right))
                    }
                    SsaInstruction::UnaryOp { op, right, .. } => Some(ExpressionKey::UnaryOp(
                        unary_to_u8(*op),
                        HashableOperand::from(right as &SsaOperand),
                    )),
                    _ => None, // Assigns and Calls are not subexpressions we hash here
                };

                if let Some(expr_key) = key {
                    let target_id = match inst {
                        SsaInstruction::BinaryOp { target, .. } => *target,
                        SsaInstruction::UnaryOp { target, .. } => *target,
                        _ => unreachable!(),
                    };

                    if let Some(existing_var) = expr_table.get(&expr_key) {
                        // Found a duplicate expression!
                        // Replace this instruction with an assignment to the existing variable.
                        *inst =
                            SsaInstruction::Assign(target_id, SsaOperand::Variable(*existing_var));
                        stats.duplicates_found += 1;
                        stats.eliminations_performed += 1;
                    } else {
                        // Not found, record it.
                        expr_table.insert(expr_key, target_id);
                    }
                }
            }
        }
    }

    fn is_commutative(op: HirBinaryOp) -> bool {
        matches!(
            op,
            HirBinaryOp::Add
                | HirBinaryOp::Mul
                | HirBinaryOp::Equal
                | HirBinaryOp::NotEqual
                | HirBinaryOp::And
                | HirBinaryOp::Or
        )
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
    fn test_local_cse_arithmetic() {
        // v1 = add a b; v2 = add a b;
        let ssa = compile_to_ssa(
            r#"
            func main(int a, int b) -> int {
                int c = a + b;
                int d = a + b; // Should be CSE'd to c
                return d;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(CommonSubexpressionElimination));

        let opt_ssa = pipeline.optimize(ssa).ssa;
        let func = &opt_ssa.functions[0];

        // Find if any BinaryOp `+` was replaced with Assign
        let mut assigns = 0;
        let mut binops = 0;
        for block in &func.blocks {
            for inst in &block.instructions {
                match inst {
                    SsaInstruction::Assign(_, _) => assigns += 1,
                    SsaInstruction::BinaryOp { .. } => binops += 1,
                    _ => {}
                }
            }
        }

        // `a + b` is one binary op. The second `a + b` becomes an Assign.
        // There are no literal temps because they are variables passed as parameters.
        assert_eq!(binops, 1, "Only one binary op should remain");
        assert!(
            assigns >= 1,
            "The second binary op should be replaced by an assign"
        );
    }

    #[test]
    fn test_local_cse_commutative() {
        // a + b vs b + a
        let ssa = compile_to_ssa(
            r#"
            func main(int a, int b) -> int {
                int c = a + b;
                int d = b + a; // Should be CSE'd to c
                return d;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(CommonSubexpressionElimination));

        let opt_ssa = pipeline.optimize(ssa).ssa;
        let func = &opt_ssa.functions[0];

        let mut binops = 0;
        for block in &func.blocks {
            for inst in &block.instructions {
                if let SsaInstruction::BinaryOp { .. } = inst {
                    binops += 1;
                }
            }
        }

        assert_eq!(
            binops, 1,
            "Commutative operator should be normalized and CSE'd"
        );
    }
}
