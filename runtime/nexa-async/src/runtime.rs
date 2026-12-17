//! The async runtime facade: workers, timers, blocking pool and shutdown.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Wake, Waker};
use std::time::{Duration, Instant};

use nexa_runtime_core::resource::lock;
use nexa_runtime_core::{ErrorKind, ResourceRegistry, RuntimeError};

use crate::blocking::{BlockingConfig, BlockingMetrics, BlockingPool};
use crate::cancel::CancellationToken;
use crate::deadlock::{self, TaskId};
use crate::sched::{Sched, stop_workers, worker_loop};
use crate::sync::Semaphore;
use crate::task::{JoinError, JoinHandle, TaskCompletion, control_for};
use crate::timer::{Sleep, Timer};
use crate::wakers::Completion;

/// Async runtime configuration.
#[derive(Debug, Clone)]
pub struct AsyncConfig {
    /// Instance name used for thread names and diagnostics.
    pub name: String,
    /// Number of executor worker threads (>= 1).
    pub workers: usize,
    /// Blocking-pool limits.
    pub blocking: BlockingConfig,
    /// How long `spawn_blocking` waits for queue space before failing.
    pub submit_timeout: Duration,
    /// Optional resource ledger shared with [`nexa_runtime_core::Runtime`]; when
    /// present every task holds a `Task`-class guard and limits are enforced.
    pub ledger: Option<Arc<ResourceRegistry>>,
}

impl Default for AsyncConfig {
    fn default() -> Self {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        AsyncConfig {
            name: "nexa-async".to_string(),
            workers: workers.clamp(1, 64),
            blocking: BlockingConfig::default(),
            submit_timeout: Duration::from_millis(500),
            ledger: None,
        }
    }
}

impl AsyncConfig {
    /// Builder: number of executor workers.
    pub fn with_workers(mut self, workers: usize) -> Self {
        self.workers = workers.max(1);
        self
    }

    /// Builder: instance name.
    pub fn with_name(mut self, name: impl Into<String>) -> Self {
        self.name = name.into();
        self
    }

    /// Builder: blocking pool limits.
    pub fn with_blocking(mut self, blocking: BlockingConfig) -> Self {
        self.blocking = blocking;
        self
    }

    /// Builder: how long `spawn_blocking` waits for queue space before it
    /// reports backpressure. Short values make overload surface quickly.
    pub fn with_submit_timeout(mut self, timeout: Duration) -> Self {
        self.submit_timeout = timeout;
        self
    }

    /// Builder: shares a resource ledger so task limits are enforced.
    pub fn with_ledger(mut self, ledger: Arc<ResourceRegistry>) -> Self {
        self.ledger = Some(ledger);
        self
    }
}

/// Snapshot of runtime counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsyncStats {
    /// Tasks spawned.
    pub spawned: u64,
    /// Tasks that returned normally.
    pub completed: u64,
    /// Tasks cancelled cooperatively.
    pub cancelled: u64,
    /// Tasks whose future panicked.
    pub panicked: u64,
    /// Tasks force-dropped by shutdown.
    pub forced: u64,
    /// Future polls executed.
    pub polls: u64,
    /// Live (not finished) tasks.
    pub live: u64,
    /// Peak run-queue length.
    pub queue_peak: u64,
    /// Currently queued tasks.
    pub queued: u64,
    /// Blocking-pool counters.
    pub blocking: BlockingMetrics,
    /// Pending timer registrations.
    pub timers_pending: u64,
    /// Wait cycles detected process-wide.
    pub deadlocks_detected: u64,
}

impl AsyncStats {
    /// Renders one greppable line.
    pub fn render(&self) -> String {
        format!(
            "tasks spawned={} completed={} cancelled={} panicked={} forced={} live={} queued={} queue_peak={} polls={} | {} | timers_pending={} deadlocks={}",
            self.spawned,
            self.completed,
            self.cancelled,
            self.panicked,
            self.forced,
            self.live,
            self.queued,
            self.queue_peak,
            self.polls,
            self.blocking,
            self.timers_pending,
            self.deadlocks_detected,
        )
    }
}

