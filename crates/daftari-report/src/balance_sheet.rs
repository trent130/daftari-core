use serde::{Deserialize, Serialize};
use thiserror::Error;

use daftari_core::{AccountId, AccountType, Date, Money, MoneyError, RateTable, Rounding};
use daftari_store::{BalanceError, Clock, Ledger};

use crate::valuation::{valuation, ValuationError};

/// One line of a [`BalanceSheetSection`]: a root account's subtree, rolled
/// up and valued into the reporting currency. `account` is `None` only for
/// the synthetic net-income line [`build_balance_sheet_with_net_income`]
/// adds to equity - every other line corresponds to a real chart account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceSheetLine {
    /// The root account this line rolls up, or `None` for a synthetic line.
    pub account: Option<AccountId>,
    /// The root account's code, or a synthetic label.
    pub code: String,
    /// The root account's name, or a synthetic label.
    pub name: String,
    /// The subtree's normal-signed, valued total.
    pub amount: Money,
}

/// One section of a [`BalanceSheet`]: every root account of one type, each
/// rolled up over its subtree, plus the section total.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceSheetSection {
    /// A human-readable label for the section ("Assets", "Liabilities", or
    /// "Equity").
    pub label: String,
    /// Every line, ordered by ascending account code.
    pub lines: Vec<BalanceSheetLine>,
    /// Sum of every line's amount.
    pub total: Money,
}

/// A balance sheet as of a specific date: assets, liabilities, and equity,
/// each a [`BalanceSheetSection`] of subtree rollups.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceSheet {
    /// The date this balance sheet is as of.
    pub as_of: Date,
    /// The assets section.
    pub assets: BalanceSheetSection,
    /// The liabilities section.
    pub liabilities: BalanceSheetSection,
    /// The equity section.
    pub equity: BalanceSheetSection,
}

