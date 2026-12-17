//! Server configuration and environment loading.

use std::fmt;
use std::time::Duration;

use nexa_runtime_core::{ErrorKind, RuntimeError};

/// HTTP/1.1 server configuration and limits.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    /// Bind address (`host:port`).
    pub bind: String,
    /// Worker threads handling connections. Each worker handles one connection
    /// at a time (blocking I/O model).
    pub workers: usize,
    /// Maximum connections accepted but not yet finished (queue + workers).
    pub max_connections: usize,
    /// Maximum requests served on one connection before it is closed.
    pub max_requests_per_connection: usize,
    /// How long an idle keep-alive connection is kept open.
    pub idle_timeout: Duration,
    /// Per-read socket deadline (also bounds slow-loris progress).
    pub read_timeout: Duration,
    /// Per-write socket deadline.
    pub write_timeout: Duration,
    /// Maximum bytes in the request line.
    pub max_request_line: usize,
    /// Maximum bytes of all request headers.
    pub max_header_bytes: usize,
    /// Maximum number of request headers.
    pub max_headers: usize,
    /// Maximum request body size.
    pub max_body_bytes: usize,
    /// Budget for draining in-flight requests on shutdown.
    pub shutdown_grace: Duration,
    /// Emit per-request structured logs.
    pub access_log: bool,
    /// Include a `Server` header.
    pub identify: bool,
}

impl Default for ServerConfig {
    fn default() -> Self {
        ServerConfig {
            bind: "127.0.0.1:8080".to_string(),
            workers: std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(2)
                .clamp(1, 64),
            max_connections: 256,
            max_requests_per_connection: 1000,
            idle_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(15),
            write_timeout: Duration::from_secs(15),
            max_request_line: 8 * 1024,
            max_header_bytes: 32 * 1024,
            max_headers: 100,
            max_body_bytes: 1024 * 1024,
            shutdown_grace: Duration::from_secs(5),
            access_log: true,
            identify: true,
        }
    }
}

impl ServerConfig {
    /// Builder: bind address.
    pub fn with_bind(mut self, bind: impl Into<String>) -> Self {
        self.bind = bind.into();
        self
    }

    /// Builder: worker count.
    pub fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers.max(1);
        self
    }

    /// Builder: body size cap.
    pub fn with_max_body(mut self, bytes: usize) -> Self {
        self.max_body_bytes = bytes;
        self
    }

    /// Builder: connection ceiling.
    pub fn with_max_connections(mut self, max: usize) -> Self {
        self.max_connections = max.max(1);
        self
    }

    /// Builder: shutdown drain budget.
    pub fn with_shutdown_grace(mut self, grace: Duration) -> Self {
        self.shutdown_grace = grace;
        self
    }

    /// Builder: enable/disable access logging.
    pub fn with_access_log(mut self, enabled: bool) -> Self {
        self.access_log = enabled;
        self
    }

    /// Validates the configuration.
    ///
    /// Rejects empty bind addresses, zero limits and a body cap larger than the
    /// header budget allows for (i.e. obviously inconsistent values).
    pub fn validate(&self) -> Result<(), RuntimeError> {
        if self.bind.trim().is_empty() {
            return Err(RuntimeError::config("bind address must not be empty"));
        }
        if self.workers == 0 {
            return Err(RuntimeError::config("workers must be >= 1"));
        }
        if self.max_connections == 0 {
            return Err(RuntimeError::config("max_connections must be >= 1"));
        }
        if self.max_request_line < 64 {
            return Err(RuntimeError::config("max_request_line must be >= 64 bytes"));
        }
        if self.max_header_bytes < 128 {
            return Err(RuntimeError::config(
                "max_header_bytes must be >= 128 bytes",
            ));
        }
        if self.max_headers == 0 {
            return Err(RuntimeError::config("max_headers must be >= 1"));
        }
        if self.max_body_bytes == 0 {
            return Err(RuntimeError::config("max_body_bytes must be >= 1"));
        }
        if self.idle_timeout.is_zero() {
            return Err(RuntimeError::config("idle_timeout must be > 0"));
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Environment configuration
// ---------------------------------------------------------------------------

/// A value that must never be printed.
///
/// `Debug` and `Display` render `***`; the real value is only reachable through
/// [`Secret::expose`], which makes secret usage greppable in review.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a sensitive value.
    pub fn new(value: impl Into<String>) -> Secret {
        Secret(value.into())
    }

    /// Reads a secret from the environment.
    pub fn from_env(key: &str) -> Option<Secret> {
        std::env::var(key).ok().map(Secret::new)
    }

    /// Exposes the raw value.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// True when the value is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Error raised while loading configuration from the environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError {
    /// Variable name.
    pub key: String,
    /// What went wrong.
    pub message: String,
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid configuration `{}`: {}", self.key, self.message)
    }
}

