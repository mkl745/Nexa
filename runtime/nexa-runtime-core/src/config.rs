//! Runtime configuration.
//!
//! Configuration is a plain value object: immutable after construction, fully
//! validated at build time by [`RuntimeConfig::validate`]. There are no global
//! environment reads in this crate — hosted applications decide where values
//! come from (`nexa-config` in the HTTP layer provides the env loader).

use std::time::Duration;

use crate::error::{ErrorKind, RuntimeError};
use crate::resource::ResourceLimits;

/// Deployment profile the runtime is configured for (ADR-0006).
///
/// The profile is *metadata* at this layer: it selects diagnostics defaults and
/// is reported to observers. Compile-time exclusion of modules is done by Cargo
/// features in `nexa-profile`, not by this enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RuntimeProfile {
    /// Minimal primitives: no async, no networking.
    Core,
    /// Bounded async + networking + backend stack.
    Server,
    /// Mobile embedding profile (Phase 9 owns the real implementation).
    Mobile,
    /// Developer/test profile: extra diagnostics, deterministic defaults.
    Development,
    /// Sandboxed plugin host profile (Phase 7b/11 owns the real implementation).
    Plugin,
}

impl RuntimeProfile {
    /// Stable lowercase token.
    pub fn as_str(self) -> &'static str {
        match self {
            RuntimeProfile::Core => "core",
            RuntimeProfile::Server => "server",
            RuntimeProfile::Mobile => "mobile",
            RuntimeProfile::Development => "development",
            RuntimeProfile::Plugin => "plugin",
        }
    }

    /// Parses a profile name (`core`, `server`, `mobile`, `dev`/`development`, `plugin`).
    pub fn parse(text: &str) -> Result<Self, RuntimeError> {
        match text.trim().to_ascii_lowercase().as_str() {
            "core" | "nxr-core" => Ok(RuntimeProfile::Core),
            "server" | "nxr-server" => Ok(RuntimeProfile::Server),
            "mobile" | "nxr-mobile" => Ok(RuntimeProfile::Mobile),
            "dev" | "development" | "nxr-dev" => Ok(RuntimeProfile::Development),
            "plugin" | "nxr-plugin" => Ok(RuntimeProfile::Plugin),
            other => Err(RuntimeError::new(
                ErrorKind::Config,
                format!(
                    "unknown runtime profile `{other}` (expected core|server|mobile|development|plugin)"
                ),
            )),
        }
    }

    /// Whether verbose runtime diagnostics default to enabled.
    pub fn default_diagnostics(self) -> bool {
        matches!(self, RuntimeProfile::Development)
    }
}

/// Runtime configuration.
#[derive(Debug, Clone)]
pub struct RuntimeConfig {
    /// Human-readable instance name, used in logs and diagnostics.
    pub name: String,
    /// Selected deployment profile.
    pub profile: RuntimeProfile,
    /// Tracked-resource limits (see [`ResourceLimits`]).
    pub resources: ResourceLimits,
    /// Grace period budget for shutdown, applied between module stops and to
    /// drain loops. Zero means "do not wait".
    pub shutdown_grace: Duration,
    /// Enables the extended diagnostics snapshot (module table + metrics).
    pub diagnostics: bool,
    /// Panic policy for runtime worker threads.
    pub panic_policy: PanicPolicy,
}

/// What a runtime worker thread does when a task panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanicPolicy {
    /// Convert the panic into a task failure delivered to the joiner (default).
    Isolate,
    /// Propagate the panic to the process (abort-on-panic style deployments).
    Propagate,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        RuntimeConfig {
            name: "nexa".to_string(),
            profile: RuntimeProfile::Core,
            resources: ResourceLimits::default(),
            shutdown_grace: Duration::from_millis(500),
            diagnostics: false,
            panic_policy: PanicPolicy::Isolate,
        }
    }
}

impl RuntimeConfig {
    /// Builder: sets the instance name.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: sets the profile (and applies its diagnostics default).
    pub fn with_profile(mut self, profile: RuntimeProfile) -> Self {
        self.profile = profile;
        self.diagnostics = profile.default_diagnostics();
        self
    }

    /// Builder: sets resource limits.
    pub fn with_resources(mut self, limits: ResourceLimits) -> Self {
        self.resources = limits;
        self
    }

    /// Builder: sets the shutdown grace budget.
    pub fn with_shutdown_grace(mut self, grace: Duration) -> Self {
        self.shutdown_grace = grace;
        self
    }

    /// Builder: sets the panic policy.
    pub fn with_panic_policy(mut self, policy: PanicPolicy) -> Self {
        self.panic_policy = policy;
        self
    }

    /// Validates the configuration.
    ///
    /// Rejects: empty names, names with control characters, and a zero
    /// resource-limit ceiling (`Some(0)` would make every acquisition fail,
    /// which is always a misconfiguration).
    pub fn validate(&self) -> Result<(), RuntimeError> {
        if self.name.trim().is_empty() {
            return Err(RuntimeError::config("runtime name must not be empty"));
        }
        if self.name.chars().any(|c| c.is_control()) {
            return Err(RuntimeError::config(
                "runtime name must not contain control characters",
            ));
        }
        if self.name.len() > 128 {
            return Err(RuntimeError::config(
                "runtime name must be at most 128 bytes",
            ));
        }
        if self.resources.max_live == Some(0) {
            return Err(RuntimeError::config(
                "resources.max_live must be > 0 when set",
            ));
        }
        if self.resources.max_accounted_bytes == Some(0) {
            return Err(RuntimeError::config(
                "resources.max_accounted_bytes must be > 0 when set",
            ));
        }
        if self.shutdown_grace > Duration::from_secs(600) {
            return Err(RuntimeError::config("shutdown_grace must be at most 600s"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_is_valid() {
        let cfg = RuntimeConfig::default();
        cfg.validate().expect("default config must validate");
        assert_eq!(cfg.profile, RuntimeProfile::Core);
        assert!(!cfg.diagnostics);
    }

    #[test]
    fn empty_name_is_rejected() {
        let err = RuntimeConfig::default()
            .with_name("  ")
            .validate()
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Config);
        assert!(err.message().contains("name"));
    }

    #[test]
    fn control_characters_in_name_are_rejected() {
        let err = RuntimeConfig::default()
            .with_name("a\nb")
            .validate()
            .unwrap_err();
        assert_eq!(err.kind(), ErrorKind::Config);
    }

    #[test]
    fn zero_resource_ceiling_is_rejected() {
        let cfg =
            RuntimeConfig::default().with_resources(ResourceLimits::default().with_max_live(0));
        assert!(cfg.validate().is_err());
    }

    #[test]
    fn profile_parsing_accepts_aliases_and_rejects_unknown() {
        assert_eq!(
            RuntimeProfile::parse("nxr-server").unwrap(),
            RuntimeProfile::Server
        );
        assert_eq!(
            RuntimeProfile::parse("DEV").unwrap(),
            RuntimeProfile::Development
        );
        assert_eq!(RuntimeProfile::parse("plugin").unwrap().as_str(), "plugin");
        assert!(RuntimeProfile::parse("galactic").is_err());
    }

    #[test]
    fn development_profile_enables_diagnostics() {
        let cfg = RuntimeConfig::default().with_profile(RuntimeProfile::Development);
        assert!(cfg.diagnostics);
        assert_eq!(cfg.profile, RuntimeProfile::Development);
    }
}
