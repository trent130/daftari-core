use std::collections::BTreeMap;

use thiserror::Error;

use daftari_core::{Currency, Date, Money, MoneyError, RateTable, Rounding};
use daftari_store::{BalanceError, Clock};

use crate::trial_balance::{TrialBalance, TrialBalanceRow};
use crate::valuation::{valuation, ValuationError};

/// Error produced by [`build_trial_balance`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum TrialBalanceError {
    /// Deriving an account balance failed.
    #[error(transparent)]
    Balance(#[from] BalanceError),
    /// Valuing an account's balance into the reporting currency failed.
    #[error(transparent)]
    Valuation(#[from] ValuationError),
    /// Building or summing debit/credit columns overflowed.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

/// Builds a [`TrialBalance`] as of `as_of`, valuing every account's raw
/// balance into `reporting_currency` via `rate_table` (a same-currency
/// account needs no table entry - see [`valuation`]'s own docs on the
/// identity rate).
///
/// **Column placement, stated once:** a row's debit or credit column is
/// decided by the sign of the account's own **raw** balance (Σ debits − Σ
/// credits, unsigned by account type) *after* conversion to the reporting
/// currency - never by the account's type or normal side. This is what
/// makes a contra account land in the column opposite its sibling accounts
/// of the same type: an accumulated-depreciation account (type asset, but
/// credit-heavy in raw terms) shows up in the *credit* column, exactly as a
/// real trial balance presents it, without any special-casing for
/// "contra-ness" in this function - the sign already carries that
/// information.
///
/// ```
/// use daftari_core::{ChartOfAccounts, Currency, Date, Money, RateTable, Rounding, Timestamp};
/// use daftari_report::build_trial_balance;
/// use daftari_store::{FixedClock, IdGenerator, Ledger};
///
/// # let chart_json = r#"[
/// #   {"id": 1, "code": "1010", "name": "Cash", "type": "asset"},
/// #   {"id": 2, "code": "4000", "name": "Revenue", "type": "revenue"}
/// # ]"#;
/// let chart = ChartOfAccounts::from_json(chart_json).unwrap();
/// let mut ledger = Ledger::new(chart, FixedClock(Timestamp(0)), IdGenerator::new(1));
/// let till = ledger.chart().get_by_code("1010").unwrap().id();
/// let revenue = ledger.chart().get_by_code("4000").unwrap().id();
/// let kes = Currency::new("KES", 2).unwrap();
/// let draft = ledger
///     .draft(Date::new(2024, 6, 15).unwrap(), "fee")
///     .debit(till, Money::new(50_000, kes))
///     .credit(revenue, Money::new(50_000, kes));
/// ledger.post(draft).unwrap();
///
/// let tb = build_trial_balance(
///     &ledger,
///     Date::new(2024, 6, 30).unwrap(),
///     &RateTable::new(),
///     kes,
///     Rounding::HalfUp,
/// ).unwrap();
/// assert_eq!(tb.total_debit, tb.total_credit);
/// ```
pub fn build_trial_balance<C: Clock>(
    ledger: &daftari_store::Ledger<C>,
    as_of: Date,
    rate_table: &RateTable,
    reporting_currency: Currency,
    mode: Rounding,
) -> Result<TrialBalance, TrialBalanceError> {
    let mut rows = Vec::new();
    let mut total_debit = Money::zero(reporting_currency);
    let mut total_credit = Money::zero(reporting_currency);

    for id in ledger.chart().account_ids() {
        let account = ledger
            .chart()
            .get(id)
            .expect("id came from the chart itself");
        let raw: BTreeMap<Currency, i128> = ledger.raw_balances_as_of(id, as_of)?;
        let valued = valuation(&raw, reporting_currency, rate_table, mode)?;

        let (debit, credit) = if valued.minor_units() >= 0 {
            (valued, Money::zero(reporting_currency))
        } else {
            (
                Money::zero(reporting_currency),
                Money::zero(reporting_currency).sub(&valued)?,
            )
        };

        total_debit = total_debit.add(&debit)?;
        total_credit = total_credit.add(&credit)?;

        rows.push(TrialBalanceRow {
            account: id,
            code: account.code().to_string(),
            name: account.name().to_string(),
            debit,
            credit,
        });
    }

    rows.sort_by(|a, b| a.code.cmp(&b.code));

    Ok(TrialBalance {
        as_of,
        rows,
        total_debit,
        total_credit,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{ChartOfAccounts, Timestamp};
    use daftari_store::{FixedClock, IdGenerator, Ledger};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
    }

    #[test]
    fn debit_and_credit_columns_are_correct_for_ordinary_accounts() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, Money::new(50_000, kes()))
            .credit(revenue, Money::new(50_000, kes()));
        ledger.post(draft).unwrap();

        let tb = build_trial_balance(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();

        let till_row = tb.rows.iter().find(|r| r.code == "1010").unwrap();
        assert_eq!(till_row.debit, Money::new(50_000, kes()));
        assert!(till_row.credit.is_zero());

        let revenue_row = tb.rows.iter().find(|r| r.code == "4000").unwrap();
        assert_eq!(revenue_row.credit, Money::new(50_000, kes()));
        assert!(revenue_row.debit.is_zero());
    }

    #[test]
    fn a_contra_account_is_placed_by_its_raw_sign_not_its_type() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let depreciation = ledger.chart().get_by_code("1510").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        let wear = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "depreciation")
            .debit(equity, Money::new(3_000, kes()))
            .credit(depreciation, Money::new(3_000, kes()));
        ledger.post(wear).unwrap();

        let tb = build_trial_balance(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();

        // 1510 is type asset but its raw balance is credit-heavy, so it must
        // land in the credit column, not debit.
        let row = tb.rows.iter().find(|r| r.code == "1510").unwrap();
        assert_eq!(row.credit, Money::new(3_000, kes()));
        assert!(row.debit.is_zero());
    }

    #[test]
    fn rows_are_ordered_by_account_code() {
        let ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let tb = build_trial_balance(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();
        let codes: Vec<&str> = tb.rows.iter().map(|r| r.code.as_str()).collect();
        let mut sorted = codes.clone();
        sorted.sort();
        assert_eq!(codes, sorted);
    }

    #[test]
    fn a_trial_balance_nets_to_zero_with_a_two_leg_entry() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, Money::new(1_234, kes()))
            .credit(revenue, Money::new(1_234, kes()));
        ledger.post(draft).unwrap();

        let tb = build_trial_balance(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();
        assert_eq!(tb.total_debit, tb.total_credit);
    }

    #[test]
    fn a_trial_balance_nets_to_zero_with_a_three_leg_entry() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        // Three legs: one debit split across two credits.
        let draft = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "three-leg entry")
            .debit(till, Money::new(3_000, kes()))
            .credit(revenue, Money::new(1_500, kes()))
            .credit(payable, Money::new(1_500, kes()));
        ledger.post(draft).unwrap();

        let tb = build_trial_balance(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();
        assert_eq!(tb.total_debit, tb.total_credit);
        assert_eq!(tb.total_debit, Money::new(3_000, kes()));
    }

    #[test]
    fn multi_currency_accounts_are_valued_into_one_reporting_currency() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let usd = Currency::new("USD", 2).unwrap();

        let kes_fee = ledger
            .draft(Date::new(2024, 6, 10).unwrap(), "kes fee")
            .debit(till, Money::new(10_000, kes()))
            .credit(revenue, Money::new(10_000, kes()));
        ledger.post(kes_fee).unwrap();
        let usd_fee = ledger
            .draft(Date::new(2024, 6, 12).unwrap(), "usd fee")
            .debit(usd_account, Money::new(10_000, usd))
            .credit(revenue, Money::new(10_000, usd));
        ledger.post(usd_fee).unwrap();

        let mut rate_table = RateTable::new();
        // 1 USD = 130 KES.
        rate_table.insert(usd, kes(), daftari_core::Rate::new(130, 1).unwrap());

        let tb = build_trial_balance(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            &rate_table,
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();

        // The USD account (100.00 USD) values to 13,000.00 KES.
        let usd_row = tb.rows.iter().find(|r| r.code == "1020").unwrap();
        assert_eq!(usd_row.debit, Money::new(1_300_000, kes()));
        // Revenue's raw balance spans both currencies (100.00 KES credit +
        // 100.00 USD credit); valued together that's 100.00 + 13,000.00 =
        // 13,100.00 KES on the credit side.
        let revenue_row = tb.rows.iter().find(|r| r.code == "4000").unwrap();
        assert_eq!(revenue_row.credit, Money::new(1_310_000, kes()));
        // The whole trial balance still nets to zero once everything is in
        // one currency.
        assert_eq!(tb.total_debit, tb.total_credit);
    }
}
