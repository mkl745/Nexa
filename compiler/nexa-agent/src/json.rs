//! Strict RFC 8259 JSON parser and canonical sorted-key serializer for the
//! Nexa Agent API (`AGENT_API.md` §2.2, Threat T6).
//!
//! Security and determinism properties enforced here:
//! - Strict UTF-8 validation and explicit rejection of UTF-8 BOM (`U+FEFF`).
//! - Exact 64-bit integer representation (`Int(i64)` / `UInt(u64)`) so byte
//!   offsets, spans, counters, and JSON-RPC ids never suffer IEEE-754 precision
//!   loss.
//! - Strict rejection of duplicate object keys (top-level and nested).
//! - Strict nesting depth limit (`MAX_JSON_DEPTH = 64`).
//! - Strict rejection of unescaped control characters (`U+0000..=U+001F`),
//!   malformed escapes, lone UTF-16 surrogates, trailing commas, trailing data,
//!   `NaN`/`Infinity`, and leading-zero numbers.
//! - Deterministic lexicographically sorted object keys (`BTreeMap`) on output.

use std::collections::BTreeMap;
use std::fmt;

/// Maximum JSON nesting depth permitted in a single request or response.
pub const MAX_JSON_DEPTH: usize = 64;

/// Maximum size (in bytes) of a single NDJSON JSON-RPC request line (`1 MiB`).
pub const MAX_REQUEST_LINE_BYTES: usize = 1024 * 1024;

/// JSON value with exact integer preservation and lexicographically sorted
/// object keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    /// JSON `null`.
    Null,
    /// JSON boolean.
    Bool(bool),
    /// Signed 64-bit integer (preserved without float conversion).
    Int(i64),
    /// Unsigned 64-bit integer (for values in `i64::MAX + 1 ..= u64::MAX`).
    UInt(u64),
    /// IEEE-754 finite floating-point number.
    Float(f64),
    /// UTF-8 string.
    Str(String),
    /// Ordered array.
    Array(Vec<Json>),
    /// Lexicographically sorted key-value object.
    Object(BTreeMap<String, Json>),
}

impl Json {
    /// Constructs a JSON object from `(key, value)` pairs in any order; keys are
    /// stored in deterministic lexicographical order.
    #[must_use]
    pub fn object<I, K>(entries: I) -> Self
    where
        I: IntoIterator<Item = (K, Json)>,
        K: Into<String>,
    {
        let mut map = BTreeMap::new();
        for (k, v) in entries {
            map.insert(k.into(), v);
        }
        Self::Object(map)
    }

    /// Shorthand constructor for a JSON string.
    #[must_use]
    pub fn str(s: impl Into<String>) -> Self {
        Self::Str(s.into())
    }

    /// Shorthand constructor for a signed integer.
    #[must_use]
    pub const fn int(v: i64) -> Self {
        Self::Int(v)
    }

    /// Shorthand constructor for an unsigned integer.
    #[must_use]
    pub const fn uint(v: u64) -> Self {
        Self::UInt(v)
    }

    /// Shorthand constructor for a boolean.
    #[must_use]
    pub const fn bool(v: bool) -> Self {
        Self::Bool(v)
    }

    /// Shorthand constructor for a string slice converted into `Json::Str`.
    #[must_use]
    pub fn from_opt_str(s: Option<&str>) -> Self {
        match s {
            Some(v) => Self::Str(v.to_string()),
            None => Self::Null,
        }
    }

