//! Resource lifecycle and accounting.
//!
//! # What this is
//!
//! A [`ResourceRegistry`] is an explicit, bounded accounting ledger for
//! *runtime-owned* resources: tasks, sockets, statements, timers, blocking
//! workers, decode buffers. Callers acquire a [`ResourceGuard`] when a resource
//! becomes live and the guard releases it on drop, so an early return or a
//! panic path cannot silently drop the count.
//!
//! # What this is not
//!
//! * It is **not a heap allocator**. `nexa-runtime-core` has no
//!   `#[global_allocator]`; Rust heap allocations are *not* counted or capped
//!   here. `max_accounted_bytes` only bounds bytes the caller declares when
//!   acquiring a guard. A host that needs a hard heap ceiling must link a real
//!   allocator (documented gap in `docs/runtime/RUNTIME_API.md`).
//! * It is **not RAII for arbitrary resources**. It records and enforces the
//!   limits of the specific classes that go through `acquire`; it cannot stop a
//!   module from leaking something it never registered.
//! * It is **not structured concurrency**. Guards do not cancel or join
//!   anything; they only count.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crate::error::{ErrorKind, RuntimeError};

/// Lock helper: a resource ledger must stay usable after a panicking peer, so
/// poisoning is treated as recoverable rather than fatal. Shared by the runtime
/// crates so every lock in the stack has the same poisoning policy.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    match m.lock() {
        Ok(guard) => guard,
        Err(poisoned) => poisoned.into_inner(),
    }
}

/// Tracked resource classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ResourceClass {
    /// Async tasks.
    Task,
    /// TCP/UDP sockets and accepted connections.
    Socket,
    /// Prepared database statements.
    Statement,
    /// Timer registrations.
    Timer,
    /// Dedicated blocking-pool worker threads.
    BlockingWorker,
    /// Buffers whose size the caller declares up front.
    Buffer,
    /// Anything else that a module owns and wants counted.
    Other,
}

impl ResourceClass {
    /// Stable token used in diagnostics output.
    pub fn as_str(self) -> &'static str {
        match self {
            ResourceClass::Task => "task",
            ResourceClass::Socket => "socket",
            ResourceClass::Statement => "statement",
            ResourceClass::Timer => "timer",
            ResourceClass::BlockingWorker => "blocking_worker",
            ResourceClass::Buffer => "buffer",
            ResourceClass::Other => "other",
        }
    }

    /// Every class, in report order.
    pub fn all() -> [ResourceClass; 7] {
        [
            ResourceClass::Task,
            ResourceClass::Socket,
            ResourceClass::Statement,
            ResourceClass::Timer,
            ResourceClass::BlockingWorker,
            ResourceClass::Buffer,
            ResourceClass::Other,
        ]
    }
}

/// Limits applied to the ledger.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ResourceLimits {
    /// Maximum number of simultaneously live guarded resources (all classes).
    pub max_live: Option<usize>,
    /// Maximum sum of declared bytes across live guarded resources.
    pub max_accounted_bytes: Option<u64>,
}

impl ResourceLimits {
    /// Unbounded limits: accounting only, no enforcement.
    pub fn unbounded() -> Self {
        ResourceLimits {
            max_live: None,
            max_accounted_bytes: None,
        }
    }

    /// Bounds the live count.
    pub fn with_max_live(mut self, max: usize) -> Self {
        self.max_live = Some(max);
        self
    }

    /// Bounds the declared bytes.
    pub fn with_max_bytes(mut self, max: u64) -> Self {
        self.max_accounted_bytes = Some(max);
        self
    }
}

/// Per-class accounting entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ClassUsage {
    /// Live guarded resources of this class.
    pub live: usize,
    /// Declared bytes of live guarded resources of this class.
    pub bytes: u64,
    /// High-water mark of `live` for this class.
    pub peak_live: usize,
    /// Total acquisitions observed (monotonic).
    pub total_acquired: u64,
    /// Acquisitions rejected by a limit (monotonic).
    pub total_rejected: u64,
}

