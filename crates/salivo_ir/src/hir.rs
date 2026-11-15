// SPDX-License-Identifier: FSL-1.1-Apache-2.0
use salivo_common::span::Span;
use salivo_semantic::types::SemanticType;

/// High-Level Intermediate Representation of a Salivo Program.
#[derive(Debug, Clone, PartialEq)]
pub struct HirProgram {
    pub functions: Vec<HirFunction>,
    // In the future, this would also contain global variables, struct/enum definitions.
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirFunction {
    pub name: String,
    pub is_async: bool,
    pub params: Vec<HirVariable>,
    pub return_type: SemanticType,
    pub body: HirBlock,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirVariable {
    pub name: String,
    pub ty: SemanticType,
    pub is_const: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirBlock {
    pub statements: Vec<HirStatement>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirStatement {
    VariableDeclaration {
        variable: HirVariable,
        initializer: Option<HirExpression>,
        span: Span,
    },
    GlobalDeclaration {
        name: String,
        ty: SemanticType,
        initializer: Option<HirExpression>,
        span: Span,
    },
    Expression(HirExpression),
    Return(Option<HirExpression>, Span),
    If {
        condition: HirExpression,
        then_branch: HirBlock,
        else_branch: Option<HirBlock>,
        span: Span,
    },
    While {
        condition: HirExpression,
        body: HirBlock,
        step: Option<HirExpression>,
        span: Span,
    },
    Block(HirBlock),
    Break(Span),
    Continue(Span),
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirExpression {
    pub kind: HirExpressionKind,
    pub ty: SemanticType, // Resolved semantic type
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirExpressionKind {
    Literal(HirLiteral),
    VariableRef(String),
    BinaryOp {
        op: HirBinaryOp,
        left: Box<HirExpression>,
        right: Box<HirExpression>,
    },
    UnaryOp {
        op: HirUnaryOp,
        right: Box<HirExpression>,
    },
    Call {
        callee: String, // Simplified from full expression for now, assuming only static functions
        args: Vec<HirExpression>,
    },
    Assignment {
        target: String, // Local variable
        value: Box<HirExpression>,
    },
    MemberAssignment {
        object: Box<HirExpression>,
        path: Vec<String>,
        value: Box<HirExpression>,
    },
    LoadGlobal(String),
    StoreGlobal {
        name: String,
        value: Box<HirExpression>,
    },
    MemberAccess {
        object: Box<HirExpression>,
        member: String,
    },
    StructConstruction {
        target_type: SemanticType,
        fields: std::collections::HashMap<String, HirExpression>,
    },
    EnumConstruction {
        target_type: SemanticType,
        variant_name: String,
        payload: Option<HirVariantPayload>,
    },
    Match {
        target: Box<HirExpression>,
        arms: Vec<HirMatchArm>,
    },
    Await {
        target: Box<HirExpression>,
    },
    /// Statements run for their effects (a block match arm); evaluates to nothing
    Block(HirBlock),
    /// First-class format structure preserving Display/Debug semantics
    Format {
        segments: Vec<HirFormatSegment>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirFormatSegment {
    Literal(String),
    Display {
        expr: HirExpression,
        custom_formatter: Option<salivo_semantic::types::TraitFormatterTarget>,
    },
    Debug {
        expr: HirExpression,
        custom_formatter: Option<salivo_semantic::types::TraitFormatterTarget>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct HirMatchArm {
    pub pattern: HirPattern,
    pub guard: Option<HirExpression>,
    pub expression: HirExpression,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirVariantPayload {
    Tuple(Vec<HirExpression>),
    Struct(std::collections::HashMap<String, HirExpression>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirPattern {
    Wildcard,
    Literal(HirLiteral),
    Variable(String, salivo_semantic::types::SemanticType),
    Tuple(Vec<HirPattern>),
    Struct {
        struct_name: String,
        fields: std::collections::HashMap<String, Option<HirPattern>>,
    },
    Enum {
        enum_name: Option<String>,
        variant_name: String,
        payload: Option<Box<HirPattern>>,
        payload_ty: salivo_semantic::types::SemanticType,
    },
    Or(Vec<HirPattern>),
    Range {
        start: HirLiteral,
        end: HirLiteral,
        inclusive: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum HirLiteral {
    Int(i64),
    Float(f64),
    Bool(bool),
    Char(char),
    String(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub enum HirBinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    Equal,
    NotEqual,
    Greater,
    Less,
    GreaterEqual,
    LessEqual,
    And,
    Or,
    BitOr,
    BitXor,
    BitAnd,
    Shl,
    Shr,
}

#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub enum HirUnaryOp {
    Negate,
    Not,
    BitNot,
}
