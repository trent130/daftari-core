use serde::Serialize;

use daftari_period::{close_period, FiscalCalendar, LockRegistry, PeriodId};

use crate::error::CliError;
use crate::state::{resume_ledger, save_ledger};

/// Arguments for the `close` command.
#[derive(Debug, clap::Parser, PartialEq, Eq)]
pub struct CloseArgs {
    /// Path to the chart-of-accounts fixture.
    #[arg(long)]
    pub chart: String,
    /// Path to the persisted ledger state to resume and update.
    #[arg(long)]
    pub state: String,
    /// Path to a fiscal calendar fixture.
    #[arg(long)]
    pub calendar: String,
    /// Path to the persisted lock registry - created if it doesn't exist
    /// yet (every period starts unlocked).
    #[arg(long)]
    pub locks: String,
    /// The id of the period to close.
    #[arg(long)]
    pub period: u64,
    /// The account code net revenue and expense roll into.
    #[arg(long)]
    pub retained_earnings: String,
}

/// The result of running `close`, printed as the command's output.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct CloseSummary {
    /// The closing entry's id, or `None` if the period was already closed
    /// (a no-op - see `daftari_period::close_period`).
    pub entry_id: Option<u64>,
    /// Whether the period was already locked before this call.
    pub already_closed: bool,
}

/// Runs the `close` command: computes and posts the closing entry for one
/// fiscal period, then locks it, persisting both the updated ledger state
/// and the updated lock registry.
pub fn close(args: &CloseArgs) -> Result<CloseSummary, CliError> {
    let mut ledger = resume_ledger(&args.chart, &args.state)?;

    let calendar_json =
        std::fs::read_to_string(&args.calendar).map_err(|e| CliError::io(&args.calendar, e))?;
    let mut calendar =
        FiscalCalendar::from_json(&calendar_json).map_err(|e| CliError::Query(e.to_string()))?;

    let retained_earnings = ledger
        .chart()
        .get_by_code(&args.retained_earnings)
        .ok_or_else(|| CliError::UnknownAccountCode(args.retained_earnings.clone()))?
        .id();
    calendar.set_retained_earnings(retained_earnings);

    let period = calendar
        .periods()
        .find(|p| p.id() == PeriodId(args.period))
        .ok_or_else(|| CliError::Query(format!("no period with id {}", args.period)))?
        .clone();

    let mut locks = load_locks(&args.locks)?;
    let already_closed = locks.is_locked(period.id());

    let result = close_period(&period, &calendar, &mut locks, &mut ledger)
        .map_err(|e| CliError::Query(e.to_string()))?;

    save_ledger(&ledger, &args.state)?;
    save_locks(&locks, &args.locks)?;

    Ok(CloseSummary {
        entry_id: result.map(|id| id.0),
        already_closed,
    })
}

fn load_locks(path: &str) -> Result<LockRegistry, CliError> {
    match std::fs::read_to_string(path) {
        Ok(json) => serde_json::from_str(&json).map_err(|e| CliError::json(path, e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(LockRegistry::new()),
        Err(e) => Err(CliError::io(path, e)),
    }
}

fn save_locks(locks: &LockRegistry, path: &str) -> Result<(), CliError> {
    let json = serde_json::to_string_pretty(locks).expect("LockRegistry always serializes");
    std::fs::write(path, json).map_err(|e| CliError::io(path, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::LoadArgs;
    use crate::commands::load::load;
    use std::io::Write;

    fn temp_file(contents: &str) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(contents.as_bytes()).unwrap();
        file
    }

    fn sample_chart_json() -> &'static str {
        r#"[
            {"id": 1, "code": "1010", "name": "Cash", "type": "asset",
             "currency": {"code": "KES", "exponent": 2}},
            {"id": 2, "code": "4000", "name": "Revenue", "type": "revenue"},
            {"id": 3, "code": "3000", "name": "Equity", "type": "equity"}
        ]"#
    }

    fn sample_journal_json() -> &'static str {
        r#"[
            {"id": 1, "value_date": "2024-06-15", "narration": "fee",
             "postings": [
                {"account": 1, "direction": "debit",
                 "amount": {"minor_units": 50000, "currency": {"code": "KES", "exponent": 2}},
                 "value_date": "2024-06-15"},
                {"account": 2, "direction": "credit",
                 "amount": {"minor_units": 50000, "currency": {"code": "KES", "exponent": 2}},
                 "value_date": "2024-06-15"}
             ]}
        ]"#
    }

    fn sample_calendar_json() -> &'static str {
        r#"[
            {"id": 1, "start": "2024-06-01", "end": "2024-06-30", "label": "June 2024"}
        ]"#
    }

    fn loaded_state() -> (
        tempfile::NamedTempFile,
        tempfile::NamedTempFile,
        tempfile::NamedTempFile,
    ) {
        let chart_file = temp_file(sample_chart_json());
        let journal_file = temp_file(sample_journal_json());
        let state_file = tempfile::NamedTempFile::new().unwrap();
        let args = LoadArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            journal: journal_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
        };
        load(&args, 1).unwrap();
        let calendar_file = temp_file(sample_calendar_json());
        (chart_file, state_file, calendar_file)
    }

    #[test]
    fn closing_a_period_posts_and_locks_it() {
        let (chart_file, state_file, calendar_file) = loaded_state();
        let locks_file = tempfile::NamedTempFile::new().unwrap();
        std::fs::remove_file(locks_file.path()).unwrap();
        let args = CloseArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            calendar: calendar_file.path().to_str().unwrap().to_string(),
            locks: locks_file.path().to_str().unwrap().to_string(),
            period: 1,
            retained_earnings: "3000".to_string(),
        };
        let summary = close(&args).unwrap();
        assert!(summary.entry_id.is_some());
        assert!(!summary.already_closed);
    }

    #[test]
    fn closing_twice_is_idempotent() {
        let (chart_file, state_file, calendar_file) = loaded_state();
        let locks_file = tempfile::NamedTempFile::new().unwrap();
        std::fs::remove_file(locks_file.path()).unwrap();
        let args = CloseArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            calendar: calendar_file.path().to_str().unwrap().to_string(),
            locks: locks_file.path().to_str().unwrap().to_string(),
            period: 1,
            retained_earnings: "3000".to_string(),
        };
        close(&args).unwrap();
        let second = close(&args).unwrap();
        assert!(second.entry_id.is_none());
        assert!(second.already_closed);
    }
}
