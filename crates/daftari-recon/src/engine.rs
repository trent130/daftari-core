use daftari_core::{AccountId, Date, Direction, Money};
use daftari_store::{Clock, Event, Ledger};

use crate::line::StatementLine;

/// A ledger posting prepared for matching: its amount already re-signed into
/// the reconciled account's own statement-sign convention (see
/// `normalize_sign`'s doc for the underlying rule — this is that same
/// convention applied in the other direction, from ledger to statement), and
/// its parent entry's narration carried alongside it for reference matching.
/// Owned, so it outlives the `Ledger` borrow used to build it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchCandidate {
    /// The log sequence number of the entry the posting belongs to.
    pub seq: u64,
    /// The posting's own value date.
    pub value_date: Date,
    /// The posting's amount, signed to match the statement's own convention
    /// (positive if the posting is on the account's normal side, negative
    /// otherwise).
    pub signed_amount: Money,
    /// The parent journal entry's narration, used for reference matching.
    pub narration: String,
}

/// Builds the candidate set for matching: every posting against `account`
/// with `from <= value_date <= to`, each carrying its statement-signed amount
/// and its entry's narration. Ordered by `(value_date, seq)`, the same order
/// `Ledger::postings_for` uses.
pub fn build_candidates<C: Clock>(
    ledger: &Ledger<C>,
    account: AccountId,
    from: Date,
    to: Date,
    normal_side: Direction,
) -> Vec<MatchCandidate> {
    ledger
        .postings_for(account)
        .into_iter()
        .filter(|(_, posting)| from <= posting.value_date() && posting.value_date() <= to)
        .map(|(seq, posting)| {
            let signed_amount = if posting.direction() == normal_side {
                *posting.amount()
            } else {
                Money::new(-posting.amount().minor_units(), posting.amount().currency())
            };
            let narration = entry_narration(ledger, seq);
            MatchCandidate {
                seq,
                value_date: posting.value_date(),
                signed_amount,
                narration,
            }
        })
        .collect()
}

fn entry_narration<C: Clock>(ledger: &Ledger<C>, seq: u64) -> String {
    ledger
        .log()
        .iter()
        .find(|sequenced| sequenced.seq == seq)
        .map(|sequenced| {
            let Event::EntryPosted { entry, .. } = &sequenced.event;
            entry.narration().to_string()
        })
        .unwrap_or_default()
}

/// Returns every candidate whose amount, date, and narration all agree
/// exactly with `line` — amount compared as signed `Money` (so currency
/// mismatches never match), date by exact equality, and narration by exact
/// string equality against `line.reference()`.
pub fn exact_candidates<'a>(
    line: &StatementLine,
    candidates: &'a [MatchCandidate],
) -> Vec<&'a MatchCandidate> {
    candidates
        .iter()
        .filter(|c| {
            c.signed_amount == line.amount()
                && c.value_date == line.date()
                && c.narration == line.reference()
        })
        .collect()
}

/// Returns every candidate whose amount is within `tolerance` minor units of
/// `line`'s amount, in the same currency — date and narration are not
/// considered here (see `build_candidates`'s date-window filtering and
/// `exact_candidates` for those). A currency mismatch never matches
/// regardless of tolerance, since minor units are only comparable within one
/// currency.
pub fn tolerance_candidates<'a>(
    line: &StatementLine,
    candidates: &'a [MatchCandidate],
    tolerance: i128,
) -> Vec<&'a MatchCandidate> {
    candidates
        .iter()
        .filter(|c| {
            c.signed_amount.currency() == line.amount().currency()
                && (c.signed_amount.minor_units() - line.amount().minor_units()).abs() <= tolerance
        })
        .collect()
}

