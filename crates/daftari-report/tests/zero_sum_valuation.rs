//! Cross-check: a ledger whose raw balances sum to zero in each currency
//! (guaranteed by double-entry) should value to *approximately* zero in a
//! single reporting currency - approximately, because per-leg rounding
//! (Phase 12's own S12.4 design choice) means the valued total can drift by a
//! small, bounded amount rather than landing on exactly zero.

use std::collections::BTreeMap;

use daftari_core::{ChartOfAccounts, Currency, Date, Money, Rate, RateTable, Rounding, Timestamp};
use daftari_report::valuation;
use daftari_store::{FixedClock, IdGenerator, Ledger};

fn kes() -> Currency {
    Currency::new("KES", 2).unwrap()
}

fn usd() -> Currency {
    Currency::new("USD", 2).unwrap()
}

fn chart() -> ChartOfAccounts {
    ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
}

#[test]
fn a_valued_ledger_nets_to_zero_within_a_per_account_rounding_tolerance() {
    let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
    let till = ledger.chart().get_by_code("1010").unwrap().id();
    let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
    let revenue = ledger.chart().get_by_code("4000").unwrap().id();
    let payable = ledger.chart().get_by_code("2000").unwrap().id();
    let date = Date::new(2024, 6, 15).unwrap();

    // A handful of postings across both currencies, deliberately including
    // amounts that won't convert evenly.
    for (amount, currency, debit, credit) in [
        (1_001i128, kes(), till, revenue),
        (2_503, kes(), till, payable),
        (777, usd(), usd_account, revenue),
        (333, usd(), usd_account, payable),
    ] {
        let draft = ledger
            .draft(date, "fee")
            .debit(debit, Money::new(amount, currency))
            .credit(credit, Money::new(amount, currency));
        ledger.post(draft).unwrap();
    }
    assert!(ledger.is_zero_sum().unwrap());

    let mut table = RateTable::new();
    // A deliberately awkward rate that won't divide evenly.
    table.insert(usd(), kes(), Rate::new(129, 7).unwrap());

    // Value every account's raw balance independently and sum the valued
    // totals - this is the scenario where per-leg rounding error can
    // accumulate, one rounding per account.
    let mut grand_total = Money::zero(kes());
    let mut accounts_with_balance = 0i128;
    for id in ledger.chart().account_ids() {
        let raw = ledger.raw_balances(id).unwrap();
        if raw.values().all(|v| *v == 0) {
            continue;
        }
        accounts_with_balance += 1;
        let mut per_account: BTreeMap<Currency, i128> = BTreeMap::new();
        for (currency, amount) in raw {
            per_account.insert(currency, amount);
        }
        let valued = valuation(&per_account, kes(), &table, Rounding::HalfUp).unwrap();
        grand_total = grand_total.add(&valued).unwrap();
    }

    // Each account contributes at most one rounding step per currency it
    // holds; bounding by account count is a safe, if loose, tolerance since
    // every rounding mode's error is strictly less than one minor unit.
    assert!(
        grand_total.minor_units().unsigned_abs() <= accounts_with_balance as u128,
        "valued total {} exceeded tolerance of {} minor units",
        grand_total.minor_units(),
        accounts_with_balance
    );
}
