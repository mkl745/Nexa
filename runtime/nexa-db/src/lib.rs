//! # Nexa database adapter (`nxr-db`)
//!
//! One connector, implemented for real: **SQLite 3**, through the system
//! library's stable C API. No custom storage engine, no hand-written B-tree, no
//! ORM code generation.
//!
//! ## Why SQLite
//!
//! It is a reviewed, embedded, ACID SQL engine available in this environment
//! (`libsqlite3.so.0`, 3.40.1) with no server to provision. That makes a *real*
//! database integration testable offline, which is the Phase 8 acceptance
//! criterion. PostgreSQL support is **not implemented** (see
//! `docs/backend/DATABASE.md`): there is no server, no client library and no
//! network access in this environment, so claiming it would be false.
//!
//! ## Shape
//!
//! ```text
//! DbPool ──► N connections (bounded, blocking checkout with timeout)
//!   └─ Connection ──► prepare ──► Statement ──► bind ──► step ──► Row
//!        └─ Transaction (BEGIN IMMEDIATE; rollback on drop)
//! ```
//!
//! * **Parameters only.** Every value goes through `sqlite3_bind_*`. There is no
//!   string-interpolation helper, and a statement containing a second SQL
//!   statement after the first is rejected.
//! * **Blocking.** Calls block the calling thread; in a request handler use
//!   `AsyncRuntime::spawn_blocking` (see `docs/backend/DATABASE.md`).
//! * **Bounded memory.** SQLite reads lazily: `query` collects rows into a `Vec`,
//!   so a query returning millions of rows *will* allocate. The adapter exposes
//!   `Statement` for streaming row-by-row when that matters.
//!
//! ## Not implemented
//!
//! PostgreSQL/MySQL connectors, async I/O, prepared-statement caching across
//! requests, connection health checks, read replicas, query builders, an ORM
//! layer, and automatic retry of `SQLITE_BUSY` (the error is classified as
//! retryable instead of being retried behind the caller's back).

// `unsafe` is confined to `ffi` (declarations) and the documented call sites in
// `conn.rs`. `Cargo.toml` sets `unsafe_code = "allow"` for this crate only; every
// other runtime crate keeps `forbid`.

// Phase 12D hardening: `unsafe` lives in exactly two modules (`ffi` — the
// mechanical SQLite C declarations, and `conn` — the wrappers that uphold the
// pointer-ownership invariants). Everything else in this crate is denied
// `unsafe` so a new block cannot appear unnoticed; the inventory gate
// (`tools/security/unsafe_inventory.py --check`) tracks every site.
#![deny(unsafe_code)]

#[allow(unsafe_code)]
pub mod conn;
pub mod error;
#[allow(unsafe_code)]
pub mod ffi;
pub mod migrate;
pub mod pool;
pub mod value;

pub use conn::{Connection, DbConfig, Row, Statement, Transaction, sqlite_version};
pub use error::{DbError, DbErrorKind, DbResult};
pub use migrate::{Migration, MigrationReport, Migrator};
pub use pool::{DbPool, PoolConfig, PoolStats, PooledConnection};
pub use value::{DbValue, Param};

/// True when this build is linked against a SQLite 3 library.
pub fn is_available() -> bool {
    cfg!(nexa_sqlite_available)
}
