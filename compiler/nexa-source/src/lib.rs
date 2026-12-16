//! Source identities, UTF-8 byte spans, and stable line/column mapping.
//!
//! Byte offsets are authoritative. Human-facing columns are one-based Unicode
//! scalar columns; they are deliberately not display-cell columns. Keeping the
//! two coordinate systems separate makes spans stable for UTF-8 and tabs.

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::path::{Path, PathBuf};

/// A stable identity assigned by [`SourceMap`] when a file is inserted.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct FileId(pub u32);

impl fmt::Display for FileId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "file{}", self.0)
    }
}

/// A byte offset in a UTF-8 source file.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ByteOffset(pub u32);

impl ByteOffset {
    /// Returns the offset as `usize` for indexing a Rust string.
    pub const fn as_usize(self) -> usize {
        self.0 as usize
    }
}

impl From<u32> for ByteOffset {
    fn from(value: u32) -> Self {
        Self(value)
    }
}

/// A half-open byte interval `[start, end)` belonging to one source file.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Span {
    /// Owning file.
    pub file: FileId,
    /// Inclusive byte start.
    pub start: ByteOffset,
    /// Exclusive byte end.
    pub end: ByteOffset,
}

impl Span {
    /// Creates a span. Callers should pass UTF-8 code-point boundaries.
    pub const fn new(file: FileId, start: u32, end: u32) -> Self {
        Self {
            file,
            start: ByteOffset(start),
            end: ByteOffset(end),
        }
    }

    /// Creates an empty span at one byte offset.
    pub const fn point(file: FileId, offset: u32) -> Self {
        Self::new(file, offset, offset)
    }

    /// Span length in bytes.
    pub const fn len(self) -> u32 {
        self.end.0.saturating_sub(self.start.0)
    }

    /// Whether the span has no bytes.
    pub const fn is_empty(self) -> bool {
        self.start.0 >= self.end.0
    }

    /// Returns the byte range.
    pub const fn range(self) -> Range<usize> {
        self.start.as_usize()..self.end.as_usize()
    }

    /// Returns the smallest span covering two spans in the same file.
    pub fn join(self, other: Span) -> Option<Self> {
        if self.file != other.file {
            return None;
        }
        Some(Self::new(
            self.file,
            self.start.0.min(other.start.0),
            self.end.0.max(other.end.0),
        ))
    }

    /// Returns true when the byte offset belongs to this half-open span.
    pub const fn contains(self, offset: u32) -> bool {
        self.start.0 <= offset && offset < self.end.0
    }
}

/// A one-based source line and Unicode-scalar column.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LineColumn {
    /// One-based line number.
    pub line: u32,
    /// One-based Unicode scalar column.
    pub column: u32,
}

impl LineColumn {
    /// First position in a file.
    pub const START: Self = Self { line: 1, column: 1 };
}

/// A source file with precomputed line starts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SourceFile {
    id: FileId,
    path: PathBuf,
    text: String,
    line_starts: Vec<u32>,
}

impl SourceFile {
    /// Creates a UTF-8 source file and records LF, CRLF, and lone CR lines.
    pub fn new(id: FileId, path: impl Into<PathBuf>, text: impl Into<String>) -> Self {
        let text = text.into();
        let line_starts = compute_line_starts(&text);
        Self {
            id,
            path: path.into(),
            text,
            line_starts,
        }
    }

    /// File identity.
    pub const fn id(&self) -> FileId {
        self.id
    }

    /// Original path as supplied to the source map.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Original UTF-8 text. Newline bytes are not normalized.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Source length in bytes.
    pub fn len(&self) -> u32 {
        self.text.len().try_into().unwrap_or(u32::MAX)
    }

    /// Whether the file contains no bytes.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Byte offsets at which lines begin, including the first line.
    pub fn line_starts(&self) -> &[u32] {
        &self.line_starts
    }

    /// Maps a byte offset to a stable one-based line/scalar-column pair.
    ///
    /// Offsets past EOF are clamped. An offset in the middle of a UTF-8 code
    /// point is also clamped to the preceding scalar boundary rather than
    /// panicking; lexer spans never intentionally create such offsets.
    pub fn line_column(&self, offset: u32) -> LineColumn {
        let offset = (offset as usize).min(self.text.len());
        let line_index = match self.line_starts.binary_search(&(offset as u32)) {
            Ok(index) => index,
            Err(index) => index.saturating_sub(1),
        };
        let start = self.line_starts[line_index] as usize;
        let mut safe_offset = offset.min(self.text.len());
        while safe_offset > start && !self.text.is_char_boundary(safe_offset) {
            safe_offset -= 1;
        }
        let prefix = &self.text[start..safe_offset];
        let column = prefix.chars().count() as u32 + 1;
        LineColumn {
            line: line_index as u32 + 1,
            column,
        }
    }

