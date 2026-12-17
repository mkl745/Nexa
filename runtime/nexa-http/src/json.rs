//! JSON: a self-contained value type, parser and serializer.
//!
//! No `serde`, no reflection, no derive macro. Typed (de)serialization is done
//! through the [`ToJson`]/[`FromJson`] traits, implemented by hand for the
//! application's request/response models — which is exactly what the
//! architecture's "compile-time typed codecs" requirement asks for, minus the
//! code generator (a documented gap: `derive(JsonCodec)` does not exist).
//!
//! Parser guarantees:
//! * strict RFC 8259 grammar (no trailing commas, no comments, no NaN/Infinity),
//! * bounded nesting depth ([`MAX_DEPTH`]) to stop stack-exhaustion attacks,
//! * bounded input size (the caller enforces the HTTP body cap),
//! * no allocation proportional to input beyond the parsed value,
//! * valid UTF-8 with `\uXXXX` escapes including surrogate pairs.

use std::collections::BTreeMap;
use std::fmt;

/// Maximum nesting depth accepted by the parser.
pub const MAX_DEPTH: usize = 64;

/// A JSON value.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// `null`
    Null,
    /// `true` / `false`
    Bool(bool),
    /// Any number (stored as `f64`; see [`Value::as_i64`] for integral access).
    Number(f64),
    /// UTF-8 string.
    String(String),
    /// Array.
    Array(Vec<Value>),
    /// Object with sorted keys (deterministic serialization).
    Object(BTreeMap<String, Value>),
}

/// JSON failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    /// Byte offset in the input where parsing failed.
    pub offset: usize,
    /// What went wrong.
    pub message: String,
}

impl JsonError {
    fn new(offset: usize, message: impl Into<String>) -> Self {
        JsonError {
            offset,
            message: message.into(),
        }
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid JSON at byte {}: {}", self.offset, self.message)
    }
}

impl std::error::Error for JsonError {}

impl Value {
    /// Builds an object from pairs.
    pub fn object(pairs: impl IntoIterator<Item = (impl Into<String>, Value)>) -> Value {
        Value::Object(pairs.into_iter().map(|(k, v)| (k.into(), v)).collect())
    }

    /// Type name for error messages.
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Number(_) => "number",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        }
    }

    /// True for `null`.
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Borrows a string value.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    /// Integral value when the number has no fractional part and fits `i64`.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Number(number) => {
                if number.is_finite()
                    && number.fract() == 0.0
                    && *number >= i64::MIN as f64
                    && *number <= i64::MAX as f64
                {
                    Some(*number as i64)
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    /// Numeric value.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Number(number) => Some(*number),
            _ => None,
        }
    }

    /// Boolean value.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Array slice.
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Object map.
    pub fn as_object(&self) -> Option<&BTreeMap<String, Value>> {
        match self {
            Value::Object(map) => Some(map),
            _ => None,
        }
    }

    /// Object field lookup.
    /// Builds a JSON array.
    pub fn array(items: Vec<Value>) -> Value {
        Value::Array(items)
    }

    /// Builds a JSON object from borrowed pairs.
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.as_object().and_then(|map| map.get(key))
    }

    /// Serializes to compact JSON text.
    pub fn to_json_string(&self) -> String {
        let mut out = String::new();
        write_value(&mut out, self);
        out
    }

    /// Parses JSON text.
    pub fn parse(text: &str) -> Result<Value, JsonError> {
        let mut parser = Parser {
            bytes: text.as_bytes(),
            position: 0,
            depth: 0,
        };
        parser.skip_whitespace();
        let value = parser.parse_value()?;
        parser.skip_whitespace();
        if parser.position != parser.bytes.len() {
            return Err(JsonError::new(
                parser.position,
                "trailing data after the JSON value",
            ));
        }
        Ok(value)
    }
}

impl From<&str> for Value {
    fn from(text: &str) -> Self {
        Value::String(text.to_string())
    }
}

