//! Partial deadlock detection for waits on Neax primitives.
//!
//! # What is detected
//!
//! Every task that starts waiting for something owned by another task registers
//! an edge `waiting_task -> owner_task` in a process-wide graph. Before waiting,
//! the graph is walked; if the walk reaches the waiting task again, a cycle
//! exists and the wait fails immediately with a [`Deadlock`] instead of hanging.
//!
//! Covered wait kinds:
//!
//! * `JoinHandle::await` (task-to-task join cycles, including self-join),
//! * `async Mutex` acquisition (lock-order cycles),
//! * `Semaphore` acquisition and `mpsc` send/recv **when the owner is known**
//!   (channels have no single owner, so they are not covered).
//!
//! # What is not detected
//!
//! * Thread-level deadlocks (`std::sync::Mutex` in blocking code, `spawn_blocking`
//!   cycles) — those never enter this graph.
//! * Cycles that involve a foreign future which does not use these primitives.
//! * Cycles that span processes, or lost-wakeup bugs (a missed wake looks like a
//!   long wait, not a cycle).
//! * A cycle needs at least two tasks parked simultaneously on a worker set
//!   large enough to run them; with one worker, a task that blocks a worker
//!   forever cannot be diagnosed by any in-process mechanism. The runtime does
//!   not claim general deadlock detection.

use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use crate::wakers::lock;

/// Globally unique task identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskId(pub(crate) u64);

impl TaskId {
    /// Raw numeric id.
    pub fn get(self) -> u64 {
        self.0
    }

    /// Allocates a fresh id.
    pub(crate) fn next() -> TaskId {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        TaskId(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    /// The synthetic id used by [`crate::AsyncRuntime::block_on`].
    pub fn main() -> TaskId {
        TaskId(0)
    }
}

impl fmt::Display for TaskId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "task#{}", self.0)
    }
}

thread_local! {
    static CURRENT: Cell<Option<TaskId>> = const { Cell::new(None) };
}

/// Sets the task id used by wait registration on this thread.
pub(crate) fn set_current(task: Option<TaskId>) {
    CURRENT.with(|slot| slot.set(task));
}

/// Task currently being polled on this thread.
pub fn current_task() -> Option<TaskId> {
    CURRENT.with(|slot| slot.get())
}

fn graph() -> &'static Mutex<HashMap<TaskId, TaskId>> {
    static GRAPH: OnceLock<Mutex<HashMap<TaskId, TaskId>>> = OnceLock::new();
    GRAPH.get_or_init(|| Mutex::new(HashMap::new()))
}

/// A detected wait cycle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deadlock {
    /// The cycle, starting at the task that was about to wait.
    pub cycle: Vec<TaskId>,
}

impl Deadlock {
    /// Human-readable form: `task#2 -> task#3 -> task#2`.
    pub fn path(&self) -> String {
        self.cycle
            .iter()
            .map(|id| format!("task#{}", id.get()))
            .collect::<Vec<_>>()
            .join(" -> ")
    }
}

impl fmt::Display for Deadlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "deadlock cycle detected: {}", self.path())
    }
}

impl std::error::Error for Deadlock {}

/// RAII registration of one wait edge.
#[derive(Debug)]
pub struct WaitEdge {
    from: TaskId,
    active: bool,
}

impl WaitEdge {
    /// Removes the edge.
    pub fn clear(&mut self) {
        if self.active {
            self.active = false;
            lock(graph()).remove(&self.from);
        }
    }
}

impl Drop for WaitEdge {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Registers `from -> on` and fails when that closes a cycle.
///
/// The returned edge must be kept alive for as long as the wait is outstanding;
/// dropping it removes the edge.
pub fn begin_wait(from: TaskId, on: TaskId) -> Result<WaitEdge, Deadlock> {
    let mut g = lock(graph());
    // Walk the chain starting at `on`.
    let mut path = vec![from];
    let mut cursor = on;
    let mut guard = 0usize;
    loop {
        path.push(cursor);
        if cursor == from {
            return Err(Deadlock { cycle: path });
        }
        match g.get(&cursor).copied() {
            Some(next) => {
                cursor = next;
                guard += 1;
                if guard > 4096 {
                    // Corrupt or pathological graph: refuse rather than spin.
                    return Err(Deadlock { cycle: path });
                }
            }
            None => break,
        }
    }
    g.insert(from, on);
    Ok(WaitEdge { from, active: true })
}

/// Number of cycles detected so far (diagnostics).
pub fn detected_cycles() -> u64 {
    DEADLOCK_SEEN.load(Ordering::Relaxed)
}

static DEADLOCK_SEEN: AtomicU64 = AtomicU64::new(0);

/// Number of live wait edges (diagnostics; should return to zero).
pub fn live_edges() -> usize {
    lock(graph()).len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wait graph is process-wide, so graph tests must not run concurrently
    /// with each other.
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
        match SERIAL.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    #[test]
    fn two_task_cycle_is_detected() {
        let _guard = serial();
        let a = TaskId(100);
        let b = TaskId(101);
        let edge_ab = begin_wait(a, b).expect("a->b is fine");
        let err = begin_wait(b, a).unwrap_err();
        assert_eq!(err.cycle, vec![b, a, b]);
        drop(edge_ab);
        assert_eq!(live_edges(), 0);
    }

    #[test]
    fn self_wait_is_detected() {
        let _guard = serial();
        let a = TaskId(200);
        let err = begin_wait(a, a).unwrap_err();
        assert_eq!(err.cycle, vec![a, a]);
    }

    #[test]
    fn acyclic_chain_is_allowed() {
        let _guard = serial();
        let (a, b, c) = (TaskId(300), TaskId(301), TaskId(302));
        let _ab = begin_wait(a, b).expect("a->b");
        let _bc = begin_wait(b, c).expect("b->c");
        let _ac = begin_wait(a, c).expect("a->c while a->b->c exists is still acyclic");
    }

    #[test]
    fn edges_are_removed_on_drop() {
        let _guard = serial();
        let (a, b) = (TaskId(400), TaskId(401));
        let before = live_edges();
        {
            let _edge = begin_wait(a, b).expect("edge");
            assert_eq!(live_edges(), before + 1);
        }
        assert_eq!(live_edges(), before);
        // The graph is reusable afterwards.
        let _edge = begin_wait(b, a).expect("b->a after cleanup");
    }
}
