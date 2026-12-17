//! A bounded, blocking connection pool.

use std::ops::Deref;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::conn::{Connection, DbConfig};
use crate::error::{DbError, DbErrorKind, DbResult};
use nexa_runtime_core::resource::lock;

/// Pool configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolConfig {
    /// How to open each connection.
    pub db: DbConfig,
    /// Maximum number of live connections.
    pub size: usize,
    /// How long `acquire` waits when every connection is busy.
    pub acquire_timeout: Duration,
}

impl PoolConfig {
    /// Pool of `size` connections to `db`.
    pub fn new(db: DbConfig, size: usize) -> PoolConfig {
        PoolConfig {
            db,
            size: size.max(1),
            acquire_timeout: Duration::from_secs(5),
        }
    }

    /// Overrides the acquire timeout.
    pub fn with_acquire_timeout(mut self, timeout: Duration) -> PoolConfig {
        self.acquire_timeout = timeout;
        self
    }
}

/// Pool counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PoolStats {
    /// Connections ever opened.
    pub opened: u64,
    /// Times a connection was handed out.
    pub acquired: u64,
    /// Times `acquire` had to wait.
    pub waited: u64,
    /// Times `acquire` timed out.
    pub timed_out: u64,
    /// Connections currently checked out.
    pub in_use: u64,
}

impl PoolStats {
    /// One greppable line.
    pub fn render(&self) -> String {
        format!(
            "pool opened={} acquired={} waited={} timed_out={} in_use={}",
            self.opened, self.acquired, self.waited, self.timed_out, self.in_use
        )
    }
}

#[derive(Debug)]
struct PoolInner {
    config: PoolConfig,
    idle: Mutex<Vec<Connection>>,
    signal: Condvar,
    open: AtomicUsize,
    opened_total: AtomicU64,
    acquired: AtomicU64,
    waited: AtomicU64,
    timed_out: AtomicU64,
}

/// A shared pool of SQLite connections.
#[derive(Debug, Clone)]
pub struct DbPool {
    inner: Arc<PoolInner>,
}

impl DbPool {
    /// Opens the first connection eagerly so configuration errors surface here.
    pub fn new(config: PoolConfig) -> DbResult<DbPool> {
        let first = Connection::open(&config.db)?;
        Ok(DbPool {
            inner: Arc::new(PoolInner {
                config,
                idle: Mutex::new(vec![first]),
                signal: Condvar::new(),
                open: AtomicUsize::new(1),
                opened_total: AtomicU64::new(1),
                acquired: AtomicU64::new(0),
                waited: AtomicU64::new(0),
                timed_out: AtomicU64::new(0),
            }),
        })
    }

    /// In-memory pool (one connection per slot, each with its own database).
    pub fn in_memory(size: usize) -> DbResult<DbPool> {
        // An in-memory database is per-connection, so a pool of them is only
        // useful with `size == 1`; this is enforced rather than silently
        // producing `size` disjoint databases.
        DbPool::new(PoolConfig::new(DbConfig::memory(), size.min(1)))
    }

    /// Configuration.
    pub fn config(&self) -> &PoolConfig {
        &self.inner.config
    }

    /// Counter snapshot.
    pub fn stats(&self) -> PoolStats {
        let in_use = self
            .inner
            .open
            .load(Ordering::Relaxed)
            .saturating_sub(lock(&self.inner.idle).len());
        PoolStats {
            opened: self.inner.opened_total.load(Ordering::Relaxed),
            acquired: self.inner.acquired.load(Ordering::Relaxed),
            waited: self.inner.waited.load(Ordering::Relaxed),
            timed_out: self.inner.timed_out.load(Ordering::Relaxed),
            in_use: in_use as u64,
        }
    }

    /// Checks out a connection, waiting up to `acquire_timeout`.
    pub fn acquire(&self) -> DbResult<PooledConnection> {
        let deadline = Instant::now() + self.inner.config.acquire_timeout;
        let mut idle = lock(&self.inner.idle);
        loop {
            if let Some(connection) = idle.pop() {
                self.inner.acquired.fetch_add(1, Ordering::Relaxed);
                return Ok(PooledConnection {
                    inner: Arc::clone(&self.inner),
                    connection: Some(connection),
                    broken: false,
                });
            }
            if self.inner.open.load(Ordering::Acquire) < self.inner.config.size {
                self.inner.open.fetch_add(1, Ordering::AcqRel);
                drop(idle);
                match Connection::open(&self.inner.config.db) {
                    Ok(connection) => {
                        self.inner.opened_total.fetch_add(1, Ordering::Relaxed);
                        self.inner.acquired.fetch_add(1, Ordering::Relaxed);
                        return Ok(PooledConnection {
                            inner: Arc::clone(&self.inner),
                            connection: Some(connection),
                            broken: false,
                        });
                    }
                    Err(error) => {
                        self.inner.open.fetch_sub(1, Ordering::AcqRel);
                        self.inner.signal.notify_one();
                        return Err(error);
                    }
                }
            }
            // Every slot is busy: wait for a return.
            let now = Instant::now();
            if now >= deadline {
                self.inner.timed_out.fetch_add(1, Ordering::Relaxed);
                return Err(DbError::new(
                    DbErrorKind::Busy,
                    0,
                    format!(
                        "connection pool exhausted (size {}) after {:?}",
                        self.inner.config.size, self.inner.config.acquire_timeout
                    ),
                ));
            }
            self.inner.waited.fetch_add(1, Ordering::Relaxed);
            let (next, _) = match self.inner.signal.wait_timeout(idle, deadline - now) {
                Ok(pair) => pair,
                Err(poisoned) => poisoned.into_inner(),
            };
            idle = next;
        }
    }

    /// Convenience: run `f` with a checked-out connection.
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> DbResult<T>) -> DbResult<T> {
        let connection = self.acquire()?;
        f(&connection)
    }
}

/// A connection checked out of a [`DbPool`]; returns to the pool on drop.
pub struct PooledConnection {
    inner: Arc<PoolInner>,
    connection: Option<Connection>,
    broken: bool,
}

impl std::fmt::Debug for PooledConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PooledConnection")
            .field("path", &self.connection.as_ref().map(Connection::path))
            .field("broken", &self.broken)
            .finish()
    }
}

impl PooledConnection {
    /// Marks the connection as unusable: it will be closed instead of returned.
    /// Use after `Corrupt`/`NotADB`/`Misuse` errors.
    pub fn mark_broken(&mut self) {
        self.broken = true;
    }

    /// The underlying connection.
    pub fn connection(&self) -> &Connection {
        self.connection
            .as_ref()
            .expect("connection present until drop")
    }
}

impl Deref for PooledConnection {
    type Target = Connection;

    fn deref(&self) -> &Connection {
        self.connection()
    }
}

impl std::ops::DerefMut for PooledConnection {
    fn deref_mut(&mut self) -> &mut Connection {
        self.connection
            .as_mut()
            .expect("connection present until drop")
    }
}

impl Drop for PooledConnection {
    fn drop(&mut self) {
        let connection = self.connection.take();
        let mut idle = lock(&self.inner.idle);
        match connection {
            Some(connection) if !self.broken => idle.push(connection),
            _ => {
                // Dropping the `Connection` closes the handle; free the slot.
                drop(connection);
                self.inner.open.fetch_sub(1, Ordering::AcqRel);
            }
        }
        drop(idle);
        self.inner.signal.notify_one();
    }
}
