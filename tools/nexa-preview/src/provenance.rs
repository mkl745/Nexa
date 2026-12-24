//! `nexa.preview.provenance/v1` — the mandatory labelling envelope
//! (PREVIEW_ARCHITECTURE §4.2, ADR-0031).
//!
//! Every preview artifact carries exactly one mode from the closed taxonomy
//! and renders its badge; `interpreted`/`mocked` outputs carry the
//! `SIMULATED PREVIEW` badge and list their fixture/mock inputs.

use nexa_http::Value;

use crate::digest::digest_hex;

/// Schema identifier of the provenance envelope.
pub const PROVENANCE_SCHEMA: &str = "nexa.preview.provenance/v1";

/// The closed mode taxonomy (ADR-0031 D-1). Exactly one mode per artifact.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Diagnostics/structure/lints only — no behavioral claim.
    StaticAnalysis,
    /// Bounded MIR interpreter with deny-all capabilities.
    Interpreted,
    /// Bounded MIR interpreter with declared fixtures/mocks.
    Mocked,
    /// Real native execution in a preview harness (not sandboxed against
    /// hostile code; not device verification).
    Native,
    /// Production runtime behavior — the reference, not a preview.
    Production,
}

impl Mode {
    /// Machine-readable mode name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::StaticAnalysis => "static-analysis",
            Self::Interpreted => "interpreted",
            Self::Mocked => "mocked",
            Self::Native => "native",
            Self::Production => "production",
        }
    }

    /// The human badge every artifact must render (ADR-0031 D-3).
    #[must_use]
    pub fn badge(self) -> &'static str {
        match self {
            Self::StaticAnalysis => "STATIC ANALYSIS",
            Self::Interpreted | Self::Mocked => "SIMULATED PREVIEW",
            Self::Native => "NATIVE PREVIEW — real execution, not device verification",
            Self::Production => "",
        }
    }

    /// Whether this mode may carry preview labels at all.
    #[must_use]
    pub fn is_preview(self) -> bool {
        !matches!(self, Self::Production)
    }
}

/// One listed fixture or mock input (digest-identified).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputRef {
    /// File name or provider label.
    pub label: String,
    /// `sha256:<hex>` digest of the declared input.
    pub digest: String,
}

impl InputRef {
    /// Build an input ref from arbitrary bytes.
    #[must_use]
    pub fn of(label: impl Into<String>, bytes: &[u8]) -> Self {
        Self {
            label: label.into(),
            digest: format!("sha256:{}", digest_hex(bytes)),
        }
    }

    fn to_value(&self) -> Value {
        Value::object([
            ("file", Value::String(self.label.clone())),
            ("digest", Value::String(self.digest.clone())),
        ])
    }
}

/// The `nexa.preview.provenance/v1` envelope (ADR-0031 D-2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provenance {
    /// The producing mode (closed taxonomy).
    pub mode: Mode,
    /// Aspects that are simulated in this output (PREVIEW_ARCHITECTURE §3.2).
    pub simulated_aspects: Vec<String>,
    /// Constructs evaluated in preview whose native execution is unavailable
    /// (ADR-0031 D-5; e.g. async before async codegen).
    pub execution_divergences: Vec<String>,
    /// Applied state fixtures.
    pub fixture_inputs: Vec<InputRef>,
    /// Applied mocks (per provider).
    pub mock_inputs: Vec<InputRef>,
    /// Active deterministic limits profile.
    pub limits_profile: Vec<(String, u64)>,
    /// Engine/data-model versions that fix output identity.
    pub engine_versions: Vec<(String, String)>,
    /// Viewport width in dp.
    pub viewport_width: u32,
    /// Viewport height in dp.
    pub viewport_height: u32,
    /// Inline direction.
    pub dir: String,
    /// `sha256:<hex>` over all determinism inputs (PREVIEW_ARCHITECTURE §6.3).
    pub determinism_key: String,
    /// True when evaluation stopped early (limit/error).
    pub incomplete: bool,
    /// Limit detail when `incomplete` was caused by a budget (`category`,
    /// `budget`, `consumed`).
    pub limit: Option<(String, u64, u64)>,
}

impl Provenance {
    /// New envelope for `mode` with the standard simulated-aspect set of the
    /// simulated modes.
    #[must_use]
    pub fn new(mode: Mode) -> Self {
        let simulated_aspects = if matches!(mode, Mode::Interpreted | Mode::Mocked) {
            ["input", "scheduling", "platform-io", "error-boundaries"]
                .iter()
                .map(|s| (*s).to_string())
                .collect()
        } else {
            Vec::new()
        };
        Self {
            mode,
            simulated_aspects,
            execution_divergences: Vec::new(),
            fixture_inputs: Vec::new(),
            mock_inputs: Vec::new(),
            limits_profile: Vec::new(),
            engine_versions: Vec::new(),
            viewport_width: 0,
            viewport_height: 0,
            dir: "ltr".to_string(),
            determinism_key: String::new(),
            incomplete: false,
            limit: None,
        }
    }

