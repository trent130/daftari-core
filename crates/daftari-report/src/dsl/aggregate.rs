use daftari_core::{AccountId, Money};
use daftari_store::Clock;

use crate::dsl::context::ReportContext;
use crate::dsl::eval_error::EvalError;

/// Sums the **raw** balances (unsigned by account type — see
/// [`ReportContext::raw_balance`]) of every account in `accounts`, all in
/// one currency. An empty `accounts` set sums to zero in the context's
/// [`ReportContext::reporting_currency`], since there is no posted balance
/// to infer a currency from otherwise.
///
/// Mixed currencies among `accounts` are rejected rather than silently
/// combined — see the dedicated mixed-currency guard added alongside this
/// function — so at this stage `sum_balances` assumes (and does not itself
/// verify) that every account shares one currency; callers combine this with
/// that guard.
pub fn sum_balances<C: Clock>(
    ctx: &ReportContext<C>,
    accounts: &[AccountId],
) -> Result<Money, EvalError> {
    if accounts.is_empty() {
        return Ok(Money::zero(ctx.reporting_currency()));
    }
    let mut total = Money::zero(ctx.raw_balance(accounts[0])?.currency());
    for &account in accounts {
        let balance = ctx.raw_balance(account)?;
        total = total
            .add(&balance)
            .expect("sum_balances only called after the mixed-currency guard passes");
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
}
