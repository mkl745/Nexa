//! Blocking-task isolation pool.
//!
//! Any operation that can block an OS thread for an unbounded time (SQLite
//! calls, DNS lookups, `TcpStream::read` on a blocking socket, `fs` syscalls)
//! must run here, never on a worker thread: a parked worker starves every
//! other task. The pool is bounded in threads *and* in queued jobs, so callers
//! get backpressure instead of an unbounded thread explosion.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle as ThreadHandle;
use std::time::{Duration, Instant};

use nexa_runtime_core::resource::lock;
use nexa_runtime_core::{ErrorKind, RuntimeError};

use crate::deadlock::TaskId;
use crate::task::{JoinError, JoinHandle, TaskCompletion};
use crate::wakers::Completion;

type Job = Box<dyn FnOnce() + Send + 'static>;

/// Blocking-pool configuration.
#[derive(Debug, Clone, Copy)]
pub struct BlockingConfig {
    /// Hard cap on concurrently running blocking threads.
    pub max_threads: usize,
    /// Hard cap on queued (not yet started) jobs; further submissions wait.
    pub max_queued: usize,
    /// Unused threads exit after this idle period (the pool then regrows).
    pub idle_timeout: Duration,
}

impl Default for BlockingConfig {
    fn default() -> Self {
        BlockingConfig {
            max_threads: 8,
            max_queued: 64,
            idle_timeout: Duration::from_secs(30),
        }
    }
}

struct PoolInner {
    queue: Mutex<VecDeque<Job>>,
    signal: Condvar,
    closed: AtomicBool,
    config: BlockingConfig,
    idle: AtomicUsize,
    threads: AtomicUsize,
    submitted: AtomicU64,
    completed: AtomicU64,
    rejected: AtomicU64,
    name: String,
}

impl fmt::Debug for PoolInner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PoolInner")
            .field("config", &self.config)
            .field("threads", &self.threads.load(Ordering::Relaxed))
            .field("idle", &self.idle.load(Ordering::Relaxed))
            .finish()
    }
}

/// Bounded pool of blocking worker threads.
#[derive(Debug)]
pub struct BlockingPool {
    inner: Arc<PoolInner>,
    workers: Mutex<Vec<ThreadHandle<()>>>,
}

impl BlockingPool {
    /// Creates a pool; threads are started on demand.
    pub fn new(name: impl Into<String>, config: BlockingConfig) -> BlockingPool {
        BlockingPool {
            inner: Arc::new(PoolInner {
                queue: Mutex::new(VecDeque::new()),
                signal: Condvar::new(),
                closed: AtomicBool::new(false),
                config,
                idle: AtomicUsize::new(0),
                threads: AtomicUsize::new(0),
                submitted: AtomicU64::new(0),
                completed: AtomicU64::new(0),
                rejected: AtomicU64::new(0),
                name: name.into(),
            }),
            workers: Mutex::new(Vec::new()),
        }
    }

    /// Runs `f` on a blocking thread, returning a joinable handle.
    ///
    /// Applies backpressure: if the queue is full the call waits up to
    /// `acquire_timeout` before returning [`ErrorKind::ResourceLimit`].
    pub fn spawn<F, T>(
        &self,
        f: F,
        acquire_timeout: Duration,
    ) -> Result<JoinHandle<T>, RuntimeError>
    where
        F: FnOnce() -> T + Send + 'static,
        T: Send + 'static,
    {
        if self.inner.closed.load(Ordering::Acquire) {
            return Err(RuntimeError::new(
                ErrorKind::Lifecycle,
                "blocking pool is shut down",
            ));
        }

        let completion: TaskCompletion<T> = Arc::new(Completion::new());
        let job_completion = Arc::clone(&completion);
        let inner = Arc::clone(&self.inner);
        let job: Job = Box::new(move || {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            match outcome {
                Ok(value) => {
                    job_completion.complete(Ok(value));
                }
                Err(payload) => {
                    job_completion
                        .complete(Err(JoinError::Panicked(crate::panic_message(&*payload))));
                }
            }
            inner.completed.fetch_add(1, Ordering::Relaxed);
        });

        self.submit(job, acquire_timeout)?;
        Ok(JoinHandle {
            id: TaskId::next(),
            completion,
            control: None,
            wait_edge: None,
        })
    }

