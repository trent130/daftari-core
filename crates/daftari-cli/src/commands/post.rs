use serde::{Deserialize, Serialize};

use daftari_core::{AccountId, Date, Direction, Money};
use daftari_period::{check_lock, FiscalCalendar};
use daftari_store::IdempotencyKey;

use crate::error::CliError;
use crate::state::resume_state;

/// Arguments for the `post` command.
#[derive(Debug, clap::Parser, PartialEq, Eq)]
pub struct PostArgs {
    /// Path to the chart-of-accounts fixture (must match the one `load`
    /// used).
    #[arg(long)]
    pub chart: String,
    /// Path to the persisted ledger state to resume and update.
    #[arg(long)]
    pub state: String,
    /// Path to the fiscal calendar used to enforce persisted period locks.
    #[arg(long)]
    pub calendar: String,
    /// Path to a JSON file describing the entry to post (a value date, a
    /// narration, and a list of postings - see [`PostedEntry`]).
    #[arg(long)]
    pub entry: String,
    /// An optional idempotency key; posting the same key twice dedups to
    /// the original entry rather than posting a second time.
    #[arg(long)]
    pub key: Option<String>,
}

/// The wire shape a `post --entry <file>` JSON file must have: everything
/// [`daftari_store::Draft`] needs, but with no id - `post` always assigns
/// the id itself, continuing the ledger's existing sequence.
#[derive(Debug, Deserialize)]
pub struct PostedEntry {
    value_date: Date,
    narration: String,
    postings: Vec<PostedPosting>,
}

#[derive(Debug, Deserialize)]
struct PostedPosting {
    account: AccountId,
    direction: Direction,
    amount: Money,
    value_date: Option<Date>,
}

/// The result of running `post`, printed as the command's output.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct PostSummary {
    /// The id the entry was assigned (or resolved to, if an idempotency key
    /// deduplicated to a prior post).
    pub entry_id: u64,
    /// Whether this call actually posted a new entry, or deduplicated to
    /// one already on the log.
    pub deduplicated: bool,
}

/// Runs the `post` command: resumes ledger state, posts one entry described
/// by a JSON file, and persists the updated state.
pub fn post(args: &PostArgs) -> Result<PostSummary, CliError> {
    let mut state = resume_state(&args.chart, &args.state)?;
    let calendar_json =
        std::fs::read_to_string(&args.calendar).map_err(|e| CliError::io(&args.calendar, e))?;
    let calendar =
        FiscalCalendar::from_json(&calendar_json).map_err(|e| CliError::Query(e.to_string()))?;

    let entry_json =
        std::fs::read_to_string(&args.entry).map_err(|e| CliError::io(&args.entry, e))?;
    let posted: PostedEntry =
        serde_json::from_str(&entry_json).map_err(|e| CliError::json(&args.entry, e))?;

    let mut draft = state.ledger.draft(posted.value_date, posted.narration);
    for posting in posted.postings {
        draft = match (posting.direction, posting.value_date) {
            (Direction::Debit, Some(date)) => draft.debit_on(posting.account, posting.amount, date),
            (Direction::Debit, None) => draft.debit(posting.account, posting.amount),
            (Direction::Credit, Some(date)) => {
                draft.credit_on(posting.account, posting.amount, date)
            }
            (Direction::Credit, None) => draft.credit(posting.account, posting.amount),
        };
    }

    let (entry_id, deduplicated) = match &args.key {
        Some(key) => {
            let key = IdempotencyKey::new(key.clone())?;
            let already = state.ledger.resolve_key(&key).is_some();
            if !already {
                check_lock(&calendar, &state.locks, &draft)?;
            }
            let id = state.ledger.post_with_key(draft, key)?;
            (id, already)
        }
        None => {
            check_lock(&calendar, &state.locks, &draft)?;
            (state.ledger.post(draft)?, false)
        }
    };

    state.commit()?;

    Ok(PostSummary {
        entry_id: entry_id.0,
        deduplicated,
    })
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
            {"id": 1, "code": "1010", "name": "Cash", "type": "asset"},
            {"id": 2, "code": "4000", "name": "Revenue", "type": "revenue"}
        ]"#
    }

    fn empty_journal_json() -> &'static str {
        "[]"
    }

    fn sample_entry_json() -> &'static str {
        r#"{
            "value_date": "2024-06-20",
            "narration": "posted fee",
            "postings": [
                {"account": 1, "direction": "debit",
                 "amount": {"minor_units": 700, "currency": {"code": "KES", "exponent": 2}}},
                {"account": 2, "direction": "credit",
                 "amount": {"minor_units": 700, "currency": {"code": "KES", "exponent": 2}}}
            ]
        }"#
    }

    fn sample_calendar_json() -> &'static str {
        r#"[
            {"id": 1, "start": "2024-06-01", "end": "2024-06-30", "label": "June 2024"}
        ]"#
    }

    fn fresh_state() -> (
        tempfile::NamedTempFile,
        tempfile::NamedTempFile,
        tempfile::NamedTempFile,
    ) {
        let chart_file = temp_file(sample_chart_json());
        let journal_file = temp_file(empty_journal_json());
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
    fn posting_a_valid_entry_succeeds() {
        let (chart_file, state_file, calendar_file) = fresh_state();
        let entry_file = temp_file(sample_entry_json());
        let args = PostArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            calendar: calendar_file.path().to_str().unwrap().to_string(),
            entry: entry_file.path().to_str().unwrap().to_string(),
            key: None,
        };
        let summary = post(&args).unwrap();
        assert_eq!(summary.entry_id, 1);
        assert!(!summary.deduplicated);
    }

    #[test]
    fn posting_with_a_duplicate_key_dedups() {
        let (chart_file, state_file, calendar_file) = fresh_state();
        let entry_file = temp_file(sample_entry_json());
        let args = PostArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            calendar: calendar_file.path().to_str().unwrap().to_string(),
            entry: entry_file.path().to_str().unwrap().to_string(),
            key: Some("req-1".to_string()),
        };
        let first = post(&args).unwrap();
        assert!(!first.deduplicated);
        let second = post(&args).unwrap();
        assert!(second.deduplicated);
        assert_eq!(first.entry_id, second.entry_id);
    }

    #[test]
    fn posting_to_a_persisted_locked_period_is_rejected() {
        let (chart_file, state_file, calendar_file) = fresh_state();
        let mut state = crate::state::resume_state(
            chart_file.path().to_str().unwrap(),
            state_file.path().to_str().unwrap(),
        )
        .unwrap();
        state.locks.lock(daftari_period::PeriodId(1));
        state.commit().unwrap();

        let entry_file = temp_file(sample_entry_json());
        let args = PostArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            calendar: calendar_file.path().to_str().unwrap().to_string(),
            entry: entry_file.path().to_str().unwrap().to_string(),
            key: None,
        };
        assert!(matches!(post(&args), Err(CliError::Guard(_))));
    }
}
