// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::cfg::ControlFlowGraph;
use crate::dom::DominatorTree;
use crate::mir::{BasicBlockId, Instruction, LocalId, MirFunction, Operand, Terminator};
use crate::phi::PhiPlacement;
use crate::ssa::{
    PhiNode, SsaBlock, SsaFunction, SsaInstruction, SsaOperand, SsaTerminator, SsaVariable,
    SsaVariableId,
};
use std::collections::HashMap;

pub struct VariableRenamer;

impl VariableRenamer {
    pub fn rename(
        cfg: &ControlFlowGraph,
        dom: &DominatorTree,
        phi_placement: &PhiPlacement,
        mir_func: &MirFunction,
    ) -> Result<SsaFunction, String> {
        let mut context = RenameContext::new(mir_func);
        let mut ssa_blocks = HashMap::new();

        // 1. Initialize empty SSA blocks for all CFG blocks
        for &block_id in cfg.blocks.keys() {
            let mut ssa_phis = Vec::new();
            for _ in phi_placement.phis_in_block(block_id) {
                ssa_phis.push(PhiNode {
                    target: SsaVariableId(0), // Placeholder, filled when block is visited
                    incoming: Vec::new(),
                });
            }

            let ssa_block = SsaBlock {
                id: block_id,
                phi_nodes: ssa_phis,
                instructions: Vec::new(),
                terminator: SsaTerminator::Unreachable, // Placeholder
            };
            ssa_blocks.insert(block_id, ssa_block);
        }

        // 2. Initialize parameter variables (they exist before Entry block)
        for i in 0..mir_func.param_count {
            let local = LocalId(i);
            context.generate_name(local);
        }

        // 3. DFS Traversal of the Dominator Tree using an explicit stack
        enum Work {
            Enter(BasicBlockId),
            Exit(Vec<LocalId>),
        }

        let mut stack = vec![Work::Enter(cfg.entry)];

        while let Some(work) = stack.pop() {
            match work {
                Work::Enter(block_id) => {
                    let pushed_vars = Self::process_block_entry(
                        block_id,
                        cfg,
                        phi_placement,
                        mir_func,
                        &mut context,
                        &mut ssa_blocks,
                    )?;

                    stack.push(Work::Exit(pushed_vars));

                    // Push children in reverse order to simulate identical DFS visiting order
                    for &child in dom.children(block_id).iter().rev() {
                        stack.push(Work::Enter(child));
                    }
                }
                Work::Exit(pushed_vars) => {
                    for local in pushed_vars {
                        context.pop_name(local);
                    }
                }
            }
        }

        // 4. Assemble the final function
        let mut final_blocks = Vec::new();
        // Use CFG Reverse Post-Order to guarantee dominance ordering for code generation
        let rpo = cfg.reverse_post_order();
        for block_id in rpo {
            if let Some(mut ssa_block) = ssa_blocks.remove(&block_id) {
                let preds_count = cfg.blocks[&block_id].predecessors.len();
                // Filter out phi nodes that do not have an incoming edge from every predecessor.
                // This happens for temporaries that are only live in a subset of paths (e.g. within an `if` body).
                // If the phi node was actually needed, the SSA validator will catch the undefined variable use.
                ssa_block
                    .phi_nodes
                    .retain(|phi| phi.incoming.len() == preds_count);
                final_blocks.push(ssa_block);
            }
        }

        // Ensure any unreachable/unvisited blocks are still included if they were in the original MIR
        // but their order doesn't matter since they are unreachable
        for block in &mir_func.blocks {
            if let Some(mut ssa_block) = ssa_blocks.remove(&block.id) {
                ssa_block.phi_nodes.clear(); // unreachable blocks shouldn't need phi nodes
                final_blocks.push(ssa_block);
            }
        }

        Ok(SsaFunction {
            name: mir_func.name.clone(),
            is_async: mir_func.is_async,
            blocks: final_blocks,
            variables: context.variables,
            return_type: mir_func.return_type.clone(),
            param_count: mir_func.param_count,
            escape_analysis: None,
        })
    }

