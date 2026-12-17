//! Runtime profiles: named bundles of resource, logging and security defaults.
//!
//! A profile is a starting point, not a cage: every value it sets can be
//! overridden by the configuration file or by an environment variable. What a
//! profile *cannot* be talked out of are its security invariants (see
//! `enforce`): production and edge refuse to serve plaintext HTTP on a
//! non-loopback address.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use nexa_runtime_core::RuntimeError;

/// Named deployment shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Profile {
    /// Local development: verbose logging, generous limits, loopback by default.
    Development,
    /// Automated tests: minimal logging, tiny pools, ephemeral ports.
    Test,
    /// Production: JSON logs, tight body/timeout limits, TLS required off-loopback.
    Production,
    /// Constrained device: one worker, small queue, tiny body limit, TLS required.
    Edge,
}

impl Profile {
    /// All profiles, in declaration order.
    pub const ALL: [Profile; 4] = [
        Profile::Development,
        Profile::Test,
        Profile::Production,
        Profile::Edge,
    ];

    /// Stable lowercase name.
    pub fn as_str(self) -> &'static str {
        match self {
            Profile::Development => "development",
            Profile::Test => "test",
            Profile::Production => "production",
            Profile::Edge => "edge",
        }
    }

    /// Human-readable intent.
    pub fn description(self) -> &'static str {
        match self {
            Profile::Development => {
                "local development; verbose logs, loopback bind, relaxed limits"
            }
            Profile::Test => "automated tests; quiet logs, one worker, ephemeral ports",
            Profile::Production => "server deployment; JSON logs, tight limits, TLS off-loopback",
            Profile::Edge => "single-node device; one worker, tiny limits, TLS required",
        }
    }

    /// Defaults for this profile.
    pub fn defaults(self) -> ProfileDefaults {
        match self {
            Profile::Development => ProfileDefaults {
                http_workers: 2,
                runtime_workers: 2,
                max_body_bytes: 8 * 1024 * 1024,
                max_connections: 256,
                idle_timeout: Duration::from_secs(60),
                read_timeout: Duration::from_secs(30),
                write_timeout: Duration::from_secs(30),
                shutdown_grace: Duration::from_secs(3),
                db_pool_size: 2,
                log_level: "debug".to_string(),
                log_format: LogFormat::Text,
                access_log: true,
                tls_required: false,
            },
            Profile::Test => ProfileDefaults {
                http_workers: 1,
                runtime_workers: 1,
                max_body_bytes: 1024 * 1024,
                max_connections: 64,
                idle_timeout: Duration::from_secs(5),
                read_timeout: Duration::from_secs(5),
                write_timeout: Duration::from_secs(5),
                shutdown_grace: Duration::from_secs(1),
                db_pool_size: 1,
                log_level: "warn".to_string(),
                log_format: LogFormat::Text,
                access_log: false,
                tls_required: false,
            },
            Profile::Production => ProfileDefaults {
                http_workers: available_parallelism().clamp(2, 4),
                runtime_workers: available_parallelism().clamp(2, 4),
                max_body_bytes: 1024 * 1024,
                max_connections: 1024,
                idle_timeout: Duration::from_secs(15),
                read_timeout: Duration::from_secs(15),
                write_timeout: Duration::from_secs(15),
                shutdown_grace: Duration::from_secs(30),
                db_pool_size: 4,
                log_level: "info".to_string(),
                log_format: LogFormat::Json,
                access_log: true,
                tls_required: false,
            },
            Profile::Edge => ProfileDefaults {
                http_workers: 1,
                runtime_workers: 1,
                max_body_bytes: 256 * 1024,
                max_connections: 32,
                idle_timeout: Duration::from_secs(5),
                read_timeout: Duration::from_secs(10),
                write_timeout: Duration::from_secs(10),
                shutdown_grace: Duration::from_secs(5),
                db_pool_size: 1,
                log_level: "info".to_string(),
                log_format: LogFormat::Json,
                access_log: true,
                tls_required: true,
            },
        }
    }
}