impl From<String> for Value {
    fn from(text: String) -> Self {
        Value::String(text)
    }
}

impl From<bool> for Value {
    fn from(value: bool) -> Self {
        Value::Bool(value)
    }
}

impl From<i64> for Value {
    fn from(value: i64) -> Self {
        Value::Number(value as f64)
    }
}

impl From<f64> for Value {
    fn from(value: f64) -> Self {
        Value::Number(value)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_json_string())
    }
}

/// Types that can be written as JSON.
pub trait ToJson {
    /// Converts to a [`Value`].
    fn to_json(&self) -> Value;
}

/// Types that can be read from JSON.
pub trait FromJson: Sized {
    /// Converts from a [`Value`], reporting a field-oriented error message.
    fn from_json(value: &Value) -> Result<Self, String>;
}

impl ToJson for Value {
    fn to_json(&self) -> Value {
        self.clone()
    }
}

impl ToJson for str {
    fn to_json(&self) -> Value {
        Value::String(self.to_string())
    }
}

impl ToJson for String {
    fn to_json(&self) -> Value {
        Value::String(self.clone())
    }
}

impl ToJson for bool {
    fn to_json(&self) -> Value {
        Value::Bool(*self)
    }
}

impl ToJson for i64 {
    fn to_json(&self) -> Value {
        Value::Number(*self as f64)
    }
}

impl ToJson for i32 {
    fn to_json(&self) -> Value {
        Value::Number(*self as f64)
    }
}

impl ToJson for usize {
    fn to_json(&self) -> Value {
        Value::Number(*self as f64)
    }
}

impl<T: ToJson> ToJson for Vec<T> {
    fn to_json(&self) -> Value {
        Value::Array(self.iter().map(|item| item.to_json()).collect())
    }
}

impl<T: ToJson> ToJson for Option<T> {
    fn to_json(&self) -> Value {
        match self {
            Some(value) => value.to_json(),
            None => Value::Null,
        }
    }
}

impl FromJson for Value {
    fn from_json(value: &Value) -> Result<Self, String> {
        Ok(value.clone())
    }
}

impl FromJson for String {
    fn from_json(value: &Value) -> Result<Self, String> {
        value
            .as_str()
            .map(|text| text.to_string())
            .ok_or_else(|| format!("expected a string, found {}", value.type_name()))
    }
}

impl FromJson for bool {
    fn from_json(value: &Value) -> Result<Self, String> {
        value
            .as_bool()
            .ok_or_else(|| format!("expected a bool, found {}", value.type_name()))
    }
}

impl FromJson for i64 {
    fn from_json(value: &Value) -> Result<Self, String> {
        value
            .as_i64()
            .ok_or_else(|| format!("expected an integer, found {}", value.type_name()))
    }
}

fn write_value(out: &mut String, value: &Value) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => {
            if !number.is_finite() {
                // JSON has no NaN/Infinity: emit null rather than invalid text.
                out.push_str("null");
            } else if number.fract() == 0.0 && number.abs() < 9.007_199_254_740_992e15 {
                out.push_str(&format!("{}", *number as i64));
            } else {
                out.push_str(&format!("{number}"));
            }
        }
        Value::String(text) => write_string(out, text),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(out, item);
            }
            out.push(']');
        }
        Value::Object(map) => {
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_string(out, key);
                out.push(':');
                write_value(out, item);
            }
            out.push('}');
        }
    }
}

fn write_string(out: &mut String, text: &str) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
    depth: usize,
}

