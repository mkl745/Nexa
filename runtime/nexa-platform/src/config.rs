//! Layered configuration: profile defaults → configuration file → environment.
//!
//! Rules that are enforced (and tested):
//!
//! * Unknown keys are errors, at every level. A typo silently reverting to a
//!   default is how production runs with development limits.
//! * Credentials are never read from the file. A key such as `db.password` is
//!   rejected with a message that says where credentials belong (environment).
//! * The environment wins over the file, the file wins over the profile.
//! * `production` and `edge` refuse to serve plaintext HTTP on a non-loopback
//!   address; `edge` requires TLS unconditionally.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use nexa_http::json::Value;
use nexa_runtime_core::{ErrorKind, RuntimeError};

use crate::profile::{LogFormat, Profile};

fn config_error(message: impl Into<String>) -> RuntimeError {
    RuntimeError::new(ErrorKind::Config, message)
}

/// Which modules are enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModuleSet {
    /// HTTP server (and its worker pool).
    pub http: bool,
    /// Database adapter (pool + migrations).
    pub db: bool,
}

impl ModuleSet {
    /// Names of the enabled modules, in start order.
    pub fn enabled(self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.db {
            names.push("db");
        }
        if self.http {
            names.push("http");
        }
        names
    }
}

/// HTTP settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpSettings {
    /// Bind address.
    pub bind: String,
    /// Worker threads.
    pub workers: usize,
    /// Largest accepted body.
    pub max_body_bytes: usize,
    /// Largest queued connection count.
    pub max_connections: usize,
    /// Keep-alive idle timeout.
    pub idle_timeout: Duration,
    /// Read deadline.
    pub read_timeout: Duration,
    /// Write deadline.
    pub write_timeout: Duration,
    /// Shutdown budget.
    pub shutdown_grace: Duration,
    /// Access logging.
    pub access_log: bool,
}

/// Async runtime settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSettings {
    /// Worker threads for the async runtime.
    pub workers: usize,
}

/// Database settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbSettings {
    /// Whether the adapter runs at all.
    pub enabled: bool,
    /// SQLite file path (`:memory:` allowed).
    pub path: String,
    /// Pool size.
    pub pool_size: usize,
    /// WAL journaling.
    pub wal: bool,
}

/// Logging settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogSettings {
    /// Level token (debug/info/warn/error).
    pub level: String,
    /// Record shape.
    pub format: LogFormat,
}

/// TLS settings. Paths only: no key material and no passphrase ever lives in the
/// configuration file (see `PackagingPlan` for how secrets are supplied).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TlsSettings {
    /// Whether TLS termination is requested.
    pub enabled: bool,
    /// PEM certificate chain path.
    pub cert: Option<PathBuf>,
    /// PEM private key path.
    pub key: Option<PathBuf>,
}

/// The fully resolved configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformConfig {
    /// Selected profile.
    pub profile: Profile,
    /// HTTP settings.
    pub http: HttpSettings,
    /// Async runtime settings.
    pub runtime: RuntimeSettings,
    /// Database settings.
    pub db: DbSettings,
    /// Logging settings.
    pub log: LogSettings,
    /// TLS settings.
    pub tls: TlsSettings,
    /// Enabled modules.
    pub modules: ModuleSet,
    /// Where the values came from (for the startup log).
    pub sources: ConfigSources,
}

/// Provenance of the configuration, reported at startup.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConfigSources {
    /// Configuration file, when one was loaded.
    pub file: Option<PathBuf>,
    /// Environment keys that overrode something, sorted.
    pub env_overrides: Vec<String>,
}

