use daftari_core::{ChartOfAccounts, Timestamp};
use daftari_period::LockRegistry;
use daftari_persistence::LedgerRepository;
use daftari_sqlite::SqliteRepository;
use daftari_store::{Event, EventLog, IdGenerator, Ledger, VirtualClock};

use crate::error::CliError;

/// A command's in-memory view of one atomically versioned durable state.
pub struct ResumedState {
    repository: SqliteRepository,
    /// Ledger rebuilt from the persisted event log.
    pub ledger: Ledger<VirtualClock>,
    /// Period locks loaded at the same revision as `ledger`.
    pub locks: LockRegistry,
    revision: u64,
}

impl ResumedState {
    /// Atomically commits the current event log and period locks, rejecting a
    /// stale writer rather than losing another process's update.
    pub fn commit(&mut self) -> Result<(), CliError> {
        self.revision = self
            .repository
            .commit(self.revision, self.ledger.log(), &self.locks)?;
        Ok(())
    }
}

/// Reads a chart fixture and persisted SQLite state, resuming a [`Ledger`]
/// exactly where the log left off: the id generator is seeded past the
/// highest `EntryId` and the clock past the log's head timestamp. Ledger and
/// period locks are loaded from one repository revision.
pub fn resume_state(chart_path: &str, state_path: &str) -> Result<ResumedState, CliError> {
    let chart_json =
        std::fs::read_to_string(chart_path).map_err(|e| CliError::io(chart_path, e))?;
    let chart = ChartOfAccounts::from_json(&chart_json)?;

    let repository = SqliteRepository::open(state_path)?;
    let persisted = repository.load()?;
    let log = persisted.event_log;

    let highest_id = log
        .iter()
        .map(|sequenced| {
            let Event::EntryPosted { entry, .. } = &sequenced.event;
            entry.id().0
        })
        .max();
    let next_id = match highest_id {
        Some(highest) => highest
            .checked_add(1)
            .ok_or(CliError::StateExhausted("entry id"))?,
        None => 1,
    };
    let next_ts = match log.head_timestamp() {
        Some(timestamp) => timestamp
            .0
            .checked_add(1)
            .ok_or(CliError::StateExhausted("logical timestamp"))?,
        None => 0,
    };

    Ok(ResumedState {
        repository,
        ledger: Ledger::from_log(
            chart,
            VirtualClock::new(Timestamp(next_ts)),
            IdGenerator::new(next_id),
            log,
        ),
        locks: persisted.locks,
        revision: persisted.revision,
    })
}

/// Creates the first state row in a migrated SQLite repository. Existing
/// ledger state is never overwritten.
pub fn initialize_state(state_path: &str, event_log: &EventLog) -> Result<(), CliError> {
    let mut repository = SqliteRepository::open(state_path)?;
    repository.initialize(event_log, &LockRegistry::new())?;
    Ok(())
}
