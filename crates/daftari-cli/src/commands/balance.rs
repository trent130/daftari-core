use serde::Serialize;

use daftari_core::{Date, Money};

use crate::error::CliError;
use crate::state::resume_state;

/// Arguments for the `balance` command.
#[derive(Debug, clap::Parser, PartialEq, Eq)]
pub struct BalanceArgs {
    /// Path to the chart-of-accounts fixture.
    #[arg(long)]
    pub chart: String,
    /// Path to the persisted ledger state to read.
    #[arg(long)]
    pub state: String,
    /// The account code to report the balance of.
    #[arg(long)]
    pub account: String,
}

/// The result of running `balance`, printed as the command's output.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct BalanceSummary {
    /// The account code that was queried.
    pub account: String,
    /// The date the balance is as of.
    pub as_of: Date,
    /// The account's normal-signed balance.
    pub balance: Money,
}

/// Runs the `balance` command: resumes ledger state and reports one
/// account's normal-signed balance as of `as_of`.
pub fn balance(args: &BalanceArgs, as_of: Date) -> Result<BalanceSummary, CliError> {
    let state = resume_state(&args.chart, &args.state)?;
    let ledger = &state.ledger;
    let account = ledger
        .chart()
        .get_by_code(&args.account)
        .ok_or_else(|| CliError::UnknownAccountCode(args.account.clone()))?;
    let account_id = account.id();
    let normal = ledger.normal_balances_as_of(account_id, as_of)?;

    let money = match account.currency() {
        Some(currency) => Money::new(normal.get(&currency).copied().unwrap_or(0), currency),
        None => {
            let mut iter = normal.into_iter();
            match (iter.next(), iter.next()) {
                (None, _) => return Err(daftari_store::BalanceError::NoCurrency(account_id).into()),
                (Some((currency, minor)), None) => Money::new(minor, currency),
                (Some(_), Some(_)) => {
                    return Err(CliError::AmbiguousCurrency(args.account.clone()))
                }
            }
        }
    };

    Ok(BalanceSummary {
        account: args.account.clone(),
        as_of,
        balance: money,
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
                 "amount": {"minor_units": 500, "currency": {"code": "KES", "exponent": 2}},
                 "value_date": "2024-06-15"},
                {"account": 2, "direction": "credit",
                 "amount": {"minor_units": 500, "currency": {"code": "KES", "exponent": 2}},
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
    fn balance_reports_the_correct_amount_as_of_a_date() {
        let (chart_file, state_file) = loaded_state();
        let args = BalanceArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            account: "1010".to_string(),
        };
        let summary = balance(&args, Date::new(2024, 6, 30).unwrap()).unwrap();
        assert_eq!(summary.balance.minor_units(), 500);
        assert_eq!(summary.balance.currency().code(), "KES");
    }

    #[test]
    fn balance_before_any_posting_is_zero() {
        let (chart_file, state_file) = loaded_state();
        let args = BalanceArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            account: "1010".to_string(),
        };
        let summary = balance(&args, Date::new(2024, 6, 1).unwrap()).unwrap();
        assert_eq!(summary.balance.minor_units(), 0);
    }

    #[test]
    fn an_unknown_account_code_errors() {
        let (chart_file, state_file) = loaded_state();
        let args = BalanceArgs {
            chart: chart_file.path().to_str().unwrap().to_string(),
            state: state_file.path().to_str().unwrap().to_string(),
            account: "9999".to_string(),
        };
        assert!(balance(&args, Date::new(2024, 6, 30).unwrap()).is_err());
    }
}
