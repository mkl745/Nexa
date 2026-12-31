#![allow(unsafe_code)] // carve-out: `unsafe` confined to the `sys` module (10 sites, audited; ADR-0053/PD-18)
//! Readiness-only reactor for the Nexa backend (Phase 13B, ADR-0053).
//!
//! Provides **level-triggered epoll readiness** (Linux) via a small,
//! audited `unsafe` carve-out. It performs **no I/O** on user buffers:
//! the HTTP/transport layer calls `Read`/`Write` on its own (non-blocking)
//! sockets once readiness is reported.
//!
//! - **Linux** (`target_os = "linux"`): fully functional epoll backend.
//! - **macOS** (`target_os = "macos"`): **design-only, unverified**. The
//!   kqueue backend is not implemented in 13B (PD-17); constructing a
//!   reactor fails closed with `ReactorError::UnsupportedPlatform`.
//! - **Windows**: not supported (compile-time `compile_error!`).
//! - Thread-per-connection remains the default transport everywhere
//!   (PD-19); this crate is opt-in infrastructure for 13B-impl-2+.
//!
//! ## Integration contract (additive with `nexa-async`)
//!
//! The reactor is a *readiness driver* that sits beside the existing
//! timer/`Clock` driver; it does not modify `nexa-async`, and the timer
//! driver is untouched. The intended wiring (implemented in 13B-impl-2 for
//! the HTTP transport) is:
//!
//! 1. A dedicated reactor thread owns the `Reactor` and calls
//!    `Reactor::wait` with the next timer deadline as an upper-bound
//!    timeout (millisecond granularity, matching `Clock`).
//! 2. `Reactor::wake_handle` yields a thread-safe `WakeHandle` that
//!    interrupts `wait` from another thread (shutdown / new registrations).
//! 3. Returned readiness events wake the associated connection tasks
//!    (generation-checked tokens, ADR-0020 pattern); workers perform the
//!    I/O and re-register.
//!
//! The API is shaped so a `cfg(target_os = "macos")` kqueue backend can be
//! added later without a breaking change (PD-17 revisit criterion).

#[cfg(not(unix))]
compile_error!(
    "nexa-reactor supports Unix only (Linux: implemented; macOS: design-only; Windows: unsupported). See ADR-0053/PD-17."
);

#[cfg(target_os = "linux")]
#[path = "sys_linux.rs"]
mod sys;

#[cfg(not(target_os = "linux"))]
#[path = "sys_stub.rs"]
mod sys;

mod reactor;

pub use reactor::{InterestId, InterestSet, Reactor, ReactorError, Readiness, WakeHandle};
