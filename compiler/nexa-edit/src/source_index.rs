//! Lossless token-trivia overlay over `nexa-lexer` + `nexa-parser` (`SEMANTIC_EDITING.md` §3, `ADR-0042` §2).
//!
//! Builds a lossless, read-only index of a Nexa source file without modifying any
//! frozen crate (`nexa-parser`, `nexa-sema`, `nexa-hir`). Preserves every `//`,
//! `///`, and nested `/* ... */` comment verbatim, tracks LF vs CRLF endings,
//! verifies UTF-8 byte boundaries, validates identifiers per `LANGUAGE_SPEC.md` §2.4,
//! and verifies 100% comment conservation after localized edits.

use nexa_ast::{Item, ItemKind, Program, Surface, Visibility};
use nexa_diag::Diagnostics;
use nexa_lexer::lex;
use nexa_parser::parse_lexed;
use nexa_source::{FileId, Span};
use nexa_token::{Token, TokenKind, Trivia};
use unicode_ident::{is_xid_continue, is_xid_start};
use unicode_normalization::UnicodeNormalization;

use crate::patch::EditError;
use crate::schema::SurfaceStyle;

/// Line-ending convention detected in the source file (`SEMANTIC_EDITING.md` §4.7).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum LineEnding {
    /// Unix LF (`\n`).
    Lf,
    /// Windows CRLF (`\r\n`).
    Crlf,
}

impl LineEnding {
    /// Returns the exact byte sequence (`"\n"` or `"\r\n"`).
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
        }
    }

    /// Detects predominant line ending from raw source bytes (defaults to `Lf`).
    pub fn detect(source: &str) -> Self {
        let bytes = source.as_bytes();
        let mut crlf = 0usize;
        let mut lf_only = 0usize;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'\n' {
                if i > 0 && bytes[i - 1] == b'\r' {
                    crlf += 1;
                } else {
                    lf_only += 1;
                }
            }
            i += 1;
        }
        if crlf > 0 && crlf >= lf_only {
            Self::Crlf
        } else {
            Self::Lf
        }
    }

    /// Normalizes any embedded `\r\n` or bare `\n` in `text` to this line ending.
    pub fn normalize(self, text: &str) -> String {
        let stripped = text.replace("\r\n", "\n");
        match self {
            Self::Lf => stripped,
            Self::Crlf => stripped.replace('\n', "\r\n"),
        }
    }
}

/// Lexical comment category (`SEMANTIC_EDITING.md` §3).
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum CommentKind {
    /// Ordinary line comment (`// ...`).
    Line,
    /// Doc line comment (`/// ...`).
    DocLine,
    /// Block comment (`/* ... */`, possibly nested `/* /* */ */`).
    Block,
}

/// Every comment extracted verbatim from the source file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommentRecord {
    /// Exact byte span in original source.
    pub span: Span,
    /// Exact verbatim text of the comment including delimiters.
    pub text: String,
    /// Kind of comment (`//`, `///`, or nested `/* */`).
    pub kind: CommentKind,
    /// True if this comment is a doc comment (`///`).
    pub is_doc: bool,
    /// If attached as a leading doc/header comment of top-level item index `i`, `Some(i)`.
    pub attached_to_item: Option<usize>,
    /// True if comment lies inline on the same line as code (trailing comment).
    pub is_inline: bool,
}

/// Summary of comment conservation between original and post-edit source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommentConservationReport {
    /// Total comments in original source.
    pub comments_before: usize,
    /// Total comments in post-edit source.
    pub comments_after: usize,
    /// True iff every comment outside explicitly authorized removal/relocation ranges survived verbatim.
    pub preserved: bool,
    /// Verbatim comment texts that were unexpectedly lost (must be empty for valid plans).
    pub missing_comments: Vec<String>,
}

/// Complete lossless source index over a single Nexa source file.
#[derive(Clone, Debug)]
pub struct LosslessSourceIndex {
    /// File identifier in a `SourceMap`.
    pub file_id: FileId,
    /// Verbatim original UTF-8 source text.
    pub source: String,
    /// SHA-256 hex digest of `source.as_bytes()`.
    pub sha256: String,
    /// Detected line ending convention (`Lf` or `Crlf`).
    pub line_ending: LineEnding,
    /// Detected indentation unit (four spaces per `LANGUAGE_SPEC.md` §2.5).
    pub indent_unit: String,
    /// All lexical tokens including leading trivia.
    pub tokens: Vec<Token>,
    /// Every comment in the file, ordered by byte start offset.
    pub comments: Vec<CommentRecord>,
    /// Parsed AST program.
    pub program: Program,
    /// Parser/lexer diagnostics.
    pub parse_diagnostics: Diagnostics,
    /// Detected surface style (`Compact`, `Pro`, or `Mixed`).
    pub detected_surface: SurfaceStyle,
}