impl PlatformConfig {
    /// Profile defaults with no file and no environment.
    pub fn for_profile(profile: Profile) -> PlatformConfig {
        let defaults = profile.defaults();
        PlatformConfig {
            profile,
            http: HttpSettings {
                bind: if profile == Profile::Test {
                    "127.0.0.1:0".to_string()
                } else {
                    "127.0.0.1:8080".to_string()
                },
                workers: defaults.http_workers,
                max_body_bytes: defaults.max_body_bytes,
                max_connections: defaults.max_connections,
                idle_timeout: defaults.idle_timeout,
                read_timeout: defaults.read_timeout,
                write_timeout: defaults.write_timeout,
                shutdown_grace: defaults.shutdown_grace,
                access_log: defaults.access_log,
            },
            runtime: RuntimeSettings {
                workers: defaults.runtime_workers,
            },
            db: DbSettings {
                enabled: true,
                path: "./nexa.db".to_string(),
                pool_size: defaults.db_pool_size,
                wal: true,
            },
            log: LogSettings {
                level: defaults.log_level,
                format: defaults.log_format,
            },
            tls: TlsSettings::default(),
            modules: ModuleSet {
                http: true,
                db: true,
            },
            sources: ConfigSources::default(),
        }
    }

    /// True when the bind address is a loopback address.
    pub fn binds_loopback(&self) -> bool {
        let bind = self
            .http
            .bind
            .rsplit_once(':')
            .map(|(host, _)| host)
            .unwrap_or("");
        matches!(bind, "127.0.0.1" | "localhost" | "[::1]" | "::1")
    }

    /// Security and sanity invariants that survive every override.
    pub fn validate(&self) -> Result<(), RuntimeError> {
        if self.http.workers == 0 || self.http.workers > 512 {
            return Err(config_error(format!(
                "http.workers must be between 1 and 512 (got {})",
                self.http.workers
            )));
        }
        if self.runtime.workers == 0 || self.runtime.workers > 512 {
            return Err(config_error(format!(
                "runtime.workers must be between 1 and 512 (got {})",
                self.runtime.workers
            )));
        }
        if self.http.max_body_bytes == 0 {
            return Err(config_error(
                "http.max_body_bytes must be greater than zero",
            ));
        }
        if self.http.max_connections == 0 {
            return Err(config_error(
                "http.max_connections must be greater than zero",
            ));
        }
        if self.http.bind.trim().is_empty() {
            return Err(config_error("http.bind must not be empty"));
        }
        if !self.http.bind.contains(':') {
            return Err(config_error(format!(
                "http.bind must be host:port (got `{}`)",
                self.http.bind
            )));
        }
        if !matches!(self.log.level.as_str(), "debug" | "info" | "warn" | "error") {
            return Err(config_error(format!(
                "log.level must be debug, info, warn or error (got `{}`)",
                self.log.level
            )));
        }
        if !self.modules.http && !self.modules.db {
            return Err(config_error(
                "at least one module must be enabled (modules.http / modules.db)",
            ));
        }
        if self.modules.db {
            if self.db.path.trim().is_empty() {
                return Err(config_error(
                    "db.path must not be empty when the db module is enabled",
                ));
            }
            if self.db.pool_size == 0 || self.db.pool_size > 64 {
                return Err(config_error(format!(
                    "db.pool_size must be between 1 and 64 (got {})",
                    self.db.pool_size
                )));
            }
        }
        if self.modules.http {
            let defaults = self.profile.defaults();
            let plaintext_off_loopback =
                !self.binds_loopback() && !self.tls.enabled && self.profile != Profile::Test;
            if plaintext_off_loopback {
                return Err(config_error(format!(
                    "profile `{}` refuses to serve plaintext HTTP on `{}`; \
                     enable tls or bind a loopback address",
                    self.profile, self.http.bind
                )));
            }
            if defaults.tls_required && !self.tls.enabled {
                return Err(config_error(format!(
                    "profile `{}` requires TLS; set tls.enabled, tls.cert and tls.key",
                    self.profile
                )));
            }
        }
        if self.tls.enabled {
            let cert = self
                .tls
                .cert
                .as_ref()
                .ok_or_else(|| config_error("tls.cert is required when tls.enabled is true"))?;
            let key = self
                .tls
                .key
                .as_ref()
                .ok_or_else(|| config_error("tls.key is required when tls.enabled is true"))?;
            if !cert.exists() {
                return Err(config_error(format!(
                    "tls.cert `{}` does not exist",
                    cert.display()
                )));
            }
            if !key.exists() {
                return Err(config_error(format!(
                    "tls.key `{}` does not exist",
                    key.display()
                )));
            }
        }
        Ok(())
    }

