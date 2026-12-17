//! Notes repository: parameterised SQL, transactions, optimistic concurrency.

use nexa_db::{Connection, DbError, DbErrorKind, DbPool, DbValue, Param, Row};
use nexa_http::json::Value;

/// A stored note.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// Primary key.
    pub id: i64,
    /// Title (1..=120 characters).
    pub title: String,
    /// Body (0..=10 000 characters).
    pub body: String,
    /// Priority 0..=5.
    pub priority: i64,
    /// Version bumped on every update (optimistic concurrency token).
    pub version: i64,
    /// Creation timestamp (UTC, RFC 3339).
    pub created_at: String,
    /// Last update timestamp (UTC, RFC 3339).
    pub updated_at: String,
}

impl Note {
    /// Reads a note from a row.
    pub fn from_row(row: &Row<'_>) -> Result<Note, DbError> {
        Ok(Note {
            id: row
                .get_by_name("id")
                .unwrap_or(DbValue::Null)
                .to_i64("id")?,
            title: row
                .get_by_name("title")
                .unwrap_or(DbValue::Null)
                .to_text("title")?
                .to_string(),
            body: row
                .get_by_name("body")
                .unwrap_or(DbValue::Null)
                .to_text("body")?
                .to_string(),
            priority: row
                .get_by_name("priority")
                .unwrap_or(DbValue::Null)
                .to_i64("priority")?,
            version: row
                .get_by_name("version")
                .unwrap_or(DbValue::Null)
                .to_i64("version")?,
            created_at: row
                .get_by_name("created_at")
                .unwrap_or(DbValue::Null)
                .to_text("created_at")?
                .to_string(),
            updated_at: row
                .get_by_name("updated_at")
                .unwrap_or(DbValue::Null)
                .to_text("updated_at")?
                .to_string(),
        })
    }

    /// JSON representation.
    pub fn to_json(&self) -> Value {
        Value::object([
            ("id", Value::from(self.id)),
            ("title", Value::from(self.title.clone())),
            ("body", Value::from(self.body.clone())),
            ("priority", Value::from(self.priority)),
            ("version", Value::from(self.version)),
            ("created_at", Value::from(self.created_at.clone())),
            ("updated_at", Value::from(self.updated_at.clone())),
        ])
    }
}

/// Fields accepted when creating a note.
#[derive(Debug, Clone, PartialEq)]
pub struct NewNote {
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// Priority.
    pub priority: i64,
}

/// Fields accepted when updating a note.
#[derive(Debug, Clone, PartialEq)]
pub struct NoteUpdate {
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// Priority.
    pub priority: i64,
    /// Version the client last saw (`None` = unconditional update).
    pub expected_version: Option<i64>,
}

/// Result of an update attempt.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateOutcome {
    /// Updated; the returned note carries the new version.
    Updated(Note),
    /// No note with that id.
    NotFound,
    /// The version check failed; the current state is returned.
    Conflict(Note),
}

/// Aggregate counters for `/api/stats`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stats {
    /// Total notes.
    pub total: i64,
    /// Notes per priority (0..=5), in order.
    pub by_priority: Vec<(i64, i64)>,
    /// Audit rows written.
    pub audit_entries: i64,
}

const COLUMNS: &str = "id, title, body, priority, version, created_at, updated_at";

/// The repository.
#[derive(Debug, Clone)]
pub struct NotesRepository {
    pool: DbPool,
}

impl NotesRepository {
    /// Wraps a pool.
    pub fn new(pool: DbPool) -> NotesRepository {
        NotesRepository { pool }
    }

    /// Pool handle (used by diagnostics).
    pub fn pool(&self) -> &DbPool {
        &self.pool
    }

    fn audit(connection: &Connection, note_id: i64, action: &str) -> Result<(), DbError> {
        connection.execute(
            "INSERT INTO audit_log (note_id, action) VALUES (?1, ?2)",
            &[Param::from(note_id), Param::from(action)],
        )?;
        Ok(())
    }

