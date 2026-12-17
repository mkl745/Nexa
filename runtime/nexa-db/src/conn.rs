//! Connections, statements, rows and transactions.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr;
use std::time::Duration;

use crate::error::{DbError, DbErrorKind, DbResult};
use crate::ffi;
use crate::value::{DbValue, Param};

/// How to open a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbConfig {
    /// File path, or `:memory:`.
    pub path: String,
    /// Open read-only.
    pub read_only: bool,
    /// Create the file if missing (ignored for read-only).
    pub create_if_missing: bool,
    /// Busy-handler timeout; SQLite retries locked operations for this long.
    pub busy_timeout: Duration,
    /// Enable WAL journaling (ignored for `:memory:` databases).
    pub wal: bool,
    /// Enforce foreign keys (off by default in SQLite; off here too unless set).
    pub foreign_keys: bool,
}

impl DbConfig {
    /// A writable on-disk database, created when missing, in WAL mode.
    pub fn file(path: impl Into<String>) -> DbConfig {
        DbConfig {
            path: path.into(),
            read_only: false,
            create_if_missing: true,
            busy_timeout: Duration::from_secs(5),
            wal: true,
            foreign_keys: true,
        }
    }

    /// An in-memory database (dies with the connection).
    pub fn memory() -> DbConfig {
        DbConfig {
            path: ":memory:".to_string(),
            read_only: false,
            create_if_missing: true,
            busy_timeout: Duration::from_secs(5),
            wal: false,
            foreign_keys: true,
        }
    }

    /// Read-only access to an existing file.
    pub fn read_only(path: impl Into<String>) -> DbConfig {
        DbConfig {
            read_only: true,
            create_if_missing: false,
            ..DbConfig::file(path)
        }
    }
}

/// SQLite library version, when linked.
pub fn sqlite_version() -> Option<String> {
    if !cfg!(nexa_sqlite_available) {
        return None;
    }
    // SAFETY: `sqlite3_libversion` returns a static NUL-terminated string.
    let raw = unsafe { ffi::sqlite3_libversion() };
    if raw.is_null() {
        return None;
    }
    // SAFETY: the pointer is valid for the process lifetime.
    Some(
        unsafe { CStr::from_ptr(raw) }
            .to_string_lossy()
            .into_owned(),
    )
}

fn last_error(db: *mut ffi::sqlite3, fallback_code: c_int) -> DbError {
    if db.is_null() {
        return DbError::new(DbErrorKind::Other, fallback_code, "SQLite handle is null");
    }
    // SAFETY: `db` is a live connection handle owned by the caller.
    let message = unsafe {
        let raw = ffi::sqlite3_errmsg(db);
        if raw.is_null() {
            "unknown SQLite error".to_string()
        } else {
            CStr::from_ptr(raw).to_string_lossy().into_owned()
        }
    };
    // SAFETY: as above.
    let code = unsafe { ffi::sqlite3_extended_errcode(db) };
    DbError::from_code(code, message)
}

fn cstring(text: &str, what: &str) -> DbResult<CString> {
    CString::new(text).map_err(|_| {
        DbError::new(
            DbErrorKind::Misuse,
            0,
            format!("{what} contains a NUL byte; SQLite cannot represent it"),
        )
    })
}

/// A single connection.
///
/// `Connection` is `Send` but not `Sync`: SQLite is opened with
/// `SQLITE_OPEN_FULLMUTEX`, yet sharing one connection across threads serialises
/// every statement. Use [`crate::DbPool`] for concurrency instead.
pub struct Connection {
    raw: *mut ffi::sqlite3,
    path: String,
}

// SAFETY: SQLite is in serialised threading mode (`SQLITE_OPEN_FULLMUTEX`), so
// moving the handle between threads is sound; `&Connection` is never shared
// across threads because `Connection` is not `Sync`.
unsafe impl Send for Connection {}

impl std::fmt::Debug for Connection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Connection")
            .field("path", &self.path)
            .finish()
    }
}