    fn process_block_entry(
        block_id: BasicBlockId,
        cfg: &ControlFlowGraph,
        phi_placement: &PhiPlacement,
        mir_func: &MirFunction,
        context: &mut RenameContext,
        ssa_blocks: &mut HashMap<BasicBlockId, SsaBlock>,
    ) -> Result<Vec<LocalId>, String> {
        // Track how many times we pushed to each variable's stack in this block so we can pop them later
        let mut pushed_vars = Vec::new();

        let ssa_block = ssa_blocks.get_mut(&block_id).unwrap();

        // A. Rename Phi nodes placed in this block
        let original_phis = phi_placement.phis_in_block(block_id);
        for (i, phi) in original_phis.iter().enumerate() {
            let new_var = context.generate_name(phi.variable);
            pushed_vars.push(phi.variable);
            ssa_block.phi_nodes[i].target = new_var;
        }

        // B. Rename instructions
        // We need to look up the original MIR block for instructions
        let mir_block = &mir_func.blocks[block_id.0];

        for inst in &mir_block.instructions {
            let ssa_inst = match inst {
                Instruction::Assign(target, rhs) => {
                    let ssa_rhs = context.rename_operand(rhs)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::Assign(ssa_target, ssa_rhs)
                }
                Instruction::BinaryOp {
                    target,
                    op,
                    left,
                    right,
                } => {
                    let ssa_left = context.rename_operand(left)?;
                    let ssa_right = context.rename_operand(right)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::BinaryOp {
                        target: ssa_target,
                        op: *op,
                        left: ssa_left,
                        right: ssa_right,
                    }
                }
                Instruction::UnaryOp { target, op, right } => {
                    let ssa_right = context.rename_operand(right)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::UnaryOp {
                        target: ssa_target,
                        op: *op,
                        right: ssa_right,
                    }
                }
                Instruction::Call {
                    target,
                    callee,
                    args,
                } => {
                    let mut ssa_args = Vec::new();
                    for arg in args {
                        ssa_args.push(context.rename_operand(arg)?);
                    }
                    let ssa_target = if let Some(t) = target {
                        let new_t = context.generate_name(*t);
                        pushed_vars.push(*t);
                        Some(new_t)
                    } else {
                        None
                    };
                    SsaInstruction::Call {
                        target: ssa_target,
                        callee: callee.clone(),
                        args: ssa_args,
                    }
                }
                Instruction::Tuple { target, elements } => {
                    let mut ssa_elements = Vec::new();
                    for elem in elements {
                        ssa_elements.push(context.rename_operand(elem)?);
                    }
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::Tuple {
                        target: ssa_target,
                        elements: ssa_elements,
                    }
                }
                Instruction::Struct { target, fields } => {
                    let mut ssa_fields = std::collections::HashMap::new();
                    for (k, v) in fields {
                        ssa_fields.insert(k.clone(), context.rename_operand(v)?);
                    }
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::Struct {
                        target: ssa_target,
                        fields: ssa_fields,
                    }
                }
                Instruction::Enum {
                    target,
                    variant_name,
                    payload,
                } => {
                    let ssa_payload = match payload {
                        Some(crate::mir::MirVariantPayload::Tuple(args)) => {
                            let mut ssa_args = Vec::new();
                            for arg in args {
                                ssa_args.push(context.rename_operand(arg)?);
                            }
                            Some(crate::ssa::SsaVariantPayload::Tuple(ssa_args))
                        }
                        Some(crate::mir::MirVariantPayload::Struct(fields)) => {
                            let mut ssa_fields = std::collections::HashMap::new();
                            for (k, v) in fields {
                                ssa_fields.insert(k.clone(), context.rename_operand(v)?);
                            }
                            Some(crate::ssa::SsaVariantPayload::Struct(ssa_fields))
                        }
                        None => None,
                    };
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::Enum {
                        target: ssa_target,
                        variant_name: variant_name.clone(),
                        payload: ssa_payload,
                    }
                }
                Instruction::FieldAccess {
                    target,
                    object,
                    member,
                } => {
                    let ssa_object = context.rename_operand(object)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::FieldAccess {
                        target: ssa_target,
                        object: ssa_object,
                        member: member.clone(),
                    }
                }
                Instruction::Discriminant { target, object } => {
                    let ssa_object = context.rename_operand(object)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::Discriminant {
                        target: ssa_target,
                        object: ssa_object,
                    }
                }
                Instruction::DiscriminantTest {
                    target,
                    object,
                    variant_name,
                } => {
                    let ssa_object = context.rename_operand(object)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::DiscriminantTest {
                        target: ssa_target,
                        object: ssa_object,
                        variant_name: variant_name.clone(),
                    }
                }
                Instruction::VariantPayload {
                    target,
                    object,
                    variant_name,
                } => {
                    let ssa_object = context.rename_operand(object)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::VariantPayload {
                        target: ssa_target,
                        object: ssa_object,
                        variant_name: variant_name.clone(),
                    }
                }
                Instruction::TupleExtract {
                    target,
                    object,
                    index,
                } => {
                    let ssa_object = context.rename_operand(object)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::TupleExtract {
                        target: ssa_target,
                        object: ssa_object,
                        index: *index,
                    }
                }
                Instruction::Await { target, future } => {
                    let ssa_future = context.rename_operand(future)?;
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::Await {
                        target: ssa_target,
                        future: ssa_future,
                    }
                }
                Instruction::Suspend { state } => {
                    let ssa_state = context.rename_operand(state)?;
                    SsaInstruction::Suspend { state: ssa_state }
                }
                Instruction::Resume { state } => {
                    let ssa_state = context.rename_operand(state)?;
                    SsaInstruction::Resume { state: ssa_state }
                }
                Instruction::FieldAssign {
                    object,
                    path,
                    value,
                } => {
                    let ssa_obj = context.rename_operand(object)?;
                    let ssa_val = context.rename_operand(value)?;
                    SsaInstruction::FieldAssign {
                        object: ssa_obj,
                        path: path.clone(),
                        value: ssa_val,
                    }
                }
                Instruction::LoadGlobal { target, name } => {
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::LoadGlobal {
                        target: ssa_target,
                        name: name.clone(),
                    }
                }
                Instruction::StoreGlobal(name, value) => {
                    let ssa_val = context.rename_operand(value)?;
                    SsaInstruction::StoreGlobal(name.clone(), ssa_val)
                }
                Instruction::Format { target, segments } => {
                    let mut ssa_segments = Vec::new();
                    for seg in segments {
                        match seg {
                            crate::mir::MirFormatSegment::Literal(s) => {
                                ssa_segments.push(crate::ssa::SsaFormatSegment::Literal(s.clone()));
                            }
                            crate::mir::MirFormatSegment::Display {
                                operand,
                                custom_formatter,
                            } => {
                                ssa_segments.push(crate::ssa::SsaFormatSegment::Display {
                                    operand: context.rename_operand(operand)?,
                                    custom_formatter: custom_formatter.clone(),
                                });
                            }
                            crate::mir::MirFormatSegment::Debug {
                                operand,
                                custom_formatter,
                            } => {
                                ssa_segments.push(crate::ssa::SsaFormatSegment::Debug {
                                    operand: context.rename_operand(operand)?,
                                    custom_formatter: custom_formatter.clone(),
                                });
                            }
                        }
                    }
                    let ssa_target = context.generate_name(*target);
                    pushed_vars.push(*target);
                    SsaInstruction::Format {
                        target: ssa_target,
                        segments: ssa_segments,
                    }
                }
            };
            ssa_block.instructions.push(ssa_inst);
        }

        // C. Rename Terminator
        let ssa_term = match &mir_block.terminator {
            Terminator::Return(Some(op)) => {
                SsaTerminator::Return(Some(context.rename_operand(op)?))
            }
            Terminator::Return(None) => SsaTerminator::Return(None),
            Terminator::Jump(target) => SsaTerminator::Jump(*target),
            Terminator::Branch {
                condition,
                then_block,
                else_block,
            } => SsaTerminator::Branch {
                condition: context.rename_operand(condition)?,
                then_block: *then_block,
                else_block: *else_block,
            },
            Terminator::Switch {
                target,
                cases,
                default_block,
            } => SsaTerminator::Switch {
                target: context.rename_operand(target)?,
                cases: cases.clone(),
                default_block: *default_block,
            },
            Terminator::Unreachable => SsaTerminator::Unreachable,
        };
        ssa_block.terminator = ssa_term;

        // D. Fill in Phi node operands in CFG successors
        let cfg_node = &cfg.blocks[&block_id];
        for &succ in &cfg_node.successors {
            // We need to match the phi nodes in the successor to the current variable version
            // Find the original phi placements for the successor
            let phis_in_succ = phi_placement.phis_in_block(succ);
            if !phis_in_succ.is_empty() {
                let succ_ssa_block = ssa_blocks.get_mut(&succ).unwrap();
                for (i, phi) in phis_in_succ.iter().enumerate() {
                    let original_var = phi.variable;
                    if let Some(ver) = context.current_version(original_var) {
                        succ_ssa_block.phi_nodes[i].incoming.push((block_id, ver));
                    }
                }
            }
        }

        Ok(pushed_vars)
    }
}

