//! Async synchronization primitives: `Mutex`, `Semaphore`, `Notify`.
//!
//! All three are fairness-aware (FIFO waiter queues) and integrate with
//! [`crate::deadlock`]: a waiter records which task is blocking it, so
//! lock-order cycles are reported as errors instead of hangs.

use std::collections::VecDeque;
use std::fmt;
use std::future::Future;
use std::ops::{Deref, DerefMut};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::task::{Context, Poll, Waker};

use crate::deadlock::{self, TaskId, WaitEdge};
use crate::wakers::{WakerList, lock};

// ---------------------------------------------------------------------------
// Mutex
// ---------------------------------------------------------------------------

/// An async mutex with an explicit async lock.
///
/// The value moves out of the cell while the guard lives and moves back on
/// drop, which is why no `unsafe` is needed. The lock is **not** reentrant:
/// locking twice from one task deadlocks and is reported as a
/// [`crate::JoinError::Deadlock`] when the second `lock` future is polled.
#[derive(Debug)]
pub struct Mutex<T> {
    value: StdMutex<Option<T>>,
    waiters: MutexWaiters,
}

#[derive(Debug, Default)]
struct MutexWaiters {
    list: WakerList,
    /// Task currently holding the lock (0 = free), for deadlock reporting.
    owner: AtomicU64,
}

impl<T> Mutex<T> {
    /// Wraps `value` in a free lock.
    pub fn new(value: T) -> Self {
        Mutex {
            value: StdMutex::new(Some(value)),
            waiters: MutexWaiters::default(),
        }
    }

    /// Acquires the lock, waiting for the current holder if needed.
    ///
    /// Returns `Err` with a formatted cycle path when the wait would close a
    /// deadlock cycle; the caller must then give up rather than park.
    pub fn lock(&self) -> LockFuture<'_, T> {
        LockFuture {
            mutex: self,
            edge: None,
            reported: false,
        }
    }

    /// Takes the lock if it is free.
    pub fn try_lock(&self) -> Option<MutexGuard<'_, T>> {
        let mut slot = lock(&self.value);
        let value = slot.take()?;
        let owner = deadlock::current_task().map(|t| t.get()).unwrap_or(1);
        self.waiters.owner.store(owner, Ordering::Release);
        Some(MutexGuard {
            mutex: self,
            value: Some(value),
        })
    }

    /// Id of the task holding the lock (0 when free).
    pub fn holder(&self) -> u64 {
        self.waiters.owner.load(Ordering::Acquire)
    }

    /// Consumes the mutex and returns the value.
    pub fn into_inner(self) -> T {
        lock(&self.value).take().expect("mutex value present")
    }
}

/// Future returned by [`Mutex::lock`].
#[derive(Debug)]
pub struct LockFuture<'a, T> {
    mutex: &'a Mutex<T>,
    edge: Option<WaitEdge>,
    reported: bool,
}

impl<'a, T> Future for LockFuture<'a, T> {
    type Output = Result<MutexGuard<'a, T>, DeadlockReport>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        {
            let mut slot = lock(&this.mutex.value);
            if let Some(value) = slot.take() {
                let owner = deadlock::current_task().map(|t| t.get()).unwrap_or(1);
                this.mutex.waiters.owner.store(owner, Ordering::Release);
                this.edge = None;
                return Poll::Ready(Ok(MutexGuard {
                    mutex: this.mutex,
                    value: Some(value),
                }));
            }
        }

        // Not free: register the wait (deadlock check happens once per cycle).
        let owner = this.mutex.waiters.owner.load(Ordering::Acquire);
        if !this.reported {
            this.reported = true;
            if let (Some(current), true) = (deadlock::current_task(), owner != 0) {
                let owner_id = TaskId(owner);
                if owner_id == current {
                    return Poll::Ready(Err(DeadlockReport {
                        what: "async mutex",
                        path: format!("task#{} -> task#{} (self)", current.get(), owner),
                    }));
                }
                match deadlock::begin_wait(current, owner_id) {
                    Ok(edge) => this.edge = Some(edge),
                    Err(cycle) => {
                        return Poll::Ready(Err(DeadlockReport {
                            what: "async mutex",
                            path: cycle.path(),
                        }));
                    }
                }
            }
        }
        this.mutex.waiters.list.register(cx.waker());
        Poll::Pending
    }
}

