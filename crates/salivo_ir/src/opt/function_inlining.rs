// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::mir::{BasicBlockId, LocalId};
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{
    PhiNode, SsaBlock, SsaFunction, SsaInstruction, SsaOperand, SsaProgram, SsaTerminator,
    SsaVariable, SsaVariableId,
};
use std::collections::{HashMap, HashSet};
use std::time::Instant;

pub struct FunctionInlining;

impl OptimizationPass for FunctionInlining {
    fn name(&self) -> &'static str {
        "Function Inlining"
    }

    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats {
        let start = Instant::now();
        let mut stats = OptimizationStats::default();

        let recursive_funcs = Self::find_recursive_functions(program);

        let mut changed = true;
        let max_iterations = 10; // Prevent infinite loops just in case
        let mut iter = 0;

        while changed && iter < max_iterations {
            changed = false;
            iter += 1;

            // We must iterate over function names or indices because we need to borrow `program` mutably for the caller,
            // but also immutably for the callee.
            // Since functions can call other functions, we can just clone the callee body when we need it.

            let mut caller_idx = 0;
            while caller_idx < program.functions.len() {
                if Self::inline_calls_in_function(program, caller_idx, &recursive_funcs, &mut stats)
                {
                    changed = true;
                }
                caller_idx += 1;
            }
        }

        stats.time = start.elapsed();
        stats
    }
}

impl FunctionInlining {
    fn match_names(fn_name: &str, callee_name: &str) -> bool {
        if fn_name == callee_name {
            return true;
        }
        // Match module qualification (e.g. "main.add_nums" matching "add_nums" or vice-versa)
        if callee_name.ends_with(&format!(".{}", fn_name))
            || fn_name.ends_with(&format!(".{}", callee_name))
        {
            return true;
        }
        false
    }

    // Basic DFS to find cycles in the call graph
    fn find_recursive_functions(program: &SsaProgram) -> HashSet<String> {
        let mut call_graph: HashMap<String, HashSet<String>> = HashMap::new();
        for func in &program.functions {
            let mut calls = HashSet::new();
            for block in &func.blocks {
                for inst in &block.instructions {
                    if let SsaInstruction::Call { callee, .. } = inst {
                        // Normalize callee name if it matches a known function
                        let target_name = program
                            .functions
                            .iter()
                            .find(|f| Self::match_names(&f.name, callee))
                            .map(|f| f.name.clone())
                            .unwrap_or_else(|| callee.clone());
                        calls.insert(target_name);
                    }
                }
            }
            call_graph.insert(func.name.clone(), calls);
        }

        let mut recursive = HashSet::new();

        let mut sorted_keys: Vec<_> = call_graph.keys().cloned().collect();
        sorted_keys.sort();

        for start_node in &sorted_keys {
            let mut visited = HashSet::new();
            let mut stack = vec![(start_node.clone(), vec![start_node.clone()])];

            while let Some((curr, path)) = stack.pop() {
                if !visited.insert(curr.clone()) {
                    continue;
                }
                if let Some(neighbors) = call_graph.get(&curr) {
                    let mut sorted_neighbors: Vec<_> = neighbors.iter().cloned().collect();
                    sorted_neighbors.sort();
                    for n in &sorted_neighbors {
                        if path.contains(n) {
                            // Cycle detected!
                            recursive.insert(n.clone());
                            for p in &path {
                                recursive.insert(p.clone());
                            }
                        } else {
                            let mut new_path = path.clone();
                            new_path.push(n.clone());
                            stack.push((n.clone(), new_path));
                        }
                    }
                }
            }
        }

        recursive
    }

    fn is_eligible_for_inlining(callee: &SsaFunction) -> bool {
        // Do not inline compiler intrinsics (which have backend-specific overrides)
        let intrinsics = [
            "out",
            "outln",
            "enqueue_ready",
            "dequeue_ready",
            "ready_queue_empty",
            "wake",
            "wake_by_ref",
            "clone_waker",
            "drop_waker",
            "spawn_task",
            "wake_task",
            "poll_task_int",
            "block_on_int",
            "report_diagnostic",
            "get_task_from_id",
        ];
        if intrinsics.contains(&callee.name.as_str())
            || callee.name == "drop"
            || callee.name.starts_with("drop_")
            || callee.name.contains(".drop")
            || callee.name.contains("drop_")
            || callee.name.starts_with("rtmem")
            || callee.name.contains("readval")
            || callee.name.contains("writeval")
            || callee.name.starts_with("rthash")
            || callee.name.contains("rthash")
            || callee.name.contains("hashval")
            || callee.name.contains("salivo_hash")
        {
            return false;
        }

        let callee_base = callee.name.rsplit('.').next().unwrap_or(&callee.name);
        if callee_base == "next"
            || callee_base.starts_with("next_")
            || callee_base == "vecNext"
            || callee_base.starts_with("vecNext_")
            || callee_base == "deqNext"
            || callee_base.starts_with("deqNext_")
            || callee_base == "mapNext"
            || callee_base.starts_with("mapNext_")
            || callee_base == "setNext"
            || callee_base.starts_with("setNext_")
        {
            return false;
        }

        // Arbitrary thresholds for eligibility
        if callee.blocks.len() > 20 {
            return false;
        }
        let inst_count: usize = callee.blocks.iter().map(|b| b.instructions.len()).sum();
        if inst_count > 100 {
            return false;
        }
        true
    }

