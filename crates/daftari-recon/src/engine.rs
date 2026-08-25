use daftari_core::{AccountId, Date, Direction, Money};
use daftari_store::{Clock, Event, Ledger};

use crate::line::StatementLine;
use crate::statement::Statement;

/// A ledger posting prepared for matching: its amount already re-signed into
/// the reconciled account's own statement-sign convention (see
/// `normalize_sign`'s doc for the underlying rule - this is that same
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

/// Builds candidates that fall within `window_days` of at least one line in
/// `statement`. This is the statement-aware counterpart to
/// [`build_candidates`], used when a caller needs to gather postings before
/// the per-line matching pass. A negative window produces no candidates.
pub fn build_candidates_for_statement<C: Clock>(
    ledger: &Ledger<C>,
    account: AccountId,
    statement: &Statement,
    window_days: i64,
    normal_side: Direction,
) -> Vec<MatchCandidate> {
    if window_days < 0 {
        return Vec::new();
    }
    let maximum_distance = window_days as u64;
    ledger
        .postings_for(account)
        .into_iter()
        .filter(|(_, posting)| {
            statement.lines().iter().any(|line| {
                line.date()
                    .days_between(&posting.value_date())
                    .unsigned_abs()
                    <= maximum_distance
            })
        })
        .map(|(seq, posting)| {
            let signed_amount = if posting.direction() == normal_side {
                *posting.amount()
            } else {
                Money::new(-posting.amount().minor_units(), posting.amount().currency())
            };
            MatchCandidate {
                seq,
                value_date: posting.value_date(),
                signed_amount,
                narration: entry_narration(ledger, seq),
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
/// exactly with `line` - amount compared as signed `Money` (so currency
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
/// `line`'s amount, in the same currency - date and narration are not
/// considered here (see `build_candidates`'s date-window filtering and
/// `exact_candidates` for those). A currency mismatch never matches
/// regardless of tolerance, since minor units are only comparable within one
/// currency.
pub fn tolerance_candidates<'a>(
    line: &StatementLine,
    candidates: &'a [MatchCandidate],
    tolerance: i128,
) -> Vec<&'a MatchCandidate> {
    if tolerance < 0 {
        return Vec::new();
    }
    let tolerance = tolerance as u128;
    candidates
        .iter()
        .filter(|c| {
            c.signed_amount.currency() == line.amount().currency()
                && c.signed_amount
                    .minor_units()
                    .abs_diff(line.amount().minor_units())
                    <= tolerance
        })
        .collect()
}

/// Returns every candidate whose value date is within `window_days` days of
/// `line`'s date in either direction - `line.date().days_between(&candidate)`
/// has absolute value at most `window_days`. A window of `0` requires an
/// exact date match; the boundary day itself (exactly `window_days` away) is
/// included.
pub fn date_window_candidates<'a>(
    line: &StatementLine,
    candidates: &'a [MatchCandidate],
    window_days: i64,
) -> Vec<&'a MatchCandidate> {
    if window_days < 0 {
        return Vec::new();
    }
    let window_days = window_days as u64;
    candidates
        .iter()
        .filter(|c| line.date().days_between(&c.value_date).unsigned_abs() <= window_days)
        .collect()
}

/// Searches for a group of candidates whose signed amounts sum exactly to
/// `line`'s amount - the "many-to-one" case where several postings together
/// account for one statement line (e.g. several small deposits the bank
/// batches into one settlement line, split the other way).
///
/// Searches group sizes `2..=max_group_size` in increasing order, and within
/// each size, combinations in ascending-seq order - so the result is
/// deterministic: the smallest, earliest-sequenced qualifying group is
/// returned. `max_group_size` bounds the search deliberately (subset-sum is
/// combinatorial); a real match spanning more postings than the cap won't be
/// found, and this returns `None` rather than searching indefinitely. A
/// currency mismatch is filtered out before searching, same as
/// `tolerance_candidates`.
pub fn group_candidates<'a>(
    line: &StatementLine,
    candidates: &'a [MatchCandidate],
    max_group_size: usize,
) -> Option<Vec<&'a MatchCandidate>> {
    let mut pool: Vec<&MatchCandidate> = candidates
        .iter()
        .filter(|c| c.signed_amount.currency() == line.amount().currency())
        .collect();
    pool.sort_by_key(|c| c.seq);
    let target = line.amount().minor_units();

    for size in 2..=max_group_size.min(pool.len()) {
        if let Some(group) = find_combination_summing_to(&pool, size, target) {
            return Some(group);
        }
    }
    None
}