    /// Effective HTTP server settings.
    pub fn server_config(&self) -> nexa_http::ServerConfig {
        let mut server = nexa_http::ServerConfig::default()
            .with_bind(self.http.bind.clone())
            .with_workers(self.http.workers)
            .with_max_body(self.http.max_body_bytes)
            .with_max_connections(self.http.max_connections)
            .with_shutdown_grace(self.http.shutdown_grace)
            .with_access_log(self.http.access_log);
        server.idle_timeout = self.http.idle_timeout;
        server.read_timeout = self.http.read_timeout;
        server.write_timeout = self.http.write_timeout;
        server
    }

    /// Database configuration.
    pub fn db_config(&self) -> nexa_db::DbConfig {
        if self.db.path == ":memory:" {
            return nexa_db::DbConfig::memory();
        }
        nexa_db::DbConfig {
            wal: self.db.wal,
            ..nexa_db::DbConfig::file(self.db.path.clone())
        }
    }

    /// Stable fingerprint of the effective (non-secret) configuration.
    ///
    /// FNV-1a over a canonical rendering: equal fingerprints mean equal
    /// configuration, which is what a deployment diff needs.
    pub fn fingerprint(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self.canonical().bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x1000_0000_01b3);
        }
        format!("{hash:016x}")
    }

    /// Canonical `key=value` rendering, sorted, one per line.
    pub fn canonical(&self) -> String {
        let mut entries: BTreeMap<String, String> = BTreeMap::new();
        entries.insert("profile".into(), self.profile.to_string());
        entries.insert("http.bind".into(), self.http.bind.clone());
        entries.insert("http.workers".into(), self.http.workers.to_string());
        entries.insert(
            "http.max_body_bytes".into(),
            self.http.max_body_bytes.to_string(),
        );
        entries.insert(
            "http.max_connections".into(),
            self.http.max_connections.to_string(),
        );
        entries.insert(
            "http.idle_ms".into(),
            self.http.idle_timeout.as_millis().to_string(),
        );
        entries.insert(
            "http.shutdown_ms".into(),
            self.http.shutdown_grace.as_millis().to_string(),
        );
        entries.insert("http.access_log".into(), self.http.access_log.to_string());
        entries.insert("runtime.workers".into(), self.runtime.workers.to_string());
        entries.insert("db.enabled".into(), self.db.enabled.to_string());
        entries.insert("db.path".into(), self.db.path.clone());
        entries.insert("db.pool_size".into(), self.db.pool_size.to_string());
        entries.insert("log.level".into(), self.log.level.clone());
        entries.insert("log.format".into(), self.log.format.as_str().to_string());
        entries.insert("tls.enabled".into(), self.tls.enabled.to_string());
        entries.insert(
            "tls.cert".into(),
            self.tls
                .cert
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
        );
        entries.insert("modules".into(), self.modules.enabled().join(","));
        entries
            .into_iter()
            .map(|(key, value)| format!("{key}={value}\n"))
            .collect()
    }
}

// ---------------------------------------------------------------------------
// Loading
// ---------------------------------------------------------------------------

/// Builder for [`PlatformConfig`].
#[derive(Debug, Clone, Default)]
pub struct ConfigLoader {
    profile: Option<Profile>,
    file: Option<(Option<PathBuf>, String)>,
    env: BTreeMap<String, String>,
}

impl ConfigLoader {
    /// Empty loader (development defaults, no environment).
    pub fn new() -> ConfigLoader {
        ConfigLoader::default()
    }

    /// Loader reading `env`.
    pub fn with_env(env: impl IntoIterator<Item = (String, String)>) -> ConfigLoader {
        ConfigLoader {
            env: env.into_iter().collect(),
            ..ConfigLoader::default()
        }
    }

    /// Forces a profile (overrides `NEXA_PROFILE` and the file).
    pub fn profile(mut self, profile: Profile) -> ConfigLoader {
        self.profile = Some(profile);
        self
    }