fn available_parallelism() -> usize {
    std::thread::available_parallelism()
        .map(|value| value.get())
        .unwrap_or(1)
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for Profile {
    type Err = RuntimeError;

    fn from_str(text: &str) -> Result<Profile, RuntimeError> {
        match text.trim().to_ascii_lowercase().as_str() {
            "development" | "dev" => Ok(Profile::Development),
            "test" | "testing" => Ok(Profile::Test),
            "production" | "prod" => Ok(Profile::Production),
            "edge" => Ok(Profile::Edge),
            other => Err(RuntimeError::new(
                nexa_runtime_core::ErrorKind::Config,
                format!(
                    "unknown profile `{other}`; expected one of: development, test, production, edge"
                ),
            )),
        }
    }
}

/// Log record shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LogFormat {
    /// One JSON object per line (machine readable).
    #[default]
    Json,
    /// Human-readable single line.
    Text,
}

impl LogFormat {
    /// Stable token.
    pub fn as_str(self) -> &'static str {
        match self {
            LogFormat::Json => "json",
            LogFormat::Text => "text",
        }
    }

    /// Parses the configuration token.
    pub fn parse(text: &str) -> Result<LogFormat, RuntimeError> {
        match text.trim().to_ascii_lowercase().as_str() {
            "json" => Ok(LogFormat::Json),
            "text" | "plain" => Ok(LogFormat::Text),
            other => Err(RuntimeError::new(
                nexa_runtime_core::ErrorKind::Config,
                format!("unknown log format `{other}`; expected json or text"),
            )),
        }
    }
}

/// The concrete default values a profile contributes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileDefaults {
    /// HTTP worker threads.
    pub http_workers: usize,
    /// Async runtime worker threads.
    pub runtime_workers: usize,
    /// Largest accepted request body.
    pub max_body_bytes: usize,
    /// Largest number of queued connections.
    pub max_connections: usize,
    /// Keep-alive idle timeout.
    pub idle_timeout: Duration,
    /// Read deadline.
    pub read_timeout: Duration,
    /// Write deadline.
    pub write_timeout: Duration,
    /// Graceful shutdown budget.
    pub shutdown_grace: Duration,
    /// Database pool size.
    pub db_pool_size: usize,
    /// Log level token.
    pub log_level: String,
    /// Log format.
    pub log_format: LogFormat,
    /// Whether access logging is on.
    pub access_log: bool,
    /// Whether TLS is mandatory *regardless* of the bind address.
    pub tls_required: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_parse_with_aliases_and_reject_unknown_names() {
        assert_eq!("dev".parse::<Profile>().unwrap(), Profile::Development);
        assert_eq!(
            "PRODUCTION".parse::<Profile>().unwrap(),
            Profile::Production
        );
        assert_eq!("edge".parse::<Profile>().unwrap(), Profile::Edge);
        let error = "staging".parse::<Profile>().unwrap_err();
        assert_eq!(error.kind(), nexa_runtime_core::ErrorKind::Config);
        assert!(error.to_string().contains("staging"));
    }

    #[test]
    fn profiles_differ_in_ways_that_matter() {
        let dev = Profile::Development.defaults();
        let prod = Profile::Production.defaults();
        let edge = Profile::Edge.defaults();
        assert!(dev.max_body_bytes > prod.max_body_bytes);
        assert!(prod.max_body_bytes > edge.max_body_bytes);
        assert!(dev.log_format == LogFormat::Text && prod.log_format == LogFormat::Json);
        assert!(dev.access_log, "development logs requests");
        assert!(edge.tls_required);
        assert!(prod.db_pool_size >= dev.db_pool_size);
        assert_eq!(edge.http_workers, 1);
    }

    #[test]
    fn log_format_parses() {
        assert_eq!(LogFormat::parse("json").unwrap(), LogFormat::Json);
        assert_eq!(LogFormat::parse("TEXT").unwrap(), LogFormat::Text);
        assert!(LogFormat::parse("xml").is_err());
    }
}
