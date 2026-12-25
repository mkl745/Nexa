//! LSP 3.17/3.18 position encoding (`utf-8` / `utf-16`), URI conversion,
//! and authoritative UTF-8 byte-span translation.
//!
//! `docs/tooling/LSP_DEBUGGER_PROFILER.md §3.1`:
//! - Supports `positionEncoding: ["utf-8", "utf-16"]` with full UTF-16 code-unit
//!   accuracy (including 2-, 3-, and 4-byte UTF-8 sequences / UTF-16 surrogate pairs)
//!   and UTF-8 code-unit accuracy when negotiated.

use std::path::{Path, PathBuf};

use nexa_source::Span;

/// Supported LSP position encodings (`positionEncoding` capability).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PositionEncoding {
    /// Standard LSP 3.17/3.18 UTF-16 code units (default per LSP spec).
    #[default]
    Utf16,
    /// UTF-8 byte/code-unit offsets (LSP 3.17 negotiated `utf-8`).
    Utf8,
}

impl PositionEncoding {
    /// LSP wire identifier (`"utf-16"` or `"utf-8"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Utf16 => "utf-16",
            Self::Utf8 => "utf-8",
        }
    }

    /// Parses an LSP `positionEncoding` identifier.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "utf-16" => Some(Self::Utf16),
            "utf-8" => Some(Self::Utf8),
            _ => None,
        }
    }
}

/// Zero-based LSP `Position`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LspPosition {
    /// Zero-based line number.
    pub line: u32,
    /// Zero-based character offset in the negotiated encoding (`utf-16` or `utf-8`).
    pub character: u32,
}

/// Zero-based half-open LSP `Range`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LspRange {
    /// Inclusive start position.
    pub start: LspPosition,
    /// Exclusive end position.
    pub end: LspPosition,
}

/// Returns the byte range `(line_start, line_end_no_eol, next_line_start)`
/// for zero-based `line_index` in `text`.
fn line_bounds(text: &str, line_index: usize) -> (usize, usize, usize) {
    let bytes = text.as_bytes();
    let mut cur_line = 0usize;
    let mut line_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                let eol_start = i;
                let next = if bytes.get(i + 1) == Some(&b'\n') {
                    i + 2
                } else {
                    i + 1
                };
                if cur_line == line_index {
                    return (line_start, eol_start, next);
                }
                cur_line += 1;
                line_start = next;
                i = next;
            }
            b'\n' => {
                let eol_start = i;
                let next = i + 1;
                if cur_line == line_index {
                    return (line_start, eol_start, next);
                }
                cur_line += 1;
                line_start = next;
                i = next;
            }
            _ => i += 1,
        }
    }
    if cur_line == line_index {
        (line_start, bytes.len(), bytes.len())
    } else {
        (bytes.len(), bytes.len(), bytes.len())
    }
}

/// Converts an authoritative UTF-8 byte offset in `text` to an LSP `Position`
/// using `encoding`.
#[must_use]
pub fn offset_to_position(
    text: &str,
    byte_offset: usize,
    encoding: PositionEncoding,
) -> LspPosition {
    let mut off = byte_offset.min(text.len());
    while off > 0 && !text.is_char_boundary(off) {
        off -= 1;
    }
    let bytes = text.as_bytes();
    let mut line = 0u32;
    let mut line_start = 0usize;
    let mut i = 0usize;
    while i < off {
        match bytes[i] {
            b'\r' => {
                if bytes.get(i + 1) == Some(&b'\n') && i + 1 < off {
                    i += 2;
                } else if bytes.get(i + 1) == Some(&b'\n') && i + 1 == off {
                    // Offset points between `\r` and `\n`; stay on current line.
                    break;
                } else {
                    i += 1;
                }
                line += 1;
                line_start = i;
            }
            b'\n' => {
                i += 1;
                line += 1;
                line_start = i;
            }
            _ => i += 1,
        }
    }
    let prefix = &text[line_start..off];
    let character = match encoding {
        PositionEncoding::Utf8 => prefix.len() as u32,
        PositionEncoding::Utf16 => prefix.encode_utf16().count() as u32,
    };
    LspPosition { line, character }
}

/// Converts an LSP `Position` (`line`, `character`) in `encoding` into a valid
/// UTF-8 byte offset in `text` (clamped safely to line / EOF boundaries).
#[must_use]
pub fn position_to_offset(text: &str, pos: LspPosition, encoding: PositionEncoding) -> usize {
    let (start, end, _) = line_bounds(text, pos.line as usize);
    if start >= end {
        return start.min(text.len());
    }
    let line_slice = &text[start..end];
    match encoding {
        PositionEncoding::Utf8 => {
            let target = pos.character as usize;
            let mut off = target.min(line_slice.len());
            while off > 0 && !line_slice.is_char_boundary(off) {
                off -= 1;
            }
            start + off
        }
        PositionEncoding::Utf16 => {
            let target = pos.character as usize;
            let mut utf16_count = 0usize;
            for (byte_idx, ch) in line_slice.char_indices() {
                if utf16_count >= target {
                    return start + byte_idx;
                }
                let width = ch.len_utf16();
                if utf16_count + width > target {
                    // Position landed inside a surrogate pair; snap to char start.
                    return start + byte_idx;
                }
                utf16_count += width;
            }
            end
        }
    }
}