impl LosslessSourceIndex {
    /// Builds a lossless index over `source` using `nexa-lexer` and `nexa-parser`.
    pub fn build(file_id: FileId, source: &str, preferred_surface: Option<SurfaceStyle>) -> Self {
        let sha256 = nexa_codegen::sha256::hex(source.as_bytes());
        let line_ending = LineEnding::detect(source);
        let lexed = lex(file_id, source);
        let mut parse_diags = lexed.diagnostics.clone();
        let surface_to_parse = preferred_surface
            .map(SurfaceStyle::to_ast_surface)
            .unwrap_or(Surface::Mixed);
        let parsed = parse_lexed(
            file_id,
            source.len() as u32,
            surface_to_parse,
            lexed.clone(),
        );
        parse_diags.extend(parsed.diagnostics.clone());

        let indent_unit = detect_indent_unit(source);
        let detected_surface =
            detect_surface_from_source_and_ast(source, &lexed.tokens, &parsed.program);

        let mut comments = Vec::new();
        for tok in &lexed.tokens {
            for tr in &tok.leading {
                match tr {
                    Trivia::LineComment(span) => {
                        let start = span.start.0 as usize;
                        let end = span.end.0 as usize;
                        if start <= end && end <= source.len() {
                            let text = source[start..end].to_string();
                            let is_doc = text.starts_with("///") && !text.starts_with("////");
                            let is_inline = is_inline_comment(source, start);
                            comments.push(CommentRecord {
                                span: *span,
                                text,
                                kind: if is_doc {
                                    CommentKind::DocLine
                                } else {
                                    CommentKind::Line
                                },
                                is_doc,
                                attached_to_item: None,
                                is_inline,
                            });
                        }
                    }
                    Trivia::BlockComment(span) => {
                        let start = span.start.0 as usize;
                        let end = span.end.0 as usize;
                        if start <= end && end <= source.len() {
                            let text = source[start..end].to_string();
                            let is_inline = is_inline_comment(source, start);
                            comments.push(CommentRecord {
                                span: *span,
                                text,
                                kind: CommentKind::Block,
                                is_doc: false,
                                attached_to_item: None,
                                is_inline,
                            });
                        }
                    }
                    Trivia::Whitespace(_) => {}
                }
            }
        }
        comments.sort_by_key(|c| (c.span.start.0, c.span.end.0));
        comments.dedup_by_key(|c| (c.span.start.0, c.span.end.0));

        let mut index = Self {
            file_id,
            source: source.to_string(),
            sha256,
            line_ending,
            indent_unit,
            tokens: lexed.tokens,
            comments,
            program: parsed.program,
            parse_diagnostics: parse_diags,
            detected_surface,
        };
        index.assign_comment_ownership();
        index
    }

    /// Total number of comments in the source file.
    pub fn comment_count(&self) -> usize {
        self.comments.len()
    }

    /// Checks whether the file parsed cleanly without recovery or syntax errors.
    pub fn is_clean_parse(&self) -> bool {
        !self.program.recovered && !self.parse_diagnostics.has_errors()
    }

    /// Checks whether `offset` is a valid UTF-8 character boundary in `self.source`.
    pub fn is_valid_utf8_boundary(&self, offset: usize) -> bool {
        offset <= self.source.len() && self.source.is_char_boundary(offset)
    }

    /// Checks whether `[start, end)` lies on valid UTF-8 boundaries and within file bounds.
    pub fn validate_utf8_range(&self, start: usize, end: usize) -> Result<(), EditError> {
        if start > end || end > self.source.len() {
            return Err(EditError::invalid_request(format!(
                "byte range [{start}, {end}) out of bounds for source length {}",
                self.source.len()
            )));
        }
        if !self.source.is_char_boundary(start) {
            return Err(EditError::invalid_request(format!(
                "start byte offset {start} splits a multi-byte UTF-8 character boundary"
            )));
        }
        if !self.source.is_char_boundary(end) {
            return Err(EditError::invalid_request(format!(
                "end byte offset {end} splits a multi-byte UTF-8 character boundary"
            )));
        }
        Ok(())
    }

