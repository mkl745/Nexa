//! Task identities, join errors and join handles.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll};

use crate::cancel::CancellationToken;
use crate::deadlock::{self, TaskId, WaitEdge};
use crate::wakers::Completion;

/// Why a joined task did not produce a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JoinError {
    /// The future panicked; the payload message is lossy-formatted.
    Panicked(String),
    /// The task was cancelled before it completed.
    Cancelled,
    /// Joining would have closed a wait cycle, so the runtime refused to park.
    Deadlock {
        /// `task#1 -> task#2 -> task#1`
        path: String,
    },
    /// The runtime shut down and force-dropped the task.
    RuntimeShutdown,
}

impl JoinError {
    /// True for cancellation (including shutdown-driven cancellation).
    pub fn is_cancelled(&self) -> bool {
        matches!(self, JoinError::Cancelled | JoinError::RuntimeShutdown)
    }

    /// Stable machine token.
    pub fn kind_str(&self) -> &'static str {
        match self {
            JoinError::Panicked(_) => "panicked",
            JoinError::Cancelled => "cancelled",
            JoinError::Deadlock { .. } => "deadlock",
            JoinError::RuntimeShutdown => "runtime_shutdown",
        }
    }
}

impl fmt::Display for JoinError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            JoinError::Panicked(msg) => write!(f, "task panicked: {msg}"),
            JoinError::Cancelled => f.write_str("task cancelled"),
            JoinError::Deadlock { path } => write!(f, "deadlock while joining: {path}"),
            JoinError::RuntimeShutdown => f.write_str("task dropped by runtime shutdown"),
        }
    }
}

impl std::error::Error for JoinError {}

pub(crate) type TaskCompletion<T> = Arc<Completion<Result<T, JoinError>>>;

/// What a handle may ask of its task object without keeping it alive.
pub(crate) trait Abortable: Send + Sync {
    /// Sets the cancellation flag and re-queues the task so it observes it.
    ///
    /// Deliberately does **not** touch the task's future: `abort()` may be
    /// called from inside the very future being aborted, and taking the future
    /// lock there would self-deadlock on the executor thread.
    fn request_stop(&self);
}

/// Handle-side control block. Holds only a `Weak` task reference.
#[derive(Debug)]
pub(crate) struct TaskControl {
    pub(crate) id: TaskId,
    pub(crate) cancel: CancellationToken,
    pub(crate) task: Mutex<Weak<dyn Abortable>>,
}

/// Handle to a spawned task or blocking job.
pub struct JoinHandle<T> {
    pub(crate) id: TaskId,
    pub(crate) completion: TaskCompletion<T>,
    pub(crate) control: Option<Arc<TaskControl>>,
    pub(crate) wait_edge: Option<WaitEdge>,
}

impl<T> fmt::Debug for JoinHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JoinHandle")
            .field("id", &self.id)
            .field("finished", &self.completion.is_complete())
            .field("aborted", &self.is_aborted())
            .finish()
    }
}

impl<T> JoinHandle<T> {
    /// Task id (unique per process).
    pub fn id(&self) -> TaskId {
        self.id
    }

    /// Requests cancellation; the task stops at its next poll. Idempotent.
    pub fn abort(&self) {
        if let Some(control) = &self.control {
            control.cancel.cancel_with("abort requested");
            let task = control.task.lock().ok().and_then(|weak| weak.upgrade());
            if let Some(task) = task {
                task.request_stop();
            }
        }
    }

    /// Id recorded by the control block (equal to [`JoinHandle::id`]).
    pub fn control_id(&self) -> Option<TaskId> {
        self.control.as_ref().map(|c| c.id)
    }

    /// True once cancellation was requested.
    pub fn is_aborted(&self) -> bool {
        self.control
            .as_ref()
            .is_some_and(|c| c.cancel.is_cancelled())
    }

    /// True once the result is available.
    pub fn is_finished(&self) -> bool {
        self.completion.is_complete()
    }

    /// Cancellation token of the task, for `with_cancel`-style composition.
    pub fn cancellation(&self) -> Option<CancellationToken> {
        self.control.as_ref().map(|c| c.cancel.clone())
    }
}

impl<T> Future for JoinHandle<T> {
    type Output = Result<T, JoinError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Poll::Ready(value) = this.completion.poll_take(cx) {
            this.wait_edge = None;
            return Poll::Ready(value);
        }
        // Park: register the wait edge so join cycles are reported, not hung.
        if this.wait_edge.is_none()
            && let Some(waiter) = deadlock::current_task()
        {
            match deadlock::begin_wait(waiter, this.id) {
                Ok(edge) => this.wait_edge = Some(edge),
                Err(cycle) => {
                    return Poll::Ready(Err(JoinError::Deadlock { path: cycle.path() }));
                }
            }
        }
        Poll::Pending
    }
}

impl<T> Drop for JoinHandle<T> {
    fn drop(&mut self) {
        // Dropping the handle clears its wait edge; the task keeps running
        // (fire-and-forget) unless the caller aborted it explicitly.
        self.wait_edge = None;
    }
}

/// Builds a control block for `task`.
pub(crate) fn control_for(
    id: TaskId,
    cancel: CancellationToken,
    task: Weak<dyn Abortable>,
) -> Arc<TaskControl> {
    Arc::new(TaskControl {
        id,
        cancel,
        task: Mutex::new(task),
    })
}
