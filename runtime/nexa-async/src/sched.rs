//! The executor: task objects, a shared run queue and worker threads.
//!
//! # Scheduling model
//!
//! One bounded **global FIFO run queue** protected by a mutex, served by a fixed
//! set of worker threads. This is *not* a work-stealing deque pool: stealing
//! requires per-worker deques and `unsafe` pointer juggling for the steal
//! protocol, which the workspace forbids. The consequence is documented and
//! measured (`docs/runtime/ASYNC_MODEL.md`, `reports/PHASE_08_REPORT.md`): one
//! mutex per scheduling decision, and no locality. It is a correct scheduler,
//! not a scalable one.
//!
//! # What a task is
//!
//! A `Pin<Box<dyn Future>>` plus a cancellation token, a completion cell for the
//! joiner, and a failure hook. `Task` implements [`std::task::Wake`], so wakers
//! are built with `Waker::from(Arc<Task>)` — no `unsafe` waker construction.
//!
//! # Cancellation
//!
//! Cooperative: the token is checked before every poll, and the future is
//! dropped when it is set. A task that never yields cannot be interrupted
//! (same guarantee as any cooperative runtime); shutdown additionally force-
//! drops futures under the future mutex.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, Weak};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;

use nexa_runtime_core::{ResourceClass, ResourceGuard, ResourceRegistry};
use nexa_runtime_core::resource::lock;

use crate::cancel::CancellationToken;
use crate::deadlock::{self, TaskId};
use crate::task::{Abortable, JoinError};

pub(crate) type BoxFuture = Pin<Box<dyn Future<Output = ()> + Send + 'static>>;

/// Failure hook stored on a task: delivers a join error when the task ends
/// without a value (panic, cancellation, forced drop).
pub(crate) type FailureHook = Box<dyn FnOnce(JoinError) + Send>;

/// Hard cap on the run queue. Reaching it means the executor is being flooded
/// faster than it can drain; new work is dropped as cancelled rather than
/// growing memory without bound.
const MAX_QUEUED_TASKS: usize = 1_000_000;

/// Formats a panic payload.
pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "<non-string panic payload>".to_string()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Outcome {
    Completed,
    Cancelled,
    Panicked(String),
    Forced,
}

/// Counters maintained by the scheduler.
#[derive(Debug, Default)]
pub(crate) struct TaskMetrics {
    pub(crate) spawned: AtomicU64,
    pub(crate) completed: AtomicU64,
    pub(crate) cancelled: AtomicU64,
    pub(crate) panicked: AtomicU64,
    pub(crate) forced: AtomicU64,
    pub(crate) polls: AtomicU64,
    pub(crate) queue_peak: AtomicU64,
}

/// A spawned task.
pub(crate) struct Task {
    pub(crate) id: TaskId,
    pub(crate) name: Option<String>,
    fut: Mutex<Option<BoxFuture>>,
    sched: Arc<Sched>,
    cancel: CancellationToken,
    fail: Mutex<Option<FailureHook>>,
    done: AtomicBool,
    polls: AtomicU64,
    guard: Mutex<Option<ResourceGuard>>,
    self_ref: OnceLock<Weak<Task>>,
}

impl std::fmt::Debug for Task {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Task")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("done", &self.done.load(Ordering::Relaxed))
            .field("polls", &self.polls.load(Ordering::Relaxed))
            .finish()
    }
}

impl Wake for Task {
    fn wake(self: Arc<Self>) {
        let sched = Arc::clone(&self.sched);
        sched.enqueue(self);
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.sched.enqueue(Arc::clone(self));
    }
}

impl Abortable for Task {
    fn request_stop(&self) {
        if let Some(task) = self.self_ref.get().and_then(Weak::upgrade) {
            self.sched.enqueue(task);
        }
    }
}

impl Task {
    pub(crate) fn poll_count(&self) -> u64 {
        self.polls.load(Ordering::Relaxed)
    }

    fn deliver(&self, err: JoinError) {
        let hook = lock(&self.fail).take();
        if let Some(hook) = hook {
            hook(err);
        }
    }

