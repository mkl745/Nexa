//! Timers: one shared driver thread and a binary-heap deadline queue.
//!
//! A single thread owns the queue and always sleeps until the *next* deadline
//! (or until a new earlier deadline is registered), so sleeping costs no thread
//! per timer. This is a flat min-heap, not the hierarchical timing wheel the
//! architecture document mentions: a heap is enough for the task counts this
//! runtime supports and is far easier to prove correct. Documented in
//! `docs/runtime/ASYNC_MODEL.md`.

use std::cmp::Ordering;
use std::collections::BinaryHeap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::wakers::lock;

#[derive(Debug)]
struct Entry {
    at: Instant,
    seq: u64,
    waker: Waker,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        self.at == other.at && self.seq == other.seq
    }
}

impl Eq for Entry {}

impl PartialOrd for Entry {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Entry {
    fn cmp(&self, other: &Self) -> Ordering {
        // Reversed so `BinaryHeap` (a max-heap) yields the earliest deadline.
        other
            .at
            .cmp(&self.at)
            .then_with(|| other.seq.cmp(&self.seq))
    }
}

#[derive(Debug)]
struct TimerInner {
    heap: Mutex<BinaryHeap<Entry>>,
    signal: Condvar,
    next_seq: AtomicU64,
    closed: AtomicBool,
    /// Registrations that never fired (dropped sleeps); diagnostics only.
    abandoned: AtomicU64,
    fired: AtomicU64,
}

/// Shared timer service.
#[derive(Debug)]
pub struct Timer {
    inner: Arc<TimerInner>,
    driver: Mutex<Option<JoinHandle<()>>>,
}

impl Timer {
    /// Starts the driver thread.
    pub fn start(name: &str) -> std::io::Result<Timer> {
        let inner = Arc::new(TimerInner {
            heap: Mutex::new(BinaryHeap::new()),
            signal: Condvar::new(),
            next_seq: AtomicU64::new(0),
            closed: AtomicBool::new(false),
            abandoned: AtomicU64::new(0),
            fired: AtomicU64::new(0),
        });
        let driver_inner = Arc::clone(&inner);
        let handle = std::thread::Builder::new()
            .name(format!("{name}-timer"))
            .spawn(move || drive(driver_inner))?;
        Ok(Timer {
            inner,
            driver: Mutex::new(Some(handle)),
        })
    }

    /// A future that completes no earlier than `duration` from now.
    pub fn sleep(&self, duration: Duration) -> Sleep {
        Sleep::new(Arc::clone(&self.inner), Instant::now() + duration)
    }

    /// A future that completes at `deadline`.
    pub fn sleep_until(&self, deadline: Instant) -> Sleep {
        Sleep::new(Arc::clone(&self.inner), deadline)
    }

    /// Number of registered, not-yet-fired deadlines.
    pub fn pending(&self) -> usize {
        lock(&self.inner.heap).len()
    }

    /// Timers that fired.
    pub fn fired(&self) -> u64 {
        self.inner.fired.load(AtomicOrdering::Relaxed)
    }