#[derive(Debug, Default)]
struct Ledger {
    live: usize,
    bytes: u64,
    peak_live: usize,
    peak_bytes: u64,
    total_acquired: u64,
    total_rejected: u64,
    classes: BTreeMap<ResourceClass, ClassUsage>,
    limits: ResourceLimits,
    next_id: u64,
}

/// A point-in-time copy of the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceSnapshot {
    /// Live guarded resources across all classes.
    pub live: usize,
    /// Sum of declared bytes across live guards.
    pub bytes: u64,
    /// High-water mark of `live`.
    pub peak_live: usize,
    /// High-water mark of `bytes`.
    pub peak_bytes: u64,
    /// Monotonic acquisition count.
    pub total_acquired: u64,
    /// Monotonic rejected-acquisition count.
    pub total_rejected: u64,
    /// Per-class usage.
    pub classes: Vec<(ResourceClass, ClassUsage)>,
    /// Configured limits.
    pub limits: ResourceLimits,
}

impl ResourceSnapshot {
    /// Usage of one class (zeroed if the class was never used).
    pub fn class(&self, class: ResourceClass) -> ClassUsage {
        self.classes
            .iter()
            .find(|(c, _)| *c == class)
            .map(|(_, usage)| *usage)
            .unwrap_or_default()
    }
}

/// Shared, bounded resource ledger.
#[derive(Debug)]
pub struct ResourceRegistry {
    ledger: Mutex<Ledger>,
    opened_at: Instant,
}

impl Default for ResourceRegistry {
    fn default() -> Self {
        Self::new(ResourceLimits::default())
    }
}

impl ResourceRegistry {
    /// Creates a registry with the given limits.
    pub fn new(limits: ResourceLimits) -> Self {
        let ledger = Ledger {
            limits,
            ..Ledger::default()
        };
        ResourceRegistry {
            ledger: Mutex::new(ledger),
            opened_at: Instant::now(),
        }
    }

    /// Wraps the registry in an `Arc` for guard ownership.
    pub fn into_shared(self) -> Arc<ResourceRegistry> {
        Arc::new(self)
    }

    /// Acquires one counted resource of `class` with `bytes` declared bytes.
    ///
    /// Fails with [`ErrorKind::ResourceLimit`] when a configured limit would be
    /// exceeded. Failure is a *soft* refusal: nothing is incremented and the
    /// caller keeps ownership of the decision to retry or back off.
    pub fn acquire(
        self: &Arc<Self>,
        class: ResourceClass,
        bytes: u64,
    ) -> Result<ResourceGuard, RuntimeError> {
        let mut ledger = lock(&self.ledger);

        let over_live = ledger.limits.max_live.filter(|max| ledger.live + 1 > *max);
        if let Some(max) = over_live {
            ledger.total_rejected += 1;
            if let Some(usage) = ledger.classes.get_mut(&class) {
                usage.total_rejected += 1;
            }
            let live = ledger.live;
            drop(ledger);
            return Err(RuntimeError::new(
                ErrorKind::ResourceLimit,
                format!(
                    "live resource limit reached ({live}/{max}) while acquiring `{}`",
                    class.as_str()
                ),
            ));
        }

        let over_bytes = ledger
            .limits
            .max_accounted_bytes
            .filter(|max| ledger.bytes.saturating_add(bytes) > *max);
        if let Some(max) = over_bytes {
            ledger.total_rejected += 1;
            if let Some(usage) = ledger.classes.get_mut(&class) {
                usage.total_rejected += 1;
            }
            let (current, want) = (ledger.bytes, bytes);
            drop(ledger);
            return Err(RuntimeError::new(
                ErrorKind::ResourceLimit,
                format!(
                    "accounted byte limit reached ({current}/{max}, requested {want}) while acquiring `{}`",
                    class.as_str()
                ),
            ));
        }

        ledger.next_id += 1;
        let id = ledger.next_id;
        ledger.live += 1;
        ledger.bytes = ledger.bytes.saturating_add(bytes);
        ledger.total_acquired += 1;
        ledger.peak_live = ledger.peak_live.max(ledger.live);
        ledger.peak_bytes = ledger.peak_bytes.max(ledger.bytes);
        let usage = ledger.classes.entry(class).or_default();
        usage.live += 1;
        usage.bytes = usage.bytes.saturating_add(bytes);
        usage.total_acquired += 1;
        usage.peak_live = usage.peak_live.max(usage.live);
        drop(ledger);

        Ok(ResourceGuard {
            registry: Some(Arc::clone(self)),
            class,
            bytes,
            id,
            released: false,
        })
    }

