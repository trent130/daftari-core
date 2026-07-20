use serde::Serialize;

use daftari_core::{Date, Money};

use crate::line::StatementLineId;

/// A minimal, owned reference to a matched posting: just enough to describe
/// what was matched without borrowing from the ledger, so a [`Match`] can
/// outlive the `Ledger` it was built from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct PostingRef {
    /// The log sequence number of the entry the posting belongs to.
    pub seq: u64,
    /// The posting's own value date.
    pub value_date: Date,
    /// The posting's amount.
    pub amount: Money,
}

/// How a [`Match`] was established.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum MatchKind {
    /// Amount, date, and reference all agreed exactly.
    Exact,
    /// The amount agreed within a configured tolerance rather than exactly.
    Tolerance,
    /// Several postings together summed to one statement line.
    Grouped,
}

/// One statement line matched to one or more ledger postings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Match {
    /// The matched statement line's id.
    pub statement_line: StatementLineId,
    /// The posting(s) matched to it - more than one only for
    /// [`MatchKind::Grouped`].
    pub postings: Vec<PostingRef>,
    /// How the match was established.
    pub kind: MatchKind,
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::Currency;

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn posting_ref(seq: u64, amount: i128) -> PostingRef {
        PostingRef {
            seq,
            value_date: Date::new(2024, 6, 15).unwrap(),
            amount: Money::new(amount, kes()),
        }
    }

    #[test]
    fn an_exact_match_can_be_constructed() {
        let m = Match {
            statement_line: StatementLineId::new("TXN-1"),
            postings: vec![posting_ref(0, 500)],
            kind: MatchKind::Exact,
        };
        assert_eq!(m.kind, MatchKind::Exact);
        assert_eq!(m.postings.len(), 1);
    }

    #[test]
    fn a_tolerance_match_can_be_constructed() {
        let m = Match {
            statement_line: StatementLineId::new("TXN-2"),
            postings: vec![posting_ref(1, 498)],
            kind: MatchKind::Tolerance,
        };
        assert_eq!(m.kind, MatchKind::Tolerance);
    }

    #[test]
    fn a_grouped_match_can_hold_several_postings() {
        let m = Match {
            statement_line: StatementLineId::new("TXN-3"),
            postings: vec![posting_ref(2, 300), posting_ref(3, 200)],
            kind: MatchKind::Grouped,
        };
        assert_eq!(m.kind, MatchKind::Grouped);
        assert_eq!(m.postings.len(), 2);
    }
}
