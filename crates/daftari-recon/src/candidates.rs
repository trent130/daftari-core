use daftari_core::{AccountId, Date, Posting};
use daftari_store::{Clock, Ledger};

/// Returns every posting against `account` with `from <= value_date <= to`
/// (inclusive at both ends, the same convention used throughout
/// `daftari-store`), in the same `(value_date, seq)` order as
/// `Ledger::postings_for`. This is the candidate set a matcher draws from —
/// it does not itself decide which candidates match a statement line.
pub fn candidate_postings<C: Clock>(
    ledger: &Ledger<C>,
    account: AccountId,
    from: Date,
    to: Date,
) -> Vec<(u64, &Posting)> {
    ledger
        .postings_for(account)
        .into_iter()
        .filter(|(_, posting)| from <= posting.value_date() && posting.value_date() <= to)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::{ChartOfAccounts, Currency, Money, Timestamp};
    use daftari_store::{FixedClock, IdGenerator};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
    }

    fn ledger_with_postings() -> Ledger<FixedClock> {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for day in [1, 10, 15, 20, 30] {
            let draft = ledger
                .draft(d(6, day), "fee")
                .debit(till, Money::new(100, kes()))
                .credit(revenue, Money::new(100, kes()));
            ledger.post(draft).unwrap();
        }
        ledger
    }

    #[test]
    fn the_window_filter_is_inclusive_at_both_ends() {
        let ledger = ledger_with_postings();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let candidates = candidate_postings(&ledger, till, d(6, 10), d(6, 20));
        let dates: Vec<Date> = candidates.iter().map(|(_, p)| p.value_date()).collect();
        assert_eq!(dates, [d(6, 10), d(6, 15), d(6, 20)]);
    }

    #[test]
    fn a_window_touching_no_postings_is_empty() {
        let ledger = ledger_with_postings();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let candidates = candidate_postings(&ledger, till, d(7, 1), d(7, 31));
        assert!(candidates.is_empty());
    }

    #[test]
    fn a_single_day_window_matches_only_that_day() {
        let ledger = ledger_with_postings();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let candidates = candidate_postings(&ledger, till, d(6, 15), d(6, 15));
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].1.value_date(), d(6, 15));
    }
}