impl Connection {
    /// Opens a connection according to `config`.
    pub fn open(config: &DbConfig) -> DbResult<Connection> {
        if !cfg!(nexa_sqlite_available) {
            return Err(DbError::unavailable());
        }
        let path = cstring(&config.path, "database path")?;
        let is_memory = config.path == ":memory:";
        let mut flags = ffi::OPEN_FULLMUTEX
            | if is_memory { ffi::OPEN_MEMORY } else { 0 }
            | if config.read_only {
                ffi::OPEN_READONLY
            } else {
                ffi::OPEN_READWRITE
                    | if config.create_if_missing {
                        ffi::OPEN_CREATE
                    } else {
                        0
                    }
            };
        if config.path.starts_with("file:") {
            flags |= ffi::OPEN_URI;
        }

        let mut raw: *mut ffi::sqlite3 = ptr::null_mut();
        // SAFETY: valid path pointer, valid out-pointer, null vfs.
        let rc = unsafe { ffi::sqlite3_open_v2(path.as_ptr(), &mut raw, flags, ptr::null()) };
        if rc != ffi::OK {
            let error = last_error(raw, rc);
            if !raw.is_null() {
                // SAFETY: the handle was created above and is no longer used.
                unsafe { ffi::sqlite3_close_v2(raw) };
            }
            return Err(error);
        }

        let connection = Connection {
            raw,
            path: config.path.clone(),
        };
        let busy_ms = config.busy_timeout.as_millis().min(c_int::MAX as u128) as c_int;
        // SAFETY: live handle.
        unsafe { ffi::sqlite3_busy_timeout(connection.raw, busy_ms) };
        if config.wal && !is_memory {
            // WAL is persistent; a failure here is not fatal (e.g. read-only FS).
            let _ = connection.execute_batch("PRAGMA journal_mode=WAL;");
        }
        connection.execute_batch(&format!(
            "PRAGMA foreign_keys={};",
            if config.foreign_keys { "ON" } else { "OFF" }
        ))?;
        // A database that is not a database should fail here, not on first query.
        connection.execute_batch("PRAGMA schema_version;")?;
        Ok(connection)
    }

    /// Connection to `:memory:`.
    pub fn open_in_memory() -> DbResult<Connection> {
        Connection::open(&DbConfig::memory())
    }

    /// Path this connection was opened with.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// Row count changed by the most recent `INSERT`/`UPDATE`/`DELETE`.
    pub fn changes(&self) -> u64 {
        // SAFETY: live handle.
        unsafe { ffi::sqlite3_changes(self.raw) }.max(0) as u64
    }

    /// Row id of the most recent successful insert.
    pub fn last_insert_rowid(&self) -> i64 {
        // SAFETY: live handle.
        unsafe { ffi::sqlite3_last_insert_rowid(self.raw) }
    }

    /// Runs one or more statements with no parameters or results.
    ///
    /// Only for schema/PRAGMA work: user data must go through parameters.
    pub fn execute_batch(&self, sql: &str) -> DbResult<()> {
        let sql_c = cstring(sql, "SQL")?;
        let mut error_message: *mut c_char = ptr::null_mut();
        // SAFETY: valid handle, valid statement, no callback, message out-pointer
        // is freed below with the matching allocator.
        let rc = unsafe {
            ffi::sqlite3_exec(
                self.raw,
                sql_c.as_ptr(),
                ptr::null_mut::<c_void>(),
                ptr::null_mut(),
                &mut error_message,
            )
        };
        if rc != ffi::OK {
            let message = if error_message.is_null() {
                last_error(self.raw, rc).message
            } else {
                // SAFETY: SQLite allocated this string; freed immediately below.
                let text = unsafe { CStr::from_ptr(error_message) }
                    .to_string_lossy()
                    .into_owned();
                // SAFETY: `sqlite3_free` matches SQLite's allocator.
                unsafe { ffi::sqlite3_free(error_message.cast()) };
                text
            };
            return Err(DbError::from_code(rc, message));
        }
        Ok(())
    }