    fn finish(&self, outcome: Outcome) {
        if self.done.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(guard) = lock(&self.guard).take() {
            drop(guard);
        }
        let metrics = &self.sched.metrics;
        match outcome {
            Outcome::Completed => {
                metrics.completed.fetch_add(1, Ordering::Relaxed);
            }
            Outcome::Cancelled => {
                metrics.cancelled.fetch_add(1, Ordering::Relaxed);
                self.deliver(JoinError::Cancelled);
            }
            Outcome::Panicked(message) => {
                metrics.panicked.fetch_add(1, Ordering::Relaxed);
                self.deliver(JoinError::Panicked(message));
            }
            Outcome::Forced => {
                metrics.forced.fetch_add(1, Ordering::Relaxed);
                self.deliver(JoinError::RuntimeShutdown);
            }
        }
        self.sched.live.fetch_sub(1, Ordering::AcqRel);
        lock(&self.sched.tasks).remove(&self.id);
    }

    /// Drops the future without waiting for a poll. Returns false when a worker
    /// holds the future lock (i.e. a poll is in flight).
    pub(crate) fn force_drop(&self) -> bool {
        let mut guard = match self.fut.try_lock() {
            Ok(guard) => guard,
            Err(std::sync::TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return false,
        };
        if guard.take().is_some() {
            drop(guard);
            self.finish(Outcome::Forced);
            true
        } else {
            false
        }
    }
}

/// The executor's shared state.
#[derive(Debug)]
pub(crate) struct Sched {
    queue: Mutex<VecDeque<Arc<Task>>>,
    signal: Condvar,
    running: AtomicBool,
    live: AtomicUsize,
    /// Strong references: the scheduler owns a live task until it finishes, so
    /// a future that parks without registering a waker (e.g. `pending()`) stays
    /// findable and can be force-dropped at shutdown instead of silently
    /// vanishing with an unfinished `JoinHandle`.
    tasks: Mutex<HashMap<TaskId, Arc<Task>>>,
    pub(crate) metrics: TaskMetrics,
    pub(crate) ledger: Option<Arc<ResourceRegistry>>,
}

impl Sched {
    pub(crate) fn new(ledger: Option<Arc<ResourceRegistry>>) -> Arc<Sched> {
        Arc::new(Sched {
            queue: Mutex::new(VecDeque::new()),
            signal: Condvar::new(),
            running: AtomicBool::new(true),
            live: AtomicUsize::new(0),
            tasks: Mutex::new(HashMap::new()),
            metrics: TaskMetrics::default(),
            ledger,
        })
    }

    pub(crate) fn live(&self) -> usize {
        self.live.load(Ordering::Acquire)
    }

    pub(crate) fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub(crate) fn queued(&self) -> usize {
        lock(&self.queue).len()
    }

    fn enqueue(&self, task: Arc<Task>) {
        if !self.running.load(Ordering::Acquire) {
            // The executor is stopping; force a cancellation so the joiner is
            // released instead of waiting forever.
            task.force_drop();
            return;
        }
        {
            let mut queue = lock(&self.queue);
            if queue.len() >= MAX_QUEUED_TASKS {
                // Pathological: refuse to grow the queue without bound.
                drop(queue);
                task.force_drop();
                return;
            }
            queue.push_back(task);
            let len = queue.len() as u64;
            self.metrics.queue_peak.fetch_max(len, Ordering::Relaxed);
        }
        self.signal.notify_one();
    }

    /// Re-queues every live task so parked wakers observe cancellation.
    pub(crate) fn rewake_all(&self) {
        let tasks: Vec<Arc<Task>> = lock(&self.tasks).values().cloned().collect();
        for task in tasks {
            self.enqueue(task);
        }
    }

    /// Force-drops every task whose future lock is free. Returns the count.
    pub(crate) fn force_drop_all(&self) -> usize {
        let tasks: Vec<Arc<Task>> = lock(&self.tasks).values().cloned().collect();
        tasks.iter().filter(|task| task.force_drop()).count()
    }

    pub(crate) fn task_ids(&self) -> Vec<TaskId> {
        let mut ids: Vec<TaskId> = lock(&self.tasks).keys().copied().collect();
        ids.sort();
        ids
    }

    fn register(&self, task: Arc<Task>) {
        self.live.fetch_add(1, Ordering::AcqRel);
        self.metrics.spawned.fetch_add(1, Ordering::Relaxed);
        lock(&self.tasks).insert(task.id, Arc::clone(&task));
    }