    /// Returns the 1-based line number containing `byte_offset`.
    pub fn line_of_byte(&self, byte_offset: usize) -> usize {
        let clamped = byte_offset.min(self.source.len());
        self.source[..clamped]
            .bytes()
            .filter(|&b| b == b'\n')
            .count()
            + 1
    }

    /// Returns `(line_start_byte, line_end_byte_excl_eol, line_end_byte_incl_eol)` for the line containing `byte_offset`.
    pub fn line_bounds(&self, byte_offset: usize) -> (usize, usize, usize) {
        let clamped = byte_offset.min(self.source.len());
        let start = self.source[..clamped]
            .rfind('\n')
            .map(|pos| pos + 1)
            .unwrap_or(0);
        let end_incl = self.source[clamped..]
            .find('\n')
            .map(|rel| clamped + rel + 1)
            .unwrap_or(self.source.len());
        let mut end_excl = end_incl;
        if end_excl > start && self.source.as_bytes()[end_excl - 1] == b'\n' {
            end_excl -= 1;
            if end_excl > start && self.source.as_bytes()[end_excl - 1] == b'\r' {
                end_excl -= 1;
            }
        }
        (start, end_excl, end_incl)
    }

    /// Computes the span of top-level item `item_idx` including any trailing inline
    /// comment on its closing line (excluding the trailing newline).
    pub fn item_code_end_with_inline_comment(&self, item_idx: usize) -> usize {
        let item = &self.program.items[item_idx];
        let item_end = (item.span.end.0 as usize).min(self.source.len());
        let (_, line_end_excl, _) = self.line_bounds(item_end);
        if item_end <= line_end_excl {
            let trailing = &self.source[item_end..line_end_excl];
            if trailing.trim_start().starts_with("//") {
                return line_end_excl;
            }
        }
        item_end
    }

    /// Returns the byte start of the first leading comment attached to `item_idx`,
    /// or `item.span.start.0` if the item has no attached leading comments.
    pub fn item_leading_comments_start(&self, item_idx: usize) -> usize {
        let item_start = self.program.items[item_idx].span.start.0 as usize;
        let mut start = item_start;
        for c in &self.comments {
            if c.attached_to_item == Some(item_idx) {
                let c_start = c.span.start.0 as usize;
                if c_start < start {
                    start = c_start;
                }
            }
        }
        start
    }

    /// Returns byte ranges of all leading comments attached to `item_idx`.
    pub fn attached_leading_comment_ranges(&self, item_idx: usize) -> Vec<(usize, usize)> {
        self.comments
            .iter()
            .filter(|c| c.attached_to_item == Some(item_idx))
            .map(|c| (c.span.start.0 as usize, c.span.end.0 as usize))
            .collect()
    }

    /// Returns byte offset immediately after the last `use` declaration (including trailing inline comment
    /// and newline), or after any file-header comments if no imports exist.
    pub fn insertion_offset_after_imports(&self) -> usize {
        let last_use_idx = self
            .program
            .items
            .iter()
            .enumerate()
            .filter(|(_, it)| matches!(it.kind, ItemKind::Use(_)))
            .map(|(i, _)| i)
            .next_back();

        if let Some(idx) = last_use_idx {
            let end = self.item_code_end_with_inline_comment(idx);
            let (_, _, next_line) = self.line_bounds(end);
            return next_line.min(self.source.len());
        }

        // No imports exist yet: insert after leading file-header comment block (if any).
        let mut header_end = 0usize;
        if let Some(first_item) = self.program.items.first() {
            let first_start = first_item.span.start.0 as usize;
            let attached_start = self.item_leading_comments_start(0);
            // Comments before attached_start that appear before the first item (separated by blank line)
            // are file header comments! Preserve them above the new import/declaration.
            if attached_start > 0 && attached_start <= first_start {
                header_end = attached_start;
            } else if let Some(last_hdr) = self
                .comments
                .iter()
                .take_while(|c| {
                    (c.span.end.0 as usize) <= first_start && c.attached_to_item != Some(0)
                })
                .last()
            {
                let (_, _, next_line) = self.line_bounds(last_hdr.span.end.0 as usize);
                header_end = next_line;
            }
        }
        header_end.min(self.source.len())
    }

