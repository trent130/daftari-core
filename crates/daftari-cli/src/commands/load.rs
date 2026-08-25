use serde::Serialize;

use daftari_core::{ChartOfAccounts, Direction, Timestamp};
use daftari_store::{IdGenerator, Ledger, VirtualClock};

use crate::cli::LoadArgs;
use crate::error::CliError;
use crate::state::initialize_state;

/// A summary of what `load` did, printed as the command's output.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct LoadSummary {
    /// Number of accounts in the loaded chart.
    pub accounts: usize,
    /// Number of journal entries posted.
    pub entries: usize,
    /// The log's head sequence number after loading, or `None` if the
    /// journal was empty.
    pub head_seq: Option<u64>,
}

/// Runs the `load` command: reads a chart and journal fixture, posts every
/// entry into a freshly seeded ledger, and persists the resulting event log
/// to `args.state`.
pub fn load(args: &LoadArgs, seed: u64) -> Result<LoadSummary, CliError> {
    let chart_json =
        std::fs::read_to_string(&args.chart).map_err(|e| CliError::io(&args.chart, e))?;
    let chart = ChartOfAccounts::from_json(&chart_json)?;
    let account_count = chart.len();

    let journal_json =
        std::fs::read_to_string(&args.journal).map_err(|e| CliError::io(&args.journal, e))?;
    let entries = daftari_core::entries_from_json(&journal_json)?;
    let entry_count =
        u64::try_from(entries.len()).map_err(|_| CliError::StateExhausted("entry id"))?;
    seed.checked_add(entry_count)
        .ok_or(CliError::StateExhausted("entry id"))?;

    let mut ledger = Ledger::new(
        chart,
        VirtualClock::new(Timestamp(0)),
        IdGenerator::new(seed),
    );
    for entry in &entries {
        let mut draft = ledger.draft(entry.value_date(), entry.narration().to_string());
        for posting in entry.postings() {
            draft = match posting.direction() {
                Direction::Debit => {
                    draft.debit_on(posting.account(), *posting.amount(), posting.value_date())
                }
                Direction::Credit => {
                    draft.credit_on(posting.account(), *posting.amount(), posting.value_date())
                }
            };
        }
        ledger.post(draft)?;
    }

    initialize_state(&args.state, ledger.log())?;

    Ok(LoadSummary {
        accounts: account_count,
        entries: entries.len(),
        head_seq: ledger.log().head_seq(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_file(contents: &str) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(contents.as_bytes()).unwrap();
        file
    }

    fn sample_chart_json() -> &'static str {
        r#"[
            {"id": 1, "code": "1010", "name": "Cash", "type": "asset"},
            {"id": 2, "code": "4000", "name": "Revenue", "type": "revenue"}
        ]"#
    }

    fn sample_journal_json() -> &'static str {
        r#"[
            {"id": 1, "value_date": "2024-06-15", "narration": "fee",
             "postings": [
                {"account": 1, "direction": "debit",
                 "amount": {"minor_units": 500, "currency": {"code": "KES", "exponent": 2}},
                 "value_date": "2024-06-15"},
                {"account": 2, "direction": "credit",
                 "amount": {"minor_units": 500, "currency": {"code": "KES", "exponent": 2}},
                 "value_date": "2024-06-15"}
             ]}
        ]"#
    }

    #[test]
    fn loading_a_valid_sample_succeeds_and_summarizes_correctly() {
        let chart_file = temp_file(sample_chart_json());
        let journal_file = temp_file(sample_journal_json());
        let state_file = tempfile::NamedTempFile::new().unwrap();

        let args = LoadArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            journal: journal_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
        };
        let summary = load(&args, 1).unwrap();
        assert_eq!(
            summary,
            LoadSummary {
                accounts: 2,
                entries: 1,
                head_seq: Some(0),
            }
        );
        // State was actually persisted and can rebuild the same log.
        let resumed = crate::state::resume_state(&args.chart, &args.state).unwrap();
        assert_eq!(resumed.ledger.log().len(), 1);
    }

    #[test]
    fn a_malformed_chart_file_errors_clearly() {
        let chart_file = temp_file("not valid json");
        let journal_file = temp_file(sample_journal_json());
        let state_file = tempfile::NamedTempFile::new().unwrap();
        let args = LoadArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            journal: journal_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
        };
        assert!(matches!(load(&args, 1), Err(CliError::Chart(_))));
    }

    #[test]
    fn a_malformed_journal_file_errors_clearly() {
        let chart_file = temp_file(sample_chart_json());
        let journal_file = temp_file("not valid json");
        let state_file = tempfile::NamedTempFile::new().unwrap();
        let args = LoadArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            journal: journal_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
        };
        assert!(matches!(load(&args, 1), Err(CliError::Journal(_))));
    }

    #[test]
    fn a_missing_chart_file_is_an_io_error() {
        let args = LoadArgs {
            chart: "/nonexistent/path/chart.json".to_string(),
            journal: "/nonexistent/path/journal.json".to_string(),
            state: "/tmp/whatever-state.json".to_string(),
        };
        assert!(matches!(load(&args, 1), Err(CliError::Io { .. })));
    }

    #[test]
    fn a_seed_without_room_for_the_journal_is_rejected() {
        let chart_file = temp_file(sample_chart_json());
        let journal_file = temp_file(sample_journal_json());
        let state_file = tempfile::NamedTempFile::new().unwrap();
        let args = LoadArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            journal: journal_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
        };
        assert!(matches!(
            load(&args, u64::MAX),
            Err(CliError::StateExhausted("entry id"))
        ));
    }
}
