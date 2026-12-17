//! Minimal TOML subset parser with byte spans and zero external dependencies.
//!
//! Supported syntax (sufficient for `nexa.toml`, `nexa.lock`, and config):
//!
//! * comments (`# ...`), blank lines;
//! * `[table]` headers and `[[array-of-tables]]` headers with dotted paths;
//! * bare and quoted keys, dotted keys (`a.b = 1`);
//! * basic strings (`"..."` with `\n \r \t \0 \" \\ \uXXXX \UXXXXXXXX`),
//!   literal strings (`'...'`);
//! * integers (decimal with `_` separators, optional sign), booleans;
//! * arrays `[ ... ]` (multi-line, trailing comma allowed);
//! * inline tables `{ k = v, ... }`.
//!
//! Unsupported constructs (floats, dates, multi-line strings, arrays with
//! mixed semantics) produce a structured [`TomlError`] with byte offsets
//! instead of being silently misparsed.

use std::collections::BTreeMap;
use std::fmt;

/// Byte range of a parsed token/value within the source text.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ByteSpan {
    /// Inclusive start byte offset.
    pub start: u32,
    /// Exclusive end byte offset.
    pub end: u32,
}

impl ByteSpan {
    /// Creates a byte range.
    #[must_use]
    pub const fn new(start: u32, end: u32) -> Self {
        Self { start, end }
    }
}

/// Parsed TOML value carrying its source span.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    /// Value payload.
    pub kind: ValueKind,
    /// Source byte range of the value (for tables: the header or braces).
    pub span: ByteSpan,
}

/// Kinds of TOML values retained by the parser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ValueKind {
    /// String value (escapes resolved).
    String(String),
    /// Integer value.
    Integer(i64),
    /// Boolean value.
    Bool(bool),
    /// Array of values.
    Array(Vec<Value>),
    /// Table (mapping preserving sorted key order).
    Table(Table),
}

/// A TOML table: sorted entries plus the span of its header/definition.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Table {
    /// Entries in sorted key order.
    pub entries: BTreeMap<String, Value>,
    /// Source span of the table definition.
    pub span: ByteSpan,
}

impl Table {
    /// Looks up an entry.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.get(key)
    }

    /// Iterates entries in key order.
    pub fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.entries.iter()
    }
}

/// A syntax or schema error produced while parsing TOML.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TomlError {
    /// Human-readable message.
    pub message: String,
    /// Byte range of the offending construct.
    pub span: ByteSpan,
}

impl fmt::Display for TomlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (bytes {}..{})",
            self.message, self.span.start, self.span.end
        )
    }
}

/// Parses a TOML document into its root [`Table`].
///
/// # Errors
/// Returns the first syntax error with its byte span.
pub fn parse(source: &str) -> Result<Table, TomlError> {
    let mut parser = Parser {
        source,
        bytes: source.as_bytes(),
        pos: 0,
    };
    parser.parse_document()
}

