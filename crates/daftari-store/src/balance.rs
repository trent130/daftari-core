use std::collections::BTreeMap;

use daftari_core::{AccountId, Currency, Direction};

use crate::clock::Clock;
use crate::event::Event;
use crate::ledger::Ledger;

impl<C: Clock> Ledger<C> {
    /// Folds the log into the raw balance of `account`: Σ debits − Σ credits in
    /// minor units, split per currency.
    ///
    /// "Raw" means unsigned by convention: a debit-heavy account is positive and a
    /// credit-heavy account is negative regardless of the account's type. Sign
    /// interpretation happens in the normal-balance layer, not here.
    pub fn raw_balances(&self, account: AccountId) -> BTreeMap<Currency, i128> {
        let mut totals: BTreeMap<Currency, i128> = BTreeMap::new();
        for sequenced in self.log().iter() {
            let Event::EntryPosted(entry) = &sequenced.event;
            for posting in entry.postings() {
                if posting.account() != account {
                    continue;
                }
                let slot = totals.entry(posting.amount().currency()).or_insert(0);
                match posting.direction() {
                    Direction::Debit => *slot += posting.amount().minor_units(),
                    Direction::Credit => *slot -= posting.amount().minor_units(),
                }
            }
        }
        totals
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::VirtualClock;
    use crate::ids::IdGenerator;
    use daftari_core::{ChartOfAccounts, Date, Money, Timestamp};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn ledger() -> Ledger<VirtualClock> {
        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1))
    }

    fn june15() -> Date {
        Date::new(2024, 6, 15).unwrap()
    }

    #[test]
    fn a_debit_heavy_account_has_a_positive_raw_balance() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        assert_eq!(ledger.raw_balances(till).get(&kes()), Some(&500));
    }

    #[test]
    fn a_credit_heavy_account_has_a_negative_raw_balance() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        assert_eq!(ledger.raw_balances(revenue).get(&kes()), Some(&-500));
    }

    #[test]
    fn debits_and_credits_on_one_account_net_out() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let receipt = ledger
            .draft(june15(), "receipt")
            .debit(till, Money::new(800, kes()))
            .credit(revenue, Money::new(800, kes()));
        ledger.post(receipt).unwrap();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        let payment = ledger
            .draft(june15(), "supplier paid")
            .debit(payable, Money::new(300, kes()))
            .credit(till, Money::new(300, kes()));
        ledger.post(payment).unwrap();
        assert_eq!(ledger.raw_balances(till).get(&kes()), Some(&500));
    }

    #[test]
    fn an_unposted_account_has_an_empty_raw_balance() {
        let ledger = ledger();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        assert!(ledger.raw_balances(equity).is_empty());
    }
}