    /// Loads a JSON configuration file.
    pub fn file(mut self, path: impl AsRef<Path>) -> Result<ConfigLoader, RuntimeError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|error| {
            config_error(format!(
                "cannot read configuration `{}`: {error}",
                path.display()
            ))
        })?;
        self.file = Some((Some(path.to_path_buf()), text));
        Ok(self)
    }

    /// Chainable form of [`ConfigLoader::from_json`], for use after `with_env`.
    pub fn json(mut self, text: impl Into<String>) -> ConfigLoader {
        self.file = Some((None, text.into()));
        self
    }

    /// Loads configuration from an inline document (tests, embedded defaults).
    pub fn from_json(text: impl Into<String>) -> ConfigLoader {
        ConfigLoader {
            file: Some((None, text.into())),
            ..ConfigLoader::default()
        }
    }

    /// Resolves the layers.
    pub fn build(self) -> Result<PlatformConfig, RuntimeError> {
        let document = match &self.file {
            Some((origin, text)) => Some(parse_document(text, origin.as_deref())?),
            None => None,
        };

        let profile = self
            .profile
            .or_else(|| {
                self.env
                    .get("NEXA_PROFILE")
                    .and_then(|value| value.parse().ok())
            })
            .or(document.as_ref().and_then(|document| document.profile))
            .unwrap_or(Profile::Development);

        let mut config = PlatformConfig::for_profile(profile);
        let mut overrides = Vec::new();

        if let Some(document) = &document {
            document.apply(&mut config)?;
        }
        config.profile = profile;

        // Environment overrides, applied last.
        {
            let mut take = |key: &str| -> Option<String> {
                let value = self.env.get(key)?.clone();
                overrides.push(format!("{key}={}", redact_if_secret(key, &value)));
                Some(value)
            };
            if let Some(value) = take("NEXA_HTTP_BIND") {
                config.http.bind = value;
            }
            if let Some(value) = take("NEXA_HTTP_WORKERS") {
                config.http.workers = parse_usize(&value, "NEXA_HTTP_WORKERS")?;
            }
            if let Some(value) = take("NEXA_HTTP_MAX_BODY_BYTES") {
                config.http.max_body_bytes = parse_usize(&value, "NEXA_HTTP_MAX_BODY_BYTES")?;
            }
            if let Some(value) = take("NEXA_HTTP_ACCESS_LOG") {
                config.http.access_log = parse_bool(&value, "NEXA_HTTP_ACCESS_LOG")?;
            }
            if let Some(value) = take("NEXA_RUNTIME_WORKERS") {
                config.runtime.workers = parse_usize(&value, "NEXA_RUNTIME_WORKERS")?;
            }
            if let Some(value) = take("NEXA_DB_PATH") {
                config.db.path = value;
            }
            if let Some(value) = take("NEXA_DB_POOL_SIZE") {
                config.db.pool_size = parse_usize(&value, "NEXA_DB_POOL_SIZE")?;
            }
            if let Some(value) = take("NEXA_DB_ENABLED") {
                config.db.enabled = parse_bool(&value, "NEXA_DB_ENABLED")?;
            }
            if let Some(value) = take("NEXA_LOG_LEVEL") {
                config.log.level = value.to_ascii_lowercase();
            }
            if let Some(value) = take("NEXA_LOG_FORMAT") {
                config.log.format = LogFormat::parse(&value)?;
            }
            if let Some(value) = take("NEXA_TLS_ENABLED") {
                config.tls.enabled = parse_bool(&value, "NEXA_TLS_ENABLED")?;
            }
            if let Some(value) = take("NEXA_TLS_CERT") {
                config.tls.cert = Some(PathBuf::from(value));
            }
            if let Some(value) = take("NEXA_TLS_KEY") {
                config.tls.key = Some(PathBuf::from(value));
            }
        }

        config.modules.db = config.modules.db && config.db.enabled;
        config.sources = ConfigSources {
            file: self.file.as_ref().and_then(|(origin, _)| origin.clone()),
            env_overrides: overrides,
        };
        config.validate()?;
        Ok(config)
    }
}

