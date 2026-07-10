use std::collections::BTreeSet;

use crate::engine::{
    date_window_candidates, exact_candidates, group_candidates, pick_best, tolerance_candidates,
    MatchCandidate,
};
use crate::line::StatementLine;
use crate::match_result::{Match, MatchKind, PostingRef};

/// Tunable parameters for a reconciliation run.
#[derive(Debug, Clone, Copy)]
pub struct MatchConfig {
    /// Maximum minor-unit difference accepted by a tolerance match.
    pub tolerance: i128,
    /// Maximum days (either direction) between a statement line's date and a
    /// candidate's value date.
    pub window_days: i64,
    /// Maximum number of postings a many-to-one group may combine.
    pub max_group_size: usize,
}

/// Attempts to match `line` against `candidates`, skipping any candidate
/// whose `seq` is already in `used`. Tries, in order: an exact match, then a
/// tolerance match, then a many-to-one group — all restricted to candidates
/// within `config.window_days` of `line`'s date first. On success, the
/// consumed candidates' sequence numbers are inserted into `used` so a later
/// call with the same `used` set never reuses them.
pub fn match_line(
    line: &StatementLine,
    candidates: &[MatchCandidate],
    used: &mut BTreeSet<u64>,
    config: &MatchConfig,
) -> Option<Match> {
    let available: Vec<MatchCandidate> = candidates
        .iter()
        .filter(|c| !used.contains(&c.seq))
        .cloned()
        .collect();
    let windowed = date_window_candidates(line, &available, config.window_days);
    let windowed: Vec<MatchCandidate> = windowed.into_iter().cloned().collect();

    if let Some(hit) = pick_best(
        &exact_candidates(line, &windowed)
            .into_iter()
            .collect::<Vec<_>>(),
    ) {
        return finalize(vec![hit.clone()], used, MatchKind::Exact, line);
    }
    if let Some(hit) = pick_best(
        &tolerance_candidates(line, &windowed, config.tolerance)
            .into_iter()
            .collect::<Vec<_>>(),
    ) {
        return finalize(vec![hit.clone()], used, MatchKind::Tolerance, line);
    }
    if let Some(group) = group_candidates(line, &windowed, config.max_group_size) {
        let owned: Vec<MatchCandidate> = group.into_iter().cloned().collect();
        return finalize(owned, used, MatchKind::Grouped, line);
    }
    None
}

fn finalize(
    group: Vec<MatchCandidate>,
    used: &mut BTreeSet<u64>,
    kind: MatchKind,
    line: &StatementLine,
) -> Option<Match> {
    for candidate in &group {
        used.insert(candidate.seq);
    }
    let postings = group
        .into_iter()
        .map(|c| PostingRef {
            seq: c.seq,
            value_date: c.value_date,
            amount: c.signed_amount,
        })
        .collect();
    Some(Match {
        statement_line: line.id().clone(),
        postings,
        kind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::build_candidates;
    use crate::line::StatementLineId;
    use daftari_core::{AccountId, ChartOfAccounts, Currency, Date, Direction, Money, Timestamp};
    use daftari_store::{FixedClock, IdGenerator, Ledger};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
    }

    fn line(id: &str, amount: i128, reference: &str) -> StatementLine {
        StatementLine::new(
            StatementLineId::new(id),
            d(6, 15),
            Money::new(amount, kes()),
            reference,
            "raw",
        )
    }

    fn config() -> MatchConfig {
        MatchConfig {
            tolerance: 5,
            window_days: 2,
            max_group_size: 3,
        }
    }

    fn ledger_with_one_posting() -> (Ledger<FixedClock>, AccountId) {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        (ledger, till)
    }

    #[test]
    fn a_second_line_cannot_reuse_a_consumed_posting() {
        let (ledger, till) = ledger_with_one_posting();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let mut used = BTreeSet::new();

        let first_line = line("TXN-1", 500, "fee");
        let first = match_line(&first_line, &candidates, &mut used, &config());
        assert!(first.is_some());
        assert!(used.contains(&0));

        // A second line asking for the same amount has nothing left to match.
        let second_line = line("TXN-2", 500, "fee");
        let second = match_line(&second_line, &candidates, &mut used, &config());
        assert!(second.is_none());
    }

    #[test]
    fn matching_a_line_marks_its_posting_used() {
        let (ledger, till) = ledger_with_one_posting();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let mut used = BTreeSet::new();
        let stmt_line = line("TXN-1", 500, "fee");
        let result = match_line(&stmt_line, &candidates, &mut used, &config()).unwrap();
        assert_eq!(result.postings.len(), 1);
        assert_eq!(used.len(), 1);
        assert!(used.contains(&result.postings[0].seq));
    }
}
