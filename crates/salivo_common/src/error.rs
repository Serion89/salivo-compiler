// SPDX-License-Identifier: FSL-1.1-ALv2
use crate::span::Span;
use std::error::Error;
use std::fmt;

/// Types of errors that can occur during lexical analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LexErrorKind {
    UnterminatedString,
    UnterminatedComment,
    InvalidCharacter(char),
    InvalidEscapeSequence(char),
    /// A malformed number literal or identifier; the text is the whole message.
    Malformed(String),
}

impl fmt::Display for LexErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LexErrorKind::UnterminatedString => write!(f, "Unterminated string literal"),
            LexErrorKind::UnterminatedComment => write!(f, "Unterminated multi-line comment"),
            LexErrorKind::InvalidCharacter(c) => write!(f, "Invalid character: '{}'", c),
            LexErrorKind::InvalidEscapeSequence(c) => {
                write!(f, "Invalid escape sequence: '\\{}'", c)
            }
            LexErrorKind::Malformed(msg) => write!(f, "{}", msg),
        }
    }
}

/// A lexical error containing the specific kind of error and where it occurred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LexError {
    pub kind: LexErrorKind,
    pub span: Span,
}

impl LexError {
    pub fn new(kind: LexErrorKind, span: Span) -> Self {
        Self { kind, span }
    }
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.kind, self.span)
    }
}

impl Error for LexError {}

/// Types of errors that can occur during parsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseErrorKind {
    UnexpectedToken { expected: String, found: String },
    MissingExpression,
    InvalidAssignmentTarget,
    MalformedExpression,
    InvalidFormatString(String),
    FormatArgumentMismatch { expected: usize, found: usize },
    Custom(String),
}

impl fmt::Display for ParseErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ParseErrorKind::UnexpectedToken { expected, found } => {
                write!(f, "Expected {}, but found {}", expected, found)
            }
            ParseErrorKind::MissingExpression => write!(f, "Expected expression"),
            ParseErrorKind::InvalidAssignmentTarget => write!(f, "Invalid assignment target"),
            ParseErrorKind::MalformedExpression => write!(f, "Malformed expression"),
            ParseErrorKind::InvalidFormatString(msg) => write!(f, "Invalid format string: {}", msg),
            ParseErrorKind::FormatArgumentMismatch { expected, found } => {
                write!(
                    f,
                    "Format argument count mismatch: expected {} placeholder arguments, but found {}",
                    expected, found
                )
            }
            ParseErrorKind::Custom(msg) => write!(f, "{}", msg),
        }
    }
}

/// A parser error containing the specific kind of error and where it occurred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    pub span: Span,
}

impl ParseError {
    pub fn new(kind: ParseErrorKind, span: Span) -> Self {
        Self { kind, span }
    }
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.kind, self.span)
    }
}

impl Error for ParseError {}

/// Types of errors that can occur during semantic analysis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticErrorKind {
    UndeclaredVariable(String),
    DuplicateDeclaration(String),
    UndefinedFunction(String),
    TypeMismatch {
        expected: String,
        found: String,
    },
    InvalidAssignmentTarget,
    ConstantReassignment(String),
    ImmutableLetReassignment {
        name: String,
        decl_line: usize,
    },
    /// `p.x = v` where `p` is a plain `let` binding
    ImmutableLetFieldWrite {
        name: String,
        decl_line: usize,
    },
    IllegalGlobalInitialization(String),
    ImmutableFieldAssignment(String),
    InvalidBinaryOperation {
        op: String,
        left: String,
        right: String,
    },
    InvalidUnaryOperation {
        op: String,
        right: String,
    },
    WrongArgumentCount {
        expected: usize,
        found: usize,
    },
    InvalidReturnType {
        expected: String,
        found: String,
    },
    MissingReturn,
    UnknownType(String),
    NotCallable(String),
    NoSuchMember(String, String),
    MissingStructField(String),
    GenericArgumentMismatch {
        expected: usize,
        found: usize,
    },
    /// The referenced generic type has no template definition.
    UnknownGenericType(String),
    /// Monomorphization recursion depth exceeded the limit.
    RecursiveInstantiationLimit {
        name: String,
        depth: usize,
    },
    /// Custom ad-hoc semantic errors (for early compiler phases).
    Custom(String),
    /// A type parameter was not resolved during substitution.
    UnresolvedTypeParameter(String),
    /// A duplicate specialization was detected (should not happen with caching).
    DuplicateSpecialization(String),
    InferenceFailed {
        reason: String,
    },
    ConflictingInferredTypes {
        type_param: String,
        expected: String,
        found: String,
    },
    AmbiguousTypeInference {
        type_param: String,
    },
    UnknownConstraint {
        name: String,
    },
    DuplicateConstraint {
        param: String,
        constraint: String,
    },
    ConflictingConstraints {
        param: String,
        c1: String,
        c2: String,
    },
    UnsatisfiedConstraint {
        type_name: String,
        constraint: String,
        expected_capability: String,
    },
    RecursiveConstraint {
        constraint: String,
    },
    UnknownTrait(String),
    DuplicateTrait(String),
    DuplicateImpl {
        trait_name: String,
        type_name: String,
    },
    MissingTraitMethod {
        trait_name: String,
        method_name: String,
    },
    SignatureMismatch {
        method_name: String,
        expected: String,
        found: String,
    },
    ConflictingImplementations {
        trait_name: String,
        type_name: String,
    },
    TraitNotImplemented {
        type_name: String,
        trait_name: String,
    },
    MethodResolutionFailure {
        method_name: String,
        type_name: String,
    },
    AmbiguousMethodResolution {
        method_name: String,
        type_name: String,
        trait_names: Vec<String>,
    },
    InvalidGenericSpecialization {
        details: String,
    },
    MissingAssociatedType {
        trait_name: String,
        type_name: String,
        assoc_name: String,
    },
    DuplicateAssociatedType(String),
    UnknownAssociatedType {
        base_type: String,
        assoc_name: String,
    },
    AmbiguousAssociatedType {
        base_type: String,
        assoc_name: String,
    },
    InvalidAssociatedTypeBase {
        base_type: String,
        assoc_name: String,
    },
    /// Private symbol accessed from another module
    PrivateSymbolAccess {
        symbol_name: String,
        module_name: String,
    },
    /// Circular module dependency detected
    CircularDependency {
        module_chain: Vec<String>,
    },
    /// Unknown module referenced in import
    UnknownModule(String),
    /// Duplicate module declaration
    DuplicateModule(String),
    /// Unknown import path
    UnknownImport {
        path: String,
    },
    /// Duplicate import
    DuplicateImport {
        name: String,
    },
    /// Lifetime violation / dangling slice escape
    LifetimeViolation(String),
}

