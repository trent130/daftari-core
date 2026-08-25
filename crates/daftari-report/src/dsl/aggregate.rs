use daftari_core::{AccountId, Money};
use daftari_store::Clock;

use crate::dsl::aggregate_error::AggregateError;
use crate::dsl::context::ReportContext;

/// Sums the **raw** balances (unsigned by account type - see
/// [`ReportContext::raw_balance`]) of every account in `accounts`, all of
/// which must share one currency - mixed currencies are
/// [`AggregateError::MixedCurrency`] rather than silently combined; a query
/// spanning several currencies must `group by` currency first (or by
/// anything else that happens to separate the currencies) so each group is
/// aggregated on its own. An empty `accounts` set sums to zero in the
/// context's [`ReportContext::reporting_currency`], since there is no posted
/// balance to infer a currency from otherwise.
pub fn sum_balances<C: Clock>(
    ctx: &ReportContext<C>,
    accounts: &[AccountId],
) -> Result<Money, AggregateError> {
    if accounts.is_empty() {
        return Ok(Money::zero(ctx.reporting_currency()));
    }
    let mut total = Money::zero(ctx.raw_balance(accounts[0])?.currency());
    for &account in accounts {
        let balance = ctx.raw_balance(account)?;
        if balance.currency() != total.currency() {
            return Err(AggregateError::MixedCurrency {
                first: total.currency(),
                second: balance.currency(),
            });
        }
        total = total.add(&balance)?;
    }
    Ok(total)
}

/// Counts the accounts in `accounts` - the evaluation behind `count(...)`.
/// An empty set counts to zero; there is no error path, since counting
/// never needs to resolve a balance or a currency.
pub fn count_accounts(accounts: &[AccountId]) -> usize {
    accounts.len()
}