/// Outcome of shutting down the async runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AsyncShutdownReport {
    /// Tasks that finished before the deadline.
    pub tasks_completed: u64,
    /// Tasks cancelled cooperatively during shutdown.
    pub tasks_cancelled: u64,
    /// Tasks whose futures had to be dropped by the runtime.
    pub tasks_forced: u64,
    /// Tasks still registered after the deadline (a leak, by definition).
    pub tasks_leaked: u64,
    /// Blocking jobs completed during shutdown.
    pub blocking_completed: u64,
    /// Wall time spent.
    pub elapsed: Duration,
}

impl AsyncShutdownReport {
    /// True when nothing was leaked.
    pub fn is_clean(&self) -> bool {
        self.tasks_leaked == 0
    }
}

pub(crate) struct Inner {
    sched: Arc<Sched>,
    timer: Arc<Timer>,
    blocking: Arc<BlockingPool>,
    root: CancellationToken,
    config: AsyncConfig,
    workers: Mutex<Vec<std::thread::JoinHandle<()>>>,
    started: Instant,
    stopping: AtomicBool,
    report: Mutex<Option<AsyncShutdownReport>>,
}

impl std::fmt::Debug for Inner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsyncRuntime")
            .field("name", &self.config.name)
            .field("workers", &lock(&self.workers).len())
            .field("live_tasks", &self.sched.live())
            .finish()
    }
}

/// The async runtime: workers + timer driver + blocking pool.
///
/// Cloning is cheap (one `Arc`) and gives another handle to the same runtime.
#[derive(Clone, Debug)]
pub struct AsyncRuntime {
    inner: Arc<Inner>,
}

impl AsyncRuntime {
    /// Creates and starts the runtime.
    pub fn new(config: AsyncConfig) -> Result<AsyncRuntime, RuntimeError> {
        if config.workers == 0 {
            return Err(RuntimeError::config("workers must be >= 1"));
        }
        let sched = Sched::new(config.ledger.clone());
        let timer = Arc::new(
            Timer::start(&config.name)
                .map_err(|err| RuntimeError::new(ErrorKind::Io, format!("timer thread: {err}")))?,
        );
        let blocking = Arc::new(BlockingPool::new(&config.name, config.blocking));
        let root = CancellationToken::root();

        let mut handles = Vec::with_capacity(config.workers);
        for index in 0..config.workers {
            let sched_for_worker = Arc::clone(&sched);
            let name = format!("{}-worker{}", config.name, index);
            match std::thread::Builder::new()
                .name(name)
                .spawn(move || worker_loop(sched_for_worker))
            {
                Ok(handle) => handles.push(handle),
                Err(err) => {
                    // Roll back the workers that did start before failing.
                    let started = Mutex::new(std::mem::take(&mut handles));
                    stop_workers(&sched, &started);
                    timer.shutdown();
                    blocking.shutdown(Duration::from_millis(50));
                    return Err(RuntimeError::new(
                        ErrorKind::Io,
                        format!("worker thread: {err}"),
                    ));
                }
            }
        }

        Ok(AsyncRuntime {
            inner: Arc::new(Inner {
                sched,
                timer,
                blocking,
                root,
                config,
                workers: Mutex::new(handles),
                started: Instant::now(),
                stopping: AtomicBool::new(false),
                report: Mutex::new(None),
            }),
        })
    }

