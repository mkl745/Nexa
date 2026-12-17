# Database adapter

Status: **implemented for SQLite 3** (`runtime/nexa-db`, 3 lib + 18 integration
tests, real databases on disk and in memory). **PostgreSQL is not implemented**
and there is no mock pretending otherwise.

## Why SQLite and not PostgreSQL

The Phase 08 brief asks for "one connector with real integration tests, or
BLOCKED with the exact missing environment". This sandbox has:

* `libsqlite3.so.0` (3.40.1) — a complete, reviewed, ACID SQL engine;
* OpenSSL 3 for TLS;
* **no** PostgreSQL server, **no** `libpq`, **no** network access to install
  either, and **no** Docker daemon.

A SQLite connector can therefore be tested for real, end to end, offline. A
PostgreSQL connector could only be written against a mock, which would make the
acceptance criterion ("real DB integration verified") false. The decision is recorded in
[ADR-0012](../decisions/ADR-0012-backend-mvp-vertical-slice.md) (SQLite first) and
[ADR-0016](../decisions/ADR-0016-phase-08-implementation-deviations.md) (direct FFI
instead of a NIDL wrapper).

## Architecture

```text
DbPool ──► N connections (bounded, blocking checkout with timeout)
  └─ Connection ──► prepare ──► Statement ──► bind ──► step ──► Row
       └─ Transaction (BEGIN IMMEDIATE; rollback on drop)
```

* **FFI boundary**: `src/ffi.rs` is the only place with `unsafe` declarations
  (the stable SQLite C API). The library is linked by exact soname
  (`#[link(name = "libsqlite3.so.0", modifiers = "+verbatim")]`), located by
  `build.rs`; no `-dev` headers are required.
* **Parameters only**: every value goes through `sqlite3_bind_*`. There is no
  string-interpolation helper in the crate, and `prepare` rejects a second SQL
  statement after the first.
* **Copies at the boundary**: TEXT/BLOB parameters are bound with
  `SQLITE_TRANSIENT` (SQLite copies immediately) and result buffers are copied
  before the next `step`, so no Rust slice ever points into SQLite memory.
* **Blocking**: all calls block the calling thread. Inside an HTTP handler the
  connection is checked out of the pool for the duration of the request.

## API

```rust
let pool = DbPool::new(PoolConfig::new(DbConfig::file("/var/lib/nexa/notes.db"), 4))?;
let mut conn = pool.acquire()?;                       // waits up to acquire_timeout
let tx = conn.transaction()?;                         // BEGIN IMMEDIATE
tx.execute("INSERT INTO notes (title) VALUES (?1)", &[Param::from("hi")])?;
let id = tx.query_one("SELECT last_insert_rowid()", &[], |row| row.get(0).to_i64("id"))?;
tx.commit()?;                                          // or rollback on drop
```

| Type | Surface |
| --- | --- |
| `DbConfig` | `file(path)`, `memory()`, `read_only(path)`, fields `busy_timeout`, `wal`, `foreign_keys`, `create_if_missing` |
| `Connection` | `open`, `open_in_memory`, `execute`, `execute_batch`, `query`, `query_one`, `exists`, `prepare`, `transaction`, `changes`, `last_insert_rowid`, `path` |
| `Statement` | `bind`, `bind_all`, `step`, `reset`, `row`, `column_names`, `parameter_count` |
| `Row` | `get(i)`, `get_by_name`, `len`, `names`, `to_json_object` |
| `Transaction` | `execute`, `query`, `query_one`, `commit`, `rollback` (rollback on `Drop`) |
| `DbPool` | `new`, `in_memory`, `acquire`, `with`, `stats`; `PooledConnection` derefs to `Connection`, `mark_broken` |
| `Migrator` | `new`, `run`, `pending`, `applied_versions`, `verify_not_ahead` |
| `Param`/`DbValue` | `Null/Integer/Real/Text/Blob` with `From` impls and typed accessors |