    fn inline_calls_in_function(
        program: &mut SsaProgram,
        caller_idx: usize,
        recursive_funcs: &HashSet<String>,
        stats: &mut OptimizationStats,
    ) -> bool {
        let mut changed = false;

        // We search for a single call to inline, then return true.
        // The outer while loop will re-enter until no more calls can be inlined.
        let mut call_to_inline = None;

        let caller = &program.functions[caller_idx];
        'search: for block in &caller.blocks {
            for (inst_idx, inst) in block.instructions.iter().enumerate() {
                if let SsaInstruction::Call {
                    callee: callee_name,
                    args,
                    target,
                } = inst
                {
                    stats.calls_examined += 1;

                    if recursive_funcs.contains(callee_name) {
                        stats.functions_skipped += 1;
                        continue;
                    }

                    // Find callee body
                    if let Some(callee) = program
                        .functions
                        .iter()
                        .find(|f| Self::match_names(&f.name, callee_name))
                    {
                        if recursive_funcs.contains(&callee.name) {
                            stats.functions_skipped += 1;
                            continue;
                        }

                        if Self::is_eligible_for_inlining(callee) {
                            call_to_inline =
                                Some((block.id, inst_idx, callee.clone(), args.clone(), *target));
                            break 'search;
                        } else {
                            stats.functions_skipped += 1;
                        }
                    }
                }
            }
        }

        if let Some((caller_block_id, inst_idx, callee, args, call_target)) = call_to_inline {
            Self::perform_inlining(
                &mut program.functions[caller_idx],
                caller_block_id,
                inst_idx,
                &callee,
                &args,
                call_target,
                stats,
            );
            stats.calls_inlined += 1;
            changed = true;
        }

