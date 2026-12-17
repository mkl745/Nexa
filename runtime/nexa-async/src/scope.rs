//! Structured concurrency: [`TaskScope`].
//!
//! A scope owns a cancellation token and the tasks spawned through it. Leaving
//! the scope (explicit `shutdown`, or `Drop`) cancels those tasks, so a scope
//! cannot silently leak work. This is the runtime-level analogue of ADR-0011's
//! lexical `TaskScope`; the language-level lowering of `scope { ... }` into
//! this API is not implemented by the compiler yet (see
//! `docs/runtime/ASYNC_MODEL.md`).

use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use nexa_runtime_core::RuntimeError;

use crate::cancel::CancellationToken;
use crate::runtime::{Inner, spawn_task};
use crate::sched::Task;
use crate::task::Abortable;
use crate::task::JoinHandle;
use crate::wakers::lock;

/// Outcome of draining a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScopeReport {
    /// Tasks ever spawned through the scope.
    pub spawned: usize,
    /// Tasks cancelled cooperatively.
    pub cancelled: u64,
    /// Tasks force-dropped after the grace period.
    pub forced: u64,
    /// Tasks still alive when the drain gave up (a leak).
    pub leaked: usize,
    /// Wall time spent draining.
    pub elapsed: Duration,
}

impl ScopeReport {
    /// True when the scope drained without leaks.
    pub fn is_clean(&self) -> bool {
        self.leaked == 0
    }
}

/// A cancellation scope for a group of tasks.
pub struct TaskScope {
    inner: Arc<Inner>,
    token: CancellationToken,
    name: String,
    tasks: Mutex<Vec<(Weak<Task>, u64)>>, // (task, polls at registration)
    spawned: Mutex<usize>,
}

impl std::fmt::Debug for TaskScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskScope")
            .field("name", &self.name)
            .field("spawned", &self.spawned)
            .field("live", &self.live())
            .finish()
    }
}

impl TaskScope {
    pub(crate) fn new(
        inner: Arc<Inner>,
        parent: &CancellationToken,
        name: impl Into<String>,
    ) -> Self {
        TaskScope {
            inner,
            token: parent.child(),
            name: name.into(),
            tasks: Mutex::new(Vec::new()),
            spawned: Mutex::new(0),
        }
    }

    /// Scope name (diagnostics).
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The scope's cancellation token. Cancelling it cancels every member.
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }

    /// True once the scope was cancelled (by itself, a parent or shutdown).
    pub fn is_cancelled(&self) -> bool {
        self.token.is_cancelled()
    }

    /// Spawns a task that belongs to this scope.
    pub fn spawn<F, T>(&self, future: F) -> Result<JoinHandle<T>, RuntimeError>
    where
        F: std::future::Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        let (handle, task) = spawn_task(&self.inner, None, self.token.child(), future)?;
        lock(&self.tasks).push((Arc::downgrade(&task), task.poll_count()));
        *lock(&self.spawned) += 1;
        Ok(handle)
    }

    /// Number of scope members whose task object is still alive.
    pub fn live(&self) -> usize {
        let mut members = lock(&self.tasks);
        members.retain(|(weak, _)| weak.strong_count() > 0);
        members.len()
    }

    /// Tasks spawned through this scope so far.
    pub fn spawned(&self) -> usize {
        *lock(&self.spawned)
    }

    /// Cancels every member (cooperative: they see it at their next poll).
    pub fn cancel(&self) {
        self.token
            .cancel_with(&format!("scope `{}` cancelled", self.name));
        for (weak, _) in lock(&self.tasks).iter() {
            if let Some(task) = weak.upgrade() {
                task.request_stop();
            }
        }
    }

    /// Cancels, drains within `grace`, then force-drops the remainder.
    pub fn shutdown(&self, grace: Duration) -> ScopeReport {
        let started = Instant::now();
        let spawned = self.spawned();
        self.cancel();
        let deadline = started + grace;
        while Instant::now() < deadline && self.live() > 0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        // Force-drop stragglers so the scope cannot outlive its owner.
        let mut forced = 0u64;
        let guard = lock(&self.tasks);
        for (weak, _) in guard.iter() {
            if let Some(task) = weak.upgrade() {
                task.force_drop();
                forced += 1;
            }
        }
        drop(guard);
        let leaked = self.live();
        let stats = self.inner.stats();
        ScopeReport {
            spawned,
            cancelled: stats.cancelled,
            forced,
            leaked,
            elapsed: started.elapsed(),
        }
    }
}

impl Drop for TaskScope {
    fn drop(&mut self) {
        // Dropping a scope is itself a structural guarantee: members are
        // cancelled and force-dropped rather than left running. Waiting would
        // be unsafe here (Drop can run on a worker thread inside a poll).
        self.token
            .cancel_with(&format!("scope `{}` dropped", self.name));
        for (weak, _) in lock(&self.tasks).iter() {
            if let Some(task) = weak.upgrade() {
                task.force_drop();
            }
        }
    }
}