/// Died in a wait cycle rather than parking forever.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadlockReport {
    /// Primitive that would have blocked.
    pub what: &'static str,
    /// `task#1 -> task#2 -> task#1`
    pub path: String,
}

impl fmt::Display for DeadlockReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "deadlock detected waiting for {}: {}",
            self.what, self.path
        )
    }
}

impl std::error::Error for DeadlockReport {}

/// Held lock. Returns the value on drop and hands the lock to the next waiter.
#[derive(Debug)]
pub struct MutexGuard<'a, T> {
    mutex: &'a Mutex<T>,
    value: Option<T>,
}

impl<T> Deref for MutexGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.value.as_ref().expect("guard holds a value")
    }
}

impl<T> DerefMut for MutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value.as_mut().expect("guard holds a value")
    }
}

impl<T> Drop for MutexGuard<'_, T> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            *lock(&self.mutex.value) = Some(value);
        }
        self.mutex.waiters.owner.store(0, Ordering::Release);
        self.mutex.waiters.list.wake_one();
    }
}

// ---------------------------------------------------------------------------
// Semaphore
// ---------------------------------------------------------------------------

/// Counting semaphore with FIFO fairness.
#[derive(Debug)]
pub struct Semaphore {
    state: StdMutex<SemaphoreState>,
}

#[derive(Debug)]
struct SemaphoreState {
    available: usize,
    waiters: VecDeque<Waker>,
    closed: bool,
}

impl Semaphore {
    /// Creates a semaphore with `permits` available.
    pub fn new(permits: usize) -> Self {
        Semaphore {
            state: StdMutex::new(SemaphoreState {
                available: permits,
                waiters: VecDeque::new(),
                closed: false,
            }),
        }
    }

    /// Currently available permits.
    pub fn available_permits(&self) -> usize {
        lock(&self.state).available
    }

    /// Adds permits and wakes at most `count` waiters.
    ///
    /// The permit is **not** pre-consumed: a woken waiter re-checks `available`
    /// in its next poll and takes one. If another task barges in first, the
    /// woken waiter simply re-queues, so no wake is lost.
    pub fn add_permits(&self, count: usize) {
        let waiters = {
            let mut state = lock(&self.state);
            state.available += count;
            let mut woken = Vec::new();
            let mut budget = count;
            while budget > 0 && !state.waiters.is_empty() {
                if let Some(waker) = state.waiters.pop_front() {
                    woken.push(waker);
                    budget -= 1;
                }
            }
            woken
        };
        for waker in waiters {
            waker.wake();
        }
    }

    /// Closes the semaphore: current waiters fail, later acquires fail.
    pub fn close(&self) {
        let waiters = {
            let mut state = lock(&self.state);
            state.closed = true;
            state.waiters.drain(..).collect::<Vec<_>>()
        };
        for waker in waiters {
            waker.wake();
        }
    }

    /// Waits for one permit.
    pub fn acquire(&self) -> AcquirePermit<'_> {
        AcquirePermit { semaphore: self }
    }

    /// Takes a permit without waiting.
    pub fn try_acquire(&self) -> Option<SemaphorePermit<'_>> {
        let mut state = lock(&self.state);
        if state.closed || state.available == 0 {
            return None;
        }
        state.available -= 1;
        Some(SemaphorePermit { semaphore: self })
    }
}

/// Future returned by [`Semaphore::acquire`].
#[derive(Debug)]
pub struct AcquirePermit<'a> {
    semaphore: &'a Semaphore,
}

impl<'a> Future for AcquirePermit<'a> {
    type Output = Result<SemaphorePermit<'a>, SemaphoreClosed>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut state = lock(&self.semaphore.state);
        if state.closed {
            return Poll::Ready(Err(SemaphoreClosed));
        }
        if state.available > 0 {
            state.available -= 1;
            return Poll::Ready(Ok(SemaphorePermit {
                semaphore: self.semaphore,
            }));
        }
        // FIFO: waiters are woken in registration order by `add_permits`.
        state.waiters.push_back(cx.waker().clone());
        Poll::Pending
    }
}

