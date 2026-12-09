// SPDX-License-Identifier: FSL-1.1-ALv2
use salivo_common::span::Span;

/// A full Salivo program.
#[derive(Debug, Clone, PartialEq)]
pub struct Program<'a> {
    pub modules: Vec<ModuleBlock<'a>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModuleBlock<'a> {
    pub decl: Option<ModuleDecl<'a>>,
    pub imports: Vec<ImportDecl<'a>>,
    pub statements: Vec<Statement<'a>>,
}

/// A module declaration `module math.geometry;`
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleDecl<'a> {
    pub name: Vec<&'a str>,
    pub span: Span,
}

/// A standard import `import math.geometry as geo;`
#[derive(Debug, Clone, PartialEq)]
pub struct ImportDecl<'a> {
    pub path: Vec<&'a str>,
    pub alias: Option<&'a str>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Statement<'a> {
    Function(Function<'a>),
    VariableDeclaration(VariableDeclaration<'a>),
    ConstantDeclaration(ConstantDeclaration<'a>),
    StructDeclaration(StructDeclaration<'a>),
    EnumDeclaration(EnumDeclaration<'a>),
    TypeAliasDeclaration(TypeAliasDeclaration<'a>),
    TraitDeclaration(TraitDeclaration<'a>),
    ImplDeclaration(ImplDeclaration<'a>),
    If(IfStatement<'a>),
    While(WhileStatement<'a>),
    For(ForStatement<'a>),
    Return(ReturnStatement<'a>),
    Break(Span),
    Continue(Span),
    Expression(Expression<'a>),
    Block(Block<'a>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeParameter<'a> {
    pub name: &'a str,
    pub constraints: Vec<&'a str>,
    pub default_type: Option<Type<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Function<'a> {
    pub pub_span: Option<Span>,
    pub is_async: bool,
    pub name: &'a str,
    pub type_parameters: Vec<TypeParameter<'a>>,
    pub parameters: Vec<Parameter<'a>>,
    pub return_type: Option<Type<'a>>,
    pub body: Block<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Parameter<'a> {
    pub name: &'a str,
    pub ty: Type<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Block<'a> {
    pub statements: Vec<Statement<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VariableDeclaration<'a> {
    pub pub_span: Option<Span>,
    pub name: &'a str,
    pub ty: Option<Type<'a>>,
    pub initializer: Option<Expression<'a>>,
    pub is_let: bool,    // true if declared with `let`, false if explicitly typed
    pub is_global: bool, // true if declared with `global`
    pub is_mut: bool,    // true if declared `mut` (kept for tools such as the formatter)
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConstantDeclaration<'a> {
    pub pub_span: Option<Span>,
    pub name: &'a str,
    pub ty: Option<Type<'a>>,
    pub initializer: Expression<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDeclaration<'a> {
    pub pub_span: Option<Span>,
    pub name: &'a str,
    pub type_parameters: Vec<TypeParameter<'a>>,
    pub fields: Vec<Parameter<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumDeclaration<'a> {
    pub pub_span: Option<Span>,
    pub name: &'a str,
    pub type_parameters: Vec<TypeParameter<'a>>,
    pub variants: Vec<EnumVariant<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumVariant<'a> {
    pub name: &'a str,
    pub payload: Option<VariantPayload<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VariantPayload<'a> {
    Tuple(Vec<Type<'a>>),
    Struct(Vec<Parameter<'a>>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypeAliasDeclaration<'a> {
    pub pub_span: Option<Span>,
    pub name: &'a str,
    pub type_parameters: Vec<TypeParameter<'a>>,
    pub target_type: Type<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IfStatement<'a> {
    pub condition: Expression<'a>,
    pub then_branch: Block<'a>,
    pub else_branch: Option<Box<Statement<'a>>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct WhileStatement<'a> {
    pub condition: Expression<'a>,
    pub body: Block<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ForStatement<'a> {
    pub initializer: Option<Box<Statement<'a>>>,
    pub condition: Option<Expression<'a>>,
    pub increment: Option<Expression<'a>>,
    pub body: Block<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ReturnStatement<'a> {
    pub value: Option<Expression<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expression<'a> {
    Binary(BinaryExpression<'a>),
    Unary(UnaryExpression<'a>),
    Literal(Literal<'a>),
    Identifier(Identifier<'a>),
    FunctionCall(FunctionCall<'a>),
    MemberAccess(MemberAccess<'a>),
    Assignment(Assignment<'a>),
    StructConstruction(StructConstruction<'a>),
    EnumConstruction(EnumConstruction<'a>),
    Index(IndexExpression<'a>),
    Range(RangeExpression<'a>),
    Match(MatchExpression<'a>),
    Await(AwaitExpression<'a>),
    Format(FormatExpression<'a>),
    Try(TryExpression<'a>),
    /// `{ statements }` as a match arm body (a statement-like match: its value is void)
    Block(BlockExpression<'a>),
}

impl<'a> Expression<'a> {
    pub fn span(&self) -> Span {
        match self {
            Expression::Binary(e) => e.span,
            Expression::Unary(e) => e.span,
            Expression::Literal(e) => e.span(),
            Expression::Identifier(e) => e.span,
            Expression::FunctionCall(e) => e.span,
            Expression::MemberAccess(e) => e.span,
            Expression::Assignment(e) => e.span,
            Expression::StructConstruction(e) => e.span,
            Expression::EnumConstruction(e) => e.span,
            Expression::Index(e) => e.span,
            Expression::Range(e) => e.span,
            Expression::Match(e) => e.span,
            Expression::Await(e) => e.span,
            Expression::Format(e) => e.span,
            Expression::Try(e) => e.span,
            Expression::Block(e) => e.span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct BinaryExpression<'a> {
    pub left: Box<Expression<'a>>,
    pub operator: BinaryOperator,
    pub right: Box<Expression<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub enum BinaryOperator {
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

#[derive(Debug, Clone, PartialEq)]
pub struct UnaryExpression<'a> {
    pub operator: UnaryOperator,
    pub right: Box<Expression<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub enum UnaryOperator {
    Negate,
    Not,
    BitNot,
    PreIncrement,
    PreDecrement,
    PostIncrement,
    PostDecrement,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Literal<'a> {
    Integer(i64, Span),
    Float(f64, Span),
    Boolean(bool, Span),
    Character(char, Span),
    String(&'a str, Span),
}

impl<'a> Literal<'a> {
    pub fn span(&self) -> Span {
        match self {
            Literal::Integer(_, s) => *s,
            Literal::Float(_, s) => *s,
            Literal::Boolean(_, s) => *s,
            Literal::Character(_, s) => *s,
            Literal::String(_, s) => *s,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Identifier<'a> {
    pub name: &'a str,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FunctionCall<'a> {
    pub callee: Box<Expression<'a>>,
    pub type_arguments: Vec<Type<'a>>,
    pub arguments: Vec<Expression<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Assignment<'a> {
    pub target: Box<Expression<'a>>,
    pub operator: AssignmentOperator,
    pub value: Box<Expression<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Eq, Copy)]
pub enum AssignmentOperator {
    Assign,    // =
    AddAssign, // +=
    SubAssign, // -=
    MulAssign, // *=
    DivAssign, // /=
    ModAssign, // %=
    ShlAssign, // <<=
    ShrAssign, // >>=
    AndAssign, // &=
    OrAssign,  // |=
    XorAssign, // ^=
}

#[derive(Debug, Clone, PartialEq)]
pub struct MemberAccess<'a> {
    pub object: Box<Expression<'a>>,
    pub member: &'a str,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IndexExpression<'a> {
    pub left: Box<Expression<'a>>,
    pub index: Box<Expression<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RangeExpression<'a> {
    pub start: Option<Box<Expression<'a>>>,
    pub end: Option<Box<Expression<'a>>>,
    pub inclusive: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Type<'a> {
    pub name: &'a str,
    pub associated_name: Option<&'a str>,
    pub type_arguments: Vec<Type<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructConstruction<'a> {
    pub target_type: Type<'a>,
    pub fields: Vec<StructFieldInit<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructFieldInit<'a> {
    pub name: &'a str,
    pub value: Expression<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumConstruction<'a> {
    pub target_type: Type<'a>,
    pub variant_name: &'a str,
    pub payload: Option<VariantConstructionPayload<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VariantConstructionPayload<'a> {
    Tuple(Vec<Expression<'a>>),
    Struct(Vec<StructFieldInit<'a>>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct TraitDeclaration<'a> {
    pub pub_span: Option<Span>,
    pub name: &'a str,
    pub type_parameters: Vec<TypeParameter<'a>>,
    pub associated_types: Vec<&'a str>,
    pub methods: Vec<MethodSignature<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MethodSignature<'a> {
    pub name: &'a str,
    pub is_async: bool,
    pub takes_self: bool,
    pub parameters: Vec<Parameter<'a>>,
    pub return_type: Option<Type<'a>>,
    pub body: Option<Block<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AssociatedTypeAssignment<'a> {
    pub name: &'a str,
    pub target_type: Type<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ImplDeclaration<'a> {
    pub trait_name: &'a str,
    pub trait_arguments: Vec<Type<'a>>,
    pub target_type: Type<'a>,
    pub associated_types: Vec<AssociatedTypeAssignment<'a>>,
    pub methods: Vec<MethodDeclaration<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MethodDeclaration<'a> {
    pub name: &'a str,
    pub is_pub: bool,
    pub is_async: bool,
    pub takes_self: bool,
    pub parameters: Vec<Parameter<'a>>,
    pub return_type: Option<Type<'a>>,
    pub body: Block<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchExpression<'a> {
    pub target: Box<Expression<'a>>,
    pub arms: Vec<MatchArm<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MatchArm<'a> {
    pub pattern: Pattern<'a>,
    pub guard: Option<Expression<'a>>,
    pub expression: Expression<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pattern<'a> {
    Literal(Literal<'a>),
    Identifier(Identifier<'a>),
    Wildcard(Span),
    Struct(StructPattern<'a>),
    Tuple(TuplePattern<'a>),
    Enum(EnumPattern<'a>),
    Or(Vec<Pattern<'a>>, Span),
    Range(RangePattern<'a>),
}

impl<'a> Pattern<'a> {
    pub fn span(&self) -> Span {
        match self {
            Pattern::Literal(l) => l.span(),
            Pattern::Identifier(i) => i.span,
            Pattern::Wildcard(s) => *s,
            Pattern::Struct(s) => s.span,
            Pattern::Tuple(t) => t.span,
            Pattern::Enum(e) => e.span,
            Pattern::Or(_, s) => *s,
            Pattern::Range(r) => r.span,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FormatExpression<'a> {
    pub segments: Vec<FormatSegment<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FormatSegment<'a> {
    Literal(&'a str),
    Expression(Box<Expression<'a>>),
    DebugExpression(Box<Expression<'a>>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct RangePattern<'a> {
    pub start: Box<Pattern<'a>>,
    pub end: Box<Pattern<'a>>,
    pub inclusive: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructPattern<'a> {
    pub struct_name: &'a str,
    pub fields: Vec<StructPatternField<'a>>,
    pub has_rest: bool,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructPatternField<'a> {
    pub field_name: &'a str,
    pub pattern: Option<Pattern<'a>>, // If None, it's shorthand `field` instead of `field: pattern`
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TuplePattern<'a> {
    pub elements: Vec<Pattern<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EnumPattern<'a> {
    pub enum_name: Option<&'a str>, // Optional path component like `Result::Ok(x)`
    pub variant_name: &'a str,
    pub payload: Option<Box<Pattern<'a>>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AwaitExpression<'a> {
    pub target: Box<Expression<'a>>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockExpression<'a> {
    pub block: Block<'a>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TryExpression<'a> {
    pub expr: Box<Expression<'a>>,
    pub span: Span,
}