    /// Returns byte offset immediately after any leading file-header comment block
    /// (before the first item's own attached doc comment, or at byte 0 if none).
    pub fn insertion_offset_after_file_header(&self) -> usize {
        if self.program.items.is_empty() {
            return 0;
        }
        let first_start = self.program.items[0].span.start.0 as usize;
        let attached_start = self.item_leading_comments_start(0);
        if attached_start > 0 && attached_start <= first_start {
            return attached_start;
        }
        let mut header_end = 0usize;
        for c in &self.comments {
            let c_end = c.span.end.0 as usize;
            if c_end <= first_start && c.attached_to_item.is_none() {
                let (_, _, next_line) = self.line_bounds(c_end);
                header_end = next_line;
            } else {
                break;
            }
        }
        header_end.min(self.source.len())
    }

    /// Returns byte offset immediately after top-level item `item_idx` (including trailing inline comment & newline).
    pub fn insertion_offset_after_item(&self, item_idx: usize) -> usize {
        let end = self.item_code_end_with_inline_comment(item_idx);
        let (_, _, next_line) = self.line_bounds(end);
        next_line.min(self.source.len())
    }

    /// Returns top-level item index matching `name` (functions, structs, enums, traits, consts, type aliases, components, modules).
    pub fn find_item_by_name(&self, name: &str) -> Option<usize> {
        for (idx, item) in self.program.items.iter().enumerate() {
            if item_declared_name(item).as_deref() == Some(name) {
                return Some(idx);
            }
        }
        None
    }

    /// Associates each leading comment with the immediately following top-level item ONLY when:
    /// 1. The comment is not inline after previous code,
    /// 2. There is NO blank line separating the comment from the item, AND
    /// 3. The comment lies strictly AFTER the previous item's end (so a comment at the end of
    ///    the previous item is NEVER stolen by the next item!).
    fn assign_comment_ownership(&mut self) {
        let item_spans: Vec<(usize, usize)> = self
            .program
            .items
            .iter()
            .map(|it| (it.span.start.0 as usize, it.span.end.0 as usize))
            .collect();

        for (item_idx, &(item_start, _item_end)) in item_spans.iter().enumerate() {
            let prev_item_end = if item_idx == 0 {
                0
            } else {
                item_spans[item_idx - 1].1
            };
            let prev_item_end_line = if item_idx == 0 {
                0
            } else {
                self.line_of_byte(prev_item_end)
            };
            let item_start_line = self.line_of_byte(item_start);

            // Walk backwards through comments strictly between prev_item_end and item_start.
            let mut chain_top_line = item_start_line;
            let mut attached_indices = Vec::new();
            for (ci, comment) in self.comments.iter().enumerate().rev() {
                let c_start = comment.span.start.0 as usize;
                let c_end = comment.span.end.0 as usize;
                if c_start < prev_item_end || c_end > item_start {
                    continue;
                }
                if comment.is_inline {
                    continue;
                }
                let c_start_line = self.line_of_byte(c_start);
                let c_end_line = self.line_of_byte(c_end);
                // If this comment sits on the same line as the previous item's closing brace,
                // it belongs to the previous item, NOT this item.
                if item_idx > 0 && c_start_line <= prev_item_end_line {
                    continue;
                }
                // Must be directly adjacent (no blank line gap) to the item or the comment below it!
                let lines_between =
                    if item_start_line == chain_top_line && attached_indices.is_empty() {
                        c_end_line + 1 == item_start_line
                            && self.source[c_end..item_start]
                                .chars()
                                .all(|ch| ch.is_whitespace())
                            && count_newlines(&self.source[c_end..item_start]) <= 1
                    } else {
                        c_end_line + 1 == chain_top_line
                    };
                if lines_between {
                    attached_indices.push((ci, c_start_line));
                    chain_top_line = c_start_line;
                } else if c_end_line < chain_top_line {
                    // Blank line gap encountered: comments above this gap are orphan or header comments.
                    break;
                }
            }
            for (ci, _) in attached_indices {
                self.comments[ci].attached_to_item = Some(item_idx);
            }
        }
    }
}

/// Declared identifier name of a top-level AST item, if any.
pub fn item_declared_name(item: &Item) -> Option<String> {
    match &item.kind {
        ItemKind::Function(f) => Some(f.name.clone()),
        ItemKind::Struct(s) => Some(s.name.clone()),
        ItemKind::Enum(e) => Some(e.name.clone()),
        ItemKind::Trait(t) => Some(t.name.clone()),
        ItemKind::TypeAlias(t) => Some(t.name.clone()),
        ItemKind::Const(c) => Some(c.name.clone()),
        ItemKind::Module(m) => Some(m.name.clone()),
        ItemKind::Component(c) => Some(c.name.clone()),
        _ => None,
    }
}

