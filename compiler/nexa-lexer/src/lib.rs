//! Total UTF-8 lexer for Nexa Core-2027.
//!
//! The lexer uses maximal munch for operators, emits explicit `NEWLINE` tokens,
//! retains comments as token-leading trivia, and reports malformed input without
//! panicking or indexing through invalid UTF-8.

use nexa_diag::{Diagnostic, Diagnostics, Fix, RepairTier, Stage};
use nexa_source::{FileId, Span};
use nexa_token::{Token, TokenKind, Trivia};
use unicode_normalization::UnicodeNormalization;

/// Result of lexing one source file.
#[derive(Clone, Debug, Default)]
pub struct Lexed {
    /// Tokens, always terminated by exactly one `EOF` token.
    pub tokens: Vec<Token>,
    /// Lexical diagnostics in source order.
    pub diagnostics: Diagnostics,
}

/// Lexes a valid UTF-8 source string.
pub fn lex(file: FileId, source: &str) -> Lexed {
    Lexer::new(file, source).run()
}

/// Lexes arbitrary bytes without panicking.
///
/// Invalid UTF-8 is reported as E0001 with byte-accurate spans. Because a
/// malformed byte stream has no Unicode tokenization, the returned stream is a
/// sequence of error tokens followed by EOF; callers can still inspect and
/// recover from the input deterministically.
pub fn lex_bytes(file: FileId, source: &[u8]) -> Lexed {
    match std::str::from_utf8(source) {
        Ok(text) => lex(file, text),
        Err(_) => {
            let mut result = Lexed::default();
            let mut cursor = 0usize;
            while cursor < source.len() {
                let suffix = &source[cursor..];
                let Err(error) = std::str::from_utf8(suffix) else {
                    break;
                };
                let start = cursor.saturating_add(error.valid_up_to());
                if start >= source.len() {
                    break;
                }
                let length = error.error_len().unwrap_or(1).max(1);
                let end = start.saturating_add(length).min(source.len());
                let span = Span::new(file, start as u32, end as u32);
                result.diagnostics.push(Diagnostic::error(
                    "E0001",
                    Stage::Lex,
                    span,
                    "source is not valid UTF-8",
                ));
                result.tokens.push(Token::new(
                    TokenKind::Error,
                    span,
                    String::from_utf8_lossy(&source[start..end]),
                ));
                cursor = end;
            }
            result.tokens.push(Token::new(
                TokenKind::Eof,
                Span::point(file, source.len() as u32),
                "",
            ));
            result
        }
    }
}

/// Source text for a token, clamped to UTF-8 character boundaries.
///
/// Phase 12D (F-12D-05): the lexer used to slice `&self.source[start..end]`
/// directly, so a multi-byte character reached through an escape sequence
/// (`"\\é"`) left the cursor inside `é` and panicked with "byte index is not a
/// char boundary". The scan loop is fixed at its root (`Lexer::advance_char`);
/// this free function keeps any *future* mid-character cursor position from
/// turning a lexer bug into a crash. It borrows only the source string, so
/// callers can still mutate the lexer afterwards.
fn text_at(source: &str, start: usize, end: usize) -> &str {
    let mut start = start.min(source.len());
    let mut end = end.min(source.len());
    while start < source.len() && !source.is_char_boundary(start) {
        start += 1;
    }
    while end < source.len() && !source.is_char_boundary(end) {
        end += 1;
    }
    if end < start {
        end = start;
    }
    &source[start..end]
}

struct Lexer<'a> {
    file: FileId,
    source: &'a str,
    bytes: &'a [u8],
    position: usize,
    leading: Vec<Trivia>,
    tokens: Vec<Token>,
    diagnostics: Diagnostics,
}

impl<'a> Lexer<'a> {
    fn new(file: FileId, source: &'a str) -> Self {
        Self {
            file,
            source,
            bytes: source.as_bytes(),
            position: 0,
            leading: Vec::new(),
            tokens: Vec::new(),
            diagnostics: Diagnostics::new(),
        }
    }

