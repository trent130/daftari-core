use std::collections::BTreeMap;

use daftari_core::{AccountId, Currency, Date, Direction};

use crate::balance::BalanceError;
use crate::clock::Clock;
use crate::event::Event;
use crate::ledger::Ledger;

impl<C: Clock> Ledger<C> {
    /// Raw balance of `account` counting only postings with `value_date <= date`.
    /// The boundary is inclusive: a posting dated exactly `date` is counted. This
    /// inclusivity rule is the single definition used by every as-of query.
    pub fn raw_balances_as_of(&self, account: AccountId, date: Date) -> BTreeMap<Currency, i128> {
        let mut totals: BTreeMap<Currency, i128> = BTreeMap::new();
        for sequenced in self.log().iter() {
            let Event::EntryPosted(entry) = &sequenced.event;
            for posting in entry.postings() {
                if posting.account() != account || posting.value_date() > date {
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

    /// Normal-signed balance of `account` as of `date` (inclusive), per currency.
    pub fn normal_balances_as_of(
        &self,
        account: AccountId,
        date: Date,
    ) -> Result<BTreeMap<Currency, i128>, BalanceError> {
        let normal_side = self
            .chart()
            .get(account)
            .ok_or(BalanceError::UnknownAccount(account))?
            .normal_side();
        let sign: i128 = match normal_side {
            Direction::Debit => 1,
            Direction::Credit => -1,
        };
        Ok(self
            .raw_balances_as_of(account, date)
            .into_iter()
            .map(|(currency, raw)| (currency, raw * sign))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::VirtualClock;
    use crate::ids::IdGenerator;
    use daftari_core::{ChartOfAccounts, Money, Timestamp};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn ledger() -> Ledger<VirtualClock> {
        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1))
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    fn post_fee(ledger: &mut Ledger<VirtualClock>, date: Date, amount: i128) {
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(date, "fee")
            .debit(till, Money::new(amount, kes()))
            .credit(revenue, Money::new(amount, kes()));
        ledger.post(draft).unwrap();
    }

    #[test]
    fn as_of_before_any_posting_is_empty() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 15), 500);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert!(ledger.raw_balances_as_of(till, d(6, 14)).is_empty());
    }

    #[test]
    fn a_posting_dated_exactly_on_the_boundary_is_included() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 15), 500);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert_eq!(
            ledger.raw_balances_as_of(till, d(6, 15)).get(&kes()),
            Some(&500)
        );
    }

    #[test]
    fn postings_after_the_boundary_are_excluded() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 10), 300);
        post_fee(&mut ledger, d(6, 20), 900);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert_eq!(
            ledger.raw_balances_as_of(till, d(6, 15)).get(&kes()),
            Some(&300)
        );
        // The full picture appears once the boundary passes the later posting.
        assert_eq!(
            ledger.raw_balances_as_of(till, d(6, 30)).get(&kes()),
            Some(&1_200)
        );
    }

    #[test]
    fn normal_as_of_signs_by_the_account_normal_side() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 15), 500);
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        assert_eq!(
            ledger
                .normal_balances_as_of(revenue, d(6, 15))
                .unwrap()
                .get(&kes()),
            Some(&500)
        );
        assert_eq!(
            ledger.normal_balances_as_of(AccountId(999), d(6, 15)),
            Err(BalanceError::UnknownAccount(AccountId(999)))
        );
    }
}
