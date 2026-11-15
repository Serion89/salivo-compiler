// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::mir::MirConstant;
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{
    SsaFunction, SsaInstruction, SsaOperand, SsaProgram, SsaTerminator, SsaVariableId,
};
use std::collections::HashMap;
use std::time::Instant;

pub struct ConstantPropagation;

impl OptimizationPass for ConstantPropagation {
    fn name(&self) -> &'static str {
        "Constant Propagation"
    }

    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats {
        let start = Instant::now();
        let mut stats = OptimizationStats::default();

        for func in &mut program.functions {
            Self::propagate_in_function(func, &mut stats);
        }

        stats.time = start.elapsed();
        stats
    }
}

impl ConstantPropagation {
    fn propagate_in_function(func: &mut SsaFunction, stats: &mut OptimizationStats) {
        let mut known_constants: HashMap<SsaVariableId, MirConstant> = HashMap::new();
        stats.variables_examined += func.variables.len();

        let mut changed = true;
        while changed {
            changed = false;
            let initial_known = known_constants.len();

            for block in &mut func.blocks {
                // 1. Replace and discover in Phi nodes
                for phi in &mut block.phi_nodes {
                    for (_, _operand) in &mut phi.incoming {
                        // We can't replace the operand in the tuple directly since it's just an ID,
                        // but if we wanted to replace a variable with a constant in a Phi, we'd need
                        // Phi edges to support Constants. Currently they are `(BasicBlockId, SsaVariableId)`.
                        // Since they must be variables, we CANNOT propagate constants directly into Phi nodes here
                        // unless we change the IR.
                        // For Constant Propagation, it's fine to leave Phi nodes pointing to Variables,
                        // and let Constant Folding evaluate the Phi if all its incoming variables are the SAME constant.
                    }
                }

                // 2. Replace and discover in Instructions
                for inst in &mut block.instructions {
                    stats.instructions_examined += 1;

                    // Replace uses first
                    if Self::replace_in_instruction(inst, &known_constants, stats) {
                        changed = true;
                    }

                    // Discover new constants
                    if let SsaInstruction::Assign(target, SsaOperand::Constant(c)) = inst {
                        if !known_constants.contains_key(target) {
                            known_constants.insert(*target, c.clone());
                            stats.constants_discovered += 1;
                            changed = true;
                        }
                    }
                }

                // 3. Replace in Terminators
                if Self::replace_in_terminator(&mut block.terminator, &known_constants, stats) {
                    changed = true;
                }
            }

            // If we didn't discover any new constants or replace any uses, we've reached a fixed point.
            if known_constants.len() == initial_known && !changed {
                break;
            }
        }
    }

    fn replace_in_instruction(
        inst: &mut SsaInstruction,
        known_constants: &HashMap<SsaVariableId, MirConstant>,
        stats: &mut OptimizationStats,
    ) -> bool {
        let mut changed = false;
        let mut replace_op = |op: &mut SsaOperand| {
            if let SsaOperand::Variable(v) = op {
                if let Some(c) = known_constants.get(v) {
                    *op = SsaOperand::Constant(c.clone());
                    stats.uses_replaced += 1;
                    changed = true;
                }
            }
        };

        match inst {
            SsaInstruction::Assign(_, op) => replace_op(op),
            SsaInstruction::BinaryOp { left, right, .. } => {
                replace_op(left);
                replace_op(right);
            }
            SsaInstruction::UnaryOp { right, .. } => replace_op(right),
            SsaInstruction::Call { args, .. } => {
                for arg in args {
                    replace_op(arg);
                }
            }
            SsaInstruction::Tuple { elements, .. } => {
                for elem in elements {
                    replace_op(elem);
                }
            }
            SsaInstruction::Struct { fields, .. } => {
                for op in fields.values_mut() {
                    replace_op(op);
                }
            }
            SsaInstruction::Enum { payload, .. } => {
                if let Some(p) = payload {
                    match p {
                        crate::ssa::SsaVariantPayload::Tuple(args) => {
                            for arg in args {
                                replace_op(arg);
                            }
                        }
                        crate::ssa::SsaVariantPayload::Struct(fields) => {
                            for op in fields.values_mut() {
                                replace_op(op);
                            }
                        }
                    }
                }
            }
            SsaInstruction::FieldAccess { object, .. } => replace_op(object),
            SsaInstruction::Discriminant { object, .. } => replace_op(object),
            SsaInstruction::DiscriminantTest { object, .. } => replace_op(object),
            SsaInstruction::VariantPayload { object, .. } => replace_op(object),
            SsaInstruction::TupleExtract { object, .. } => replace_op(object),
            SsaInstruction::Await { future, .. } => replace_op(future),
            SsaInstruction::Suspend { state, .. } => replace_op(state),
            SsaInstruction::Resume { state, .. } => replace_op(state),
            SsaInstruction::FieldAssign { object, value, .. } => {
                replace_op(object);
                replace_op(value);
            }
            SsaInstruction::LoadGlobal { .. } => {}
            SsaInstruction::StoreGlobal(_, value) => replace_op(value),

            SsaInstruction::Format { segments, .. } => {
                for seg in segments {
                    match seg {
                        crate::ssa::SsaFormatSegment::Literal(_) => {}
                        crate::ssa::SsaFormatSegment::Display { operand, .. } => {
                            replace_op(operand)
                        }
                        crate::ssa::SsaFormatSegment::Debug { operand, .. } => replace_op(operand),
                    }
                }
            }
        }

        changed
    }

    fn replace_in_terminator(
        term: &mut SsaTerminator,
        known_constants: &HashMap<SsaVariableId, MirConstant>,
        stats: &mut OptimizationStats,
    ) -> bool {
        let mut changed = false;
        let mut replace_op = |op: &mut SsaOperand| {
            if let SsaOperand::Variable(v) = op {
                if let Some(c) = known_constants.get(v) {
                    *op = SsaOperand::Constant(c.clone());
                    stats.uses_replaced += 1;
                    changed = true;
                }
            }
        };

        match term {
            SsaTerminator::Return(Some(op)) => replace_op(op),
            SsaTerminator::Branch { condition, .. } => replace_op(condition),
            _ => {}
        }

        changed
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
    fn test_constant_propagation_simple() {
        let ssa = compile_to_ssa(
            r#"
            func main() -> int {
                int a = 5;
                int b = a;
                return b;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(ConstantPropagation));

        let opt_ssa = pipeline.optimize(ssa).ssa;
        let func = &opt_ssa.functions[0];

        // Find the return terminator. It should now return Constant(Int(5))
        let mut found_return = false;
        for block in &func.blocks {
            if let SsaTerminator::Return(Some(SsaOperand::Constant(MirConstant::Int(5)))) =
                &block.terminator
            {
                found_return = true;
                break;
            }
        }

        assert!(
            found_return,
            "Constant Propagation failed! Expected Return(Constant(5)) in the terminators"
        );
    }
}