    /// Spawns a task under the runtime's root token.
    pub fn spawn<F, T>(&self, future: F) -> Result<JoinHandle<T>, RuntimeError>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        self.spawn_named_in(None, self.inner.root.child(), future)
    }

    /// Spawns a named task (name appears in diagnostics and panics).
    pub fn spawn_named<F, T>(
        &self,
        name: impl Into<String>,
        future: F,
    ) -> Result<JoinHandle<T>, RuntimeError>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        self.spawn_named_in(Some(name.into()), self.inner.root.child(), future)
    }

    /// Spawns a task that is cancelled when `cancel` is.
    pub fn spawn_with_token<F, T>(
        &self,
        cancel: CancellationToken,
        future: F,
    ) -> Result<JoinHandle<T>, RuntimeError>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        self.spawn_named_in(None, cancel, future)
    }

    pub(crate) fn spawn_named_in<F, T>(
        &self,
        name: Option<String>,
        cancel: CancellationToken,
        future: F,
    ) -> Result<JoinHandle<T>, RuntimeError>
    where
        F: Future<Output = T> + Send + 'static,
        T: Send + 'static,
    {
        spawn_task(&self.inner, name, cancel, future).map(|(handle, _task)| handle)
    }

    /// Runs `f` on the blocking pool.
    pub fn spawn_blocking<F, T>(&self, f: F) -> Result<JoinHandle<T>, RuntimeError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        self.inner
            .blocking
            .spawn(f, self.inner.config.submit_timeout)
    }

    /// A future that resolves after `duration`.
    pub fn sleep(&self, duration: Duration) -> Sleep {
        self.inner.timer.sleep(duration)
    }

    /// Runs `future` with a deadline.
    pub async fn timeout<F: Future>(
        &self,
        duration: Duration,
        future: F,
    ) -> Result<F::Output, Elapsed> {
        let mut sleep = std::pin::pin!(self.sleep(duration));
        let mut future = std::pin::pin!(future);
        std::future::poll_fn(move |cx| {
            if let Poll::Ready(value) = future.as_mut().poll(cx) {
                return Poll::Ready(Ok(value));
            }
            if sleep.as_mut().poll(cx).is_ready() {
                return Poll::Ready(Err(Elapsed));
            }
            Poll::Pending
        })
        .await
    }

    /// Runs `future` to completion on the calling thread.
    ///
    /// Tasks spawned inside it run on the worker pool. The calling thread is
    /// parked (not spun) between polls.
    pub fn block_on<F: Future>(&self, future: F) -> F::Output {
        let parker = Arc::new(Parker::default());
        let waker: Waker = Waker::from(Arc::clone(&parker));
        let mut cx = Context::from_waker(&waker);
        let mut future = std::pin::pin!(future);
        let previous = deadlock::current_task();
        deadlock::set_current(Some(TaskId::main()));
        loop {
            if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
                deadlock::set_current(previous);
                return value;
            }
            parker.park();
        }
    }

    /// Root cancellation token: cancelling it cancels every task.
    pub fn root_token(&self) -> CancellationToken {
        self.inner.root.clone()
    }

    /// True while the executor accepts new tasks.
    pub fn is_running(&self) -> bool {
        self.inner.sched.is_running()
    }

    /// Live task count.
    pub fn live_tasks(&self) -> usize {
        self.inner.sched.live()
    }

    /// Uptime.
    pub fn uptime(&self) -> Duration {
        self.inner.started.elapsed()
    }

    /// Current ids of registered tasks (diagnostics).
    pub fn task_ids(&self) -> Vec<TaskId> {
        self.inner.sched.task_ids()
    }

    /// Counter snapshot.
    pub fn stats(&self) -> AsyncStats {
        self.inner.stats()
    }

    /// Builds a structured scope under this runtime's root token.
    pub fn scope(&self) -> crate::scope::TaskScope {
        crate::scope::TaskScope::new(
            Arc::clone(&self.inner),
            &self.inner.root,
            format!("{}-scope", self.inner.config.name),
        )
    }
}

impl Inner {
    pub(crate) fn stats(&self) -> AsyncStats {
        let metrics = &self.sched.metrics;
        AsyncStats {
            spawned: metrics.spawned.load(Ordering::Relaxed),
            completed: metrics.completed.load(Ordering::Relaxed),
            cancelled: metrics.cancelled.load(Ordering::Relaxed),
            panicked: metrics.panicked.load(Ordering::Relaxed),
            forced: metrics.forced.load(Ordering::Relaxed),
            polls: metrics.polls.load(Ordering::Relaxed),
            live: self.sched.live() as u64,
            queue_peak: metrics.queue_peak.load(Ordering::Relaxed),
            queued: self.sched.queued() as u64,
            blocking: self.blocking.metrics(),
            timers_pending: self.timer.pending() as u64,
            deadlocks_detected: deadlock::detected_cycles(),
        }
    }
}