/// Returns true if the item is publicly visible.
pub fn item_is_public(item: &Item) -> bool {
    !matches!(item.visibility, Visibility::Private)
}

/// Verifies comment conservation between `before` and `after_source` (`SEMANTIC_EDITING.md` §3).
///
/// `allowed_removed_ranges` specifies byte ranges in `before.source` whose comments are
/// explicitly authorized to be removed (e.g., the attached doc comment of a removed declaration,
/// or comments moved into a newly extracted function).
pub fn verify_comment_conservation(
    before: &LosslessSourceIndex,
    after_source: &str,
    file_id: FileId,
    allowed_removed_ranges: &[(usize, usize)],
) -> CommentConservationReport {
    let after = LosslessSourceIndex::build(file_id, after_source, Some(before.detected_surface));

    let mut after_counts: std::collections::BTreeMap<String, usize> =
        std::collections::BTreeMap::new();
    for c in &after.comments {
        *after_counts.entry(c.text.clone()).or_insert(0) += 1;
    }

    let mut missing = Vec::new();
    for c in &before.comments {
        let c_start = c.span.start.0 as usize;
        let c_end = c.span.end.0 as usize;
        let explicitly_allowed = allowed_removed_ranges
            .iter()
            .any(|&(rs, re)| c_start >= rs && c_end <= re);
        if explicitly_allowed {
            continue;
        }
        match after_counts.get_mut(&c.text) {
            Some(cnt) if *cnt > 0 => {
                *cnt -= 1;
            }
            _ => {
                missing.push(c.text.clone());
            }
        }
    }

    CommentConservationReport {
        comments_before: before.comments.len(),
        comments_after: after.comments.len(),
        preserved: missing.is_empty(),
        missing_comments: missing,
    }
}

/// Validates a Nexa identifier per `LANGUAGE_SPEC.md` §2.4 and §2.7:
/// - Non-empty, valid UTF-8
/// - Starts with Unicode XID_Start and NOT `_`
/// - Remaining characters are Unicode XID_Continue
/// - NFC-normalized (`name.nfc().collect::<String>() == name`)
/// - Contains no Unicode bidirectional control characters
/// - Not a reserved language keyword (except `_` which is already rejected as a target identifier)
pub fn validate_identifier(name: &str) -> Result<(), EditError> {
    if name.is_empty() {
        return Err(EditError::invalid_request(
            "identifier must not be empty (LANGUAGE_SPEC.md §2.4)",
        ));
    }
    if name == "_" {
        return Err(EditError::invalid_request(
            "`_` is a wildcard pattern, not a renameable identifier (LANGUAGE_SPEC.md §2.4)",
        ));
    }
    if name.chars().any(is_bidi_control_char) {
        return Err(EditError::invalid_request(format!(
            "identifier `{name}` contains forbidden Unicode bidirectional control characters (LANGUAGE_SPEC.md §2.4)"
        )));
    }
    let normalized: String = name.nfc().collect();
    if normalized != name {
        return Err(EditError::invalid_request(format!(
            "identifier `{name}` is not NFC-normalized (expected `{normalized}`, LANGUAGE_SPEC.md §2.4)"
        )));
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return Err(EditError::invalid_request("identifier must not be empty"));
    };
    if !is_xid_start(first) || first == '_' {
        return Err(EditError::invalid_request(format!(
            "identifier `{name}` must start with a Unicode XID_Start character other than `_` (LANGUAGE_SPEC.md §2.4)"
        )));
    }
    if !chars.all(is_xid_continue) {
        return Err(EditError::invalid_request(format!(
            "identifier `{name}` contains a character outside Unicode XID_Continue (LANGUAGE_SPEC.md §2.4)"
        )));
    }
    if TokenKind::keyword(name).is_some() {
        return Err(EditError::invalid_request(format!(
            "`{name}` is a reserved Nexa keyword and cannot be used as an identifier (LANGUAGE_SPEC.md §2.7)"
        )));
    }
    Ok(())
}

/// Unicode bidirectional formatting/control code points forbidden in identifiers (`LANGUAGE_SPEC.md` §2.4`).
pub const fn is_bidi_control_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{061c}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
    )
}

fn is_inline_comment(source: &str, comment_start: usize) -> bool {
    let line_start = source[..comment_start]
        .rfind('\n')
        .map(|p| p + 1)
        .unwrap_or(0);
    !source[line_start..comment_start].trim().is_empty()
}