    fn stop(&self) {
        self.running.store(false, Ordering::Release);
        self.signal.notify_all();
    }

    fn next_task(&self) -> Option<Arc<Task>> {
        let mut queue = lock(&self.queue);
        loop {
            if let Some(task) = queue.pop_front() {
                return Some(task);
            }
            if !self.running.load(Ordering::Acquire) {
                return None;
            }
            let (guard, _) = match self.signal.wait_timeout(queue, Duration::from_millis(20)) {
                Ok(pair) => pair,
                Err(poisoned) => poisoned.into_inner(),
            };
            queue = guard;
        }
    }
}

impl Sched {
    /// Creates and registers a task. Returns the task object.
    pub(crate) fn spawn(
        self: &Arc<Self>,
        future: BoxFuture,
        cancel: CancellationToken,
        fail: FailureHook,
        name: Option<String>,
    ) -> Result<Arc<Task>, nexa_runtime_core::RuntimeError> {
        if !self.running.load(Ordering::Acquire) {
            return Err(nexa_runtime_core::RuntimeError::new(
                nexa_runtime_core::ErrorKind::Lifecycle,
                "executor is shutting down",
            ));
        }
        // Accounting is taken before the task exists so a limit failure never
        // leaves a half-registered task behind.
        let guard = match &self.ledger {
            Some(ledger) => Some(ledger.acquire(ResourceClass::Task, 0)?),
            None => None,
        };
        let task = Arc::new(Task {
            id: TaskId::next(),
            name,
            fut: Mutex::new(Some(future)),
            sched: Arc::clone(self),
            cancel,
            fail: Mutex::new(Some(fail)),
            done: AtomicBool::new(false),
            polls: AtomicU64::new(0),
            guard: Mutex::new(guard),
            self_ref: OnceLock::new(),
        });
        let _ = task.self_ref.set(Arc::downgrade(&task));
        self.register(Arc::clone(&task));
        self.enqueue(Arc::clone(&task));
        Ok(task)
    }
}

fn poll_task(task: &Arc<Task>) {
    let waker: Waker = Waker::from(Arc::clone(task));
    let mut cx = Context::from_waker(&waker);
    let outcome = {
        let mut guard = lock(&task.fut);
        match guard.as_mut() {
            None => return,
            Some(future) => {
                if task.cancel.is_cancelled() {
                    *guard = None;
                    Outcome::Cancelled
                } else {
                    task.polls.fetch_add(1, Ordering::Relaxed);
                    task.sched.metrics.polls.fetch_add(1, Ordering::Relaxed);
                    let previous = deadlock::current_task();
                    deadlock::set_current(Some(task.id));
                    let polled = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        future.as_mut().poll(&mut cx)
                    }));
                    deadlock::set_current(previous);
                    match polled {
                        Ok(Poll::Ready(())) => {
                            *guard = None;
                            Outcome::Completed
                        }
                        Ok(Poll::Pending) => return,
                        Err(payload) => {
                            *guard = None;
                            Outcome::Panicked(panic_message(&*payload))
                        }
                    }
                }
            }
        }
    };
    task.finish(outcome);
}

/// Runs one worker thread until the scheduler stops.
pub(crate) fn worker_loop(sched: Arc<Sched>) {
    while let Some(task) = sched.next_task() {
        poll_task(&task);
        // Drop our strong reference before parking so finished tasks are freed
        // rather than held by the worker.
        drop(task);
    }
}

/// Stops the scheduler and joins the given worker handles.
pub(crate) fn stop_workers(
    sched: &Arc<Sched>,
    workers: &Mutex<Vec<std::thread::JoinHandle<()>>>,
) {
    sched.stop();
    let handles = std::mem::take(&mut *lock(workers));
    for handle in handles {
        let _ = handle.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panic_payload_formatting_is_lossy_but_never_panics() {
        let a: Box<dyn Any + Send> = Box::new("boom");
        assert_eq!(panic_message(&*a), "boom");
        let b: Box<dyn Any + Send> = Box::new(String::from("bang"));
        assert_eq!(panic_message(&*b), "bang");
        let c: Box<dyn Any + Send> = Box::new(42u32);
        assert_eq!(panic_message(&*c), "<non-string panic payload>");
    }
}
