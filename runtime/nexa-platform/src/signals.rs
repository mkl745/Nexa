//! Cooperative shutdown signals.
//!
//! The runtime itself has no `epoll`/signal-driven loop (see
//! `docs/runtime/ASYNC_MODEL.md`), so shutdown is triggered through a flag that
//! a supervisor — or the process's own signal handler — sets. Only
//! async-signal-safe work happens inside the handler: a single atomic store.
//!
//! Registered signals: `SIGTERM` (15) and `SIGINT` (2) for normal termination,
//! and `SIGUSR1` (10) as an explicit "drain now" trigger for supervisors and
//! tests. `SIGKILL` cannot be handled, and `SIGSEGV`/`SIGBUS` are left to the
//! kernel's default behaviour: pretending to recover from those would be worse
//! than crashing.

#![allow(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

use nexa_runtime_core::{ErrorKind, RuntimeError};

/// Signals that request a graceful shutdown.
pub const SIGINT: i32 = 2;
/// Signals that request a graceful shutdown.
pub const SIGTERM: i32 = 15;
/// Supervisor/test trigger for an immediate drain.
pub const SIGUSR1: i32 = 10;

static RECEIVED: AtomicBool = AtomicBool::new(false);
static LAST_SIGNAL: AtomicI32 = AtomicI32::new(0);

unsafe extern "C" {
    /// `signal(2)`: installs `handler` for `signum`, returning the previous one.
    fn signal(signum: i32, handler: usize) -> usize;
    /// `raise(3)`: sends `signum` to the calling process (used by tests).
    fn raise(signum: i32) -> i32;
    /// `kill(2)`: sends `signum` to `pid` (supervisors and tests).
    fn kill(pid: i32, signum: i32) -> i32;
}

extern "C" fn handle(signum: i32) {
    // Async-signal-safe: one atomic store plus one atomic store of the code.
    LAST_SIGNAL.store(signum, Ordering::SeqCst);
    RECEIVED.store(true, Ordering::SeqCst);
}

/// Installs the handlers. Idempotent; returns an error only if `signal(2)`
/// itself fails (`SIG_ERR`).
pub fn install() -> Result<(), RuntimeError> {
    for signum in [SIGTERM, SIGINT, SIGUSR1] {
        // SAFETY: `handle` is an `extern "C" fn(i32)` with the signature `signal`
        // expects, and it performs only atomic stores.
        let previous = unsafe { signal(signum, handle as *const () as usize) };
        if previous == usize::MAX {
            return Err(RuntimeError::new(
                ErrorKind::Io,
                format!("signal({signum}) failed: SIG_ERR"),
            ));
        }
    }
    Ok(())
}

/// True when a shutdown signal has been received.
pub fn received() -> bool {
    RECEIVED.load(Ordering::SeqCst)
}

/// The signal number that triggered the flag (`0` when none).
pub fn last_signal() -> i32 {
    LAST_SIGNAL.load(Ordering::SeqCst)
}

/// Clears the flag (before re-using a process for another run, or in tests).
pub fn reset() {
    LAST_SIGNAL.store(0, Ordering::SeqCst);
    RECEIVED.store(false, Ordering::SeqCst);
}

/// Delivers `SIGUSR1` to this process. Only for tests and probes.
pub fn raise_sigusr1() -> Result<(), RuntimeError> {
    // SAFETY: `raise` only sends a signal to the current process; the handler
    // installed by `install()` is async-signal-safe.
    let rc = unsafe { raise(SIGUSR1) };
    if rc != 0 {
        return Err(RuntimeError::new(ErrorKind::Io, "raise(SIGUSR1) failed"));
    }
    Ok(())
}

/// Sends `signum` to `pid`. Used by supervisors and by the integration tests
/// that need a real `SIGTERM` instead of the destructive `Child::kill`.
pub fn send_signal(pid: u32, signum: i32) -> Result<(), RuntimeError> {
    let Ok(pid) = i32::try_from(pid) else {
        return Err(RuntimeError::new(
            ErrorKind::Config,
            "pid does not fit in i32",
        ));
    };
    // SAFETY: `kill` only delivers a signal; no memory is touched.
    let rc = unsafe { kill(pid, signum) };
    if rc != 0 {
        return Err(RuntimeError::new(
            ErrorKind::Io,
            format!("kill({pid}, {signum}) failed"),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_raised_signal_sets_the_flag() {
        install().expect("install handlers");
        reset();
        assert!(!received());
        raise_sigusr1().expect("raise");
        // `raise` is delivered synchronously to the calling thread.
        assert!(received(), "the handler must have run");
        assert_eq!(last_signal(), SIGUSR1);
        reset();
        assert!(!received());
        assert_eq!(last_signal(), 0);
    }
}
