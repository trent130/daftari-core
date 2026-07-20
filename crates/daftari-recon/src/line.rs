use serde::{Deserialize, Serialize};

use daftari_core::{Date, Money};

/// Opaque identifier for a statement line, as assigned by the external source
/// (a bank reference number, not one daftari generates). Strings, not a
/// counter: real statement ids are bank-assigned and not guaranteed to look
/// like sequential integers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct StatementLineId(pub String);

impl StatementLineId {
    /// Wraps an id string.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// Returns the id as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// One line from an external bank or provider statement, before any sign or
/// currency normalisation against the ledger.
///
/// `amount` carries the bank's own sign convention as reported - this type
/// does not interpret it; see the recon crate's normalisation step for
/// translating a bank's credit/debit convention into the ledger's own debit
/// and credit directions. `raw` preserves the original line text (or
/// whatever representation the source provided) for audit trails, distinct
/// from `reference`, which is the specific field used for matching against
/// ledger entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementLine {
    id: StatementLineId,
    date: Date,
    amount: Money,
    reference: String,
    raw: String,
}

impl StatementLine {
    /// Builds a statement line as reported by the source, with no
    /// normalisation applied.
    pub fn new(
        id: StatementLineId,
        date: Date,
        amount: Money,
        reference: impl Into<String>,
        raw: impl Into<String>,
    ) -> Self {
        Self {
            id,
            date,
            amount,
            reference: reference.into(),
            raw: raw.into(),
        }
    }

    /// Returns the line's id.
    pub fn id(&self) -> &StatementLineId {
        &self.id
    }

    /// Returns the line's date as reported by the source.
    pub fn date(&self) -> Date {
        self.date
    }

    /// Returns the line's amount, in the source's own sign convention.
    pub fn amount(&self) -> Money {
        self.amount
    }

    /// Returns the matching-relevant reference text.
    pub fn reference(&self) -> &str {
        &self.reference
    }

    /// Returns the original raw line text.
    pub fn raw(&self) -> &str {
        &self.raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daftari_core::Currency;

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    #[test]
    fn a_line_can_be_constructed_and_its_fields_read_back() {
        let line = StatementLine::new(
            StatementLineId::new("TXN-001"),
            d(6, 15),
            Money::new(50_000, kes()),
            "Payment from Acme Ltd",
            "15/06/2024 CR 500.00 Payment from Acme Ltd",
        );
        assert_eq!(line.id(), &StatementLineId::new("TXN-001"));
        assert_eq!(line.date(), d(6, 15));
        assert_eq!(line.amount(), Money::new(50_000, kes()));
        assert_eq!(line.reference(), "Payment from Acme Ltd");
        assert_eq!(line.raw(), "15/06/2024 CR 500.00 Payment from Acme Ltd");
    }

    #[test]
    fn a_negative_amount_is_preserved_as_reported() {
        // Statement lines carry the source's own sign; a withdrawal might be
        // reported as negative before any normalisation.
        let line = StatementLine::new(
            StatementLineId::new("TXN-002"),
            d(6, 16),
            Money::new(-2_000, kes()),
            "ATM withdrawal",
            "16/06/2024 DR 20.00",
        );
        assert_eq!(line.amount(), Money::new(-2_000, kes()));
    }

    #[test]
    fn ids_compare_by_exact_string_equality() {
        assert_eq!(StatementLineId::new("A"), StatementLineId::new("A"));
        assert_ne!(StatementLineId::new("A"), StatementLineId::new("a"));
    }
}