struct RenameContext<'a> {
    mir_func: &'a MirFunction,
    /// Counter for each original variable
    counters: HashMap<LocalId, usize>,
    /// Stack of current active versions for each original variable
    stacks: HashMap<LocalId, Vec<SsaVariableId>>,
    /// Global list of generated SSA variables
    variables: Vec<SsaVariable>,
}

impl<'a> RenameContext<'a> {
    fn new(mir_func: &'a MirFunction) -> Self {
        Self {
            mir_func,
            counters: HashMap::new(),
            stacks: HashMap::new(),
            variables: Vec::new(),
        }
    }

    fn generate_name(&mut self, local: LocalId) -> SsaVariableId {
        let count = self.counters.entry(local).or_insert(0);
        let version = *count;
        *count += 1;

        let ssa_id = SsaVariableId(self.variables.len() as u32);
        let ty = self.mir_func.locals[local.0].ty.clone();

        self.variables.push(SsaVariable {
            id: ssa_id,
            original_local: local,
            version,
            ty,
        });

        self.stacks.entry(local).or_default().push(ssa_id);
        ssa_id
    }

    fn pop_name(&mut self, local: LocalId) {
        if let Some(stack) = self.stacks.get_mut(&local) {
            stack.pop();
        }
    }

    fn current_version(&self, local: LocalId) -> Option<SsaVariableId> {
        self.stacks.get(&local).and_then(|s| s.last().copied())
    }

