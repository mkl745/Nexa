//! Bound parameters and result values.

use crate::error::{DbError, DbErrorKind, DbResult};

/// A value that can be bound to a statement parameter.
#[derive(Debug, Clone, PartialEq)]
pub enum Param {
    /// SQL NULL.
    Null,
    /// 64-bit integer.
    Integer(i64),
    /// 64-bit float.
    Real(f64),
    /// UTF-8 text (may contain NUL bytes).
    Text(String),
    /// Raw bytes.
    Blob(Vec<u8>),
}

impl Param {
    /// Short type name for diagnostics.
    pub fn type_name(&self) -> &'static str {
        match self {
            Param::Null => "null",
            Param::Integer(_) => "integer",
            Param::Real(_) => "real",
            Param::Text(_) => "text",
            Param::Blob(_) => "blob",
        }
    }
}

impl From<i64> for Param {
    fn from(value: i64) -> Param {
        Param::Integer(value)
    }
}

impl From<i32> for Param {
    fn from(value: i32) -> Param {
        Param::Integer(i64::from(value))
    }
}

impl From<u32> for Param {
    fn from(value: u32) -> Param {
        Param::Integer(i64::from(value))
    }
}

impl From<bool> for Param {
    fn from(value: bool) -> Param {
        Param::Integer(i64::from(value))
    }
}

impl From<f64> for Param {
    fn from(value: f64) -> Param {
        Param::Real(value)
    }
}

impl From<&str> for Param {
    fn from(value: &str) -> Param {
        Param::Text(value.to_string())
    }
}

impl From<String> for Param {
    fn from(value: String) -> Param {
        Param::Text(value)
    }
}

impl From<&String> for Param {
    fn from(value: &String) -> Param {
        Param::Text(value.clone())
    }
}

impl From<Vec<u8>> for Param {
    fn from(value: Vec<u8>) -> Param {
        Param::Blob(value)
    }
}

impl From<&[u8]> for Param {
    fn from(value: &[u8]) -> Param {
        Param::Blob(value.to_vec())
    }
}

impl<T: Into<Param>> From<Option<T>> for Param {
    fn from(value: Option<T>) -> Param {
        match value {
            Some(inner) => inner.into(),
            None => Param::Null,
        }
    }
}

/// A value read from a result column.
#[derive(Debug, Clone, PartialEq)]
pub enum DbValue {
    /// SQL NULL.
    Null,
    /// 64-bit integer.
    Integer(i64),
    /// 64-bit float.
    Real(f64),
    /// UTF-8 text.
    Text(String),
    /// Raw bytes.
    Blob(Vec<u8>),
}

impl DbValue {
    /// True for NULL.
    pub fn is_null(&self) -> bool {
        matches!(self, DbValue::Null)
    }

    /// Integer view (`None` when NULL, non-integer, or out of range).
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            DbValue::Integer(value) => Some(*value),
            _ => None,
        }
    }

    /// Float view (integers widen lossily, as SQLite does).
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            DbValue::Real(value) => Some(*value),
            DbValue::Integer(value) => Some(*value as f64),
            _ => None,
        }
    }

    /// Text view.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            DbValue::Text(value) => Some(value),
            _ => None,
        }
    }

    /// Blob view.
    pub fn as_blob(&self) -> Option<&[u8]> {
        match self {
            DbValue::Blob(value) => Some(value),
            _ => None,
        }
    }

    /// Boolean view (SQLite has no boolean type; 0/1 integers).
    pub fn as_bool(&self) -> Option<bool> {
        self.as_i64().map(|value| value != 0)
    }

    /// Converts to a typed value, erroring on NULL or the wrong type.
    pub fn to_i64(&self, column: &str) -> DbResult<i64> {
        self.as_i64()
            .ok_or_else(|| mismatch(column, "integer", self))
    }

    /// Converts to text.
    pub fn to_text(&self, column: &str) -> DbResult<&str> {
        self.as_str().ok_or_else(|| mismatch(column, "text", self))
    }

    /// Type name for diagnostics.
    pub fn type_name(&self) -> &'static str {
        match self {
            DbValue::Null => "null",
            DbValue::Integer(_) => "integer",
            DbValue::Real(_) => "real",
            DbValue::Text(_) => "text",
            DbValue::Blob(_) => "blob",
        }
    }

    /// JSON rendering. BLOBs become `{"$blob_bytes": N, "$encoding": "base64"}`;
    /// they are never inlined as lossy text.
    pub fn to_json(&self) -> nexa_http::json::Value {
        use nexa_http::json::Value;
        match self {
            DbValue::Null => Value::Null,
            DbValue::Integer(value) => Value::from(*value),
            DbValue::Real(value) => Value::from(*value),
            DbValue::Text(value) => Value::from(value.clone()),
            DbValue::Blob(bytes) => Value::object([
                ("$blob_bytes", Value::from(bytes.len() as i64)),
                ("$encoding", Value::from("base64")),
                ("$data", Value::from(base64(bytes))),
            ]),
        }
    }
}

fn mismatch(column: &str, expected: &str, actual: &DbValue) -> DbError {
    DbError::new(
        DbErrorKind::Misuse,
        0,
        format!(
            "column `{column}` holds {} but {expected} was expected",
            actual.type_name()
        ),
    )
}

/// Standard base64 (RFC 4648) without dependencies.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[(triple >> 18) as usize & 0x3f] as char);
        out.push(ALPHABET[(triple >> 12) as usize & 0x3f] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(triple >> 6) as usize & 0x3f] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[triple as usize & 0x3f] as char
        } else {
            '='
        });
    }
    out
}

impl From<DbValue> for Param {
    fn from(value: DbValue) -> Param {
        match value {
            DbValue::Null => Param::Null,
            DbValue::Integer(value) => Param::Integer(value),
            DbValue::Real(value) => Param::Real(value),
            DbValue::Text(value) => Param::Text(value),
            DbValue::Blob(value) => Param::Blob(value),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_vectors() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn values_render_to_json_without_lossy_blob_text() {
        let blob = DbValue::Blob(vec![0x00, 0xff, 0x10]).to_json();
        assert_eq!(blob.get("$blob_bytes").and_then(|v| v.as_i64()), Some(3));
        assert_eq!(blob.get("$data").and_then(|v| v.as_str()), Some("AP8Q"));
        assert_eq!(DbValue::Null.to_json(), nexa_http::json::Value::Null);
    }

    #[test]
    fn typed_accessors_reject_mismatches() {
        let value = DbValue::Text("42".to_string());
        assert!(value.to_i64("id").is_err());
        assert_eq!(value.to_text("title").unwrap(), "42");
        assert_eq!(DbValue::Integer(7).as_f64(), Some(7.0));
        assert_eq!(DbValue::Integer(1).as_bool(), Some(true));
    }
}