    /// Prepares a single statement.
    ///
    /// Trailing SQL after the first statement is rejected: silently ignoring a
    /// second statement is how "parameterised" code turns into injection.
    pub fn prepare(&self, sql: &str) -> DbResult<Statement<'_>> {
        Statement::prepare(self, sql)
    }

    /// Executes a statement that returns no rows, and reports the change count.
    pub fn execute(&self, sql: &str, params: &[Param]) -> DbResult<u64> {
        let mut statement = self.prepare(sql)?;
        statement.bind_all(params)?;
        if statement.step()? {
            return Err(DbError::new(
                DbErrorKind::Misuse,
                0,
                "execute() was given a statement that returns rows; use query()",
            ));
        }
        Ok(self.changes())
    }

    /// Runs a query and maps every row.
    pub fn query<T>(
        &self,
        sql: &str,
        params: &[Param],
        mut mapper: impl FnMut(&Row<'_>) -> DbResult<T>,
    ) -> DbResult<Vec<T>> {
        let mut statement = self.prepare(sql)?;
        statement.bind_all(params)?;
        let mut rows = Vec::new();
        while statement.step()? {
            let row = Row {
                statement: &statement,
            };
            rows.push(mapper(&row)?);
        }
        Ok(rows)
    }

    /// Runs a query that must return exactly one row.
    pub fn query_one<T>(
        &self,
        sql: &str,
        params: &[Param],
        mut mapper: impl FnMut(&Row<'_>) -> DbResult<T>,
    ) -> DbResult<T> {
        let mut statement = self.prepare(sql)?;
        statement.bind_all(params)?;
        if !statement.step()? {
            return Err(DbError::new(
                DbErrorKind::Other,
                0,
                "query returned no rows",
            ));
        }
        let value = {
            let row = Row {
                statement: &statement,
            };
            mapper(&row)?
        };
        if statement.step()? {
            return Err(DbError::new(
                DbErrorKind::Other,
                0,
                "query returned more than one row",
            ));
        }
        Ok(value)
    }

    /// Runs a query for its side effect and returns whether any row existed.
    pub fn exists(&self, sql: &str, params: &[Param]) -> DbResult<bool> {
        let mut statement = self.prepare(sql)?;
        statement.bind_all(params)?;
        statement.step()
    }

    /// Starts a transaction (`BEGIN IMMEDIATE`, SQLite's serialisable mode).
    pub fn transaction(&mut self) -> DbResult<Transaction<'_>> {
        self.execute_batch("BEGIN IMMEDIATE;")?;
        Ok(Transaction {
            connection: self,
            finished: false,
        })
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        if self.raw.is_null() {
            return;
        }
        // SAFETY: the handle is owned by `self`; `close_v2` defers the actual
        // close until the last prepared statement is finalised.
        let rc = unsafe { ffi::sqlite3_close_v2(self.raw) };
        debug_assert_eq!(rc, ffi::OK, "sqlite3_close_v2 failed with {rc}");
        self.raw = ptr::null_mut();
    }
}

/// A prepared statement.
pub struct Statement<'c> {
    raw: *mut ffi::sqlite3_stmt,
    connection: &'c Connection,
    names: Vec<String>,
    parameter_count: usize,
}

impl std::fmt::Debug for Statement<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Statement")
            .field("columns", &self.names)
            .field("parameters", &self.parameter_count)
            .finish()
    }
}

