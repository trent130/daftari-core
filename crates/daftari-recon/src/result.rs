use std::collections::BTreeSet;

use serde::Serialize;

use crate::engine::MatchCandidate;
use crate::line::{StatementLine, StatementLineId};
use crate::match_result::{Match, PostingRef};
use crate::run::{match_line, MatchConfig};

/// The outcome of reconciling a full statement against a candidate posting
/// set: every line successfully matched, every statement line that wasn't,
/// and every candidate posting that wasn't claimed by any match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReconResult {
    /// Every successful match, in the order lines were processed (see
    /// [`reconcile`] for the processing order).
    pub matched: Vec<Match>,
    /// Ids of statement lines that matched nothing.
    pub unmatched_statement: Vec<StatementLineId>,
    /// Postings that no match claimed.
    pub unmatched_ledger: Vec<PostingRef>,
}

/// Reconciles every line in `lines` against `candidates`, using `config` for
/// tolerance, date window, and grouping limits.
///
/// **Processing order is canonical, not input order:** lines are always
/// tried in ascending `StatementLineId` order regardless of the order given
/// in `lines`, and candidate selection within a line is already
/// order-independent via `pick_best`'s seq-based tie-break. This is what
/// makes the result depend only on the statement and ledger data, not on
/// how a caller happened to hand them in — shuffling `lines` (or the order
/// `candidates` were built in) produces an identical `ReconResult`.
///
/// ```
/// use daftari_core::{ChartOfAccounts, Currency, Date, Direction, Money, Timestamp};
/// use daftari_recon::{build_candidates, reconcile, MatchConfig, StatementLine, StatementLineId};
/// use daftari_store::{FixedClock, IdGenerator, Ledger};
///
/// # let chart_json = r#"[
/// #   {"id": 10, "code": "1010", "name": "Cash", "type": "asset"},
/// #   {"id": 40, "code": "4000", "name": "Revenue", "type": "revenue"}
/// # ]"#;
/// let chart = ChartOfAccounts::from_json(chart_json).unwrap();
/// let mut ledger = Ledger::new(chart, FixedClock(Timestamp(0)), IdGenerator::new(1));
/// let till = ledger.chart().get_by_code("1010").unwrap().id();
/// let revenue = ledger.chart().get_by_code("4000").unwrap().id();
/// let kes = Currency::new("KES", 2).unwrap();
///
/// let draft = ledger
///     .draft(Date::new(2024, 6, 15).unwrap(), "consulting fee")
///     .debit(till, Money::new(50_000, kes))
///     .credit(revenue, Money::new(50_000, kes));
/// ledger.post(draft).unwrap();
///
/// let candidates = build_candidates(
///     &ledger,
///     till,
///     Date::new(2024, 6, 1).unwrap(),
///     Date::new(2024, 6, 30).unwrap(),
///     Direction::Debit,
/// );
/// let lines = vec![StatementLine::new(
///     StatementLineId::new("TXN-1"),
///     Date::new(2024, 6, 15).unwrap(),
///     Money::new(50_000, kes),
///     "consulting fee",
///     "raw line text",
/// )];
/// let config = MatchConfig { tolerance: 0, window_days: 0, max_group_size: 2 };
/// let result = reconcile(&lines, &candidates, &config);
/// assert_eq!(result.matched.len(), 1);
/// assert!(result.unmatched_statement.is_empty());
/// assert!(result.unmatched_ledger.is_empty());
/// ```
pub fn reconcile(
    lines: &[StatementLine],
    candidates: &[MatchCandidate],
    config: &MatchConfig,
) -> ReconResult {
    let mut ordered: Vec<&StatementLine> = lines.iter().collect();
    ordered.sort_by(|a, b| a.id().cmp(b.id()));

    let mut used = BTreeSet::new();
    let mut matched = Vec::new();
    let mut unmatched_statement = Vec::new();

    for line in ordered {
        match match_line(line, candidates, &mut used, config) {
            Some(m) => matched.push(m),
            None => unmatched_statement.push(line.id().clone()),
        }
    }

    let mut unmatched_ledger: Vec<PostingRef> = candidates
        .iter()
        .filter(|c| !used.contains(&c.seq))
        .map(|c| PostingRef {
            seq: c.seq,
            value_date: c.value_date,
            amount: c.signed_amount,
        })
        .collect();
    unmatched_ledger.sort_by_key(|p| p.seq);

    ReconResult {
        matched,
        unmatched_statement,
        unmatched_ledger,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::build_candidates;
    use crate::line::StatementLineId;
    use daftari_core::{ChartOfAccounts, Currency, Date, Direction, Money, Timestamp};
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

    fn config() -> MatchConfig {
        MatchConfig {
            tolerance: 0,
            window_days: 0,
            max_group_size: 3,
        }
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

    #[test]
    fn every_line_matched_leaves_both_unmatched_lists_empty() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let lines = vec![line("TXN-1", 500, "fee")];

        let result = reconcile(&lines, &candidates, &config());
        assert_eq!(result.matched.len(), 1);
        assert!(result.unmatched_statement.is_empty());
        assert!(result.unmatched_ledger.is_empty());
    }

    #[test]
    fn partial_matches_are_reported_on_both_sides() {
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        // Only one posting exists; two statement lines are presented.
        let draft = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        // A second posting the statement never references.
        let orphan = ledger
            .draft(d(6, 16), "unexplained")
            .debit(till, Money::new(999, kes()))
            .credit(revenue, Money::new(999, kes()));
        ledger.post(orphan).unwrap();

        let candidates = build_candidates(&ledger, till, d(6, 1), d(6, 30), Direction::Debit);
        let lines = vec![line("TXN-1", 500, "fee"), line("TXN-2", 12_345, "ghost")];

        let result = reconcile(&lines, &candidates, &config());
        assert_eq!(result.matched.len(), 1);
        assert_eq!(
            result.unmatched_statement,
            vec![StatementLineId::new("TXN-2")]
        );
        assert_eq!(result.unmatched_ledger.len(), 1);
        assert_eq!(result.unmatched_ledger[0].seq, 1);
    }
}
