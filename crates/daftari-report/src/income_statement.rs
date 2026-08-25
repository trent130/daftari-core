use serde::{Deserialize, Serialize};
use thiserror::Error;

use daftari_core::{AccountId, AccountType, Date, Money, MoneyError, RateTable, Rounding};
use daftari_store::{BalanceError, Clock, Ledger};

use crate::valuation::{valuation, ValuationError};

/// One line of an [`IncomeStatement`]: a single revenue or expense
/// account's movement over the statement's date range, valued into the
/// reporting currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomeStatementLine {
    /// The account this line is for.
    pub account: AccountId,
    /// The account's code.
    pub code: String,
    /// The account's name.
    pub name: String,
    /// The account's normal-signed movement over the range, valued.
    pub amount: Money,
}

/// An income statement over an inclusive date range: every revenue and
/// expense account's movement in that window, and the resulting net income
/// (`total_revenue − total_expense`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomeStatement {
    /// The inclusive start of the range.
    pub from: Date,
    /// The inclusive end of the range.
    pub to: Date,
    /// Every revenue account with movement in the range, by ascending code.
    pub revenue: Vec<IncomeStatementLine>,
    /// Every expense account with movement in the range, by ascending code.
    pub expense: Vec<IncomeStatementLine>,
    /// Sum of every revenue line.
    pub total_revenue: Money,
    /// Sum of every expense line.
    pub total_expense: Money,
    /// `total_revenue − total_expense`.
    pub net_income: Money,
}

/// Error produced by [`build_income_statement`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum IncomeStatementError {
    /// Valuing a line's movement into the reporting currency failed.
    #[error(transparent)]
    Valuation(#[from] ValuationError),
    /// Computing a movement over the range failed (an inverted range, most
    /// likely, though `from <= to` is the caller's responsibility to
    /// ensure).
    #[error(transparent)]
    Balance(#[from] BalanceError),
    /// Summing report lines exceeded the representable minor-unit range.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

/// Builds an [`IncomeStatement`] over the **inclusive** range `from..=to` -
/// the same both-ends-inclusive convention `Ledger::balance_between` itself
/// uses, so a transaction dated exactly on `from` or exactly on `to` is
/// counted, not excluded by an off-by-one at either edge. Every revenue and
/// expense account in the chart is listed individually (not rolled up by
/// subtree, unlike the balance sheet) and valued into `reporting_currency`.
pub fn build_income_statement<C: Clock>(
    ledger: &Ledger<C>,
    from: Date,
    to: Date,
    rate_table: &RateTable,
    reporting_currency: daftari_core::Currency,
    mode: Rounding,
) -> Result<IncomeStatement, IncomeStatementError> {
    let mut revenue = Vec::new();
    let mut expense = Vec::new();
    let mut total_revenue = Money::zero(reporting_currency);
    let mut total_expense = Money::zero(reporting_currency);

    for id in ledger.chart().account_ids() {
        let account = ledger
            .chart()
            .get(id)
            .expect("id came from the chart itself");
        let kind = account.account_type();
        if kind != AccountType::Revenue && kind != AccountType::Expense {
            continue;
        }
        let movement = ledger.balance_between(id, from, to)?;
        let valued = valuation(&movement, reporting_currency, rate_table, mode)?;
        let line = IncomeStatementLine {
            account: id,
            code: account.code().to_string(),
            name: account.name().to_string(),
            amount: valued,
        };
        if kind == AccountType::Revenue {
            total_revenue = total_revenue.add(&valued)?;
            revenue.push(line);
        } else {
            total_expense = total_expense.add(&valued)?;
            expense.push(line);
        }
    }
    revenue.sort_by(|a, b| a.code.cmp(&b.code));
    expense.sort_by(|a, b| a.code.cmp(&b.code));

    let net_income = total_revenue.sub(&total_expense)?;

    Ok(IncomeStatement {
        from,
        to,
        revenue,
        expense,
        total_revenue,
        total_expense,
        net_income,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{Account, ChartOfAccounts, Currency, Timestamp};
    use daftari_store::{FixedClock, IdGenerator};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn chart_with_expense() -> ChartOfAccounts {
        let mut chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        chart
            .insert(Account::new(
                AccountId(95),
                "5000",
                "Rent expense",
                AccountType::Expense,
                None,
                None,
            ))
            .unwrap();
        chart
    }

    #[test]
    fn net_income_is_revenue_minus_expense() {
        let mut ledger = Ledger::new(
            chart_with_expense(),
            FixedClock(Timestamp(0)),
            IdGenerator::new(1),
        );
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let expense = ledger.chart().get_by_code("5000").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();

        let income = ledger
            .draft(Date::new(2024, 6, 10).unwrap(), "fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(income).unwrap();
        let rent = ledger
            .draft(Date::new(2024, 6, 20).unwrap(), "rent")
            .debit(expense, Money::new(400, kes()))
            .credit(payable, Money::new(400, kes()));
        ledger.post(rent).unwrap();

        let is = build_income_statement(
            &ledger,
            Date::new(2024, 6, 1).unwrap(),
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();

        assert_eq!(is.total_revenue, Money::new(1_000, kes()));
        assert_eq!(is.total_expense, Money::new(400, kes()));
        assert_eq!(is.net_income, Money::new(600, kes()));
    }

    #[test]
    fn range_bounds_are_inclusive_at_both_ends() {
        let mut ledger = Ledger::new(
            chart_with_expense(),
            FixedClock(Timestamp(0)),
            IdGenerator::new(1),
        );
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();

        for day in [1, 30] {
            let draft = ledger
                .draft(Date::new(2024, 6, day).unwrap(), "fee")
                .debit(till, Money::new(500, kes()))
                .credit(revenue, Money::new(500, kes()));
            ledger.post(draft).unwrap();
        }

        let is = build_income_statement(
            &ledger,
            Date::new(2024, 6, 1).unwrap(),
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();
        // Both boundary-dated postings are counted: 500 + 500 = 1,000.
        assert_eq!(is.total_revenue, Money::new(1_000, kes()));
    }

    #[test]
    fn a_transaction_on_the_opening_day_is_included_and_the_day_before_is_not() {
        let mut ledger = Ledger::new(
            chart_with_expense(),
            FixedClock(Timestamp(0)),
            IdGenerator::new(1),
        );
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();

        // One posting exactly on the range's opening day.
        let opening_day = ledger
            .draft(Date::new(2024, 6, 1).unwrap(), "opening day fee")
            .debit(till, Money::new(200, kes()))
            .credit(revenue, Money::new(200, kes()));
        ledger.post(opening_day).unwrap();
        // One posting the day before the range starts.
        let day_before = ledger
            .draft(Date::new(2024, 5, 31).unwrap(), "prior period fee")
            .debit(till, Money::new(900, kes()))
            .credit(revenue, Money::new(900, kes()));
        ledger.post(day_before).unwrap();

        let is = build_income_statement(
            &ledger,
            Date::new(2024, 6, 1).unwrap(),
            Date::new(2024, 6, 30).unwrap(),
            &RateTable::new(),
            kes(),
            Rounding::HalfUp,
        )
        .unwrap();

        // Only the opening-day posting counts; the day-before one is
        // entirely excluded, not partially or double-counted.
        assert_eq!(is.total_revenue, Money::new(200, kes()));
    }
}
