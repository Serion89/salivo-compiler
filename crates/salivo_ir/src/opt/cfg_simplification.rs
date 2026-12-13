// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::mir::{BasicBlockId, MirConstant};
use crate::opt::{OptimizationPass, OptimizationStats};
use crate::ssa::{SsaFunction, SsaInstruction, SsaOperand, SsaProgram, SsaTerminator};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Instant;

pub struct CfgSimplification;

impl OptimizationPass for CfgSimplification {
    fn name(&self) -> &'static str {
        "CFG Simplification"
    }

    fn run(&mut self, program: &mut SsaProgram) -> OptimizationStats {
        let start = Instant::now();
        let mut stats = OptimizationStats::default();

        for func in &mut program.functions {
            Self::simplify_function(func, &mut stats);
        }

        stats.time = start.elapsed();
        stats
    }
}

impl CfgSimplification {
    fn simplify_function(func: &mut SsaFunction, stats: &mut OptimizationStats) {
        let mut changed = true;

        while changed {
            changed = false;
            stats.blocks_examined += func.blocks.len();

            let preds = Self::compute_predecessors(func);
            let succs = Self::compute_successors(func);

            if Self::remove_unreachable_blocks(func, &preds, &succs, stats) {
                changed = true;
                continue;
            }

            if Self::simplify_constant_and_identical_branches(func, stats) {
                changed = true;
                continue;
            }

            if Self::merge_linear_blocks(func, &preds, &succs, stats) {
                changed = true;
                continue;
            }

            if Self::remove_empty_blocks(func, &preds, &succs, stats) {
                changed = true;
                continue;
            }
        }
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

    pub(crate) fn remove_incoming_phi_edge(
        func: &mut SsaFunction,
        target: BasicBlockId,
        from: BasicBlockId,
    ) {
        if let Some(block) = func.blocks.iter_mut().find(|b| b.id == target) {
            let mut i = 0;
            while i < block.phi_nodes.len() {
                block.phi_nodes[i]
                    .incoming
                    .retain(|(pred, _)| *pred != from);
                if block.phi_nodes[i].incoming.len() == 1 {
                    let phi = block.phi_nodes.remove(i);
                    let target_var = phi.target;
                    let src_var = phi.incoming[0].1;
                    block.instructions.insert(
                        0,
                        SsaInstruction::Assign(target_var, SsaOperand::Variable(src_var)),
                    );
                } else if block.phi_nodes[i].incoming.is_empty() {
                    block.phi_nodes.remove(i);
                } else {
                    i += 1;
                }
            }
        }
    }

    fn replace_incoming_phi_edge(
        func: &mut SsaFunction,
        target: BasicBlockId,
        old_from: BasicBlockId,
        new_from: BasicBlockId,
    ) {
        if let Some(block) = func.blocks.iter_mut().find(|b| b.id == target) {
            for phi in &mut block.phi_nodes {
                for (pred, _) in &mut phi.incoming {
                    if *pred == old_from {
                        *pred = new_from;
                    }
                }
            }
        }
    }

    fn remove_unreachable_blocks(
        func: &mut SsaFunction,
        _preds: &HashMap<BasicBlockId, Vec<BasicBlockId>>,
        succs: &HashMap<BasicBlockId, Vec<BasicBlockId>>,
        stats: &mut OptimizationStats,
    ) -> bool {
        if func.blocks.is_empty() {
            return false;
        }

        let entry_id = func.blocks[0].id;
        let mut visited = HashSet::new();
        let mut queue = VecDeque::new();

        visited.insert(entry_id);
        queue.push_back(entry_id);

        while let Some(node) = queue.pop_front() {
            if let Some(neighbors) = succs.get(&node) {
                for next in neighbors {
                    if visited.insert(*next) {
                        queue.push_back(*next);
                    }
                }
            }
        }

        let original_len = func.blocks.len();

        // Remove dead edges from successor Phi nodes BEFORE deleting the blocks
        for block in &func.blocks {
            if !visited.contains(&block.id) {
                if let Some(neighbors) = succs.get(&block.id) {
                    for next in neighbors {
                        if visited.contains(next) { // If next is alive, we must update its Phis
                             // Wait! we need mutable access.
                        }
                    }
                }
            }
        }

        // We need to do this carefully due to borrowing.
        let mut dead_edges = Vec::new();
        for block in &func.blocks {
            if !visited.contains(&block.id) {
                if let Some(neighbors) = succs.get(&block.id) {
                    for next in neighbors {
                        if visited.contains(next) {
                            dead_edges.push((block.id, *next));
                        }
                    }
                }
            }
        }

        for (dead_pred, alive_succ) in dead_edges {
            Self::remove_incoming_phi_edge(func, alive_succ, dead_pred);
        }

        func.blocks.retain(|b| visited.contains(&b.id));

        let removed = original_len - func.blocks.len();
        if removed > 0 {
            stats.blocks_removed += removed;
            return true;
        }

        false
    }

    fn simplify_constant_and_identical_branches(
        func: &mut SsaFunction,
        stats: &mut OptimizationStats,
    ) -> bool {
        let mut changed = false;
        let mut dead_edges = Vec::new();

        for block in &mut func.blocks {
            if let SsaTerminator::Branch {
                condition,
                then_block,
                else_block,
            } = &block.terminator
            {
                if then_block == else_block {
                    dead_edges.push((block.id, *then_block, *else_block, true));
                // Identical targets
                } else if let SsaOperand::Constant(MirConstant::Bool(val)) = condition {
                    dead_edges.push((block.id, *then_block, *else_block, *val));
                }
            }
        }

        for (block_id, then_block, else_block, val) in dead_edges {
            let target = if val { then_block } else { else_block };
            let dead_target = if val { else_block } else { then_block };

            // If targets were identical, there is no dead target to remove edges from (since they only added 1 edge anyway).
            if then_block != else_block {
                Self::remove_incoming_phi_edge(func, dead_target, block_id);
            }

            // Change Terminator to Jump
            if let Some(block) = func.blocks.iter_mut().find(|b| b.id == block_id) {
                block.terminator = SsaTerminator::Jump(target);
                stats.branches_simplified += 1;
                changed = true;
            }
        }

        changed
    }

    fn merge_linear_blocks(
        func: &mut SsaFunction,
        preds: &HashMap<BasicBlockId, Vec<BasicBlockId>>,
        succs: &HashMap<BasicBlockId, Vec<BasicBlockId>>,
        stats: &mut OptimizationStats,
    ) -> bool {
        // Find A -> B where A has 1 succ (B) and B has 1 pred (A)
        let mut merge_pair = None;

        for block_a in &func.blocks {
            let a_succs = succs.get(&block_a.id).unwrap();
            if a_succs.len() == 1 {
                let b_id = a_succs[0];
                if block_a.id == b_id {
                    continue; // Do not merge a block into itself (infinite loop)
                }

                if let Some(b_preds) = preds.get(&b_id) {
                    if b_preds.len() == 1 && b_preds[0] == block_a.id {
                        merge_pair = Some((block_a.id, b_id));
                        break;
                    }
                }
            }
        }

        if let Some((a_id, b_id)) = merge_pair {
            // We can merge B into A!
            // First, extract B.
            let b_idx = func.blocks.iter().position(|b| b.id == b_id).unwrap();
            let mut block_b = func.blocks.remove(b_idx);

            let a_idx = func.blocks.iter().position(|b| b.id == a_id).unwrap();
            let block_a = &mut func.blocks[a_idx];

            // Convert B's Phi nodes into Assigns and put them at the start of B's instructions
            let mut phi_assigns = Vec::new();
            for phi in block_b.phi_nodes {
                // Find the incoming value corresponding to predecessor block A
                let incoming_var = phi
                    .incoming
                    .iter()
                    .find(|(pred, _)| *pred == a_id)
                    .map(|(_, var)| *var)
                    .or_else(|| phi.incoming.first().map(|(_, var)| *var));

                if let Some(var) = incoming_var {
                    phi_assigns.push(SsaInstruction::Assign(
                        phi.target,
                        SsaOperand::Variable(var),
                    ));
                }
            }

            // Append B's instructions to A
            block_a.instructions.extend(phi_assigns);
            block_a.instructions.append(&mut block_b.instructions);

            // A inherits B's terminator
            block_a.terminator = block_b.terminator;

            // We must update B's successors to point to A in their Phi nodes!
            // Since we extracted B, we can just replace incoming edges.
            // B's successors are whatever block_b.terminator points to.
            let b_succs = succs.get(&b_id).cloned().unwrap_or_default();
            for succ_id in b_succs {
                Self::replace_incoming_phi_edge(func, succ_id, b_id, a_id);
            }

            stats.blocks_merged += 1;
            return true;
        }

        false
    }

    fn remove_empty_blocks(
        func: &mut SsaFunction,
        preds: &HashMap<BasicBlockId, Vec<BasicBlockId>>,
        succs: &HashMap<BasicBlockId, Vec<BasicBlockId>>,
        stats: &mut OptimizationStats,
    ) -> bool {
        let mut thread_candidate = None;

        for block in &func.blocks {
            // Block must not be entry block (id 0)
            if block.id.0 == 0 {
                continue;
            }

            // Block must be empty of instructions and phis
            if block.instructions.is_empty() && block.phi_nodes.is_empty() {
                // Block must end in Jump
                if let SsaTerminator::Jump(target_id) = block.terminator {
                    if block.id == target_id {
                        continue; // Self loop
                    }

                    // To avoid creating duplicate edges, check if any predecessor of this block
                    // already has `target_id` as a successor.
                    let b_preds = preds.get(&block.id).unwrap();
                    let mut safe = true;

                    for p in b_preds {
                        if let Some(p_succs) = succs.get(p) {
                            if p_succs.contains(&target_id) {
                                safe = false;
                                break;
                            }
                        }
                    }

                    if safe {
                        thread_candidate = Some((block.id, target_id, b_preds.clone()));
                        break;
                    }
                }
            }
        }

        if let Some((b_id, c_id, b_preds)) = thread_candidate {
            // Update all predecessors to jump to C instead of B
            for p_id in &b_preds {
                if let Some(p_block) = func.blocks.iter_mut().find(|b| b.id == *p_id) {
                    match &mut p_block.terminator {
                        SsaTerminator::Jump(t) => {
                            if *t == b_id {
                                *t = c_id;
                            }
                        }
                        SsaTerminator::Branch {
                            then_block,
                            else_block,
                            ..
                        } => {
                            if *then_block == b_id {
                                *then_block = c_id;
                            }
                            if *else_block == b_id {
                                *else_block = c_id;
                            }
                        }
                        _ => {}
                    }
                }
            }

            // For each predecessor, update C's Phi nodes.
            // Wait, C's Phi nodes originally had `incoming: [(B, val)]`.
            // Now B is gone, and multiple predecessors `P1, P2` now jump to C.
            // C's Phi nodes must now have `incoming: [(P1, val), (P2, val)]`!
            if let Some(c_block) = func.blocks.iter_mut().find(|b| b.id == c_id) {
                for phi in &mut c_block.phi_nodes {
                    // Find the value B passed to C
                    if let Some(idx) = phi.incoming.iter().position(|(p, _)| *p == b_id) {
                        let (_, val) = phi.incoming.remove(idx);

                        // Add an edge for every predecessor of B
                        for p_id in &b_preds {
                            phi.incoming.push((*p_id, val));
                        }
                    }
                }
            }

            // We don't physically remove B here; `remove_unreachable_blocks` will delete it in the next iteration!
            stats.jump_chains_removed += 1;
            return true;
        }

        false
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
    fn test_cfg_simplification_linear_merge() {
        // A -> B linear merge
        let ssa = compile_to_ssa(
            r#"
            func main() -> int {
                int a = 5;
                // Since there are no branches, this lowers to a single block, wait.
                // If there's an if statement, it creates multiple blocks.
                // We'll test empty blocks and constant branches instead to force merging.
                if (true) {
                    a = 10;
                } else {
                    a = 20;
                }
                return a;
            }
        "#,
        );

        let mut pipeline = OptimizationPipeline::new();
        // Constant Propagation and Dead Code elimination shouldn't remove blocks, but CFG simplifier will fold the true branch.
        pipeline.add_pass(Box::new(CfgSimplification));

        let opt_ssa = pipeline.optimize(ssa).ssa;
        let func = &opt_ssa.functions[0];

        // Block 0 branches on `true`, which gets simplified to a Jump.
        // The `false` block becomes unreachable and gets removed.
        // Then Block 0 (Jump to True Block) and True Block (Jump to End) merge into a single linear block!
        // Ultimately, the entire function should collapse into 1 or 2 blocks!
        assert!(func.blocks.len() <= 2, "CFG should be simplified heavily");
    }
}
