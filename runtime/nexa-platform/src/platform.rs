//! The composition root: profile → modules → running platform.
//!
//! ```text
//! PlatformConfig ──► AsyncRuntime (workers from runtime.workers)
//!                ├─► [db]   DbPool + Migrator (schema from the application)
//!                ├─► [http] Server with the application's router
//!                └─► readiness = http ready && db probe ok
//! ```
//!
//! Modules are optional and independent: `modules.db = false` yields a platform
//! without a pool (the router sees `deps.db == None`), `modules.http = false`
//! yields a migration/worker run with no listener. Startup is ordered (db before
//! http) and any failure aborts the whole start, closing what was already open.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use nexa_async::{AsyncConfig, AsyncRuntime};
use nexa_db::{DbPool, Migration, Migrator, PoolConfig, PoolStats};
use nexa_http::json::Value;
use nexa_http::{
    CapturingLogger, JsonLogger, Level, Logger, Request, Response, Router, RunningServer, Server,
    ServerStats, Status,
};
use nexa_runtime_core::{ErrorKind, RuntimeError};

use crate::config::PlatformConfig;
use crate::profile::LogFormat;

/// What an application supplies to the platform.
pub trait Application: Send + Sync + 'static {
    /// Stable service name (used in logs and the unit file).
    fn name(&self) -> &str;

    /// Schema migrations, applied at startup when the db module is enabled.
    fn migrations(&self) -> Vec<Migration> {
        Vec::new()
    }

    /// Builds the router. Dependencies are optional exactly as the configuration
    /// says: an application must handle `deps.db == None` (or fail loudly).
    fn router(&self, deps: &PlatformDeps) -> Result<Router, RuntimeError>;
}

/// Everything an application may use while building its router.
pub struct PlatformDeps {
    /// Effective configuration.
    pub config: Arc<PlatformConfig>,
    /// Database pool, when the db module is enabled.
    pub db: Option<DbPool>,
    /// Structured logger for the application's own records.
    pub logger: Arc<dyn Logger>,
    /// Async runtime, when one was requested.
    pub runtime: Option<AsyncRuntime>,
}

impl std::fmt::Debug for PlatformDeps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformDeps")
            .field("profile", &self.config.profile)
            .field("db", &self.db.is_some())
            .field("runtime", &self.runtime.is_some())
            .finish()
    }
}

/// Self-describing platform (what `--print-config` shows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Description {
    /// Service name.
    pub service: String,
    /// Profile.
    pub profile: String,
    /// Enabled modules, in start order.
    pub modules: Vec<String>,
    /// Canonical configuration rendering.
    pub canonical: String,
    /// Configuration fingerprint.
    pub fingerprint: String,
    /// Where values came from.
    pub sources: Vec<String>,
}

/// A platform that has not been started yet.
pub struct Platform {
    config: Arc<PlatformConfig>,
    application: Box<dyn Application>,
    logger: Arc<dyn Logger>,
    install_signals: bool,
}

impl std::fmt::Debug for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Platform")
            .field("service", &self.application.name())
            .field("config", &self.config)
            .finish()
    }
}

impl Platform {
    /// Builds a platform around `application` with `config`.
    pub fn new(config: PlatformConfig, application: impl Application) -> Platform {
        config
            .validate()
            .expect("configuration must be validated before Platform::new");
        let logger = build_logger(&config);
        Platform {
            config: Arc::new(config),
            application: Box::new(application),
            logger,
            install_signals: true,
        }
    }

    /// Like [`Platform::new`], but returns configuration errors instead of
    /// panicking. This is what a binary should call.
    pub fn try_new(
        config: PlatformConfig,
        application: impl Application,
    ) -> Result<Platform, RuntimeError> {
        config.validate()?;
        let logger = build_logger(&config);
        Ok(Platform {
            config: Arc::new(config),
            application: Box::new(application),
            logger,
            install_signals: true,
        })
    }

    /// Uses an explicit logger (tests capture records through this).
    pub fn with_logger(mut self, logger: Arc<dyn Logger>) -> Platform {
        self.logger = logger;
        self
    }

    /// Disables signal handler installation (tests, embedded use).
    pub fn without_signal_handlers(mut self) -> Platform {
        self.install_signals = false;
        self
    }

    /// Effective configuration.
    pub fn config(&self) -> &PlatformConfig {
        &self.config
    }

    /// Module/configuration summary.
    pub fn describe(&self) -> Description {
        let mut sources = Vec::new();
        if let Some(file) = &self.config.sources.file {
            sources.push(format!("file: {}", file.display()));
        }
        if self.config.sources.env_overrides.is_empty() {
            sources.push("env: none".to_string());
        } else {
            for entry in &self.config.sources.env_overrides {
                sources.push(format!("env: {entry}"));
            }
        }
        Description {
            service: self.application.name().to_string(),
            profile: self.config.profile.to_string(),
            modules: self
                .config
                .modules
                .enabled()
                .into_iter()
                .map(str::to_string)
                .collect(),
            canonical: self.config.canonical(),
            fingerprint: self.config.fingerprint(),
            sources,
        }
    }

