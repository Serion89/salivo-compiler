// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::mir::{BasicBlockId, MirFunction, Terminator};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    Unconditional,
    ThenBranch,
    ElseBranch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edge {
    pub from: BasicBlockId,
    pub to: BasicBlockId,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone)]
pub struct CfgBlock {
    pub id: BasicBlockId,
    pub predecessors: Vec<BasicBlockId>,
    pub successors: Vec<BasicBlockId>,
}

#[derive(Debug, Clone)]
pub struct ControlFlowGraph {
    pub function_name: String,
    pub entry: BasicBlockId,
    pub exits: Vec<BasicBlockId>,
    pub blocks: HashMap<BasicBlockId, CfgBlock>,
    pub edges: Vec<Edge>,
}

pub struct CfgBuilder;

impl CfgBuilder {
    pub fn build(func: &MirFunction) -> Result<ControlFlowGraph, String> {
        if func.blocks.is_empty() {
            return Err("Cannot build CFG for empty MIR function".to_string());
        }

        let entry = func.blocks[0].id;
        let mut blocks = HashMap::new();
        let mut edges = Vec::new();
        let mut exits = Vec::new();

        // 1. Initialize blocks map
        for block in &func.blocks {
            blocks.insert(
                block.id,
                CfgBlock {
                    id: block.id,
                    predecessors: Vec::new(),
                    successors: Vec::new(),
                },
            );
        }

        // 2. Discover edges and exits
        for block in &func.blocks {
            match &block.terminator {
                Terminator::Return(_) => {
                    exits.push(block.id);
                }
                Terminator::Jump(target) => {
                    if !blocks.contains_key(target) {
                        return Err(format!(
                            "Target block {:?} does not exist in function",
                            target
                        ));
                    }
                    edges.push(Edge {
                        from: block.id,
                        to: *target,
                        kind: EdgeKind::Unconditional,
                    });
                }
                Terminator::Branch {
                    then_block,
                    else_block,
                    ..
                } => {
                    if !blocks.contains_key(then_block) || !blocks.contains_key(else_block) {
                        return Err("Branch target block does not exist".to_string());
                    }
                    edges.push(Edge {
                        from: block.id,
                        to: *then_block,
                        kind: EdgeKind::ThenBranch,
                    });
                    edges.push(Edge {
                        from: block.id,
                        to: *else_block,
                        kind: EdgeKind::ElseBranch,
                    });
                }
                Terminator::Switch {
                    cases,
                    default_block,
                    ..
                } => {
                    let mut sorted_cases: Vec<_> = cases.iter().collect();
                    sorted_cases.sort_by_key(|(k, _)| k.as_str());
                    for (_k, to) in sorted_cases {
                        edges.push(Edge {
                            from: block.id,
                            to: *to,
                            kind: EdgeKind::Unconditional,
                        });
                    }
                    edges.push(Edge {
                        from: block.id,
                        to: *default_block,
                        kind: EdgeKind::Unconditional,
                    });
                }
                Terminator::Unreachable => {
                    // No outgoing edges
                }
            }
        }

        // 3. Populate successors and predecessors
        for edge in &edges {
            if let Some(from_node) = blocks.get_mut(&edge.from) {
                if !from_node.successors.contains(&edge.to) {
                    from_node.successors.push(edge.to);
                }
            }
            if let Some(to_node) = blocks.get_mut(&edge.to) {
                if !to_node.predecessors.contains(&edge.from) {
                    to_node.predecessors.push(edge.from);
                }
            }
        }

        let cfg = ControlFlowGraph {
            function_name: func.name.clone(),
            entry,
            exits,
            blocks,
            edges,
        };

        cfg.validate()?;
        Ok(cfg)
    }
}

impl ControlFlowGraph {
    pub fn validate(&self) -> Result<(), String> {
        // Entry block must exist
        if !self.blocks.contains_key(&self.entry) {
            return Err("Entry block missing from CFG".to_string());
        }

        // Pred / Succ symmetry
        for (id, block) in &self.blocks {
            for succ in &block.successors {
                let succ_node = self
                    .blocks
                    .get(succ)
                    .ok_or_else(|| format!("Successor {:?} not found", succ))?;
                if !succ_node.predecessors.contains(id) {
                    return Err(format!(
                        "Block {:?} is successor of {:?}, but {:?} is not in predecessors",
                        succ, id, id
                    ));
                }
            }
            for pred in &block.predecessors {
                let pred_node = self
                    .blocks
                    .get(pred)
                    .ok_or_else(|| format!("Predecessor {:?} not found", pred))?;
                if !pred_node.successors.contains(id) {
                    return Err(format!(
                        "Block {:?} is predecessor of {:?}, but {:?} is not in successors",
                        pred, id, id
                    ));
                }
            }
        }

        Ok(())
    }