    fn run(mut self) -> Lexed {
        while self.position < self.bytes.len() {
            if self.consume_trivia() {
                continue;
            }
            let start = self.position;
            let Some(character) = self.peek_char() else {
                break;
            };
            if character == '\n' || character == '\r' {
                let end = self.consume_newline();
                self.emit(Token::new(
                    TokenKind::Newline,
                    self.span(start, end),
                    text_at(self.source, start, end),
                ));
                continue;
            }
            if character == 'b' && self.bytes.get(self.position + 1) == Some(&b'"') {
                self.lex_string(true);
                continue;
            }
            if is_identifier_start(character) {
                self.lex_identifier();
                continue;
            }
            if character.is_ascii_digit() {
                self.lex_number();
                continue;
            }
            if character == '"' {
                self.lex_string(false);
                continue;
            }
            if character == '\'' {
                self.lex_char();
                continue;
            }
            self.lex_punctuation_or_error();
        }
        let eof = Span::point(self.file, self.bytes.len() as u32);
        self.emit(Token::new(TokenKind::Eof, eof, ""));
        Lexed {
            tokens: self.tokens,
            diagnostics: self.diagnostics,
        }
    }

    fn span(&self, start: usize, end: usize) -> Span {
        debug_assert!(
            self.source.is_char_boundary(start) && self.source.is_char_boundary(end),
            "span {start}..{end} must fall on UTF-8 character boundaries (Phase 12D F-12D-05)"
        );
        Span::new(self.file, start as u32, end as u32)
    }

    /// Advances one whole UTF-8 scalar, never stopping inside a character.
    fn advance_char(&mut self) -> bool {
        match self.peek_char() {
            Some(ch) => {
                self.position += ch.len_utf8();
                true
            }
            None => false,
        }
    }

    fn peek_char(&self) -> Option<char> {
        self.source.get(self.position..)?.chars().next()
    }

    fn emit(&mut self, mut token: Token) {
        token.leading = std::mem::take(&mut self.leading);
        self.tokens.push(token);
    }

    fn error(&mut self, code: &str, span: Span, message: impl Into<String>) {
        self.diagnostics
            .push(Diagnostic::error(code, Stage::Lex, span, message));
    }

    fn consume_trivia(&mut self) -> bool {
        let Some(character) = self.peek_char() else {
            return false;
        };
        if character == ' ' || character == '\t' || character == '\u{0b}' || character == '\u{0c}' {
            let start = self.position;
            while matches!(self.peek_char(), Some(' ' | '\t' | '\u{0b}' | '\u{0c}')) {
                self.position += self.peek_char().map_or(1, char::len_utf8);
            }
            self.leading
                .push(Trivia::Whitespace(self.span(start, self.position)));
            return true;
        }
        if character == '/' && self.bytes.get(self.position + 1) == Some(&b'/') {
            let start = self.position;
            self.position += 2;
            while let Some(next) = self.peek_char() {
                if next == '\n' || next == '\r' {
                    break;
                }
                self.position += next.len_utf8();
            }
            self.leading
                .push(Trivia::LineComment(self.span(start, self.position)));
            return true;
        }
        if character == '/' && self.bytes.get(self.position + 1) == Some(&b'*') {
            let start = self.position;
            self.position += 2;
            let mut depth = 1u32;
            while self.position < self.bytes.len() && depth > 0 {
                if self.bytes.get(self.position) == Some(&b'/')
                    && self.bytes.get(self.position + 1) == Some(&b'*')
                {
                    depth = depth.saturating_add(1);
                    self.position += 2;
                } else if self.bytes.get(self.position) == Some(&b'*')
                    && self.bytes.get(self.position + 1) == Some(&b'/')
                {
                    depth = depth.saturating_sub(1);
                    self.position += 2;
                } else if let Some(next) = self.peek_char() {
                    self.position += next.len_utf8();
                } else {
                    break;
                }
            }
            if depth != 0 {
                self.error(
                    "E0002",
                    self.span(start, self.position),
                    "unterminated block comment",
                );
            }
            self.leading
                .push(Trivia::BlockComment(self.span(start, self.position)));
            return true;
        }
        false
    }

    fn consume_newline(&mut self) -> usize {
        if self.bytes.get(self.position) == Some(&b'\r')
            && self.bytes.get(self.position + 1) == Some(&b'\n')
        {
            self.position += 2;
        } else {
            self.position += 1;
        }
        self.position
    }