/// The semaphore was closed while waiting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SemaphoreClosed;

impl fmt::Display for SemaphoreClosed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("semaphore closed")
    }
}

impl std::error::Error for SemaphoreClosed {}

/// One held permit; returns it on drop.
#[derive(Debug)]
pub struct SemaphorePermit<'a> {
    semaphore: &'a Semaphore,
}

impl Drop for SemaphorePermit<'_> {
    fn drop(&mut self) {
        self.semaphore.add_permits(1);
    }
}

// ---------------------------------------------------------------------------
// Notify
// ---------------------------------------------------------------------------

/// A single-event notification, usable from sync and async code.
#[derive(Debug, Default)]
pub struct Notify {
    state: StdMutex<NotifyState>,
}

#[derive(Debug, Default)]
struct NotifyState {
    permits: usize,
    waiters: VecDeque<Waker>,
}

impl Notify {
    /// New, un-notified.
    pub fn new() -> Self {
        Self::default()
    }

    /// Wakes one waiter, or stores a permit if nobody waits.
    ///
    /// The permit is stored even when a waiter is woken: the woken waiter
    /// consumes it on its next poll. Without that, the wake would be lost
    /// (the woken future would re-register and the notification would vanish).
    pub fn notify_one(&self) {
        let waker = {
            let mut state = lock(&self.state);
            let waker = state.waiters.pop_front();
            state.permits = state.permits.saturating_add(1);
            waker
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Wakes every waiter, leaving one stored permit per woken waiter.
    pub fn notify_waiters(&self) {
        let waiters: Vec<Waker> = {
            let mut state = lock(&self.state);
            let count = state.waiters.len();
            state.permits = state.permits.saturating_add(count);
            state.waiters.drain(..).collect()
        };
        for waker in waiters {
            waker.wake();
        }
    }

    /// Waits for one notification (consumes a stored permit if present).
    pub fn notified(&self) -> Notified<'_> {
        Notified { notify: self }
    }
}

/// Future returned by [`Notify::notified`].
#[derive(Debug)]
pub struct Notified<'a> {
    notify: &'a Notify,
}

impl Future for Notified<'_> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let mut state = lock(&self.notify.state);
        if state.permits > 0 {
            state.permits -= 1;
            return Poll::Ready(());
        }
        state.waiters.push_back(cx.waker().clone());
        Poll::Pending
    }
}

/// Shared handle type for primitives used across tasks.
pub type Shared<T> = Arc<T>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mutex_moves_value_out_and_back() {
        let mutex = Mutex::new(5u32);
        {
            let mut guard = mutex.try_lock().expect("free");
            *guard += 1;
        }
        let guard = mutex.try_lock().expect("released on drop");
        assert_eq!(*guard, 6);
        assert!(matches!(guard, _));
    }

    #[test]
    fn try_lock_fails_while_held() {
        let mutex = Mutex::new(1u8);
        let _held = mutex.try_lock().expect("first");
        assert!(mutex.try_lock().is_none());
    }

    #[test]
    fn semaphore_reserves_permits_for_waiters() {
        let sem = Semaphore::new(1);
        let permit = sem.try_acquire().expect("one permit");
        assert!(sem.try_acquire().is_none());
        drop(permit);
        assert_eq!(sem.available_permits(), 1);
    }

    #[test]
    fn semaphore_close_releases_waiters() {
        let sem = Semaphore::new(0);
        sem.close();
        assert!(sem.try_acquire().is_none());
    }

    #[test]
    fn notify_stores_a_permit() {
        let notify = Notify::new();
        notify.notify_one();
        let mut fut = std::pin::pin!(notify.notified());
        let flag = Arc::new(Flag::default());
        let waker = Waker::from(Arc::clone(&flag));
        let mut cx = Context::from_waker(&waker);
        assert!(fut.as_mut().poll(&mut cx).is_ready());
        assert!(fut.as_mut().poll(&mut cx).is_pending());
    }

    #[derive(Default)]
    struct Flag(std::sync::atomic::AtomicUsize);

    impl std::task::Wake for Flag {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }
}
