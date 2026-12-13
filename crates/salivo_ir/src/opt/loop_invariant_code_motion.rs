// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::hir::HirBinaryOp;
use crate::mir::{BasicBlockId, LocalId};
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{
    PhiNode, SsaBlock, SsaFunction, SsaInstruction, SsaOperand, SsaProgram, SsaTerminator,
    SsaVariable, SsaVariableId,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

pub struct LoopInvariantCodeMotion;

impl OptimizationPass for LoopInvariantCodeMotion {
    fn name(&self) -> &'static str {
        "Loop-Invariant Code Motion"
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

impl LoopInvariantCodeMotion {
    fn optimize_function(func: &mut SsaFunction, stats: &mut OptimizationStats) {
        if func.blocks.is_empty() {
            return;
        }

        let mut changed = true;
        let mut iteration_count = 0;
        while changed && iteration_count < 10 {
            iteration_count += 1;
            changed = false;

            let preds = Self::compute_predecessors(func);
            let succs = Self::compute_successors(func);
            let dom = Self::compute_dominators(func, &preds);
            let def_map = Self::compute_def_map(func);

            // Find all back-edges: T -> H where H dominates T
            let mut loops: HashMap<BasicBlockId, HashSet<BasicBlockId>> = HashMap::new();

            for (t, t_succs) in &succs {
                for h in t_succs {
                    if let Some(h_doms) = dom.get(t) {
                        if h_doms.contains(h) {
                            // Back-edge found: T -> H
                            let loop_body = loops.entry(*h).or_default();
                            loop_body.insert(*h);
                            loop_body.insert(*t);

                            // Discover all nodes in the natural loop
                            let mut queue = VecDeque::new();
                            if *t != *h {
                                queue.push_back(*t);
                            }
                            while let Some(n) = queue.pop_front() {
                                if let Some(n_preds) = preds.get(&n) {
                                    for p in n_preds {
                                        if *p != *h && !loop_body.contains(p) {
                                            loop_body.insert(*p);
                                            queue.push_back(*p);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            stats.loops_analyzed += loops.len();

            // Process each loop in deterministic order
            let mut sorted_loops: Vec<_> = loops.iter().collect();
            sorted_loops.sort_by_key(|(h, _)| h.0);

            for (header_id, loop_nodes) in sorted_loops {
                let mut hoisted_any_this_loop = true;
                let mut preheader_id = None;
                let mut hoist_count = 0;

                while hoisted_any_this_loop && hoist_count < 20 {
                    hoist_count += 1;
                    hoisted_any_this_loop = false;

                    let mut to_hoist = None;

                    // Scan the loop body for an invariant instruction
                    let mut sorted_loop_nodes: Vec<BasicBlockId> =
                        loop_nodes.iter().copied().collect();
                    sorted_loop_nodes.sort_by_key(|b| b.0);

                    'search: for block_id in &sorted_loop_nodes {
                        let block_idx = func.blocks.iter().position(|b| b.id == *block_id).unwrap();
                        let block = &func.blocks[block_idx];

                        for (inst_idx, inst) in block.instructions.iter().enumerate() {
                            if Self::is_loop_invariant(inst, loop_nodes, &def_map, func) {
                                to_hoist = Some((*block_id, inst_idx));
                                break 'search;
                            }
                        }
                    }

                    if let Some((block_id, inst_idx)) = to_hoist {
                        // We found an instruction to hoist!
                        stats.loop_invariants_found += 1;
                        stats.instructions_hoisted += 1;
                        hoisted_any_this_loop = true;
                        changed = true;

                        // Ensure a preheader exists
                        if preheader_id.is_none() {
                            preheader_id =
                                Some(Self::create_preheader(func, *header_id, loop_nodes));
                            stats.preheaders_created += 1;
                        }

                        let p_id = preheader_id.unwrap();

                        // Physically extract the instruction
                        let b_idx = func.blocks.iter().position(|b| b.id == block_id).unwrap();
                        let inst = func.blocks[b_idx].instructions.remove(inst_idx);

                        // Insert it into the preheader (before its terminator)
                        let p_idx = func.blocks.iter().position(|b| b.id == p_id).unwrap();
                        func.blocks[p_idx].instructions.push(inst);
                    }
                }
            }

            if changed {
                // Since we created blocks and moved definitions, our `def_map` and CFG are stale.
                // We restart the `while changed` loop to safely recompute everything for nested or subsequent loops.
                continue;
            }
        }

        func.reorder_blocks_rpo();
    }

    fn is_loop_invariant(
        inst: &SsaInstruction,
        loop_nodes: &HashSet<BasicBlockId>,
        def_map: &HashMap<SsaVariableId, BasicBlockId>,
        func: &SsaFunction,
    ) -> bool {
        if inst.has_side_effect() {
            return false;
        }

        // Do not hoist division or modulo to avoid unconditional runtime traps
        if let SsaInstruction::BinaryOp { op, .. } = inst {
            if *op == HirBinaryOp::Div || *op == HirBinaryOp::Mod {
                return false;
            }
        }

        let is_operand_invariant = |op: &SsaOperand| -> bool {
            match op {
                SsaOperand::Constant(_) => true,
                SsaOperand::Variable(v) => {
                    if let Some(def_block) = def_map.get(v) {
                        // The operand is invariant if it was defined OUTSIDE the loop body.
                        !loop_nodes.contains(def_block)
                    } else {
                        // Only function parameters are inherently defined outside.
                        (v.0 as usize) < func.param_count
                    }
                }
            }
        };

        match inst {
            SsaInstruction::Assign(_, op) => is_operand_invariant(op),
            SsaInstruction::BinaryOp { left, right, .. } => {
                is_operand_invariant(left) && is_operand_invariant(right)
            }
            SsaInstruction::UnaryOp { right, .. } => is_operand_invariant(right),
            // A global is invariant only while nothing in the loop can write it: a store to it, or a
            // call (which may run any code, including another thread's `lock`/`unlock` protected update)
            SsaInstruction::LoadGlobal { name, .. } => !func
                .blocks
                .iter()
                .filter(|b| loop_nodes.contains(&b.id))
                .flat_map(|b| b.instructions.iter())
                .any(|i| match i {
                    SsaInstruction::StoreGlobal(n, _) => n == name,
                    SsaInstruction::Call { .. }
                    | SsaInstruction::Await { .. }
                    | SsaInstruction::Suspend { .. } => true,
                    _ => false,
                }),
            _ => false, // Calls already skipped by `has_side_effect`
        }
    }

    fn create_preheader(
        func: &mut SsaFunction,
        header_id: BasicBlockId,
        loop_nodes: &HashSet<BasicBlockId>,
    ) -> BasicBlockId {
        let preheader_id = func.next_block_id();

        let mut outside_preds = Vec::new();

        // 1. Redirect outside predecessors to preheader
        for block in &mut func.blocks {
            if !loop_nodes.contains(&block.id) {
                let mut modified = false;
                match &mut block.terminator {
                    SsaTerminator::Jump(target) => {
                        if *target == header_id {
                            *target = preheader_id;
                            modified = true;
                        }
                    }
                    SsaTerminator::Branch {
                        then_block,
                        else_block,
                        ..
                    } => {
                        if *then_block == header_id {
                            *then_block = preheader_id;
                            modified = true;
                        }
                        if *else_block == header_id {
                            *else_block = preheader_id;
                            modified = true;
                        }
                    }
                    SsaTerminator::Switch {
                        cases,
                        default_block,
                        ..
                    } => {
                        for target in cases.values_mut() {
                            if *target == header_id {
                                *target = preheader_id;
                                modified = true;
                            }
                        }
                        if *default_block == header_id {
                            *default_block = preheader_id;
                            modified = true;
                        }
                    }
                    _ => {}
                }
                if modified {
                    outside_preds.push(block.id);
                }
            }
        }

        // 2. Split Phi nodes in Header
        let header_idx = func.blocks.iter().position(|b| b.id == header_id).unwrap();
        let mut preheader_phis = Vec::new();

        let mut i = 0;
        while i < func.blocks[header_idx].phi_nodes.len() {
            let mut outside_incoming = Vec::new();

            // Extract edges from outside the loop
            func.blocks[header_idx].phi_nodes[i]
                .incoming
                .retain(|(pred, val)| {
                    if outside_preds.contains(pred) {
                        outside_incoming.push((*pred, *val));
                        false
                    } else {
                        true // Keep back-edges
                    }
                });

            if !outside_incoming.is_empty() {
                // If there's only 1 outside edge, we don't strictly *need* a new Phi in the preheader,
                // but for strict SSA conformity it's easier to just build it or just use an Assign.
                // Wait, if it's 1 edge, it can't be a Phi. A Phi must have >1 incoming.
                // Actually, a preheader with 1 incoming edge doesn't need a Phi, it just passes the value directly!

                let pre_var = if outside_incoming.len() == 1 {
                    outside_incoming[0].1 // Just use the direct variable!
                } else {
                    // We must create a new variable and a new Phi node in the preheader
                    let target_var = func.blocks[header_idx].phi_nodes[i].target;
                    let ty = func
                        .variables
                        .iter()
                        .find(|v| v.id == target_var)
                        .unwrap()
                        .ty
                        .clone();

                    let new_id = SsaVariableId(func.variables.len() as u32);
                    func.variables.push(SsaVariable {
                        id: new_id,
                        original_local: LocalId(0),
                        version: 0,
                        ty,
                    });

                    preheader_phis.push(PhiNode {
                        target: new_id,
                        incoming: outside_incoming,
                    });

                    new_id
                };

                // Add the preheader edge to the Header's Phi node
                func.blocks[header_idx].phi_nodes[i]
                    .incoming
                    .push((preheader_id, pre_var));
            }

            i += 1;
        }

        // 3. Create the Preheader block
        func.blocks.push(SsaBlock {
            id: preheader_id,
            phi_nodes: preheader_phis,
            instructions: Vec::new(),
            terminator: SsaTerminator::Jump(header_id),
        });

        preheader_id
    }

    fn compute_predecessors(func: &SsaFunction) -> HashMap<BasicBlockId, Vec<BasicBlockId>> {
        let mut preds: HashMap<BasicBlockId, Vec<BasicBlockId>> = HashMap::new();
        for block in &func.blocks {
            preds.entry(block.id).or_default();
            match &block.terminator {
                SsaTerminator::Jump(target) => {
                    preds.entry(*target).or_default().push(block.id);
                }
                SsaTerminator::Branch {
                    then_block,
                    else_block,
                    ..
                } => {
                    preds.entry(*then_block).or_default().push(block.id);
                    if then_block != else_block {
                        preds.entry(*else_block).or_default().push(block.id);
                    }
                }
                _ => {}
            }
        }
        preds
    }

    fn compute_successors(func: &SsaFunction) -> HashMap<BasicBlockId, Vec<BasicBlockId>> {
        let mut succs: HashMap<BasicBlockId, Vec<BasicBlockId>> = HashMap::new();
        for block in &func.blocks {
            let mut s = Vec::new();
            match &block.terminator {
                SsaTerminator::Jump(target) => {
                    s.push(*target);
                }
                SsaTerminator::Branch {
                    then_block,
                    else_block,
                    ..
                } => {
                    s.push(*then_block);
                    if then_block != else_block {
                        s.push(*else_block);
                    }
                }
                _ => {}
            }
            succs.insert(block.id, s);
        }
        succs
    }

    fn compute_dominators(
        func: &SsaFunction,
        preds: &HashMap<BasicBlockId, Vec<BasicBlockId>>,
    ) -> HashMap<BasicBlockId, HashSet<BasicBlockId>> {
        let mut all_blocks = HashSet::new();
        for block in &func.blocks {
            all_blocks.insert(block.id);
        }

        let mut doms: HashMap<BasicBlockId, HashSet<BasicBlockId>> = HashMap::new();
        let entry_id = func.blocks[0].id;

        for block in &func.blocks {
            if block.id == entry_id {
                let mut s = HashSet::new();
                s.insert(entry_id);
                doms.insert(entry_id, s);
            } else {
                doms.insert(block.id, all_blocks.clone());
            }
        }

        let mut changed = true;
        while changed {
            changed = false;

            for block in &func.blocks {
                if block.id == entry_id {
                    continue;
                }

                let p_list = preds.get(&block.id).unwrap();
                if p_list.is_empty() {
                    continue;
                }

                let mut new_dom: HashSet<BasicBlockId> = doms.get(&p_list[0]).unwrap().clone();
                for p in p_list.iter().skip(1) {
                    let p_dom = doms.get(p).unwrap();
                    new_dom.retain(|x| p_dom.contains(x));
                }

                new_dom.insert(block.id);

                if new_dom != *doms.get(&block.id).unwrap() {
                    doms.insert(block.id, new_dom);
                    changed = true;
                }
            }
        }

        doms
    }

    fn compute_def_map(func: &SsaFunction) -> HashMap<SsaVariableId, BasicBlockId> {
        let mut map = HashMap::new();
        for block in &func.blocks {
            for phi in &block.phi_nodes {
                map.insert(phi.target, block.id);
            }
            for inst in &block.instructions {
                match inst {
                    SsaInstruction::Assign(target, _) => {
                        map.insert(*target, block.id);
                    }
                    SsaInstruction::BinaryOp { target, .. } => {
                        map.insert(*target, block.id);
                    }
                    SsaInstruction::UnaryOp { target, .. } => {
                        map.insert(*target, block.id);
                    }
                    SsaInstruction::Call {
                        target: Some(target),
                        ..
                    } => {
                        map.insert(*target, block.id);
                    }

                    SsaInstruction::Format { target, .. } => {
                        map.insert(*target, block.id);
                    }
                    _ => {}
                }
            }
        }
        map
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

            ssa_funcs.push(ssa_func);
        }

        SsaProgram {
            functions: ssa_funcs,
        }
    }

    #[test]
    fn test_licm_hoisting() {
        // v1 = mul a, b is invariant and should be hoisted.
        let ssa = compile_to_ssa(
            r#"
            func main(int a, int b) -> int {
                int i = 0;
                int sum = 0;
                int v1 = 0;
                while (i < 10) {
                    v1 = a * b; // Invariant
                    sum = sum + v1;
                    i = i + 1;
                }
                return sum;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        pipeline.add_pass(Box::new(LoopInvariantCodeMotion));

        let opt_ssa = pipeline.optimize(ssa).ssa;
        let func = &opt_ssa.functions[0];

        // Find if a preheader was created and if `a * b` is in it.
        // A preheader is a block that jumps directly to the loop header.
        let mut hoisted_mul = false;
        for block in &func.blocks {
            if let SsaTerminator::Jump(_) = block.terminator {
                for inst in &block.instructions {
                    if let SsaInstruction::BinaryOp {
                        op: HirBinaryOp::Mul,
                        ..
                    } = inst
                    {
                        hoisted_mul = true;
                    }
                }
            }
        }

        assert!(
            hoisted_mul,
            "The multiplication should be hoisted to the preheader"
        );
    }
}
