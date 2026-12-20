//! Deny-by-default mock providers (PREVIEW_ARCHITECTURE §4.3, ADR-0033 D-3).
//!
//! The default capability set is **deny-all**: in `interpreted` mode every
//! external call is `UnsupportedInPreview`; in `mocked` mode only
//! manifest-declared mocks answer. An unmatched call returns the explicit
//! `MockNotConfigured` error — it never falls through to real I/O.
//!
//! Provider rules (§4.3): `clock` mocks are logical counters (never
//! timestamps); `random` is seeded; `http`/`fs` are declarative response/read
//! tables (the Phase 01 baseline §6 shape); `env` access is only via declared
//! entries and non-mocked variables are rejected (SECURITY_MODEL T6).
//!
//! Manifest schema `nexa.preview.mocks/v1`:
//! `{"schema":"nexa.preview.mocks/v1","calls":{"<symbol>":{"provider":"http",
//! "value":{"GET /x": {...}}}}}`. Calls are identified by the extern symbol
//! name; the argument selects a row of the provider table.

use nexa_http::Value;

use crate::errors::{DiagnosticKind, PreviewDiagnostic};
use crate::limits::{LimitCounters, LimitExceeded};
use crate::provenance::InputRef;

/// Schema identifier of the mock manifest.
pub const MOCKS_SCHEMA: &str = "nexa.preview.mocks/v1";

/// The closed provider set (PREVIEW_ARCHITECTURE §4.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Provider {
    /// Logical counter, never a timestamp.
    Clock,
    /// Seeded deterministic generator.
    Random,
    /// Declarative response table (request string → response).
    Http,
    /// Declarative read table (path → contents).
    Fs,
    /// Declared environment variables (T6: others rejected).
    Env,
}

impl Provider {
    fn parse(name: &str) -> Option<Self> {
        match name {
            "clock" => Some(Self::Clock),
            "random" => Some(Self::Random),
            "http" => Some(Self::Http),
            "fs" => Some(Self::Fs),
            "env" => Some(Self::Env),
            _ => None,
        }
    }

    /// Stable provider name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clock => "clock",
            Self::Random => "random",
            Self::Http => "http",
            Self::Fs => "fs",
            Self::Env => "env",
        }
    }
}

/// One declared mock entry.
#[derive(Clone, Debug, PartialEq)]
pub struct MockEntry {
    /// Extern symbol this entry answers.
    pub symbol: String,
    /// Provider classification.
    pub provider: Provider,
    /// Declarative table (http/fs/env) or `Null` (clock/random).
    pub value: Value,
    /// Seed for `random`.
    pub seed: u64,
}

/// A parsed `nexa.preview.mocks/v1` manifest.
#[derive(Clone, Debug, PartialEq)]
pub struct MockManifest {
    /// Source label for provenance.
    pub label: String,
    /// Declared entries (declaration order preserved).
    pub entries: Vec<MockEntry>,
}

impl MockManifest {
    /// Parse a mock manifest document.
    pub fn parse(label: impl Into<String>, text: &str) -> Result<Self, PreviewDiagnostic> {
        let label = label.into();
        let invalid = |msg: String| {
            PreviewDiagnostic::new(
                DiagnosticKind::InvalidStateOrInput,
                format!("InvalidStateOrInput ({label}): {msg}"),
            )
        };
        let doc = Value::parse(text)
            .map_err(|e| invalid(format!("invalid JSON at byte {}: {}", e.offset, e.message)))?;
        let obj = doc
            .as_object()
            .ok_or_else(|| invalid("mock manifest must be a JSON object".to_string()))?;
        let schema = obj
            .get("schema")
            .and_then(Value::as_str)
            .ok_or_else(|| invalid("missing string field `schema`".to_string()))?;
        if schema != MOCKS_SCHEMA {
            return Err(invalid(format!(
                "schema `{schema}` is not `{MOCKS_SCHEMA}`"
            )));
        }
        let calls = obj
            .get("calls")
            .and_then(Value::as_object)
            .ok_or_else(|| invalid("missing object field `calls`".to_string()))?;
        let mut entries = Vec::new();
        for (symbol, spec) in calls {
            if symbol.is_empty() {
                return Err(invalid("mock symbol must not be empty".to_string()));
            }
            let spec = spec
                .as_object()
                .ok_or_else(|| invalid(format!("mock `{symbol}` must be an object")))?;
            let provider = spec
                .get("provider")
                .and_then(Value::as_str)
                .and_then(Provider::parse)
                .ok_or_else(|| invalid(format!("mock `{symbol}` has unknown provider")))?;
            let value = spec.get("value").cloned().unwrap_or(Value::Null);
            let seed = spec.get("seed").and_then(Value::as_i64).unwrap_or(0) as u64;
            entries.push(MockEntry {
                symbol: symbol.clone(),
                provider,
                value,
                seed,
            });
        }
        Ok(Self { label, entries })
    }

