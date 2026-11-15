// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::cfg::ControlFlowGraph;
use crate::mir::BasicBlockId;
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct DominatorTree {
    pub entry: BasicBlockId,
    /// Maps a block to its immediate dominator. Entry maps to None.
    pub idoms: HashMap<BasicBlockId, Option<BasicBlockId>>,
    /// Maps a block to the list of blocks it immediately dominates.
    pub children: HashMap<BasicBlockId, Vec<BasicBlockId>>,
}

impl DominatorTree {
    /// Builds the Dominator Tree using the Cooper-Harvey-Kennedy algorithm.
    /// It is fast, simple, and well-suited for typical reducible CFGs.
    pub fn build(cfg: &ControlFlowGraph) -> Result<Self, String> {
        let entry = cfg.entry;

        // 1. Get Reverse Post Order
        let rpo = cfg.reverse_post_order();

        // rpo_index maps a block to its position in the RPO list for fast comparison
        let mut rpo_index: HashMap<BasicBlockId, usize> = HashMap::new();
        for (idx, &block) in rpo.iter().enumerate() {
            rpo_index.insert(block, idx);
        }

        // 2. Initialize idoms array
        // We represent 'undefined' as missing from the idoms map.
        let mut idoms: HashMap<BasicBlockId, BasicBlockId> = HashMap::new();
        idoms.insert(entry, entry); // entry idom is itself during calculation

        // 3. Iteratively compute immediate dominators
        let mut changed = true;
        while changed {
            changed = false;

            // Process all nodes in RPO except the entry node (which is at index 0)
            for &b in rpo.iter().skip(1) {
                let node = &cfg.blocks[&b];

                // Find first processed predecessor
                let mut new_idom = None;
                for &p in &node.predecessors {
                    if idoms.contains_key(&p) {
                        new_idom = Some(p);
                        break;
                    }
                }

                let mut new_idom_val = new_idom.ok_or_else(|| {
                    format!(
                        "Block {:?} has no processed predecessor. Is it unreachable?",
                        b
                    )
                })?;

                // Intersect with other processed predecessors
                for &p in &node.predecessors {
                    if p != new_idom_val && idoms.contains_key(&p) {
                        new_idom_val = Self::intersect(p, new_idom_val, &idoms, &rpo_index);
                    }
                }

                if idoms.get(&b) != Some(&new_idom_val) {
                    idoms.insert(b, new_idom_val);
                    changed = true;
                }
            }
        }

        // 4. Construct the tree (children arrays)
        let mut final_idoms = HashMap::new();
        let mut children = HashMap::new();
        for &block in &rpo {
            children.insert(block, Vec::new());
        }

        let mut sorted_idoms: Vec<_> = idoms.iter().collect();
        sorted_idoms.sort_by_key(|(b, _)| b.0);

        for (&block, &idom) in sorted_idoms {
            if block == entry {
                final_idoms.insert(block, None);
            } else {
                final_idoms.insert(block, Some(idom));
                children.entry(idom).or_insert_with(Vec::new).push(block);
            }
        }

        for ch in children.values_mut() {
            ch.sort_by_key(|b| b.0);
        }

        let tree = Self {
            entry,
            idoms: final_idoms,
            children,
        };

        tree.validate(cfg)?;
        Ok(tree)
    }

    /// Helper for the Cooper-Harvey-Kennedy algorithm to find the lowest common ancestor.
    fn intersect(
        mut b1: BasicBlockId,
        mut b2: BasicBlockId,
        idoms: &HashMap<BasicBlockId, BasicBlockId>,
        rpo_index: &HashMap<BasicBlockId, usize>,
    ) -> BasicBlockId {
        while b1 != b2 {
            while rpo_index[&b1] > rpo_index[&b2] {
                b1 = idoms[&b1];
            }
            while rpo_index[&b2] > rpo_index[&b1] {
                b2 = idoms[&b2];
            }
        }
        b1
    }

    /// Returns the immediate dominator of the given block, if it exists.
    pub fn immediate_dominator(&self, block: BasicBlockId) -> Option<BasicBlockId> {
        self.idoms.get(&block).copied().flatten()
    }

