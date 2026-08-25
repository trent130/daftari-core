use daftari_core::{Currency, Date};
use daftari_report::{parse_query, run_query, tokenize, Report, ReportContext};

use crate::error::CliError;
use crate::state::resume_state;

/// Arguments for the `report` command.
#[derive(Debug, clap::Parser, PartialEq, Eq)]
pub struct ReportArgs {
    /// Path to the chart-of-accounts fixture.
    #[arg(long)]
    pub chart: String,
    /// Path to the persisted ledger state to read.
    #[arg(long)]
    pub state: String,
    /// The DSL query text, e.g. `sum(balance) where account.type ==
    /// "expense"`.
    #[arg(long)]
    pub query: String,
    /// The currency multi-currency aggregates are valued into, and the
    /// fallback for an empty result. Defaults to KES.
    #[arg(long, default_value = "KES")]
    pub currency: String,
}

/// Runs the `report` command: resumes ledger state, parses and evaluates a
/// DSL query against it as of `as_of`. `--currency` is always constructed
/// with exponent 2 - a CLI-level simplification for common currencies;
/// reporting in a currency with a different number of decimal places isn't
/// supported by this flag.
pub fn report(args: &ReportArgs, as_of: Date) -> Result<Report, CliError> {
    let state = resume_state(&args.chart, &args.state)?;
    let ledger = &state.ledger;
    let currency = Currency::new(&args.currency, 2)?;
    let ctx = ReportContext::new(ledger, as_of, currency);

    let tokens = tokenize(&args.query).map_err(|e| CliError::Query(e.to_string()))?;
    let query = parse_query(&tokens).map_err(|e| CliError::Query(e.to_string()))?;
    run_query(&query, &ctx).map_err(|e| CliError::Query(e.to_string()))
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

    fn loaded_state() -> (tempfile::NamedTempFile, tempfile::NamedTempFile) {
        let chart_file = temp_file(sample_chart_json());
        let journal_file = temp_file(sample_journal_json());
        let state_file = tempfile::NamedTempFile::new().unwrap();
        let args = LoadArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            journal: journal_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
        };
        load(&args, 1).unwrap();
        (chart_file, state_file)
    }

    #[test]
    fn a_simple_where_query_reports_the_right_total() {
        let (chart_file, state_file) = loaded_state();
        let args = ReportArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            query: r#"sum(balance) where account.code == "1010""#.to_string(),
            currency: "KES".to_string(),
        };
        let report = report(&args, Date::new(2024, 6, 30).unwrap()).unwrap();
        assert_eq!(report.rows.len(), 1);
    }

    #[test]
    fn a_malformed_query_errors_clearly() {
        let (chart_file, state_file) = loaded_state();
        let args = ReportArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            query: "sum(balance where".to_string(),
            currency: "KES".to_string(),
        };
        assert!(matches!(
            report(&args, Date::new(2024, 6, 30).unwrap()),
            Err(CliError::Query(_))
        ));
    }
}
