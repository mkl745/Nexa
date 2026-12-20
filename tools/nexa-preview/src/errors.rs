//! Preview diagnostics and placeholders (PREVIEW_ARCHITECTURE §3.2/§5.3).
//!
//! Front-end errors project through `nexa-diag` (codes + rendering); the
//! preview layer adds the `PREVIEW01..` codes below. Every non-production
//! output renders its errors visually — never silent.

use nexa_http::Value;

/// `PreviewLimitExceeded` — a deterministic budget tripped.
pub const CODE_LIMIT: &str = "PREVIEW01";
/// `UnsupportedInPreview` — the construct is outside the declared subset.
pub const CODE_UNSUPPORTED: &str = "PREVIEW02";
/// `MockNotConfigured` — external call with no declared mock (deny-by-default).
pub const CODE_MOCK_MISS: &str = "PREVIEW03";
/// `NotFixtureable` — fixture targets a type/state the JSON v1 codec cannot
/// express (OQ-UI-23).
pub const CODE_NOT_FIXTUREABLE: &str = "PREVIEW04";
/// Fixture file is invalid (`nexa.ui.state-fixture/v1` schema violation).
pub const CODE_FIXTURE_INVALID: &str = "PREVIEW05";
/// Interpreter-level runtime failure (assert violation, unreachable).
pub const CODE_RUNTIME: &str = "PREVIEW06";
/// Front-end compile diagnostic projected into the preview.
pub const CODE_COMPILE: &str = "PREVIEW07";
/// Invalid or unknown state/fixture target (PREVIEW_ARCHITECTURE §3.2).
pub const CODE_INVALID_INPUT: &str = "PREVIEW08";

/// The kind of a preview diagnostic (matches the architecture's error names).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticKind {
    /// Deterministic budget violation.
    LimitExceeded,
    /// Outside `nexa.preview.subset/v1`.
    UnsupportedInPreview,
    /// Deny-by-default mock miss.
    MockNotConfigured,
    /// Fixture cannot express the targeted value.
    NotFixtureable,
    /// Fixture schema violation.
    FixtureInvalid,
    /// Interpreter runtime failure.
    Runtime,
    /// Projected front-end diagnostic.
    Compile,
    /// Invalid or unknown state/fixture target.
    InvalidStateOrInput,
}

impl DiagnosticKind {
    /// The stable error name (PREVIEW_ARCHITECTURE §4.4).
    #[must_use]
    pub fn error_name(self) -> &'static str {
        match self {
            Self::LimitExceeded => "PreviewLimitExceeded",
            Self::UnsupportedInPreview => "UnsupportedInPreview",
            Self::MockNotConfigured => "MockNotConfigured",
            Self::NotFixtureable => "NotFixtureable",
            Self::FixtureInvalid => "FixtureInvalid",
            Self::Runtime => "PreviewRuntimeError",
            Self::Compile => "CompileError",
            Self::InvalidStateOrInput => "InvalidStateOrInput",
        }
    }

    /// The `PREVIEW0x` code.
    #[must_use]
    pub fn code(self) -> &'static str {
        match self {
            Self::LimitExceeded => CODE_LIMIT,
            Self::UnsupportedInPreview => CODE_UNSUPPORTED,
            Self::MockNotConfigured => CODE_MOCK_MISS,
            Self::NotFixtureable => CODE_NOT_FIXTUREABLE,
            Self::FixtureInvalid => CODE_FIXTURE_INVALID,
            Self::Runtime => CODE_RUNTIME,
            Self::Compile => CODE_COMPILE,
            Self::InvalidStateOrInput => CODE_INVALID_INPUT,
        }
    }
}

/// One preview diagnostic (a nexa-diag projection).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewDiagnostic {
    /// Kind (fixes code + error name).
    pub kind: DiagnosticKind,
    /// Human message (stable, includes the offending construct where known).
    pub message: String,
}

impl PreviewDiagnostic {
    /// New diagnostic.
    #[must_use]
    pub fn new(kind: DiagnosticKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// `UnsupportedInPreview` for `construct`.
    #[must_use]
    pub fn unsupported(construct: impl Into<String>) -> Self {
        Self::new(
            DiagnosticKind::UnsupportedInPreview,
            format!(
                "UnsupportedInPreview: {} is outside nexa.preview.subset/v1",
                construct.into()
            ),
        )
    }

    /// `MockNotConfigured` for `call`.
    #[must_use]
    pub fn mock_miss(call: impl Into<String>) -> Self {
        Self::new(
            DiagnosticKind::MockNotConfigured,
            format!(
                "MockNotConfigured: external call `{}` has no declared mock",
                call.into()
            ),
        )
    }

    /// Canonical JSON form (nexa-diag projection).
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::object([
            ("schema", Value::String("nexa.diag/v1".to_string())),
            ("code", Value::String(self.kind.code().to_string())),
            ("error", Value::String(self.kind.error_name().to_string())),
            ("message", Value::String(self.message.clone())),
        ])
    }
}

/// A visual placeholder for a construct the preview did not render
/// (§3.2/§5.3): labelled geometry in the frame and a structured entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
    /// Why the placeholder exists.
    pub kind: DiagnosticKind,
    /// Short label shown in the placeholder box.
    pub label: String,
}

impl Placeholder {
    /// Placeholder for an out-of-subset construct.
    #[must_use]
    pub fn unsupported(construct: &str) -> Self {
        Self {
            kind: DiagnosticKind::UnsupportedInPreview,
            label: format!("[unsupported in preview: {construct}]"),
        }
    }

    /// Placeholder for a limit hit.
    #[must_use]
    pub fn limit(category: &str) -> Self {
        Self {
            kind: DiagnosticKind::LimitExceeded,
            label: format!("[preview limit exceeded: {category}]"),
        }
    }

    /// Placeholder for an evaluation error.
    #[must_use]
    pub fn error(message: &str) -> Self {
        Self {
            kind: DiagnosticKind::Runtime,
            label: format!("[preview error: {message}]"),
        }
    }

    /// Canonical JSON form.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::object([
            ("kind", Value::String(self.kind.error_name().to_string())),
            ("label", Value::String(self.label.clone())),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_named_errors_map_to_stable_codes() {
        assert_eq!(
            DiagnosticKind::LimitExceeded.error_name(),
            "PreviewLimitExceeded"
        );
        assert_eq!(DiagnosticKind::LimitExceeded.code(), "PREVIEW01");
        assert_eq!(
            DiagnosticKind::UnsupportedInPreview.error_name(),
            "UnsupportedInPreview"
        );
        assert_eq!(DiagnosticKind::UnsupportedInPreview.code(), "PREVIEW02");
        assert_eq!(
            DiagnosticKind::MockNotConfigured.error_name(),
            "MockNotConfigured"
        );
        assert_eq!(DiagnosticKind::MockNotConfigured.code(), "PREVIEW03");
    }

    #[test]
    fn diagnostics_serialize_as_nexa_diag_projections() {
        let d = PreviewDiagnostic::unsupported("async fn");
        let json = d.to_value().to_json_string();
        assert!(json.contains("\"schema\":\"nexa.diag/v1\""));
        assert!(json.contains("\"error\":\"UnsupportedInPreview\""));
        assert!(json.contains("async fn"));
    }

    #[test]
    fn placeholders_label_the_gap_visually() {
        let p = Placeholder::unsupported("NavStack");
        assert_eq!(p.label, "[unsupported in preview: NavStack]");
        let l = Placeholder::limit("steps");
        assert!(l.label.contains("steps"));
    }
}