    /// Depth-First Search traversal starting from Entry
    pub fn dfs(&self) -> Vec<BasicBlockId> {
        let mut visited = HashSet::new();
        let mut order = Vec::new();
        let mut stack = vec![self.entry];

        while let Some(curr) = stack.pop() {
            if visited.insert(curr) {
                order.push(curr);
                if let Some(node) = self.blocks.get(&curr) {
                    for succ in node.successors.iter().rev() {
                        if !visited.contains(succ) {
                            stack.push(*succ);
                        }
                    }
                }
            }
        }
        order
    }

    /// Breadth-First Search traversal starting from Entry
    pub fn bfs(&self) -> Vec<BasicBlockId> {
        let mut visited = HashSet::new();
        let mut order = Vec::new();
        let mut queue = VecDeque::new();

        visited.insert(self.entry);
        queue.push_back(self.entry);

        while let Some(curr) = queue.pop_front() {
            order.push(curr);
            if let Some(node) = self.blocks.get(&curr) {
                for succ in &node.successors {
                    if visited.insert(*succ) {
                        queue.push_back(*succ);
                    }
                }
            }
        }
        order
    }

    /// Post-Order traversal
    pub fn post_order(&self) -> Vec<BasicBlockId> {
        let mut visited = HashSet::new();
        let mut order = Vec::new();
        self.post_order_dfs(self.entry, &mut visited, &mut order);
        order
    }

    fn post_order_dfs(
        &self,
        node: BasicBlockId,
        visited: &mut HashSet<BasicBlockId>,
        order: &mut Vec<BasicBlockId>,
    ) {
        visited.insert(node);
        if let Some(block) = self.blocks.get(&node) {
            for succ in &block.successors {
                if !visited.contains(succ) {
                    self.post_order_dfs(*succ, visited, order);
                }
            }
        }
        order.push(node);
    }

    /// Reverse Post-Order (RPO) traversal - ideal for forward dataflow analysis and SSA construction
    pub fn reverse_post_order(&self) -> Vec<BasicBlockId> {
        let mut po = self.post_order();
        po.reverse();
        po
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hir_lowering::HirLowering;
    use crate::mir::MirProgram;
    use crate::mir_lowering::MirLowering;
    use salivo_frontend::lexer::core::Lexer;
    use salivo_frontend::parser::Parser;
    use salivo_semantic::analyzer::SemanticAnalyzer;

    fn parse_to_mir(source: &str) -> MirProgram {
        let lexer = Lexer::new(source);
        let tokens = lexer.lex().unwrap();
        let mut parser = Parser::new(tokens);
        let program = parser.parse().unwrap();

        let analyzer = SemanticAnalyzer::new();
        let model = analyzer.analyze(&program).unwrap();

        let hir_lowering = HirLowering::new(&model);
        let hir = hir_lowering.lower(&program).unwrap();

        let mut mir_lowering = MirLowering::new();
        mir_lowering.lower(&hir).unwrap()
    }

    #[test]
    fn test_linear_cfg() {
        let mir = parse_to_mir(
            r#"
            func main() -> int {
                int x = 10;
                return x;
            }
        "#,
        );
        let cfg = CfgBuilder::build(&mir.functions[0]).unwrap();
        assert_eq!(cfg.entry, BasicBlockId(0));
        assert!(cfg.exits.contains(&BasicBlockId(0)) || cfg.exits.contains(&BasicBlockId(1)));
        assert!(cfg.validate().is_ok());
    }

    #[test]
    fn test_if_else_cfg() {
        let mir = parse_to_mir(
            r#"
            func test(bool cond) -> int {
                if (cond) {
                    return 1;
                } else {
                    return 0;
                }
            }
        "#,
        );
        let cfg = CfgBuilder::build(&mir.functions[0]).unwrap();
        assert!(cfg.validate().is_ok());

        let entry_node = &cfg.blocks[&cfg.entry];
        assert_eq!(entry_node.successors.len(), 2);
    }

    #[test]
    fn test_while_loop_cfg() {
        let mir = parse_to_mir(
            r#"
            func count() {
                int i = 0;
                while (i < 10) {
                    i = i + 1;
                }
            }
        "#,
        );
        let cfg = CfgBuilder::build(&mir.functions[0]).unwrap();
        assert!(cfg.validate().is_ok());

        let rpo = cfg.reverse_post_order();
        assert!(!rpo.is_empty());
        assert_eq!(rpo[0], cfg.entry);
    }
}