    /// Returns `true` when this value is `null`.
    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Borrows as a string slice when `Json::Str`.
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Borrows as a bool when `Json::Bool`.
    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Extracts an exact unsigned integer when `Int(n >= 0)` or `UInt(n)`.
    #[must_use]
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Int(v) if *v >= 0 => Some(*v as u64),
            Self::UInt(v) => Some(*v),
            _ => None,
        }
    }

    /// Extracts an exact signed integer when in `i64` range.
    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(*v),
            Self::UInt(v) => i64::try_from(*v).ok(),
            _ => None,
        }
    }

    /// Borrows as an array slice when `Json::Array`.
    #[must_use]
    pub fn as_array(&self) -> Option<&[Json]> {
        match self {
            Self::Array(a) => Some(a.as_slice()),
            _ => None,
        }
    }

    /// Borrows as a sorted map when `Json::Object`.
    #[must_use]
    pub fn as_object(&self) -> Option<&BTreeMap<String, Json>> {
        match self {
            Self::Object(m) => Some(m),
            _ => None,
        }
    }

    /// Looks up a field when `Json::Object`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Json> {
        self.as_object().and_then(|m| m.get(key))
    }

    /// Parses strict RFC 8259 JSON from raw UTF-8 bytes.
    ///
    /// Rejects invalid UTF-8, UTF-8 BOM (`EF BB BF`), duplicate keys, nesting
    /// deeper than [`MAX_JSON_DEPTH`], unescaped control characters, lone
    /// surrogates, and trailing bytes.
    pub fn parse_bytes(bytes: &[u8]) -> Result<Self, JsonError> {
        if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
            return Err(JsonError::Utf8Bom);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| JsonError::InvalidUtf8)?;
        Self::parse_str(text)
    }

    /// Parses strict RFC 8259 JSON from a UTF-8 string slice.
    pub fn parse_str(text: &str) -> Result<Self, JsonError> {
        if text.starts_with('\u{FEFF}') {
            return Err(JsonError::Utf8Bom);
        }
        let mut parser = Parser::new(text);
        parser.skip_ws();
        if parser.is_eof() {
            return Err(JsonError::EmptyInput);
        }
        let value = parser.parse_value(0)?;
        parser.skip_ws();
        if !parser.is_eof() {
            return Err(JsonError::TrailingData(parser.pos));
        }
        Ok(value)
    }

    /// Serializes this value to canonical single-line RFC 8259 JSON with keys
    /// lexicographically sorted in every object.
    #[must_use]
    pub fn to_canonical_string(&self) -> String {
        let mut out = String::new();
        self.write_canonical(&mut out);
        out
    }

    /// Appends the canonical JSON serialization into `out`.
    pub fn write_canonical(&self, out: &mut String) {
        match self {
            Self::Null => out.push_str("null"),
            Self::Bool(true) => out.push_str("true"),
            Self::Bool(false) => out.push_str("false"),
            Self::Int(v) => out.push_str(&v.to_string()),
            Self::UInt(v) => out.push_str(&v.to_string()),
            Self::Float(v) => {
                if v.is_finite() {
                    let s = format_json_float(*v);
                    out.push_str(&s);
                } else {
                    out.push_str("null");
                }
            }
            Self::Str(s) => write_escaped_json_string(s, out),
            Self::Array(items) => {
                out.push('[');
                for (idx, item) in items.iter().enumerate() {
                    if idx > 0 {
                        out.push(',');
                    }
                    item.write_canonical(out);
                }
                out.push(']');
            }
            Self::Object(map) => {
                out.push('{');
                for (idx, (k, v)) in map.iter().enumerate() {
                    if idx > 0 {
                        out.push(',');
                    }
                    write_escaped_json_string(k, out);
                    out.push(':');
                    v.write_canonical(out);
                }
                out.push('}');
            }
        }
    }
}

impl std::ops::Index<&str> for Json {
    type Output = Json;

    fn index(&self, key: &str) -> &Self::Output {
        static NULL: Json = Json::Null;
        self.get(key).unwrap_or(&NULL)
    }
}

impl std::ops::Index<usize> for Json {
    type Output = Json;

    fn index(&self, index: usize) -> &Self::Output {
        static NULL: Json = Json::Null;
        self.as_array().and_then(|a| a.get(index)).unwrap_or(&NULL)
    }
}

