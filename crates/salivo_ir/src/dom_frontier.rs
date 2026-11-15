// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::cfg::ControlFlowGraph;
use crate::dom::DominatorTree;
use crate::mir::BasicBlockId;
use std::collections::{HashMap, HashSet};

/// Represents the Dominance Frontiers for a Control Flow Graph.
/// The dominance frontier of a block `A` is the set of all blocks `B` such that
/// `A` dominates an immediate predecessor of `B`, but `A` does not strictly dominate `B`.
/// Intuitively, these are the blocks where `A`'s dominance "stops" and merges with other paths.
#[derive(Debug, Clone)]
pub struct DominanceFrontier {
    /// Maps a BasicBlockId to the set of blocks in its dominance frontier.
    pub frontiers: HashMap<BasicBlockId, HashSet<BasicBlockId>>,
}

impl DominanceFrontier {
    /// Builds the Dominance Frontier for a CFG using its Dominator Tree.
    /// This uses the classic algorithm by Cytron et al.
    /// It operates only on join nodes (nodes with multiple predecessors) and walks up the
    /// dominator tree to populate the frontiers.
    pub fn build(cfg: &ControlFlowGraph, dom_tree: &DominatorTree) -> Result<Self, String> {
        let mut frontiers: HashMap<BasicBlockId, HashSet<BasicBlockId>> = HashMap::new();

        // Initialize an empty frontier set for every block in the CFG
        for &block in cfg.blocks.keys() {
            frontiers.insert(block, HashSet::new());
        }

        // Iterate over all blocks that have multiple predecessors (Join points)
        for (&b, node) in &cfg.blocks {
            // A node must have at least 2 predecessors to be a merge point.
            // A frontier node is always a merge point.
            if node.predecessors.len() >= 2 {
                // Unreachable blocks might not have an immediate dominator
                if dom_tree.immediate_dominator(b).is_none() && b != cfg.entry {
                    continue; // Skip unreachable blocks
                }

                // The immediate dominator of `b`
                let idom_b = dom_tree.immediate_dominator(b).unwrap_or(b);

                // For each predecessor of the join point
                for &p in &node.predecessors {
                    // Only process predecessors that are reachable and in the dominator tree
                    if dom_tree.immediate_dominator(p).is_none() && p != cfg.entry {
                        continue;
                    }

                    let mut runner = p;

                    // Walk up the dominator tree until we hit the immediate dominator of 'b'
                    while runner != idom_b {
                        // Add 'b' to the dominance frontier of 'runner'
                        if let Some(frontier_set) = frontiers.get_mut(&runner) {
                            frontier_set.insert(b);
                        }

                        // Move up to the immediate dominator of runner
                        if runner == cfg.entry {
                            break; // Stop at entry block
                        }

                        runner = dom_tree.immediate_dominator(runner).ok_or_else(|| {
                            format!("Reachable Block {:?} has no immediate dominator during frontier walk", runner)
                        })?;
                    }
                }
            }
        }

        Ok(Self { frontiers })
    }

    /// Returns the dominance frontier of a specific block.
    /// Returns an empty slice if the block is not found or has no frontier.
    pub fn frontier(&self, block: BasicBlockId) -> Vec<BasicBlockId> {
        self.frontiers
            .get(&block)
            .map(|f| f.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Checks if `frontier_block` is in the dominance frontier of `block`.
    pub fn contains(&self, block: BasicBlockId, frontier_block: BasicBlockId) -> bool {
        self.frontiers
            .get(&block)
            .map(|f| f.contains(&frontier_block))
            .unwrap_or(false)
    }

    /// Returns an iterator over the dominance frontier of a specific block.
    pub fn iter(&self, block: BasicBlockId) -> impl Iterator<Item = &BasicBlockId> {
        self.frontiers
            .get(&block)
            .into_iter()
            .flat_map(|f| f.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfg::CfgBuilder;
    use crate::hir_lowering::HirLowering;
    use crate::mir_lowering::MirLowering;
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;
    use salivo_semantic::analyzer::SemanticAnalyzer;

    fn parse_to_cfg_and_dom(source: &str) -> (ControlFlowGraph, DominatorTree) {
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

        let cfg = CfgBuilder::build(&mir.functions[0]).unwrap();
        let dom = DominatorTree::build(&cfg).unwrap();
        (cfg, dom)
    }

    #[test]
    fn test_linear_frontier() {
        let (cfg, dom) = parse_to_cfg_and_dom(
            r#"
            func main() -> int {
                int x = 10;
                int y = 20;
                return x + y;
            }
        "#,
        );

        let frontier = DominanceFrontier::build(&cfg, &dom).unwrap();

        // Linear code has no join points, thus all frontiers must be empty
        for block in cfg.blocks.keys() {
            assert!(frontier.frontier(*block).is_empty());
        }
    }

    #[test]
    fn test_if_else_frontier() {
        // Diamond CFG
        let (cfg, dom) = parse_to_cfg_and_dom(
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

        let df = DominanceFrontier::build(&cfg, &dom).unwrap();

        let entry = cfg.entry;

        // Find the merge block (exit) and the branches
        let mut merge_block = None;
        let mut then_block = None;
        let mut else_block = None;

        for &block in &cfg.reverse_post_order() {
            if block != entry {
                let preds = &cfg.blocks[&block].predecessors;
                if preds.len() > 1 {
                    merge_block = Some(block);
                } else if cfg.blocks[&entry].successors.contains(&block) {
                    if then_block.is_none() {
                        then_block = Some(block);
                    } else {
                        else_block = Some(block);
                    }
                }
            }
        }

        let merge = merge_block.unwrap();
        let t_block = then_block.unwrap();
        let e_block = else_block.unwrap();

        // For a diamond graph, the dominance frontier of both branches should be the merge block.
        // Because the branches dominate their paths but their dominance stops right before the merge block.
        assert!(df.contains(t_block, merge));
        assert!(df.contains(e_block, merge));

        // The entry block strictly dominates the merge block, so its frontier is empty
        assert!(df.frontier(entry).is_empty());
    }

    #[test]
    fn test_loop_frontier() {
        let (cfg, dom) = parse_to_cfg_and_dom(
            r#"
            func loop() {
                int i = 0;
                while (i < 10) {
                    i = i + 1;
                }
            }
        "#,
        );

        let df = DominanceFrontier::build(&cfg, &dom).unwrap();

        // In a loop, the loop header (condition block) merges control flow from the entry block and the loop latch.
        // Thus, the condition block is a join point.
        let mut join_points = Vec::new();
        for (&block, node) in &cfg.blocks {
            if node.predecessors.len() > 1 {
                join_points.push(block);
            }
        }

        assert_eq!(join_points.len(), 1);
        let header = join_points[0];

        // The loop body (the latch) branches back to the header. The header's dominance over the latch stops at the header itself!
        // So the header is in the dominance frontier of the latch.
        // Wait, is the header in its own dominance frontier? Usually yes in standard while loops.

        // Find the block that jumps back to the header (the latch)
        let mut latch = None;
        for &p in &cfg.blocks[&header].predecessors {
            if p != cfg.entry {
                latch = Some(p);
            }
        }

        assert!(df.contains(latch.unwrap(), header));
    }
}
