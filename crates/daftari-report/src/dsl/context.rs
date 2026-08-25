use thiserror::Error;

use daftari_core::{AccountId, Currency, Date, Money};
use daftari_store::{BalanceError, Clock, Ledger};

/// Error produced by [`ReportContext`] queries.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ContextError {
    /// The requested account is not in the chart.
    #[error("unknown account {0:?}")]
    UnknownAccount(AccountId),
    /// Deriving a balance failed (see [`BalanceError`] for why).
    #[error(transparent)]
    Balance(#[from] BalanceError),
}

/// The frame a DSL query evaluates against: a ledger and a reference date.
///
/// The reference date (`as_of`) is the report's own fixed "now" - it is what
/// a bare `date` field resolves to during predicate evaluation, and what
/// balance queries are computed as of. It does not change per account or per
/// posting; every row of a report evaluated through one `ReportContext` sees
/// the same reference date.
///
/// `reporting_currency` has no effect on predicate evaluation; it exists
/// solely as the fallback denomination for an aggregate over an empty
/// account set, where there is no posted balance to infer a currency from
/// (see Phase 18's `sum`/`net` aggregation).
pub struct ReportContext<'a, C: Clock> {
    ledger: &'a Ledger<C>,
    as_of: Date,
    reporting_currency: Currency,
}

impl<'a, C: Clock> ReportContext<'a, C> {
    /// Builds a context over `ledger`, evaluating balances and the `date`
    /// field as of `as_of`. `reporting_currency` is used only as the
    /// fallback denomination when an aggregate has no accounts to infer a
    /// currency from.
    pub fn new(ledger: &'a Ledger<C>, as_of: Date, reporting_currency: Currency) -> Self {
        Self {
            ledger,
            as_of,
            reporting_currency,
        }
    }

    /// Returns the report's reference date.
    pub fn as_of(&self) -> Date {
        self.as_of
    }

    /// Returns the context's fallback reporting currency.
    pub fn reporting_currency(&self) -> Currency {
        self.reporting_currency
    }

    /// Iterates every account id in the chart, in ascending order.
    pub fn accounts(&self) -> impl Iterator<Item = AccountId> + '_ {
        self.ledger.chart().account_ids()
    }

    /// Returns `account`'s normal-signed balance as of the context's
    /// reference date, or [`ContextError::UnknownAccount`] if it isn't in
    /// the chart.
    pub fn balance(&self, account: AccountId) -> Result<Money, ContextError> {
        if self.ledger.chart().get(account).is_none() {
            return Err(ContextError::UnknownAccount(account));
        }
        Ok(self.ledger.balance(account)?)
    }

    /// Returns `account`'s **raw** balance (Σ debits − Σ credits, unsigned by
    /// account type) as of now, typed to a single currency the same way
    /// [`ReportContext::balance`] resolves one - a fixed-currency account
    /// denominates its zero even unposted; a multi-currency account resolves
    /// the single currency it has actually posted in, or errors if it has
    /// posted in several or none at all.
    ///
    /// This differs from [`ReportContext::balance`] exactly for contra
    /// accounts: raw is unsigned by type (a contra-asset with net credits
    /// reads negative), while `balance` applies the account's normal side
    /// (the same contra account reads positive there). `sum` uses this raw
    /// form; `net` uses the normal-signed form - see Phase 18's aggregation
    /// docs for why that distinction matters.
    pub fn raw_balance(&self, account: AccountId) -> Result<Money, ContextError> {
        let chart_account = self
            .ledger
            .chart()
            .get(account)
            .ok_or(ContextError::UnknownAccount(account))?;
        let fixed = chart_account.currency();
        let mut raw = self.ledger.raw_balances(account)?;
        match fixed {
            Some(currency) => {
                let minor = raw.remove(&currency).unwrap_or(0);
                Ok(Money::new(minor, currency))
            }
            None => match raw.len() {
                0 => Err(ContextError::Balance(BalanceError::NoCurrency(account))),
                1 => {
                    let (currency, minor) = raw.pop_first().expect("length checked");
                    Ok(Money::new(minor, currency))
                }
                _ => Err(ContextError::Balance(BalanceError::MultiCurrency(account))),
            },
        }
    }

    /// Returns the underlying ledger, for lower-level queries evaluation
    /// needs directly (chart lookups, per-account fields).
    pub fn ledger(&self) -> &Ledger<C> {
        self.ledger
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{ChartOfAccounts, Timestamp};
    use daftari_store::{FixedClock, IdGenerator};

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../../fixtures/chart.json")).unwrap()
    }

    fn ctx_ledger() -> Ledger<FixedClock> {
        Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1))
    }

    #[test]
    fn accounts_lists_every_account_in_the_chart() {
        let ledger = ctx_ledger();
        let ctx = ReportContext::new(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        assert_eq!(ctx.accounts().count(), ledger.chart().len());
    }

    #[test]
    fn balance_of_a_known_account_resolves() {
        let ledger = ctx_ledger();
        let ctx = ReportContext::new(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert!(ctx.balance(till).is_ok());
    }

    #[test]
    fn balance_of_an_unknown_account_errors() {
        let ledger = ctx_ledger();
        let ctx = ReportContext::new(
            &ledger,
            Date::new(2024, 6, 30).unwrap(),
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        assert_eq!(
            ctx.balance(AccountId(999)),
            Err(ContextError::UnknownAccount(AccountId(999)))
        );
    }

    #[test]
    fn as_of_reports_the_configured_reference_date() {
        let ledger = ctx_ledger();
        let date = Date::new(2024, 6, 30).unwrap();
        let ctx = ReportContext::new(
            &ledger,
            date,
            daftari_core::Currency::new("KES", 2).unwrap(),
        );
        assert_eq!(ctx.as_of(), date);
    }
}
