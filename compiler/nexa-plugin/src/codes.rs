//! Stable diagnostic codes, `PLG*` error subcodes, and structured errors for `nexa-plugin`
//! (`PLUGIN_SECURITY.md §9`, `ADR-0046`).

use std::fmt;

pub use nexa_build::codes::{E0844, E0845, E0846};

/// Structured plugin security diagnostic error carrying both the normative `E0844`–`E0846`
/// error code and the specific `PLG_*` subcode mandated by `PLUGIN_SECURITY.md`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginError {
    /// Normative stable code (`E0844` permission denied, `E0845` limit/trap, `E0846` trust/ABI/revoked/engine).
    pub code: &'static str,
    /// Specific `PLUGIN_SECURITY.md` subcode (e.g. `PLG_PERMISSION_DENIED`, `PLG_FUEL_EXCEEDED`, `PLG_REVOKED`).
    pub plugin_code: &'static str,
    /// Human-readable diagnostic message (secrets MUST already be redacted).
    pub message: String,
    /// Optional target path or identifier associated with this failure.
    pub target: Option<String>,
}

impl PluginError {
    /// Creates a new structured plugin error.
    #[must_use]
    pub fn new(code: &'static str, plugin_code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            plugin_code,
            message: message.into(),
            target: None,
        }
    }

    /// Attaches a target path/identifier to the error.
    #[must_use]
    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    /// Convenience constructor for `E0844` (capability / permission denial).
    #[must_use]
    pub fn permission_denied(plugin_code: &'static str, message: impl Into<String>) -> Self {
        Self::new(E0844, plugin_code, message)
    }

    /// Convenience constructor for `E0845` (resource limit exceeded or sandbox trap).
    #[must_use]
    pub fn limit_exceeded(plugin_code: &'static str, message: impl Into<String>) -> Self {
        Self::new(E0845, plugin_code, message)
    }

    /// Convenience constructor for `E0846` (trust / signature / ABI / WIT / integrity / revocation / engine).
    #[must_use]
    pub fn policy_blocked(plugin_code: &'static str, message: impl Into<String>) -> Self {
        Self::new(E0846, plugin_code, message)
    }

    /// Convenience constructor for `E0846` `PLG_ENGINE_UNAVAILABLE` (honest refusal when Wasmtime/WASI 0.3 is absent).
    #[must_use]
    pub fn engine_unavailable(plugin_code: &'static str, message: impl Into<String>) -> Self {
        Self::new(E0846, plugin_code, message)
    }
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "error[{} / {}]: {}",
            self.code, self.plugin_code, self.message
        )?;
        if let Some(t) = &self.target {
            write!(f, " (target: {t})")?;
        }
        Ok(())
    }
}

impl std::error::Error for PluginError {}