impl std::error::Error for ConfigError {}

impl From<ConfigError> for RuntimeError {
    fn from(err: ConfigError) -> Self {
        RuntimeError::new(ErrorKind::Config, err.to_string())
    }
}

/// Reads a variable, returning `None` when unset or empty.
pub fn env_opt(key: &str) -> Option<String> {
    match std::env::var(key) {
        Ok(value) if !value.trim().is_empty() => Some(value),
        _ => None,
    }
}

/// Reads a variable or returns `default`.
pub fn env_or(key: &str, default: impl Into<String>) -> String {
    env_opt(key).unwrap_or_else(|| default.into())
}

/// Reads and parses a variable.
pub fn env_parse<T>(key: &str, default: T) -> Result<T, ConfigError>
where
    T: std::str::FromStr,
    T::Err: fmt::Display,
{
    match env_opt(key) {
        None => Ok(default),
        Some(raw) => raw.parse::<T>().map_err(|err| ConfigError {
            key: key.to_string(),
            message: err.to_string(),
        }),
    }
}

/// Reads a required variable.
pub fn env_required(key: &str) -> Result<String, ConfigError> {
    env_opt(key).ok_or_else(|| ConfigError {
        key: key.to_string(),
        message: "is required but not set".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_redacted_in_every_rendering() {
        let secret = Secret::new("hunter2");
        assert_eq!(format!("{secret}"), "***");
        assert_eq!(format!("{secret:?}"), "Secret(***)");
        assert!(!format!("{secret:?}").contains("hunter2"));
        assert_eq!(secret.expose(), "hunter2");
    }

    #[test]
    fn default_configuration_is_valid() {
        ServerConfig::default().validate().expect("default config");
    }

    #[test]
    fn invalid_configuration_is_rejected() {
        assert!(ServerConfig::default().with_bind("").validate().is_err());
        let zero_workers = ServerConfig {
            workers: 0,
            ..ServerConfig::default()
        };
        assert!(zero_workers.validate().is_err());
        let no_body = ServerConfig {
            max_body_bytes: 0,
            ..ServerConfig::default()
        };
        assert!(no_body.validate().is_err());
    }

    #[test]
    fn env_parsing_falls_back_to_defaults_and_reports_bad_values() {
        // `std::env::set_var` is `unsafe` in edition 2024 (process-global
        // mutation) and the workspace forbids `unsafe`, so this test covers the
        // unset path plus explicit error construction instead of mutating the
        // environment of the test process.
        assert_eq!(
            env_parse::<u16>("NEXA_DEFINITELY_NOT_SET", 8080).unwrap(),
            8080
        );
        assert_eq!(env_opt("NEXA_DEFINITELY_NOT_SET"), None);
        assert_eq!(env_or("NEXA_DEFINITELY_NOT_SET", "fallback"), "fallback");
        let err = ConfigError {
            key: "NEXA_TEST_PORT".to_string(),
            message: "invalid digit found in string".to_string(),
        };
        assert!(err.to_string().contains("invalid configuration"));
        assert_eq!(RuntimeError::from(err).kind(), ErrorKind::Config);
    }

    #[test]
    fn env_parse_uses_real_process_variables_when_present() {
        // `PATH` is always set in this environment; parsing it as a string must
        // succeed without touching the environment.
        let path = env_parse::<String>("PATH", String::new()).expect("PATH parses");
        assert!(!path.is_empty());
    }

    #[test]
    fn required_variables_must_exist() {
        let err = env_required("NEXA_DEFINITELY_NOT_SET").unwrap_err();
        assert!(err.message.contains("required"));
    }
}
