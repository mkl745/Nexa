//! # Nexa platform (`nxr-platform`)
//!
//! The composition root that turns a profile plus an application into a running,
//! packaged service.
//!
//! ```text
//! PlatformConfig (profile defaults → file → environment)
//!        │
//!        ├── AsyncRuntime        (runtime.workers)
//!        ├── [db]   DbPool + migrations from the application
//!        ├── [http] Server + the application's router + /healthz + /readyz
//!        └── signals: SIGTERM/SIGINT/SIGUSR1 → cooperative drain
//! ```
//!
//! ## Profiles are real, not labels
//!
//! * `development` — verbose text logs, 8 MiB bodies, loopback by default.
//! * `test` — quiet logs, one worker, ephemeral port, no access log.
//! * `production` — JSON logs, 1 MiB bodies, 15 s deadlines, TLS required for
//!   non-loopback binds.
//! * `edge` — one worker, 256 KiB bodies, TLS required unconditionally.
//!
//! Every value can still be overridden by the file or the environment, but
//! `validate()` always re-checks the invariants, so no override can produce a
//! plaintext listener on a public interface in `production`/`edge`.
//!
//! ## Modules are real, not flags
//!
//! `modules.db = false` means no pool is opened and `PlatformDeps::db` is `None`;
//! `modules.http = false` means no listener is bound (useful for a
//! migrate-only run). Startup is ordered (runtime → db → http) and aborts
//! atomically: a failure closes what was already opened.
//!
//! ## Honest limits
//!
//! * TLS is not terminated by this crate. `tls.*` validates that certificates
//!   exist and refuses unsafe plaintext combinations, but the listener is
//!   plaintext HTTP; terminate TLS in a reviewed proxy (or via `nexa-tls` once it
//!   is wired into `nexa-http`, which today it is not).
//! * There is no `fork`/`exec` supervision, no cgroup awareness and no hot
//!   reload. Configuration changes require a restart.
//! * Signal handling covers `SIGTERM`, `SIGINT` and `SIGUSR1` only.

pub mod config;
pub mod packaging;
pub mod platform;
pub mod profile;
pub mod signals;

pub use config::{
    ConfigLoader, ConfigSources, DbSettings, HttpSettings, LogSettings, ModuleSet, PlatformConfig,
    RuntimeSettings, TlsSettings,
};
pub use packaging::Plan;
pub use platform::{
    Application, Description, ModuleState, ModuleStatus, Platform, PlatformDeps, PlatformHandle,
    PlatformReport, TextLogger, capturing_logger,
};
pub use profile::{LogFormat, Profile, ProfileDefaults};

/// Crate version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