    fn rename_operand(&mut self, operand: &Operand) -> Result<SsaOperand, String> {
        match operand {
            Operand::Constant(c) => Ok(SsaOperand::Constant(c.clone())),
            Operand::Local(local) => {
                let ssa_id = if let Some(id) = self.current_version(*local) {
                    id
                } else {
                    self.generate_name(*local)
                };
                Ok(SsaOperand::Variable(ssa_id))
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
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;
    use salivo_semantic::analyzer::SemanticAnalyzer;

    fn parse_and_rename(source: &str) -> SsaFunction {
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

        use crate::ssa_validator::SsaValidator;

        let func = mir.functions.remove(0);
        let cfg = CfgBuilder::build(&func).unwrap();
        let dom = DominatorTree::build(&cfg).unwrap();
        let dom_frontier = DominanceFrontier::build(&cfg, &dom).unwrap();
        let placement = PhiPlacement::build(&cfg, &dom_frontier, &func).unwrap();

        let ssa_func = VariableRenamer::rename(&cfg, &dom, &placement, &func).unwrap();
        SsaValidator::validate(&ssa_func, &cfg).expect("SSA Validation Failed");
        ssa_func
    }

    #[test]
    fn test_linear_renaming() {
        let ssa = parse_and_rename(
            r#"
            func main() -> int {
                int x = 10;
                x = 20;
                return x;
            }
        "#,
        );

        // 2 assignments to x -> 2 SSA variables should be created for it.
        assert_eq!(ssa.variables.len(), 2);
        assert_eq!(ssa.variables[0].version, 0);
        assert_eq!(ssa.variables[1].version, 1);

        // The return terminator should use the latest version (1)
        let term = &ssa.blocks[0].terminator;
        if let SsaTerminator::Return(Some(SsaOperand::Variable(v))) = term {
            assert_eq!(v.0, 1); // latest version
        } else {
            panic!("Expected return of variable");
        }
    }

    #[test]
    fn test_if_else_renaming() {
        let ssa = parse_and_rename(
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

        // Find the merge block and check its phi node
        let mut merge = None;
        for block in &ssa.blocks {
            if !block.phi_nodes.is_empty() {
                merge = Some(block);
            }
        }

        let merge_block = merge.unwrap();
        assert_eq!(merge_block.phi_nodes.len(), 1);

        let phi = &merge_block.phi_nodes[0];
        assert_eq!(phi.incoming.len(), 2);

        // x gets 4 versions:
        // 0 (initial), 1 (then branch), 2 (else branch), 3 (phi node target)
        // Note: exact order of 1 and 2 depends on DFS, but total is 4.
        assert_eq!(ssa.variables.len(), 5); // including `cond` parameter which is version 0
    }

    #[test]
    fn test_short_circuit_logic_nested_phi_renaming() {
        let ssa = parse_and_rename(
            r#"
            func test(bool a, bool b, bool c) -> bool {
                return a && (b || c);
            }
        "#,
        );
        assert!(!ssa.blocks.is_empty());
    }
}
