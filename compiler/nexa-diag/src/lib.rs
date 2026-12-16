//! Structured, stable compiler diagnostics.

use std::fmt;

use nexa_source::{LineColumn, SourceMap, Span};

/// Diagnostic severity.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Severity {
    /// A build-blocking error.
    Error,
    /// A non-fatal warning.
    Warning,
    /// Informational output.
    Info,
}

impl Severity {
    /// Stable lowercase JSON/text spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Error => "error",
            Self::Warning => "warning",
            Self::Info => "info",
        }
    }
}

/// Compiler pipeline stage that emitted a diagnostic.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Stage {
    /// UTF-8 and tokenization.
    Lex,
    /// Grammar parsing and recovery.
    Parse,
    /// Name/module resolution.
    Resolve,
    /// Type/trait/constant checking.
    Type,
    /// Ownership checking.
    Borrow,
    /// HIR lowering and verification.
    Hir,
    /// MIR lowering, verification, and optimization.
    Mir,
    /// Native/backend code generation.
    Codegen,
    /// Object compilation and linking.
    Link,
    /// Other frontend/tooling stage.
    Other,
}

impl Stage {
    /// Stable lowercase spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Lex => "lex",
            Self::Parse => "parse",
            Self::Resolve => "resolve",
            Self::Type => "type",
            Self::Borrow => "borrow",
            Self::Hir => "hir",
            Self::Mir => "mir",
            Self::Codegen => "codegen",
            Self::Link => "link",
            Self::Other => "other",
        }
    }
}

/// An explicitly classified suggested repair.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fix {
    /// Stable fix identifier.
    pub id: String,
    /// Human-readable summary.
    pub summary: String,
    /// Replacement span.
    pub span: Span,
    /// Replacement bytes/text.
    pub replacement: String,
    /// Agent safety tier.
    pub repair_tier: RepairTier,
}

/// Agent repair classification from ADR-0009.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum RepairTier {
    /// Lossless in-memory isolation only.
    T0,
    /// Exact mechanical edit.
    T1,
    /// Review-required heuristic edit.
    T2,
    /// Behavior-altering and blocked from automatic application.
    T3,
}

impl RepairTier {
    /// Stable spelling.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::T0 => "T0",
            Self::T1 => "T1",
            Self::T2 => "T2",
            Self::T3 => "T3",
        }
    }
}

/// A secondary source label.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Label {
    /// Labeled span.
    pub span: Span,
    /// Explanation.
    pub message: String,
}

/// One schema-versioned compiler diagnostic.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Diagnostic {
    /// Schema major version.
    pub schema_version: u32,
    /// Stable code such as `E0001`.
    pub code: String,
    /// Severity.
    pub severity: Severity,
    /// Emitting stage.
    pub stage: Stage,
    /// Primary source span. Frontend diagnostics always set this.
    pub primary_span: Option<Span>,
    /// Main message.
    pub message: String,
    /// Secondary labels.
    pub secondary_labels: Vec<Label>,
    /// Additional notes.
    pub notes: Vec<String>,
    /// Suggested edits.
    pub fixes: Vec<Fix>,
}