    fn lex_identifier(&mut self) {
        let start = self.position;
        let first = self.peek_char().expect("identifier has a first character");
        self.position += first.len_utf8();
        let underscore_start = first == '_';
        while let Some(next) = self.peek_char() {
            if is_identifier_continue(next) {
                self.position += next.len_utf8();
            } else {
                break;
            }
        }
        let text = text_at(self.source, start, self.position);
        let span = self.span(start, self.position);
        let has_bidi = text.chars().any(is_bidi_control);
        let normalized = text.nfc().collect::<String>();
        let non_nfc = normalized != text;
        let invalid_underscore = underscore_start && text != "_";
        if has_bidi || non_nfc || invalid_underscore {
            let (message, fix) = if has_bidi {
                (
                    "bidirectional control characters are not allowed in identifiers",
                    None,
                )
            } else if non_nfc {
                (
                    "identifier spelling must be NFC-normalized",
                    Some(Fix {
                        id: "normalize-identifier-nfc".to_string(),
                        summary: "normalize identifier spelling to NFC".to_string(),
                        span,
                        replacement: normalized,
                        repair_tier: RepairTier::T1,
                    }),
                )
            } else {
                (
                    "an identifier cannot begin with `_`; use `_` only as a wildcard/discard",
                    None,
                )
            };
            let mut diagnostic = Diagnostic::error("E0001", Stage::Lex, span, message);
            if let Some(fix) = fix {
                diagnostic = diagnostic.fix(fix);
            }
            self.diagnostics.push(diagnostic);
            self.emit(Token::new(TokenKind::Error, span, text));
            return;
        }
        let kind = TokenKind::keyword(text).unwrap_or(TokenKind::Identifier);
        self.emit(Token::new(kind, span, text));
    }

    fn lex_number(&mut self) {
        let start = self.position;
        let mut kind = TokenKind::Int;
        let mut malformed = false;
        if self.bytes.get(self.position) == Some(&b'0') {
            match self.bytes.get(self.position + 1).copied() {
                Some(b'x' | b'X') => {
                    self.position += 2;
                    let digits = self.consume_digit_run(16);
                    if digits == 0 {
                        malformed = true;
                    }
                    if digits > 0 {
                        self.consume_prefixed_suffix(&mut malformed);
                    } else if self.peek_is_ascii_alphanumeric_or_underscore() {
                        self.consume_bad_numeric_tail();
                        malformed = true;
                    }
                }
                Some(b'o' | b'O') => {
                    self.position += 2;
                    let digits = self.consume_digit_run(8);
                    if digits == 0 {
                        malformed = true;
                    }
                    if digits > 0 {
                        self.consume_prefixed_suffix(&mut malformed);
                    } else if self.peek_is_ascii_alphanumeric_or_underscore() {
                        self.consume_bad_numeric_tail();
                        malformed = true;
                    }
                }
                Some(b'b' | b'B') => {
                    self.position += 2;
                    let digits = self.consume_digit_run(2);
                    if digits == 0 {
                        malformed = true;
                    }
                    if digits > 0 {
                        self.consume_prefixed_suffix(&mut malformed);
                    } else if self.peek_is_ascii_alphanumeric_or_underscore() {
                        self.consume_bad_numeric_tail();
                        malformed = true;
                    }
                }
                _ => {
                    self.consume_digit_run(10);
                    self.lex_decimal_suffix_or_fraction(&mut kind, &mut malformed);
                }
            }
        } else {
            self.consume_digit_run(10);
            self.lex_decimal_suffix_or_fraction(&mut kind, &mut malformed);
        }
        if malformed {
            let span = self.span(start, self.position);
            self.error("E0001", span, "malformed numeric literal");
            self.emit(Token::new(
                TokenKind::Error,
                span,
                text_at(self.source, start, self.position),
            ));
        } else {
            let span = self.span(start, self.position);
            self.emit(Token::new(
                kind,
                span,
                text_at(self.source, start, self.position),
            ));
        }
    }

    fn consume_prefixed_suffix(&mut self, malformed: &mut bool) {
        let start = self.position;
        while self
            .bytes
            .get(self.position)
            .is_some_and(u8::is_ascii_alphanumeric)
        {
            self.position += 1;
        }
        if start != self.position {
            let suffix = text_at(self.source, start, self.position);
            if !matches!(
                suffix,
                "i8" | "i16"
                    | "i32"
                    | "i64"
                    | "i128"
                    | "isize"
                    | "u8"
                    | "u16"
                    | "u32"
                    | "u64"
                    | "u128"
                    | "usize"
            ) {
                *malformed = true;
            }
        }
        if self.bytes.get(self.position) == Some(&b'_') {
            self.consume_bad_numeric_tail();
            *malformed = true;
        }
    }

