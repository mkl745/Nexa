//! Token kinds and lossless token metadata shared by the lexer and parser.

use std::fmt;

use nexa_source::Span;

/// Trivia retained immediately before a token for lossless inspection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Trivia {
    /// Whitespace other than a line ending.
    Whitespace(Span),
    /// A line comment including its delimiter and text.
    LineComment(Span),
    /// A (possibly nested) block comment.
    BlockComment(Span),
}

/// Lexical token kind.
#[allow(missing_docs)]
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TokenKind {
    Eof,
    Newline,
    Error,
    Identifier,
    Int,
    Float,
    Char,
    String,
    Bytes,

    As,
    Async,
    Await,
    Break,
    Const,
    Continue,
    Defer,
    Else,
    Enum,
    Extern,
    False,
    Fn,
    For,
    If,
    Impl,
    In,
    Let,
    Loop,
    Match,
    Mod,
    Module,
    Move,
    Mut,
    Pub,
    Public,
    Ref,
    Return,
    Ret,
    SelfKw,
    SelfType,
    Static,
    Struct,
    Take,
    Trait,
    True,
    Type,
    Unsafe,
    Use,
    Where,
    While,
    Macro,
    Yield,
    Dyn,
    Union,
    Virtual,

    ColonColon,
    Arrow,
    FatArrow,
    EqEq,
    NotEq,
    LessEq,
    GreaterEq,
    AndAnd,
    OrOr,
    Shl,
    Shr,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    DotDotEq,
    DotDot,

    Hash,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    LParen,
    RParen,
    Comma,
    Colon,
    Semi,
    Dot,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Bang,
    Tilde,
    Amp,
    Pipe,
    Caret,
    Less,
    Greater,
    Eq,
}

impl TokenKind {
    /// Returns the keyword token for an exact normalized spelling.
    pub fn keyword(text: &str) -> Option<Self> {
        Some(match text {
            "as" => Self::As,
            "async" => Self::Async,
            "await" => Self::Await,
            "break" => Self::Break,
            "const" => Self::Const,
            "continue" => Self::Continue,
            "defer" => Self::Defer,
            "else" => Self::Else,
            "enum" => Self::Enum,
            "extern" => Self::Extern,
            "false" => Self::False,
            "fn" => Self::Fn,
            "for" => Self::For,
            "if" => Self::If,
            "impl" => Self::Impl,
            "in" => Self::In,
            "let" => Self::Let,
            "loop" => Self::Loop,
            "match" => Self::Match,
            "mod" => Self::Mod,
            "module" => Self::Module,
            "move" => Self::Move,
            "mut" => Self::Mut,
            "pub" => Self::Pub,
            "public" => Self::Public,
            "ref" => Self::Ref,
            "return" => Self::Return,
            "ret" => Self::Ret,
            "self" => Self::SelfKw,
            "Self" => Self::SelfType,
            "static" => Self::Static,
            "struct" => Self::Struct,
            "take" => Self::Take,
            "trait" => Self::Trait,
            "true" => Self::True,
            "type" => Self::Type,
            "unsafe" => Self::Unsafe,
            "use" => Self::Use,
            "where" => Self::Where,
            "while" => Self::While,
            "macro" => Self::Macro,
            "yield" => Self::Yield,
            "dyn" => Self::Dyn,
            "union" => Self::Union,
            "virtual" => Self::Virtual,
            _ => return None,
        })
    }