    /// Canonical JSON form. Key order is fixed (insertion order below), so
    /// serialization is byte-deterministic.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let limits = Value::object(
            self.limits_profile
                .iter()
                .map(|(k, v)| (k.clone(), Value::Number(*v as f64))),
        );
        let versions = Value::object(
            self.engine_versions
                .iter()
                .map(|(k, v)| (k.clone(), Value::String(v.clone()))),
        );
        let limit = match &self.limit {
            Some((cat, budget, consumed)) => Value::object([
                ("category", Value::String(cat.clone())),
                ("budget", Value::Number(*budget as f64)),
                ("consumed", Value::Number(*consumed as f64)),
            ]),
            None => Value::Null,
        };
        Value::object([
            ("schema", Value::String(PROVENANCE_SCHEMA.to_string())),
            ("mode", Value::String(self.mode.as_str().to_string())),
            ("badge", Value::String(self.mode.badge().to_string())),
            (
                "simulated_aspects",
                Value::array(
                    self.simulated_aspects
                        .iter()
                        .map(|s| Value::String(s.clone()))
                        .collect(),
                ),
            ),
            (
                "execution_divergences",
                Value::array(
                    self.execution_divergences
                        .iter()
                        .map(|s| Value::String(s.clone()))
                        .collect(),
                ),
            ),
            (
                "fixture_inputs",
                Value::array(self.fixture_inputs.iter().map(InputRef::to_value).collect()),
            ),
            (
                "mock_inputs",
                Value::array(self.mock_inputs.iter().map(InputRef::to_value).collect()),
            ),
            ("limits_profile", limits),
            ("engine_versions", versions),
            (
                "viewport",
                Value::object([
                    ("width", Value::Number(self.viewport_width as f64)),
                    ("height", Value::Number(self.viewport_height as f64)),
                    ("dir", Value::String(self.dir.clone())),
                ]),
            ),
            (
                "determinism_key",
                Value::String(self.determinism_key.clone()),
            ),
            ("incomplete", Value::Bool(self.incomplete)),
            ("limit", limit),
        ])
    }

    /// Canonical JSON string.
    #[must_use]
    pub fn to_json_string(&self) -> String {
        self.to_value().to_json_string()
    }

    /// Compute and store the determinism key over `inputs` (the canonical
    /// digest input prepared by the engine: source bytes, fixtures, mocks,
    /// mode, limits, versions, viewport, theme, ticks).
    pub fn seal(&mut self, determinism_inputs: &[u8]) {
        self.determinism_key = format!("sha256:{}", digest_hex(determinism_inputs));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_carries_the_expected_badge_and_label() {
        for mode in [
            Mode::StaticAnalysis,
            Mode::Interpreted,
            Mode::Mocked,
            Mode::Native,
            Mode::Production,
        ] {
            let p = Provenance::new(mode);
            let json = p.to_json_string();
            assert!(json.contains(&format!("\"mode\":\"{}\"", mode.as_str())));
            let badge_json = format!("\"badge\":\"{}\"", mode.badge());
            assert!(json.contains(&badge_json), "missing {badge_json} in {json}");
        }
        assert_eq!(Mode::Interpreted.badge(), "SIMULATED PREVIEW");
        assert_eq!(Mode::Mocked.badge(), "SIMULATED PREVIEW");
        assert!(Mode::Native.badge().contains("not device verification"));
    }

    #[test]
    fn simulated_modes_list_simulated_aspects_and_real_modes_do_not() {
        for mode in [Mode::Interpreted, Mode::Mocked] {
            let p = Provenance::new(mode);
            assert!(p.simulated_aspects.iter().any(|a| a == "input"));
            assert!(p.simulated_aspects.iter().any(|a| a == "platform-io"));
        }
        let native = Provenance::new(Mode::Native);
        assert!(native.simulated_aspects.is_empty());
    }

    #[test]
    fn the_envelope_serializes_byte_identically_across_calls() {
        let mut p = Provenance::new(Mode::Mocked);
        p.fixture_inputs
            .push(InputRef::of("fixtures/counter.json", b"{}"));
        p.mock_inputs.push(InputRef::of("http", b"2"));
        p.limits_profile.push(("steps".into(), 10_000_000));
        p.engine_versions
            .push(("metrics_id".into(), "nexa-latin-stub/v1".into()));
        p.seal(b"determinism-inputs");
        let a = p.to_json_string();
        let b = p.to_json_string();
        assert_eq!(a, b);
        assert!(a.contains("\"determinism_key\":\"sha256:"));
        assert!(a.contains("nexa.preview.provenance/v1"));
    }

    #[test]
    fn incomplete_outputs_carry_limit_detail() {
        let mut p = Provenance::new(Mode::Interpreted);
        p.incomplete = true;
        p.limit = Some(("steps".into(), 100, 100));
        let json = p.to_json_string();
        assert!(json.contains("\"incomplete\":true"));
        assert!(json.contains("\"category\":\"steps\""));
    }
}