    /// Starts every enabled module.
    pub fn start(self) -> Result<PlatformHandle, RuntimeError> {
        let Platform {
            config,
            application,
            logger,
            install_signals,
        } = self;
        let started_at = Instant::now();
        let mut modules: Vec<ModuleStatus> = Vec::new();

        logger.log(
            Level::Info,
            "platform_starting",
            &[
                ("service", Value::from(application.name())),
                ("profile", Value::from(config.profile.to_string())),
                ("fingerprint", Value::from(config.fingerprint())),
                ("modules", Value::from(config.modules.enabled().join(","))),
            ],
        );

        if install_signals {
            crate::signals::reset();
            crate::signals::install().inspect_err(|error| {
                logger.log(
                    Level::Error,
                    "signals_unavailable",
                    &[("error", Value::from(error.to_string()))],
                );
            })?;
        }

        // Async runtime -----------------------------------------------------
        let runtime =
            AsyncRuntime::new(AsyncConfig::default().with_workers(config.runtime.workers))
                .map_err(|error| {
                    RuntimeError::new(
                        ErrorKind::Lifecycle,
                        format!("async runtime failed to start: {error}"),
                    )
                })?;
        modules.push(ModuleStatus::started(
            "runtime",
            format!("{} worker(s)", config.runtime.workers),
        ));

        // Database ----------------------------------------------------------
        let mut db_pool = None;
        if config.modules.db {
            let pool_size = if config.db.path == ":memory:" {
                // Each connection would get its own empty database; one slot is
                // the only configuration that is not a silent lie.
                1
            } else {
                config.db.pool_size
            };
            let pool =
                DbPool::new(PoolConfig::new(config.db_config(), pool_size)).map_err(|error| {
                    logger.log(
                        Level::Error,
                        "db_open_failed",
                        &[
                            ("path", Value::from(config.db.path.clone())),
                            ("error", Value::from(error.to_string())),
                        ],
                    );
                    runtime.shutdown(Duration::from_secs(1));
                    RuntimeError::new(ErrorKind::Database, format!("database: {error}"))
                })?;

            let migrations = application.migrations();
            if !migrations.is_empty() {
                let migrator = Migrator::new(migrations).map_err(|error| {
                    RuntimeError::new(ErrorKind::Config, format!("migrations: {error}"))
                })?;
                {
                    let mut connection = pool.acquire().map_err(|error| {
                        RuntimeError::new(ErrorKind::Database, format!("migrations: {error}"))
                    })?;
                    migrator.verify_not_ahead(&connection).map_err(|error| {
                        runtime.shutdown(Duration::from_secs(1));
                        RuntimeError::new(ErrorKind::Database, format!("schema: {error}"))
                    })?;
                    let report = migrator.run(&mut connection).map_err(|error| {
                        runtime.shutdown(Duration::from_secs(1));
                        RuntimeError::new(ErrorKind::Database, format!("migration failed: {error}"))
                    })?;
                    logger.log(
                        Level::Info,
                        "db_migrated",
                        &[
                            ("applied", Value::from(report.applied.len() as i64)),
                            ("skipped", Value::from(report.skipped.len() as i64)),
                        ],
                    );
                }
            }
            logger.log(
                Level::Info,
                "db_ready",
                &[
                    ("path", Value::from(config.db.path.clone())),
                    ("pool_size", Value::from(pool_size as i64)),
                    (
                        "sqlite",
                        Value::from(nexa_db::sqlite_version().unwrap_or_default()),
                    ),
                ],
            );
            modules.push(ModuleStatus::started(
                "db",
                format!("{} (pool {pool_size})", config.db.path),
            ));
            db_pool = Some(pool);
        } else {
            modules.push(ModuleStatus::skipped("db", "modules.db = false"));
        }

        // Router and HTTP ---------------------------------------------------
        let deps = PlatformDeps {
            config: Arc::clone(&config),
            db: db_pool.clone(),
            logger: Arc::clone(&logger),
            runtime: Some(runtime.clone()),
        };
        let router = application.router(&deps).map_err(|error| {
            runtime.shutdown(Duration::from_secs(1));
            RuntimeError::new(
                error.kind(),
                format!(
                    "application `{}` could not build its router: {error}",
                    application.name()
                ),
            )
        })?;

        // Health routes are owned by the platform, not by the application: a
        // service cannot forget to expose liveness, and cannot lie about db
        // readiness.
        let mut router = router;
        let probe_pool = db_pool.clone();
        let readiness = move || match &probe_pool {
            Some(pool) => pool
                .with(|connection| connection.exists("SELECT 1", &[]))
                .unwrap_or(false),
            None => true,
        };
        router.get("/healthz", |_: Request| {
            Response::json(&Value::object([("status", Value::from("ok"))]))
        });
        let readiness_handle = Arc::new(readiness);
        let readiness_route = Arc::clone(&readiness_handle);
        let modules_for_route = config.modules.enabled().join(",");
        router.get("/readyz", move |_: Request| {
            let ready = readiness_route();
            let body = Value::object([
                (
                    "status",
                    Value::from(if ready { "ready" } else { "not_ready" }),
                ),
                ("modules", Value::from(modules_for_route.clone())),
            ]);
            if ready {
                Response::json(&body)
            } else {
                Response::json(&body).with_status(Status::SERVICE_UNAVAILABLE)
            }
        });

        let mut server = None;
        if config.modules.http {
            let server_config = config.server_config();
            let built = Server::builder(server_config)
                .router(router)
                .logger(Arc::clone(&logger))
                .runtime(runtime.clone())
                .without_health_routes()
                .build()
                .map_err(|error| {
                    runtime.shutdown(Duration::from_secs(1));
                    RuntimeError::new(ErrorKind::Config, format!("http server: {error}"))
                })?
                .serve()
                .map_err(|error| {
                    runtime.shutdown(Duration::from_secs(1));
                    RuntimeError::new(ErrorKind::Network, format!("http server: {error}"))
                })?;
            let addr = built.local_addr();
            logger.log(
                Level::Info,
                "http_listening",
                &[
                    ("addr", Value::from(addr.to_string())),
                    ("workers", Value::from(config.http.workers as i64)),
                ],
            );
            modules.push(ModuleStatus::started("http", format!("http://{addr}")));
            server = Some(built);
        } else {
            modules.push(ModuleStatus::skipped("http", "modules.http = false"));
        }

        logger.log(
            Level::Info,
            "platform_started",
            &[
                ("service", Value::from(application.name())),
                (
                    "modules",
                    Value::from(
                        modules
                            .iter()
                            .map(ModuleStatus::render)
                            .collect::<Vec<_>>()
                            .join("; "),
                    ),
                ),
            ],
        );

        Ok(PlatformHandle {
            config,
            runtime,
            db: db_pool,
            server,
            modules,
            readiness: readiness_handle,
            started_at,
            logger,
        })
    }
}