/// Secrets must never be echoed by a log line.
fn redact_if_secret(key: &str, value: &str) -> String {
    let lower = key.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("secret") || lower.contains("token") {
        "***".to_string()
    } else {
        value.to_string()
    }
}

fn parse_usize(value: &str, key: &str) -> Result<usize, RuntimeError> {
    value.trim().parse().map_err(|_| {
        config_error(format!(
            "{key} expects a non-negative integer, got `{value}`"
        ))
    })
}

fn parse_bool(value: &str, key: &str) -> Result<bool, RuntimeError> {
    match value.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Ok(true),
        "0" | "false" | "no" | "off" => Ok(false),
        other => Err(config_error(format!(
            "{key} expects a boolean, got `{other}`"
        ))),
    }
}

// ---------------------------------------------------------------------------
// Document parsing
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct Document {
    profile: Option<Profile>,
    http_bind: Option<String>,
    http_workers: Option<usize>,
    http_max_body_bytes: Option<usize>,
    http_max_connections: Option<usize>,
    http_idle_ms: Option<u64>,
    http_read_ms: Option<u64>,
    http_write_ms: Option<u64>,
    http_shutdown_ms: Option<u64>,
    http_access_log: Option<bool>,
    runtime_workers: Option<usize>,
    db_enabled: Option<bool>,
    db_path: Option<String>,
    db_pool_size: Option<usize>,
    db_wal: Option<bool>,
    log_level: Option<String>,
    log_format: Option<LogFormat>,
    tls_enabled: Option<bool>,
    tls_cert: Option<PathBuf>,
    tls_key: Option<PathBuf>,
    modules_http: Option<bool>,
    modules_db: Option<bool>,
}

fn parse_document(text: &str, origin: Option<&Path>) -> Result<Document, RuntimeError> {
    let root = Value::parse(text).map_err(|error| {
        config_error(format!(
            "configuration{} is not valid JSON: {error}",
            origin
                .map(|p| format!(" `{}`", p.display()))
                .unwrap_or_default()
        ))
    })?;
    let object = root
        .as_object()
        .ok_or_else(|| config_error("configuration root must be a JSON object".to_string()))?;

    let mut document = Document::default();
    let allowed = ["profile", "http", "runtime", "db", "log", "tls", "modules"];
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(unknown_key(key, &allowed, ""));
        }
    }

    if let Some(value) = root.get("profile") {
        let text = value
            .as_str()
            .ok_or_else(|| config_error("profile must be a string"))?;
        document.profile = Some(text.parse()?);
    }

    if let Some(section) = root.get("http") {
        let allowed = [
            "bind",
            "workers",
            "max_body_bytes",
            "max_connections",
            "idle_ms",
            "read_ms",
            "write_ms",
            "shutdown_ms",
            "access_log",
        ];
        let fields = section_object(section, "http", &allowed)?;
        document.http_bind = optional_string(fields, "http.bind")?;
        document.http_workers = optional_usize(fields, "http.workers")?;
        document.http_max_body_bytes = optional_usize(fields, "http.max_body_bytes")?;
        document.http_max_connections = optional_usize(fields, "http.max_connections")?;
        document.http_idle_ms = optional_u64(fields, "http.idle_ms")?;
        document.http_read_ms = optional_u64(fields, "http.read_ms")?;
        document.http_write_ms = optional_u64(fields, "http.write_ms")?;
        document.http_shutdown_ms = optional_u64(fields, "http.shutdown_ms")?;
        document.http_access_log = optional_bool(fields, "http.access_log")?;
    }

    if let Some(section) = root.get("runtime") {
        let allowed = ["workers"];
        let fields = section_object(section, "runtime", &allowed)?;
        document.runtime_workers = optional_usize(fields, "runtime.workers")?;
    }

    if let Some(section) = root.get("db") {
        let allowed = ["enabled", "path", "pool_size", "wal"];
        let fields = section_object(section, "db", &allowed)?;
        document.db_enabled = optional_bool(fields, "db.enabled")?;
        document.db_path = optional_string(fields, "db.path")?;
        document.db_pool_size = optional_usize(fields, "db.pool_size")?;
        document.db_wal = optional_bool(fields, "db.wal")?;
    }

    if let Some(section) = root.get("log") {
        let allowed = ["level", "format"];
        let fields = section_object(section, "log", &allowed)?;
        document.log_level = optional_string(fields, "log.level")?;
        if let Some(value) = fields.get("format") {
            let text = value
                .as_str()
                .ok_or_else(|| config_error("log.format must be a string"))?;
            document.log_format = Some(LogFormat::parse(text)?);
        }
    }

    if let Some(section) = root.get("tls") {
        let allowed = ["enabled", "cert", "key"];
        let fields = section_object(section, "tls", &allowed)?;
        document.tls_enabled = optional_bool(fields, "tls.enabled")?;
        document.tls_cert = optional_string(fields, "tls.cert")?.map(PathBuf::from);
        document.tls_key = optional_string(fields, "tls.key")?.map(PathBuf::from);
    }

    if let Some(section) = root.get("modules") {
        let allowed = ["http", "db"];
        let fields = section_object(section, "modules", &allowed)?;
        document.modules_http = optional_bool(fields, "modules.http")?;
        document.modules_db = optional_bool(fields, "modules.db")?;
    }

    Ok(document)
}

