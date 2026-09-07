//! Persistence boundary for Daftari ledger state.
//!
//! The accounting engine remains independent of storage: applications depend
//! on [`LedgerRepository`], while adapters such as `daftari-sqlite` implement
//! the durable representation and concurrency policy.

use std::path::Path;

use daftari_period::LockRegistry;
use daftari_store::EventLog;
use thiserror::Error;

/// Ledger and period-lock state loaded at one repository revision.
#[derive(Debug)]
pub struct PersistedState {
    /// Optimistic-concurrency revision read with this state.
    pub revision: u64,
    /// The deterministic accounting event log.
    pub event_log: EventLog,
    /// Period locks committed atomically with the event log.
    pub locks: LockRegistry,
}

/// Storage-independent repository failures.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RepositoryError {
    /// The repository schema exists but no ledger has been initialized.
    #[error("ledger state is not initialized")]
    NotInitialized,
    /// Initialization was requested for a repository that already has state.
    #[error("ledger state is already initialized")]
    AlreadyInitialized,
    /// Another writer committed after the caller read its revision.
    #[error("concurrent state update: expected revision {expected}, found {actual}")]
    Conflict {
        /// Revision supplied by the caller.
        expected: u64,
        /// Current durable revision.
        actual: u64,
    },
    /// The repository revision cannot be incremented safely.
    #[error("repository revision overflow")]
    RevisionOverflow,
    /// A backup target already exists and will not be overwritten.
    #[error("backup destination already exists: {0}")]
    BackupDestinationExists(String),
    /// The backend rejected an operation or contained corrupt state.
    #[error("persistence backend error: {0}")]
    Backend(String),
}

/// Durable storage contract used by CLI and future service adapters.
pub trait LedgerRepository {
    /// Loads the event log, locks, and their shared revision.
    fn load(&self) -> Result<PersistedState, RepositoryError>;

    /// Creates the first durable state. Existing state is never overwritten.
    fn initialize(
        &mut self,
        event_log: &EventLog,
        locks: &LockRegistry,
    ) -> Result<u64, RepositoryError>;

    /// Atomically commits the event log and locks if `expected_revision` is
    /// still current, returning the new revision.
    fn commit(
        &mut self,
        expected_revision: u64,
        event_log: &EventLog,
        locks: &LockRegistry,
    ) -> Result<u64, RepositoryError>;

    /// Writes a consistent online backup without overwriting an existing file.
    fn backup(&self, destination: &Path) -> Result<(), RepositoryError>;
}

#[cfg(test)]
mod tests {
    use super::RepositoryError;

    #[test]
    fn repository_errors_keep_their_public_messages_stable() {
        assert_eq!(
            RepositoryError::NotInitialized.to_string(),
            "ledger state is not initialized"
        );
        assert_eq!(
            RepositoryError::AlreadyInitialized.to_string(),
            "ledger state is already initialized"
        );
        assert_eq!(
            RepositoryError::Conflict {
                expected: 3,
                actual: 4,
            }
            .to_string(),
            "concurrent state update: expected revision 3, found 4"
        );
        assert_eq!(
            RepositoryError::RevisionOverflow.to_string(),
            "repository revision overflow"
        );
        assert_eq!(
            RepositoryError::BackupDestinationExists("backup.sqlite3".to_owned()).to_string(),
            "backup destination already exists: backup.sqlite3"
        );
        assert_eq!(
            RepositoryError::Backend("disk I/O".to_owned()).to_string(),
            "persistence backend error: disk I/O"
        );
    }
}