fn build_logger(config: &PlatformConfig) -> Arc<dyn Logger> {
    match config.log.format {
        LogFormat::Json => Arc::new(JsonLogger::stderr()),
        LogFormat::Text => Arc::new(TextLogger),
    }
}

/// Minimal human-readable logger (`log.format = "text"`).
#[derive(Debug, Default)]
pub struct TextLogger;

impl Logger for TextLogger {
    fn log(&self, level: Level, event: &str, fields: &[(&str, Value)]) {
        let mut line = format!("{} {}", level.as_str().to_ascii_uppercase(), event);
        for (name, value) in fields {
            let rendered = match value {
                Value::String(text) => text.clone(),
                other => other.to_json_string(),
            };
            line.push(' ');
            line.push_str(name);
            line.push('=');
            line.push_str(&rendered);
        }
        eprintln!("{line}");
    }
}

/// State of one module after startup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModuleState {
    /// Running.
    Started,
    /// Disabled by configuration.
    Skipped,
    /// Failed to start (startup aborts, so this only appears in reports).
    Failed,
}

impl ModuleState {
    /// Token for logs.
    pub fn as_str(self) -> &'static str {
        match self {
            ModuleState::Started => "started",
            ModuleState::Skipped => "skipped",
            ModuleState::Failed => "failed",
        }
    }
}

/// One module's status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleStatus {
    /// Module name (`runtime`, `db`, `http`).
    pub name: &'static str,
    /// State.
    pub state: ModuleState,
    /// Free-form detail (address, path, reason).
    pub detail: String,
}

impl ModuleStatus {
    /// A started module.
    pub fn started(name: &'static str, detail: impl Into<String>) -> ModuleStatus {
        ModuleStatus {
            name,
            state: ModuleState::Started,
            detail: detail.into(),
        }
    }

    /// A module disabled by configuration.
    pub fn skipped(name: &'static str, detail: impl Into<String>) -> ModuleStatus {
        ModuleStatus {
            name,
            state: ModuleState::Skipped,
            detail: detail.into(),
        }
    }

    /// A `name=state(detail)` rendering.
    pub fn render(&self) -> String {
        format!("{}={}({})", self.name, self.state.as_str(), self.detail)
    }
}