impl fmt::Display for SemanticErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SemanticErrorKind::LifetimeViolation(msg) => write!(f, "Lifetime violation: {}", msg),
            SemanticErrorKind::UndeclaredVariable(name) => write!(f, "Undeclared variable '{}'", name),
            SemanticErrorKind::DuplicateDeclaration(name) => write!(f, "Duplicate declaration of '{}'", name),
            SemanticErrorKind::UndefinedFunction(name) => write!(f, "Undefined function '{}'", name),
            SemanticErrorKind::TypeMismatch { expected, found } => write!(f, "Type mismatch: expected '{}', found '{}'", expected, found),
            SemanticErrorKind::InvalidAssignmentTarget => write!(f, "Invalid assignment target"),
            SemanticErrorKind::ConstantReassignment(name) => write!(f, "Cannot reassign to constant '{}'", name),
            SemanticErrorKind::ImmutableLetFieldWrite { name, decl_line } => write!(
                f,
                "a field of '{}' is assigned here but '{}' is declared immutable: declare it 'let mut {}' (declared on line {})",
                name, name, name, decl_line
            ),
            SemanticErrorKind::ImmutableLetReassignment { name, decl_line } => write!(
                f,
                "'{}' is reassigned here but declared immutable: declare it 'let mut {}' (declared on line {})",
                name, name, decl_line
            ),
            SemanticErrorKind::IllegalGlobalInitialization(msg) => write!(f, "Illegal global initialization: {}", msg),
            SemanticErrorKind::ImmutableFieldAssignment(field) => write!(f, "Cannot reassign to field '{}' of immutable object", field),
            SemanticErrorKind::InvalidBinaryOperation { op, left, right } => write!(f, "Invalid binary operation '{}' between '{}' and '{}'", op, left, right),
            SemanticErrorKind::InvalidUnaryOperation { op, right } => write!(f, "Invalid unary operation '{}' on '{}'", op, right),
            SemanticErrorKind::WrongArgumentCount { expected, found } => write!(f, "Wrong number of arguments: expected {}, found {}", expected, found),
            SemanticErrorKind::InvalidReturnType { expected, found } => write!(f, "Invalid return type: expected '{}', found '{}'", expected, found),
            SemanticErrorKind::MissingReturn => write!(f, "Missing return statement"),
            SemanticErrorKind::UnknownType(name) => write!(f, "Unknown type '{}'", name),
            SemanticErrorKind::NotCallable(name) => write!(f, "'{}' is not callable", name),
            SemanticErrorKind::NoSuchMember(obj, member) => write!(f, "No such member '{}' on type '{}'", member, obj),
            SemanticErrorKind::MissingStructField(field) => write!(f, "Missing struct field '{}'", field),
            SemanticErrorKind::GenericArgumentMismatch { expected, found } => write!(f, "Generic argument mismatch: expected {}, found {}", expected, found),
            SemanticErrorKind::UnknownGenericType(name) => write!(f, "Unknown generic type '{}': no template definition found", name),
            SemanticErrorKind::RecursiveInstantiationLimit { name, depth } => write!(f, "Recursive instantiation limit exceeded for '{}' at depth {}", name, depth),
            SemanticErrorKind::UnresolvedTypeParameter(name) => write!(f, "Unresolved type parameter '{}' after monomorphization", name),
            SemanticErrorKind::DuplicateSpecialization(name) => write!(f, "Duplicate specialization for '{}'", name),
            SemanticErrorKind::InferenceFailed { reason } => write!(f, "Type inference failed: {}", reason),
            SemanticErrorKind::ConflictingInferredTypes { type_param, expected, found } => write!(f, "Conflicting types inferred for parameter '{}': '{}' vs '{}'", type_param, expected, found),
            SemanticErrorKind::AmbiguousTypeInference { type_param } => write!(f, "Ambiguous type inference for parameter '{}'", type_param),
            SemanticErrorKind::UnknownConstraint { name } => write!(f, "Unknown constraint '{}'", name),
            SemanticErrorKind::DuplicateConstraint { param, constraint } => write!(f, "Duplicate constraint '{}' on type parameter '{}'", constraint, param),
            SemanticErrorKind::ConflictingConstraints { param, c1, c2 } => write!(f, "Conflicting constraints '{}' and '{}' on type parameter '{}'", c1, c2, param),
            SemanticErrorKind::UnsatisfiedConstraint { type_name, constraint, expected_capability } => write!(f, "Type '{}' does not satisfy constraint '{}' (missing capability '{}')", type_name, constraint, expected_capability),
            SemanticErrorKind::RecursiveConstraint { constraint } => write!(f, "Recursive constraint: '{}'", constraint),
            SemanticErrorKind::InvalidGenericSpecialization { details } => write!(f, "Invalid generic specialization: {}", details),
            SemanticErrorKind::UnknownTrait(name) => write!(f, "Unknown trait '{}'", name),
            SemanticErrorKind::DuplicateTrait(name) => write!(f, "Duplicate trait '{}'", name),
            SemanticErrorKind::DuplicateImpl { trait_name, type_name } => write!(f, "Duplicate impl for trait '{}' on type '{}'", trait_name, type_name),
            SemanticErrorKind::MissingTraitMethod { trait_name, method_name } => write!(f, "Missing method '{}' required by trait '{}'", method_name, trait_name),
            SemanticErrorKind::SignatureMismatch { method_name, expected, found } => write!(f, "Signature mismatch in method '{}'. Expected '{}', found '{}'", method_name, expected, found),
            SemanticErrorKind::ConflictingImplementations { trait_name, type_name } => write!(f, "Conflicting implementations for trait '{}' on type '{}'", trait_name, type_name),
            SemanticErrorKind::TraitNotImplemented { type_name, trait_name } => write!(f, "Type '{}' does not implement trait '{}'", type_name, trait_name),
            SemanticErrorKind::MethodResolutionFailure { method_name, type_name } => write!(f, "No method '{}' found for type '{}'", method_name, type_name),
            SemanticErrorKind::AmbiguousMethodResolution { method_name, type_name, trait_names } => write!(f, "Ambiguous method '{}' for type '{}'. It is provided by multiple implemented traits: {:?}", method_name, type_name, trait_names),
            SemanticErrorKind::MissingAssociatedType { trait_name, type_name, assoc_name } => write!(f, "Missing associated type '{}' required by trait '{}' on type '{}'", assoc_name, trait_name, type_name),
            SemanticErrorKind::DuplicateAssociatedType(name) => write!(f, "Duplicate associated type assignment for '{}'", name),
            SemanticErrorKind::UnknownAssociatedType { base_type, assoc_name } => write!(f, "No associated type '{}' found for base type '{}'", assoc_name, base_type),
            SemanticErrorKind::AmbiguousAssociatedType { base_type, assoc_name } => write!(f, "Ambiguous associated type '{}' for base type '{}'", assoc_name, base_type),
            SemanticErrorKind::InvalidAssociatedTypeBase { base_type, assoc_name } => write!(f, "Invalid base type '{}' for associated type '{}'", base_type, assoc_name),
            SemanticErrorKind::PrivateSymbolAccess { symbol_name, module_name } => write!(f, "Cannot access private symbol '{}' from module '{}'", symbol_name, module_name),
            SemanticErrorKind::CircularDependency { module_chain } => write!(f, "Circular module dependency detected: {}", module_chain.join(" -> ")),
            SemanticErrorKind::UnknownModule(name) => write!(f, "Unknown module '{}'", name),
            SemanticErrorKind::DuplicateModule(name) => write!(f, "Duplicate module declaration '{}'", name),
            SemanticErrorKind::UnknownImport { path } => write!(f, "Unknown import '{}'", path),
            SemanticErrorKind::DuplicateImport { name } => write!(f, "Duplicate import '{}'", name),
            SemanticErrorKind::Custom(msg) => write!(f, "{} ", msg),
        }
    }
}

/// A semantic error containing the specific kind of error and where it occurred.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticError {
    pub kind: SemanticErrorKind,
    pub span: Span,
}

impl SemanticError {
    pub fn new(kind: SemanticErrorKind, span: Span) -> Self {
        Self { kind, span }
    }
}

impl fmt::Display for SemanticError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {}", self.kind, self.span)
    }
}

impl Error for SemanticError {}
