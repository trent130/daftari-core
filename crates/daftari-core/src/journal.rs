use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::account::{AccountId, Direction};
use crate::chart::ChartOfAccounts;
use crate::currency::Currency;
use crate::date::Date;
use crate::money::Money;

/// Errors produced when building a [`JournalEntry`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum EntryError {
    /// The entry had fewer than two postings. A journal entry moves value between
    /// accounts, which takes at least one leg on each side.
    #[error("a journal entry requires at least two postings, got {0}")]
    TooFewPostings(usize),
    /// Total debits did not equal total credits for a currency. Both totals are in
    /// minor units of the named currency.
    #[error("entry does not balance in {currency}: debits {debits} vs credits {credits}")]
    Unbalanced {
        /// The currency whose legs fail to balance.
        currency: Currency,
        /// Sum of debit minor units in that currency.
        debits: i128,
        /// Sum of credit minor units in that currency.
        credits: i128,
    },
    /// Summing one side of an entry exceeded the representable minor-unit range.
    #[error("{side:?} total overflowed in {currency}")]
    TotalOverflow {
        /// The currency whose side could not be represented.
        currency: Currency,
        /// The side whose total overflowed.
        side: Direction,
    },
    /// A posting carried a negative amount. Sign is expressed by the direction of
    /// the leg, never by a negative amount.
    #[error("posting amounts must be non-negative")]
    NegativeAmount,
    /// A posting referenced an account id not present in the chart.
    #[error("posting references unknown account {0:?}")]
    UnknownAccount(AccountId),
    /// A journal fixture could not be parsed as JSON in the expected shape.
    #[error("malformed journal fixture: {0}")]
    MalformedFixture(String),
    /// A posting's currency violated the target account's currency policy.
    #[error("account {account:?} does not accept postings in {currency}")]
    CurrencyNotAccepted {
        /// The single-currency account that rejected the leg.
        account: AccountId,
        /// The denomination of the offending posting.
        currency: Currency,
    },
}

/// Opaque identifier for a journal entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntryId(pub u64);

/// One leg of a journal entry: an amount posted to an account on one side of the
/// ledger, effective on a value date.
///
/// The amount is always non-negative in a well-formed posting; sign is carried by
/// the direction, so "reduce cash by 100" is a credit of 100, not a debit of -100.
/// Construction here does not enforce that; entry-level validation does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
///
/// Serialization is plain; deserialization goes through a shadow struct that
/// re-runs the full [`EntryBuilder::build`] validation, so an unbalanced entry can
/// never enter the system via a fixture.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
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

/// Wire form of a journal entry; validation happens after parsing.
#[derive(Deserialize)]
struct JournalEntryRepr {
    id: EntryId,
    value_date: Date,
    narration: String,
    postings: Vec<Posting>,
}

impl<'de> Deserialize<'de> for JournalEntry {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let repr = JournalEntryRepr::deserialize(deserializer)?;
        let mut builder = JournalEntry::builder(repr.id, repr.value_date, repr.narration);
        for posting in repr.postings {
            builder = builder.leg(
                posting.account(),
                posting.direction(),
                *posting.amount(),
                Some(posting.value_date()),
            );
        }
        builder.build().map_err(serde::de::Error::custom)
    }
}

