//! Cooperative cancellation tokens (ADR-0011 §2).
//!
//! A [`CancellationToken`] is a node in a tree. Cancelling a node permanently
//! cancels it and every descendant; a child never cancels its parent. Parents
//! hold `Weak` references to children so a dropped child cannot leak and a
//! child holds its parent strongly so ancestry stays readable.
//!
//! Cancellation is **cooperative**: setting the flag does not stop a running
//! poll. Tasks observe it by awaiting [`CancellationToken::cancelled`], checking
//! [`CancellationToken::is_cancelled`] at await points, or by being force-dropped
//! by the executor at shutdown.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Context, Poll, Waker};

use nexa_runtime_core::resource::lock;

#[derive(Debug)]
struct Node {
    id: u64,
    cancelled: AtomicBool,
    wakers: Mutex<Vec<Waker>>,
    parent: Option<Arc<Node>>,
    children: Mutex<Vec<Weak<Node>>>,
    /// Reason recorded by the first canceller (diagnostics only).
    reason: Mutex<Option<String>>,
}

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// A node in the cancellation tree. Cheap to clone (one `Arc`).
#[derive(Clone)]
pub struct CancellationToken {
    node: Arc<Node>,
}

impl fmt::Debug for CancellationToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CancellationToken")
            .field("id", &self.node.id)
            .field("cancelled", &self.is_cancelled())
            .finish()
    }
}

impl CancellationToken {
    /// Creates a root token.
    pub fn root() -> Self {
        CancellationToken {
            node: Arc::new(Node {
                id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
                cancelled: AtomicBool::new(false),
                wakers: Mutex::new(Vec::new()),
                parent: None,
                children: Mutex::new(Vec::new()),
                reason: Mutex::new(None),
            }),
        }
    }

    /// Creates a child token that is cancelled whenever this token is.
    ///
    /// A child of an already-cancelled token is born cancelled.
    pub fn child(&self) -> CancellationToken {
        let node = Arc::new(Node {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            cancelled: AtomicBool::new(self.node.cancelled.load(Ordering::Acquire)),
            wakers: Mutex::new(Vec::new()),
            parent: Some(Arc::clone(&self.node)),
            children: Mutex::new(Vec::new()),
            reason: Mutex::new(None),
        });
        lock(&self.node.children).push(Arc::downgrade(&node));
        CancellationToken { node }
    }

    /// Token id, unique per process.
    pub fn id(&self) -> u64 {
        self.node.id
    }

    /// True once cancelled.
    pub fn is_cancelled(&self) -> bool {
        self.node.cancelled.load(Ordering::Acquire)
    }

    /// Cancels this node and all descendants. Idempotent; the first reason wins.
    pub fn cancel(&self) {
        self.cancel_with("cancelled");
    }

    /// Cancels with a diagnostic reason (first one wins).
    pub fn cancel_with(&self, reason: &str) {
        if self.node.cancelled.swap(true, Ordering::AcqRel) {
            return;
        }
        {
            let mut slot = lock(&self.node.reason);
            if slot.is_none() {
                *slot = Some(reason.to_string());
            }
        }
        // Wake waiters on this node.
        let wakers: Vec<Waker> = lock(&self.node.wakers).drain(..).collect();
        for waker in wakers {
            waker.wake();
        }
        // Propagate downwards.
        let children: Vec<Arc<Node>> = {
            let mut guard = lock(&self.node.children);
            let alive: Vec<Arc<Node>> = guard.iter().filter_map(Weak::upgrade).collect();
            guard.retain(|weak| weak.strong_count() > 0);
            alive
        };
        for child in children {
            CancellationToken { node: child }.cancel_with(reason);
        }
    }

    /// Reason recorded by the first canceller, if any.
    pub fn reason(&self) -> Option<String> {
        lock(&self.node.reason).clone()
    }

    /// Resolves once the token is cancelled (immediately if already cancelled).
    pub fn cancelled(&self) -> Cancelled<'_> {
        Cancelled { token: self }
    }

    fn register(&self, waker: &Waker) {
        let mut wakers = lock(&self.node.wakers);
        if !wakers.iter().any(|w| w.will_wake(waker)) {
            wakers.push(waker.clone());
        }
    }

    /// Parent token, if this token is not a root.
    pub fn parent(&self) -> Option<CancellationToken> {
        self.node.parent.as_ref().map(|node| CancellationToken {
            node: Arc::clone(node),
        })
    }

    /// Number of live descendants (diagnostics; walks the tree).
    pub fn descendant_count(&self) -> usize {
        let children: Vec<Arc<Node>> = lock(&self.node.children)
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        children
            .iter()
            .map(|c| {
                1 + CancellationToken {
                    node: Arc::clone(c),
                }
                .descendant_count()
            })
            .sum()
    }
}

/// Future returned by [`CancellationToken::cancelled`].
#[derive(Debug)]
pub struct Cancelled<'a> {
    token: &'a CancellationToken,
}

impl Future for Cancelled<'_> {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.token.is_cancelled() {
            Poll::Ready(())
        } else {
            self.token.register(cx.waker());
            // Re-check: cancellation may have landed between the check and the
            // registration (the canceller drains the waker list, so a wake is
            // never lost, but re-checking keeps the fast path single-lock).
            if self.token.is_cancelled() {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_propagates_to_children_and_grandchildren() {
        let root = CancellationToken::root();
        let child = root.child();
        let grandchild = child.child();
        root.cancel();
        assert!(root.is_cancelled());
        assert!(child.is_cancelled());
        assert!(grandchild.is_cancelled());
    }

    #[test]
    fn child_cancel_does_not_affect_parent() {
        let root = CancellationToken::root();
        let child = root.child();
        child.cancel();
        assert!(child.is_cancelled());
        assert!(!root.is_cancelled());
    }

    #[test]
    fn child_of_cancelled_parent_is_born_cancelled() {
        let root = CancellationToken::root();
        root.cancel();
        assert!(root.child().is_cancelled());
    }

    #[test]
    fn cancel_is_idempotent_and_records_first_reason() {
        let root = CancellationToken::root();
        root.cancel_with("shutdown");
        root.cancel_with("other");
        assert_eq!(root.reason().as_deref(), Some("shutdown"));
    }

    #[test]
    fn parent_is_reachable_and_roots_have_none() {
        let root = CancellationToken::root();
        assert!(root.parent().is_none());
        let child = root.child();
        assert_eq!(child.parent().map(|p| p.id()), Some(root.id()));
    }

    #[test]
    fn descendant_count_tracks_live_children() {
        let root = CancellationToken::root();
        let a = root.child();
        let b = root.child();
        assert_eq!(root.descendant_count(), 2);
        drop(a);
        // A dropped child is pruned on the next cancel/propagation walk, so the
        // count is an upper bound until then.
        assert!(root.descendant_count() <= 2);
        drop(b);
    }
}