/// `http.workers` → `workers`.
fn field_name(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

fn unknown_key(key: &str, allowed: &[&str], prefix: &str) -> RuntimeError {
    let path = if prefix.is_empty() {
        key.to_string()
    } else {
        format!("{prefix}.{key}")
    };
    let mut message = format!(
        "unknown configuration key `{path}`; allowed keys here: {}",
        allowed.join(", ")
    );
    let lower = key.to_ascii_lowercase();
    if lower.contains("password") || lower.contains("secret") || lower.contains("token") {
        message.push_str(
            "; credentials must come from the environment (NEXA_* variables), never from the \
             configuration file",
        );
    }
    config_error(message)
}

fn section_object<'a>(
    section: &'a Value,
    name: &str,
    allowed: &[&str],
) -> Result<&'a BTreeMap<String, Value>, RuntimeError> {
    let object = section
        .as_object()
        .ok_or_else(|| config_error(format!("`{name}` must be a JSON object")))?;
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(unknown_key(key, allowed, name));
        }
    }
    Ok(object)
}

fn optional_string(
    fields: &BTreeMap<String, Value>,
    path: &str,
) -> Result<Option<String>, RuntimeError> {
    match fields.get(field_name(path)) {
        Some(value) => value
            .as_str()
            .map(|text| Some(text.to_string()))
            .ok_or_else(|| config_error(format!("{path} must be a string"))),
        None => Ok(None),
    }
}

fn optional_bool(
    fields: &BTreeMap<String, Value>,
    path: &str,
) -> Result<Option<bool>, RuntimeError> {
    match fields.get(field_name(path)) {
        Some(value) => value
            .as_bool()
            .map(Some)
            .ok_or_else(|| config_error(format!("{path} must be a boolean"))),
        None => Ok(None),
    }
}

fn optional_usize(
    fields: &BTreeMap<String, Value>,
    path: &str,
) -> Result<Option<usize>, RuntimeError> {
    match fields.get(field_name(path)) {
        Some(value) => value
            .as_i64()
            .and_then(|number| usize::try_from(number).ok())
            .map(Some)
            .ok_or_else(|| config_error(format!("{path} must be a non-negative integer"))),
        None => Ok(None),
    }
}

fn optional_u64(fields: &BTreeMap<String, Value>, path: &str) -> Result<Option<u64>, RuntimeError> {
    match fields.get(field_name(path)) {
        Some(value) => value
            .as_i64()
            .and_then(|number| u64::try_from(number).ok())
            .map(Some)
            .ok_or_else(|| config_error(format!("{path} must be a non-negative integer"))),
        None => Ok(None),
    }
}