/// Returns every candidate whose value date is within `window_days` days of
/// `line`'s date in either direction — `line.date().days_between(&candidate)`
/// has absolute value at most `window_days`. A window of `0` requires an
/// exact date match; the boundary day itself (exactly `window_days` away) is
/// included.
pub fn date_window_candidates<'a>(
    line: &StatementLine,
    candidates: &'a [MatchCandidate],
    window_days: i64,
) -> Vec<&'a MatchCandidate> {
    candidates
        .iter()
        .filter(|c| line.date().days_between(&c.value_date).abs() <= window_days)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::StatementLineId;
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

    fn line(id: &str, date: Date, amount: i128, reference: &str) -> StatementLine {
        StatementLine::new(
            StatementLineId::new(id),
            date,
            Money::new(amount, kes()),
            reference,
            "raw",
        )
    }

    fn ledger_with_one_entry() -> (Ledger<FixedClock>, AccountId) {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(d(6, 15), "Consulting fee")
            .debit(till, Money::new(50_000, kes()))
            .credit(revenue, Money::new(50_000, kes()));
        ledger.post(draft).unwrap();
        (ledger, till)
    }

    #[test]
    fn an_exact_hit_matches_on_amount_date_and_reference() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let stmt_line = line("TXN-1", d(6, 15), 50_000, "Consulting fee");
        let hits = exact_candidates(&stmt_line, &candidates);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].seq, 0);
    }

    #[test]
    fn an_amount_mismatch_is_not_an_exact_hit() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let stmt_line = line("TXN-1", d(6, 15), 49_999, "Consulting fee");
        assert!(exact_candidates(&stmt_line, &candidates).is_empty());
    }

    #[test]
    fn a_reference_mismatch_is_not_an_exact_hit() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let stmt_line = line("TXN-1", d(6, 15), 50_000, "Different narration entirely");
        assert!(exact_candidates(&stmt_line, &candidates).is_empty());
    }

    #[test]
    fn an_amount_within_tolerance_matches() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        // Posted amount is 50,000; statement says 49,998, tolerance is 5.
        let stmt_line = line("TXN-1", d(6, 15), 49_998, "whatever");
        let hits = tolerance_candidates(&stmt_line, &candidates, 5);
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn an_amount_just_outside_tolerance_does_not_match() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        // Off by 6, tolerance is 5.
        let stmt_line = line("TXN-1", d(6, 15), 49_994, "whatever");
        assert!(tolerance_candidates(&stmt_line, &candidates, 5).is_empty());
    }

    #[test]
    fn a_currency_mismatch_never_matches_regardless_of_tolerance() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let usd = Currency::new("USD", 2).unwrap();
        let stmt_line = StatementLine::new(
            StatementLineId::new("TXN-1"),
            d(6, 15),
            Money::new(50_000, usd),
            "whatever",
            "raw",
        );
        // Even with an enormous tolerance, different currencies never match.
        assert!(tolerance_candidates(&stmt_line, &candidates, 1_000_000).is_empty());
    }

    #[test]
    fn a_candidate_inside_the_window_matches() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        // Posted on the 15th; statement line dated the 17th, window ±3 days.
        let stmt_line = line("TXN-1", d(6, 17), 50_000, "whatever");
        let hits = date_window_candidates(&stmt_line, &candidates, 3);
        assert_eq!(hits.len(), 1);
    }

    #[test]
    fn a_candidate_exactly_on_the_window_edge_is_included() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        // Posted on the 15th; statement dated the 18th, window exactly ±3.
        let stmt_line = line("TXN-1", d(6, 18), 50_000, "whatever");
        assert_eq!(date_window_candidates(&stmt_line, &candidates, 3).len(), 1);
    }

    #[test]
    fn a_candidate_outside_the_window_is_excluded() {
        let (ledger, till) = ledger_with_one_entry();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        // Posted on the 15th; statement dated the 19th, window ±3 excludes it.
        let stmt_line = line("TXN-1", d(6, 19), 50_000, "whatever");
        assert!(date_window_candidates(&stmt_line, &candidates, 3).is_empty());
    }
}