/// Parses a JSON array of journal entries, re-validating each one. Errors with
/// [`EntryError::MalformedFixture`] on parse or validation failure.
pub fn entries_from_json(json: &str) -> Result<Vec<JournalEntry>, EntryError> {
    serde_json::from_str(json).map_err(|e| EntryError::MalformedFixture(e.to_string()))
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
        self.leg(account, Direction::Debit, amount, None)
    }

    /// Adds a credit leg dated with the entry's value date.
    pub fn credit(self, account: AccountId, amount: Money) -> Self {
        self.leg(account, Direction::Credit, amount, None)
    }

    /// Adds a debit leg effective on `value_date` instead of the entry's date.
    /// Useful when one leg of an entry settles on a different business day.
    pub fn debit_on(self, account: AccountId, amount: Money, value_date: Date) -> Self {
        self.leg(account, Direction::Debit, amount, Some(value_date))
    }

    /// Adds a credit leg effective on `value_date` instead of the entry's date.
    pub fn credit_on(self, account: AccountId, amount: Money, value_date: Date) -> Self {
        self.leg(account, Direction::Credit, amount, Some(value_date))
    }

    fn leg(
        mut self,
        account: AccountId,
        direction: Direction,
        amount: Money,
        value_date: Option<Date>,
    ) -> Self {
        // A leg without its own date inherits the entry's value date at the moment
        // it is added; the entry date is fixed at builder construction, so this is
        // equivalent to resolving defaults at build time.
        let date = value_date.unwrap_or(self.value_date);
        self.postings
            .push(Posting::new(account, direction, amount, date));
        self
    }

    /// Validates the accumulated postings and produces the entry.
    ///
    /// The double-entry invariant is enforced here: within each currency, the sum
    /// of debit minor units must equal the sum of credit minor units. Errors with
    /// [`EntryError::TooFewPostings`] when fewer than two legs were added,
    /// [`EntryError::NegativeAmount`] when any leg carries a negative amount, and
    /// [`EntryError::Unbalanced`] naming the first currency (in code order) whose
    /// sides differ.
    pub fn build(self) -> Result<JournalEntry, EntryError> {
        if self.postings.len() < 2 {
            return Err(EntryError::TooFewPostings(self.postings.len()));
        }
        // Fold each leg into per-currency debit and credit totals. An entry whose
        // mathematical total exceeds i128 cannot be validated by comparing wrapped
        // machine integers, so overflow is an explicit construction error.
        let mut totals: BTreeMap<Currency, (i128, i128)> = BTreeMap::new();
        for posting in &self.postings {
            let minor = posting.amount().minor_units();
            if minor < 0 {
                return Err(EntryError::NegativeAmount);
            }
            let entry = totals.entry(posting.amount().currency()).or_insert((0, 0));
            let side = posting.direction();
            let total = match side {
                Direction::Debit => &mut entry.0,
                Direction::Credit => &mut entry.1,
            };
            *total = total.checked_add(minor).ok_or(EntryError::TotalOverflow {
                currency: posting.amount().currency(),
                side,
            })?;
        }
        for (currency, (debits, credits)) in totals {
            if debits != credits {
                return Err(EntryError::Unbalanced {
                    currency,
                    debits,
                    credits,
                });
            }
        }
        Ok(JournalEntry {
            id: self.id,
            value_date: self.value_date,
            narration: self.narration,
            postings: self.postings,
        })
    }

    /// Runs the same validation as [`EntryBuilder::build`], then checks every leg
    /// against `chart`: the account must exist ([`EntryError::UnknownAccount`]) and
    /// must accept the posting's currency ([`EntryError::CurrencyNotAccepted`]).
    /// Structural errors are reported before chart errors.
    pub fn build_against(self, chart: &ChartOfAccounts) -> Result<JournalEntry, EntryError> {
        let entry = self.build()?;
        for posting in entry.postings() {
            let account = chart
                .get(posting.account())
                .ok_or(EntryError::UnknownAccount(posting.account()))?;
            let currency = posting.amount().currency();
            if !account.accepts_currency(currency) {
                return Err(EntryError::CurrencyNotAccepted {
                    account: posting.account(),
                    currency,
                });
            }
        }
        Ok(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn balanced_two_leg_entry_builds() {
        let entry = JournalEntry::builder(EntryId(1), june15(), "rent")
            .debit(AccountId(5), Money::new(50_000, kes()))
            .credit(AccountId(1), Money::new(50_000, kes()))
            .build();
        assert!(entry.is_ok());
    }

    #[test]
    fn unbalanced_entry_is_rejected_with_both_totals() {
        let err = JournalEntry::builder(EntryId(1), june15(), "off by one")
            .debit(AccountId(5), Money::new(50_000, kes()))
            .credit(AccountId(1), Money::new(49_999, kes()))
            .build()
            .unwrap_err();
        assert_eq!(
            err,
            EntryError::Unbalanced {
                currency: kes(),
                debits: 50_000,
                credits: 49_999,
            }
        );
    }

    #[test]
    fn single_leg_entry_is_rejected_even_if_zero() {
        let err = JournalEntry::builder(EntryId(1), june15(), "one leg")
            .debit(AccountId(1), Money::zero(kes()))
            .build()
            .unwrap_err();
        assert_eq!(err, EntryError::TooFewPostings(1));
    }

    #[test]
    fn negative_amounts_are_rejected() {
        let err = JournalEntry::builder(EntryId(1), june15(), "negative leg")
            .debit(AccountId(1), Money::new(-100, kes()))
            .credit(AccountId(2), Money::new(-100, kes()))
            .build()
            .unwrap_err();
        assert_eq!(err, EntryError::NegativeAmount);
    }

    #[test]
    fn balanced_three_leg_entry_builds() {
        // One receipt split across two revenue accounts.
        let entry = JournalEntry::builder(EntryId(2), june15(), "mixed invoice")
            .debit(AccountId(1), Money::new(100_000, kes()))
            .credit(AccountId(8), Money::new(60_000, kes()))
            .credit(AccountId(9), Money::new(40_000, kes()))
            .build()
            .unwrap();
        assert_eq!(entry.postings().len(), 3);
    }

    #[test]
    fn unbalanced_four_leg_entry_is_rejected() {
        let err = JournalEntry::builder(EntryId(2), june15(), "four legs, off")
            .debit(AccountId(1), Money::new(70_000, kes()))
            .debit(AccountId(2), Money::new(30_000, kes()))
            .credit(AccountId(8), Money::new(60_000, kes()))
            .credit(AccountId(9), Money::new(39_000, kes()))
            .build()
            .unwrap_err();
        assert_eq!(
            err,
            EntryError::Unbalanced {
                currency: kes(),
                debits: 100_000,
                credits: 99_000,
            }
        );
    }

    #[test]
    fn many_small_legs_balance_against_one_large_leg() {
        let mut builder = JournalEntry::builder(EntryId(3), june15(), "payroll batch");
        for worker in 10..20 {
            builder = builder.credit(AccountId(worker), Money::new(12_345, kes()));
        }
        let entry = builder
            .debit(AccountId(5), Money::new(123_450, kes()))
            .build()
            .unwrap();
        assert_eq!(entry.postings().len(), 11);
    }

    fn usd() -> Currency {
        Currency::new("USD", 2).unwrap()
    }

    #[test]
    fn multi_currency_entry_balances_each_currency_independently() {
        // An FX purchase: KES out, USD in, each currency balancing against its own
        // clearing leg. Nothing nets KES against USD.
        let entry = JournalEntry::builder(EntryId(4), june15(), "buy usd")
            .credit(AccountId(2), Money::new(1_300_000, kes()))
            .debit(AccountId(19), Money::new(1_300_000, kes()))
            .debit(AccountId(3), Money::new(1_000_000, usd()))
            .credit(AccountId(19), Money::new(1_000_000, usd()))
            .build()
            .unwrap();
        assert_eq!(entry.postings().len(), 4);
    }

    #[test]
    fn one_unbalanced_currency_rejects_the_whole_entry() {
        let err = JournalEntry::builder(EntryId(4), june15(), "usd side off")
            .credit(AccountId(2), Money::new(1_300_000, kes()))
            .debit(AccountId(19), Money::new(1_300_000, kes()))
            .debit(AccountId(3), Money::new(1_000_000, usd()))
            .credit(AccountId(19), Money::new(999_999, usd()))
            .build()
            .unwrap_err();
        assert_eq!(
            err,
            EntryError::Unbalanced {
                currency: usd(),
                debits: 1_000_000,
                credits: 999_999,
            }
        );
    }

    #[test]
    fn equal_minor_units_in_different_currencies_do_not_balance_each_other() {
        // 100 KES minor units debit vs 100 USD minor units credit: both currencies
        // are one-sided, so the entry must fail.
        let result = JournalEntry::builder(EntryId(4), june15(), "cross-currency net")
            .debit(AccountId(1), Money::new(100, kes()))
            .credit(AccountId(3), Money::new(100, usd()))
            .build();
        assert!(matches!(result, Err(EntryError::Unbalanced { .. })));
    }

    fn sample_chart() -> ChartOfAccounts {
        let json = include_str!("../../../fixtures/chart.json");
        ChartOfAccounts::from_json(json).unwrap()
    }

    #[test]
    fn build_against_accepts_a_valid_entry() {
        let chart = sample_chart();
        // 1010 is the KES M-Pesa till; 4000 is multi-currency revenue.
        let till = chart.get_by_code("1010").unwrap().id();
        let revenue = chart.get_by_code("4000").unwrap().id();
        let entry = JournalEntry::builder(EntryId(5), june15(), "consulting fee")
            .debit(till, Money::new(250_000, kes()))
            .credit(revenue, Money::new(250_000, kes()))
            .build_against(&chart);
        assert!(entry.is_ok());
    }

    #[test]
    fn build_against_rejects_unknown_accounts() {
        let chart = sample_chart();
        let revenue = chart.get_by_code("4000").unwrap().id();
        let err = JournalEntry::builder(EntryId(5), june15(), "ghost account")
            .debit(AccountId(999), Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()))
            .build_against(&chart)
            .unwrap_err();
        assert_eq!(err, EntryError::UnknownAccount(AccountId(999)));
    }

    #[test]
    fn build_against_rejects_currency_policy_violations() {
        let chart = sample_chart();
        // 1010 is fixed to KES; a USD leg against it must fail even though the
        // entry itself balances.
        let till = chart.get_by_code("1010").unwrap().id();
        let revenue = chart.get_by_code("4000").unwrap().id();
        let err = JournalEntry::builder(EntryId(5), june15(), "usd into kes till")
            .debit(till, Money::new(100, usd()))
            .credit(revenue, Money::new(100, usd()))
            .build_against(&chart)
            .unwrap_err();
        assert_eq!(
            err,
            EntryError::CurrencyNotAccepted {
                account: till,
                currency: usd(),
            }
        );
    }

    #[test]
    fn build_against_reports_structural_errors_first() {
        let chart = sample_chart();
        let err = JournalEntry::builder(EntryId(5), june15(), "unknown and unbalanced")
            .debit(AccountId(999), Money::new(100, kes()))
            .credit(AccountId(998), Money::new(99, kes()))
            .build_against(&chart)
            .unwrap_err();
        assert!(matches!(err, EntryError::Unbalanced { .. }));
    }

    #[test]
    fn legs_default_to_the_entry_value_date() {
        let entry = JournalEntry::builder(EntryId(6), june15(), "same-day")
            .debit(AccountId(1), Money::new(100, kes()))
            .credit(AccountId(8), Money::new(100, kes()))
            .build()
            .unwrap();
        for posting in entry.postings() {
            assert_eq!(posting.value_date(), june15());
        }
    }

    #[test]
    fn a_leg_can_override_its_value_date() {
        // A cheque received on the 15th but clearing on the 17th.
        let cleared = Date::new(2024, 6, 17).unwrap();
        let entry = JournalEntry::builder(EntryId(6), june15(), "cheque")
            .debit_on(AccountId(1), Money::new(100, kes()), cleared)
            .credit(AccountId(8), Money::new(100, kes()))
            .build()
            .unwrap();
        assert_eq!(entry.postings()[0].value_date(), cleared);
        assert_eq!(entry.postings()[1].value_date(), june15());
        // The entry-level date is unchanged by per-leg overrides.
        assert_eq!(entry.value_date(), june15());
    }

    #[test]
    fn serde_round_trips_a_valid_entry() {
        let entry = JournalEntry::builder(EntryId(7), june15(), "round trip")
            .debit(AccountId(1), Money::new(100, kes()))
            .credit(AccountId(8), Money::new(100, kes()))
            .build()
            .unwrap();
        let json = serde_json::to_string(&entry).unwrap();
        let back: JournalEntry = serde_json::from_str(&json).unwrap();
        assert_eq!(back, entry);
    }

    #[test]
    fn deserialization_rejects_an_unbalanced_entry() {
        let json = r#"{
            "id": 1,
            "value_date": "2024-06-15",
            "narration": "tampered",
            "postings": [
                {"account": 1, "direction": "debit",
                 "amount": {"minor_units": 100, "currency": {"code": "KES", "exponent": 2}},
                 "value_date": "2024-06-15"},
                {"account": 8, "direction": "credit",
                 "amount": {"minor_units": 99, "currency": {"code": "KES", "exponent": 2}},
                 "value_date": "2024-06-15"}
            ]
        }"#;
        assert!(serde_json::from_str::<JournalEntry>(json).is_err());
    }

    #[test]
    fn entries_load_from_the_sample_fixture() {
        let json = include_str!("../../../fixtures/journal.json");
        let entries = entries_from_json(json).unwrap();
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].narration(), "Consulting invoice 001 settled");
        // The cheque entry carries a per-leg value date later than the entry date.
        let cheque = &entries[2];
        assert!(cheque.postings()[0].value_date() > cheque.value_date());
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
