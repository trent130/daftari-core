use std::collections::BTreeMap;

use daftari_core::AccountId;
use daftari_store::Clock;

use crate::dsl::ast::Expr;
use crate::dsl::context::ReportContext;
use crate::dsl::eval::eval;
use crate::dsl::eval_error::EvalError;
use crate::dsl::value::Value;

/// Partitions `accounts` by the value of the dotted field `path` (evaluated
/// per account via [`eval`]), returning a map from a **rendered** group key
/// to the accounts sharing it.
///
/// Using a `BTreeMap<String, _>` rather than keying on [`Value`] directly is
/// what makes group order deterministic: `Value` has no total order of its
/// own (there is no meaningful way to order a `Str` against an `Account`
/// against `Null` in general), but every value renders to a `String`, and
/// strings sort naturally. Iterating the returned map is always in
/// ascending rendered-key order.
///
/// `Null` values (an account with no parent, no fixed currency, …) render to
/// the stable bucket `"(none)"` rather than being dropped or causing a
/// panic — every account in `accounts` ends up in exactly one group.
pub fn group_accounts<C: Clock>(
    ctx: &ReportContext<C>,
    accounts: &[AccountId],
    path: &[String],
) -> Result<BTreeMap<String, Vec<AccountId>>, EvalError> {
    let mut groups: BTreeMap<String, Vec<AccountId>> = BTreeMap::new();
    let field = Expr::Field(path.to_vec());
    for &account in accounts {
        let value = eval(&field, ctx, account)?;
        let key = render_group_key(ctx, &value);
        groups.entry(key).or_default().push(account);
    }
    Ok(groups)
}

/// Renders a [`Value`] as a group key. `Null` renders to the stable
/// `"(none)"` bucket; `Account` renders to the account's own code when it
/// exists in the chart (falling back to a raw id form if it somehow
/// doesn't, though every `Account` value `eval` produces is drawn from the
/// chart itself).
fn render_group_key<C: Clock>(ctx: &ReportContext<C>, value: &Value) -> String {
    match value {
        Value::Null => "(none)".to_string(),
        Value::Str(s) => s.clone(),
        Value::Int(i) => i.to_string(),
        Value::Date(d) => d.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Account(id) => ctx
            .ledger()
            .chart()
            .get(*id)
            .map(|a| a.code().to_string())
            .unwrap_or_else(|| format!("account:{}", id.0)),
        Value::Money(m) => m.currency().code().to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{ChartOfAccounts, Date, Timestamp};
    use daftari_store::{FixedClock, IdGenerator, Ledger};

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../../fixtures/chart.json")).unwrap()
    }

    fn ledger() -> Ledger<FixedClock> {
        Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1))
    }

    fn kes() -> daftari_core::Currency {
        daftari_core::Currency::new("KES", 2).unwrap()
    }

    #[test]
    fn grouping_by_account_type_partitions_the_chart() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        let all: Vec<AccountId> = ctx.accounts().collect();
        let groups =
            group_accounts(&ctx, &all, &["account".to_string(), "type".to_string()]).unwrap();
        // Every account lands in exactly one group.
        let total: usize = groups.values().map(|v| v.len()).sum();
        assert_eq!(total, all.len());
        // The fixture chart has asset, liability, equity, and revenue
        // accounts.
        assert!(groups.contains_key("asset"));
        assert!(groups.contains_key("liability"));
        assert!(groups.contains_key("equity"));
        assert!(groups.contains_key("revenue"));
    }

    #[test]
    fn group_order_is_deterministic_ascending_by_key() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        let all: Vec<AccountId> = ctx.accounts().collect();
        let groups =
            group_accounts(&ctx, &all, &["account".to_string(), "type".to_string()]).unwrap();
        let keys: Vec<&String> = groups.keys().collect();
        let mut sorted = keys.clone();
        sorted.sort();
        assert_eq!(keys, sorted);
    }

    #[test]
    fn root_accounts_with_a_null_parent_group_under_a_stable_none_bucket() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        let all: Vec<AccountId> = ctx.accounts().collect();
        let groups =
            group_accounts(&ctx, &all, &["account".to_string(), "parent".to_string()]).unwrap();

        assert!(groups.contains_key("(none)"));
        // Root accounts in the fixture: 1000, 1500, 2000, 3000, 4000 (every
        // account with no parent).
        let root_codes: Vec<&str> = groups["(none)"]
            .iter()
            .map(|&id| l.chart().get(id).unwrap().code())
            .collect();
        let mut sorted_roots = root_codes.clone();
        sorted_roots.sort();
        assert_eq!(sorted_roots, ["1000", "1500", "2000", "3000", "4000"]);

        // Every account is accounted for somewhere — none silently dropped.
        let total: usize = groups.values().map(|v| v.len()).sum();
        assert_eq!(total, all.len());
    }

    #[test]
    fn child_accounts_group_under_their_parents_own_code() {
        let l = ledger();
        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        let all: Vec<AccountId> = ctx.accounts().collect();
        let groups =
            group_accounts(&ctx, &all, &["account".to_string(), "parent".to_string()]).unwrap();
        // 1010 and 1020 are children of 1000 "Cash and bank".
        let cash_children: Vec<&str> = groups["1000"]
            .iter()
            .map(|&id| l.chart().get(id).unwrap().code())
            .collect();
        let mut sorted = cash_children.clone();
        sorted.sort();
        assert_eq!(sorted, ["1010", "1020"]);
    }

    #[test]
    fn grouping_by_currency_produces_internally_consistent_buckets() {
        use crate::dsl::aggregate::sum_balances;
        use daftari_core::Money;

        let mut l = ledger();
        let till = l.chart().get_by_code("1010").unwrap().id();
        let usd_account = l.chart().get_by_code("1020").unwrap().id();
        let revenue = l.chart().get_by_code("4000").unwrap().id();
        let usd = daftari_core::Currency::new("USD", 2).unwrap();

        let kes_fee = l
            .draft(Date::new(2024, 6, 15).unwrap(), "kes fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        l.post(kes_fee).unwrap();
        let usd_fee = l
            .draft(Date::new(2024, 6, 16).unwrap(), "usd fee")
            .debit(usd_account, Money::new(300, usd))
            .credit(revenue, Money::new(300, usd));
        l.post(usd_fee).unwrap();

        let ctx = ReportContext::new(&l, Date::new(2024, 6, 30).unwrap(), kes());
        // Only the two fixed-currency accounts, so account.currency never
        // resolves to Null here — each bucket is genuinely one currency.
        let groups = group_accounts(
            &ctx,
            &[till, usd_account],
            &["account".to_string(), "currency".to_string()],
        )
        .unwrap();

        assert_eq!(groups.keys().collect::<Vec<_>>(), vec!["KES", "USD"]);
        // Each bucket sums without hitting the mixed-currency guard.
        for (key, accounts) in &groups {
            let total = sum_balances(&ctx, accounts).unwrap();
            assert_eq!(total.currency().code(), key.as_str());
        }
    }
}