fn format_json_float(v: f64) -> String {
    if v == 0.0 {
        return "0.0".to_string();
    }
    format!("{v}")
}

/// Escapes a string as a quoted RFC 8259 JSON string literal.
pub fn write_escaped_json_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Error returned when strict RFC 8259 parsing fails.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JsonError {
    /// Input began with a UTF-8 byte order mark (`U+FEFF`).
    Utf8Bom,
    /// Input bytes were not valid UTF-8.
    InvalidUtf8,
    /// Input contained no JSON value.
    EmptyInput,
    /// Input exceeded the nesting depth cap ([`MAX_JSON_DEPTH`]).
    DepthExceeded(usize),
    /// Duplicate key inside a JSON object.
    DuplicateKey(String),
    /// Invalid escape sequence or lone surrogate inside a string literal.
    InvalidString(usize),
    /// Invalid number syntax.
    InvalidNumber(usize),
    /// Invalid literal or unexpected byte at offset.
    UnexpectedChar(usize, char),
    /// Unterminated string, array, or object.
    UnexpectedEof,
    /// Non-whitespace trailing content after the root JSON value.
    TrailingData(usize),
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Utf8Bom => write!(f, "UTF-8 BOM is forbidden in JSON input"),
            Self::InvalidUtf8 => write!(f, "invalid UTF-8 byte sequence"),
            Self::EmptyInput => write!(f, "empty JSON input"),
            Self::DepthExceeded(max) => write!(f, "JSON nesting depth exceeds maximum {max}"),
            Self::DuplicateKey(k) => write!(f, "duplicate JSON object key `{k}`"),
            Self::InvalidString(pos) => write!(f, "invalid JSON string at byte {pos}"),
            Self::InvalidNumber(pos) => write!(f, "invalid JSON number at byte {pos}"),
            Self::UnexpectedChar(pos, ch) => {
                write!(f, "unexpected character {ch:?} at byte {pos}")
            }
            Self::UnexpectedEof => write!(f, "unexpected end of JSON input"),
            Self::TrailingData(pos) => write!(f, "trailing JSON data at byte {pos}"),
        }
    }
}

impl std::error::Error for JsonError {}