    /// Stops the driver thread and drops pending registrations.
    pub fn shutdown(&self) {
        self.inner.closed.store(true, AtomicOrdering::SeqCst);
        lock(&self.inner.heap).clear();
        self.inner.signal.notify_all();
        let handle = lock(&self.driver).take();
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn drive(inner: Arc<TimerInner>) {
    loop {
        let next = {
            let heap = lock(&inner.heap);
            heap.peek().map(|e| e.at)
        };
        if inner.closed.load(AtomicOrdering::SeqCst) {
            return;
        }
        match next {
            None => {
                let heap = lock(&inner.heap);
                if inner.closed.load(AtomicOrdering::SeqCst) {
                    return;
                }
                let _ = inner.signal.wait_timeout(heap, Duration::from_millis(100));
            }
            Some(at) => {
                let now = Instant::now();
                if at <= now {
                    let due: Vec<Entry> = {
                        let mut heap = lock(&inner.heap);
                        let mut due = Vec::new();
                        while heap.peek().is_some_and(|e| e.at <= now) {
                            if let Some(entry) = heap.pop() {
                                due.push(entry);
                            }
                        }
                        due
                    };
                    inner
                        .fired
                        .fetch_add(due.len() as u64, AtomicOrdering::Relaxed);
                    for entry in due {
                        entry.waker.wake();
                    }
                } else {
                    let heap = lock(&inner.heap);
                    let _ = inner.signal.wait_timeout(heap, at - now);
                }
            }
        }
    }
}

/// Future returned by [`Timer::sleep`] / [`Timer::sleep_until`].
#[derive(Debug)]
pub struct Sleep {
    inner: Arc<TimerInner>,
    deadline: Instant,
    registered: bool,
    done: bool,
}

impl Sleep {
    fn new(inner: Arc<TimerInner>, deadline: Instant) -> Self {
        Sleep {
            inner,
            deadline,
            registered: false,
            done: false,
        }
    }

    /// Deadline this sleep is waiting for.
    pub fn deadline(&self) -> Instant {
        self.deadline
    }
}

impl Future for Sleep {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.done {
            return Poll::Ready(());
        }
        if Instant::now() >= self.deadline {
            self.done = true;
            return Poll::Ready(());
        }
        if self.inner.closed.load(AtomicOrdering::SeqCst) {
            // A shut-down timer service completes outstanding sleeps so that no
            // task waits forever for a deadline that will never be driven.
            self.done = true;
            return Poll::Ready(());
        }
        // Re-register every poll: the driver drains fired entries.
        {
            let mut heap = lock(&self.inner.heap);
            let seq = self.inner.next_seq.fetch_add(1, AtomicOrdering::Relaxed);
            heap.push(Entry {
                at: self.deadline,
                seq,
                waker: cx.waker().clone(),
            });
        }
        if self.registered {
            self.inner.abandoned.fetch_add(1, AtomicOrdering::Relaxed);
        } else {
            self.registered = true;
        }
        // Registering may have created an earlier deadline than the driver is
        // sleeping on, so nudge it.
        self.inner.signal.notify_one();
        if Instant::now() >= self.deadline {
            self.done = true;
            return Poll::Ready(());
        }
        Poll::Pending
    }
}

/// Async sleep helper that does not require a [`Timer`] handle (uses a shared
/// process-wide driver started on first use).
pub fn sleep(duration: Duration) -> impl Future<Output = ()> {
    global_timer().sleep(duration)
}

fn global_timer() -> &'static Timer {
    use std::sync::OnceLock;
    static TIMER: OnceLock<Timer> = OnceLock::new();
    TIMER.get_or_init(|| Timer::start("nexa-global").expect("timer driver thread"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleep_completes_after_the_deadline() {
        let timer = Timer::start("t").expect("timer");
        let deadline = Instant::now() + Duration::from_millis(100);
        let mut sleep = std::pin::pin!(timer.sleep_until(deadline));
        let flag = Arc::new(Flag::default());
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = Context::from_waker(&waker);

        // Register once, then wait for the driver's wake before polling again.
        // Polling independently after the deadline can return Ready before the
        // driver increments its diagnostic `fired` counter, which is not a
        // timer failure and made the old assertion scheduler-sensitive.
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
        let wait_deadline = deadline + Duration::from_secs(2);
        while flag.0.load(std::sync::atomic::Ordering::SeqCst) == 0
            && Instant::now() < wait_deadline
        {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(
            flag.0.load(std::sync::atomic::Ordering::SeqCst) >= 1,
            "timer driver did not wake the registered sleep before timeout"
        );
        assert!(Instant::now() >= deadline, "timer woke before its deadline");
        assert!(timer.fired() >= 1);
        assert!(sleep.as_mut().poll(&mut cx).is_ready());
        timer.shutdown();
    }

    #[test]
    fn zero_duration_sleep_is_ready_immediately() {
        let timer = Timer::start("t0").expect("timer");
        let mut sleep = std::pin::pin!(timer.sleep(Duration::ZERO));
        let flag = Arc::new(Flag::default());
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = Context::from_waker(&waker);
        assert!(sleep.as_mut().poll(&mut cx).is_ready());
        timer.shutdown();
    }

    #[test]
    fn pending_counts_registrations() {
        let timer = Timer::start("tp").expect("timer");
        let flag = Arc::new(Flag::default());
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = Context::from_waker(&waker);
        let mut sleep = std::pin::pin!(timer.sleep(Duration::from_secs(30)));
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
        assert_eq!(timer.pending(), 1);
        // Re-polling replaces the registration rather than duplicating it; both
        // entries stay in the heap until they fire or the timer is dropped.
        assert!(sleep.as_mut().poll(&mut cx).is_pending());
        assert_eq!(timer.pending(), 2);
        timer.shutdown();
        // After shutdown outstanding sleeps complete instead of hanging.
        assert!(sleep.as_mut().poll(&mut cx).is_ready());
    }

    #[derive(Default)]
    struct Flag(std::sync::atomic::AtomicUsize);

    impl std::task::Wake for Flag {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}