/// A running platform.
pub struct PlatformHandle {
    config: Arc<PlatformConfig>,
    runtime: AsyncRuntime,
    db: Option<DbPool>,
    server: Option<RunningServer>,
    modules: Vec<ModuleStatus>,
    readiness: Arc<dyn Fn() -> bool + Send + Sync>,
    started_at: Instant,
    logger: Arc<dyn Logger>,
}

impl std::fmt::Debug for PlatformHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlatformHandle")
            .field("profile", &self.config.profile)
            .field("addr", &self.local_addr())
            .field("modules", &self.modules)
            .finish()
    }
}

impl PlatformHandle {
    /// Bound address, when the http module is running.
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.server.as_ref().map(RunningServer::local_addr)
    }

    /// Enabled modules and their state.
    pub fn modules(&self) -> &[ModuleStatus] {
        &self.modules
    }

    /// Effective configuration.
    pub fn config(&self) -> &PlatformConfig {
        &self.config
    }

    /// Database pool, when the db module is enabled.
    pub fn db(&self) -> Option<&DbPool> {
        self.db.as_ref()
    }

    /// Aggregate readiness: every started module plus the database probe.
    pub fn is_ready(&self) -> bool {
        if self
            .modules
            .iter()
            .any(|module| module.state == ModuleState::Failed)
        {
            return false;
        }
        if self
            .server
            .as_ref()
            .is_some_and(|server| !server.is_running())
        {
            return false;
        }
        (self.readiness)()
    }

    /// HTTP counters, when the http module is running.
    pub fn http_stats(&self) -> Option<ServerStats> {
        self.server.as_ref().map(RunningServer::stats)
    }

    /// Uptime.
    pub fn uptime(&self) -> Duration {
        self.started_at.elapsed()
    }

    /// True once a shutdown signal (`SIGTERM`/`SIGINT`/`SIGUSR1`) arrived.
    pub fn shutdown_signal_received(&self) -> bool {
        crate::signals::received()
    }

    /// Drains and stops everything, returning what happened.
    pub fn shutdown(self) -> PlatformReport {
        let started = Instant::now();
        let uptime = self.started_at.elapsed();
        self.logger.log(
            Level::Info,
            "platform_stopping",
            &[("signal", Value::from(crate::signals::last_signal() as i64))],
        );

        let (requests, drained, in_flight) = match self.server {
            Some(server) => {
                let stats = server.stats();
                let report = server.shutdown();
                self.logger.log(
                    Level::Info,
                    "http_stopped",
                    &[
                        ("requests", Value::from(report.requests as i64)),
                        ("in_flight", Value::from(report.in_flight as i64)),
                        ("drain_ms", Value::from(report.elapsed.as_millis() as i64)),
                    ],
                );
                (stats.requests, report.is_clean(), report.in_flight)
            }
            None => (0, true, 0),
        };

        let db_stats = self.db.as_ref().map(DbPool::stats);
        drop(self.db);
        let runtime_report = self.runtime.shutdown(self.config.http.shutdown_grace);
        let shutdown_elapsed = started.elapsed();

        self.logger.log(
            Level::Info,
            "platform_stopped",
            &[
                ("requests", Value::from(requests as i64)),
                ("drained", Value::from(drained)),
                (
                    "shutdown_ms",
                    Value::from(shutdown_elapsed.as_millis() as i64),
                ),
                (
                    "runtime_completed",
                    Value::from(runtime_report.tasks_completed as i64),
                ),
            ],
        );

        PlatformReport {
            profile: self.config.profile.to_string(),
            modules: self.modules,
            requests,
            drained,
            in_flight,
            uptime,
            shutdown_elapsed,
            db: db_stats,
        }
    }
}

/// What a shutdown did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformReport {
    /// Profile that ran.
    pub profile: String,
    /// Module states at startup.
    pub modules: Vec<ModuleStatus>,
    /// Requests served.
    pub requests: u64,
    /// Whether every in-flight request finished inside the grace window.
    pub drained: bool,
    /// Requests still running when the grace window expired.
    pub in_flight: u64,
    /// Total uptime.
    pub uptime: Duration,
    /// Time spent shutting down.
    pub shutdown_elapsed: Duration,
    /// Database pool counters.
    pub db: Option<PoolStats>,
}

impl PlatformReport {
    /// One-line summary for logs and the phase report.
    pub fn render(&self) -> String {
        let db = self
            .db
            .map(|stats| stats.render())
            .unwrap_or_else(|| "pool disabled".to_string());
        format!(
            "profile={} requests={} drained={} in_flight={} uptime_ms={} shutdown_ms={} {}",
            self.profile,
            self.requests,
            self.drained,
            self.in_flight,
            self.uptime.as_millis(),
            self.shutdown_elapsed.as_millis(),
            db
        )
    }
}

/// A logger that keeps records in memory, for tests and diagnostics.
pub fn capturing_logger() -> Arc<CapturingLogger> {
    Arc::new(CapturingLogger::new())
}