impl<'c> Statement<'c> {
    fn prepare(connection: &'c Connection, sql: &str) -> DbResult<Statement<'c>> {
        if !cfg!(nexa_sqlite_available) {
            return Err(DbError::unavailable());
        }
        let sql_c = cstring(sql, "SQL")?;
        let mut raw: *mut ffi::sqlite3_stmt = ptr::null_mut();
        let mut tail: *const c_char = ptr::null();
        // SAFETY: live connection, valid SQL pointer with explicit length, valid
        // out-pointers.
        let rc = unsafe {
            ffi::sqlite3_prepare_v2(
                connection.raw,
                sql_c.as_ptr(),
                sql_c.as_bytes().len() as c_int,
                &mut raw,
                &mut tail,
            )
        };
        if rc != ffi::OK {
            if !raw.is_null() {
                // SAFETY: partially prepared statement; free it.
                unsafe { ffi::sqlite3_finalize(raw) };
            }
            return Err(last_error(connection.raw, rc));
        }
        if raw.is_null() {
            return Err(DbError::new(
                DbErrorKind::Misuse,
                0,
                "statement is empty or only whitespace",
            ));
        }

        // Reject trailing SQL (see `Connection::prepare`).
        if !tail.is_null() {
            let consumed = tail as usize - sql_c.as_ptr() as usize;
            let remaining = &sql[consumed.min(sql.len())..];
            if !remaining.trim().is_empty() {
                // SAFETY: statement not yet exposed.
                unsafe { ffi::sqlite3_finalize(raw) };
                return Err(DbError::new(
                    DbErrorKind::Misuse,
                    0,
                    "only one SQL statement per call is allowed",
                ));
            }
        }

        // SAFETY: live statement; `column_count`/`column_name` are valid here.
        let (column_count, parameter_count) = unsafe {
            (
                ffi::sqlite3_column_count(raw),
                ffi::sqlite3_bind_parameter_count(raw),
            )
        };
        let mut names = Vec::with_capacity(column_count.max(0) as usize);
        for index in 0..column_count {
            // SAFETY: index in range; the name is a static-ish pointer owned by
            // the statement and copied here.
            let name = unsafe {
                let ptr = ffi::sqlite3_column_name(raw, index);
                if ptr.is_null() {
                    format!("#{index}")
                } else {
                    CStr::from_ptr(ptr).to_string_lossy().into_owned()
                }
            };
            names.push(name);
        }

        Ok(Statement {
            raw,
            connection,
            names,
            parameter_count: parameter_count.max(0) as usize,
        })
    }

    /// Column names in result order.
    pub fn column_names(&self) -> &[String] {
        &self.names
    }

    /// Number of bindable parameters.
    pub fn parameter_count(&self) -> usize {
        self.parameter_count
    }

    /// Binds one parameter (1-based index).
    pub fn bind(&mut self, index: usize, param: &Param) -> DbResult<()> {
        if index == 0 || index > self.parameter_count {
            return Err(DbError::new(
                DbErrorKind::Misuse,
                0,
                format!(
                    "parameter index {index} is out of range (statement has {})",
                    self.parameter_count
                ),
            ));
        }
        let index = index as c_int;
        // SAFETY: live statement, index validated, and TEXT/BLOB buffers are
        // copied by SQLite because the destructor is SQLITE_TRANSIENT.
        let rc = unsafe {
            match param {
                Param::Null => ffi::sqlite3_bind_null(self.raw, index),
                Param::Integer(value) => ffi::sqlite3_bind_int64(self.raw, index, *value),
                Param::Real(value) => ffi::sqlite3_bind_double(self.raw, index, *value),
                Param::Text(text) => ffi::sqlite3_bind_text(
                    self.raw,
                    index,
                    text.as_ptr().cast(),
                    text.len() as c_int,
                    ffi::transient(),
                ),
                Param::Blob(bytes) => ffi::sqlite3_bind_blob(
                    self.raw,
                    index,
                    bytes.as_ptr().cast(),
                    bytes.len() as c_int,
                    ffi::transient(),
                ),
            }
        };
        if rc != ffi::OK {
            return Err(last_error(self.connection.raw, rc));
        }
        Ok(())
    }

    /// Binds every parameter in order.
    pub fn bind_all(&mut self, params: &[Param]) -> DbResult<()> {
        if params.len() != self.parameter_count {
            return Err(DbError::new(
                DbErrorKind::Misuse,
                0,
                format!(
                    "statement expects {} parameter(s) but {} were supplied",
                    self.parameter_count,
                    params.len()
                ),
            ));
        }
        for (offset, param) in params.iter().enumerate() {
            self.bind(offset + 1, param)?;
        }
        Ok(())
    }

    /// Advances the statement. `true` means a row is available.
    pub fn step(&mut self) -> DbResult<bool> {
        // SAFETY: live statement.
        match unsafe { ffi::sqlite3_step(self.raw) } {
            ffi::ROW => Ok(true),
            ffi::DONE => Ok(false),
            code => Err(last_error(self.connection.raw, code)),
        }
    }

    /// Resets the statement for reuse, clearing bound values.
    pub fn reset(&mut self) -> DbResult<()> {
        // SAFETY: live statement.
        let rc = unsafe { ffi::sqlite3_clear_bindings(self.raw) };
        if rc != ffi::OK {
            return Err(last_error(self.connection.raw, rc));
        }
        // SAFETY: as above.
        let rc = unsafe { ffi::sqlite3_reset(self.raw) };
        if rc != ffi::OK {
            return Err(last_error(self.connection.raw, rc));
        }
        Ok(())
    }

    /// Reads the current row.
    pub fn row(&self) -> Row<'_> {
        Row { statement: self }
    }

