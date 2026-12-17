//! NIDL lexer.
//!
//! Token kinds are deliberately explicit (no regex, no preprocessor): the
//! parser is a recursive-descent parser over this stream, and every recovery
//! path consumes at least one token.

use std::fmt;

/// NIDL token kinds.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Tok {
    /// Identifier or keyword.
    Ident(String),
    /// Integer literal (may be negative only via a leading `-` token).
    Int(i64),
    /// String literal with escapes already decoded.
    Str(String),
    /// `{`
    LBrace,
    /// `}`
    RBrace,
    /// `(`
    LParen,
    /// `)`
    RParen,
    /// `<`
    Lt,
    /// `>`
    Gt,
    /// `,`
    Comma,
    /// `;`
    Semi,
    /// `:`
    Colon,
    /// `=`
    Eq,
    /// `@`
    At,
    /// `#`
    Hash,
    /// `-`
    Dash,
    /// `.`
    Dot,
    /// `->`
    Arrow,
    /// `[`
    LBracket,
    /// `]`
    RBracket,
    /// End of file.
    Eof,
}

impl fmt::Display for Tok {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ident(s) => write!(f, "`{s}`"),
            Self::Int(v) => write!(f, "`{v}`"),
            Self::Str(s) => write!(f, "string \"{s}\""),
            Self::LBrace => write!(f, "`{{`"),
            Self::RBrace => write!(f, "`}}`"),
            Self::LParen => write!(f, "`(`"),
            Self::RParen => write!(f, "`)`"),
            Self::Lt => write!(f, "`<`"),
            Self::Gt => write!(f, "`>`"),
            Self::Comma => write!(f, "`,`"),
            Self::Semi => write!(f, "`;`"),
            Self::Colon => write!(f, "`:`"),
            Self::Eq => write!(f, "`=`"),
            Self::At => write!(f, "`@`"),
            Self::Hash => write!(f, "`#`"),
            Self::Dash => write!(f, "`-`"),
            Self::Dot => write!(f, "`.`"),
            Self::Arrow => write!(f, "`->`"),
            Self::LBracket => write!(f, "`[`"),
            Self::RBracket => write!(f, "`]`"),
            Self::Eof => write!(f, "end of file"),
        }
    }
}

/// Token plus 1-based source position.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Token {
    /// Token kind.
    pub kind: Tok,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub column: u32,
}

/// A lexical error.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LexError {
    /// Message.
    pub message: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub column: u32,
}

/// Tokens plus the doc comments that preceded them: `(line, text)`.
pub type Lexed = (Vec<Token>, Vec<(u32, String)>);

