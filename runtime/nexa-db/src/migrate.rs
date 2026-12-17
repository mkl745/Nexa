//! Forward-only schema migrations, applied inside transactions.

use crate::conn::Connection;
use crate::error::{DbError, DbErrorKind, DbResult};
use crate::value::Param;

/// The bookkeeping table.
const MIGRATIONS_TABLE: &str = "\
CREATE TABLE IF NOT EXISTS _nexa_migrations (
    version    INTEGER PRIMARY KEY,
    name       TEXT NOT NULL,
    applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);";

/// One migration step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Migration {
    /// Monotonically increasing version.
    pub version: i64,
    /// Human-readable name (stored in the bookkeeping table).
    pub name: &'static str,
    /// SQL executed as one transaction.
    pub sql: &'static str,
}

impl Migration {
    /// Builds a migration.
    pub const fn new(version: i64, name: &'static str, sql: &'static str) -> Migration {
        Migration { version, name, sql }
    }
}

/// What `run` did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MigrationReport {
    /// Versions applied in this run, in order.
    pub applied: Vec<i64>,
    /// Versions that were already applied.
    pub skipped: Vec<i64>,
}

impl MigrationReport {
    /// True when nothing had to be applied.
    pub fn is_noop(&self) -> bool {
        self.applied.is_empty()
    }
}

/// Applies an ordered list of migrations.
#[derive(Debug, Clone)]
pub struct Migrator {
    migrations: Vec<Migration>,
}

impl Migrator {
    /// Validates ordering and uniqueness up front: a duplicated or out-of-order
    /// version is a programming error, not a runtime condition.
    pub fn new(mut migrations: Vec<Migration>) -> DbResult<Migrator> {
        migrations.sort_by_key(|migration| migration.version);
        for pair in migrations.windows(2) {
            if pair[0].version == pair[1].version {
                return Err(DbError::new(
                    DbErrorKind::Misuse,
                    0,
                    format!("duplicate migration version {}", pair[0].version),
                ));
            }
        }
        if migrations.iter().any(|migration| migration.version <= 0) {
            return Err(DbError::new(
                DbErrorKind::Misuse,
                0,
                "migration versions must be positive",
            ));
        }
        Ok(Migrator { migrations })
    }

    /// The migration list, ordered.
    pub fn migrations(&self) -> &[Migration] {
        &self.migrations
    }

    /// Versions recorded in the database.
    pub fn applied_versions(&self, connection: &Connection) -> DbResult<Vec<i64>> {
        connection.execute_batch(MIGRATIONS_TABLE)?;
        let rows = connection.query(
            "SELECT version FROM _nexa_migrations ORDER BY version ASC",
            &[],
            |row| row.get(0).to_i64("version"),
        )?;
        Ok(rows)
    }

    /// Versions still to apply.
    pub fn pending(&self, connection: &Connection) -> DbResult<Vec<i64>> {
        let applied = self.applied_versions(connection)?;
        Ok(self
            .migrations
            .iter()
            .map(|migration| migration.version)
            .filter(|version| !applied.contains(version))
            .collect())
    }

    /// Applies every pending migration. Each migration runs in its own
    /// transaction: a failure leaves the database at the last good version.
    pub fn run(&self, connection: &mut Connection) -> DbResult<MigrationReport> {
        let applied = self.applied_versions(connection)?;
        let mut report = MigrationReport::default();
        for migration in &self.migrations {
            if applied.contains(&migration.version) {
                report.skipped.push(migration.version);
                continue;
            }
            let transaction = connection.transaction()?;
            transaction.execute_batch_of(migration.sql)?;
            transaction.execute(
                "INSERT INTO _nexa_migrations (version, name) VALUES (?1, ?2)",
                &[
                    Param::Integer(migration.version),
                    Param::Text(migration.name.to_string()),
                ],
            )?;
            transaction.commit()?;
            report.applied.push(migration.version);
        }
        Ok(report)
    }

    /// Refuses to start when the database is ahead of the binary: that is a
    /// deployment error, and continuing would silently corrupt data.
    pub fn verify_not_ahead(&self, connection: &Connection) -> DbResult<()> {
        let applied = self.applied_versions(connection)?;
        let highest_known = self.migrations.iter().map(|m| m.version).max().unwrap_or(0);
        if let Some(&version) = applied.iter().max()
            && version > highest_known
        {
            return Err(DbError::new(
                DbErrorKind::Misuse,
                0,
                format!(
                    "database schema version {version} is newer than this binary ({highest_known})"
                ),
            ));
        }
        Ok(())
    }
}

impl<'c> crate::conn::Transaction<'c> {
    /// Executes a (trusted, compile-time) SQL script inside this transaction.
    /// Only schema statements are expected here; user data goes through
    /// parameters.
    pub fn execute_batch_of(&self, sql: &str) -> DbResult<()> {
        self.connection().execute_batch(sql)
    }
}