/// Converts a `nexa_source::Span` into an LSP `Range` in `encoding`.
#[must_use]
pub fn span_to_range(text: &str, span: Span, encoding: PositionEncoding) -> LspRange {
    let start = offset_to_position(text, span.start.0 as usize, encoding);
    let end = offset_to_position(text, span.end.0 as usize, encoding);
    LspRange { start, end }
}

/// Converts an LSP `Range` into authoritative UTF-8 byte offsets `(start, end)`.
#[must_use]
pub fn range_to_byte_offsets(
    text: &str,
    range: LspRange,
    encoding: PositionEncoding,
) -> (usize, usize) {
    let start = position_to_offset(text, range.start, encoding);
    let end = position_to_offset(text, range.end, encoding).max(start);
    (start, end)
}

/// Encodes a filesystem path as a `file://` URI (RFC 3986 percent-encoding for
/// non-unreserved bytes).
#[must_use]
pub fn path_to_file_uri(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from("file://");
    if !raw.starts_with('/') {
        out.push('/');
    }
    for b in raw.bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/');
        if unreserved {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// Decodes a `file://` URI back into a `PathBuf`.
///
/// # Errors
/// Returns an error if the URI does not start with `file://` or contains
/// invalid percent-encoding / non-UTF-8 bytes.
pub fn file_uri_to_path(uri: &str) -> Result<PathBuf, String> {
    let Some(rest) = uri.strip_prefix("file://") else {
        return Err(format!(
            "unsupported URI scheme (expected file://): `{uri}`"
        ));
    };
    // Strip optional `localhost` authority component.
    let encoded_path = if let Some(after_local) = rest.strip_prefix("localhost/") {
        format!("/{after_local}")
    } else if rest.starts_with('/') {
        rest.to_string()
    } else {
        // `file://authority/path` — reject remote authorities cleanly.
        return Err(format!("unsupported non-local file URI authority: `{uri}`"));
    };

    let bytes = encoded_path.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(format!("truncated percent-encoding in URI `{uri}`"));
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3])
                .map_err(|_| format!("invalid percent-encoding in URI `{uri}`"))?;
            let val = u8::from_str_radix(hex, 16)
                .map_err(|_| format!("invalid hex escape `%{hex}` in URI `{uri}`"))?;
            decoded.push(val);
            i += 3;
        } else {
            decoded.push(bytes[i]);
            i += 1;
        }
    }
    let s = String::from_utf8(decoded)
        .map_err(|_| format!("decoded URI path is not valid UTF-8: `{uri}`"))?;
    Ok(PathBuf::from(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf16_and_utf8_position_roundtrip_handles_multibyte_and_emoji() {
        // Line 0: "let α = \"🚀\";\n"
        // 'l'(1) 'e'(1) 't'(1) ' '(1) 'α'(2 UTF-8 bytes, 1 UTF-16 unit) ' '(1) '='(1) ' '(1) '"'(1) '🚀'(4 UTF-8 bytes, 2 UTF-16 units) '"'(1) ';'(1)
        let text = "let α = \"🚀\";\nlet β = 42;\n";
        // Byte offset of ';' on line 0:
        let semi_byte = text.find(';').unwrap();
        let pos_u16 = offset_to_position(text, semi_byte, PositionEncoding::Utf16);
        assert_eq!(
            pos_u16,
            LspPosition {
                line: 0,
                character: 12
            }
        );
        assert_eq!(
            position_to_offset(text, pos_u16, PositionEncoding::Utf16),
            semi_byte
        );

        let pos_u8 = offset_to_position(text, semi_byte, PositionEncoding::Utf8);
        assert_eq!(
            pos_u8,
            LspPosition {
                line: 0,
                character: 15
            }
        );
        assert_eq!(
            position_to_offset(text, pos_u8, PositionEncoding::Utf8),
            semi_byte
        );

        // Line 1: "β" starts at char 4 (UTF-16) / byte 4 (UTF-8); '=' is at char 6 (UTF-16) / byte 7 (UTF-8)
        let eq_byte = text.rfind('=').unwrap();
        assert_eq!(
            offset_to_position(text, eq_byte, PositionEncoding::Utf16),
            LspPosition {
                line: 1,
                character: 6
            }
        );
        assert_eq!(
            offset_to_position(text, eq_byte, PositionEncoding::Utf8),
            LspPosition {
                line: 1,
                character: 7
            }
        );
        assert_eq!(
            position_to_offset(
                text,
                LspPosition {
                    line: 1,
                    character: 6
                },
                PositionEncoding::Utf16
            ),
            eq_byte
        );
    }

    #[test]
    fn file_uri_roundtrip_with_spaces_and_symbols() {
        let p = PathBuf::from("/tmp/nexa proj/src/main file.nx");
        let uri = path_to_file_uri(&p);
        assert_eq!(uri, "file:///tmp/nexa%20proj/src/main%20file.nx");
        assert_eq!(file_uri_to_path(&uri).unwrap(), p);
        assert!(file_uri_to_path("https://example.com/a.nx").is_err());
    }
}
