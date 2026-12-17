//! Waker lists and single-assignment completions.
//!
//! Both are lock-protected collections rather than lock-free structures: the
//! workspace forbids `unsafe`, and these are not on the per-byte hot path.

use std::fmt;
use std::sync::{Mutex, MutexGuard};
use std::task::Waker;

/// Recovers a guard even if a peer panicked while holding the lock.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// A deduplicated waker list.
///
/// `register` replaces an equivalent waker; `wake_all` drains the list, so a
/// later registration is required before the next wake. Callers must therefore
/// register on *every* pending poll, which is the standard contract.
#[derive(Debug, Default)]
pub(crate) struct WakerList {
    inner: Mutex<Vec<Waker>>,
}

impl WakerList {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn register(&self, waker: &Waker) {
        let mut list = lock(&self.inner);
        if list.iter().any(|w| w.will_wake(waker)) {
            return;
        }
        if list.len() >= 1024 {
            // Bound the list: a pathological number of waiters on one object is
            // a design bug; waking the first waiter is still correct (the rest
            // re-register when they are polled again after their wake is lost —
            // to avoid lost wakes we wake everything and keep only the newest).
            let drained: Vec<Waker> = list.drain(..).collect();
            drop(list);
            for w in drained {
                w.wake();
            }
            lock(&self.inner).push(waker.clone());
            return;
        }
        list.push(waker.clone());
    }

    pub(crate) fn wake_all(&self) {
        let drained: Vec<Waker> = {
            let mut list = lock(&self.inner);
            list.drain(..).collect()
        };
        for waker in drained {
            waker.wake();
        }
    }

    pub(crate) fn wake_one(&self) {
        let waker = {
            let mut list = lock(&self.inner);
            if list.is_empty() {
                None
            } else {
                Some(list.remove(0))
            }
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }

    /// Diagnostics/test helper: number of registered wakers.
    #[allow(dead_code)]
    pub(crate) fn len(&self) -> usize {
        lock(&self.inner).len()
    }

    /// Drops every registration without waking (used by disconnect paths).
    #[allow(dead_code)]
    pub(crate) fn clear(&self) {
        lock(&self.inner).clear();
    }
}

/// A cell that is written exactly once and read by many waiters.
pub(crate) struct Completion<T> {
    state: Mutex<Option<T>>,
    wakers: WakerList,
}

impl<T> Completion<T> {
    pub(crate) fn new() -> Self {
        Completion {
            state: Mutex::new(None),
            wakers: WakerList::new(),
        }
    }

    /// Stores `value` if the cell is empty. Returns false when already filled.
    pub(crate) fn complete(&self, value: T) -> bool {
        {
            let mut state = lock(&self.state);
            if state.is_some() {
                return false;
            }
            *state = Some(value);
        }
        self.wakers.wake_all();
        true
    }

    /// True once a value was stored.
    pub(crate) fn is_complete(&self) -> bool {
        lock(&self.state).is_some()
    }

    /// Polls for the value, registering `waker` while empty.
    pub(crate) fn poll_take(&self, cx: &std::task::Context<'_>) -> std::task::Poll<T> {
        {
            let mut state = lock(&self.state);
            if let Some(value) = state.take() {
                return std::task::Poll::Ready(value);
            }
        }
        self.wakers.register(cx.waker());
        // Re-check to avoid a lost wake between the take and the registration.
        let mut state = lock(&self.state);
        match state.take() {
            Some(value) => std::task::Poll::Ready(value),
            None => std::task::Poll::Pending,
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Completion<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Completion")
            .field("complete", &self.is_complete())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;
    use std::task::{Wake, Waker};

    #[derive(Default)]
    struct Flag(std::sync::atomic::AtomicUsize);

    impl Wake for Flag {
        fn wake(self: Arc<Self>) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn waker_list_is_deduplicated() {
        let list = WakerList::new();
        let flag = Arc::new(Flag::default());
        let waker = Waker::from(Arc::clone(&flag));
        list.register(&waker);
        list.register(&waker);
        assert_eq!(list.len(), 1);
        list.wake_all();
        assert_eq!(flag.0.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(list.len(), 0);
    }

    #[test]
    fn completion_is_single_assignment() {
        let cell: Completion<u32> = Completion::new();
        assert!(cell.complete(7));
        assert!(!cell.complete(9));
        assert!(cell.is_complete());
    }

    #[test]
    fn waker_list_wakes_one_at_a_time() {
        let list = WakerList::new();
        let a = Arc::new(Flag::default());
        let b = Arc::new(Flag::default());
        list.register(&Waker::from(Arc::clone(&a)));
        list.register(&Waker::from(Arc::clone(&b)));
        list.wake_one();
        list.wake_one();
        assert_eq!(a.0.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(b.0.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
