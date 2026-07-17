use daftari_core::{ChartOfAccounts, Timestamp};
use daftari_store::{Event, EventLog, IdGenerator, Ledger, VirtualClock};

use crate::error::CliError;

/// Reads a chart-of-accounts fixture and a persisted event log, resuming a
/// [`Ledger`] positioned exactly where the log left off: the id generator
/// seeded past the highest `EntryId` the log contains, and the clock seeded
/// past the log's own head timestamp. A command that only reads state
/// (`balance`, `report`, `reconcile`) and one that appends to it (`post`,
/// `close`) both start from this same resumed ledger.
pub fn resume_ledger(chart_path: &str, state_path: &str) -> Result<Ledger<VirtualClock>, CliError> {
    let chart_json =
        std::fs::read_to_string(chart_path).map_err(|e| CliError::io(chart_path, e))?;
    let chart = ChartOfAccounts::from_json(&chart_json)?;

    let state_json =
        std::fs::read_to_string(state_path).map_err(|e| CliError::io(state_path, e))?;
    let log = EventLog::load(&state_json)?;

    let next_id = log
        .iter()
        .map(|sequenced| {
            let Event::EntryPosted { entry, .. } = &sequenced.event;
            entry.id().0
        })
        .max()
        .map_or(1, |highest| highest + 1);
    let next_ts = log.head_timestamp().map_or(0, |t| t.0 + 1);

    Ok(Ledger::from_log(
        chart,
        VirtualClock::new(Timestamp(next_ts)),
        IdGenerator::new(next_id),
        log,
    ))
}

/// Persists `ledger`'s event log to `state_path`, overwriting whatever was
/// there before.
pub fn save_ledger(ledger: &Ledger<VirtualClock>, state_path: &str) -> Result<(), CliError> {
    std::fs::write(state_path, ledger.log().save()).map_err(|e| CliError::io(state_path, e))
}
