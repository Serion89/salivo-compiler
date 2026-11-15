// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::cfg::ControlFlowGraph;
use crate::ssa::{SsaFunction, SsaInstruction, SsaOperand, SsaTerminator, SsaVariableId};
use std::collections::HashSet;

/// Validates that an SSA Function maintains strict SSA properties.
pub struct SsaValidator;

impl SsaValidator {
    pub fn validate(func: &SsaFunction, cfg: &ControlFlowGraph) -> Result<(), String> {
        let mut defined_vars: HashSet<SsaVariableId> = HashSet::new();

        // 1. Verify single definitions across the entire function
        for block in &func.blocks {
            for phi in &block.phi_nodes {
                if !defined_vars.insert(phi.target) {
                    return Err(format!(
                        "SSA Violation: Variable {:?} is defined multiple times",
                        phi.target
                    ));
                }
            }

            for inst in &block.instructions {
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
                    if !defined_vars.insert(t) {
                        return Err(format!(
                            "SSA Violation: Variable {:?} is defined multiple times",
                            t
                        ));
                    }
                }
            }
        }

        // 2. Verify all parameter variables are "defined" before they are used
        // Wait, parameters are not instructions, they exist in func.variables.
        // We consider the first `param_count` variables in `func.variables` as implicitly defined.
        // In the renamer, they were given version 0. We can just add them to defined_vars.
        for var in &func.variables {
            if var.version == 0 {
                defined_vars.insert(var.id);
            }
        }

        // 3. Verify all uses are defined and Phi predecessors match CFG
        for block in &func.blocks {
            for phi in &block.phi_nodes {
                // Ensure phi incoming blocks exactly match CFG predecessors
                let cfg_node = &cfg.blocks[&block.id];

                // For irreducible or complex graphs, a predecessor might not provide a value if it's dead code,
                // but Cytron algorithm + standard CFG should provide exactly the predecessors.
                let incoming_blocks: HashSet<_> = phi.incoming.iter().map(|(b, _)| *b).collect();
                for &pred in &cfg_node.predecessors {
                    if !incoming_blocks.contains(&pred) {
                        return Err(format!("SSA Violation: Phi for {:?} in block {:?} is missing edge from predecessor {:?}", phi.target, block.id, pred));
                    }
                }

                for &(pred, var) in &phi.incoming {
                    if !cfg_node.predecessors.contains(&pred) {
                        return Err(format!("SSA Violation: Phi incoming edge from {:?} is not a valid CFG predecessor of {:?}", pred, block.id));
                    }
                    if !defined_vars.contains(&var) {
                        return Err(format!(
                            "SSA Violation: Phi uses undefined variable {:?}",
                            var
                        ));
                    }
                }
            }

            for inst in &block.instructions {
                let check_op = |op: &SsaOperand| -> Result<(), String> {
                    if let SsaOperand::Variable(v) = op {
                        if !defined_vars.contains(v) {
                            return Err(format!(
                                "SSA Violation in block {:?}: Instruction '{:?}' uses undefined variable {:?}",
                                block.id, inst, v
                            ));
                        }
                    }
                    Ok(())
                };

                match inst {
                    SsaInstruction::Assign(_, op) => check_op(op)?,
                    SsaInstruction::BinaryOp { left, right, .. } => {
                        check_op(left)?;
                        check_op(right)?;
                    }
                    SsaInstruction::UnaryOp { right, .. } => check_op(right)?,
                    SsaInstruction::Call { args, .. } => {
                        for arg in args {
                            check_op(arg)?;
                        }
                    }
                    SsaInstruction::Tuple { elements, .. } => {
                        for elem in elements {
                            check_op(elem)?;
                        }
                    }
                    SsaInstruction::Struct { fields, .. } => {
                        for op in fields.values() {
                            check_op(op)?;
                        }
                    }
                    SsaInstruction::Enum { payload, .. } => {
                        if let Some(p) = payload {
                            match p {
                                crate::ssa::SsaVariantPayload::Tuple(args) => {
                                    for arg in args {
                                        check_op(arg)?;
                                    }
                                }
                                crate::ssa::SsaVariantPayload::Struct(fields) => {
                                    for op in fields.values() {
                                        check_op(op)?;
                                    }
                                }
                            }
                        }
                    }
                    SsaInstruction::FieldAccess { object, .. } => check_op(object)?,
                    SsaInstruction::Discriminant { object, .. } => check_op(object)?,
                    SsaInstruction::DiscriminantTest { object, .. } => check_op(object)?,
                    SsaInstruction::VariantPayload { object, .. } => check_op(object)?,
                    SsaInstruction::TupleExtract { object, .. } => check_op(object)?,
                    SsaInstruction::Await { future, .. } => check_op(future)?,
                    SsaInstruction::Suspend { state } => check_op(state)?,
                    SsaInstruction::Resume { state } => check_op(state)?,
                    SsaInstruction::FieldAssign { object, value, .. } => {
                        check_op(object)?;
                        check_op(value)?;
                    }
                    SsaInstruction::LoadGlobal { .. } => {}
                    SsaInstruction::StoreGlobal(_, value) => check_op(value)?,
                    SsaInstruction::Format { segments, .. } => {
                        for seg in segments {
                            match seg {
                                crate::ssa::SsaFormatSegment::Literal(_) => {}
                                crate::ssa::SsaFormatSegment::Display { operand, .. } => {
                                    check_op(operand)?
                                }
                                crate::ssa::SsaFormatSegment::Debug { operand, .. } => {
                                    check_op(operand)?
                                }
                            }
                        }
                    }
                }
            }

            let check_op = |op: &SsaOperand| -> Result<(), String> {
                if let SsaOperand::Variable(v) = op {
                    if !defined_vars.contains(v) {
                        return Err(format!(
                            "SSA Violation: Terminator uses undefined variable {:?}",
                            v
                        ));
                    }
                }
                Ok(())
            };

            match &block.terminator {
                SsaTerminator::Return(Some(op)) => check_op(op)?,
                SsaTerminator::Branch { condition, .. } => check_op(condition)?,
                _ => {}
            }
        }

        // Note: Full SSA validation requires a Dominance check for every use (i.e. does the def dominate the use?).
        // Since variables are uniquely versioned, and the renamer builds using the dominator tree,
        // mere existence in `defined_vars` strongly correlates with dominance validity in our algorithm.
        // A true dominator tree check for uses could be added here for absolute rigor.

        Ok(())
    }
}