/// Sums the **normal-signed** balances (see [`ReportContext::balance`]) of
/// every account in `accounts` - the evaluation behind `net(...)`. Same
/// mixed-currency guard and empty-set-is-zero behavior as
/// [`sum_balances`]; the only difference is which balance each account
/// contributes.
///
/// This is where `sum` and `net` genuinely diverge: for an ordinary
/// (non-contra) account the two agree, since normal-signed balance and raw
/// balance are the same number. For a **contra** account they differ by
/// construction - a contra-asset sitting net-credit reads negative under
/// `sum` (raw, unsigned by type) but positive under `net` (normal-signed,
/// honoring the account's own normal side). Use `net` whenever contra
/// accounts might be in the aggregated set and the correct signed total
/// matters (e.g. summing an asset and its contra-asset to get net book
/// value); use `sum` when raw magnitudes are what's wanted regardless of
/// type.
pub fn net_balances<C: Clock>(
    ctx: &ReportContext<C>,
    accounts: &[AccountId],
) -> Result<Money, AggregateError> {
    if accounts.is_empty() {
        return Ok(Money::zero(ctx.reporting_currency()));
    }
    let mut total = Money::zero(ctx.balance(accounts[0])?.currency());
    for &account in accounts {
        let balance = ctx.balance(account)?;
        if balance.currency() != total.currency() {
            return Err(AggregateError::MixedCurrency {
                first: total.currency(),
                second: balance.currency(),
            });
        }
        total = total.add(&balance)?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{ChartOfAccounts, Currency, Date, Money as CoreMoney, Timestamp};
    use daftari_store::{FixedClock, IdGenerator, Ledger};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../../fixtures/chart.json")).unwrap()
    }

    #[test]
    fn sums_balances_of_a_filtered_set() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        // 1020 is fixed to USD but never posted to; its raw balance is a
        // typed zero, unlike a multi-currency account with no postings
        // (which has no currency to resolve at all).
        let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
        let fee = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, CoreMoney::new(500, kes()))
            .credit(revenue, CoreMoney::new(500, kes()));
        ledger.post(fee).unwrap();
        let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());

        let usd = Currency::new("USD", 2).unwrap();
        let total = sum_balances(&ctx, &[till]).unwrap();
        assert_eq!(total, CoreMoney::new(500, kes()));
        // A separate single-account sum over the untouched USD account is
        // its typed zero.
        let untouched = sum_balances(&ctx, &[usd_account]).unwrap();
        assert_eq!(untouched, CoreMoney::zero(usd));
    }

    #[test]
    fn an_empty_set_sums_to_zero_in_the_reporting_currency() {
        let ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());
        let total = sum_balances(&ctx, &[]).unwrap();
        assert_eq!(total, CoreMoney::zero(kes()));
    }

    #[test]
    fn same_currency_accounts_sum_without_error() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let fee = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, CoreMoney::new(700, kes()))
            .credit(revenue, CoreMoney::new(700, kes()));
        ledger.post(fee).unwrap();
        let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());
        // Both revenue (posted in KES only so far) and till are KES.
        assert!(sum_balances(&ctx, &[till, revenue]).is_ok());
    }

    #[test]
    fn mixed_currency_accounts_are_rejected() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let usd = Currency::new("USD", 2).unwrap();
        // Give the USD account an actual nonzero posted balance so its raw
        // balance really is USD, not just a fixed-but-unposted zero.
        let usd_fee = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "usd fee")
            .debit(usd_account, CoreMoney::new(300, usd))
            .credit(revenue, CoreMoney::new(300, usd));
        ledger.post(usd_fee).unwrap();
        let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());

        let err = sum_balances(&ctx, &[till, usd_account]).unwrap_err();
        assert!(matches!(err, AggregateError::MixedCurrency { .. }));
    }

    #[test]
    fn count_reports_the_size_of_a_filtered_set() {
        let ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        assert_eq!(count_accounts(&[till, revenue]), 2);
    }

    #[test]
    fn count_of_an_empty_set_is_zero() {
        assert_eq!(count_accounts(&[]), 0);
    }

    #[test]
    fn net_agrees_with_sum_for_an_ordinary_account() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let fee = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "fee")
            .debit(till, CoreMoney::new(500, kes()))
            .credit(revenue, CoreMoney::new(500, kes()));
        ledger.post(fee).unwrap();
        let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());
        assert_eq!(
            net_balances(&ctx, &[till]).unwrap(),
            sum_balances(&ctx, &[till]).unwrap()
        );
    }

    #[test]
    fn net_honours_the_normal_side_for_a_contra_account_while_sum_does_not() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        // 1510 Accumulated depreciation is a contra-asset (normal side
        // credit even though its type is asset).
        let depreciation = ledger.chart().get_by_code("1510").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        let wear = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "depreciation")
            .debit(equity, CoreMoney::new(3_000, kes()))
            .credit(depreciation, CoreMoney::new(3_000, kes()));
        ledger.post(wear).unwrap();
        let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());

        // sum() is raw: credit-heavy reads negative.
        assert_eq!(
            sum_balances(&ctx, &[depreciation]).unwrap(),
            CoreMoney::new(-3_000, kes())
        );
        // net() is normal-signed: the same contra account reads positive.
        assert_eq!(
            net_balances(&ctx, &[depreciation]).unwrap(),
            CoreMoney::new(3_000, kes())
        );
    }

    #[test]
    fn net_of_an_empty_set_is_zero_in_the_reporting_currency() {
        let ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());
        assert_eq!(net_balances(&ctx, &[]).unwrap(), CoreMoney::zero(kes()));
    }

    #[test]
    fn aggregate_overflow_is_typed() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let equipment = ledger.chart().get_by_code("1500").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();

        let maximum = ledger
            .draft(Date::new(2024, 6, 15).unwrap(), "maximum")
            .debit(till, CoreMoney::new(i128::MAX, kes()))
            .credit(revenue, CoreMoney::new(i128::MAX, kes()));
        ledger.post(maximum).unwrap();
        let one_more = ledger
            .draft(Date::new(2024, 6, 16).unwrap(), "one more")
            .debit(equipment, CoreMoney::new(1, kes()))
            .credit(payable, CoreMoney::new(1, kes()));
        ledger.post(one_more).unwrap();

        let ctx = ReportContext::new(&ledger, Date::new(2024, 6, 30).unwrap(), kes());
        assert_eq!(
            sum_balances(&ctx, &[till, equipment]),
            Err(AggregateError::Money(daftari_core::MoneyError::Overflow))
        );
    }
}