    /// Provenance input ref for the whole manifest.
    #[must_use]
    pub fn input_ref(&self) -> InputRef {
        InputRef::of(
            self.label.clone(),
            self.to_value().to_json_string().as_bytes(),
        )
    }

    fn to_value(&self) -> Value {
        Value::object([
            ("schema", Value::String(MOCKS_SCHEMA.to_string())),
            (
                "calls",
                Value::object(
                    self.entries
                        .iter()
                        .map(|e| {
                            (
                                e.symbol.clone(),
                                Value::object([
                                    ("provider", Value::String(e.provider.as_str().to_string())),
                                    ("value", e.value.clone()),
                                ]),
                            )
                        })
                        .collect::<Vec<_>>(),
                ),
            ),
        ])
    }
}

/// Runtime mock registry: manifest plus deterministic provider state.
#[derive(Clone, Debug)]
pub struct MockRegistry {
    entries: Vec<MockEntry>,
    clock: u64,
    random_state: Vec<(String, u64)>,
}

impl MockRegistry {
    /// Whether any mock is configured (mode selection).
    #[must_use]
    pub fn has_mocks(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Empty registry (deny-all).
    #[must_use]
    pub fn deny_all() -> Self {
        Self {
            entries: Vec::new(),
            clock: 0,
            random_state: Vec::new(),
        }
    }

    /// Registry from a manifest.
    #[must_use]
    pub fn from_manifest(manifest: &MockManifest) -> Self {
        let mut registry = Self::deny_all();
        registry.entries = manifest.entries.clone();
        registry.random_state = manifest
            .entries
            .iter()
            .filter(|e| e.provider == Provider::Random)
            .map(|e| (e.symbol.clone(), e.seed))
            .collect();
        registry
    }

    /// Answer one external call (`symbol` with table key `arg`). Unmatched
    /// calls return `MockNotConfigured`; every call charges the mock-call
    /// budget.
    pub fn call(
        &mut self,
        symbol: &str,
        arg: &str,
        limits: &mut LimitCounters,
    ) -> Result<Value, PreviewDiagnostic> {
        limits.mock_call().map_err(|e: LimitExceeded| {
            PreviewDiagnostic::new(
                DiagnosticKind::LimitExceeded,
                format!(
                    "PreviewLimitExceeded: {} budget {} consumed {}",
                    e.category.as_str(),
                    e.budget,
                    e.consumed
                ),
            )
        })?;
        let Some(entry) = self.entries.iter().find(|e| e.symbol == symbol) else {
            return Err(PreviewDiagnostic::mock_miss(symbol));
        };
        match entry.provider {
            Provider::Clock => {
                self.clock += 1;
                Ok(Value::Number(self.clock as f64))
            }
            Provider::Random => {
                let state = self
                    .random_state
                    .iter_mut()
                    .find(|(s, _)| s == symbol)
                    .map(|(_, st)| {
                        // Deterministic LCG (Knuth MMIX constants).
                        *st = st
                            .wrapping_mul(6_364_136_223_846_793_005)
                            .wrapping_add(1_442_695_040_888_963_407);
                        *st >> 17
                    })
                    .unwrap_or(0);
                Ok(Value::Number(state as f64))
            }
            Provider::Http | Provider::Fs | Provider::Env => entry
                .value
                .get(arg)
                .cloned()
                .ok_or_else(|| PreviewDiagnostic::mock_miss(format!("{symbol}({arg})"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::DEFAULT_BUDGETS;

    fn registry() -> MockRegistry {
        let manifest = MockManifest::parse(
            "mocks.json",
            r#"{"schema":"nexa.preview.mocks/v1","calls":{
                "clock_tick":{"provider":"clock"},
                "rand_next":{"provider":"random","seed":42},
                "http_get":{"provider":"http","value":{"GET /v1/tasks":"[]"}},
                "fs_read":{"provider":"fs","value":{"/config.toml":"mode = \"test\""}},
                "env_var":{"provider":"env","value":{"APP_MODE":"test"}}
            }}"#,
        )
        .unwrap();
        MockRegistry::from_manifest(&manifest)
    }

    #[test]
    fn unmocked_calls_are_denied_by_default() {
        let mut r = MockRegistry::deny_all();
        let mut limits = LimitCounters::new(DEFAULT_BUDGETS);
        let err = r.call("http_get", "GET /x", &mut limits).unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::MockNotConfigured);
        assert!(err.message.contains("http_get"));
    }

    #[test]
    fn declarative_http_and_fs_tables_answer_and_reject_unknown_rows() {
        let mut r = registry();
        let mut limits = LimitCounters::new(DEFAULT_BUDGETS);
        assert_eq!(
            r.call("http_get", "GET /v1/tasks", &mut limits).unwrap(),
            Value::String("[]".into())
        );
        let err = r.call("http_get", "GET /other", &mut limits).unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::MockNotConfigured);
        assert_eq!(
            r.call("fs_read", "/config.toml", &mut limits).unwrap(),
            Value::String("mode = \"test\"".into())
        );
    }

    #[test]
    fn clock_mocks_are_logical_counters_never_timestamps() {
        let mut r = registry();
        let mut limits = LimitCounters::new(DEFAULT_BUDGETS);
        for want in 1..=3 {
            assert_eq!(
                r.call("clock_tick", "", &mut limits).unwrap(),
                Value::Number(want as f64)
            );
        }
    }

    #[test]
    fn random_mocks_are_seeded_and_deterministic() {
        let run = || {
            let mut r = registry();
            let mut limits = LimitCounters::new(DEFAULT_BUDGETS);
            (0..3)
                .map(|_| r.call("rand_next", "", &mut limits).unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn env_rejects_non_mocked_variables_t6() {
        let mut r = registry();
        let mut limits = LimitCounters::new(DEFAULT_BUDGETS);
        assert_eq!(
            r.call("env_var", "APP_MODE", &mut limits).unwrap(),
            Value::String("test".into())
        );
        let err = r.call("env_var", "SECRET", &mut limits).unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::MockNotConfigured);
    }

    #[test]
    fn every_mock_call_charges_the_budget() {
        let mut r = registry();
        let small = crate::limits::Budgets {
            mock_calls: 1,
            ..DEFAULT_BUDGETS
        };
        let mut limits = LimitCounters::new(small);
        assert!(r.call("clock_tick", "", &mut limits).is_ok());
        let err = r.call("clock_tick", "", &mut limits).unwrap_err();
        assert_eq!(err.kind, DiagnosticKind::LimitExceeded);
    }

    #[test]
    fn invalid_manifests_report_invalid_state_or_input() {
        for text in [
            "{}",
            r#"{"schema":"nexa.preview.mocks/v1"}"#,
            r#"{"schema":"nexa.preview.mocks/v1","calls":{"x":{"provider":"gpu"}}}"#,
        ] {
            let err = MockManifest::parse("m.json", text).unwrap_err();
            assert_eq!(err.kind, DiagnosticKind::InvalidStateOrInput);
        }
    }
}