    /// Stable debug name used by golden tests and diagnostics.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Eof => "EOF",
            Self::Newline => "NEWLINE",
            Self::Error => "ERROR",
            Self::Identifier => "NAME",
            Self::Int => "INT",
            Self::Float => "FLOAT",
            Self::Char => "CHAR",
            Self::String => "STRING",
            Self::Bytes => "BYTES",
            Self::As => "as",
            Self::Async => "async",
            Self::Await => "await",
            Self::Break => "break",
            Self::Const => "const",
            Self::Continue => "continue",
            Self::Defer => "defer",
            Self::Else => "else",
            Self::Enum => "enum",
            Self::Extern => "extern",
            Self::False => "false",
            Self::Fn => "fn",
            Self::For => "for",
            Self::If => "if",
            Self::Impl => "impl",
            Self::In => "in",
            Self::Let => "let",
            Self::Loop => "loop",
            Self::Match => "match",
            Self::Mod => "mod",
            Self::Module => "module",
            Self::Move => "move",
            Self::Mut => "mut",
            Self::Pub => "pub",
            Self::Public => "public",
            Self::Ref => "ref",
            Self::Return => "return",
            Self::Ret => "ret",
            Self::SelfKw => "self",
            Self::SelfType => "Self",
            Self::Static => "static",
            Self::Struct => "struct",
            Self::Take => "take",
            Self::Trait => "trait",
            Self::True => "true",
            Self::Type => "type",
            Self::Unsafe => "unsafe",
            Self::Use => "use",
            Self::Where => "where",
            Self::While => "while",
            Self::Macro => "macro",
            Self::Yield => "yield",
            Self::Dyn => "dyn",
            Self::Union => "union",
            Self::Virtual => "virtual",
            Self::ColonColon => "::",
            Self::Arrow => "->",
            Self::FatArrow => "=>",
            Self::EqEq => "==",
            Self::NotEq => "!=",
            Self::LessEq => "<=",
            Self::GreaterEq => ">=",
            Self::AndAnd => "&&",
            Self::OrOr => "||",
            Self::Shl => "<<",
            Self::Shr => ">>",
            Self::PlusEq => "+=",
            Self::MinusEq => "-=",
            Self::StarEq => "*=",
            Self::SlashEq => "/=",
            Self::DotDotEq => "..=",
            Self::DotDot => "..",
            Self::Hash => "#",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::Comma => ",",
            Self::Colon => ":",
            Self::Semi => ";",
            Self::Dot => ".",
            Self::Question => "?",
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Star => "*",
            Self::Slash => "/",
            Self::Percent => "%",
            Self::Bang => "!",
            Self::Tilde => "~",
            Self::Amp => "&",
            Self::Pipe => "|",
            Self::Caret => "^",
            Self::Less => "<",
            Self::Greater => ">",
            Self::Eq => "=",
        }
    }
}

/// A token with original spelling and source span.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    /// Token category.
    pub kind: TokenKind,
    /// Original source span.
    pub span: Span,
    /// Exact source spelling, including delimiters for literals.
    pub text: String,
    /// Trivia immediately preceding this token.
    pub leading: Vec<Trivia>,
}

impl Token {
    /// Constructs a token without leading trivia.
    pub fn new(kind: TokenKind, span: Span, text: impl Into<String>) -> Self {
        Self {
            kind,
            span,
            text: text.into(),
            leading: Vec::new(),
        }
    }

    /// Returns a copy with retained leading trivia.
    pub fn with_leading(mut self, leading: Vec<Trivia>) -> Self {
        self.leading = leading;
        self
    }

    /// Whether this token is an identifier with the supplied spelling.
    pub fn is_name(&self, name: &str) -> bool {
        self.kind == TokenKind::Identifier && self.text == name
    }
}

impl fmt::Display for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?} {:?}", self.kind.name(), self.span, self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_source::{FileId, Span};

    #[test]
    fn keyword_aliases_remain_distinct_tokens_for_formatter_normalization() {
        assert_eq!(TokenKind::keyword("module"), Some(TokenKind::Module));
        assert_eq!(TokenKind::keyword("ret"), Some(TokenKind::Ret));
        assert_eq!(TokenKind::keyword("borrow"), None);
        assert_eq!(
            Token::new(TokenKind::Plus, Span::new(FileId(0), 0, 1), "+")
                .kind
                .name(),
            "+"
        );
    }
}