struct Parser<'a> {
    source: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn parse_document(&mut self) -> Result<Table, TomlError> {
        let mut root = Table {
            entries: BTreeMap::new(),
            span: ByteSpan::new(0, self.bytes.len() as u32),
        };
        let mut current_path: Vec<String> = Vec::new();
        let mut current_array_target: Option<Vec<String>> = None;
        loop {
            self.skip_trivia();
            let Some(byte) = self.peek() else { break };
            if byte == b'[' {
                let start = self.pos as u32;
                let is_array = self.peek_at(1) == Some(b'[');
                self.pos += if is_array { 2 } else { 1 };
                let path = self.parse_dotted_key()?;
                self.skip_inline_ws();
                if is_array {
                    self.expect_bytes(b"]]")?;
                } else {
                    self.expect_bytes(b"]")?;
                }
                let header_end = self.pos as u32;
                self.expect_line_end()?;
                if is_array {
                    let (parent_path, last) = path.split_at(path.len() - 1);
                    let parent = ensure_table_path(&mut root, parent_path, start)?;
                    let key = last[0].clone();
                    let slot = parent.entries.entry(key.clone()).or_insert_with(|| Value {
                        kind: ValueKind::Array(Vec::new()),
                        span: ByteSpan::new(start, header_end),
                    });
                    match &mut slot.kind {
                        ValueKind::Array(items) => {
                            items.push(Value {
                                kind: ValueKind::Table(Table {
                                    entries: BTreeMap::new(),
                                    span: ByteSpan::new(start, header_end),
                                }),
                                span: ByteSpan::new(start, header_end),
                            });
                        }
                        _ => {
                            return Err(TomlError {
                                message: format!(
                                    "`{key}` was already defined as a non-array value"
                                ),
                                span: ByteSpan::new(start, header_end),
                            });
                        }
                    }
                    current_array_target = Some(path.clone());
                    current_path = path;
                } else {
                    ensure_table_path(&mut root, &path, start)?;
                    current_array_target = None;
                    current_path = path;
                }
                continue;
            }
            // key = value
            let key_start = self.pos as u32;
            let path = self.parse_dotted_key()?;
            self.skip_inline_ws();
            if self.peek() != Some(b'=') {
                return Err(TomlError {
                    message: "expected `=` after key".to_string(),
                    span: ByteSpan::new(key_start, self.pos as u32),
                });
            }
            self.pos += 1;
            self.skip_inline_ws();
            let value = self.parse_value()?;
            self.expect_line_end()?;
            let (table_path, last) = path.split_at(path.len() - 1);
            let section =
                self.current_table_mut(&mut root, &current_path, &current_array_target, key_start)?;
            let target = if table_path.is_empty() {
                section
            } else {
                ensure_table_path(section, table_path, key_start)?
            };
            let key = last[0].clone();
            insert_value(target, key, value, key_start)?;
        }
        Ok(root)
    }

    /// Resolves the table that receives `key = value` assignments inside the
    /// current `[table]` header (including array-of-tables elements).
    fn current_table_mut<'t>(
        &self,
        root: &'t mut Table,
        path: &[String],
        array_target: &Option<Vec<String>>,
        origin: u32,
    ) -> Result<&'t mut Table, TomlError> {
        let mut cursor = root;
        if path.is_empty() {
            return Ok(cursor);
        }
        let is_current_array = array_target.as_deref() == Some(path);
        for (index, segment) in path.iter().enumerate() {
            let at_final = index + 1 == path.len();
            if is_current_array && at_final {
                let value = cursor.entries.get_mut(segment).ok_or_else(|| TomlError {
                    message: format!("table `{}` was not defined", path.join(".")),
                    span: ByteSpan::new(origin, origin),
                })?;
                return match &mut value.kind {
                    ValueKind::Array(items) => match items.last_mut() {
                        Some(Value {
                            kind: ValueKind::Table(table),
                            ..
                        }) => Ok(table),
                        _ => Err(TomlError {
                            message: format!(
                                "array of tables `{}` has no current element",
                                path.join(".")
                            ),
                            span: ByteSpan::new(origin, origin),
                        }),
                    },
                    _ => Err(TomlError {
                        message: format!("`{}` is not an array of tables", path.join(".")),
                        span: ByteSpan::new(origin, origin),
                    }),
                };
            }
            let value = cursor.entries.get_mut(segment).ok_or_else(|| TomlError {
                message: format!("table `{}` was not defined", path.join(".")),
                span: ByteSpan::new(origin, origin),
            })?;
            cursor = match &mut value.kind {
                ValueKind::Table(table) => table,
                _ => {
                    return Err(TomlError {
                        message: format!("`{segment}` is not a table"),
                        span: ByteSpan::new(origin, origin),
                    });
                }
            };
        }
        Ok(cursor)
    }

    fn parse_dotted_key(&mut self) -> Result<Vec<String>, TomlError> {
        let mut segments = Vec::new();
        loop {
            self.skip_inline_ws();
            let start = self.pos as u32;
            let segment = if self.peek() == Some(b'"') || self.peek() == Some(b'\'') {
                self.parse_string()?
            } else {
                let begin = self.pos;
                while let Some(b) = self.peek() {
                    if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
                        self.pos += 1;
                    } else {
                        break;
                    }
                }
                if self.pos == begin {
                    return Err(TomlError {
                        message: "expected a key".to_string(),
                        span: ByteSpan::new(start, self.pos as u32),
                    });
                }
                self.source[begin..self.pos].to_string()
            };
            segments.push(segment);
            self.skip_inline_ws();
            if self.peek() == Some(b'.') {
                self.pos += 1;
                continue;
            }
            break;
        }
        Ok(segments)
    }

    fn parse_value(&mut self) -> Result<Value, TomlError> {
        let start = self.pos as u32;
        let Some(byte) = self.peek() else {
            return Err(TomlError {
                message: "expected a value".to_string(),
                span: ByteSpan::new(start, start),
            });
        };
        match byte {
            b'"' | b'\'' => {
                let text = self.parse_string()?;
                Ok(Value {
                    kind: ValueKind::String(text),
                    span: ByteSpan::new(start, self.pos as u32),
                })
            }
            b'[' => self.parse_array(),
            b'{' => self.parse_inline_table(),
            b't' | b'f' => {
                let word = self.bare_word();
                match word {
                    "true" => Ok(Value {
                        kind: ValueKind::Bool(true),
                        span: ByteSpan::new(start, self.pos as u32),
                    }),
                    "false" => Ok(Value {
                        kind: ValueKind::Bool(false),
                        span: ByteSpan::new(start, self.pos as u32),
                    }),
                    other => Err(TomlError {
                        message: format!("unsupported value `{other}`"),
                        span: ByteSpan::new(start, self.pos as u32),
                    }),
                }
            }
            b'+' | b'-' | b'0'..=b'9' => {
                let word = self.numeric_word();
                let cleaned: String = word.chars().filter(|c| *c != '_').collect();
                match cleaned.parse::<i64>() {
                    Ok(int) => Ok(Value {
                        kind: ValueKind::Integer(int),
                        span: ByteSpan::new(start, self.pos as u32),
                    }),
                    Err(_) => Err(TomlError {
                        message: format!("invalid integer `{word}`"),
                        span: ByteSpan::new(start, self.pos as u32),
                    }),
                }
            }
            _ => Err(TomlError {
                message: "expected a value (string, integer, boolean, array, or inline table)"
                    .to_string(),
                span: ByteSpan::new(start, start + 1),
            }),
        }
    }

    fn parse_array(&mut self) -> Result<Value, TomlError> {
        let start = self.pos as u32;
        self.pos += 1; // [
        let mut items = Vec::new();
        loop {
            self.skip_trivia();
            if self.peek() == Some(b']') {
                self.pos += 1;
                return Ok(Value {
                    kind: ValueKind::Array(items),
                    span: ByteSpan::new(start, self.pos as u32),
                });
            }
            if self.peek().is_none() {
                return Err(TomlError {
                    message: "unterminated array".to_string(),
                    span: ByteSpan::new(start, self.pos as u32),
                });
            }
            let item = self.parse_value()?;
            items.push(item);
            self.skip_trivia();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value {
                        kind: ValueKind::Array(items),
                        span: ByteSpan::new(start, self.pos as u32),
                    });
                }
                None => {
                    return Err(TomlError {
                        message: "unterminated array".to_string(),
                        span: ByteSpan::new(start, self.pos as u32),
                    });
                }
                _ => {
                    return Err(TomlError {
                        message: "expected `,` or `]` in array".to_string(),
                        span: ByteSpan::new(self.pos as u32, self.pos as u32 + 1),
                    });
                }
            }
        }
    }

    fn parse_inline_table(&mut self) -> Result<Value, TomlError> {
        let start = self.pos as u32;
        self.pos += 1; // {
        let mut table = Table {
            entries: BTreeMap::new(),
            span: ByteSpan::new(start, start),
        };
        loop {
            self.skip_inline_ws();
            if self.peek() == Some(b'}') {
                self.pos += 1;
                table.span.end = self.pos as u32;
                return Ok(Value {
                    kind: ValueKind::Table(table),
                    span: ByteSpan::new(start, self.pos as u32),
                });
            }
            if self.peek().is_none() {
                return Err(TomlError {
                    message: "unterminated inline table".to_string(),
                    span: ByteSpan::new(start, self.pos as u32),
                });
            }
            let key_start = self.pos as u32;
            let path = self.parse_dotted_key()?;
            self.skip_inline_ws();
            if self.peek() != Some(b'=') {
                return Err(TomlError {
                    message: "expected `=` in inline table".to_string(),
                    span: ByteSpan::new(key_start, self.pos as u32),
                });
            }
            self.pos += 1;
            self.skip_inline_ws();
            let value = self.parse_value()?;
            let (parents, last) = path.split_at(path.len().saturating_sub(1));
            let mut target = &mut table;
            for segment in parents {
                let entry = target
                    .entries
                    .entry(segment.clone())
                    .or_insert_with(|| Value {
                        kind: ValueKind::Table(Table::default()),
                        span: ByteSpan::new(key_start, key_start),
                    });
                target = match &mut entry.kind {
                    ValueKind::Table(inner) => inner,
                    _ => {
                        return Err(TomlError {
                            message: format!("`{segment}` is not a table"),
                            span: ByteSpan::new(key_start, key_start),
                        });
                    }
                };
            }
            let key = last.first().cloned().unwrap_or_default();
            insert_value(target, key, value, key_start)?;
            self.skip_inline_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    table.span.end = self.pos as u32;
                    return Ok(Value {
                        kind: ValueKind::Table(table),
                        span: ByteSpan::new(start, self.pos as u32),
                    });
                }
                _ => {
                    return Err(TomlError {
                        message: "expected `,` or `}` in inline table".to_string(),
                        span: ByteSpan::new(self.pos as u32, self.pos as u32 + 1),
                    });
                }
            }
        }
    }

    fn parse_string(&mut self) -> Result<String, TomlError> {
        let start = self.pos as u32;
        let quote = self.peek().unwrap_or(b'"');
        if self.peek_at(1) == Some(quote) && self.peek_at(2) == Some(quote) {
            return Err(TomlError {
                message: "multi-line strings are not supported".to_string(),
                span: ByteSpan::new(start, start + 3),
            });
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let Some(byte) = self.peek() else {
                return Err(TomlError {
                    message: "unterminated string".to_string(),
                    span: ByteSpan::new(start, self.pos as u32),
                });
            };
            if byte == quote {
                self.pos += 1;
                return Ok(out);
            }
            if byte == b'\n' || byte == b'\r' {
                return Err(TomlError {
                    message: "unterminated string (newline in basic string)".to_string(),
                    span: ByteSpan::new(start, self.pos as u32),
                });
            }
            if byte == b'\\' && quote == b'"' {
                self.pos += 1;
                let Some(escape) = self.peek() else {
                    return Err(TomlError {
                        message: "unterminated escape sequence".to_string(),
                        span: ByteSpan::new(start, self.pos as u32),
                    });
                };
                self.pos += 1;
                match escape {
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'0' => out.push('\0'),
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'u' | b'U' => {
                        let len = if escape == b'u' { 4 } else { 8 };
                        let hex_start = self.pos;
                        if self.pos + len > self.bytes.len() {
                            return Err(TomlError {
                                message: "truncated unicode escape".to_string(),
                                span: ByteSpan::new(self.pos as u32, self.bytes.len() as u32),
                            });
                        }
                        let hex = &self.source[hex_start..hex_start + len];
                        self.pos += len;
                        let code = u32::from_str_radix(hex, 16).map_err(|_| TomlError {
                            message: format!("invalid unicode escape `\\{}{hex}`", escape as char),
                            span: ByteSpan::new(hex_start as u32, self.pos as u32),
                        })?;
                        let ch = char::from_u32(code).ok_or_else(|| TomlError {
                            message: "unicode escape is not a valid scalar value".to_string(),
                            span: ByteSpan::new(hex_start as u32, self.pos as u32),
                        })?;
                        out.push(ch);
                    }
                    other => {
                        return Err(TomlError {
                            message: format!("unsupported escape `\\{}`", other as char),
                            span: ByteSpan::new(self.pos as u32 - 1, self.pos as u32),
                        });
                    }
                }
                continue;
            }
            // Copy one UTF-8 scalar.
            let ch = self.source[self.pos..].chars().next().unwrap_or('\u{fffd}');
            out.push(ch);
            self.pos += ch.len_utf8();
        }
    }

    fn bare_word(&mut self) -> &'a str {
        let start = self.pos;
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
        &self.source[start..self.pos]
    }

    fn numeric_word(&mut self) -> &'a str {
        let start = self.pos;
        if matches!(self.peek(), Some(b'+') | Some(b'-')) {
            self.pos += 1;
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_alphanumeric() || b == b'_' || b == b'.' {
                self.pos += 1;
            } else {
                break;
            }
        }
        &self.source[start..self.pos]
    }

    fn skip_inline_ws(&mut self) {
        while matches!(self.peek(), Some(b' ') | Some(b'\t')) {
            self.pos += 1;
        }
    }

    /// Skips whitespace, comments, and newlines (between statements).
    fn skip_trivia(&mut self) {
        loop {
            match self.peek() {
                Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') => self.pos += 1,
                Some(b'#') => {
                    while let Some(b) = self.peek() {
                        if b == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                _ => break,
            }
        }
    }

    /// Requires that only whitespace/comment remain before the line break.
    fn expect_line_end(&mut self) -> Result<(), TomlError> {
        self.skip_inline_ws();
        match self.peek() {
            None => Ok(()),
            Some(b'#') => {
                while let Some(b) = self.peek() {
                    if b == b'\n' {
                        break;
                    }
                    self.pos += 1;
                }
                Ok(())
            }
            Some(b'\r') => {
                self.pos += 1;
                if self.peek() == Some(b'\n') {
                    self.pos += 1;
                }
                Ok(())
            }
            Some(b'\n') => {
                self.pos += 1;
                Ok(())
            }
            Some(_) => Err(TomlError {
                message: "expected end of line after value".to_string(),
                span: ByteSpan::new(self.pos as u32, self.pos as u32 + 1),
            }),
        }
    }

    fn expect_bytes(&mut self, expected: &[u8]) -> Result<(), TomlError> {
        if self.bytes[self.pos..].starts_with(expected) {
            self.pos += expected.len();
            Ok(())
        } else {
            Err(TomlError {
                message: format!("expected `{}`", String::from_utf8_lossy(expected)),
                span: ByteSpan::new(self.pos as u32, self.pos as u32 + 1),
            })
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.bytes.get(self.pos + offset).copied()
    }
}

fn ensure_table_path<'t>(
    root: &'t mut Table,
    path: &[String],
    origin: u32,
) -> Result<&'t mut Table, TomlError> {
    let mut cursor = root;
    for segment in path {
        let entry = cursor
            .entries
            .entry(segment.clone())
            .or_insert_with(|| Value {
                kind: ValueKind::Table(Table {
                    entries: BTreeMap::new(),
                    span: ByteSpan::new(origin, origin),
                }),
                span: ByteSpan::new(origin, origin),
            });
        cursor = match &mut entry.kind {
            ValueKind::Table(table) => table,
            _ => {
                return Err(TomlError {
                    message: format!("`{segment}` was already defined as a non-table value"),
                    span: ByteSpan::new(origin, origin),
                });
            }
        };
    }
    Ok(cursor)
}