`DbValue::to_json()` renders BLOBs as `{"$blob_bytes":N,"$encoding":"base64","$data":"…"}`
— lossy text conversion is never used to hide binary data.

## Errors

`DbError { kind, code, message }` with `DbErrorKind` mapped from SQLite's
*extended* result codes:

| Kind | Codes | Retryable |
| --- | --- | --- |
| `UniqueViolation` | 2067, 1555 | no |
| `ConstraintViolation` | 19, 1299, 787, 275 | no |
| `Busy` | 5, 6 | **yes** |
| `ReadOnly` | 8 | no |
| `Corrupt` | 11, 26 | no |
| `Misuse` | 21 (and our own misuse checks) | no |
| `Unavailable` | library missing at build time | no |

Busy errors are *classified* as retryable; the adapter does not retry behind the
caller's back (a retry loop that silently doubles a request's latency is not a
feature). `notes` maps them to 503 `database_busy`.

## Migrations

Forward-only, one transaction per migration, bookkeeping in
`_nexa_migrations(version, name, applied_at)`:

* duplicate or non-positive versions are rejected before any SQL runs;
* a migration that fails is not recorded (verified by test);
* re-running is a no-op;
* `verify_not_ahead` refuses to start when the database schema is *newer* than
  the binary, which is the failure mode that silently corrupts data during a
  rollback deployment.

The sample service ships two migrations (`notes`, `audit_log`) and applies them
at startup before the router is built.

## Pool

Bounded, blocking, with an acquire timeout (default 5 s):

* `size` connections max, opened lazily on demand, returned on `Drop`;
* a connection marked `mark_broken()` is closed instead of reused;
* `stats() -> PoolStats { opened, acquired, waited, timed_out, in_use }`,
  rendered as one line;
* an in-memory pool is forced to a single slot (two `:memory:` connections are
  two different databases);
* WAL mode and `busy_timeout` are enabled by default for file databases, which
  is what makes the 4-thread × 25-transaction test pass without busy errors.

Measured (release build, this machine): 5 000 transactional inserts in 74 ms
(~67 k/s), 5 000 point lookups in 39 ms (~128 k/s) — see
`reports/PHASE_08_REPORT.md` for the full table.

## Correctness properties (tested)

* CRUD with all value types, including a 64 KiB BLOB and TEXT containing a NUL
  byte.
* `'); DROP TABLE notes; --` is stored as data; the table survives a reopen.
* Multi-statement SQL is refused at `prepare` (no accidental second statement).
* UNIQUE / NOT NULL / FOREIGN KEY violations classify correctly.
* Commit persists, drop rolls back, a failing statement inside a transaction
  leaves nothing behind.
* Statement reuse with `reset()` for 100 inserts, and arity mismatches are
  refused instead of binding garbage.
* Missing file with `create_if_missing = false` fails without creating anything;
  read-only connections refuse writes; a non-database file is reported as such.
* 4 threads × 25 transactional writes through a 4-slot pool: 100 rows, no busy
  errors, `in_use == 0` afterwards.
* Pool exhaustion returns `Busy` after the timeout, and a broken connection is
  replaced rather than reused.

## Limits

* **One connector.** No PostgreSQL/MySQL, no driver abstraction layer, no
  connection-string parsing.
* **No async I/O.** Calls block; use `spawn_blocking` for long queries on an
  async task, and keep transactions short.
* **No prepared-statement cache across requests.** Statements are prepared per
  call (SQLite's `prepare` is fast, but this is a real cost on hot paths).
* **No result streaming helper.** `query` collects into a `Vec`; use `Statement`
  directly to stream row by row, and remember that a huge result set allocates.
* **No retries, no circuit breaker, no read replicas, no health checks** beyond
  the pool and the `/readyz` probe.
* **No ORM and no query builder**, deliberately: the SQL in the sample service is
  readable, parameterised and auditable.
* **No encryption at rest** (SQLCipher is not linked). Disk encryption is the
  host's job.
