// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::hir::{HirBinaryOp, HirUnaryOp};
use crate::mir::{BasicBlockId, LocalId, MirConstant};
use crate::opt::escape_analysis::EscapeAnalysisResult;
use salivo_semantic::types::SemanticType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SsaVariableId(pub u32);

#[derive(Debug, Clone)]
pub struct SsaVariable {
    pub id: SsaVariableId,
    pub original_local: LocalId,
    pub version: usize,
    pub ty: SemanticType,
}

#[derive(Debug, Clone)]
pub struct SsaProgram {
    pub functions: Vec<SsaFunction>,
}

#[derive(Debug, Clone)]
pub struct SsaFunction {
    pub name: String,
    pub is_async: bool,
    pub blocks: Vec<SsaBlock>,
    pub variables: Vec<SsaVariable>,
    pub return_type: SemanticType,
    pub param_count: usize,
    /// Escape analysis results, populated by the EscapeAnalysis pass.
    pub escape_analysis: Option<EscapeAnalysisResult>,
}

impl SsaFunction {
    /// Returns a fresh BasicBlockId strictly greater than any existing block ID in the function.
    pub fn next_block_id(&self) -> BasicBlockId {
        let max_id = self.blocks.iter().map(|b| b.id.0).max().unwrap_or(0);
        BasicBlockId(max_id + 1)
    }

    /// Reorders the blocks into Reverse Post-Order (RPO) based on the CFG.
    /// This restores dominance properties after optimization passes like inlining.
    pub fn reorder_blocks_rpo(&mut self) {
        if self.blocks.is_empty() {
            return;
        }

        let mut successors_map = std::collections::HashMap::new();
        for block in &self.blocks {
            let mut succs = Vec::new();
            match &block.terminator {
                SsaTerminator::Jump(b) => succs.push(*b),
                SsaTerminator::Branch {
                    then_block,
                    else_block,
                    ..
                } => {
                    succs.push(*then_block);
                    succs.push(*else_block);
                }
                SsaTerminator::Switch {
                    cases,
                    default_block,
                    ..
                } => {
                    for v in cases.values() {
                        succs.push(*v);
                    }
                    succs.push(*default_block);
                }
                _ => {}
            }
            successors_map.insert(block.id, succs);
        }

        let entry = self.blocks[0].id;
        let mut visited = std::collections::HashSet::new();
        let mut order = Vec::new();

        fn dfs(
            node: BasicBlockId,
            successors_map: &std::collections::HashMap<BasicBlockId, Vec<BasicBlockId>>,
            visited: &mut std::collections::HashSet<BasicBlockId>,
            order: &mut Vec<BasicBlockId>,
        ) {
            visited.insert(node);
            if let Some(succs) = successors_map.get(&node) {
                for succ in succs {
                    if !visited.contains(succ) {
                        dfs(*succ, successors_map, visited, order);
                    }
                }
            }
            order.push(node);
        }

        dfs(entry, &successors_map, &mut visited, &mut order);
        order.reverse();

        // Also include any unreachable blocks (like block_after that might be dead code, though DCE usually removes them)
        // just to be safe, append them at the end so we don't drop blocks.
        let mut missing = Vec::new();
        for block in &self.blocks {
            if !visited.contains(&block.id) {
                missing.push(block.id);
            }
        }
        order.extend(missing);

        let mut new_blocks = Vec::with_capacity(self.blocks.len());
        for id in order {
            if let Some(pos) = self.blocks.iter().position(|b| b.id == id) {
                new_blocks.push(self.blocks.remove(pos));
            }
        }
        self.blocks = new_blocks;
    }
}

#[derive(Debug, Clone)]
pub struct SsaBlock {
    pub id: BasicBlockId,
    pub phi_nodes: Vec<PhiNode>,
    pub instructions: Vec<SsaInstruction>,
    pub terminator: SsaTerminator,
}

