use daftari_core::{AccountId, Currency};

use crate::line::StatementLine;

/// A full external statement for one ledger account: every line the source
/// reported, in the order the source gave them.
///
/// Order is preserved deliberately — some sources imply meaning by sequence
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
    fn a_statement_with_no_lines_is_valid() {
        let statement = Statement::new(AccountId(1), kes(), Vec::new());
        assert!(statement.lines().is_empty());
    }
}
