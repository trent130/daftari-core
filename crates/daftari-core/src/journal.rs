use crate::account::{AccountId, Direction};
use crate::date::Date;
use crate::money::Money;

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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::currency::Currency;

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
