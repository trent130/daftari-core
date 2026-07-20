use daftari_core::{Currency, Direction, Money, MoneyError, Posting};

use crate::line::StatementLine;

/// A side-by-side comparison of a statement's reported total against the
/// corresponding ledger movement over the same window - the "header" a
/// reconciliation report leads with, before any line-by-line matching.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TotalsComparison {
    /// Sum of every statement line's amount, in the statement's own sign
    /// convention.
    pub statement_total: Money,
    /// Sum of every candidate posting's amount, signed positive when the
    /// posting is on `normal_side` and negative otherwise - the same
    /// "increases vs decreases the account" convention `normalize_sign` uses,
    /// so this total is directly comparable to `statement_total`.
    pub ledger_total: Money,
    /// `statement_total − ledger_total`. Zero means the statement and ledger
    /// agree exactly over the window.
    pub discrepancy: Money,
}

/// Computes a [`TotalsComparison`] for `lines` against `postings`, both
/// assumed to already share `currency`. `normal_side` is the reconciled
/// account's normal side, used to sign each posting for comparison against
/// the statement's convention (see `normalize_sign` for the same rule
/// applied per line). Propagates [`MoneyError::CurrencyMismatch`] if any
/// line or posting is not actually in `currency`, and
/// [`MoneyError::Overflow`] on summation overflow.
pub fn compare_totals(
    lines: &[StatementLine],
    postings: &[(u64, &Posting)],
    currency: Currency,
    normal_side: Direction,
) -> Result<TotalsComparison, MoneyError> {
    let mut statement_total = Money::zero(currency);
    for line in lines {
        statement_total = statement_total.add(&line.amount())?;
    }
    let mut ledger_total = Money::zero(currency);
    for (_, posting) in postings {
        let signed = if posting.direction() == normal_side {
            *posting.amount()
        } else {
            Money::new(-posting.amount().minor_units(), posting.amount().currency())
        };
        ledger_total = ledger_total.add(&signed)?;
    }
    let discrepancy = statement_total.sub(&ledger_total)?;
    Ok(TotalsComparison {
        statement_total,
        ledger_total,
        discrepancy,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::StatementLineId;
    use daftari_core::{ChartOfAccounts, Date, EntryId, JournalEntry};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    fn line(id: &str, amount: i128) -> StatementLine {
        StatementLine::new(
            StatementLineId::new(id),
            d(6, 15),
            Money::new(amount, kes()),
            "ref",
            "raw",
        )
    }

    fn posting(direction: Direction, amount: i128) -> Posting {
        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        let till = chart.get_by_code("1010").unwrap().id();
        let revenue = chart.get_by_code("4000").unwrap().id();
        let (debit_acc, credit_acc) = match direction {
            Direction::Debit => (till, revenue),
            Direction::Credit => (revenue, till),
        };
        let entry = JournalEntry::builder(EntryId(1), d(6, 15), "x")
            .debit(debit_acc, Money::new(amount, kes()))
            .credit(credit_acc, Money::new(amount, kes()))
            .build()
            .unwrap();
        let target = if direction == Direction::Debit {
            debit_acc
        } else {
            credit_acc
        };
        entry
            .postings()
            .iter()
            .find(|p| p.account() == target)
            .unwrap()
            .clone()
    }

    #[test]
    fn matching_totals_show_zero_discrepancy() {
        let lines = vec![line("A", 500), line("B", 300)];
        let debit_posting = posting(Direction::Debit, 500);
        let another = posting(Direction::Debit, 300);
        let postings = vec![(0u64, &debit_posting), (1u64, &another)];
        let result = compare_totals(&lines, &postings, kes(), Direction::Debit).unwrap();
        assert_eq!(result.statement_total, Money::new(800, kes()));
        assert_eq!(result.ledger_total, Money::new(800, kes()));
        assert!(result.discrepancy.is_zero());
    }

    #[test]
    fn a_discrepancy_is_reported_not_hidden() {
        let lines = vec![line("A", 500)];
        let debit_posting = posting(Direction::Debit, 450);
        let postings = vec![(0u64, &debit_posting)];
        let result = compare_totals(&lines, &postings, kes(), Direction::Debit).unwrap();
        assert_eq!(result.discrepancy, Money::new(50, kes()));
    }

    #[test]
    fn a_posting_opposite_the_normal_side_subtracts_from_the_ledger_total() {
        let lines = vec![line("A", 200)];
        let credit_posting = posting(Direction::Credit, 300);
        let postings = vec![(0u64, &credit_posting)];
        let result = compare_totals(&lines, &postings, kes(), Direction::Debit).unwrap();
        assert_eq!(result.ledger_total, Money::new(-300, kes()));
        assert_eq!(result.discrepancy, Money::new(500, kes()));
    }

    #[test]
    fn empty_lines_and_postings_compare_as_zero() {
        let result = compare_totals(&[], &[], kes(), Direction::Debit).unwrap();
        assert!(result.statement_total.is_zero());
        assert!(result.ledger_total.is_zero());
        assert!(result.discrepancy.is_zero());
    }
}