    /// Number of live guarded resources.
    pub fn live(&self) -> usize {
        lock(&self.ledger).live
    }

    /// Declared bytes currently held.
    pub fn bytes(&self) -> u64 {
        lock(&self.ledger).bytes
    }

    /// True when nothing is counted, i.e. the "clean" state shutdown expects.
    pub fn is_clean(&self) -> bool {
        let ledger = lock(&self.ledger);
        ledger.live == 0
    }

    /// Full snapshot for diagnostics.
    pub fn snapshot(&self) -> ResourceSnapshot {
        let ledger = lock(&self.ledger);
        ResourceSnapshot {
            live: ledger.live,
            bytes: ledger.bytes,
            peak_live: ledger.peak_live,
            peak_bytes: ledger.peak_bytes,
            total_acquired: ledger.total_acquired,
            total_rejected: ledger.total_rejected,
            classes: ledger.classes.iter().map(|(k, v)| (*k, *v)).collect(),
            limits: ledger.limits,
        }
    }

    /// How long the registry has existed (used by diagnostics).
    pub fn uptime(&self) -> Duration {
        self.opened_at.elapsed()
    }

    fn release(&self, class: ResourceClass, bytes: u64) {
        let mut ledger = lock(&self.ledger);
        ledger.live = ledger.live.saturating_sub(1);
        ledger.bytes = ledger.bytes.saturating_sub(bytes);
        if let Some(usage) = ledger.classes.get_mut(&class) {
            usage.live = usage.live.saturating_sub(1);
            usage.bytes = usage.bytes.saturating_sub(bytes);
        }
    }

    /// Adjusts the declared size of a live guard (buffer grew/shrank).
    fn resize(&self, class: ResourceClass, old: u64, new: u64) {
        let mut ledger = lock(&self.ledger);
        if new >= old {
            let delta = new - old;
            ledger.bytes = ledger.bytes.saturating_add(delta);
            ledger.peak_bytes = ledger.peak_bytes.max(ledger.bytes);
            if let Some(usage) = ledger.classes.get_mut(&class) {
                usage.bytes = usage.bytes.saturating_add(delta);
            }
        } else {
            let delta = old - new;
            ledger.bytes = ledger.bytes.saturating_sub(delta);
            if let Some(usage) = ledger.classes.get_mut(&class) {
                usage.bytes = usage.bytes.saturating_sub(delta);
            }
        }
    }
}

/// RAII handle for one counted resource.
///
/// Dropping the guard releases exactly one unit of `class` and its declared
/// bytes. [`ResourceGuard::disarm`] keeps the ledger consistent for resources
/// whose ownership is transferred to a foreign system (e.g. an OS handle closed
/// by another thread) — use it only when the count is released elsewhere.
#[derive(Debug)]
pub struct ResourceGuard {
    registry: Option<Arc<ResourceRegistry>>,
    class: ResourceClass,
    bytes: u64,
    id: u64,
    released: bool,
}

impl ResourceGuard {
    /// A guard that is not tied to any registry.
    ///
    /// Used by code that must produce a guard-shaped value but has no runtime
    /// ledger (e.g. sockets created outside a runtime). It counts nothing; the
    /// owner is then responsible for its own accounting (`ConnectionStats`).
    pub fn detached(class: ResourceClass) -> ResourceGuard {
        ResourceGuard {
            registry: None,
            class,
            bytes: 0,
            id: 0,
            released: false,
        }
    }

    /// True when this guard is not backed by a registry.
    pub fn is_detached(&self) -> bool {
        self.registry.is_none()
    }