    fn lex_decimal_suffix_or_fraction(&mut self, kind: &mut TokenKind, malformed: &mut bool) {
        if self.bytes.get(self.position) == Some(&b'.')
            && self.bytes.get(self.position + 1) != Some(&b'.')
            && self
                .bytes
                .get(self.position + 1)
                .is_some_and(u8::is_ascii_digit)
        {
            *kind = TokenKind::Float;
            self.position += 1;
            if self.consume_digit_run(10) == 0 {
                *malformed = true;
            }
        }
        if matches!(self.bytes.get(self.position), Some(b'e' | b'E')) {
            *kind = TokenKind::Float;
            self.position += 1;
            if matches!(self.bytes.get(self.position), Some(b'+' | b'-')) {
                self.position += 1;
            }
            if self.consume_digit_run(10) == 0 {
                *malformed = true;
            }
        }
        let suffix_start = self.position;
        while self
            .bytes
            .get(self.position)
            .is_some_and(u8::is_ascii_alphanumeric)
        {
            self.position += 1;
        }
        if suffix_start != self.position {
            let suffix = text_at(self.source, suffix_start, self.position);
            let valid = matches!(
                suffix,
                "i8" | "i16"
                    | "i32"
                    | "i64"
                    | "i128"
                    | "isize"
                    | "u8"
                    | "u16"
                    | "u32"
                    | "u64"
                    | "u128"
                    | "usize"
                    | "f32"
                    | "f64"
            );
            if !valid || (suffix.starts_with('f') && *kind != TokenKind::Float) {
                *malformed = true;
            } else if suffix.starts_with('f') {
                *kind = TokenKind::Float;
            }
        }
        if self.bytes.get(self.position) == Some(&b'_') {
            self.consume_bad_numeric_tail();
            *malformed = true;
        }
    }

    fn consume_digit_run(&mut self, radix: u32) -> usize {
        let mut count = 0usize;
        let mut previous_digit = false;
        while let Some(byte) = self.bytes.get(self.position).copied() {
            if byte == b'_' {
                let next_is_digit = self
                    .bytes
                    .get(self.position + 1)
                    .and_then(|next| char::from(*next).to_digit(radix))
                    .is_some();
                if !previous_digit || !next_is_digit {
                    break;
                }
                previous_digit = false;
                self.position += 1;
                continue;
            }
            if char::from(byte).is_digit(radix) {
                count += 1;
                previous_digit = true;
                self.position += 1;
                continue;
            }
            break;
        }
        count
    }

    fn peek_is_ascii_alphanumeric_or_underscore(&self) -> bool {
        self.bytes
            .get(self.position)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
    }