    /// Inserts a note and its audit trail in one transaction.
    pub fn create(&self, new: &NewNote) -> Result<Note, DbError> {
        let mut handle = self.pool.acquire()?;
        let transaction = handle.transaction()?;
        transaction.execute(
            "INSERT INTO notes (title, body, priority) VALUES (?1, ?2, ?3)",
            &[
                Param::from(new.title.as_str()),
                Param::from(new.body.as_str()),
                Param::from(new.priority),
            ],
        )?;
        let id: i64 = transaction.query_one("SELECT last_insert_rowid()", &[], |row| {
            row.get(0).to_i64("id")
        })?;
        Self::audit(transaction.connection(), id, "created")?;
        let note = transaction.query_one(
            &format!("SELECT {COLUMNS} FROM notes WHERE id = ?1"),
            &[Param::from(id)],
            Note::from_row,
        )?;
        transaction.commit()?;
        Ok(note)
    }

    /// Loads one note.
    pub fn get(&self, id: i64) -> Result<Option<Note>, DbError> {
        let notes = self.pool.with(|connection| {
            connection.query(
                &format!("SELECT {COLUMNS} FROM notes WHERE id = ?1"),
                &[Param::from(id)],
                Note::from_row,
            )
        })?;
        Ok(notes.into_iter().next())
    }

    /// Lists notes, newest first, with `total` for pagination.
    pub fn list(
        &self,
        limit: i64,
        offset: i64,
        query: Option<&str>,
    ) -> Result<(Vec<Note>, i64), DbError> {
        self.pool.with(|connection| {
            let (notes, total) = match query {
                // LIKE on a bound parameter: `%` is added here, the pattern is
                // never concatenated into SQL.
                Some(text) => {
                    let pattern = format!("%{}%", text.replace('%', "\\%").replace('_', "\\_"));
                    let notes = connection.query(
                        &format!(
                            "SELECT {COLUMNS} FROM notes WHERE title LIKE ?1 ESCAPE '\\' \
                             ORDER BY id DESC LIMIT ?2 OFFSET ?3"
                        ),
                        &[
                            Param::from(pattern.clone()),
                            Param::from(limit),
                            Param::from(offset),
                        ],
                        Note::from_row,
                    )?;
                    let total = connection.query_one(
                        "SELECT COUNT(*) FROM notes WHERE title LIKE ?1 ESCAPE '\\'",
                        &[Param::from(pattern)],
                        |row| row.get(0).to_i64("total"),
                    )?;
                    (notes, total)
                }
                None => {
                    let notes = connection.query(
                        &format!("SELECT {COLUMNS} FROM notes ORDER BY id DESC LIMIT ?1 OFFSET ?2"),
                        &[Param::from(limit), Param::from(offset)],
                        Note::from_row,
                    )?;
                    let total = connection.query_one("SELECT COUNT(*) FROM notes", &[], |row| {
                        row.get(0).to_i64("total")
                    })?;
                    (notes, total)
                }
            };
            Ok((notes, total))
        })
    }

    /// Updates a note, optionally guarded by an expected version.
    pub fn update(&self, id: i64, update: &NoteUpdate) -> Result<UpdateOutcome, DbError> {
        let mut handle = self.pool.acquire()?;
        let transaction = handle.transaction()?;
        let Some(current) = transaction
            .query(
                &format!("SELECT {COLUMNS} FROM notes WHERE id = ?1"),
                &[Param::from(id)],
                Note::from_row,
            )?
            .into_iter()
            .next()
        else {
            return Ok(UpdateOutcome::NotFound);
        };
        if let Some(expected) = update.expected_version
            && expected != current.version
        {
            return Ok(UpdateOutcome::Conflict(current));
        }
        transaction.execute(
            "UPDATE notes SET title = ?1, body = ?2, priority = ?3, \
             version = version + 1, updated_at = strftime('%Y-%m-%dT%H:%M:%fZ', 'now') \
             WHERE id = ?4",
            &[
                Param::from(update.title.as_str()),
                Param::from(update.body.as_str()),
                Param::from(update.priority),
                Param::from(id),
            ],
        )?;
        Self::audit(transaction.connection(), id, "updated")?;
        let note = transaction.query_one(
            &format!("SELECT {COLUMNS} FROM notes WHERE id = ?1"),
            &[Param::from(id)],
            Note::from_row,
        )?;
        transaction.commit()?;
        Ok(UpdateOutcome::Updated(note))
    }