    /// Class this guard counts.
    pub fn class(&self) -> ResourceClass {
        self.class
    }

    /// Declared bytes of this guard.
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Monotonic acquisition id, unique within one registry.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Updates the declared byte count of this guard.
    pub fn resize(&mut self, new_bytes: u64) {
        if self.released {
            return;
        }
        if let Some(registry) = &self.registry {
            registry.resize(self.class, self.bytes, new_bytes);
        }
        self.bytes = new_bytes;
    }

    /// Releases the guard early. Idempotent.
    pub fn release(&mut self) {
        if self.released {
            return;
        }
        self.released = true;
        if let Some(registry) = &self.registry {
            registry.release(self.class, self.bytes);
        }
    }

    /// Forgets the guard without releasing the count. Only for ownership
    /// transfer, never for cleanup.
    pub fn disarm(mut self) {
        self.released = true;
    }
}

impl Drop for ResourceGuard {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_releases_on_drop() {
        let registry = ResourceRegistry::new(ResourceLimits::unbounded()).into_shared();
        {
            let _guard = registry.acquire(ResourceClass::Task, 64).expect("acquire");
            assert_eq!(registry.live(), 1);
            assert_eq!(registry.bytes(), 64);
            assert!(!registry.is_clean());
        }
        assert_eq!(registry.live(), 0);
        assert!(registry.is_clean());
    }

    #[test]
    fn limit_is_enforced_for_tracked_classes() {
        let registry =
            ResourceRegistry::new(ResourceLimits::unbounded().with_max_live(2)).into_shared();
        let _a = registry.acquire(ResourceClass::Socket, 0).expect("first");
        let _b = registry.acquire(ResourceClass::Socket, 0).expect("second");
        let err = registry.acquire(ResourceClass::Socket, 0).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::ResourceLimit);
        let snapshot = registry.snapshot();
        assert_eq!(snapshot.total_rejected, 1);
        assert_eq!(snapshot.class(ResourceClass::Socket).total_rejected, 1);
        assert_eq!(snapshot.live, 2);
    }

    #[test]
    fn byte_limit_is_enforced() {
        let registry =
            ResourceRegistry::new(ResourceLimits::unbounded().with_max_bytes(100)).into_shared();
        let _a = registry.acquire(ResourceClass::Buffer, 60).expect("first");
        let err = registry.acquire(ResourceClass::Buffer, 60).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::ResourceLimit);
        let _b = registry
            .acquire(ResourceClass::Buffer, 40)
            .expect("exactly at the limit");
        assert_eq!(registry.bytes(), 100);
    }

    #[test]
    fn peak_tracking_survives_release() {
        let registry = ResourceRegistry::new(ResourceLimits::unbounded()).into_shared();
        let a = registry.acquire(ResourceClass::Timer, 8).expect("a");
        drop(a);
        let b = registry.acquire(ResourceClass::Timer, 8).expect("b");
        drop(b);
        let snapshot = registry.snapshot();
        assert_eq!(snapshot.peak_live, 1);
        assert_eq!(snapshot.class(ResourceClass::Timer).total_acquired, 2);
        assert_eq!(snapshot.total_acquired, 2);
    }

    #[test]
    fn resize_updates_bytes_and_peak() {
        let registry = ResourceRegistry::new(ResourceLimits::unbounded()).into_shared();
        let mut guard = registry.acquire(ResourceClass::Buffer, 10).expect("buffer");
        guard.resize(200);
        assert_eq!(registry.bytes(), 200);
        guard.resize(50);
        assert_eq!(registry.bytes(), 50);
        assert_eq!(registry.snapshot().peak_bytes, 200);
        guard.release();
        guard.release();
        assert_eq!(registry.live(), 0);
    }

    #[test]
    fn disarm_keeps_count_for_transferred_ownership() {
        let registry = ResourceRegistry::new(ResourceLimits::unbounded()).into_shared();
        let guard = registry.acquire(ResourceClass::Socket, 0).expect("socket");
        guard.disarm();
        assert_eq!(
            registry.live(),
            1,
            "disarmed guard keeps the count by design"
        );
    }
}
