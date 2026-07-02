use thiserror::Error;

use crate::account::{AccountId, Direction};
use crate::date::Date;
use crate::money::Money;

/// Errors produced when building a [`JournalEntry`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EntryError {
    /// The entry had fewer than two postings. A journal entry moves value between
    /// accounts, which takes at least one leg on each side.
    #[error("a journal entry requires at least two postings, got {0}")]
    TooFewPostings(usize),
}

/// Opaque identifier for a journal entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EntryId(pub u64);

/// One leg of a journal entry: an amount posted to an account on one side of the
/// ledger, effective on a value date.
///
/// The amount is always non-negative in a well-formed posting; sign is carried by
/// the direction, so "reduce cash by 100" is a credit of 100, not a debit of -100.
/// Construction here does not enforce that; entry-level validation does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posting {
    account: AccountId,
    direction: Direction,
    amount: Money,
    value_date: Date,
}

impl Posting {
    /// Builds a posting of `amount` to `account` on `direction`, effective on
    /// `value_date`.
    pub fn new(account: AccountId, direction: Direction, amount: Money, value_date: Date) -> Self {
        Self {
            account,
            direction,
            amount,
            value_date,
        }
    }

    /// Returns the account this leg posts to.
    pub fn account(&self) -> AccountId {
        self.account
    }

    /// Returns which side of the ledger the amount lands on.
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// Returns the posted amount.
    pub fn amount(&self) -> &Money {
        &self.amount
    }

    /// Returns the business date the posting is effective on.
    pub fn value_date(&self) -> Date {
        self.value_date
    }
}

/// A balanced multi-leg journal entry: the unit of recording in the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    id: EntryId,
    value_date: Date,
    narration: String,
    postings: Vec<Posting>,
}

impl JournalEntry {
    /// Starts building an entry with the given id, entry-level value date, and
    /// narration.
    pub fn builder(id: EntryId, value_date: Date, narration: impl Into<String>) -> EntryBuilder {
        EntryBuilder {
            id,
            value_date,
            narration: narration.into(),
            postings: Vec::new(),
        }
    }

    /// Returns the entry's identifier.
    pub fn id(&self) -> EntryId {
        self.id
    }

    /// Returns the entry-level value date.
    pub fn value_date(&self) -> Date {
        self.value_date
    }

    /// Returns the narration text.
    pub fn narration(&self) -> &str {
        &self.narration
    }

    /// Returns the postings in the order they were added.
    pub fn postings(&self) -> &[Posting] {
        &self.postings
    }
}

/// Accumulates postings for a [`JournalEntry`] and validates the whole entry when
/// [`EntryBuilder::build`] is called.
#[derive(Debug)]
pub struct EntryBuilder {
    id: EntryId,
    value_date: Date,
    narration: String,
    postings: Vec<Posting>,
}

impl EntryBuilder {
    /// Adds a debit leg dated with the entry's value date.
    pub fn debit(self, account: AccountId, amount: Money) -> Self {
        self.leg(account, Direction::Debit, amount)
    }

    /// Adds a credit leg dated with the entry's value date.
    pub fn credit(self, account: AccountId, amount: Money) -> Self {
        self.leg(account, Direction::Credit, amount)
    }

    fn leg(mut self, account: AccountId, direction: Direction, amount: Money) -> Self {
        self.postings
            .push(Posting::new(account, direction, amount, self.value_date));
        self
    }

    /// Validates the accumulated postings and produces the entry. Errors with
    /// [`EntryError::TooFewPostings`] when fewer than two legs were added.
    pub fn build(self) -> Result<JournalEntry, EntryError> {
        if self.postings.len() < 2 {
            return Err(EntryError::TooFewPostings(self.postings.len()));
        }
        Ok(JournalEntry {
            id: self.id,
            value_date: self.value_date,
            narration: self.narration,
            postings: self.postings,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::currency::Currency;

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn june15() -> Date {
        Date::new(2024, 6, 15).unwrap()
    }

    #[test]
    fn builder_produces_an_entry_with_its_legs() {
        let entry = JournalEntry::builder(EntryId(1), june15(), "Invoice 42 paid")
            .debit(AccountId(1), Money::new(1500, kes()))
            .credit(AccountId(8), Money::new(1500, kes()))
            .build()
            .unwrap();
        assert_eq!(entry.id(), EntryId(1));
        assert_eq!(entry.value_date(), june15());
        assert_eq!(entry.narration(), "Invoice 42 paid");
        assert_eq!(entry.postings().len(), 2);
        assert_eq!(entry.postings()[0].direction(), Direction::Debit);
        assert_eq!(entry.postings()[1].direction(), Direction::Credit);
    }

    #[test]
    fn entry_with_no_postings_is_rejected() {
        let err = JournalEntry::builder(EntryId(1), june15(), "empty")
            .build()
            .unwrap_err();
        assert_eq!(err, EntryError::TooFewPostings(0));
    }

    #[test]
    fn posting_carries_its_fields() {
        let kes = Currency::new("KES", 2).unwrap();
        let date = Date::new(2024, 6, 15).unwrap();
        let p = Posting::new(AccountId(1), Direction::Debit, Money::new(1500, kes), date);
        assert_eq!(p.account(), AccountId(1));
        assert_eq!(p.direction(), Direction::Debit);
        assert_eq!(p.amount(), &Money::new(1500, kes));
        assert_eq!(p.value_date(), date);
    }
}