#[derive(Debug, Clone)]
pub struct PhiNode {
    pub target: SsaVariableId,
    pub incoming: Vec<(BasicBlockId, SsaVariableId)>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SsaInstruction {
    Assign(SsaVariableId, SsaOperand),
    BinaryOp {
        target: SsaVariableId,
        op: HirBinaryOp,
        left: SsaOperand,
        right: SsaOperand,
    },
    UnaryOp {
        target: SsaVariableId,
        op: HirUnaryOp,
        right: SsaOperand,
    },
    Call {
        target: Option<SsaVariableId>,
        callee: String,
        args: Vec<SsaOperand>,
    },
    Tuple {
        target: SsaVariableId,
        elements: Vec<SsaOperand>,
    },
    TupleExtract {
        target: SsaVariableId,
        object: SsaOperand,
        index: usize,
    },
    Struct {
        target: SsaVariableId,
        fields: std::collections::HashMap<String, SsaOperand>,
    },
    Enum {
        target: SsaVariableId,
        variant_name: String,
        payload: Option<SsaVariantPayload>,
    },
    FieldAccess {
        target: SsaVariableId,
        object: SsaOperand,
        member: String,
    },
    Discriminant {
        target: SsaVariableId,
        object: SsaOperand,
    },
    /// local = is_variant(object, "VariantName")
    DiscriminantTest {
        target: SsaVariableId,
        object: SsaOperand,
        variant_name: String,
    },
    /// local = extract_payload(object, "VariantName")
    VariantPayload {
        target: SsaVariableId,
        object: SsaOperand,
        variant_name: String,
    },
    /// local = await future
    Await {
        target: SsaVariableId,
        future: SsaOperand,
    },

    /// suspend execution and yield control to the scheduler
    Suspend {
        state: SsaOperand,
    },

    /// resume execution from a saved state
    Resume {
        state: SsaOperand,
    },

    /// First-class format structure preserving Display/Debug semantics
    Format {
        target: SsaVariableId,
        segments: Vec<SsaFormatSegment>,
    },

    FieldAssign {
        object: SsaOperand,
        path: Vec<String>,
        value: SsaOperand,
    },

    LoadGlobal {
        target: SsaVariableId,
        name: String,
    },

    StoreGlobal(String, SsaOperand),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SsaVariantPayload {
    Tuple(Vec<SsaOperand>),
    Struct(std::collections::HashMap<String, SsaOperand>),
}

impl SsaInstruction {
    /// Returns true if this instruction has a side effect that prevents it from being removed
    /// by Dead Code Elimination even if its resulting value is unused.
    pub fn has_side_effect(&self) -> bool {
        match self {
            // Memory operations and Volatile operations will go here in the future
            SsaInstruction::Call { .. } => true, // Assume all calls have side effects for now
            SsaInstruction::Await { .. } => true, // Awaits have side effects (suspending execution)
            SsaInstruction::Suspend { .. } => true, // Yielding has side effects
            SsaInstruction::Resume { .. } => true, // Resuming has side effects
            SsaInstruction::StoreGlobal(_, _) => true,
            SsaInstruction::FieldAssign { .. } => true,
            SsaInstruction::Format { .. } => false, // pure string construction
            _ => false,
        }
    }

    pub fn target_var(&self) -> Option<SsaVariableId> {
        match self {
            SsaInstruction::Assign(target, _) => Some(*target),
            SsaInstruction::BinaryOp { target, .. } => Some(*target),
            SsaInstruction::UnaryOp { target, .. } => Some(*target),
            SsaInstruction::Call { target, .. } => *target,
            SsaInstruction::Tuple { target, .. } => Some(*target),
            SsaInstruction::TupleExtract { target, .. } => Some(*target),
            SsaInstruction::Struct { target, .. } => Some(*target),
            SsaInstruction::Enum { target, .. } => Some(*target),
            SsaInstruction::FieldAccess { target, .. } => Some(*target),
            SsaInstruction::Discriminant { target, .. } => Some(*target),
            SsaInstruction::LoadGlobal { target, .. } => Some(*target),
            SsaInstruction::Await { target, .. } => Some(*target),
            SsaInstruction::Format { target, .. } => Some(*target),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum SsaOperand {
    Variable(SsaVariableId),
    Constant(MirConstant),
}

#[derive(Debug, Clone, PartialEq)]
pub enum SsaTerminator {
    Return(Option<SsaOperand>),
    Jump(BasicBlockId),
    Branch {
        condition: SsaOperand,
        then_block: BasicBlockId,
        else_block: BasicBlockId,
    },
    Switch {
        target: SsaOperand,
        cases: std::collections::HashMap<String, BasicBlockId>,
        default_block: BasicBlockId,
    },
    Unreachable,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SsaFormatSegment {
    Literal(String),
    Display {
        operand: SsaOperand,
        custom_formatter: Option<salivo_semantic::types::TraitFormatterTarget>,
    },
    Debug {
        operand: SsaOperand,
        custom_formatter: Option<salivo_semantic::types::TraitFormatterTarget>,
    },
}