    fn submit(&self, job: Job, acquire_timeout: Duration) -> Result<(), RuntimeError> {
        let deadline = Instant::now() + acquire_timeout;
        let mut job = Some(job);
        loop {
            {
                let mut queue = lock(&self.inner.queue);
                if self.inner.closed.load(Ordering::Acquire) {
                    return Err(RuntimeError::new(
                        ErrorKind::Lifecycle,
                        "blocking pool is shut down",
                    ));
                }
                if queue.len() < self.inner.config.max_queued {
                    queue.push_back(job.take().expect("job present"));
                    drop(queue);
                    self.inner.submitted.fetch_add(1, Ordering::Relaxed);
                    self.maybe_spawn_thread();
                    self.inner.signal.notify_one();
                    return Ok(());
                }
            }
            if Instant::now() >= deadline {
                self.inner.rejected.fetch_add(1, Ordering::Relaxed);
                return Err(RuntimeError::new(
                    ErrorKind::ResourceLimit,
                    format!(
                        "blocking queue full ({} jobs, {} threads)",
                        self.inner.config.max_queued,
                        self.inner.threads.load(Ordering::Relaxed)
                    ),
                ));
            }
            std::thread::sleep(Duration::from_micros(500));
        }
    }

    fn maybe_spawn_thread(&self) {
        let threads = self.inner.threads.load(Ordering::Acquire);
        if threads >= self.inner.config.max_threads {
            return;
        }
        if self
            .inner
            .threads
            .compare_exchange(threads, threads + 1, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let name = format!("{}-blocking", self.inner.name);
        match std::thread::Builder::new()
            .name(name)
            .spawn(move || worker_loop(inner))
        {
            Ok(handle) => lock(&self.workers).push(handle),
            Err(_) => {
                // Could not start a thread: undo the accounting so a later
                // submission can retry instead of believing a slot is busy.
                self.inner.threads.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }

    /// Jobs waiting to start.
    pub fn queued(&self) -> usize {
        lock(&self.inner.queue).len()
    }

    /// Threads currently alive.
    pub fn threads(&self) -> usize {
        self.inner.threads.load(Ordering::Relaxed)
    }

    /// True when the pool accepts no more work.
    pub fn is_closed(&self) -> bool {
        self.inner.closed.load(Ordering::Acquire)
    }

    /// Stops accepting work, drains the queue, and joins every thread.
    ///
    /// Jobs already queued are still executed (so a graceful shutdown does not
    /// discard committed database work); the wait is bounded by `grace`.
    pub fn shutdown(&self, grace: Duration) {
        self.inner.closed.store(true, Ordering::Release);
        self.inner.signal.notify_all();
        let deadline = Instant::now() + grace;
        while (!lock(&self.inner.queue).is_empty()
            || self.inner.threads.load(Ordering::Relaxed) > 0)
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(1));
        }
        let workers = std::mem::take(&mut *lock(&self.workers));
        for worker in workers {
            let _ = worker.join();
        }
    }

    /// Point-in-time counters.
    pub fn metrics(&self) -> BlockingMetrics {
        BlockingMetrics {
            submitted: self.inner.submitted.load(Ordering::Relaxed),
            completed: self.inner.completed.load(Ordering::Relaxed),
            rejected: self.inner.rejected.load(Ordering::Relaxed),
            queued: self.queued() as u64,
            threads: self.inner.threads.load(Ordering::Relaxed) as u64,
        }
    }
}

fn worker_loop(inner: Arc<PoolInner>) {
    loop {
        let job = {
            let mut queue = lock(&inner.queue);
            loop {
                if let Some(job) = queue.pop_front() {
                    break Some(job);
                }
                if inner.closed.load(Ordering::Acquire) {
                    break None;
                }
                inner.idle.fetch_add(1, Ordering::Relaxed);
                let (guard, _) = match inner.signal.wait_timeout(queue, inner.config.idle_timeout) {
                    Ok(pair) => pair,
                    Err(poisoned) => poisoned.into_inner(),
                };
                queue = guard;
                inner.idle.fetch_sub(1, Ordering::Relaxed);
            }
        };
        match job {
            Some(job) => job(),
            None => {
                inner.threads.fetch_sub(1, Ordering::AcqRel);
                return;
            }
        }
    }
}

/// Blocking-pool counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BlockingMetrics {
    /// Jobs accepted.
    pub submitted: u64,
    /// Jobs finished (success or panic).
    pub completed: u64,
    /// Submissions refused for backpressure.
    pub rejected: u64,
    /// Jobs waiting.
    pub queued: u64,
    /// Live threads.
    pub threads: u64,
}

impl fmt::Display for BlockingMetrics {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "submitted={} completed={} rejected={} queued={} threads={}",
            self.submitted, self.completed, self.rejected, self.queued, self.threads
        )
    }
}

/// Convenience: a plain (non-pooled) one-off blocking call on a scoped thread.
///
/// Only for code that already owns its threading; the pool is preferred.
pub fn run_isolated<F, T>(f: F) -> std::thread::Result<T>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    std::thread::spawn(f).join()
}

/// Blocks the current thread until `future` resolves.
///
/// Intended for bridging async code into blocking callers (tests, FFI, `main`).
/// Never call this from inside a task.
pub fn block_on<F: Future>(future: F) -> F::Output {
    crate::runtime::block_on_standalone(future)
}