/// Error produced by [`build_balance_sheet`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BalanceSheetError {
    /// Deriving a subtree balance failed.
    #[error(transparent)]
    Balance(#[from] BalanceError),
    /// Valuing a subtree rollup into the reporting currency failed.
    #[error(transparent)]
    Valuation(#[from] ValuationError),
    /// Summing section lines exceeded the representable minor-unit range.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

/// Builds a [`BalanceSheet`] as of `as_of`: for each of assets, liabilities,
/// and equity, every **root** account of that type (no parent) is rolled up
/// over its whole subtree via `Ledger::subtree_balances_as_of` - which
/// already nets contra children into their parent's total, so a
/// contra-asset (like accumulated depreciation under an equipment root)
/// reduces that root's line automatically, with no special-casing here.
/// Each rollup is valued into `reporting_currency` via `rate_table`.
pub fn build_balance_sheet<C: Clock>(
    ledger: &Ledger<C>,
    as_of: Date,
    rate_table: &RateTable,
    reporting_currency: daftari_core::Currency,
    mode: Rounding,
) -> Result<BalanceSheet, BalanceSheetError> {
    Ok(BalanceSheet {
        as_of,
        assets: build_section(
            ledger,
            as_of,
            AccountType::Asset,
            "Assets",
            rate_table,
            reporting_currency,
            mode,
        )?,
        liabilities: build_section(
            ledger,
            as_of,
            AccountType::Liability,
            "Liabilities",
            rate_table,
            reporting_currency,
            mode,
        )?,
        equity: build_section(
            ledger,
            as_of,
            AccountType::Equity,
            "Equity",
            rate_table,
            reporting_currency,
            mode,
        )?,
    })
}

fn build_section<C: Clock>(
    ledger: &Ledger<C>,
    as_of: Date,
    account_type: AccountType,
    label: &str,
    rate_table: &RateTable,
    reporting_currency: daftari_core::Currency,
    mode: Rounding,
) -> Result<BalanceSheetSection, BalanceSheetError> {
    let mut lines = Vec::new();
    let mut total = Money::zero(reporting_currency);
    for id in ledger.chart().account_ids() {
        let account = ledger
            .chart()
            .get(id)
            .expect("id came from the chart itself");
        if account.account_type() != account_type || account.parent().is_some() {
            continue;
        }
        let rollup = ledger.subtree_balances_as_of(id, as_of)?;
        let valued = valuation(&rollup, reporting_currency, rate_table, mode)?;
        total = total.add(&valued)?;
        lines.push(BalanceSheetLine {
            account: Some(id),
            code: account.code().to_string(),
            name: account.name().to_string(),
            amount: valued,
        });
    }
    lines.sort_by(|a, b| a.code.cmp(&b.code));
    Ok(BalanceSheetSection {
        label: label.to_string(),
        lines,
        total,
    })
}

/// Builds a balance sheet the same way [`build_balance_sheet`] does, then
/// folds in a **synthetic** equity line for net income earned over
/// `period_start..=as_of` (via [`crate::build_income_statement`]) - as if a
/// closing entry had already rolled that income into equity, without
/// actually posting one to the ledger.
///
/// This is what makes the fundamental accounting identity hold for a period
/// that hasn't been formally closed yet: **assets = liabilities + equity**,
/// where equity here includes the still-open period's net income. Without
/// this synthetic line, an open period's balance sheet would not balance -
/// the earned income sits in revenue and expense accounts, which this
/// function's `build_balance_sheet` half does not roll into equity at all
/// (revenue and expense have no equity-type root to roll under).
pub fn build_balance_sheet_with_net_income<C: Clock>(
    ledger: &Ledger<C>,
    period_start: Date,
    as_of: Date,
    rate_table: &RateTable,
    reporting_currency: daftari_core::Currency,
    mode: Rounding,
) -> Result<BalanceSheet, BalanceSheetWithNetIncomeError> {
    let mut sheet = build_balance_sheet(ledger, as_of, rate_table, reporting_currency, mode)?;
    let income = crate::income_statement::build_income_statement(
        ledger,
        period_start,
        as_of,
        rate_table,
        reporting_currency,
        mode,
    )?;
    sheet.equity.lines.push(BalanceSheetLine {
        account: None,
        code: "NET-INCOME".to_string(),
        name: "Net income (unposted)".to_string(),
        amount: income.net_income,
    });
    sheet.equity.total = sheet.equity.total.add(&income.net_income)?;
    Ok(sheet)
}

/// Error produced by [`build_balance_sheet_with_net_income`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BalanceSheetWithNetIncomeError {
    /// Building the underlying balance sheet failed.
    #[error(transparent)]
    BalanceSheet(#[from] BalanceSheetError),
    /// Building the income statement for the synthetic line failed.
    #[error(transparent)]
    IncomeStatement(#[from] crate::income_statement::IncomeStatementError),
    /// Adding synthetic net income to equity overflowed.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{ChartOfAccounts, Currency, Timestamp};
    use daftari_store::{FixedClock, IdGenerator};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
    }

    #[test]
    fn rollups_sum_child_accounts_into_their_root() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, Money::new(50_000, kes()))
            .credit(revenue, Money::new(50_000, kes()));
        ledger.post(draft).unwrap();

        let bs = build_balance_sheet(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();

        // 1000 "Cash and bank" is the root over 1010 and 1020; its line
        // must include the till's 50,000 even though the posting was to
        // the child account, not the root.
        let cash_line = bs.assets.lines.iter().find(|l| l.code == "1000").unwrap();
        assert_eq!(cash_line.amount, Money::new(50_000, kes()));
    }

    #[test]
    fn a_contra_asset_reduces_the_assets_section() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        let equipment = ledger.chart().get_by_code("1500").unwrap().id();
        let depreciation = ledger.chart().get_by_code("1510").unwrap().id();
        let purchase = ledger
            .draft(Date::new(2024, 6, 1).unwrap(), "equipment")
            .debit(equipment, Money::new(10_000, kes()))
            .credit(payable, Money::new(10_000, kes()));
        ledger.post(purchase).unwrap();
        let wear = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "depreciation")
            .debit(equity, Money::new(3_000, kes()))
            .credit(depreciation, Money::new(3_000, kes()));
        ledger.post(wear).unwrap();

        let bs = build_balance_sheet(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();

        // 1500's rollup nets the contra child: 10,000 - 3,000 = 7,000.
        let equipment_line = bs.assets.lines.iter().find(|l| l.code == "1500").unwrap();
        assert_eq!(equipment_line.amount, Money::new(7_000, kes()));
    }

    #[test]
    fn net_income_folded_into_equity_makes_the_balance_sheet_balance() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();

        // Revenue earned but never closed to equity via a posted entry.
        let income = ledger
            .draft(Date::new(2024, 6, 10).unwrap(), "fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(income).unwrap();

        let bs = build_balance_sheet_with_net_income(
            &ledger,
            Date::new(2024, 1, 1).unwrap(),
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();

        // A = L + E, where E includes the unposted net income line.
        let liabilities_plus_equity = bs.liabilities.total.add(&bs.equity.total).unwrap();
        assert_eq!(bs.assets.total, liabilities_plus_equity);
        assert_eq!(bs.assets.total, Money::new(1_000, kes()));
    }
}
