use serde::Deserialize;
use thiserror::Error;

use daftari_core::{AccountId, Currency, Date, Money};

use crate::line::{StatementLine, StatementLineId};

/// Error produced when loading a [`Statement`] from a fixture.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum LoadError {
    /// The fixture was not valid JSON, or not in the expected shape.
    #[error("malformed statement fixture: {0}")]
    Malformed(String),
}

/// A full external statement for one ledger account: every line the source
/// reported, in the order the source gave them.
///
/// Order is preserved deliberately - some sources imply meaning by sequence
/// (running balance reconciliation, duplicate detection by position), so
/// `Statement` does not re-sort lines the way `daftari-store` sorts postings.
/// Callers that want date order can sort the borrowed slice themselves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    account: AccountId,
    currency: Currency,
    lines: Vec<StatementLine>,
}

impl Statement {
    /// Builds a statement for `account`, denominated in `currency`, from
    /// `lines` in the order given.
    pub fn new(account: AccountId, currency: Currency, lines: Vec<StatementLine>) -> Self {
        Self {
            account,
            currency,
            lines,
        }
    }

    /// Returns the ledger account this statement is for.
    pub fn account(&self) -> AccountId {
        self.account
    }

    /// Returns the statement's currency.
    pub fn currency(&self) -> Currency {
        self.currency
    }

    /// Returns every line, in source order.
    pub fn lines(&self) -> &[StatementLine] {
        &self.lines
    }

    /// Loads a statement from a JSON fixture: an object with `account`,
    /// `currency`, and a `lines` array, each line an object with `id`,
    /// `date`, `amount` (minor units, in the statement's own currency and
    /// sign convention), `reference`, and `raw`. Lines load in file order,
    /// matching `Statement`'s own order-preservation. A malformed fixture -
    /// invalid JSON, a missing field, or a line whose amount isn't an
    /// integer - is rejected as [`LoadError::Malformed`] with no partial
    /// statement returned.
    pub fn from_json(json: &str) -> Result<Self, LoadError> {
        let repr: StatementRepr =
            serde_json::from_str(json).map_err(|e| LoadError::Malformed(e.to_string()))?;
        let currency = repr.currency;
        let lines = repr
            .lines
            .into_iter()
            .map(|line| {
                StatementLine::new(
                    line.id,
                    line.date,
                    Money::new(line.amount, currency),
                    line.reference,
                    line.raw,
                )
            })
            .collect();
        Ok(Self {
            account: repr.account,
            currency,
            lines,
        }
        .deduplicated())
    }

    /// Drops every line whose id repeats one already seen, keeping only the
    /// first occurrence of each id and preserving the original relative order
    /// of the lines that remain. Called automatically by
    /// [`Statement::from_json`], so an imported statement is always
    /// deduplicated; exposed separately for statements built by hand via
    /// [`Statement::new`].
    pub fn deduplicated(mut self) -> Self {
        let mut seen = std::collections::BTreeSet::new();
        self.lines.retain(|line| seen.insert(line.id().clone()));
        self
    }
}

#[derive(Deserialize)]
struct StatementRepr {
    account: AccountId,
    currency: Currency,
    lines: Vec<StatementLineRepr>,
}

#[derive(Deserialize)]
struct StatementLineRepr {
    id: StatementLineId,
    date: Date,
    amount: i128,
    reference: String,
    raw: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::StatementLineId;
    use daftari_core::{Date, Money};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn line(id: &str, amount: i128) -> StatementLine {
        StatementLine::new(
            StatementLineId::new(id),
            Date::new(2024, 6, 15).unwrap(),
            Money::new(amount, kes()),
            "ref",
            "raw",
        )
    }

    #[test]
    fn a_statement_can_be_constructed_and_its_fields_read_back() {
        let statement = Statement::new(AccountId(1), kes(), vec![line("A", 100), line("B", 200)]);
        assert_eq!(statement.account(), AccountId(1));
        assert_eq!(statement.currency(), kes());
        assert_eq!(statement.lines().len(), 2);
    }

    #[test]
    fn lines_preserve_source_order_not_sorted_order() {
        // Deliberately out of any natural order (by id or amount).
        let statement = Statement::new(
            AccountId(1),
            kes(),
            vec![line("C", 300), line("A", 100), line("B", 200)],
        );
        let ids: Vec<&str> = statement.lines().iter().map(|l| l.id().as_str()).collect();
        assert_eq!(ids, ["C", "A", "B"]);
    }

    #[test]
    fn a_statement_loads_from_a_valid_fixture() {
        let json = include_str!("../../../fixtures/statement.json");
        let statement = Statement::from_json(json).unwrap();
        assert_eq!(statement.account(), AccountId(2));
        assert_eq!(statement.currency(), kes());
        assert_eq!(statement.lines().len(), 3);
        assert_eq!(statement.lines()[0].id().as_str(), "TXN-001");
    }

    #[test]
    fn a_malformed_fixture_is_rejected() {
        assert!(matches!(
            Statement::from_json("not json"),
            Err(LoadError::Malformed(_))
        ));
        // Missing required field "reference" on the single line.
        let json = r#"{"account": 1, "currency": {"code": "KES", "exponent": 2},
            "lines": [{"id": "A", "date": "2024-06-15", "amount": 100, "raw": "x"}]}"#;
        assert!(matches!(
            Statement::from_json(json),
            Err(LoadError::Malformed(_))
        ));
    }

    #[test]
    fn a_repeated_id_is_dropped_keeping_the_first_occurrence() {
        let statement = Statement::new(
            AccountId(1),
            kes(),
            vec![line("A", 100), line("B", 200), line("A", 999)],
        )
        .deduplicated();
        let ids: Vec<&str> = statement.lines().iter().map(|l| l.id().as_str()).collect();
        assert_eq!(ids, ["A", "B"]);
        // The kept "A" is the first occurrence's amount, not the duplicate's.
        assert_eq!(statement.lines()[0].amount(), Money::new(100, kes()));
    }

    #[test]
    fn distinct_ids_are_all_kept_in_original_order() {
        let statement = Statement::new(
            AccountId(1),
            kes(),
            vec![line("C", 300), line("A", 100), line("B", 200)],
        )
        .deduplicated();
        let ids: Vec<&str> = statement.lines().iter().map(|l| l.id().as_str()).collect();
        assert_eq!(ids, ["C", "A", "B"]);
    }

    #[test]
    fn loading_from_json_deduplicates_automatically() {
        let json = r#"{"account": 2, "currency": {"code": "KES", "exponent": 2},
            "lines": [
                {"id": "X", "date": "2024-06-01", "amount": 100, "reference": "r1", "raw": "raw1"},
                {"id": "X", "date": "2024-06-02", "amount": 200, "reference": "r2", "raw": "raw2"}
            ]}"#;
        let statement = Statement::from_json(json).unwrap();
        assert_eq!(statement.lines().len(), 1);
        assert_eq!(statement.lines()[0].reference(), "r1");
    }

    #[test]
    fn a_statement_with_no_lines_is_valid() {
        let statement = Statement::new(AccountId(1), kes(), Vec::new());
        assert!(statement.lines().is_empty());
    }
}
