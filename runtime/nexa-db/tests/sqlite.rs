//! Integration tests against a real SQLite 3 library.
//!
//! Every test uses a real database file (or a real in-memory database) and the
//! real SQLite engine; nothing is mocked.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use nexa_db::{
    Connection, DbConfig, DbErrorKind, DbPool, DbValue, Migration, Migrator, Param, PoolConfig,
    is_available, sqlite_version,
};

// ---------------------------------------------------------------------------
// Temporary directories
// ---------------------------------------------------------------------------

static COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> TempDir {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("nexa-db-{label}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&path).expect("create temp dir");
        TempDir { path }
    }

    fn file(&self, name: &str) -> String {
        self.path.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn connection(label: &str) -> (TempDir, Connection) {
    let dir = TempDir::new(label);
    let connection = Connection::open(&DbConfig::file(dir.file("test.db"))).expect("open database");
    (dir, connection)
}

const SCHEMA: &str = "\
CREATE TABLE notes (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    title      TEXT    NOT NULL,
    body       TEXT    NOT NULL DEFAULT '',
    priority   INTEGER NOT NULL DEFAULT 0,
    score      REAL,
    payload    BLOB,
    created_at TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);";

// ---------------------------------------------------------------------------
// Library
// ---------------------------------------------------------------------------

#[test]
fn the_real_sqlite_library_is_linked() {
    assert!(
        is_available(),
        "SQLite must be available for the database milestone"
    );
    let version = sqlite_version().expect("version");
    assert!(
        version.starts_with('3'),
        "unexpected SQLite version {version}"
    );
    // Report the version in the test output for the phase report.
    println!("nexa-db: SQLite {version}");
}

// ---------------------------------------------------------------------------
// CRUD
// ---------------------------------------------------------------------------

#[test]
fn parameterised_crud_roundtrip() {
    let (_dir, connection) = connection("crud");
    connection.execute_batch(SCHEMA).expect("schema");

    let inserted = connection
        .execute(
            "INSERT INTO notes (title, body, priority, score) VALUES (?1, ?2, ?3, ?4)",
            &[
                Param::from("first"),
                Param::from("hello world"),
                Param::from(3i64),
                Param::from(1.5f64),
            ],
        )
        .expect("insert");
    assert_eq!(inserted, 1);

    let id = connection.last_insert_rowid();
    assert!(id > 0);

    let (title, body, priority, score, payload) = connection
        .query_one(
            "SELECT title, body, priority, score, payload FROM notes WHERE id = ?1",
            &[Param::from(id)],
            |row| {
                Ok((
                    row.get_by_name("title").unwrap_or(DbValue::Null),
                    row.get_by_name("body").unwrap_or(DbValue::Null),
                    row.get_by_name("priority").unwrap_or(DbValue::Null),
                    row.get_by_name("score").unwrap_or(DbValue::Null),
                    row.get_by_name("payload").unwrap_or(DbValue::Null),
                ))
            },
        )
        .expect("select");
    assert_eq!(title.as_str(), Some("first"));
    assert_eq!(body.as_str(), Some("hello world"));
    assert_eq!(priority.as_i64(), Some(3));
    assert_eq!(score.as_f64(), Some(1.5));
    assert!(
        payload.is_null(),
        "unbound BLOB column must read back as NULL"
    );

    let updated = connection
        .execute(
            "UPDATE notes SET title = ?1, priority = priority + 1 WHERE id = ?2",
            &[Param::from("renamed"), Param::from(id)],
        )
        .expect("update");
    assert_eq!(updated, 1);

    let rows = connection
        .query(
            "SELECT id, title, priority FROM notes ORDER BY id",
            &[],
            |row| {
                Ok((
                    row.get(0).to_i64("id")?,
                    row.get(1).to_text("title")?.to_string(),
                    row.get(2).to_i64("priority")?,
                ))
            },
        )
        .expect("query");
    assert_eq!(rows, vec![(id, "renamed".to_string(), 4)]);

    let deleted = connection
        .execute("DELETE FROM notes WHERE id = ?1", &[Param::from(id)])
        .expect("delete");
    assert_eq!(deleted, 1);
    assert!(
        !connection
            .exists("SELECT 1 FROM notes WHERE id = ?1", &[Param::from(id)])
            .expect("exists")
    );
}

#[test]
fn sql_injection_payloads_stay_data() {
    let (dir, connection) = connection("injection");
    connection.execute_batch(SCHEMA).expect("schema");

    let payload = "'); DROP TABLE notes; --";
    connection
        .execute(
            "INSERT INTO notes (title, body) VALUES (?1, ?2)",
            &[Param::from(payload), Param::from("1' OR '1'='1")],
        )
        .expect("insert payload as data");

    // The table still exists and holds the payload verbatim.
    let stored: String = connection
        .query_one("SELECT title FROM notes", &[], |row| {
            row.get(0).to_text("title").map(str::to_string)
        })
        .expect("table still exists");
    assert_eq!(stored, payload);

    // A parameter can never become a second statement.
    let error = connection
        .prepare("SELECT 1; SELECT 2")
        .expect_err("multi-statement SQL must be refused");
    assert_eq!(error.kind, DbErrorKind::Misuse);
    drop(connection);

    // And the file is still a valid database.
    let reopened = Connection::open(&DbConfig::read_only(dir.file("test.db"))).expect("reopen");
    let count: i64 = reopened
        .query_one("SELECT COUNT(*) FROM notes", &[], |row| {
            row.get(0).to_i64("n")
        })
        .expect("count");
    assert_eq!(count, 1);
}

#[test]
fn constraint_violations_are_classified() {
    let (_dir, connection) = connection("constraints");
    connection
        .execute_batch(
            "\
CREATE TABLE unique_rows (id INTEGER PRIMARY KEY, slug TEXT NOT NULL UNIQUE);
CREATE TABLE strict_rows (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
PRAGMA foreign_keys = ON;
CREATE TABLE parents (id INTEGER PRIMARY KEY);
CREATE TABLE children (
    id INTEGER PRIMARY KEY,
    parent_id INTEGER NOT NULL REFERENCES parents(id)
);",
        )
        .expect("schema");

    connection
        .execute(
            "INSERT INTO unique_rows (slug) VALUES (?1)",
            &[Param::from("a")],
        )
        .expect("first insert");
    let duplicate = connection
        .execute(
            "INSERT INTO unique_rows (slug) VALUES (?1)",
            &[Param::from("a")],
        )
        .expect_err("unique violation");
    assert_eq!(duplicate.kind, DbErrorKind::UniqueViolation);

    let not_null = connection
        .execute("INSERT INTO strict_rows (name) VALUES (?1)", &[Param::Null])
        .expect_err("not null violation");
    assert_eq!(not_null.kind, DbErrorKind::ConstraintViolation);

    let foreign_key = connection
        .execute(
            "INSERT INTO children (parent_id) VALUES (?1)",
            &[Param::from(42i64)],
        )
        .expect_err("foreign key violation");
    assert_eq!(foreign_key.kind, DbErrorKind::ConstraintViolation);

    connection
        .execute(
            "INSERT INTO parents (id) VALUES (?1)",
            &[Param::from(42i64)],
        )
        .expect("parent");
    connection
        .execute(
            "INSERT INTO children (parent_id) VALUES (?1)",
            &[Param::from(42i64)],
        )
        .expect("child with a parent");
}

// ---------------------------------------------------------------------------
// Transactions
// ---------------------------------------------------------------------------

#[test]
fn transactions_commit_atomically_and_roll_back_on_drop() {
    let (_dir, mut connection) = connection("transactions");
    connection.execute_batch(SCHEMA).expect("schema");

    {
        let transaction = connection.transaction().expect("begin");
        transaction
            .execute(
                "INSERT INTO notes (title) VALUES (?1)",
                &[Param::from("one")],
            )
            .expect("insert one");
        transaction
            .execute(
                "INSERT INTO notes (title) VALUES (?1)",
                &[Param::from("two")],
            )
            .expect("insert two");
        transaction.commit().expect("commit");
    }

    {
        let transaction = connection.transaction().expect("begin");
        transaction
            .execute(
                "INSERT INTO notes (title) VALUES (?1)",
                &[Param::from("three")],
            )
            .expect("insert three");
        // Dropped without commit: must roll back.
    }

    let titles = connection
        .query("SELECT title FROM notes ORDER BY id", &[], |row| {
            row.get(0).to_text("title").map(str::to_string)
        })
        .expect("select");
    assert_eq!(titles, vec!["one".to_string(), "two".to_string()]);

    // A failing statement inside a transaction leaves nothing behind either.
    let outcome: nexa_db::DbResult<()> = (|| {
        let transaction = connection.transaction()?;
        transaction.execute(
            "INSERT INTO notes (title) VALUES (?1)",
            &[Param::from("four")],
        )?;
        transaction.execute("INSERT INTO notes (id) VALUES (?1)", &[Param::from(1i64)])?;
        transaction.commit()
    })();
    assert!(outcome.is_err(), "duplicate primary key must fail");
    let count: i64 = connection
        .query_one("SELECT COUNT(*) FROM notes", &[], |row| {
            row.get(0).to_i64("n")
        })
        .expect("count");
    assert_eq!(count, 2, "the failed transaction must not persist");
}

// ---------------------------------------------------------------------------
// Values
// ---------------------------------------------------------------------------

#[test]
fn all_value_types_roundtrip_including_nul_bytes_and_blobs() {
    let (_dir, connection) = connection("values");
    connection.execute_batch(SCHEMA).expect("schema");

    let blob: Vec<u8> = (0..=255u8).cycle().take(64 * 1024).collect();
    let text_with_nul = "a\0b\u{1F600}";
    connection
        .execute(
            "INSERT INTO notes (title, body, priority, score, payload)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            &[
                Param::from(text_with_nul),
                Param::from("ünïcode ✓"),
                Param::Integer(i64::MIN),
                Param::Real(f64::MAX),
                Param::from(blob.clone()),
            ],
        )
        .expect("insert");

    let (title, body, priority, score, payload) = connection
        .query_one(
            "SELECT title, body, priority, score, payload FROM notes",
            &[],
            |row| {
                Ok((
                    row.get(0),
                    row.get_by_name("body").unwrap(),
                    row.get(2),
                    row.get(3),
                    row.get(4),
                ))
            },
        )
        .expect("select");
    assert_eq!(title.as_str(), Some(text_with_nul));
    assert_eq!(body.as_str(), Some("ünïcode ✓"));
    assert_eq!(priority.as_i64(), Some(i64::MIN));
    assert_eq!(score.as_f64(), Some(f64::MAX));
    assert_eq!(payload.as_blob().map(<[u8]>::len), Some(blob.len()));
    assert_eq!(payload.as_blob(), Some(blob.as_slice()));

    // JSON rendering must not inline blobs as lossy text.
    let json = payload.to_json();
    assert_eq!(
        json.get("$blob_bytes").and_then(|v| v.as_i64()),
        Some(blob.len() as i64)
    );
}

#[test]
fn prepared_statements_can_be_reused_with_reset() {
    let (_dir, connection) = connection("statements");
    connection.execute_batch(SCHEMA).expect("schema");

    let mut statement = connection
        .prepare("INSERT INTO notes (title, priority) VALUES (?1, ?2)")
        .expect("prepare");
    assert_eq!(statement.parameter_count(), 2);
    for index in 0..100i64 {
        statement
            .bind_all(&[Param::from(format!("note-{index}")), Param::from(index)])
            .expect("bind");
        assert!(!statement.step().expect("step"), "insert returns no rows");
        statement.reset().expect("reset");
    }
    drop(statement);

    let count: i64 = connection
        .query_one("SELECT COUNT(*) FROM notes", &[], |row| {
            row.get(0).to_i64("n")
        })
        .expect("count");
    assert_eq!(count, 100);

    // Wrong arity is refused instead of silently binding garbage.
    let mut statement = connection.prepare("SELECT ?1").expect("prepare");
    let error = statement
        .bind_all(&[Param::from(1i64), Param::from(2i64)])
        .unwrap_err();
    assert_eq!(error.kind, DbErrorKind::Misuse);
}

#[test]
fn rows_render_to_json_objects() {
    let (_dir, connection) = connection("json");
    connection.execute_batch(SCHEMA).expect("schema");
    connection
        .execute(
            "INSERT INTO notes (title, priority, payload) VALUES (?1, ?2, ?3)",
            &[
                Param::from("json"),
                Param::from(7i64),
                Param::from(vec![1u8, 2, 3]),
            ],
        )
        .expect("insert");

    let value = connection
        .query_one(
            "SELECT id, title, priority, payload FROM notes",
            &[],
            |row| Ok(row.to_json_object()),
        )
        .expect("select");
    assert_eq!(value.get("title").and_then(|v| v.as_str()), Some("json"));
    assert_eq!(value.get("priority").and_then(|v| v.as_i64()), Some(7));
    assert_eq!(
        value
            .get("payload")
            .and_then(|v| v.get("$blob_bytes"))
            .and_then(|v| v.as_i64()),
        Some(3)
    );
}

// ---------------------------------------------------------------------------
// Open modes
// ---------------------------------------------------------------------------

#[test]
fn a_missing_file_is_not_created_when_creation_is_disabled() {
    let dir = TempDir::new("nofile");
    let path = dir.file("absent.db");
    let config = DbConfig {
        create_if_missing: false,
        ..DbConfig::file(&path)
    };
    let error = Connection::open(&config).expect_err("missing file must fail");
    assert!(
        matches!(error.kind, DbErrorKind::Other | DbErrorKind::Io),
        "unexpected kind {:?}",
        error.kind
    );
    assert!(
        !Path::new(&path).exists(),
        "open must not have created the file"
    );
}

#[test]
fn a_read_only_connection_refuses_writes() {
    let dir = TempDir::new("readonly");
    let path = dir.file("ro.db");
    {
        let writer = Connection::open(&DbConfig::file(&path)).expect("writer");
        writer.execute_batch(SCHEMA).expect("schema");
        writer
            .execute(
                "INSERT INTO notes (title) VALUES (?1)",
                &[Param::from("kept")],
            )
            .expect("insert");
    }

    let reader = Connection::open(&DbConfig::read_only(&path)).expect("reader");
    let count: i64 = reader
        .query_one("SELECT COUNT(*) FROM notes", &[], |row| {
            row.get(0).to_i64("n")
        })
        .expect("read");
    assert_eq!(count, 1);

    let error = reader
        .execute(
            "INSERT INTO notes (title) VALUES (?1)",
            &[Param::from("nope")],
        )
        .expect_err("read-only connection must refuse writes");
    assert!(
        matches!(error.kind, DbErrorKind::ReadOnly | DbErrorKind::Other),
        "unexpected kind {:?} ({error})",
        error.kind
    );
}

#[test]
fn a_file_that_is_not_a_database_is_reported_as_such() {
    let dir = TempDir::new("notadb");
    let path = dir.file("garbage.db");
    std::fs::write(
        &path,
        b"this is definitely not a SQLite database, not at all, no",
    )
    .unwrap();
    let error = Connection::open(&DbConfig::file(&path)).expect_err("must refuse");
    assert!(
        matches!(
            error.kind,
            DbErrorKind::Corrupt | DbErrorKind::Other | DbErrorKind::Io
        ),
        "unexpected kind {:?}: {error}",
        error.kind
    );
    assert!(Path::new(&path).exists());
}

// ---------------------------------------------------------------------------
// Migrations
// ---------------------------------------------------------------------------

fn migrations() -> Migrator {
    Migrator::new(vec![
        Migration::new(
            2,
            "add archived flag",
            "ALTER TABLE notes ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;",
        ),
        Migration::new(1, "create notes", SCHEMA),
        Migration::new(
            3,
            "index by priority",
            "CREATE INDEX notes_priority_idx ON notes (priority);",
        ),
    ])
    .expect("migrator")
}

#[test]
fn migrations_apply_once_and_are_idempotent() {
    let dir = TempDir::new("migrate");
    let path = dir.file("migrations.db");
    let migrator = migrations();

    let mut connection = Connection::open(&DbConfig::file(&path)).expect("open");
    assert_eq!(
        migrator.pending(&connection).expect("pending"),
        vec![1, 2, 3]
    );
    let report = migrator.run(&mut connection).expect("first run");
    assert_eq!(report.applied, vec![1, 2, 3]);
    assert!(report.skipped.is_empty());

    let report = migrator.run(&mut connection).expect("second run");
    assert!(report.is_noop());
    assert_eq!(report.skipped, vec![1, 2, 3]);
    assert_eq!(
        migrator.applied_versions(&connection).expect("versions"),
        vec![1, 2, 3]
    );
    migrator
        .verify_not_ahead(&connection)
        .expect("binary is up to date");

    // A migration that fails must not be recorded (fresh database).
    let broken_dir = TempDir::new("migrate-broken");
    let mut broken_connection =
        Connection::open(&DbConfig::file(broken_dir.file("broken.db"))).expect("open");
    let broken = Migrator::new(vec![
        Migration::new(1, "create notes", SCHEMA),
        Migration::new(2, "broken", "CREATE TABLE oops (id INTEGER PRIMARY KEY, );"),
    ])
    .expect("migrator");
    let error = broken
        .run(&mut broken_connection)
        .expect_err("broken migration must fail");
    assert_ne!(error.kind, DbErrorKind::Unavailable);
    assert_eq!(
        broken
            .applied_versions(&broken_connection)
            .expect("versions"),
        vec![1],
        "only the successful migration may be recorded"
    );
    assert_eq!(
        migrator.applied_versions(&connection).expect("versions"),
        vec![1, 2, 3]
    );
    drop(connection);

    // Reopening the file keeps the schema and the migration record.
    let reopened = Connection::open(&DbConfig::file(&path)).expect("reopen");
    assert_eq!(
        migrator.applied_versions(&reopened).expect("versions"),
        vec![1, 2, 3]
    );
}

#[test]
fn a_database_ahead_of_the_binary_is_refused() {
    let mut connection = Connection::open_in_memory().expect("memory");
    let newer = Migrator::new(vec![Migration::new(1, "create notes", SCHEMA)]).expect("migrator");
    newer.run(&mut connection).expect("apply v1");

    let older = Migrator::new(vec![Migration::new(1, "create notes", SCHEMA)]).expect("migrator");
    older
        .verify_not_ahead(&connection)
        .expect("same version is fine");

    let empty = Migrator::new(Vec::new()).expect("empty migrator");
    let error = empty
        .verify_not_ahead(&connection)
        .expect_err("empty binary must refuse an ahead database");
    assert_eq!(error.kind, DbErrorKind::Misuse);
}

#[test]
fn duplicate_migration_versions_are_rejected_before_touching_the_database() {
    let error = Migrator::new(vec![
        Migration::new(1, "a", "SELECT 1;"),
        Migration::new(1, "b", "SELECT 1;"),
    ])
    .expect_err("duplicate version");
    assert_eq!(error.kind, DbErrorKind::Misuse);
}

// ---------------------------------------------------------------------------
// Pool
// ---------------------------------------------------------------------------

#[test]
fn the_pool_serves_concurrent_writers_and_returns_connections() {
    let dir = TempDir::new("pool");
    let path = dir.file("pool.db");
    let pool = DbPool::new(PoolConfig::new(DbConfig::file(&path), 4)).expect("pool");
    pool.with(|connection| {
        connection.execute_batch(SCHEMA)?;
        Ok(())
    })
    .expect("schema");

    let mut handles = Vec::new();
    let pool = Arc::new(pool);
    for worker in 0..4 {
        let pool = Arc::clone(&pool);
        handles.push(std::thread::spawn(move || {
            for index in 0..25 {
                let mut connection = pool.acquire().expect("acquire");
                let transaction = connection.transaction().expect("begin");
                transaction
                    .execute(
                        "INSERT INTO notes (title, priority) VALUES (?1, ?2)",
                        &[
                            Param::from(format!("w{worker}-{index}")),
                            Param::from(index),
                        ],
                    )
                    .expect("insert");
                transaction.commit().expect("commit");
            }
        }));
    }
    for handle in handles {
        handle.join().expect("worker");
    }

    let count: i64 = pool
        .with(|connection| {
            connection.query_one("SELECT COUNT(*) FROM notes", &[], |row| {
                row.get(0).to_i64("n")
            })
        })
        .expect("count");
    assert_eq!(count, 100);

    let stats = pool.stats();
    assert!(stats.opened >= 1);
    assert!(stats.acquired >= 100, "{stats:?}");
    assert_eq!(
        stats.in_use, 0,
        "every connection must be returned: {stats:?}"
    );
    assert_eq!(stats.timed_out, 0);
}

#[test]
fn an_exhausted_pool_times_out_instead_of_blocking_forever() {
    let dir = TempDir::new("exhaust");
    let pool = DbPool::new(
        PoolConfig::new(DbConfig::file(dir.file("pool.db")), 1)
            .with_acquire_timeout(Duration::from_millis(100)),
    )
    .expect("pool");

    let held = pool.acquire().expect("first");
    let started = std::time::Instant::now();
    let error = pool.acquire().expect_err("second acquire must time out");
    let elapsed = started.elapsed();
    assert_eq!(error.kind, DbErrorKind::Busy);
    assert!(error.message.contains("exhausted"), "{error}");
    assert!(error.kind.is_retryable());
    assert!(elapsed >= Duration::from_millis(80), "waited {elapsed:?}");
    assert!(
        elapsed < Duration::from_secs(2),
        "waited too long: {elapsed:?}"
    );
    drop(held);

    let again = pool.acquire().expect("connection is back");
    drop(again);
    assert_eq!(pool.stats().timed_out, 1);
}

#[test]
fn a_broken_connection_is_not_returned_to_the_pool() {
    let dir = TempDir::new("broken");
    let pool = DbPool::new(PoolConfig::new(DbConfig::file(dir.file("pool.db")), 2)).expect("pool");
    {
        let mut connection = pool.acquire().expect("acquire");
        connection.mark_broken();
        assert_eq!(connection.path(), dir.file("pool.db"));
    }
    // The slot was released, so a new acquisition opens a replacement.
    let replacement = pool.acquire().expect("acquire again");
    assert_eq!(replacement.path(), dir.file("pool.db"));
    drop(replacement);
    assert_eq!(pool.stats().in_use, 0);
    assert!(pool.stats().opened >= 1);
}

#[test]
fn an_in_memory_pool_keeps_a_single_database() {
    let pool = DbPool::in_memory(8).expect("memory pool");
    assert_eq!(pool.config().size, 1);
    pool.with(|connection| {
        connection.execute_batch(SCHEMA)?;
        Ok(())
    })
    .expect("schema");
    let count: i64 = pool
        .with(|connection| {
            connection.query_one("SELECT COUNT(*) FROM notes", &[], |row| {
                row.get(0).to_i64("n")
            })
        })
        .expect("count");
    assert_eq!(count, 0);
    assert_eq!(pool.config().db.path, ":memory:");
}