impl Parser<'_> {
    fn skip_whitespace(&mut self) {
        while let Some(byte) = self.bytes.get(self.position) {
            match byte {
                b' ' | b'\t' | b'\n' | b'\r' => self.position += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.position).copied()
    }

    fn expect(&mut self, byte: u8) -> Result<(), JsonError> {
        if self.peek() == Some(byte) {
            self.position += 1;
            Ok(())
        } else {
            Err(JsonError::new(
                self.position,
                format!("expected `{}`, found {}", byte as char, self.describe()),
            ))
        }
    }

    fn describe(&self) -> String {
        match self.peek() {
            Some(byte) => format!("`{}`", byte as char),
            None => "end of input".to_string(),
        }
    }

    fn parse_value(&mut self) -> Result<Value, JsonError> {
        match self.peek() {
            Some(b'n') => self.parse_literal("null", Value::Null),
            Some(b't') => self.parse_literal("true", Value::Bool(true)),
            Some(b'f') => self.parse_literal("false", Value::Bool(false)),
            Some(b'"') => Ok(Value::String(self.parse_string()?)),
            Some(b'[') => self.parse_array(),
            Some(b'{') => self.parse_object(),
            Some(byte) if byte == b'-' || byte.is_ascii_digit() => self.parse_number(),
            Some(_) => Err(JsonError::new(
                self.position,
                format!("unexpected {}", self.describe()),
            )),
            None => Err(JsonError::new(self.position, "unexpected end of input")),
        }
    }

    fn parse_literal(&mut self, text: &str, value: Value) -> Result<Value, JsonError> {
        if self.bytes[self.position..].starts_with(text.as_bytes()) {
            self.position += text.len();
            Ok(value)
        } else {
            Err(JsonError::new(self.position, format!("expected `{text}`")))
        }
    }

    fn parse_array(&mut self) -> Result<Value, JsonError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(JsonError::new(
                self.position,
                format!("nesting deeper than {MAX_DEPTH}"),
            ));
        }
        self.expect(b'[')?;
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.position += 1;
            self.depth -= 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.skip_whitespace();
            items.push(self.parse_value()?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.position += 1;
                }
                Some(b']') => {
                    self.position += 1;
                    self.depth -= 1;
                    return Ok(Value::Array(items));
                }
                _ => {
                    return Err(JsonError::new(
                        self.position,
                        format!("expected `,` or `]`, found {}", self.describe()),
                    ));
                }
            }
        }
    }

    fn parse_object(&mut self) -> Result<Value, JsonError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(JsonError::new(
                self.position,
                format!("nesting deeper than {MAX_DEPTH}"),
            ));
        }
        self.expect(b'{')?;
        let mut map = BTreeMap::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.position += 1;
            self.depth -= 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(JsonError::new(
                    self.position,
                    "expected a string object key",
                ));
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            self.expect(b':')?;
            self.skip_whitespace();
            let value = self.parse_value()?;
            if map.insert(key.clone(), value).is_some() {
                // RFC 8259 allows duplicates; we reject them so a request
                // cannot mean two different things to two parsers.
                return Err(JsonError::new(
                    self.position,
                    format!("duplicate key `{key}`"),
                ));
            }
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.position += 1;
                }
                Some(b'}') => {
                    self.position += 1;
                    self.depth -= 1;
                    return Ok(Value::Object(map));
                }
                _ => {
                    return Err(JsonError::new(
                        self.position,
                        format!("expected `,` or `}}`, found {}", self.describe()),
                    ));
                }
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, JsonError> {
        self.expect(b'"')?;
        let mut out = String::new();
        loop {
            let byte = match self.peek() {
                Some(byte) => byte,
                None => return Err(JsonError::new(self.position, "unterminated string")),
            };
            match byte {
                b'"' => {
                    self.position += 1;
                    return Ok(out);
                }
                b'\\' => {
                    self.position += 1;
                    let escape = self
                        .peek()
                        .ok_or_else(|| JsonError::new(self.position, "truncated escape"))?;
                    self.position += 1;
                    match escape {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let first = self.parse_hex4()?;
                            let scalar = if (0xD800..0xDC00).contains(&first) {
                                // High surrogate: a low surrogate must follow.
                                if self.peek() == Some(b'\\') {
                                    self.position += 1;
                                    if self.peek() == Some(b'u') {
                                        self.position += 1;
                                        let second = self.parse_hex4()?;
                                        if (0xDC00..0xE000).contains(&second) {
                                            0x10000 + ((first - 0xD800) << 10) + (second - 0xDC00)
                                        } else {
                                            return Err(JsonError::new(
                                                self.position,
                                                "high surrogate not followed by a low surrogate",
                                            ));
                                        }
                                    } else {
                                        return Err(JsonError::new(
                                            self.position,
                                            "high surrogate not followed by \\u",
                                        ));
                                    }
                                } else {
                                    return Err(JsonError::new(
                                        self.position,
                                        "lone high surrogate",
                                    ));
                                }
                            } else if (0xDC00..0xE000).contains(&first) {
                                return Err(JsonError::new(self.position, "lone low surrogate"));
                            } else {
                                first
                            };
                            let ch = char::from_u32(scalar).ok_or_else(|| {
                                JsonError::new(self.position, "invalid unicode scalar")
                            })?;
                            out.push(ch);
                        }
                        other => {
                            return Err(JsonError::new(
                                self.position,
                                format!("invalid escape `\\{}`", other as char),
                            ));
                        }
                    }
                }
                byte if byte < 0x20 => {
                    return Err(JsonError::new(
                        self.position,
                        "unescaped control character in string",
                    ));
                }
                _ => {
                    // Copy the whole UTF-8 sequence.
                    let start = self.position;
                    let len = utf8_len(byte);
                    if start + len > self.bytes.len() {
                        return Err(JsonError::new(start, "truncated UTF-8 sequence"));
                    }
                    let slice = &self.bytes[start..start + len];
                    let text = std::str::from_utf8(slice)
                        .map_err(|_| JsonError::new(start, "invalid UTF-8"))?;
                    out.push_str(text);
                    self.position += len;
                }
            }
        }
    }

    fn parse_hex4(&mut self) -> Result<u32, JsonError> {
        if self.position + 4 > self.bytes.len() {
            return Err(JsonError::new(self.position, "truncated \\u escape"));
        }
        let mut value = 0u32;
        for _ in 0..4 {
            let byte = self.bytes[self.position];
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => {
                    return Err(JsonError::new(
                        self.position,
                        "invalid hex digit in \\u escape",
                    ));
                }
            };
            value = value * 16 + digit as u32;
            self.position += 1;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<Value, JsonError> {
        let start = self.position;
        if self.peek() == Some(b'-') {
            self.position += 1;
        }
        // Integer part: `0` or [1-9][0-9]*
        match self.peek() {
            Some(b'0') => {
                self.position += 1;
            }
            Some(byte) if byte.is_ascii_digit() => {
                while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                    self.position += 1;
                }
            }
            _ => return Err(JsonError::new(start, "invalid number")),
        }
        // Fraction
        if self.peek() == Some(b'.') {
            self.position += 1;
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(JsonError::new(start, "fraction without digits"));
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.position += 1;
            }
        }
        // Exponent
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.position += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.position += 1;
            }
            if !self.peek().is_some_and(|b| b.is_ascii_digit()) {
                return Err(JsonError::new(start, "exponent without digits"));
            }
            while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                self.position += 1;
            }
        }
        let text = std::str::from_utf8(&self.bytes[start..self.position])
            .map_err(|_| JsonError::new(start, "invalid number encoding"))?;
        let number: f64 = text
            .parse()
            .map_err(|_| JsonError::new(start, format!("number out of range: {text}")))?;
        if !number.is_finite() {
            return Err(JsonError::new(start, "number is not finite"));
        }
        Ok(Value::Number(number))
    }
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_serializes_a_document() {
        let text = r#"{"name":"nexa","count":3,"ok":true,"tags":["a","b"],"nested":{"x":null}}"#;
        let value = Value::parse(text).expect("parse");
        assert_eq!(value.get("count").and_then(Value::as_i64), Some(3));
        assert_eq!(value.get("ok").and_then(Value::as_bool), Some(true));
        assert_eq!(
            value.get("tags").and_then(Value::as_array).map(|a| a.len()),
            Some(2)
        );
        assert!(value.get("nested").unwrap().get("x").unwrap().is_null());
        let compact = value.to_json_string();
        assert_eq!(Value::parse(&compact).unwrap(), value);
    }

    #[test]
    fn rejects_trailing_data_and_bad_grammar() {
        assert!(Value::parse("{} {}").is_err());
        assert!(Value::parse("{\"a\":1,}").is_err());
        assert!(Value::parse("[1,,2]").is_err());
        assert!(Value::parse("01").is_err());
        assert!(Value::parse("NaN").is_err());
        assert!(Value::parse("\"unterminated").is_err());
        assert!(Value::parse("{'single':1}").is_err());
    }

    #[test]
    fn rejects_duplicate_object_keys() {
        let err = Value::parse(r#"{"a":1,"a":2}"#).unwrap_err();
        assert!(err.message.contains("duplicate"), "{err}");
    }

    #[test]
    fn nesting_depth_is_bounded() {
        let deep = format!("{}{}", "[".repeat(MAX_DEPTH + 1), "]".repeat(MAX_DEPTH + 1));
        let err = Value::parse(&deep).unwrap_err();
        assert!(err.message.contains("nesting"), "{err}");
        let ok = format!("{}{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert!(Value::parse(&ok).is_ok());
    }

    #[test]
    fn string_escapes_round_trip() {
        let value = Value::String(
            "quote:\" backslash:\\ newline:\n tab:\t emoji:\u{1f600} nul:\u{0}".into(),
        );
        let text = value.to_json_string();
        assert!(text.contains("\\n"));
        assert!(!text.contains('\n'));
        assert_eq!(Value::parse(&text).unwrap(), value);
    }

    #[test]
    fn surrogate_pairs_are_decoded() {
        let value = Value::parse(r#""\ud83d\ude00""#).unwrap();
        assert_eq!(value.as_str(), Some("\u{1f600}"));
    }

    #[test]
    fn lone_surrogates_are_rejected() {
        assert!(Value::parse(r#""\ud83d""#).is_err());
        assert!(Value::parse(r#""\ude00""#).is_err());
        assert!(Value::parse(r#""\ud83dabc""#).is_err());
    }

    #[test]
    fn numbers_keep_integral_form() {
        let value = Value::parse("42").unwrap();
        assert_eq!(value.to_json_string(), "42");
        let float = Value::parse("1.5").unwrap();
        assert_eq!(float.to_json_string(), "1.5");
        let exponent = Value::parse("1e3").unwrap();
        assert_eq!(exponent.as_i64(), Some(1000));
        assert_eq!(exponent.to_json_string(), "1000");
    }

    #[test]
    fn non_finite_values_serialize_as_null() {
        assert_eq!(Value::Number(f64::NAN).to_json_string(), "null");
        assert_eq!(Value::Number(f64::INFINITY).to_json_string(), "null");
    }

    #[test]
    fn object_keys_are_sorted_for_determinism() {
        let value = Value::object([("b", Value::Bool(true)), ("a", Value::Bool(false))]);
        assert_eq!(value.to_json_string(), r#"{"a":false,"b":true}"#);
    }

    #[test]
    fn typed_conversions_report_field_errors() {
        assert_eq!(
            String::from_json(&Value::Bool(true)).unwrap_err(),
            "expected a string, found bool"
        );
        assert_eq!(
            i64::from_json(&Value::String("x".into())).unwrap_err(),
            "expected an integer, found string"
        );
        assert_eq!(
            i64::from_json(&Value::Number(1.5)).unwrap_err(),
            "expected an integer, found number"
        );
    }
}
