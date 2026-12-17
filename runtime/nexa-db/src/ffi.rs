//! Raw SQLite 3 C API declarations.
//!
//! This is the only module of `nexa-db` that uses `unsafe`. It is a thin,
//! mechanical translation of the stable SQLite C API; every wrapper in
//! `conn.rs` documents the invariants it upholds.

#![allow(non_camel_case_types)]

use std::ffi::{c_char, c_double, c_int, c_void};

/// Opaque database handle.
#[repr(C)]
pub struct sqlite3 {
    _private: [u8; 0],
}

/// Opaque prepared-statement handle.
#[repr(C)]
pub struct sqlite3_stmt {
    _private: [u8; 0],
}

/// Destructor callback type used by the bind functions.
pub type Destructor = Option<unsafe extern "C" fn(*mut c_void)>;

/// `SQLITE_TRANSIENT`: tells SQLite to copy the bound bytes immediately.
///
/// In C this is `((sqlite3_destructor_type)-1)`; converting that sentinel into
/// the Rust function-pointer type is the documented equivalent.
pub fn transient() -> Destructor {
    // SAFETY: `-1` is the SQLite-documented sentinel value for this argument and
    // is never called as a function pointer; it is only compared by SQLite.
    unsafe { std::mem::transmute::<isize, Destructor>(-1) }
}

// Result codes -------------------------------------------------------------
pub const OK: c_int = 0;
pub const ROW: c_int = 100;
pub const DONE: c_int = 101;
pub const BUSY: c_int = 5;
pub const LOCKED: c_int = 6;
pub const READONLY: c_int = 8;
pub const CORRUPT: c_int = 11;
pub const MISUSE: c_int = 21;
pub const NOTADB: c_int = 26;
pub const CONSTRAINT: c_int = 19;
pub const CONSTRAINT_CHECK: c_int = 275;
pub const CONSTRAINT_FOREIGNKEY: c_int = 787;
pub const CONSTRAINT_NOTNULL: c_int = 1299;
pub const CONSTRAINT_PRIMARYKEY: c_int = 1555;
pub const CONSTRAINT_UNIQUE: c_int = 2067;

// Open flags ---------------------------------------------------------------
pub const OPEN_READONLY: c_int = 0x0000_0001;
pub const OPEN_READWRITE: c_int = 0x0000_0002;
pub const OPEN_CREATE: c_int = 0x0000_0004;
pub const OPEN_URI: c_int = 0x0000_0040;
pub const OPEN_MEMORY: c_int = 0x0000_0080;
pub const OPEN_FULLMUTEX: c_int = 0x0001_0000;

// Column types -------------------------------------------------------------
pub const INTEGER: c_int = 1;
pub const FLOAT: c_int = 2;
pub const TEXT: c_int = 3;
pub const BLOB: c_int = 4;
pub const NULL: c_int = 5;

// `+verbatim` links the exact soname (`-l:libsqlite3.so.0`) and, unlike
// `cargo:rustc-link-arg`, the requirement is recorded in the crate metadata, so
// dependents linking against `nexa-db` also get it.
#[link(name = "libsqlite3.so.0", kind = "dylib", modifiers = "+verbatim")]
unsafe extern "C" {
    pub fn sqlite3_open_v2(
        filename: *const c_char,
        db: *mut *mut sqlite3,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    pub fn sqlite3_close_v2(db: *mut sqlite3) -> c_int;
    pub fn sqlite3_errmsg(db: *mut sqlite3) -> *const c_char;
    pub fn sqlite3_extended_errcode(db: *mut sqlite3) -> c_int;
    pub fn sqlite3_libversion() -> *const c_char;
    pub fn sqlite3_busy_timeout(db: *mut sqlite3, ms: c_int) -> c_int;
    pub fn sqlite3_changes(db: *mut sqlite3) -> c_int;
    pub fn sqlite3_last_insert_rowid(db: *mut sqlite3) -> i64;
    pub fn sqlite3_exec(
        db: *mut sqlite3,
        sql: *const c_char,
        callback: *mut c_void,
        arg: *mut c_void,
        errmsg: *mut *mut c_char,
    ) -> c_int;
    pub fn sqlite3_free(ptr: *mut c_void);

    pub fn sqlite3_prepare_v2(
        db: *mut sqlite3,
        sql: *const c_char,
        nbytes: c_int,
        stmt: *mut *mut sqlite3_stmt,
        tail: *mut *const c_char,
    ) -> c_int;
    pub fn sqlite3_finalize(stmt: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_reset(stmt: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_clear_bindings(stmt: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_step(stmt: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_bind_parameter_count(stmt: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_bind_int64(stmt: *mut sqlite3_stmt, index: c_int, value: i64) -> c_int;
    pub fn sqlite3_bind_double(stmt: *mut sqlite3_stmt, index: c_int, value: c_double) -> c_int;
    pub fn sqlite3_bind_null(stmt: *mut sqlite3_stmt, index: c_int) -> c_int;
    pub fn sqlite3_bind_text(
        stmt: *mut sqlite3_stmt,
        index: c_int,
        value: *const c_char,
        length: c_int,
        destructor: Destructor,
    ) -> c_int;
    pub fn sqlite3_bind_blob(
        stmt: *mut sqlite3_stmt,
        index: c_int,
        value: *const c_void,
        length: c_int,
        destructor: Destructor,
    ) -> c_int;
    pub fn sqlite3_column_count(stmt: *mut sqlite3_stmt) -> c_int;
    pub fn sqlite3_column_name(stmt: *mut sqlite3_stmt, index: c_int) -> *const c_char;
    pub fn sqlite3_column_type(stmt: *mut sqlite3_stmt, index: c_int) -> c_int;
    pub fn sqlite3_column_int64(stmt: *mut sqlite3_stmt, index: c_int) -> i64;
    pub fn sqlite3_column_double(stmt: *mut sqlite3_stmt, index: c_int) -> c_double;
    pub fn sqlite3_column_text(stmt: *mut sqlite3_stmt, index: c_int) -> *const u8;
    pub fn sqlite3_column_blob(stmt: *mut sqlite3_stmt, index: c_int) -> *const c_void;
    pub fn sqlite3_column_bytes(stmt: *mut sqlite3_stmt, index: c_int) -> c_int;
}