    /// Returns the list of blocks immediately dominated by the given block.
    pub fn children(&self, block: BasicBlockId) -> &[BasicBlockId] {
        self.children
            .get(&block)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// Checks if block `a` strictly dominates block `b`.
    /// `a` dominates `b` if `a` is an ancestor of `b` in the dominator tree.
    /// By definition, every block dominates itself (handled here as returning true if a == b).
    pub fn dominates(&self, a: BasicBlockId, b: BasicBlockId) -> bool {
        if a == b {
            return true;
        }
        let mut curr = b;
        while let Some(idom) = self.immediate_dominator(curr) {
            if idom == a {
                return true;
            }
            curr = idom;
        }
        false
    }

    /// Returns a pre-order traversal of the dominator tree.
    pub fn preorder(&self) -> Vec<BasicBlockId> {
        let mut order = Vec::new();
        self.preorder_dfs(self.entry, &mut order);
        order
    }

    fn preorder_dfs(&self, node: BasicBlockId, order: &mut Vec<BasicBlockId>) {
        order.push(node);
        for &child in self.children(node) {
            self.preorder_dfs(child, order);
        }
    }

    /// Returns a post-order traversal of the dominator tree.
    pub fn postorder(&self) -> Vec<BasicBlockId> {
        let mut order = Vec::new();
        self.postorder_dfs(self.entry, &mut order);
        order
    }

    fn postorder_dfs(&self, node: BasicBlockId, order: &mut Vec<BasicBlockId>) {
        for &child in self.children(node) {
            self.postorder_dfs(child, order);
        }
        order.push(node);
    }

    fn validate(&self, cfg: &ControlFlowGraph) -> Result<(), String> {
        // Entry dominates all reachable blocks
        let reachable = cfg.reverse_post_order();
        for &block in &reachable {
            if !self.dominates(self.entry, block) {
                return Err(format!(
                    "Entry block does not dominate reachable block {:?}",
                    block
                ));
            }
            if block != self.entry && self.immediate_dominator(block).is_none() {
                return Err(format!(
                    "Reachable block {:?} (not entry) has no immediate dominator",
                    block
                ));
            }
        }
        Ok(())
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

    fn parse_to_cfg(source: &str) -> ControlFlowGraph {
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

        CfgBuilder::build(&mir.functions[0]).unwrap()
    }

    #[test]
    fn test_linear_dominators() {
        let cfg = parse_to_cfg(
            r#"
            func main() -> int {
                int x = 10;
                return x;
            }
        "#,
        );
        let dom_tree = DominatorTree::build(&cfg).unwrap();

        // Entry dominates all
        let rpo = cfg.reverse_post_order();
        for block in rpo {
            assert!(dom_tree.dominates(cfg.entry, block));
        }
    }

    #[test]
    fn test_if_else_dominators() {
        let cfg = parse_to_cfg(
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
        let dom_tree = DominatorTree::build(&cfg).unwrap();

        let entry = cfg.entry;
        let mut exit_block = None;
        let mut then_block = None;
        let mut else_block = None;

        for &block in &cfg.reverse_post_order() {
            if block != entry {
                let preds = &cfg.blocks[&block].predecessors;
                if preds.len() > 1 {
                    exit_block = Some(block);
                } else if cfg.blocks[&entry].successors.contains(&block) {
                    if then_block.is_none() {
                        then_block = Some(block);
                    } else {
                        else_block = Some(block);
                    }
                }
            }
        }

        let exit = exit_block.unwrap();

        // Entry should immediately dominate the exit block because path splits at entry and merges at exit
        assert_eq!(dom_tree.immediate_dominator(exit), Some(entry));

        // Entry should dominate branches
        assert_eq!(
            dom_tree.immediate_dominator(then_block.unwrap()),
            Some(entry)
        );
        assert_eq!(
            dom_tree.immediate_dominator(else_block.unwrap()),
            Some(entry)
        );
    }

    #[test]
    fn test_loop_dominators() {
        let cfg = parse_to_cfg(
            r#"
            func loop() {
                int i = 0;
                while (i < 10) {
                    i = i + 1;
                }
            }
        "#,
        );
        let dom_tree = DominatorTree::build(&cfg).unwrap();

        // Entry dominates everything.
        let entry = cfg.entry;
        for &block in &cfg.reverse_post_order() {
            assert!(dom_tree.dominates(entry, block));
        }
    }
}