    /// Returns the text covered by a span in this file, or `None` for a span
    /// from another file or for non-boundary/out-of-range offsets.
    pub fn span_text(&self, span: Span) -> Option<&str> {
        if span.file != self.id || span.end.0 > self.len() {
            return None;
        }
        self.text.get(span.range())
    }

    /// Returns the complete line containing an offset without its line ending.
    pub fn line_text(&self, offset: u32) -> &str {
        let position = self.line_column(offset);
        let start = self.line_starts[position.line as usize - 1] as usize;
        let end = self
            .text
            .get(start..)
            .and_then(|tail| tail.find(['\n', '\r']))
            .map_or(self.text.len(), |relative| start + relative);
        &self.text[start..end]
    }
}

fn compute_line_starts(text: &str) -> Vec<u32> {
    let mut starts = vec![0];
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' => {
                if bytes.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                starts.push((index + 1).try_into().unwrap_or(u32::MAX));
            }
            b'\n' => starts.push((index + 1).try_into().unwrap_or(u32::MAX)),
            _ => {}
        }
        index += 1;
    }
    starts
}

/// A deterministic multi-file source store.
#[derive(Clone, Debug, Default)]
pub struct SourceMap {
    files: BTreeMap<FileId, SourceFile>,
    paths: BTreeMap<PathBuf, FileId>,
    next_id: u32,
}

impl SourceMap {
    /// Creates an empty source map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a file, returning its stable identity. Existing paths are replaced
    /// only by [`Self::add_or_update`].
    pub fn add_file(&mut self, path: impl Into<PathBuf>, text: impl Into<String>) -> FileId {
        let path = path.into();
        let id = FileId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let file = SourceFile::new(id, path.clone(), text);
        self.paths.insert(path, id);
        self.files.insert(id, file);
        id
    }

    /// Adds a new file or replaces the contents of an existing path while
    /// preserving that path's identity.
    pub fn add_or_update(&mut self, path: impl Into<PathBuf>, text: impl Into<String>) -> FileId {
        let path = path.into();
        if let Some(&id) = self.paths.get(&path) {
            self.files.insert(id, SourceFile::new(id, path, text));
            return id;
        }
        self.add_file(path, text)
    }

    /// Looks up a file by identity.
    pub fn get(&self, id: FileId) -> Option<&SourceFile> {
        self.files.get(&id)
    }

    /// Looks up a file identity by path.
    pub fn file_id(&self, path: &Path) -> Option<FileId> {
        self.paths.get(path).copied()
    }

    /// Iterates files in deterministic identity order.
    pub fn files(&self) -> impl Iterator<Item = &SourceFile> {
        self.files.values()
    }

    /// Maps a span to its line and scalar-column location.
    pub fn line_column(&self, span: Span) -> Option<LineColumn> {
        self.get(span.file)
            .map(|file| file.line_column(span.start.0))
    }

    /// Extracts a span's source text.
    pub fn span_text(&self, span: Span) -> Option<&str> {
        self.get(span.file).and_then(|file| file.span_text(span))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utf8_columns_are_scalar_columns_and_spans_are_bytes() {
        let file = SourceFile::new(FileId(0), "main.nx", "λx\n🙂z");
        assert_eq!(file.line_column(0), LineColumn { line: 1, column: 1 });
        assert_eq!(file.line_column(2), LineColumn { line: 1, column: 2 });
        assert_eq!(file.line_column(3), LineColumn { line: 1, column: 3 });
        assert_eq!(file.line_column(4), LineColumn { line: 2, column: 1 });
        assert_eq!(file.line_column(8), LineColumn { line: 2, column: 2 });
        assert_eq!(file.line_column(1), LineColumn { line: 1, column: 1 });
        assert_eq!(file.span_text(Span::new(FileId(0), 0, 2)), Some("λ"));
    }

    #[test]
    fn crlf_keeps_byte_offsets_but_starts_one_new_line() {
        let file = SourceFile::new(FileId(0), "x", "a\r\nb\rc");
        assert_eq!(file.line_starts(), &[0, 3, 5]);
        assert_eq!(file.line_column(3), LineColumn { line: 2, column: 1 });
        assert_eq!(file.line_column(5), LineColumn { line: 3, column: 1 });
    }

    #[test]
    fn source_map_preserves_identity_on_update() {
        let mut map = SourceMap::new();
        let id = map.add_file("a.nx", "one");
        assert_eq!(map.add_or_update("a.nx", "two"), id);
        assert_eq!(map.get(id).expect("file").text(), "two");
    }
}
