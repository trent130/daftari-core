use serde::{Deserialize, Serialize};
use thiserror::Error;

use daftari_core::{AccountId, AccountType, Date, Money, RateTable, Rounding};
use daftari_store::{Clock, Ledger};

use crate::valuation::{valuation, ValuationError};

/// One line of a [`BalanceSheetSection`]: a root account's subtree, rolled
/// up and valued into the reporting currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BalanceSheetLine {
    /// The root account this line rolls up.
    pub account: AccountId,
    /// The root account's code.
    pub code: String,
    /// The root account's name.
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
    /// Valuing a subtree rollup into the reporting currency failed.
    #[error(transparent)]
    Valuation(#[from] ValuationError),
}

/// Builds a [`BalanceSheet`] as of `as_of`: for each of assets, liabilities,
/// and equity, every **root** account of that type (no parent) is rolled up
/// over its whole subtree via `Ledger::subtree_balances_as_of` — which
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
        let rollup = ledger
            .subtree_balances_as_of(id, as_of)
            .expect("id came from the chart itself");
        let valued = valuation(&rollup, reporting_currency, rate_table, mode)?;
        total = total.add(&valued).expect("same-currency addition");
        lines.push(BalanceSheetLine {
            account: id,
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
}