    fn column(&self, index: usize) -> DbValue {
        if index >= self.names.len() {
            return DbValue::Null;
        }
        let index = index as c_int;
        // SAFETY: live statement positioned on a row, index in range.
        unsafe {
            match ffi::sqlite3_column_type(self.raw, index) {
                ffi::INTEGER => DbValue::Integer(ffi::sqlite3_column_int64(self.raw, index)),
                ffi::FLOAT => DbValue::Real(ffi::sqlite3_column_double(self.raw, index)),
                ffi::TEXT => {
                    let ptr = ffi::sqlite3_column_text(self.raw, index);
                    let len = ffi::sqlite3_column_bytes(self.raw, index).max(0) as usize;
                    if ptr.is_null() {
                        DbValue::Text(String::new())
                    } else {
                        // Copy immediately: the buffer lives only until the next
                        // step/reset/finalize.
                        let bytes = std::slice::from_raw_parts(ptr, len);
                        // Invalid UTF-8 is replaced; store arbitrary bytes as BLOB.
                        DbValue::Text(String::from_utf8_lossy(bytes).into_owned())
                    }
                }
                ffi::BLOB => {
                    let ptr = ffi::sqlite3_column_blob(self.raw, index).cast::<u8>();
                    let len = ffi::sqlite3_column_bytes(self.raw, index).max(0) as usize;
                    if ptr.is_null() || len == 0 {
                        DbValue::Blob(Vec::new())
                    } else {
                        DbValue::Blob(std::slice::from_raw_parts(ptr, len).to_vec())
                    }
                }
                _ => DbValue::Null,
            }
        }
    }
}

impl Drop for Statement<'_> {
    fn drop(&mut self) {
        if self.raw.is_null() {
            return;
        }
        // SAFETY: the statement is owned by `self` and was never exposed outside
        // this module.
        unsafe { ffi::sqlite3_finalize(self.raw) };
        self.raw = ptr::null_mut();
    }
}

/// A row of the current result set.
pub struct Row<'a> {
    statement: &'a Statement<'a>,
}

impl Row<'_> {
    /// Number of columns.
    pub fn len(&self) -> usize {
        self.statement.names.len()
    }

    /// True when the statement produced no columns.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Column names.
    pub fn names(&self) -> &[String] {
        &self.statement.names
    }

    /// Value at `index` (NULL when out of range).
    pub fn get(&self, index: usize) -> DbValue {
        self.statement.column(index)
    }

    /// Value of the first column named `name`.
    pub fn get_by_name(&self, name: &str) -> Option<DbValue> {
        let index = self
            .statement
            .names
            .iter()
            .position(|candidate| candidate == name)?;
        Some(self.statement.column(index))
    }

    /// Renders the row as a JSON object (BLOBs are base64-encoded).
    pub fn to_json_object(&self) -> nexa_http::json::Value {
        let mut fields: Vec<(String, nexa_http::json::Value)> = Vec::new();
        for index in 0..self.len() {
            let name = self.statement.names[index].clone();
            fields.push((name, self.statement.column(index).to_json()));
        }
        let borrowed: Vec<(&str, nexa_http::json::Value)> = fields
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()))
            .collect();
        nexa_http::json::Value::object(borrowed)
    }
}

/// An open transaction. Rolls back on drop unless committed.
pub struct Transaction<'c> {
    connection: &'c mut Connection,
    finished: bool,
}

impl std::fmt::Debug for Transaction<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Transaction")
            .field("path", &self.connection.path)
            .field("finished", &self.finished)
            .finish()
    }
}

impl Transaction<'_> {
    /// The underlying connection.
    pub fn connection(&self) -> &Connection {
        self.connection
    }

    /// Executes a statement inside the transaction.
    pub fn execute(&self, sql: &str, params: &[Param]) -> DbResult<u64> {
        self.connection.execute(sql, params)
    }

    /// Runs a query inside the transaction that must return exactly one row.
    pub fn query_one<T>(
        &self,
        sql: &str,
        params: &[Param],
        mapper: impl FnMut(&Row<'_>) -> DbResult<T>,
    ) -> DbResult<T> {
        self.connection.query_one(sql, params, mapper)
    }

    /// Runs a query inside the transaction.
    pub fn query<T>(
        &self,
        sql: &str,
        params: &[Param],
        mapper: impl FnMut(&Row<'_>) -> DbResult<T>,
    ) -> DbResult<Vec<T>> {
        self.connection.query(sql, params, mapper)
    }

    /// Commits.
    pub fn commit(mut self) -> DbResult<()> {
        self.connection.execute_batch("COMMIT;")?;
        self.finished = true;
        Ok(())
    }

    /// Rolls back.
    pub fn rollback(mut self) -> DbResult<()> {
        self.connection.execute_batch("ROLLBACK;")?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for Transaction<'_> {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        // A failed rollback here means the connection is already broken; there is
        // nothing more a Drop impl can do, and panicking would abort the process.
        let _ = self.connection.execute_batch("ROLLBACK;");
        self.finished = true;
    }
}
