//! Errors, classified by SQLite result code.

use std::fmt;

/// Coarse error classification used by callers (and by HTTP mapping).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DbErrorKind {
    /// Unique/Primary-key violation.
    UniqueViolation,
    /// NOT NULL / CHECK / FOREIGN KEY violation.
    ConstraintViolation,
    /// Database or table locked by another writer; retryable.
    Busy,
    /// Attempted write on a read-only connection/database.
    ReadOnly,
    /// The file is not a database, or is corrupted.
    Corrupt,
    /// The API was used incorrectly (e.g. wrong bind count, multi-statement SQL).
    Misuse,
    /// io/OS-level failure.
    Io,
    /// SQLite library not available in this build.
    Unavailable,
    /// Anything else reported by SQLite.
    Other,
}

impl DbErrorKind {
    /// Stable token for logs and API payloads.
    pub fn as_str(self) -> &'static str {
        match self {
            DbErrorKind::UniqueViolation => "unique_violation",
            DbErrorKind::ConstraintViolation => "constraint_violation",
            DbErrorKind::Busy => "busy",
            DbErrorKind::ReadOnly => "read_only",
            DbErrorKind::Corrupt => "corrupt",
            DbErrorKind::Misuse => "misuse",
            DbErrorKind::Io => "io",
            DbErrorKind::Unavailable => "unavailable",
            DbErrorKind::Other => "other",
        }
    }

    /// Whether the operation may be retried as-is.
    pub fn is_retryable(self) -> bool {
        matches!(self, DbErrorKind::Busy)
    }
}

/// A database failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbError {
    /// Classification.
    pub kind: DbErrorKind,
    /// Raw SQLite extended result code (`0` when not applicable).
    pub code: i32,
    /// SQLite's own message.
    pub message: String,
}

impl DbError {
    /// Builds an error from a SQLite code and message.
    pub fn new(kind: DbErrorKind, code: i32, message: impl Into<String>) -> DbError {
        DbError {
            kind,
            code,
            message: message.into(),
        }
    }

    /// Library missing in this build.
    pub fn unavailable() -> DbError {
        DbError::new(
            DbErrorKind::Unavailable,
            -1,
            "SQLite 3 shared library not found at build time",
        )
    }

    /// Classifies a SQLite extended result code.
    pub fn from_code(code: i32, message: impl Into<String>) -> DbError {
        let kind = match code {
            super::ffi::CONSTRAINT_UNIQUE | super::ffi::CONSTRAINT_PRIMARYKEY => {
                DbErrorKind::UniqueViolation
            }
            super::ffi::CONSTRAINT
            | super::ffi::CONSTRAINT_NOTNULL
            | super::ffi::CONSTRAINT_FOREIGNKEY
            | super::ffi::CONSTRAINT_CHECK => DbErrorKind::ConstraintViolation,
            super::ffi::BUSY | super::ffi::LOCKED => DbErrorKind::Busy,
            super::ffi::READONLY => DbErrorKind::ReadOnly,
            super::ffi::CORRUPT | super::ffi::NOTADB => DbErrorKind::Corrupt,
            super::ffi::MISUSE => DbErrorKind::Misuse,
            _ => DbErrorKind::Other,
        };
        DbError {
            kind,
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for DbError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} (code {}): {}",
            self.kind.as_str(),
            self.code,
            self.message
        )
    }
}

impl std::error::Error for DbError {}

impl From<DbError> for nexa_runtime_core::RuntimeError {
    fn from(error: DbError) -> nexa_runtime_core::RuntimeError {
        use nexa_runtime_core::ErrorKind;
        let kind = match error.kind {
            DbErrorKind::Unavailable => ErrorKind::Config,
            DbErrorKind::Busy => ErrorKind::Timeout,
            DbErrorKind::Misuse
            | DbErrorKind::UniqueViolation
            | DbErrorKind::ConstraintViolation => ErrorKind::Database,
            DbErrorKind::Corrupt | DbErrorKind::Io | DbErrorKind::ReadOnly | DbErrorKind::Other => {
                ErrorKind::Database
            }
        };
        nexa_runtime_core::RuntimeError::new(kind, error.to_string())
    }
}

/// Result alias.
pub type DbResult<T> = Result<T, DbError>;
