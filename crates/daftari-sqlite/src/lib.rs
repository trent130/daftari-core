//! SQLite implementation of Daftari's persistence boundary.

use std::path::{Path, PathBuf};
use std::time::Duration;

use daftari_period::LockRegistry;
use daftari_persistence::{LedgerRepository, PersistedState, RepositoryError};
use daftari_store::EventLog;
use rusqlite::backup::Backup;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

const SCHEMA_VERSION: i64 = 1;

/// A local SQLite repository configured for crash-safe, concurrent CLI use.
pub struct SqliteRepository {
    connection: Connection,
    path: PathBuf,
}

impl SqliteRepository {
    /// Opens or creates `path`, applies schema migrations, and enables WAL,
    /// full synchronous durability, foreign keys, and a five-second busy
    /// timeout.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, RepositoryError> {
        let path = path.as_ref().to_path_buf();
        let mut connection = Connection::open(&path).map_err(backend)?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(backend)?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(backend)?;
        connection
            .pragma_update(None, "synchronous", "FULL")
            .map_err(backend)?;
        connection
            .pragma_update(None, "foreign_keys", true)
            .map_err(backend)?;
        migrate(&mut connection)?;

        let integrity: String = connection
            .query_row("PRAGMA quick_check", [], |row| row.get(0))
            .map_err(backend)?;
        if integrity != "ok" {
            return Err(RepositoryError::Backend(format!(
                "SQLite quick_check failed: {integrity}"
            )));
        }
        Ok(Self { connection, path })
    }

    /// Returns the database path this repository opened.
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl LedgerRepository for SqliteRepository {
    fn load(&self) -> Result<PersistedState, RepositoryError> {
        let row = self
            .connection
            .query_row(
                "SELECT revision, event_log_json, locks_json FROM ledger_state WHERE id = 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(backend)?
            .ok_or(RepositoryError::NotInitialized)?;
        let revision = u64::try_from(row.0)
            .map_err(|_| RepositoryError::Backend("negative repository revision".to_string()))?;
        let event_log = EventLog::load(&row.1)
            .map_err(|error| RepositoryError::Backend(format!("invalid event log: {error}")))?;
        let locks = serde_json::from_str(&row.2)
            .map_err(|error| RepositoryError::Backend(format!("invalid lock registry: {error}")))?;
        Ok(PersistedState {
            revision,
            event_log,
            locks,
        })
    }

    fn initialize(
        &mut self,
        event_log: &EventLog,
        locks: &LockRegistry,
    ) -> Result<u64, RepositoryError> {
        let log_json = event_log.save();
        let locks_json = serde_json::to_string(locks)
            .map_err(|error| RepositoryError::Backend(error.to_string()))?;
        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(backend)?;
        let exists: bool = transaction
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM ledger_state WHERE id = 1)",
                [],
                |row| row.get(0),
            )
            .map_err(backend)?;
        if exists {
            return Err(RepositoryError::AlreadyInitialized);
        }
        transaction
            .execute(
                "INSERT INTO ledger_state (id, revision, event_log_json, locks_json) VALUES (1, 0, ?1, ?2)",
                params![log_json, locks_json],
            )
            .map_err(backend)?;
        transaction.commit().map_err(backend)?;
        Ok(0)
    }

    fn commit(
        &mut self,
        expected_revision: u64,
        event_log: &EventLog,
        locks: &LockRegistry,
    ) -> Result<u64, RepositoryError> {
        let new_revision = expected_revision
            .checked_add(1)
            .ok_or(RepositoryError::RevisionOverflow)?;
        let expected =
            i64::try_from(expected_revision).map_err(|_| RepositoryError::RevisionOverflow)?;
        let next = i64::try_from(new_revision).map_err(|_| RepositoryError::RevisionOverflow)?;
        let log_json = event_log.save();
        let locks_json = serde_json::to_string(locks)
            .map_err(|error| RepositoryError::Backend(error.to_string()))?;

        let transaction = self
            .connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(backend)?;
        let changed = transaction
            .execute(
                "UPDATE ledger_state SET revision = ?1, event_log_json = ?2, locks_json = ?3 WHERE id = 1 AND revision = ?4",
                params![next, log_json, locks_json, expected],
            )
            .map_err(backend)?;
        if changed == 0 {
            let actual = transaction
                .query_row(
                    "SELECT revision FROM ledger_state WHERE id = 1",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .optional()
                .map_err(backend)?
                .ok_or(RepositoryError::NotInitialized)?;
            return Err(RepositoryError::Conflict {
                expected: expected_revision,
                actual: u64::try_from(actual).map_err(|_| {
                    RepositoryError::Backend("negative repository revision".to_string())
                })?,
            });
        }
        transaction.commit().map_err(backend)?;
        Ok(new_revision)
    }

    fn backup(&self, destination: &Path) -> Result<(), RepositoryError> {
        if destination.exists() {
            return Err(RepositoryError::BackupDestinationExists(
                destination.display().to_string(),
            ));
        }
        let mut target = Connection::open(destination).map_err(backend)?;
        let result = (|| {
            let backup = Backup::new(&self.connection, &mut target).map_err(backend)?;
            backup
                .run_to_completion(128, Duration::from_millis(10), None)
                .map_err(backend)
        })();
        if result.is_err() {
            drop(target);
            let _ = std::fs::remove_file(destination);
        }
        result
    }
}

