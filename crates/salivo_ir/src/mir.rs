// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use crate::hir::{HirBinaryOp, HirUnaryOp};
use salivo_semantic::types::SemanticType;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BasicBlockId(pub usize);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LocalId(pub usize);

#[derive(Debug, Clone)]
pub struct MirProgram {
    pub functions: Vec<MirFunction>,
}

#[derive(Debug, Clone)]
pub struct MirFunction {
    pub name: String,
    pub is_async: bool,
    pub blocks: Vec<BasicBlock>,
    pub locals: Vec<MirLocal>,
    pub return_type: SemanticType,
    pub param_count: usize,
}

#[derive(Debug, Clone)]
pub struct MirLocal {
    pub ty: SemanticType,
    pub name: Option<String>, // None if it's a compiler-generated temporary
}

#[derive(Debug, Clone)]
pub struct BasicBlock {
    pub id: BasicBlockId,
    pub instructions: Vec<Instruction>,
    pub terminator: Terminator,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Instruction {
    /// local = operand
    Assign(LocalId, Operand),

    /// local = op(left, right)
    BinaryOp {
        target: LocalId,
        op: HirBinaryOp,
        left: Operand,
        right: Operand,
    },

    /// local = op(right)
    UnaryOp {
        target: LocalId,
        op: HirUnaryOp,
        right: Operand,
    },

    /// local = callee(args...)
    Call {
        target: Option<LocalId>, // Optional because call might return void
        callee: String,
        args: Vec<Operand>,
    },

    /// local = (args...)
    Tuple {
        target: LocalId,
        elements: Vec<Operand>,
    },

    /// local = object.element[index]
    TupleExtract {
        target: LocalId,
        object: Operand,
        index: usize,
    },

    /// local = Struct { fields... }
    Struct {
        target: LocalId,
        fields: std::collections::HashMap<String, Operand>,
    },

    /// local = Enum::Variant(payload)
    Enum {
        target: LocalId,
        variant_name: String,
        payload: Option<MirVariantPayload>,
    },

    /// local = object.member
    FieldAccess {
        target: LocalId,
        object: Operand,
        member: String,
    },

    /// object.path... = value
    FieldAssign {
        object: Operand,
        path: Vec<String>,
        value: Operand,
    },

    /// target = global_name
    LoadGlobal { target: LocalId, name: String },

    /// global_name = value
    StoreGlobal(String, Operand),

    /// local = discriminant(enum_value)
    Discriminant { target: LocalId, object: Operand },

    /// local = is_variant(object, "VariantName")
    DiscriminantTest {
        target: LocalId,
        object: Operand,
        variant_name: String,
    },

    /// local = extract_payload(object, "VariantName")
    VariantPayload {
        target: LocalId,
        object: Operand,
        variant_name: String,
    },

    /// local = await future
    Await { target: LocalId, future: Operand },

    /// suspend execution and yield control to the scheduler
    Suspend { state: Operand },

    /// resume execution from a saved state
    Resume { state: Operand },

    /// First-class format structure preserving Display/Debug semantics
    Format {
        target: LocalId,
        segments: Vec<MirFormatSegment>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MirFormatSegment {
    Literal(String),
    Display {
        operand: Operand,
        custom_formatter: Option<salivo_semantic::types::TraitFormatterTarget>,
    },
    Debug {
        operand: Operand,
        custom_formatter: Option<salivo_semantic::types::TraitFormatterTarget>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum MirVariantPayload {
    Tuple(Vec<Operand>),
    Struct(std::collections::HashMap<String, Operand>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operand {
    Local(LocalId),
    Constant(MirConstant),
}

#[derive(Debug, Clone, PartialEq)]
pub enum MirConstant {
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    String(String),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Terminator {
    /// Returns from the function, optionally with a value
    Return(Option<Operand>),

    /// Unconditional jump to another block
    Jump(BasicBlockId),

    /// Conditional branch
    Branch {
        condition: Operand,
        then_block: BasicBlockId,
        else_block: BasicBlockId,
    },

    /// Switch branch (used for matching enum discriminants)
    Switch {
        target: Operand,
        cases: std::collections::HashMap<String, BasicBlockId>,
        default_block: BasicBlockId,
    },

    /// Signals the end of a block that has not been fully constructed, or truly unreachable code
    Unreachable,
}

impl MirFunction {
    pub fn new(
        name: String,
        is_async: bool,
        return_type: SemanticType,
        param_count: usize,
    ) -> Self {
        Self {
            name,
            is_async,
            blocks: Vec::new(),
            locals: Vec::new(),
            return_type,
            param_count,
        }
    }

    pub fn add_local(&mut self, ty: SemanticType, name: Option<String>) -> LocalId {
        let id = LocalId(self.locals.len());
        self.locals.push(MirLocal { ty, name });
        id
    }

    pub fn add_block(&mut self) -> BasicBlockId {
        let id = BasicBlockId(self.blocks.len());
        self.blocks.push(BasicBlock {
            id,
            instructions: Vec::new(),
            terminator: Terminator::Unreachable,
        });
        id
    }

    pub fn set_terminator(&mut self, block: BasicBlockId, terminator: Terminator) {
        self.blocks[block.0].terminator = terminator;
    }

    pub fn push_instruction(&mut self, block: BasicBlockId, inst: Instruction) {
        self.blocks[block.0].instructions.push(inst);
    }
}
