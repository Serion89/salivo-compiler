// SPDX-License-Identifier: FSL-1.1-ALv2
use salivo_common::span::Span;

/// Represents the different kinds of tokens in Salivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    // Keywords
    Func,
    Let,
    Const,
    Int,
    Long,
    Short,
    Byte,
    Float,
    Double,
    Bool,
    CharKeyword,
    StringKeyword,
    Struct,
    Enum,
    Trait,
    Impl,
    TypeKeyword,
    Mut,
    If,
    Else,
    While,
    For,
    Return,
    True,
    False,
    Break,
    Continue,
    Match,
    Module,
    Import,
    Pub,
    As,
    Async,
    Await,
    Global,

    // Header Import
    HeaderImport, // ><

    // Identifiers and Literals
    Identifier,
    Integer,
    FloatLiteral,
    Character,
    StringLiteral,

    // Operators
    Plus,         // +
    Minus,        // -
    Star,         // *
    Slash,        // /
    Percent,      // %
    Equal,        // =
    EqualEqual,   // ==
    BangEqual,    // !=
    Greater,      // >
    Less,         // <
    GreaterEqual, // >=
    LessEqual,    // <=
    AndAnd,       // &&
    OrOr,         // ||
    Bang,         // !
    PlusEqual,    // +=
    MinusEqual,   // -=
    StarEqual,    // *=
    SlashEqual,   // /=
    PercentEqual, // %=
    ShlEqual,     // <<=
    ShrEqual,     // >>=
    AmpEqual,     // &=
    PipeEqual,    // |=
    CaretEqual,   // ^=
    Shl,          // <<
    Shr,          // >>
    Tilde,        // ~
    PlusPlus,     // ++
    MinusMinus,   // --
    Arrow,        // ->
    Dot,          // .
    Colon,        // :
    ColonColon,   // ::
    FatArrow,     // =>
    Underscore,   // _
    Question,     // ?
    Ampersand,    // &
    Pipe,         // |
    Caret,        // ^
    DotDot,       // ..
    DotDotEqual,  // ..=
    Dollar,       // $

    // Delimiters
    LParen,    // (
    RParen,    // )
    LBrace,    // {
    RBrace,    // }
    LBracket,  // [
    RBracket,  // ]
    Comma,     // ,
    Semicolon, // ;

    // Special
    Eof,
}

impl TokenKind {
    /// Helper to identify if an identifier string matches a keyword.
    pub fn lookup_keyword(ident: &str) -> Option<TokenKind> {
        match ident {
            "func" => Some(TokenKind::Func),
            "let" => Some(TokenKind::Let),
            "const" => Some(TokenKind::Const),
            "int" => Some(TokenKind::Int),
            "long" => Some(TokenKind::Long),
            "short" => Some(TokenKind::Short),
            "byte" => Some(TokenKind::Byte),
            "float" => Some(TokenKind::Float),
            "double" => Some(TokenKind::Double),
            "bool" => Some(TokenKind::Bool),
            "char" => Some(TokenKind::CharKeyword),
            "string" => Some(TokenKind::StringKeyword),
            "struct" => Some(TokenKind::Struct),
            "enum" => Some(TokenKind::Enum),
            "trait" => Some(TokenKind::Trait),
            "impl" => Some(TokenKind::Impl),
            "type" => Some(TokenKind::TypeKeyword),
            "mut" => Some(TokenKind::Mut),
            "if" => Some(TokenKind::If),
            "else" => Some(TokenKind::Else),
            "while" => Some(TokenKind::While),
            "for" => Some(TokenKind::For),
            "return" => Some(TokenKind::Return),
            "true" => Some(TokenKind::True),
            "false" => Some(TokenKind::False),
            "break" => Some(TokenKind::Break),
            "continue" => Some(TokenKind::Continue),
            "match" => Some(TokenKind::Match),
            "module" => Some(TokenKind::Module),
            "import" => Some(TokenKind::Import),
            "pub" => Some(TokenKind::Pub),
            "as" => Some(TokenKind::As),
            "async" => Some(TokenKind::Async),
            "await" => Some(TokenKind::Await),
            "global" => Some(TokenKind::Global),
            _ => None,
        }
    }
}

/// A lexical token produced by the Lexer.
/// Zero-allocation by using a string slice reference to the original source code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token<'a> {
    pub kind: TokenKind,
    pub span: Span,
    pub lexeme: &'a str,
}

impl<'a> Token<'a> {
    pub fn new(kind: TokenKind, span: Span, lexeme: &'a str) -> Self {
        Self { kind, span, lexeme }
    }
}