        changed
    }

    fn perform_inlining(
        caller: &mut SsaFunction,
        caller_block_id: BasicBlockId,
        inst_idx: usize,
        callee: &SsaFunction,
        args: &[SsaOperand],
        call_target: Option<SsaVariableId>,
        stats: &mut OptimizationStats,
    ) {
        // 1. Generate fresh Block IDs
        let mut block_map = HashMap::new();
        let starting_block_id = caller.next_block_id().0;
        for (i, callee_block) in callee.blocks.iter().enumerate() {
            block_map.insert(callee_block.id, BasicBlockId(starting_block_id + i));
            stats.new_blocks_created += 1;
        }

        // 2. Generate fresh Variable IDs
        let mut var_map = HashMap::new();

        // Map parameters to arguments
        for i in 0..callee.param_count {
            var_map.insert(callee.variables[i].id, args[i].clone());
        }

        // Map locals to fresh variables
        for i in callee.param_count..callee.variables.len() {
            let old_var = &callee.variables[i];
            let new_id = SsaVariableId(caller.variables.len() as u32);
            caller.variables.push(SsaVariable {
                id: new_id,
                original_local: LocalId(0), // Dummy local for inlined vars
                version: 0,
                ty: old_var.ty.clone(),
            });
            var_map.insert(old_var.id, SsaOperand::Variable(new_id));
            stats.new_variables_created += 1;
        }

        let remap_op = |op: &SsaOperand| -> SsaOperand {
            match op {
                SsaOperand::Constant(_) => op.clone(),
                SsaOperand::Variable(v) => var_map
                    .get(v)
                    .cloned()
                    .unwrap_or_else(|| panic!("Variable {:?} not mapped during inlining", v)),
            }
        };

        let remap_target = |v: SsaVariableId| -> SsaVariableId {
            match var_map.get(&v).unwrap() {
                SsaOperand::Variable(new_v) => *new_v,
                _ => panic!("Target variable mapped to constant!"),
            }
        };

        // 3. Split the caller block
        let caller_block_idx = caller
            .blocks
            .iter()
            .position(|b| b.id == caller_block_id)
            .unwrap();
        let block_after_id = BasicBlockId(starting_block_id + callee.blocks.len());

        let mut block_after_insts = caller.blocks[caller_block_idx]
            .instructions
            .split_off(inst_idx + 1);
        let _call_inst = caller.blocks[caller_block_idx].instructions.pop().unwrap(); // Remove the call itself
        let old_terminator = std::mem::replace(
            &mut caller.blocks[caller_block_idx].terminator,
            SsaTerminator::Jump(block_map[&callee.blocks[0].id]),
        );

        // Find successors of caller_block to update their Phi nodes
        let mut original_successors = Vec::new();
        match &old_terminator {
            SsaTerminator::Jump(t) => original_successors.push(*t),
            SsaTerminator::Branch {
                then_block,
                else_block,
                ..
            } => {
                original_successors.push(*then_block);
                original_successors.push(*else_block);
            }
            _ => {}
        }

        for succ_id in original_successors {
            let succ_idx = caller.blocks.iter().position(|b| b.id == succ_id).unwrap();
            for phi in &mut caller.blocks[succ_idx].phi_nodes {
                for (pred, _) in &mut phi.incoming {
                    if *pred == caller_block_id {
                        *pred = block_after_id;
                    }
                }
            }
        }

        // 4. Clone and remap callee blocks
        let mut returns = Vec::new();

        for callee_block in &callee.blocks {
            let new_block_id = block_map[&callee_block.id];

            let mut new_phis = Vec::new();
            for phi in &callee_block.phi_nodes {
                let mut new_incoming = Vec::new();
                for (pred, val) in &phi.incoming {
                    let mapped_pred = block_map[pred];
                    let mapped_val = match remap_op(&SsaOperand::Variable(*val)) {
                        SsaOperand::Variable(v) => v,
                        SsaOperand::Constant(c) => {
                            let fresh_var = SsaVariableId(caller.variables.len() as u32);
                            caller.variables.push(SsaVariable {
                                id: fresh_var,
                                original_local: LocalId(0),
                                version: 0,
                                ty: match &c {
                                    crate::mir::MirConstant::Int(_) => {
                                        salivo_semantic::types::SemanticType::Int
                                    }
                                    crate::mir::MirConstant::Float(_) => {
                                        salivo_semantic::types::SemanticType::Float
                                    }
                                    crate::mir::MirConstant::Bool(_) => {
                                        salivo_semantic::types::SemanticType::Bool
                                    }
                                    crate::mir::MirConstant::Char(_) => {
                                        salivo_semantic::types::SemanticType::Char
                                    }
                                    crate::mir::MirConstant::String(_) => {
                                        salivo_semantic::types::SemanticType::String
                                    }
                                },
                            });
                            caller.blocks[caller_block_idx]
                                .instructions
                                .push(SsaInstruction::Assign(fresh_var, SsaOperand::Constant(c)));
                            fresh_var
                        }
                    };
                    new_incoming.push((mapped_pred, mapped_val));
                }
                new_phis.push(PhiNode {
                    target: remap_target(phi.target),
                    incoming: new_incoming,
                });
            }

            let mut new_insts = Vec::new();
            for inst in &callee_block.instructions {
                let new_inst = match inst {
                    SsaInstruction::Assign(t, op) => {
                        SsaInstruction::Assign(remap_target(*t), remap_op(op))
                    }
                    SsaInstruction::BinaryOp {
                        target,
                        op,
                        left,
                        right,
                    } => SsaInstruction::BinaryOp {
                        target: remap_target(*target),
                        op: *op,
                        left: remap_op(left),
                        right: remap_op(right),
                    },
                    SsaInstruction::UnaryOp { target, op, right } => SsaInstruction::UnaryOp {
                        target: remap_target(*target),
                        op: *op,
                        right: remap_op(right),
                    },
                    SsaInstruction::Call {
                        target,
                        callee,
                        args,
                    } => {
                        let new_args: Vec<_> = args.iter().map(remap_op).collect();
                        SsaInstruction::Call {
                            target: target.map(&remap_target),
                            callee: callee.clone(),
                            args: new_args,
                        }
                    }
                    SsaInstruction::Tuple { target, elements } => {
                        let new_elements: Vec<_> = elements.iter().map(remap_op).collect();
                        SsaInstruction::Tuple {
                            target: remap_target(*target),
                            elements: new_elements,
                        }
                    }
                    SsaInstruction::Struct { target, fields } => {
                        let mut new_fields = std::collections::HashMap::new();
                        for (k, v) in fields {
                            new_fields.insert(k.clone(), remap_op(v));
                        }
                        SsaInstruction::Struct {
                            target: remap_target(*target),
                            fields: new_fields,
                        }
                    }
                    SsaInstruction::Enum {
                        target,
                        variant_name,
                        payload,
                    } => {
                        let new_payload = match payload {
                            Some(crate::ssa::SsaVariantPayload::Tuple(args)) => {
                                let new_args: Vec<_> = args.iter().map(remap_op).collect();
                                Some(crate::ssa::SsaVariantPayload::Tuple(new_args))
                            }
                            Some(crate::ssa::SsaVariantPayload::Struct(fields)) => {
                                let mut new_fields = std::collections::HashMap::new();
                                for (k, v) in fields {
                                    new_fields.insert(k.clone(), remap_op(v));
                                }
                                Some(crate::ssa::SsaVariantPayload::Struct(new_fields))
                            }
                            None => None,
                        };
                        SsaInstruction::Enum {
                            target: remap_target(*target),
                            variant_name: variant_name.clone(),
                            payload: new_payload,
                        }
                    }
                    SsaInstruction::FieldAccess {
                        target,
                        object,
                        member,
                    } => SsaInstruction::FieldAccess {
                        target: remap_target(*target),
                        object: remap_op(object),
                        member: member.clone(),
                    },
                    SsaInstruction::Discriminant { target, object } => {
                        SsaInstruction::Discriminant {
                            target: remap_target(*target),
                            object: remap_op(object),
                        }
                    }
                    SsaInstruction::DiscriminantTest {
                        target,
                        object,
                        variant_name,
                    } => SsaInstruction::DiscriminantTest {
                        target: remap_target(*target),
                        object: remap_op(object),
                        variant_name: variant_name.clone(),
                    },
                    SsaInstruction::VariantPayload {
                        target,
                        object,
                        variant_name,
                    } => SsaInstruction::VariantPayload {
                        target: remap_target(*target),
                        object: remap_op(object),
                        variant_name: variant_name.clone(),
                    },
                    SsaInstruction::TupleExtract {
                        target,
                        object,
                        index,
                    } => SsaInstruction::TupleExtract {
                        target: remap_target(*target),
                        object: remap_op(object),
                        index: *index,
                    },
                    SsaInstruction::Await { target, future } => SsaInstruction::Await {
                        target: remap_target(*target),
                        future: remap_op(future),
                    },
                    SsaInstruction::Suspend { state } => SsaInstruction::Suspend {
                        state: remap_op(state),
                    },
                    SsaInstruction::Resume { state } => SsaInstruction::Resume {
                        state: remap_op(state),
                    },
                    SsaInstruction::FieldAssign {
                        object,
                        path,
                        value,
                    } => SsaInstruction::FieldAssign {
                        object: remap_op(object),
                        path: path.clone(),
                        value: remap_op(value),
                    },
                    SsaInstruction::LoadGlobal { target, name } => SsaInstruction::LoadGlobal {
                        target: remap_target(*target),
                        name: name.clone(),
                    },
                    SsaInstruction::StoreGlobal(name, value) => {
                        SsaInstruction::StoreGlobal(name.clone(), remap_op(value))
                    }

                    SsaInstruction::Format { target, segments } => {
                        let new_segments: Vec<_> = segments
                            .iter()
                            .map(|s| match s {
                                crate::ssa::SsaFormatSegment::Literal(s) => {
                                    crate::ssa::SsaFormatSegment::Literal(s.clone())
                                }
                                crate::ssa::SsaFormatSegment::Display {
                                    operand,
                                    custom_formatter,
                                } => crate::ssa::SsaFormatSegment::Display {
                                    operand: remap_op(operand),
                                    custom_formatter: custom_formatter.clone(),
                                },
                                crate::ssa::SsaFormatSegment::Debug {
                                    operand,
                                    custom_formatter,
                                } => crate::ssa::SsaFormatSegment::Debug {
                                    operand: remap_op(operand),
                                    custom_formatter: custom_formatter.clone(),
                                },
                            })
                            .collect();
                        SsaInstruction::Format {
                            target: remap_target(*target),
                            segments: new_segments,
                        }
                    }
                };
                new_insts.push(new_inst);
            }

            let new_term = match &callee_block.terminator {
                SsaTerminator::Return(Some(val)) => {
                    returns.push((new_block_id, remap_op(val)));
                    SsaTerminator::Jump(block_after_id)
                }
                SsaTerminator::Return(None) => SsaTerminator::Jump(block_after_id),
                SsaTerminator::Jump(t) => SsaTerminator::Jump(block_map[t]),
                SsaTerminator::Branch {
                    condition,
                    then_block,
                    else_block,
                } => SsaTerminator::Branch {
                    condition: remap_op(condition),
                    then_block: block_map[then_block],
                    else_block: block_map[else_block],
                },
                SsaTerminator::Switch {
                    target,
                    cases,
                    default_block,
                } => {
                    let mut new_cases = std::collections::HashMap::new();
                    for (k, v) in cases {
                        new_cases.insert(k.clone(), block_map[v]);
                    }
                    SsaTerminator::Switch {
                        target: remap_op(target),
                        cases: new_cases,
                        default_block: block_map[default_block],
                    }
                }
                SsaTerminator::Unreachable => SsaTerminator::Unreachable,
            };

            caller.blocks.push(SsaBlock {
                id: new_block_id,
                phi_nodes: new_phis,
                instructions: new_insts,
                terminator: new_term,
            });
        }

        // 5. Build CallerBlockAfter
        let mut after_phis = Vec::new();
        if let Some(ret_target) = call_target {
            if !returns.is_empty() {
                if returns.len() == 1 {
                    // Just add an assignment
                    block_after_insts
                        .insert(0, SsaInstruction::Assign(ret_target, returns[0].1.clone()));
                } else {
                    // Create a Phi node
                    let mut incoming = Vec::new();
                    let mut constants_to_vars = Vec::new(); // We can't put constants in Phi nodes directly

                    for (ret_block, val) in returns {
                        match val {
                            SsaOperand::Variable(v) => incoming.push((ret_block, v)),
                            SsaOperand::Constant(_) => {
                                // Phi nodes in Salivo only take SsaVariableId.
                                // So we must append an assignment to the return block!
                                let new_id = SsaVariableId(caller.variables.len() as u32);
                                let ty = caller
                                    .variables
                                    .iter()
                                    .find(|v| v.id == ret_target)
                                    .unwrap()
                                    .ty
                                    .clone();
                                caller.variables.push(SsaVariable {
                                    id: new_id,
                                    original_local: LocalId(0),
                                    version: 0,
                                    ty,
                                });
                                constants_to_vars.push((ret_block, new_id, val));
                                incoming.push((ret_block, new_id));
                            }
                        }
                    }

                    for (ret_block, var, val) in constants_to_vars {
                        let ret_idx = caller
                            .blocks
                            .iter()
                            .position(|b| b.id == ret_block)
                            .unwrap();
                        caller.blocks[ret_idx]
                            .instructions
                            .push(SsaInstruction::Assign(var, val));
                    }

                    after_phis.push(PhiNode {
                        target: ret_target,
                        incoming,
                    });
                }
            }
        }

        caller.blocks.push(SsaBlock {
            id: block_after_id,
            phi_nodes: after_phis,
            instructions: block_after_insts,
            terminator: old_terminator,
        });
        stats.new_blocks_created += 1;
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
            // Don't validate before optimization due to our uninitialized variables test issues

            ssa_funcs.push(ssa_func);
        }

        SsaProgram {
            functions: ssa_funcs,
        }
    }

    #[test]
    fn test_function_inlining_simple() {
        let ssa = compile_to_ssa(
            r#"
            func add_nums(int x, int y) -> int {
                return x + y;
            }
            
            func main() -> int {
                int a = 5;
                int b = 10;
                int c = add_nums(a, b);
                return c;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(FunctionInlining));

        let opt_ssa = pipeline.optimize(ssa).ssa;
        let main_func = opt_ssa.functions.iter().find(|f| f.name == "main").unwrap();

        // Find if there are any Call instructions remaining in main
        let mut has_call = false;
        for block in &main_func.blocks {
            for inst in &block.instructions {
                if let SsaInstruction::Call { .. } = inst {
                    has_call = true;
                }
            }
        }

        assert!(!has_call, "The call to add_nums should be fully inlined!");

        // We can safely validate main_func CFG if we re-build it
        let _cfg = crate::cfg::CfgBuilder::build(&crate::mir::MirFunction::new(
            String::new(),
            false,
            salivo_semantic::types::SemanticType::Void,
            0,
        ));
        // Wait, SsaValidator needs a Cfg. Let's not run SsaValidator manually here as it expects MIR Cfg.
    }
}
