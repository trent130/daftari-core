use std::collections::BTreeMap;

use daftari_core::{AccountId, Currency, Date, DateRange, Direction};

use crate::balance::{
    checked_balance_add, checked_balance_sign, checked_posting_total, BalanceError,
};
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
    pub fn raw_balances_as_of(
        &self,
        account: AccountId,
        date: Date,
    ) -> Result<BTreeMap<Currency, i128>, BalanceError> {
        let mut totals: BTreeMap<Currency, i128> = BTreeMap::new();
        for sequenced in self.log().iter() {
            let Event::EntryPosted { entry, .. } = &sequenced.event;
            for posting in entry.postings() {
                if posting.account() != account || posting.value_date() > date {
                    continue;
                }
                let slot = totals.entry(posting.amount().currency()).or_insert(0);
                *slot = checked_posting_total(
                    *slot,
                    posting.amount().minor_units(),
                    posting.direction(),
                    account,
                    posting.amount().currency(),
                )?;
            }
        }
        Ok(totals)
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
            let raw = checked_posting_total(
                0,
                posting.amount().minor_units(),
                posting.direction(),
                account,
                currency,
            )?;
            let signed = checked_balance_sign(raw, sign, account, currency)?;
            cumulative = checked_balance_add(cumulative, signed, account, currency)?;
            series.push(RunningPoint {
                seq,
                value_date: posting.value_date(),
                balance: cumulative,
            });
        }
        Ok(series)
    }

    /// Movement of `account` over the window `from..=to`: the normal-signed sum of
    /// postings with `from <= value_date <= to`, per currency. Both ends are
    /// inclusive, consistent with the as-of rule (`as_of(to) − as_of(day before
    /// from)`). A window covering no postings yields an empty map; an inverted
    /// window (`from > to`) errors with [`BalanceError::InvertedRange`] rather
    /// than silently reading as empty.
    pub fn balance_between(
        &self,
        account: AccountId,
        from: Date,
        to: Date,
    ) -> Result<BTreeMap<Currency, i128>, BalanceError> {
        let window = DateRange::new(from, to)?;
        let normal_side = self
            .chart()
            .get(account)
            .ok_or(BalanceError::UnknownAccount(account))?
            .normal_side();
        let sign: i128 = match normal_side {
            Direction::Debit => 1,
            Direction::Credit => -1,
        };
        let mut totals: BTreeMap<Currency, i128> = BTreeMap::new();
        for sequenced in self.log().iter() {
            let Event::EntryPosted { entry, .. } = &sequenced.event;
            for posting in entry.postings() {
                if posting.account() != account || !window.contains(posting.value_date()) {
                    continue;
                }
                let currency = posting.amount().currency();
                let raw = checked_posting_total(
                    0,
                    posting.amount().minor_units(),
                    posting.direction(),
                    account,
                    currency,
                )?;
                let signed = checked_balance_sign(raw, sign, account, currency)?;
                let total = totals.entry(currency).or_insert(0);
                *total = checked_balance_add(*total, signed, account, currency)?;
            }
        }
        totals.retain(|_, total| *total != 0);
        Ok(totals)
    }

    /// Rolls the subtree under `root` (root included) into one per-currency
    /// balance as of `date` (inclusive), signed by the root's normal side - the
    /// as-of counterpart of `subtree_balances`, sharing its raw-sum-then-sign
    /// convention so contra children net correctly.
    pub fn subtree_balances_as_of(
        &self,
        root: AccountId,
        date: Date,
    ) -> Result<BTreeMap<Currency, i128>, BalanceError> {
        let root_account = self
            .chart()
            .get(root)
            .ok_or(BalanceError::UnknownAccount(root))?;
        let sign: i128 = match root_account.normal_side() {
            Direction::Debit => 1,
            Direction::Credit => -1,
        };
        let mut totals = self.raw_balances_as_of(root, date)?;
        for descendant in self.chart().descendants_of(root) {
            for (currency, raw) in self.raw_balances_as_of(descendant.id(), date)? {
                let total = totals.entry(currency).or_insert(0);
                *total = checked_balance_add(*total, raw, root, currency)?;
            }
        }
        totals
            .into_iter()
            .map(|(currency, raw)| Ok((currency, checked_balance_sign(raw, sign, root, currency)?)))
            .collect()
    }

    /// Produces the full balance picture as of `date` (inclusive): every account
    /// in the chart mapped to its per-currency normal balance at that boundary,
    /// in deterministic (id, then currency) order. The as-of counterpart of
    /// `all_balances`; at a date on or after every posting the two agree.
    pub fn all_balances_as_of(
        &self,
        date: Date,
    ) -> Result<BTreeMap<AccountId, BTreeMap<Currency, i128>>, BalanceError> {
        self.chart()
            .account_ids()
            .map(|id| Ok((id, self.normal_balances_as_of(id, date)?)))
            .collect()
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
        self.raw_balances_as_of(account, date)?
            .into_iter()
            .map(|(currency, raw)| {
                Ok((
                    currency,
                    checked_balance_sign(raw, sign, account, currency)?,
                ))
            })
            .collect()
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
        assert!(ledger
            .raw_balances_as_of(till, d(6, 14))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn a_posting_dated_exactly_on_the_boundary_is_included() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 15), 500);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert_eq!(
            ledger
                .raw_balances_as_of(till, d(6, 15))
                .unwrap()
                .get(&kes()),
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
            ledger
                .raw_balances_as_of(till, d(6, 15))
                .unwrap()
                .get(&kes()),
            Some(&300)
        );
        // The full picture appears once the boundary passes the later posting.
        assert_eq!(
            ledger
                .raw_balances_as_of(till, d(6, 30))
                .unwrap()
                .get(&kes()),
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
            ledger
                .raw_balances_as_of(till, d(6, 15))
                .unwrap()
                .get(&kes()),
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
    fn movement_includes_both_window_ends() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 9), 111);
        post_fee(&mut ledger, d(6, 10), 300);
        post_fee(&mut ledger, d(6, 20), 900);
        post_fee(&mut ledger, d(6, 21), 222);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        // Postings dated exactly on `from` and exactly on `to` are both counted;
        // the ones a day outside are not.
        assert_eq!(
            ledger
                .balance_between(till, d(6, 10), d(6, 20))
                .unwrap()
                .get(&kes()),
            Some(&1_200)
        );
    }

    #[test]
    fn movement_over_an_empty_window_is_empty() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 1), 500);
        post_fee(&mut ledger, d(6, 30), 500);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert!(ledger
            .balance_between(till, d(6, 10), d(6, 20))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn movement_agrees_with_the_difference_of_as_of_balances() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 5), 100);
        post_fee(&mut ledger, d(6, 12), 250);
        post_fee(&mut ledger, d(6, 18), 400);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let movement = *ledger
            .balance_between(till, d(6, 10), d(6, 20))
            .unwrap()
            .get(&kes())
            .unwrap();
        let at_end = *ledger
            .raw_balances_as_of(till, d(6, 20))
            .unwrap()
            .get(&kes())
            .unwrap();
        let before_start = *ledger
            .raw_balances_as_of(till, d(6, 9))
            .unwrap()
            .get(&kes())
            .unwrap();
        assert_eq!(movement, at_end - before_start);
    }

    #[test]
    fn subtree_as_of_respects_the_boundary_inclusively() {
        let mut ledger = ledger();
        let cash = ledger.chart().get_by_code("1000").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        // One posting to the parent on the 10th, one to the child on the 15th.
        let to_parent = ledger
            .draft(d(6, 10), "direct")
            .debit(cash, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(to_parent).unwrap();
        post_fee(&mut ledger, d(6, 15), 500);
        assert_eq!(
            ledger
                .subtree_balances_as_of(cash, d(6, 10))
                .unwrap()
                .get(&kes()),
            Some(&1_000)
        );
        assert_eq!(
            ledger
                .subtree_balances_as_of(cash, d(6, 15))
                .unwrap()
                .get(&kes()),
            Some(&1_500)
        );
    }

    #[test]
    fn subtree_as_of_a_future_date_equals_the_full_rollup() {
        let mut ledger = ledger();
        let cash = ledger.chart().get_by_code("1000").unwrap().id();
        post_fee(&mut ledger, d(6, 10), 300);
        post_fee(&mut ledger, d(6, 20), 700);
        assert_eq!(
            ledger.subtree_balances_as_of(cash, d(12, 31)).unwrap(),
            ledger.subtree_balances(cash).unwrap()
        );
    }

    #[test]
    fn a_posting_value_dated_in_the_future_is_invisible_to_as_of() {
        let mut ledger = ledger();
        // An entry recorded today but value-dated next month, e.g. a post-dated
        // cheque: it must not appear in any as-of view before its value date.
        post_fee(&mut ledger, d(7, 15), 5_000);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert!(ledger
            .raw_balances_as_of(till, d(6, 30))
            .unwrap()
            .is_empty());
        assert!(ledger
            .running_balance(till, kes(), d(6, 30))
            .unwrap()
            .is_empty());
        assert_eq!(
            ledger
                .raw_balances_as_of(till, d(7, 15))
                .unwrap()
                .get(&kes()),
            Some(&5_000)
        );
    }

    #[test]
    fn as_of_depends_only_on_value_dates_not_recording_order() {
        // Two ledgers with the same postings recorded in opposite orders must
        // agree on every as-of balance.
        let mut forward = ledger();
        post_fee(&mut forward, d(6, 10), 300);
        post_fee(&mut forward, d(7, 10), 900);
        let mut backward = ledger();
        post_fee(&mut backward, d(7, 10), 900);
        post_fee(&mut backward, d(6, 10), 300);
        let till = forward.chart().get_by_code("1010").unwrap().id();
        for boundary in [d(6, 9), d(6, 10), d(6, 30), d(7, 10), d(12, 31)] {
            assert_eq!(
                forward.raw_balances_as_of(till, boundary).unwrap(),
                backward.raw_balances_as_of(till, boundary).unwrap(),
            );
        }
    }

    #[test]
    fn an_equal_ends_window_is_a_valid_one_day_movement() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 14), 100);
        post_fee(&mut ledger, d(6, 15), 250);
        post_fee(&mut ledger, d(6, 16), 400);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert_eq!(
            ledger
                .balance_between(till, d(6, 15), d(6, 15))
                .unwrap()
                .get(&kes()),
            Some(&250)
        );
    }

    #[test]
    fn an_inverted_window_errors_instead_of_reading_empty() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 15), 250);
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let err = ledger
            .balance_between(till, d(6, 20), d(6, 10))
            .unwrap_err();
        assert!(matches!(err, BalanceError::InvertedRange(_)));
        assert_eq!(
            err.to_string(),
            "inverted date range: 2024-06-20 is after 2024-06-10"
        );
    }

    #[test]
    fn the_as_of_snapshot_matches_per_account_queries_in_stable_order() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 10), 300);
        post_fee(&mut ledger, d(6, 20), 900);
        let snapshot = ledger.all_balances_as_of(d(6, 15)).unwrap();
        assert_eq!(snapshot.len(), ledger.chart().len());
        let ids: Vec<AccountId> = snapshot.keys().copied().collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
        for (&id, balances) in &snapshot {
            assert_eq!(
                balances,
                &ledger.normal_balances_as_of(id, d(6, 15)).unwrap()
            );
        }
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert_eq!(snapshot.get(&till).unwrap().get(&kes()), Some(&300));
    }

    #[test]
    fn an_as_of_snapshot_past_every_posting_equals_the_live_snapshot() {
        let mut ledger = ledger();
        post_fee(&mut ledger, d(6, 10), 300);
        post_fee(&mut ledger, d(6, 20), 900);
        assert_eq!(
            ledger.all_balances_as_of(d(12, 31)).unwrap(),
            ledger.all_balances().unwrap()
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

    #[test]
    fn as_of_balance_overflow_is_typed() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for amount in [i128::MAX, 1] {
            let draft = ledger
                .draft(d(6, 15), "as-of overflow boundary")
                .debit(till, Money::new(amount, kes()))
                .credit(revenue, Money::new(amount, kes()));
            ledger.post(draft).unwrap();
        }

        assert_eq!(
            ledger.raw_balances_as_of(till, d(6, 30)),
            Err(BalanceError::Overflow {
                account: till,
                currency: kes(),
            })
        );
    }
}