    fn consume_bad_numeric_tail(&mut self) {
        while self
            .bytes
            .get(self.position)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            self.position += 1;
        }
    }

    fn lex_string(&mut self, bytes_literal: bool) {
        let start = self.position;
        if bytes_literal {
            self.position += 1; // b
        }
        self.position += 1; // opening quote
        let mut valid = true;
        let mut closed = false;
        while self.position < self.bytes.len() {
            let Some(character) = self.peek_char() else {
                break;
            };
            if character == '"' {
                self.position += 1;
                closed = true;
                break;
            }
            if character == '\n' || character == '\r' {
                valid = false;
                self.error(
                    "E0001",
                    self.span(self.position, self.position + character.len_utf8()),
                    "newline is not allowed in an ordinary string literal",
                );
                break;
            }
            if character == '\\' {
                if !self.consume_escape(bytes_literal, false) {
                    valid = false;
                }
                continue;
            }
            if bytes_literal && !character.is_ascii() {
                valid = false;
                self.error(
                    "E0001",
                    self.span(self.position, self.position + character.len_utf8()),
                    "non-ASCII source characters in a byte string require a byte escape",
                );
            }
            self.position += character.len_utf8();
        }
        if !closed {
            valid = false;
            self.error(
                "E0002",
                self.span(start, self.position),
                "unterminated string literal",
            );
        }
        let span = self.span(start, self.position);
        self.emit(Token::new(
            if valid {
                if bytes_literal {
                    TokenKind::Bytes
                } else {
                    TokenKind::String
                }
            } else {
                TokenKind::Error
            },
            span,
            text_at(self.source, start, self.position),
        ));
    }

    fn lex_char(&mut self) {
        let start = self.position;
        self.position += 1; // opening quote
        let mut valid = true;
        let mut scalar_count = 0u32;
        let mut closed = false;
        while self.position < self.bytes.len() {
            let Some(character) = self.peek_char() else {
                break;
            };
            if character == '\'' {
                self.position += 1;
                closed = true;
                break;
            }
            if character == '\n' || character == '\r' {
                valid = false;
                self.error(
                    "E0001",
                    self.span(self.position, self.position + character.len_utf8()),
                    "newline is not allowed in a character literal",
                );
                break;
            }
            if character == '\\' {
                scalar_count += 1;
                if !self.consume_escape(false, true) {
                    valid = false;
                }
            } else {
                scalar_count += 1;
                if is_bidi_control(character) {
                    valid = false;
                    self.error(
                        "E0001",
                        self.span(self.position, self.position + character.len_utf8()),
                        "bidirectional control characters are not allowed in character literals",
                    );
                }
                self.position += character.len_utf8();
            }
        }
        if scalar_count != 1 {
            valid = false;
            self.error(
                "E0001",
                self.span(start, self.position),
                "a character literal must contain exactly one Unicode scalar or escape",
            );
        }
        if !closed {
            valid = false;
            self.error(
                "E0002",
                self.span(start, self.position),
                "unterminated character literal",
            );
        }
        let span = self.span(start, self.position);
        self.emit(Token::new(
            if valid {
                TokenKind::Char
            } else {
                TokenKind::Error
            },
            span,
            text_at(self.source, start, self.position),
        ));
    }

    fn consume_escape(&mut self, bytes_literal: bool, character_literal: bool) -> bool {
        let slash = self.position;
        self.position += 1;
        let Some(escape) = self.bytes.get(self.position).copied() else {
            self.error(
                "E0001",
                self.span(slash, self.position),
                "unterminated escape sequence",
            );
            return false;
        };
        match escape {
            b'n' | b'r' | b't' | b'\\' | b'"' | b'\'' | b'0' => {
                self.position += 1;
                true
            }
            b'x' => {
                self.position += 1; // x
                let mut digits = 0usize;
                while digits < 2
                    && self
                        .bytes
                        .get(self.position)
                        .is_some_and(u8::is_ascii_hexdigit)
                {
                    self.position += 1;
                    digits += 1;
                }
                if digits == 2 {
                    true
                } else {
                    self.error(
                        "E0001",
                        self.span(slash, self.position),
                        "\\x escape requires two hexadecimal digits",
                    );
                    false
                }
            }
            b'u' if !bytes_literal => {
                self.position += 1;
                if self.bytes.get(self.position) != Some(&b'{') {
                    self.error(
                        "E0001",
                        self.span(slash, self.position),
                        "Unicode escape must use \\u{...}",
                    );
                    return false;
                }
                self.position += 1;
                let digits_start = self.position;
                let mut digits = 0usize;
                while self
                    .bytes
                    .get(self.position)
                    .is_some_and(u8::is_ascii_hexdigit)
                {
                    digits += 1;
                    self.position += 1;
                }
                let value =
                    u32::from_str_radix(text_at(self.source, digits_start, self.position), 16).ok();
                let closed = self.bytes.get(self.position) == Some(&b'}');
                if closed {
                    self.position += 1;
                }
                if digits == 0
                    || digits > 6
                    || !closed
                    || value.is_none_or(|value| char::from_u32(value).is_none())
                {
                    self.error(
                        "E0001",
                        self.span(slash, self.position),
                        "invalid Unicode escape",
                    );
                    false
                } else {
                    true
                }
            }
            _ => {
                // F-12D-05: advance a whole character, not one byte — the
                // escape character may be multi-byte (`"\\é"`).
                if !self.advance_char() {
                    self.position = self.source.len();
                }
                let message = if character_literal {
                    "unknown character escape"
                } else if bytes_literal {
                    "byte strings support only simple escapes and \\xNN"
                } else {
                    "unknown string escape"
                };
                self.error("E0001", self.span(slash, self.position), message);
                false
            }
        }
    }

    fn lex_punctuation_or_error(&mut self) {
        let start = self.position;
        let rest = &self.bytes[self.position..];
        let (kind, length) = if rest.starts_with(b"::") {
            (TokenKind::ColonColon, 2)
        } else if rest.starts_with(b"->") {
            (TokenKind::Arrow, 2)
        } else if rest.starts_with(b"=>") {
            (TokenKind::FatArrow, 2)
        } else if rest.starts_with(b"==") {
            (TokenKind::EqEq, 2)
        } else if rest.starts_with(b"!=") {
            (TokenKind::NotEq, 2)
        } else if rest.starts_with(b"<=") {
            (TokenKind::LessEq, 2)
        } else if rest.starts_with(b">=") {
            (TokenKind::GreaterEq, 2)
        } else if rest.starts_with(b"&&") {
            (TokenKind::AndAnd, 2)
        } else if rest.starts_with(b"||") {
            (TokenKind::OrOr, 2)
        } else if rest.starts_with(b"<<") {
            (TokenKind::Shl, 2)
        } else if rest.starts_with(b">>") {
            (TokenKind::Shr, 2)
        } else if rest.starts_with(b"+=") {
            (TokenKind::PlusEq, 2)
        } else if rest.starts_with(b"-=") {
            (TokenKind::MinusEq, 2)
        } else if rest.starts_with(b"*=") {
            (TokenKind::StarEq, 2)
        } else if rest.starts_with(b"/=") {
            (TokenKind::SlashEq, 2)
        } else if rest.starts_with(b"..=") {
            (TokenKind::DotDotEq, 3)
        } else if rest.starts_with(b"..") {
            (TokenKind::DotDot, 2)
        } else {
            let kind = match rest[0] {
                b'#' => TokenKind::Hash,
                b'[' => TokenKind::LBracket,
                b']' => TokenKind::RBracket,
                b'{' => TokenKind::LBrace,
                b'}' => TokenKind::RBrace,
                b'(' => TokenKind::LParen,
                b')' => TokenKind::RParen,
                b',' => TokenKind::Comma,
                b':' => TokenKind::Colon,
                b';' => TokenKind::Semi,
                b'.' => TokenKind::Dot,
                b'?' => TokenKind::Question,
                b'+' => TokenKind::Plus,
                b'-' => TokenKind::Minus,
                b'*' => TokenKind::Star,
                b'/' => TokenKind::Slash,
                b'%' => TokenKind::Percent,
                b'!' => TokenKind::Bang,
                b'~' => TokenKind::Tilde,
                b'&' => TokenKind::Amp,
                b'|' => TokenKind::Pipe,
                b'^' => TokenKind::Caret,
                b'<' => TokenKind::Less,
                b'>' => TokenKind::Greater,
                b'=' => TokenKind::Eq,
                _ => {
                    let character = self.peek_char().unwrap_or('\u{fffd}');
                    let end =
                        self.position + character.len_utf8().min(self.bytes.len() - self.position);
                    let span = self.span(self.position, end);
                    self.error("E0001", span, format!("invalid character `{character}`"));
                    self.position = end;
                    self.emit(Token::new(TokenKind::Error, span, &self.source[start..end]));
                    return;
                }
            };
            (kind, 1)
        };
        self.position += length;
        let span = self.span(start, self.position);
        self.emit(Token::new(
            kind,
            span,
            text_at(self.source, start, self.position),
        ));
    }
}

