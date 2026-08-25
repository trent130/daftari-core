use daftari_period::LockRegistry;
use daftari_persistence::LedgerRepository;
use daftari_sqlite::SqliteRepository;
use daftari_store::EventLog;
use serde::Serialize;

use crate::error::CliError;

/// Arguments for importing the pre-SQLite v0.1 state files.
#[derive(Debug, clap::Parser, PartialEq, Eq)]
pub struct MigrateJsonArgs {
    /// Path to the legacy JSON event-log state.
    #[arg(long = "event-log")]
    pub event_log: String,
    /// Optional path to the legacy JSON period-lock registry.
    #[arg(long)]
    pub locks: Option<String>,
    /// Path for the new SQLite state; initialized state is never overwritten.
    #[arg(long)]
    pub state: String,
}

/// Summary of a completed legacy-state migration.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct MigrateJsonSummary {
    /// Number of events imported.
    pub events: usize,
    /// Initial SQLite repository revision.
    pub revision: u64,
}

/// Imports legacy JSON event-log and lock files into one atomic SQLite state.
pub fn migrate_json(args: &MigrateJsonArgs) -> Result<MigrateJsonSummary, CliError> {
    let log_json =
        std::fs::read_to_string(&args.event_log).map_err(|e| CliError::io(&args.event_log, e))?;
    let event_log = EventLog::load(&log_json)?;
    let locks = match &args.locks {
        Some(path) => {
            let json = std::fs::read_to_string(path).map_err(|e| CliError::io(path, e))?;
            serde_json::from_str(&json).map_err(|e| CliError::json(path, e))?
        }
        None => LockRegistry::new(),
    };
    let mut repository = SqliteRepository::open(&args.state)?;
    let revision = repository.initialize(&event_log, &locks)?;
    Ok(MigrateJsonSummary {
        events: event_log.len(),
        revision,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_period::PeriodId;
    use std::io::Write;

    fn temp_file(contents: &str) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(contents.as_bytes()).unwrap();
        file
    }

    #[test]
    fn legacy_log_and_locks_migrate_together() {
        let log_file = temp_file(&EventLog::new().save());
        let mut locks = LockRegistry::new();
        locks.lock(PeriodId(9));
        let locks_file = temp_file(&serde_json::to_string(&locks).unwrap());
        let state = tempfile::NamedTempFile::new().unwrap();
        let args = MigrateJsonArgs {
            event_log: log_file.path().to_string_lossy().into_owned(),
            locks: Some(locks_file.path().to_string_lossy().into_owned()),
            state: state.path().to_string_lossy().into_owned(),
        };

        assert_eq!(
            migrate_json(&args).unwrap(),
            MigrateJsonSummary {
                events: 0,
                revision: 0,
            }
        );
        let loaded = SqliteRepository::open(state.path())
            .unwrap()
            .load()
            .unwrap();
        assert!(loaded.locks.is_locked(PeriodId(9)));
    }
}
