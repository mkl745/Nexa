//! State fixtures: `nexa.ui.state-fixture/v1` (STATE_MODEL §16, OQ-UI-23).
//!
//! The fixture model of STATE_MODEL §16 is `f: member_name → JSON literal`;
//! the encoding of arbitrary types and per-instance selectors remains
//! **OPEN** (OQ-UI-23) and is out of scope for v1 — this loader validates the
//! declared JSON shape and keeps the raw literal per member; typed
//! application against a component's state slots happens in the engine and
//! reports [`crate::errors::DiagnosticKind::NotFixtureable`] for values the
//! v1 JSON codec cannot express.

use nexa_http::Value;

use crate::errors::{DiagnosticKind, PreviewDiagnostic};
use crate::provenance::InputRef;

/// Schema identifier of the fixture file.
pub const FIXTURE_SCHEMA: &str = "nexa.ui.state-fixture/v1";

/// One loaded fixture: one component's state-slot values.
#[derive(Clone, Debug, PartialEq)]
pub struct StateFixture {
    /// Source label (file name) for provenance.
    pub label: String,
    /// Component name the fixture targets.
    pub component: String,
    /// Raw JSON literal per state member name.
    pub states: Vec<(String, Value)>,
}

impl StateFixture {
    /// Parse a `nexa.ui.state-fixture/v1` document. `label` names the source
    /// in provenance and diagnostics.
    pub fn parse(label: impl Into<String>, text: &str) -> Result<Self, PreviewDiagnostic> {
        let label = label.into();
        let invalid = |msg: String| {
            PreviewDiagnostic::new(
                DiagnosticKind::FixtureInvalid,
                format!("FixtureInvalid ({label}): {msg}"),
            )
        };
        let doc = Value::parse(text)
            .map_err(|e| invalid(format!("invalid JSON at byte {}: {}", e.offset, e.message)))?;
        let obj = doc
            .as_object()
            .ok_or_else(|| invalid("fixture must be a JSON object".to_string()))?;
        let schema = obj
            .get("schema")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("missing string field `schema`".to_string()))?;
        if schema != FIXTURE_SCHEMA {
            return Err(invalid(format!(
                "schema `{schema}` is not `{FIXTURE_SCHEMA}`"
            )));
        }
        let component = obj
            .get("component")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("missing string field `component`".to_string()))?;
        if component.is_empty() {
            return Err(invalid("`component` must not be empty".to_string()));
        }
        let states = obj
            .get("states")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("missing object field `states`".to_string()))?;
        let states = states
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect::<Vec<_>>();
        Ok(Self {
            label,
            component: component.to_string(),
            states,
        })
    }

    /// The value declared for `member`, if any.
    #[must_use]
    pub fn get(&self, member: &str) -> Option<&Value> {
        self.states
            .iter()
            .find(|(k, _)| k == member)
            .map(|(_, v)| v)
    }

    /// Provenance input ref (label + digest of the parsed canonical form).
    #[must_use]
    pub fn input_ref(&self) -> InputRef {
        InputRef::of(
            self.label.clone(),
            self.to_value().to_json_string().as_bytes(),
        )
    }

    /// Canonical JSON form.
    #[must_use]
    pub fn to_value(&self) -> Value {
        Value::object([
            ("schema", Value::String(FIXTURE_SCHEMA.to_string())),
            ("component", Value::String(self.component.clone())),
            (
                "states",
                Value::object(
                    self.states
                        .iter()
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect::<Vec<_>>(),
                ),
            ),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_v1_fixture_loads_component_and_states() {
        let f = StateFixture::parse(
            "counter.json",
            r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{"initial":10,"label":"count"}}"#,
        )
        .unwrap();
        assert_eq!(f.component, "Counter");
        assert_eq!(f.get("initial"), Some(&Value::Number(10.0)));
        assert_eq!(f.get("label"), Some(&Value::String("count".into())));
        assert_eq!(f.get("missing"), None);
    }

    #[test]
    fn invalid_fixtures_report_fixture_invalid_not_silence() {
        let cases = [
            ("{}", "missing string field `schema`"),
            (
                r#"{"schema":"nexa.ui.state-fixture/v2","component":"C","states":{}}"#,
                "is not",
            ),
            (
                r#"{"schema":"nexa.ui.state-fixture/v1","states":{}}"#,
                "component",
            ),
            (
                r#"{"schema":"nexa.ui.state-fixture/v1","component":"C"}"#,
                "states",
            ),
            ("not json", "invalid JSON"),
        ];
        for (text, want) in cases {
            let err = StateFixture::parse("f.json", text).unwrap_err();
            assert_eq!(err.kind, DiagnosticKind::FixtureInvalid);
            assert!(
                err.message.contains(want),
                "message {:?} should contain {want:?}",
                err.message
            );
        }
    }

    #[test]
    fn the_fixture_carries_a_digest_input_ref() {
        let f = StateFixture::parse(
            "counter.json",
            r#"{"schema":"nexa.ui.state-fixture/v1","component":"Counter","states":{}}"#,
        )
        .unwrap();
        let r = f.input_ref();
        assert_eq!(r.label, "counter.json");
        assert!(r.digest.starts_with("sha256:"));
    }
}
