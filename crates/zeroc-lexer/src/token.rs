//! Token definitions for the Zero lexer.

use crate::diag::Span;

#[derive(Debug, Clone, PartialEq)]
pub enum TokKind {
    // Literals / identifiers
    Ident(String),
    Str(String),
    Int(i64),
    Float(f64),

    // Keywords
    Fn,
    Func,
    Return,
    Break,
    Continue,
    If,
    Else,
    ElseIf,
    While,
    For,
    Each,
    In,
    Switch,
    Case,
    Default,
    Try,
    Catch,
    Import,
    List,
    Scope,
    HighLevel,
    LowLevel,
    Const,
    True,
    False,
    Null,
    And,
    Or,

    // Symbols
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Semi,
    Comma,
    Colon,
    Dot,
    DotDot,
    DotDotEq,
    Lt,
    Gt,
    Equal,

    // Operators
    Plus,
    /// `+<path>` — path-join operator (requires `import sys`).
    PathJoin,
    Minus,
    Star,
    Slash,
    Percent,
    Bang,
    Arrow,
    PlusEq,
    MinusEq,
    StarEq,
    EqEq,
    BangEq,
    Le,
    Ge,

    Eof,
}

#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokKind,
    pub span: Span,
}