    /// Deletes a note (and, by cascade, its audit rows).
    pub fn delete(&self, id: i64) -> Result<bool, DbError> {
        let mut handle = self.pool.acquire()?;
        let transaction = handle.transaction()?;
        let deleted = transaction.execute("DELETE FROM notes WHERE id = ?1", &[Param::from(id)])?;
        transaction.commit()?;
        Ok(deleted > 0)
    }

    /// Audit trail for a note, newest first.
    pub fn audit_trail(&self, id: i64, limit: i64) -> Result<Vec<(String, String)>, DbError> {
        self.pool.with(|connection| {
            connection.query(
                "SELECT action, at FROM audit_log WHERE note_id = ?1 ORDER BY id DESC LIMIT ?2",
                &[Param::from(id), Param::from(limit)],
                |row| {
                    Ok((
                        row.get(0).to_text("action")?.to_string(),
                        row.get(1).to_text("at")?.to_string(),
                    ))
                },
            )
        })
    }

    /// Aggregate statistics in one round trip.
    pub fn stats(&self) -> Result<Stats, DbError> {
        self.pool.with(|connection| {
            let total = connection.query_one("SELECT COUNT(*) FROM notes", &[], |row| {
                row.get(0).to_i64("total")
            })?;
            let by_priority = connection.query(
                "SELECT priority, COUNT(*) FROM notes GROUP BY priority ORDER BY priority",
                &[],
                |row| {
                    let priority = row.get(0).to_i64("priority")?;
                    let count = row.get(1).to_i64("count")?;
                    Ok((priority, count))
                },
            )?;
            let audit_entries =
                connection.query_one("SELECT COUNT(*) FROM audit_log", &[], |row| {
                    row.get(0).to_i64("audit")
                })?;
            Ok(Stats {
                total,
                by_priority,
                audit_entries,
            })
        })
    }

    /// Deletes notes older than `keep_days` (maintenance endpoint).
    pub fn purge_older_than(&self, keep_days: i64) -> Result<u64, DbError> {
        self.pool.with(|connection| {
            connection.execute(
                "DELETE FROM notes WHERE created_at < strftime('%Y-%m-%dT%H:%M:%fZ', 'now', ?1)",
                &[Param::from(format!("-{keep_days} days"))],
            )
        })
    }

    /// Classifies a database error for the HTTP layer without leaking details.
    pub fn classify(error: &DbError) -> nexa_http::HttpError {
        match error.kind {
            DbErrorKind::UniqueViolation | DbErrorKind::ConstraintViolation => {
                nexa_http::HttpError::unprocessable("the note violates a constraint")
            }
            DbErrorKind::Busy => nexa_http::HttpError::new(
                nexa_http::Status::SERVICE_UNAVAILABLE,
                "database_busy",
                "the database is busy; retry shortly",
            ),
            _ => {
                // Internal detail stays in the log, never in the response.
                nexa_http::HttpError::internal("database operation failed")
            }
        }
    }
}

/// Schema migrations owned by the sample application.
pub fn migrations() -> Vec<nexa_db::Migration> {
    vec![
        nexa_db::Migration::new(
            1,
            "create notes",
            "CREATE TABLE notes (
                id         INTEGER PRIMARY KEY AUTOINCREMENT,
                title      TEXT    NOT NULL,
                body       TEXT    NOT NULL DEFAULT '',
                priority   INTEGER NOT NULL DEFAULT 0,
                version    INTEGER NOT NULL DEFAULT 1,
                created_at TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                updated_at TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );
            CREATE INDEX notes_priority_idx ON notes (priority);",
        ),
        nexa_db::Migration::new(
            2,
            "create audit log",
            "CREATE TABLE audit_log (
                id      INTEGER PRIMARY KEY AUTOINCREMENT,
                note_id INTEGER NOT NULL REFERENCES notes (id) ON DELETE CASCADE,
                action  TEXT    NOT NULL,
                at      TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
            );
            CREATE INDEX audit_note_idx ON audit_log (note_id);",
        ),
    ]
}
