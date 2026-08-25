use std::path::Path;

use daftari_persistence::LedgerRepository;
use daftari_sqlite::SqliteRepository;
use serde::Serialize;

use crate::error::CliError;

/// Arguments for the `backup` command.
#[derive(Debug, clap::Parser, PartialEq, Eq)]
pub struct BackupArgs {
    /// Path to the SQLite ledger state to back up.
    #[arg(long)]
    pub state: String,
    /// Path for the new backup database; an existing file is never replaced.
    #[arg(long)]
    pub output: String,
}

/// Summary returned after a successful online backup.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct BackupSummary {
    /// The newly created backup path.
    pub output: String,
}

/// Creates a transactionally consistent SQLite online backup.
pub fn backup(args: &BackupArgs) -> Result<BackupSummary, CliError> {
    let repository = SqliteRepository::open(&args.state)?;
    // Refuse to back up an uninitialized schema as if it were ledger state.
    repository.load()?;
    repository.backup(Path::new(&args.output))?;
    Ok(BackupSummary {
        output: args.output.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_period::LockRegistry;
    use daftari_store::EventLog;

    #[test]
    fn backup_creates_a_loadable_copy_and_refuses_overwrite() {
        let source = tempfile::NamedTempFile::new().unwrap();
        let mut repository = SqliteRepository::open(source.path()).unwrap();
        repository
            .initialize(&EventLog::new(), &LockRegistry::new())
            .unwrap();
        let directory = tempfile::tempdir().unwrap();
        let output = directory.path().join("backup.sqlite3");
        let args = BackupArgs {
            state: source.path().to_string_lossy().into_owned(),
            output: output.to_string_lossy().into_owned(),
        };

        backup(&args).unwrap();
        assert_eq!(
            SqliteRepository::open(&output)
                .unwrap()
                .load()
                .unwrap()
                .revision,
            0
        );
        assert!(matches!(backup(&args), Err(CliError::Repository(_))));
    }
}