impl AsyncRuntime {
    /// Shuts the runtime down: cancels every task, drains within `grace`, then
    /// force-drops stragglers and joins the threads.
    ///
    /// Idempotent: later calls return the first report.
    pub fn shutdown(&self, grace: Duration) -> AsyncShutdownReport {
        if let Some(report) = lock(&self.inner.report).clone() {
            return report;
        }
        let started_at = Instant::now();
        self.inner.stopping.store(true, Ordering::Release);

        // 1. Cooperative cancellation for everything.
        self.inner.root.cancel_with("async runtime shutdown");
        self.inner.sched.rewake_all();

        let deadline = started_at + grace;
        let half = started_at + grace / 2;
        while self.inner.sched.live() > 0 && Instant::now() < deadline {
            if Instant::now() >= half {
                self.inner.sched.force_drop_all();
            }
            self.inner.sched.rewake_all();
            std::thread::sleep(Duration::from_millis(1));
        }
        // 2. Anything still alive gets dropped and reported.
        self.inner.sched.force_drop_all();
        let leaked = self.inner.sched.live() as u64;

        // 3. Stop workers, timer driver and blocking pool.
        stop_workers(&self.inner.sched, &self.inner.workers);
        self.inner.timer.shutdown();
        let blocking_before = self.inner.blocking.metrics().completed;
        self.inner.blocking.shutdown(grace);
        let blocking_completed = self
            .inner
            .blocking
            .metrics()
            .completed
            .saturating_sub(blocking_before);

        let metrics = &self.inner.sched.metrics;
        let report = AsyncShutdownReport {
            tasks_completed: metrics.completed.load(Ordering::Relaxed),
            tasks_cancelled: metrics.cancelled.load(Ordering::Relaxed),
            tasks_forced: metrics.forced.load(Ordering::Relaxed),
            tasks_leaked: leaked,
            blocking_completed,
            elapsed: started_at.elapsed(),
        };
        *lock(&self.inner.report) = Some(report.clone());
        report
    }

    /// Creates a semaphore (re-export convenience for callers that only
    /// depend on this module).
    pub fn semaphore(&self, permits: usize) -> Semaphore {
        Semaphore::new(permits)
    }
}

/// Spawns `future` on `inner`, returning its handle and the task object (the
/// latter is used by scopes to track members).
pub(crate) fn spawn_task<F, T>(
    inner: &Arc<Inner>,
    name: Option<String>,
    cancel: CancellationToken,
    future: F,
) -> Result<(JoinHandle<T>, Arc<crate::sched::Task>), RuntimeError>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let completion: TaskCompletion<T> = Arc::new(Completion::new());
    let ok_completion = Arc::clone(&completion);
    let wrapper = async move {
        let value = future.await;
        ok_completion.complete(Ok(value));
    };
    let err_completion = Arc::clone(&completion);
    let fail = Box::new(move |err: JoinError| {
        err_completion.complete(Err(err));
    });

    let boxed: Pin<Box<dyn Future<Output = ()> + Send>> = Box::pin(wrapper);
    let task = inner.sched.spawn(boxed, cancel.clone(), fail, name)?;
    let id = task.id;
    let control = control_for(
        id,
        cancel,
        Arc::downgrade(&(Arc::clone(&task) as Arc<dyn crate::task::Abortable>)),
    );
    let handle = JoinHandle {
        id,
        completion,
        control: Some(control),
        wait_edge: None,
    };
    Ok((handle, task))
}

/// A deadline expired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Elapsed;

impl std::fmt::Display for Elapsed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("deadline elapsed")
    }
}

impl std::error::Error for Elapsed {}

#[derive(Default)]
struct Parker {
    notified: Mutex<bool>,
    signal: Condvar,
}

impl Parker {
    fn park(&self) {
        let mut guard = lock(&self.notified);
        while !*guard {
            let (next, _) = match self.signal.wait_timeout(guard, Duration::from_millis(200)) {
                Ok(pair) => pair,
                Err(poisoned) => poisoned.into_inner(),
            };
            guard = next;
        }
        *guard = false;
    }
}

impl Wake for Parker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        *lock(&self.notified) = true;
        self.signal.notify_one();
    }
}

/// Runs a future to completion on a dedicated single-threaded driver without
/// starting a runtime. Used by [`crate::blocking::block_on`].
pub(crate) fn block_on_standalone<F: Future>(future: F) -> F::Output {
    let parker = Arc::new(Parker::default());
    let waker: Waker = Waker::from(Arc::clone(&parker));
    let mut cx = Context::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    let previous = deadlock::current_task();
    deadlock::set_current(Some(TaskId::main()));
    loop {
        if let Poll::Ready(value) = future.as_mut().poll(&mut cx) {
            deadlock::set_current(previous);
            return value;
        }
        parker.park();
    }
}