/// Splits source into tokens. `doc` comments (`///`) are returned separately so
/// the parser can attach them to declarations.
pub fn lex(source: &str) -> Result<Lexed, LexError> {
    let mut tokens = Vec::new();
    let mut docs = Vec::new();
    let bytes: Vec<char> = source.chars().collect();
    let mut i = 0usize;
    let mut line = 1u32;
    let mut column = 1u32;
    while i < bytes.len() {
        let c = bytes[i];
        // Whitespace.
        if c == '\n' {
            i += 1;
            line += 1;
            column = 1;
            continue;
        }
        if c.is_whitespace() {
            i += 1;
            column += 1;
            continue;
        }
        // Comments.
        if c == '/' && bytes.get(i + 1) == Some(&'/') {
            let start = i;
            while i < bytes.len() && bytes[i] != '\n' {
                i += 1;
            }
            let text: String = bytes[start..i].iter().collect();
            if let Some(doc) = text.strip_prefix("///") {
                docs.push((line, doc.trim().to_string()));
            }
            continue;
        }
        if c == '/' && bytes.get(i + 1) == Some(&'*') {
            i += 2;
            column += 2;
            let mut closed = false;
            while i < bytes.len() {
                if bytes[i] == '*' && bytes.get(i + 1) == Some(&'/') {
                    i += 2;
                    column += 2;
                    closed = true;
                    break;
                }
                if bytes[i] == '\n' {
                    line += 1;
                    column = 1;
                } else {
                    column += 1;
                }
                i += 1;
            }
            if !closed {
                return Err(LexError {
                    message: "unterminated block comment".into(),
                    line,
                    column,
                });
            }
            continue;
        }
        let start_line = line;
        let start_col = column;
        // Identifiers / keywords.
        if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == '_') {
                i += 1;
                column += 1;
            }
            tokens.push(Token {
                kind: Tok::Ident(bytes[start..i].iter().collect()),
                line: start_line,
                column: start_col,
            });
            continue;
        }
        // Integers.
        if c.is_ascii_digit() {
            let start = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
                column += 1;
            }
            let text: String = bytes[start..i].iter().collect();
            let value = text.parse::<i64>().map_err(|_| LexError {
                message: format!("integer literal `{text}` does not fit in i64"),
                line: start_line,
                column: start_col,
            })?;
            tokens.push(Token {
                kind: Tok::Int(value),
                line: start_line,
                column: start_col,
            });
            continue;
        }
        // Strings.
        if c == '"' {
            i += 1;
            column += 1;
            let mut out = String::new();
            let mut closed = false;
            while i < bytes.len() {
                let ch = bytes[i];
                if ch == '"' {
                    i += 1;
                    column += 1;
                    closed = true;
                    break;
                }
                if ch == '\\' {
                    i += 1;
                    column += 1;
                    let esc = *bytes.get(i).ok_or_else(|| LexError {
                        message: "unterminated string escape".into(),
                        line,
                        column,
                    })?;
                    match esc {
                        'n' => out.push('\n'),
                        't' => out.push('\t'),
                        'r' => out.push('\r'),
                        '\\' => out.push('\\'),
                        '"' => out.push('"'),
                        '0' => out.push('\0'),
                        other => {
                            return Err(LexError {
                                message: format!("unsupported escape `\\{other}`"),
                                line,
                                column,
                            });
                        }
                    }
                    i += 1;
                    column += 1;
                    continue;
                }
                if ch == '\n' {
                    return Err(LexError {
                        message: "newline inside string literal".into(),
                        line,
                        column,
                    });
                }
                out.push(ch);
                i += 1;
                column += 1;
            }
            if !closed {
                return Err(LexError {
                    message: "unterminated string literal".into(),
                    line: start_line,
                    column: start_col,
                });
            }
            tokens.push(Token {
                kind: Tok::Str(out),
                line: start_line,
                column: start_col,
            });
            continue;
        }
        // Punctuation.
        let two = if i + 1 < bytes.len() {
            Some((c, bytes[i + 1]))
        } else {
            None
        };
        let kind = match two {
            Some(('-', '>')) => {
                i += 2;
                column += 2;
                tokens.push(Token {
                    kind: Tok::Arrow,
                    line: start_line,
                    column: start_col,
                });
                continue;
            }
            _ => match c {
                '{' => Tok::LBrace,
                '}' => Tok::RBrace,
                '(' => Tok::LParen,
                ')' => Tok::RParen,
                '<' => Tok::Lt,
                '>' => Tok::Gt,
                ',' => Tok::Comma,
                ';' => Tok::Semi,
                ':' => Tok::Colon,
                '=' => Tok::Eq,
                '@' => Tok::At,
                '#' => Tok::Hash,
                '-' => Tok::Dash,
                '.' => Tok::Dot,
                '[' => Tok::LBracket,
                ']' => Tok::RBracket,
                other => {
                    return Err(LexError {
                        message: format!("unexpected character `{other}`"),
                        line: start_line,
                        column: start_col,
                    });
                }
            },
        };
        i += 1;
        column += 1;
        tokens.push(Token {
            kind,
            line: start_line,
            column: start_col,
        });
    }
    tokens.push(Token {
        kind: Tok::Eof,
        line,
        column,
    });
    Ok((tokens, docs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_contract_header() {
        let (tokens, docs) = lex("/// doc\nnidl 0.1;\npackage a:b@1.0.0;\n").unwrap();
        assert!(docs.iter().any(|(_, d)| d == "doc"));
        assert!(matches!(tokens[0].kind, Tok::Ident(ref s) if s == "nidl"));
        assert!(tokens.iter().any(|t| t.kind == Tok::At));
    }

    #[test]
    fn rejects_unterminated_string() {
        assert!(lex("package \"a;").is_err());
    }
}
