use serde::{Deserialize, Serialize};

use daftari_core::{AccountId, Date, Money};

/// One line of a [`TrialBalance`]: an account with its balance placed in
/// whichever column (debit or credit) its **raw** balance sign puts it in -
/// see [`crate::build_trial_balance`] for why that placement rule, not the
/// account's type or normal side, is what a trial balance actually shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialBalanceRow {
    /// The account this row is for.
    pub account: AccountId,
    /// The account's code, used to order rows.
    pub code: String,
    /// The account's name.
    pub name: String,
    /// The debit-column amount; zero if this account's balance placed it in
    /// the credit column instead.
    pub debit: Money,
    /// The credit-column amount; zero if this account's balance placed it in
    /// the debit column instead.
    pub credit: Money,
}

/// A trial balance as of a specific date: every account in the chart, with
/// its balance placed in the debit or credit column, and the two column
/// totals - which agree exactly for a well-formed ledger (see
/// `assert_trial_balance_nets_to_zero`-style tests).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrialBalance {
    /// The date this trial balance is as of.
    pub as_of: Date,
    /// Every row, ordered by ascending account code - deterministic and
    /// independent of the chart's own internal id ordering.
    pub rows: Vec<TrialBalanceRow>,
    /// Sum of every row's debit column.
    pub total_debit: Money,
    /// Sum of every row's credit column.
    pub total_credit: Money,
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::Currency;

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn row(code: &str, debit: i128, credit: i128) -> TrialBalanceRow {
        TrialBalanceRow {
            account: AccountId(1),
            code: code.to_string(),
            name: "Test".to_string(),
            debit: Money::new(debit, kes()),
            credit: Money::new(credit, kes()),
        }
    }

    #[test]
    fn a_trial_balance_can_be_constructed_with_ordered_rows() {
        let tb = TrialBalance {
            as_of: Date::new(2024, 6, 30).unwrap(),
            rows: vec![row("1000", 500, 0), row("2000", 0, 500)],
            total_debit: Money::new(500, kes()),
            total_credit: Money::new(500, kes()),
        };
        let codes: Vec<&str> = tb.rows.iter().map(|r| r.code.as_str()).collect();
        assert_eq!(codes, ["1000", "2000"]);
    }

    #[test]
    fn a_trial_balance_round_trips_through_serde() {
        let tb = TrialBalance {
            as_of: Date::new(2024, 6, 30).unwrap(),
            rows: vec![row("1000", 500, 0)],
            total_debit: Money::new(500, kes()),
            total_credit: Money::new(0, kes()),
        };
        let json = serde_json::to_string(&tb).unwrap();
        let back: TrialBalance = serde_json::from_str(&json).unwrap();
        assert_eq!(back, tb);
    }
}
