//! LSP 3.17/3.18 `Content-Length` framed JSON-RPC 2.0 transport over stdio streams.
//!
//! Security boundary (`LSP_DEBUGGER_PROFILER.md §3.1`, `SECURITY_MODEL.md §4`):
//! - Strictly stdio (`Read`/`Write`); NEVER binds any TCP socket.
//! - Strict message-size cap (`MAX_LSP_MESSAGE_BYTES = 8 MiB`).
//! - Strict UTF-8 and RFC 8259 JSON validation.

use std::fmt;
use std::io::{self, BufRead, Write};

use nexa_agent::json::Json;

/// Maximum permitted LSP message payload size in bytes (`8 MiB`).
pub const MAX_LSP_MESSAGE_BYTES: usize = 8 * 1024 * 1024;

/// Errors produced by the LSP stdio framing layer.
#[derive(Debug)]
pub enum TransportError {
    /// Underlying stream I/O failure.
    Io(io::Error),
    /// Header block ended without a `Content-Length` header.
    MissingContentLength,
    /// `Content-Length` value was non-numeric or negative.
    InvalidContentLength(String),
    /// Declared `Content-Length` exceeded [`MAX_LSP_MESSAGE_BYTES`].
    MessageTooLarge(usize),
    /// Payload bytes were not valid UTF-8.
    InvalidUtf8,
    /// Payload bytes were not valid JSON.
    InvalidJson(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::MissingContentLength => write!(f, "missing Content-Length header"),
            Self::InvalidContentLength(raw) => write!(f, "invalid Content-Length header `{raw}`"),
            Self::MessageTooLarge(n) => {
                write!(
                    f,
                    "LSP message size {n} exceeds limit {MAX_LSP_MESSAGE_BYTES}"
                )
            }
            Self::InvalidUtf8 => write!(f, "LSP message payload is not valid UTF-8"),
            Self::InvalidJson(msg) => write!(f, "invalid JSON-RPC payload: {msg}"),
        }
    }
}

impl std::error::Error for TransportError {}

/// Reads one `Content-Length` framed JSON-RPC message from `reader`.
///
/// Returns `Ok(None)` on clean EOF before any header bytes.
///
/// # Errors
/// Returns [`TransportError`] on malformed headers, oversized payloads, invalid
/// UTF-8, invalid JSON, or stream I/O errors.
pub fn read_message(reader: &mut impl BufRead) -> Result<Option<Json>, TransportError> {
    let mut content_length: Option<usize> = None;
    let mut saw_any_line = false;
    let mut header = String::new();

    loop {
        header.clear();
        let n = reader.read_line(&mut header).map_err(TransportError::Io)?;
        if n == 0 {
            return if saw_any_line {
                Err(TransportError::MissingContentLength)
            } else {
                Ok(None)
            };
        }
        saw_any_line = true;
        let trimmed = header.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("Content-Length")
        {
            let val_str = value.trim();
            let len = val_str
                .parse::<usize>()
                .map_err(|_| TransportError::InvalidContentLength(val_str.to_string()))?;
            if len > MAX_LSP_MESSAGE_BYTES {
                return Err(TransportError::MessageTooLarge(len));
            }
            content_length = Some(len);
        }
        // Ignore Content-Type and other benign headers per LSP spec.
    }

    let len = content_length.ok_or(TransportError::MissingContentLength)?;
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).map_err(TransportError::Io)?;
    let _text = std::str::from_utf8(&buf).map_err(|_| TransportError::InvalidUtf8)?;
    let json = Json::parse_bytes(&buf).map_err(|e| TransportError::InvalidJson(e.to_string()))?;
    Ok(Some(json))
}

/// Writes one `Content-Length` framed JSON-RPC message to `writer` and flushes.
///
/// # Errors
/// Returns [`TransportError`] on I/O failure or if payload exceeds [`MAX_LSP_MESSAGE_BYTES`].
pub fn write_message(writer: &mut impl Write, msg: &Json) -> Result<(), TransportError> {
    let body = msg.to_canonical_string();
    if body.len() > MAX_LSP_MESSAGE_BYTES {
        return Err(TransportError::MessageTooLarge(body.len()));
    }
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    writer
        .write_all(header.as_bytes())
        .map_err(TransportError::Io)?;
    writer
        .write_all(body.as_bytes())
        .map_err(TransportError::Io)?;
    writer.flush().map_err(TransportError::Io)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn framed_message_roundtrip_and_rejection_of_bad_frames() {
        let msg = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::int(1)),
            ("method", Json::str("initialize")),
        ]);
        let mut wire = Vec::new();
        write_message(&mut wire, &msg).unwrap();
        let mut cursor = Cursor::new(wire);
        let decoded = read_message(&mut cursor).unwrap().unwrap();
        assert_eq!(decoded, msg);
        assert!(read_message(&mut cursor).unwrap().is_none());

        let mut missing_len = Cursor::new(b"Content-Type: application/json\r\n\r\n{}".to_vec());
        assert!(matches!(
            read_message(&mut missing_len),
            Err(TransportError::MissingContentLength)
        ));

        let mut bad_json = Cursor::new(b"Content-Length: 3\r\n\r\n{{{".to_vec());
        assert!(matches!(
            read_message(&mut bad_json),
            Err(TransportError::InvalidJson(_))
        ));
    }
}