/// Recursively searches combinations of exactly `size` items from `pool`, in
/// index order, for one whose minor units sum to `target`.
fn find_combination_summing_to<'a>(
    pool: &[&'a MatchCandidate],
    size: usize,
    target: i128,
) -> Option<Vec<&'a MatchCandidate>> {
    fn recurse<'a>(
        pool: &[&'a MatchCandidate],
        start: usize,
        remaining: usize,
        running: i128,
        target: i128,
        chosen: &mut Vec<&'a MatchCandidate>,
    ) -> Option<Vec<&'a MatchCandidate>> {
        if remaining == 0 {
            return (running == target).then(|| chosen.clone());
        }
        for i in start..pool.len() {
            if let Some(next) = running.checked_add(pool[i].signed_amount.minor_units()) {
                chosen.push(pool[i]);
                if let Some(found) = recurse(pool, i + 1, remaining - 1, next, target, chosen) {
                    return Some(found);
                }
                chosen.pop();
            }
        }
        None
    }
    recurse(pool, 0, size, 0, target, &mut Vec::new())
}

/// Deterministically picks one candidate from a set that all qualify for the
/// same statement line (however they qualified - exact, tolerance, or as a
/// same-sized alternative grouping): the one with the lowest sequence number.
/// Because this compares `seq` rather than trusting caller-provided order,
/// the result does not depend on what order `qualifying` was built in -
/// shuffling the input yields the same pick.
pub fn pick_best<'a>(qualifying: &[&'a MatchCandidate]) -> Option<&'a MatchCandidate> {
    qualifying.iter().min_by_key(|c| c.seq).copied()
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

    #[test]
    fn statement_candidate_gathering_honours_the_date_window() {
        let (ledger, till) = ledger_with_one_entry();
        let statement = Statement::from_json(
            r#"{
                "account": 1,
                "currency": {"code": "KES", "exponent": 2},
                "lines": [{
                    "id": "TXN-1", "date": "2024-06-16", "amount": 50000,
                    "reference": "Consulting fee", "raw": "raw"
                }]
            }"#,
        )
        .unwrap();

        assert!(
            build_candidates_for_statement(&ledger, till, &statement, 0, Direction::Debit)
                .is_empty()
        );
        assert_eq!(
            build_candidates_for_statement(&ledger, till, &statement, 1, Direction::Debit).len(),
            1
        );
    }

    #[test]
    fn extreme_amount_difference_does_not_overflow() {
        let stmt_line = line("TXN-1", d(6, 15), i128::MIN, "extreme");
        let candidates = vec![MatchCandidate {
            seq: 0,
            value_date: d(6, 15),
            signed_amount: Money::new(i128::MAX, kes()),
            narration: "extreme".to_string(),
        }];
        assert!(tolerance_candidates(&stmt_line, &candidates, i128::MAX).is_empty());
    }

    fn ledger_with_two_entries() -> (Ledger<FixedClock>, AccountId) {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for amount in [300, 200] {
            let draft = ledger
                .draft(d(6, 15), "partial settlement")
                .debit(till, Money::new(amount, kes()))
                .credit(revenue, Money::new(amount, kes()));
            ledger.post(draft).unwrap();
        }
        (ledger, till)
    }

    #[test]
    fn two_postings_summing_to_the_line_form_a_group() {
        let (ledger, till) = ledger_with_two_entries();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        // 300 + 200 = 500, the batched settlement line.
        let stmt_line = line("TXN-1", d(6, 15), 500, "batch");
        let group = group_candidates(&stmt_line, &candidates, 4).unwrap();
        assert_eq!(group.len(), 2);
        let total: i128 = group.iter().map(|c| c.signed_amount.minor_units()).sum();
        assert_eq!(total, 500);
    }

    #[test]
    fn a_partial_group_that_does_not_sum_exactly_is_no_match() {
        let (ledger, till) = ledger_with_two_entries();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        // 300 + 200 = 500, not 499 or 501 - no subset sums to these.
        let stmt_line = line("TXN-1", d(6, 15), 499, "batch");
        assert!(group_candidates(&stmt_line, &candidates, 4).is_none());
    }

    #[test]
    fn overflowing_group_sum_is_skipped() {
        let stmt_line = line("TXN-1", d(6, 15), i128::MIN, "batch");
        let candidates = vec![
            MatchCandidate {
                seq: 0,
                value_date: d(6, 15),
                signed_amount: Money::new(i128::MAX, kes()),
                narration: "batch".to_string(),
            },
            MatchCandidate {
                seq: 1,
                value_date: d(6, 15),
                signed_amount: Money::new(1, kes()),
                narration: "batch".to_string(),
            },
        ];
        assert!(group_candidates(&stmt_line, &candidates, 2).is_none());
    }

    #[test]
    fn pick_best_chooses_the_lowest_sequence_number() {
        let (ledger, till) = ledger_with_two_entries();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let refs: Vec<&MatchCandidate> = candidates.iter().collect();
        let picked = pick_best(&refs).unwrap();
        assert_eq!(picked.seq, 0);
    }

    #[test]
    fn pick_best_is_independent_of_input_order() {
        let (ledger, till) = ledger_with_two_entries();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let forward: Vec<&MatchCandidate> = candidates.iter().collect();
        let mut backward = forward.clone();
        backward.reverse();
        assert_eq!(pick_best(&forward), pick_best(&backward));
        assert_eq!(pick_best(&forward).unwrap().seq, 0);
    }
}