struct Parser<'a> {
    src: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            bytes: src.as_bytes(),
            pos: 0,
        }
    }

    fn is_eof(&self) -> bool {
        self.pos >= self.bytes.len()
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(b) = self.peek() {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<Json, JsonError> {
        if depth > MAX_JSON_DEPTH {
            return Err(JsonError::DepthExceeded(MAX_JSON_DEPTH));
        }
        self.skip_ws();
        let Some(b) = self.peek() else {
            return Err(JsonError::UnexpectedEof);
        };
        match b {
            b'n' => self.parse_literal("null", Json::Null),
            b't' => self.parse_literal("true", Json::Bool(true)),
            b'f' => self.parse_literal("false", Json::Bool(false)),
            b'"' => self.parse_string().map(Json::Str),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => self.parse_number(),
            _ => {
                let ch = self.src[self.pos..].chars().next().unwrap_or('\0');
                Err(JsonError::UnexpectedChar(self.pos, ch))
            }
        }
    }

    fn parse_literal(&mut self, expected: &str, value: Json) -> Result<Json, JsonError> {
        if self.src[self.pos..].starts_with(expected) {
            self.pos += expected.len();
            Ok(value)
        } else {
            let ch = self.src[self.pos..].chars().next().unwrap_or('\0');
            Err(JsonError::UnexpectedChar(self.pos, ch))
        }
    }

    fn parse_array(&mut self, depth: usize) -> Result<Json, JsonError> {
        if depth > MAX_JSON_DEPTH {
            return Err(JsonError::DepthExceeded(MAX_JSON_DEPTH));
        }
        self.pos += 1; // '['
        self.skip_ws();
        let mut items = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Json::Array(items));
        }
        loop {
            let item = self.parse_value(depth)?;
            items.push(item);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Json::Array(items));
                }
                Some(_) => {
                    let ch = self.src[self.pos..].chars().next().unwrap_or('\0');
                    return Err(JsonError::UnexpectedChar(self.pos, ch));
                }
                None => return Err(JsonError::UnexpectedEof),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<Json, JsonError> {
        if depth > MAX_JSON_DEPTH {
            return Err(JsonError::DepthExceeded(MAX_JSON_DEPTH));
        }
        self.pos += 1; // '{'
        self.skip_ws();
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Json::Object(map));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                if self.is_eof() {
                    return Err(JsonError::UnexpectedEof);
                }
                let ch = self.src[self.pos..].chars().next().unwrap_or('\0');
                return Err(JsonError::UnexpectedChar(self.pos, ch));
            }
            let key = self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                if self.is_eof() {
                    return Err(JsonError::UnexpectedEof);
                }
                let ch = self.src[self.pos..].chars().next().unwrap_or('\0');
                return Err(JsonError::UnexpectedChar(self.pos, ch));
            }
            self.pos += 1; // ':'
            let val = self.parse_value(depth)?;
            if map.contains_key(&key) {
                return Err(JsonError::DuplicateKey(key));
            }
            map.insert(key, val);
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Json::Object(map));
                }
                Some(_) => {
                    let ch = self.src[self.pos..].chars().next().unwrap_or('\0');
                    return Err(JsonError::UnexpectedChar(self.pos, ch));
                }
                None => return Err(JsonError::UnexpectedEof),
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, JsonError> {
        let start = self.pos;
        self.pos += 1; // opening '"'
        let mut out = String::new();
        while let Some(b) = self.peek() {
            if b == b'"' {
                self.pos += 1;
                return Ok(out);
            }
            if b < 0x20 {
                return Err(JsonError::InvalidString(start));
            }
            if b == b'\\' {
                self.pos += 1;
                let Some(esc) = self.peek() else {
                    return Err(JsonError::UnexpectedEof);
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let code = self.parse_hex4(start)?;
                        if (0xD800..=0xDBFF).contains(&code) {
                            // High surrogate must be followed by \uXXXX low surrogate.
                            if self.bytes.get(self.pos..self.pos + 2) != Some(b"\\u") {
                                return Err(JsonError::InvalidString(start));
                            }
                            self.pos += 2;
                            let low = self.parse_hex4(start)?;
                            if !(0xDC00..=0xDFFF).contains(&low) {
                                return Err(JsonError::InvalidString(start));
                            }
                            let combined =
                                0x10000 + (((code as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                            let Some(ch) = char::from_u32(combined) else {
                                return Err(JsonError::InvalidString(start));
                            };
                            out.push(ch);
                        } else if (0xDC00..=0xDFFF).contains(&code) {
                            return Err(JsonError::InvalidString(start));
                        } else {
                            let Some(ch) = char::from_u32(code as u32) else {
                                return Err(JsonError::InvalidString(start));
                            };
                            out.push(ch);
                        }
                    }
                    _ => return Err(JsonError::InvalidString(start)),
                }
            } else {
                let ch = self.src[self.pos..]
                    .chars()
                    .next()
                    .ok_or(JsonError::UnexpectedEof)?;
                self.pos += ch.len_utf8();
                out.push(ch);
            }
        }
        Err(JsonError::UnexpectedEof)
    }

    fn parse_hex4(&mut self, str_start: usize) -> Result<u16, JsonError> {
        let Some(slice) = self.bytes.get(self.pos..self.pos + 4) else {
            return Err(JsonError::InvalidString(str_start));
        };
        let mut val: u16 = 0;
        for &b in slice {
            let digit = match b {
                b'0'..=b'9' => (b - b'0') as u16,
                b'a'..=b'f' => (b - b'a' + 10) as u16,
                b'A'..=b'F' => (b - b'A' + 10) as u16,
                _ => return Err(JsonError::InvalidString(str_start)),
            };
            val = (val << 4) | digit;
        }
        self.pos += 4;
        Ok(val)
    }

    fn parse_number(&mut self) -> Result<Json, JsonError> {
        let start = self.pos;
        let is_neg = if self.peek() == Some(b'-') {
            self.pos += 1;
            true
        } else {
            false
        };
        // Integer part: '0' or [1-9][0-9]*
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(JsonError::InvalidNumber(start));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(JsonError::InvalidNumber(start)),
        }
        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError::InvalidNumber(start));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError::InvalidNumber(start));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        let raw = &self.src[start..self.pos];
        if is_float {
            let f = raw
                .parse::<f64>()
                .map_err(|_| JsonError::InvalidNumber(start))?;
            if !f.is_finite() {
                return Err(JsonError::InvalidNumber(start));
            }
            Ok(Json::Float(f))
        } else if is_neg {
            let n = raw
                .parse::<i64>()
                .map_err(|_| JsonError::InvalidNumber(start))?;
            Ok(Json::Int(n))
        } else if let Ok(n) = raw.parse::<i64>() {
            Ok(Json::Int(n))
        } else if let Ok(u) = raw.parse::<u64>() {
            Ok(Json::UInt(u))
        } else {
            Err(JsonError::InvalidNumber(start))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_exact_integers_and_sorts_object_keys() {
        let parsed = Json::parse_str(
            r#"{"z":1,"a":9007199254740993,"u":18446744073709551615,"m":-42,"b":true,"n":null}"#,
        )
        .expect("valid json");
        assert_eq!(parsed.get("a"), Some(&Json::Int(9_007_199_254_740_993)));
        assert_eq!(parsed.get("u"), Some(&Json::UInt(u64::MAX)));
        assert_eq!(parsed.get("m"), Some(&Json::Int(-42)));
        assert_eq!(
            parsed.to_canonical_string(),
            r#"{"a":9007199254740993,"b":true,"m":-42,"n":null,"u":18446744073709551615,"z":1}"#
        );
    }

    #[test]
    fn rejects_utf8_bom_invalid_utf8_duplicate_keys_and_excess_depth() {
        assert_eq!(
            Json::parse_bytes(b"\xEF\xBB\xBF{}"),
            Err(JsonError::Utf8Bom)
        );
        assert_eq!(Json::parse_str("\u{FEFF}{}"), Err(JsonError::Utf8Bom));
        assert_eq!(
            Json::parse_bytes(&[b'"', 0xFF, b'"']),
            Err(JsonError::InvalidUtf8)
        );
        assert_eq!(
            Json::parse_str(r#"{"a":1,"a":2}"#),
            Err(JsonError::DuplicateKey("a".to_string()))
        );
        let too_deep = format!("{}{}", "[".repeat(66), "]".repeat(66));
        assert!(matches!(
            Json::parse_str(&too_deep),
            Err(JsonError::DepthExceeded(64))
        ));
        // Exactly depth 64 is allowed.
        let ok_deep = format!("{}{}", "[".repeat(64), "]".repeat(64));
        assert!(Json::parse_str(&ok_deep).is_ok());
    }

    #[test]
    fn rejects_bad_numbers_trailing_data_and_lone_surrogates() {
        assert!(matches!(
            Json::parse_str(r#"{"a":01}"#),
            Err(JsonError::InvalidNumber(_))
        ));
        assert!(matches!(
            Json::parse_str("{} {}"),
            Err(JsonError::TrailingData(_))
        ));
        assert!(matches!(
            Json::parse_str(r#""\uD800""#),
            Err(JsonError::InvalidString(_))
        ));
        // Valid surrogate pair (emoji).
        let ok = Json::parse_str(r#""\uD83D\uDE80""#).expect("valid surrogate pair");
        assert_eq!(ok, Json::Str("🚀".to_string()));
    }
}
