//! # Nexa runtime core (`nxr-core`, Rust surface)
//!
//! The minimal, hosted runtime layer: configuration, ordered module lifecycle,
//! bounded resource accounting, error propagation and diagnostics. It is the
//! foundation the async engine (`nexa-async`), networking (`nexa-net`), HTTP
//! (`nexa-http`) and the SQLite adapter (`nexa-db`) build on.
//!
//! ## Deliberate limits
//!
//! * **No allocator control.** No `#[global_allocator]`, no per-allocation
//!   caps. `max_accounted_bytes` bounds only bytes that a caller declares when
//!   acquiring a [`ResourceGuard`]. Heap usage of `Vec`/`String`/`Box` is not
//!   measured. Only a counting allocator (which needs `unsafe`, forbidden
//!   workspace-wide) could enforce a true heap ceiling.
//! * **No RAII for foreign resources.** Guards count; they do not close sockets
//!   or free database handles for you.
//! * **No structured concurrency.** Task trees, cancellation and joins live in
//!   `nexa-async`; a guard is not a scope.
//! * **No signals.** The runtime never installs signal handlers; hosts do.
//! * **Not `no_std`.** The Phase 1 architecture targets `no_std` for bare-metal
//!   `nxr-core`; this crate is the *hosted* Rust surface and uses `std`
//!   throughout (threads, `Instant`, `Mutex`).
//!
//! The C ABI consumed by the C backend (`runtime/nxr-core/nxr_core.h`) is a
//! separate artefact; see `docs/runtime/RUNTIME_API.md` for how the two relate
//! and why the C surface cannot express the lifecycle this module provides.
//!
//! ## Example
//!
//! ```
//! use nexa_runtime_core::{Runtime, RuntimeConfig, RuntimeProfile, FnModule};
//! use std::sync::Arc;
//!
//! let runtime = Runtime::new(
//!     RuntimeConfig::default().with_name("demo").with_profile(RuntimeProfile::Core),
//! )
//! .unwrap();
//! runtime.register_module(Arc::new(FnModule::new("clock", |_| Ok(())))).unwrap();
//! runtime.start().unwrap();
//! assert!(runtime.is_ready());
//! let report = runtime.shutdown(false).unwrap();
//! assert!(report.is_clean());
//! ```

#![forbid(unsafe_code)]

pub mod config;
pub mod diag;
pub mod error;
pub mod module;
pub mod resource;
pub mod runtime;

pub use config::{PanicPolicy, RuntimeConfig, RuntimeProfile};
pub use diag::{Diagnostics, Metrics};
pub use error::{ErrorKind, ResultExt, RuntimeError};
pub use module::{FnModule, Module, ModuleContext, ModuleEntry, ModuleRegistry, ModuleState};
pub use resource::{
    ClassUsage, ResourceClass, ResourceGuard, ResourceLimits, ResourceRegistry, ResourceSnapshot,
};
pub use runtime::{Runtime, RuntimeState, ShutdownReport, start_runtime};