fn count_newlines(s: &str) -> usize {
    s.bytes().filter(|&b| b == b'\n').count()
}

fn detect_indent_unit(source: &str) -> String {
    for line in source.lines() {
        if line.starts_with("    ") && !line.starts_with('\t') {
            return "    ".to_string();
        }
    }
    "    ".to_string()
}

/// Detects Compact vs Pro vs Mixed surface accurately using real `nexa-parser` surface checks
/// plus AST & lexical markers (`COMPACT_PRO_EQUIVALENCE.md`).
pub fn detect_surface_from_source_and_ast(
    source: &str,
    tokens: &[Token],
    program: &Program,
) -> SurfaceStyle {
    let parsed_pro = nexa_parser::parse(FileId(0), source, Surface::Pro);
    let parsed_compact = nexa_parser::parse(FileId(0), source, Surface::Compact);
    let clean_pro = !parsed_pro.program.recovered && !parsed_pro.diagnostics.has_errors();
    let clean_compact =
        !parsed_compact.program.recovered && !parsed_compact.diagnostics.has_errors();

    let non_nl: Vec<&Token> = tokens
        .iter()
        .filter(|t| !matches!(t.kind, TokenKind::Newline | TokenKind::Eof))
        .collect();

    let mut pro_syntax_hits = 0usize;
    let mut compact_syntax_hits = 0usize;

    for (i, tok) in non_nl.iter().enumerate() {
        match tok.kind {
            TokenKind::Public | TokenKind::Module | TokenKind::Ret => {
                pro_syntax_hits += 1;
            }
            TokenKind::Mod => {
                compact_syntax_hits += 1;
            }
            TokenKind::Identifier if tok.text == "borrow" => {
                // Explicit `borrow param: Type` (NOT `p: borrow Type`, where prev token is `:`)
                // is a Pro parameter ownership mode!
                let prev_is_colon = i > 0 && non_nl[i - 1].kind == TokenKind::Colon;
                let next_is_param_start = matches!(
                    non_nl.get(i + 1).map(|t| t.kind),
                    Some(
                        TokenKind::Identifier
                            | TokenKind::SelfKw
                            | TokenKind::Mut
                            | TokenKind::Take
                    )
                );
                if !prev_is_colon && next_is_param_start {
                    pro_syntax_hits += 1;
                }
            }
            TokenKind::Eq
                if i >= 2
                    && non_nl[..i]
                        .iter()
                        .rev()
                        .take(12)
                        .any(|t| t.kind == TokenKind::Fn) =>
            {
                compact_syntax_hits += 1;
            }
            _ => {}
        }
    }

    for item in &program.items {
        match &item.kind {
            ItemKind::Module(_) => compact_syntax_hits += 1,
            ItemKind::Function(f) => {
                if f.return_type.is_none() {
                    compact_syntax_hits += 1;
                }
                if matches!(f.body, Some(nexa_ast::FunctionBody::Expression(_))) {
                    compact_syntax_hits += 1;
                }
            }
            _ => {}
        }
    }

    match (clean_pro, clean_compact) {
        (true, false) => SurfaceStyle::Pro,
        (false, true) => SurfaceStyle::Compact,
        (true, true) => {
            if pro_syntax_hits > 0 && compact_syntax_hits > 0 {
                SurfaceStyle::Mixed
            } else if pro_syntax_hits > 0 {
                SurfaceStyle::Pro
            } else {
                SurfaceStyle::Compact
            }
        }
        (false, false) => {
            if pro_syntax_hits > 0 && compact_syntax_hits == 0 {
                SurfaceStyle::Pro
            } else if compact_syntax_hits > 0 && pro_syntax_hits == 0 {
                SurfaceStyle::Compact
            } else if pro_syntax_hits > 0 && compact_syntax_hits > 0 {
                SurfaceStyle::Mixed
            } else {
                SurfaceStyle::Compact
            }
        }
    }
}

/// Counts nested block-comment depth in a block comment text (`/* /* */ */`).
pub fn block_comment_nesting_depth(comment_text: &str) -> usize {
    let bytes = comment_text.as_bytes();
    let mut depth = 0usize;
    let mut max_depth = 0usize;
    let mut i = 0;
    while i + 1 < bytes.len() {
        if bytes[i] == b'/' && bytes[i + 1] == b'*' {
            depth += 1;
            if depth > max_depth {
                max_depth = depth;
            }
            i += 2;
        } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
            depth = depth.saturating_sub(1);
            i += 2;
        } else {
            i += 1;
        }
    }
    max_depth
}