impl Diagnostic {
    /// Constructs an error with a primary span.
    pub fn error(
        code: impl Into<String>,
        stage: Stage,
        span: Span,
        message: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: 1,
            code: code.into(),
            severity: Severity::Error,
            stage,
            primary_span: Some(span),
            message: message.into(),
            secondary_labels: Vec::new(),
            notes: Vec::new(),
            fixes: Vec::new(),
        }
    }

    /// Constructs an error without a source span (e.g. build/linker diagnostics).
    pub fn error_without_span(
        code: impl Into<String>,
        stage: Stage,
        message: impl Into<String>,
    ) -> Self {
        Self {
            schema_version: 1,
            code: code.into(),
            severity: Severity::Error,
            stage,
            primary_span: None,
            message: message.into(),
            secondary_labels: Vec::new(),
            notes: Vec::new(),
            fixes: Vec::new(),
        }
    }

    /// Constructs a warning with a primary span.
    pub fn warning(
        code: impl Into<String>,
        stage: Stage,
        span: Span,
        message: impl Into<String>,
    ) -> Self {
        let mut diagnostic = Self::error(code, stage, span, message);
        diagnostic.severity = Severity::Warning;
        diagnostic
    }

    /// Adds a secondary label.
    pub fn label(mut self, span: Span, message: impl Into<String>) -> Self {
        self.secondary_labels.push(Label {
            span,
            message: message.into(),
        });
        self
    }

    /// Adds a note.
    pub fn note(mut self, message: impl Into<String>) -> Self {
        self.notes.push(message.into());
        self
    }

    /// Adds a structured fix.
    pub fn fix(mut self, fix: Fix) -> Self {
        self.fixes.push(fix);
        self
    }

    /// Returns a compact deterministic text rendering.
    pub fn render(&self, sources: &SourceMap) -> String {
        let location = self
            .primary_span
            .and_then(|span| sources.line_column(span))
            .map_or_else(String::new, |position| {
                format!("{}:{}", position.line, position.column)
            });
        let prefix = if location.is_empty() {
            format!("{}[{}]", self.severity.as_str(), self.code)
        } else {
            format!("{}[{}] {}", self.severity.as_str(), self.code, location)
        };
        let mut out = format!("{prefix}: {}", self.message);
        for label in &self.secondary_labels {
            let location = sources
                .line_column(label.span)
                .map_or_else(String::new, format_line_column);
            out.push_str(&format!("\n  = {location}: {}", label.message));
        }
        for note in &self.notes {
            out.push_str(&format!("\n  = note: {note}"));
        }
        out
    }

    /// Serializes the stable diagnostic envelope without requiring a JSON crate.
    pub fn to_json(&self, sources: &SourceMap) -> String {
        let primary = self
            .primary_span
            .map(|span| span_json(span, sources))
            .unwrap_or_else(|| "null".to_string());
        let labels = self
            .secondary_labels
            .iter()
            .map(|label| {
                format!(
                    "{{\"message\":{},\"span\":{}}}",
                    quote(&label.message),
                    span_json(label.span, sources)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let notes = self
            .notes
            .iter()
            .map(|note| quote(note))
            .collect::<Vec<_>>()
            .join(",");
        let fixes = self
            .fixes
            .iter()
            .map(|fix| {
                format!(
                    "{{\"id\":{},\"repair_tier\":{},\"summary\":{},\"start_byte\":{},\"end_byte\":{},\"replacement\":{}}}",
                    quote(&fix.id),
                    quote(fix.repair_tier.as_str()),
                    quote(&fix.summary),
                    fix.span.start.0,
                    fix.span.end.0,
                    quote(&fix.replacement)
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        format!(
            "{{\"schema_version\":{},\"code\":{},\"severity\":{},\"stage\":{},\"message\":{},\"primary_span\":{},\"secondary_labels\":[{}],\"notes\":[{}],\"fixes\":[{}]}}",
            self.schema_version,
            quote(&self.code),
            quote(self.severity.as_str()),
            quote(self.stage.as_str()),
            quote(&self.message),
            primary,
            labels,
            notes,
            fixes
        )
    }
}

fn format_line_column(position: LineColumn) -> String {
    format!("{}:{}", position.line, position.column)
}

fn span_json(span: Span, sources: &SourceMap) -> String {
    let position = sources.line_column(span).unwrap_or(LineColumn::START);
    let file = sources
        .get(span.file)
        .map(|file| file.path().display().to_string())
        .unwrap_or_else(|| span.file.to_string());
    format!(
        "{{\"file\":{},\"start_byte\":{},\"end_byte\":{},\"line\":{},\"column\":{}}}",
        quote(&file),
        span.start.0,
        span.end.0,
        position.line,
        position.column
    )
}

fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A deterministic collection of diagnostics.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Diagnostics {
    entries: Vec<Diagnostic>,
}

impl Diagnostics {
    /// Creates an empty collection.
    pub const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Appends a diagnostic.
    pub fn push(&mut self, diagnostic: Diagnostic) {
        self.entries.push(diagnostic);
    }

    /// Extends the collection in emission order.
    pub fn extend<I: IntoIterator<Item = Diagnostic>>(&mut self, diagnostics: I) {
        self.entries.extend(diagnostics);
    }

    /// Whether any error (not only warning/info) is present.
    pub fn has_errors(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.severity == Severity::Error)
    }

    /// Number of diagnostics.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether no diagnostics are present.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Borrows diagnostics in stable emission order.
    pub fn as_slice(&self) -> &[Diagnostic] {
        &self.entries
    }

    /// Consumes the collection.
    pub fn into_vec(self) -> Vec<Diagnostic> {
        self.entries
    }
}

impl std::ops::Deref for Diagnostics {
    type Target = [Diagnostic];

    fn deref(&self) -> &Self::Target {
        &self.entries
    }
}

impl IntoIterator for Diagnostics {
    type Item = Diagnostic;
    type IntoIter = std::vec::IntoIter<Diagnostic>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.into_iter()
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}[{}]: {}",
            self.severity.as_str(),
            self.code,
            self.message
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nexa_source::{FileId, SourceMap};

    #[test]
    fn json_has_byte_and_scalar_location() {
        let mut sources = SourceMap::new();
        let file = sources.add_file("main.nx", "λ");
        let diagnostic = Diagnostic::error("E0001", Stage::Lex, Span::new(file, 0, 2), "bad");
        let json = diagnostic.to_json(&sources);
        assert!(json.contains("\"start_byte\":0"));
        assert!(json.contains("\"column\":1"));
        assert_eq!(
            sources.line_column(Span::point(FileId(0), 0)).unwrap().line,
            1
        );
    }
}
