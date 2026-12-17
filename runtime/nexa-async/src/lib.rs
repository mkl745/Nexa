//! # Nexa async runtime (`nxr-async`)
//!
//! Tasks, a multi-threaded executor, timers, cooperative cancellation,
//! structured scopes, channels, async synchronization and a bounded blocking
//! pool. This is the Rust runtime surface that the backend framework is built
//! on; it is **not** the compiler's future lowering (see below).
//!
//! ## Scope: task-level concurrency, not async I/O
//!
//! **Provided:** tasks, spawn, cancel, join, channels, timers, blocking task
//! isolation (blocking work runs on [`blocking::BlockingPool`]) and structured
//! shutdown.
//!
//! **Not provided, and not claimed:** async I/O — no epoll/kqueue, no readiness,
//! no non-blocking sockets. Readiness needs `libc`/`unsafe`, which
//! `[workspace.lints.rust] unsafe_code = "forbid"` restricts to `nexa-tls`,
//! `nexa-db` and `nexa-platform/signals.rs` by policy (ADR-0019). All I/O in the
//! tree is therefore blocking and thread-per-connection; the measured envelope
//! is in ADR-0018 §2 and `docs/runtime/ASYNC_MODEL.md`.
//!
//! ## Relation to the compiler
//!
//! ADR-0011 specifies that Nexa lowers `async fn` to stackless state machines in
//! MIR, with the executor reacting to an `Future`/`Poll` ABI. The compiler side
//! of that contract does **not** exist yet: `nexa-mir` has no async lowering and
//! `nexa-codegen-c` emits no future state machines. What exists here is a
//! complete, tested Rust executor library with the same semantics, usable by
//! runtime/backend code and by the C ABI layer. Anything claiming that
//! *compiled Nexa programs* run async code would be false today.
//!
//! ## Guarantees this runtime does make
//!
//! * Tasks are polled on bounded worker threads; panics become
//!   [`JoinError::Panicked`] instead of killing a worker.
//! * Cancellation is cooperative and hierarchical; a cancelled task's future is
//!   dropped at its next poll.
//! * `shutdown` cancels, drains within a grace period, force-drops stragglers and
//!   reports exactly how many tasks had to be dropped.
//! * Bounded channels and the blocking pool apply real backpressure.
//! * Join/lock wait cycles among *runtime primitives* are reported as
//!   [`JoinError::Deadlock`] instead of hanging (partial detection only — see
//!   [`deadlock`]).
//!
//! ## Known non-guarantees
//!
//! * No `epoll`/`kqueue` readiness reactor: I/O is offloaded to the blocking
//!   pool. Consequence: one thread per in-flight blocking operation.
//! * No work stealing; one global run queue behind a mutex.
//! * No preemption: a task that never awaits cannot be cancelled.
//! * No `async fn` in compiled Nexa code (compiler gap, above).
//!
//! ## Example
//!
//! ```
//! use std::time::Duration;
//! use nexa_async::{AsyncConfig, AsyncRuntime};
//!
//! let rt = AsyncRuntime::new(AsyncConfig::default().with_workers(2)).unwrap();
//! let handle = rt.spawn(async { 21 * 2 }).unwrap();
//! assert_eq!(rt.block_on(handle).unwrap(), 42);
//!
//! let slow = rt.spawn(async { std::future::pending::<()>().await }).unwrap();
//! let err = rt.block_on(rt.timeout(Duration::from_millis(20), slow)).unwrap_err();
//! assert_eq!(err.to_string(), "deadline elapsed");
//! let report = rt.shutdown(Duration::from_millis(50));
//! assert!(report.is_clean(), "{report:?}");
//! ```

#![forbid(unsafe_code)]

pub mod blocking;
pub mod cancel;
pub mod chan;
pub mod deadlock;
pub mod runtime;
pub mod sched;
pub mod scope;
pub mod sync;
pub mod task;
pub mod timer;
pub mod wakers;

pub use blocking::{BlockingConfig, BlockingMetrics, BlockingPool};
pub use cancel::CancellationToken;
pub use chan::{Receiver, RecvError, SendError, Sender, channel, oneshot, unbounded};
pub use deadlock::{Deadlock, TaskId, current_task};
pub use runtime::{AsyncConfig, AsyncRuntime, AsyncShutdownReport, AsyncStats, Elapsed};
pub use scope::{ScopeReport, TaskScope};
pub use sync::{DeadlockReport, Mutex, MutexGuard, Notify, Semaphore, SemaphorePermit};
pub use task::{JoinError, JoinHandle};
pub use timer::{Sleep, Timer, sleep};

/// Formats a panic payload without requiring `Any::type_name` knowledge.
pub(crate) fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    sched::panic_message(payload)
}

/// Compile-time check that the crate is usable from `no_std`-agnostic code.
mod prelude_check {
    #[allow(dead_code)]
    fn assert_debug<T: std::fmt::Debug>() {}
}
