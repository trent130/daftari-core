use std::collections::BTreeMap;

use daftari_core::{AccountId, Currency, Date, Direction};

use crate::balance::BalanceError;
use crate::clock::Clock;
use crate::event::Event;
use crate::ledger::Ledger;

/// One point in a running balance series: the cumulative normal-signed balance of
/// an account immediately after the posting at `seq` took effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RunningPoint {
    /// Sequence number of the entry whose posting produced this point.
    pub seq: u64,
    /// Value date of the posting.
    pub value_date: Date,
    /// Cumulative normal-signed balance in minor units, after this posting.
    pub balance: i128,
}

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

    /// Produces the running balance of `account` in `currency`, one point per
    /// posting with `value_date <= up_to`, in `(value_date, seq)` order. Each
    /// point's balance is cumulative and normal-signed; the last point equals the
    /// as-of balance at `up_to`. Postings in other currencies are ignored.
    pub fn running_balance(
        &self,
        account: AccountId,
        currency: Currency,
        up_to: Date,
    ) -> Result<Vec<RunningPoint>, BalanceError> {
        let normal_side = self
            .chart()
            .get(account)
            .ok_or(BalanceError::UnknownAccount(account))?
            .normal_side();
        let sign: i128 = match normal_side {
            Direction::Debit => 1,
            Direction::Credit => -1,
        };
        let mut series = Vec::new();
        let mut cumulative: i128 = 0;
        for (seq, posting) in self.postings_for(account) {
            if posting.value_date() > up_to || posting.amount().currency() != currency {
                continue;
            }
            let raw = match posting.direction() {
                Direction::Debit => posting.amount().minor_units(),
                Direction::Credit => -posting.amount().minor_units(),
            };
            cumulative += raw * sign;
            series.push(RunningPoint {
                seq,
                value_date: posting.value_date(),
                balance: cumulative,
            });
        }
        Ok(series)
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
    fn running_balance_is_cumulative_in_date_order() {
        let mut ledger = ledger();
        // Posted out of date order deliberately.
        post_fee(&mut ledger, d(6, 20), 900);
        post_fee(&mut ledger, d(6, 10), 300);
        post_fee(&mut ledger, d(6, 15), 500);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let series = ledger.running_balance(till, kes(), d(6, 30)).unwrap();
        let picture: Vec<(Date, i128)> = series.iter().map(|p| (p.value_date, p.balance)).collect();
        assert_eq!(
            picture,
            [(d(6, 10), 300), (d(6, 15), 800), (d(6, 20), 1_700)]
        );
        // The series honours the cut-off date and matches the as-of fold.
        let truncated = ledger.running_balance(till, kes(), d(6, 15)).unwrap();
        assert_eq!(truncated.last().unwrap().balance, 800);
        assert_eq!(
            ledger.raw_balances_as_of(till, d(6, 15)).get(&kes()),
            Some(&800)
        );
    }

    #[test]
    fn running_balance_of_an_unposted_account_is_empty() {
        let ledger = ledger();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        assert!(ledger
            .running_balance(equity, kes(), d(6, 30))
            .unwrap()
            .is_empty());
        assert_eq!(
            ledger.running_balance(AccountId(999), kes(), d(6, 30)),
            Err(BalanceError::UnknownAccount(AccountId(999)))
        );
    }

    #[test]
    fn postings_sharing_a_value_date_fold_in_sequence_order() {
        let mut ledger = ledger();
        // Three same-date postings: the running series must fold them in log
        // order, so intermediate values are stable and reproducible.
        post_fee(&mut ledger, d(6, 15), 100);
        post_fee(&mut ledger, d(6, 15), 200);
        post_fee(&mut ledger, d(6, 15), 400);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let series = ledger.running_balance(till, kes(), d(6, 15)).unwrap();
        let picture: Vec<(u64, i128)> = series.iter().map(|p| (p.seq, p.balance)).collect();
        assert_eq!(picture, [(0, 100), (1, 300), (2, 700)]);
    }

    #[test]
    fn seq_breaks_ties_even_when_dates_interleave() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 15), 100);
        post_fee(&mut ledger, d(6, 10), 50);
        post_fee(&mut ledger, d(6, 15), 200);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let series = ledger.running_balance(till, kes(), d(6, 30)).unwrap();
        let order: Vec<(Date, u64)> = series.iter().map(|p| (p.value_date, p.seq)).collect();
        // Date first; within June 15th the earlier seq (0) precedes the later (2).
        assert_eq!(order, [(d(6, 10), 1), (d(6, 15), 0), (d(6, 15), 2)]);
        let balances: Vec<i128> = series.iter().map(|p| p.balance).collect();
        assert_eq!(balances, [50, 150, 350]);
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