fn is_identifier_start(character: char) -> bool {
    character == '_' || unicode_ident::is_xid_start(character)
}

fn is_identifier_continue(character: char) -> bool {
    character == '_' || unicode_ident::is_xid_continue(character)
}

fn is_bidi_control(character: char) -> bool {
    matches!(
        character,
        '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'
            | '\u{202b}'
            | '\u{202c}'
            | '\u{202d}'
            | '\u{202e}'
            | '\u{2066}'
            | '\u{2067}'
            | '\u{2068}'
            | '\u{2069}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_token::TokenKind;

    fn kinds(source: &str) -> Vec<TokenKind> {
        lex(FileId(0), source)
            .tokens
            .into_iter()
            .map(|token| token.kind)
            .collect()
    }

    /// Fail-before / pass-after regression test (Phase 12D, F-12D-05).
    ///
    /// Found by the 12D mutation harness (`compiler/nexa/tests/fuzz_mutation.rs`)
    /// at iteration 87391 / seed index 2. Before the fix, the unknown-escape
    /// arm advanced the cursor by one *byte*, so this input left
    /// `self.position` inside `é` and the token text slice panicked with
    /// "byte index 19 is not a char boundary; it is inside 'é'". The whole
    /// process aborted, so `nexa check`/`nexa build` crashed on a 20-byte file.
    #[test]
    fn multibyte_character_after_a_backslash_does_not_panic() {
        // (source, must report a diagnostic) — `"\\é"` is a *valid* escaped
        // backslash followed by `é`, so it must lex cleanly.
        for (source, expects_error) in [
            ("\"unterminated str\\é g", true),
            ("\"esc\\é\"", true),
            ("'\\é'", true),
            ("\"\\\\é\"", false),
            ("\"\\λ\"", true),
            ("\"\\🚀\"", true),
        ] {
            let result = lex(FileId(0), source);
            assert!(
                matches!(result.tokens.last().map(|t| &t.kind), Some(TokenKind::Eof)),
                "lexing {source:?} must still terminate with EOF"
            );
            assert_eq!(
                !result.diagnostics.is_empty(),
                expects_error,
                "lexing {source:?} diagnostic expectation mismatch: {:?}",
                result.diagnostics.as_slice()
            );
            // Every emitted span must be a valid UTF-8 slice of the source.
            for token in &result.tokens {
                let start = token.span.start.0 as usize;
                let end = token.span.end.0 as usize;
                assert!(
                    source.is_char_boundary(start) && source.is_char_boundary(end),
                    "token span {start}..{end} for {source:?} is not on a char boundary"
                );
            }
        }
    }

    #[test]
    fn maximal_munch_and_newline_tokens() {
        let result = lex(FileId(0), "a..=b && c || d\r\n");
        assert!(result.diagnostics.is_empty());
        assert_eq!(
            result
                .tokens
                .iter()
                .map(|token| token.kind)
                .collect::<Vec<_>>(),
            vec![
                TokenKind::Identifier,
                TokenKind::DotDotEq,
                TokenKind::Identifier,
                TokenKind::AndAnd,
                TokenKind::Identifier,
                TokenKind::OrOr,
                TokenKind::Identifier,
                TokenKind::Newline,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn unicode_identifiers_and_literals() {
        let result = lex(FileId(0), "λ变量: Char = '🙂'; text = \"héllo\\u{03bb}\"");
        assert!(
            result.diagnostics.is_empty(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        assert_eq!(result.tokens[0].text, "λ变量");
        assert_eq!(
            result
                .tokens
                .iter()
                .filter(|token| token.kind == TokenKind::Char)
                .count(),
            1
        );
    }

    #[test]
    fn nested_comments_and_invalid_literals_are_total() {
        let result = lex(
            FileId(0),
            "/* outer /* inner */ end */ 0b102 \"unterminated\n",
        );
        assert!(!result.diagnostics.is_empty());
        assert_eq!(
            result.tokens.last().map(|token| token.kind),
            Some(TokenKind::Eof)
        );
    }

    #[test]
    fn numeric_range_does_not_become_float() {
        let result = lex(FileId(0), "1..4 1.5f32 0xffu8");
        assert!(
            result.diagnostics.is_empty(),
            "{:?}",
            result.diagnostics.as_slice()
        );
        assert_eq!(
            result
                .tokens
                .iter()
                .map(|token| token.kind)
                .collect::<Vec<_>>(),
            vec![
                TokenKind::Int,
                TokenKind::DotDot,
                TokenKind::Int,
                TokenKind::Float,
                TokenKind::Int,
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn arbitrary_bytes_never_panic() {
        for value in 0u16..=255 {
            let bytes = [value as u8, 0xff, b'"', b'\\', b'\n'];
            let result = lex_bytes(FileId(0), &bytes);
            assert_eq!(
                result.tokens.last().map(|token| token.kind),
                Some(TokenKind::Eof)
            );
        }
    }

    #[test]
    fn keyword_borrow_is_contextual() {
        assert_eq!(
            kinds("borrow mut take"),
            vec![
                TokenKind::Identifier,
                TokenKind::Mut,
                TokenKind::Take,
                TokenKind::Eof
            ]
        );
    }

    #[test]
    fn xid_continue_marks_are_not_accepted_in_non_nfc_spelling() {
        let result = lex(FileId(0), "e\u{301}");
        let diagnostic = result
            .diagnostics
            .iter()
            .find(|diagnostic| diagnostic.message.contains("NFC"))
            .expect("NFC diagnostic");
        assert_eq!(diagnostic.fixes[0].replacement, "é");
        assert_eq!(diagnostic.fixes[0].repair_tier, RepairTier::T1);
        let composed = lex(FileId(0), "é变量");
        assert!(
            composed.diagnostics.is_empty(),
            "{:?}",
            composed.diagnostics.as_slice()
        );
    }
}