fn migrate(connection: &mut Connection) -> Result<(), RepositoryError> {
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(backend)?;
    transaction
        .execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY
             );",
        )
        .map_err(backend)?;
    let version: i64 = transaction
        .query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )
        .map_err(backend)?;
    if version > SCHEMA_VERSION {
        return Err(RepositoryError::Backend(format!(
            "database schema version {version} is newer than supported version {SCHEMA_VERSION}"
        )));
    }
    if version < 1 {
        transaction
            .execute_batch(
                "CREATE TABLE ledger_state (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    revision INTEGER NOT NULL CHECK (revision >= 0),
                    event_log_json TEXT NOT NULL,
                    locks_json TEXT NOT NULL
                 );
                 INSERT INTO schema_migrations(version) VALUES (1);",
            )
            .map_err(backend)?;
    }
    transaction.commit().map_err(backend)
}

fn backend(error: rusqlite::Error) -> RepositoryError {
    RepositoryError::Backend(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_period::{LockRegistry, PeriodId};

    #[test]
    fn state_and_locks_commit_at_one_revision() {
        let database = tempfile::NamedTempFile::new().unwrap();
        let mut repository = SqliteRepository::open(database.path()).unwrap();
        let log = EventLog::new();
        let mut locks = LockRegistry::new();
        assert_eq!(repository.initialize(&log, &locks).unwrap(), 0);

        locks.lock(PeriodId(7));
        assert_eq!(repository.commit(0, &log, &locks).unwrap(), 1);
        let loaded = repository.load().unwrap();
        assert_eq!(loaded.revision, 1);
        assert!(loaded.locks.is_locked(PeriodId(7)));
    }

    #[test]
    fn stale_writer_is_rejected() {
        let database = tempfile::NamedTempFile::new().unwrap();
        let mut first = SqliteRepository::open(database.path()).unwrap();
        let mut second = SqliteRepository::open(database.path()).unwrap();
        let log = EventLog::new();
        let locks = LockRegistry::new();
        first.initialize(&log, &locks).unwrap();
        let stale = second.load().unwrap();
        first.commit(0, &log, &locks).unwrap();

        assert_eq!(
            second.commit(stale.revision, &log, &locks),
            Err(RepositoryError::Conflict {
                expected: 0,
                actual: 1,
            })
        );
    }

    #[test]
    fn online_backup_is_loadable_and_never_overwrites() {
        let database = tempfile::NamedTempFile::new().unwrap();
        let mut repository = SqliteRepository::open(database.path()).unwrap();
        repository
            .initialize(&EventLog::new(), &LockRegistry::new())
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let destination = directory.path().join("backup.sqlite3");
        repository.backup(&destination).unwrap();
        assert_eq!(
            SqliteRepository::open(&destination)
                .unwrap()
                .load()
                .unwrap()
                .revision,
            0
        );
        assert!(matches!(
            repository.backup(&destination),
            Err(RepositoryError::BackupDestinationExists(_))
        ));
    }
}
