//! Deterministic JSON serialization helpers (alphabetically sorted keys,
//! RFC 8259 escaping) built over `nexa_http::Value`.

use nexa_http::Value;

/// Serializes a [`Value`] to deterministic compact JSON with object keys sorted
/// lexicographically at every level.
#[must_use]
pub fn to_canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canonical(value, &mut out);
    out
}

/// Serializes a [`Value`] to deterministic pretty-printed JSON (2-space indent,
/// object keys sorted lexicographically).
#[must_use]
pub fn to_pretty_json(value: &Value) -> String {
    let mut out = String::new();
    write_pretty(value, 0, &mut out);
    out
}

fn write_canonical(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_number(*n, out),
        Value::String(s) => write_quoted(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_quoted(key, out);
                out.push(':');
                if let Some(val) = map.get(*key) {
                    write_canonical(val, out);
                }
            }
            out.push('}');
        }
    }
}

fn write_pretty(value: &Value, indent: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => write_number(*n, out),
        Value::String(s) => write_quoted(s, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            let child_indent = indent + 2;
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                push_spaces(child_indent, out);
                write_pretty(item, child_indent, out);
            }
            out.push('\n');
            push_spaces(indent, out);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push_str("{\n");
            let child_indent = indent + 2;
            for (i, key) in keys.iter().enumerate() {
                if i > 0 {
                    out.push_str(",\n");
                }
                push_spaces(child_indent, out);
                write_quoted(key, out);
                out.push_str(": ");
                if let Some(val) = map.get(*key) {
                    write_pretty(val, child_indent, out);
                }
            }
            out.push('\n');
            push_spaces(indent, out);
            out.push('}');
        }
    }
}

fn push_spaces(n: usize, out: &mut String) {
    for _ in 0..n {
        out.push(' ');
    }
}

fn write_number(n: f64, out: &mut String) {
    if !n.is_finite() {
        out.push_str("null");
    } else if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        let i = n as i64;
        out.push_str(&i.to_string());
    } else {
        // Ensure clean JSON float without spurious trailing noise while keeping precision.
        let s = format!("{n:.6}");
        let trimmed = s.trim_end_matches('0').trim_end_matches('.');
        if trimmed.is_empty() || trimmed == "-0" {
            out.push('0');
        } else {
            out.push_str(trimmed);
        }
    }
}

/// Writes an RFC 8259 JSON string literal.
pub fn write_quoted(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Convenience helper to build a JSON object from key-value pairs.
pub fn obj<const N: usize>(pairs: [(&str, Value); N]) -> Value {
    Value::object(pairs)
}

/// Converts a slice of strings into a JSON string array.
pub fn str_array(items: &[String]) -> Value {
    Value::array(items.iter().map(|s| Value::String(s.clone())).collect())
}

/// Parses a JSON string value.
///
/// # Errors
/// Returns a [`nexa_http::JsonError`] when invalid JSON is supplied.
pub fn parse_json(text: &str) -> Result<Value, nexa_http::JsonError> {
    Value::parse(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_json_sorts_keys_and_escapes_control_chars() {
        let v = obj([
            ("z", Value::String("a\nb\"c".to_string())),
            ("a", Value::Number(42.0)),
        ]);
        assert_eq!(to_canonical_json(&v), r#"{"a":42,"z":"a\nb\"c"}"#);
    }
}