fn insert_value(
    table: &mut Table,
    key: String,
    value: Value,
    origin: u32,
) -> Result<(), TomlError> {
    if let Some(existing) = table.entries.get(&key) {
        // Re-merging an explicitly opened sub-table is allowed only when the
        // existing value is a table created implicitly (no duplicate keys).
        if matches!(existing.kind, ValueKind::Table(_))
            && matches!(value.kind, ValueKind::Table(ref t) if t.entries.is_empty())
        {
            return Ok(());
        }
        return Err(TomlError {
            message: format!("duplicate key `{key}`"),
            span: ByteSpan::new(origin, value.span.end.max(origin + 1)),
        });
    }
    table.entries.insert(key, value);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(value: &Value) -> &str {
        match &value.kind {
            ValueKind::String(text) => text,
            other => panic!("not a string: {other:?}"),
        }
    }

    #[test]
    fn parses_tables_strings_arrays_and_inline_tables() {
        let doc = parse(
            r#"
# comment
manifest_version = 1

[package]
name = "demo_app"
version = "0.1.0"
edition = "2027"

[targets]
bin = [{ name = "demo_app", path = "src/main.nx" }]

[dependencies]
math_utils = { path = "../math_utils", features = ["extra"] }

[features]
default = []
extra = ["dep:opt"]
"#,
        )
        .unwrap();
        assert_eq!(
            doc.get("manifest_version").map(|v| &v.kind),
            Some(&ValueKind::Integer(1))
        );
        let package = doc.get("package").unwrap();
        let ValueKind::Table(package) = &package.kind else {
            panic!("package is not a table")
        };
        assert_eq!(s(package.get("name").unwrap()), "demo_app");
        let targets = &doc.get("targets").unwrap().kind;
        let ValueKind::Table(targets) = targets else {
            panic!("targets not a table")
        };
        let ValueKind::Array(bins) = &targets.get("bin").unwrap().kind else {
            panic!("bin not an array")
        };
        assert_eq!(bins.len(), 1);
        let ValueKind::Table(bin) = &bins[0].kind else {
            panic!("bin entry not a table")
        };
        assert_eq!(s(bin.get("path").unwrap()), "src/main.nx");
        let deps = doc.get("dependencies").unwrap();
        let ValueKind::Table(deps) = &deps.kind else {
            panic!()
        };
        let ValueKind::Table(math) = &deps.get("math_utils").unwrap().kind else {
            panic!()
        };
        let ValueKind::Array(features) = &math.get("features").unwrap().kind else {
            panic!()
        };
        assert_eq!(s(&features[0]), "extra");
    }

    #[test]
    fn parses_array_of_tables() {
        let doc = parse(
            r#"
version = 1

[[package]]
name = "a"
version = "0.1.0"

[[package]]
name = "b"
version = "0.2.0"
"#,
        )
        .unwrap();
        let ValueKind::Array(packages) = &doc.get("package").unwrap().kind else {
            panic!()
        };
        assert_eq!(packages.len(), 2);
        let ValueKind::Table(second) = &packages[1].kind else {
            panic!()
        };
        assert_eq!(s(second.get("name").unwrap()), "b");
    }

    #[test]
    fn rejects_duplicates_and_bad_syntax_with_spans() {
        let err = parse("a = 1\na = 2\n").unwrap_err();
        assert!(err.message.contains("duplicate key"));
        assert_eq!(err.span.start, 6);
        let err = parse("[package\nname = \"x\"\n").unwrap_err();
        assert!(err.message.contains("expected"));
        let err = parse("a = [1, 2\n").unwrap_err();
        assert!(err.message.contains("unterminated array"));
        let err = parse("a = 1.5\n").unwrap_err();
        assert!(err.message.contains("invalid integer"));
    }

    #[test]
    fn resolves_escapes_and_literal_strings() {
        let doc = parse("a = \"x\\ny\\u0041\"\nb = 'raw\\n'\n").unwrap();
        assert_eq!(s(doc.get("a").unwrap()), "x\nyA");
        assert_eq!(s(doc.get("b").unwrap()), "raw\\n");
    }

    #[test]
    fn supports_dotted_keys_and_subtables() {
        let doc = parse(
            "\
[tool]
a.b = 2

[package]
name = \"p\"
version = \"0.1.0\"
edition = \"2027\"
",
        )
        .unwrap();
        let tool = doc.get("tool").unwrap();
        let ValueKind::Table(tool) = &tool.kind else {
            panic!()
        };
        let ValueKind::Table(a) = &tool.get("a").unwrap().kind else {
            panic!()
        };
        assert_eq!(a.get("b").unwrap().kind, ValueKind::Integer(2));
    }
}