impl Document {
    fn apply(&self, config: &mut PlatformConfig) -> Result<(), RuntimeError> {
        if let Some(value) = self.http_bind.clone() {
            config.http.bind = value;
        }
        if let Some(value) = self.http_workers {
            config.http.workers = value;
        }
        if let Some(value) = self.http_max_body_bytes {
            config.http.max_body_bytes = value;
        }
        if let Some(value) = self.http_max_connections {
            config.http.max_connections = value;
        }
        if let Some(value) = self.http_idle_ms {
            config.http.idle_timeout = Duration::from_millis(value);
        }
        if let Some(value) = self.http_read_ms {
            config.http.read_timeout = Duration::from_millis(value);
        }
        if let Some(value) = self.http_write_ms {
            config.http.write_timeout = Duration::from_millis(value);
        }
        if let Some(value) = self.http_shutdown_ms {
            config.http.shutdown_grace = Duration::from_millis(value);
        }
        if let Some(value) = self.http_access_log {
            config.http.access_log = value;
        }
        if let Some(value) = self.runtime_workers {
            config.runtime.workers = value;
        }
        if let Some(value) = self.db_path.clone() {
            config.db.path = value;
        }
        if let Some(value) = self.db_pool_size {
            config.db.pool_size = value;
        }
        if let Some(value) = self.db_wal {
            config.db.wal = value;
        }
        if let Some(value) = &self.log_level {
            config.log.level = value.to_ascii_lowercase();
        }
        if let Some(value) = self.log_format {
            config.log.format = value;
        }
        if let Some(value) = self.tls_enabled {
            config.tls.enabled = value;
        }
        if let Some(value) = self.tls_cert.clone() {
            config.tls.cert = Some(value);
        }
        if let Some(value) = self.tls_key.clone() {
            config.tls.key = Some(value);
        }
        if let Some(value) = self.modules_http {
            config.modules.http = value;
        }
        if let Some(value) = self.modules_db {
            config.modules.db = value;
        }
        if let Some(value) = self.db_enabled {
            config.db.enabled = value;
            config.modules.db = config.modules.db && value;
        }
        config.modules.db = config.modules.db && config.db.enabled;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_defaults_are_internally_consistent() {
        for profile in Profile::ALL {
            let config = PlatformConfig::for_profile(profile);
            if profile == Profile::Edge {
                // `edge` demands TLS; that requirement is the point of the profile.
                let error = config.validate().expect_err("edge needs TLS");
                assert!(error.to_string().contains("requires TLS"));
                continue;
            }
            config
                .validate()
                .unwrap_or_else(|error| panic!("{profile}: {error}"));
        }
    }

    #[test]
    fn file_values_override_profile_defaults() {
        let config = ConfigLoader::from_json(
            r#"{"profile":"production","http":{"workers":3,"max_body_bytes":2048}}"#,
        )
        .build()
        .expect("valid");
        assert_eq!(config.profile, Profile::Production);
        assert_eq!(config.http.workers, 3);
        assert_eq!(config.http.max_body_bytes, 2048);
        // Untouched values still come from the production profile.
        assert_eq!(config.log.format, crate::profile::LogFormat::Json);
    }

    #[test]
    fn environment_overrides_the_file() {
        let env = [
            ("NEXA_HTTP_WORKERS".to_string(), "7".to_string()),
            ("NEXA_DB_PATH".to_string(), "/tmp/from-env.db".to_string()),
        ];
        let config = ConfigLoader::with_env(env)
            .json(r#"{"profile":"test","http":{"workers":2}}"#)
            .build()
            .expect("valid");
        assert_eq!(config.http.workers, 7);
        assert_eq!(config.db.path, "/tmp/from-env.db");
        assert_eq!(
            config.sources.env_overrides,
            vec![
                "NEXA_HTTP_WORKERS=7".to_string(),
                "NEXA_DB_PATH=/tmp/from-env.db".to_string()
            ]
        );
    }

    #[test]
    fn a_secret_in_the_file_is_rejected_with_guidance() {
        let error = ConfigLoader::from_json(r#"{"db":{"password":"hunter2"}}"#)
            .build()
            .expect_err("credentials in the file must be refused");
        assert_eq!(error.kind(), ErrorKind::Config);
        assert!(error.to_string().contains("db.password"));
        assert!(error.to_string().contains("environment"));
    }

    #[test]
    fn unknown_keys_and_bad_types_are_rejected() {
        assert!(
            ConfigLoader::from_json(r#"{"http":{"worker":2}}"#)
                .build()
                .is_err()
        );
        assert!(ConfigLoader::from_json(r#"{"htp":{}}"#).build().is_err());
        assert!(
            ConfigLoader::from_json(r#"{"http":{"workers":-1}}"#)
                .build()
                .is_err()
        );
        assert!(
            ConfigLoader::from_json(r#"{"http":{"workers":"many"}}"#)
                .build()
                .is_err()
        );
        assert!(ConfigLoader::from_json("not json").build().is_err());
        assert!(
            ConfigLoader::from_json(r#"{"profile":"staging"}"#)
                .build()
                .is_err()
        );
    }

    #[test]
    fn production_refuses_plaintext_off_loopback() {
        let error =
            ConfigLoader::from_json(r#"{"profile":"production","http":{"bind":"0.0.0.0:8080"}}"#)
                .build()
                .expect_err("plaintext exposure must be refused");
        assert!(error.to_string().contains("plaintext"), "{error}");

        let loopback =
            ConfigLoader::from_json(r#"{"profile":"production","http":{"bind":"127.0.0.1:8080"}}"#)
                .build()
                .expect("loopback is fine");
        assert!(loopback.binds_loopback());
    }

    #[test]
    fn edge_always_requires_tls() {
        let error =
            ConfigLoader::from_json(r#"{"profile":"edge","http":{"bind":"127.0.0.1:8443"}}"#)
                .build()
                .expect_err("edge requires TLS");
        assert!(error.to_string().contains("requires TLS"), "{error}");
    }

    #[test]
    fn tls_paths_must_exist() {
        let error = ConfigLoader::from_json(
            r#"{"profile":"development","tls":{"enabled":true,"cert":"/nope/cert.pem","key":"/nope/key.pem"}}"#,
        )
        .build()
        .expect_err("missing certificate");
        assert!(error.to_string().contains("does not exist"));
    }

    #[test]
    fn empty_module_set_is_rejected() {
        let error = ConfigLoader::from_json(r#"{"modules":{"http":false,"db":false}}"#)
            .build()
            .unwrap_err();
        assert!(error.to_string().contains("at least one module"));
    }

    #[test]
    fn fingerprints_change_only_with_effective_values() {
        let one = ConfigLoader::from_json(r#"{"profile":"test"}"#)
            .build()
            .unwrap();
        let two = ConfigLoader::from_json(r#"{"profile":"test"}"#)
            .build()
            .unwrap();
        assert_eq!(one.fingerprint(), two.fingerprint());
        let three = ConfigLoader::from_json(r#"{"profile":"test","http":{"workers":2}}"#)
            .build()
            .unwrap();
        assert_ne!(one.fingerprint(), three.fingerprint());
        assert_eq!(one.fingerprint().len(), 16);
    }

    #[test]
    fn enabled_modules_are_listed_in_start_order() {
        let config = ConfigLoader::from_json(r#"{"profile":"test"}"#)
            .build()
            .unwrap();
        assert_eq!(config.modules.enabled(), vec!["db", "http"]);
        let db_only = ConfigLoader::from_json(r#"{"profile":"test","modules":{"http":false}}"#)
            .build()
            .unwrap();
        assert_eq!(db_only.modules.enabled(), vec!["db"]);
    }

    #[test]
    fn server_and_db_settings_are_derived_from_the_platform_config() {
        let config = ConfigLoader::from_json(
            r#"{"profile":"test","http":{"workers":2,"max_body_bytes":4096,"bind":"127.0.0.1:0"},"db":{"path":":memory:"}}"#,
        )
        .build()
        .unwrap();
        let server = config.server_config();
        assert_eq!(server.workers, 2);
        assert_eq!(server.max_body_bytes, 4096);
        assert_eq!(server.bind, "127.0.0.1:0");
        let db = config.db_config();
        assert_eq!(db.path, ":memory:");
    }
}
