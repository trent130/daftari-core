use daftari_core::Date;
use daftari_recon::{
    build_candidates, reconcile as run_reconcile, MatchConfig, ReconResult, Statement,
};

use crate::error::CliError;
use crate::state::resume_ledger;

/// Arguments for the `reconcile` command.
#[derive(Debug, clap::Parser, PartialEq, Eq)]
pub struct ReconcileArgs {
    /// Path to the chart-of-accounts fixture.
    #[arg(long)]
    pub chart: String,
    /// Path to the persisted ledger state to read.
    #[arg(long)]
    pub state: String,
    /// The account code to reconcile.
    #[arg(long)]
    pub account: String,
    /// Path to a statement fixture (see `daftari_recon::Statement::from_json`).
    #[arg(long)]
    pub statement: String,
    /// Maximum minor-unit difference accepted by a tolerance match.
    #[arg(long, default_value_t = 0)]
    pub tolerance: i128,
    /// Maximum days (either direction) between a statement line's date and
    /// a candidate posting's value date.
    #[arg(long = "window-days", default_value_t = 0)]
    pub window_days: i64,
    /// Maximum number of postings a many-to-one group may combine.
    #[arg(long = "max-group-size", default_value_t = 3)]
    pub max_group_size: usize,
}

/// Runs the `reconcile` command: matches a statement's lines against the
/// named account's postings.
pub fn reconcile(args: &ReconcileArgs) -> Result<ReconResult, CliError> {
    let ledger = resume_ledger(&args.chart, &args.state)?;
    let account = ledger
        .chart()
        .get_by_code(&args.account)
        .ok_or_else(|| CliError::UnknownAccountCode(args.account.clone()))?;
    let account_id = account.id();
    let normal_side = account.normal_side();

    let statement_json =
        std::fs::read_to_string(&args.statement).map_err(|e| CliError::io(&args.statement, e))?;
    let statement =
        Statement::from_json(&statement_json).map_err(|e| CliError::Query(e.to_string()))?;

    let (from, to) = statement_window(&statement);
    let candidates = build_candidates(&ledger, account_id, from, to, normal_side);

    let config = MatchConfig {
        tolerance: args.tolerance,
        window_days: args.window_days,
        max_group_size: args.max_group_size,
    };
    Ok(run_reconcile(statement.lines(), &candidates, &config))
}

/// Returns the earliest and latest line dates in `statement`, widened by
/// nothing extra - the caller's `--window-days` is applied per-line during
/// matching, not to this candidate-gathering window, so this only needs to
/// cover the statement's own date span.
fn statement_window(statement: &Statement) -> (Date, Date) {
    let mut from = None;
    let mut to = None;
    for line in statement.lines() {
        from = Some(from.map_or(line.date(), |f: Date| f.min(line.date())));
        to = Some(to.map_or(line.date(), |t: Date| t.max(line.date())));
    }
    let from = from.unwrap_or(Date::new(1, 1, 1).unwrap());
    let to = to.unwrap_or(Date::new(1, 1, 1).unwrap());
    (from, to)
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
            {"id": 2, "code": "4000", "name": "Revenue", "type": "revenue"}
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

    fn sample_statement_json() -> &'static str {
        r#"{
            "account": 1,
            "currency": {"code": "KES", "exponent": 2},
            "lines": [
                {"id": "TXN-1", "date": "2024-06-15", "amount": 50000,
                 "reference": "fee", "raw": "raw line"}
            ]
        }"#
    }

    #[test]
    fn reconciling_a_matching_statement_produces_one_match() {
        let chart_file = temp_file(sample_chart_json());
        let journal_file = temp_file(sample_journal_json());
        let state_file = tempfile::NamedTempFile::new().unwrap();
        load(
            &LoadArgs {
                chart: chart_file.path().to_str().unwrap().to_string(),
                journal: journal_file.path().to_str().unwrap().to_string(),
                state: state_file.path().to_str().unwrap().to_string(),
            },
            1,
        )
        .unwrap();
        let statement_file = temp_file(sample_statement_json());

        let args = ReconcileArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            account: "1010".to_string(),
            statement: statement_file.path().to_str().unwrap().to_string(),
            tolerance: 0,
            window_days: 0,
            max_group_size: 3,
        };
        let result = reconcile(&args).unwrap();
        assert_eq!(result.matched.len(), 1);
        assert!(result.unmatched_statement.is_empty());
        assert!(result.unmatched_ledger.is_empty());
    }

    #[test]
    fn an_unknown_account_code_errors() {
        let chart_file = temp_file(sample_chart_json());
        let journal_file = temp_file(sample_journal_json());
        let state_file = tempfile::NamedTempFile::new().unwrap();
        load(
            &LoadArgs {
                chart: chart_file.path().to_str().unwrap().to_string(),
                journal: journal_file.path().to_str().unwrap().to_string(),
                state: state_file.path().to_str().unwrap().to_string(),
            },
            1,
        )
        .unwrap();
        let statement_file = temp_file(sample_statement_json());
        let args = ReconcileArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            account: "9999".to_string(),
            statement: statement_file.path().to_str().unwrap().to_string(),
            tolerance: 0,
            window_days: 0,
            max_group_size: 3,
        };
        assert!(matches!(
            reconcile(&args),
            Err(CliError::UnknownAccountCode(_))
        ));
    }
}
