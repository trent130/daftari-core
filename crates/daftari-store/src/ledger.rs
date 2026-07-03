use thiserror::Error;

use daftari_core::{ChartOfAccounts, EntryBuilder, EntryError, JournalEntry};

use crate::clock::Clock;
use crate::event::Event;
use crate::ids::IdGenerator;
use crate::log::EventLog;

/// Errors produced when posting to a [`Ledger`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum LedgerError {
    /// The entry failed validation; nothing was appended.
    #[error(transparent)]
    Entry(#[from] EntryError),
}

/// The write-side facade: a chart of accounts, an append-only event log, and the
/// deterministic sources of time and identity.
///
/// All posting goes through [`Ledger::post`], which validates the entry against
/// the chart *before* touching the log — a rejected entry leaves no trace.
pub struct Ledger<C: Clock> {
    chart: ChartOfAccounts,
    log: EventLog,
    clock: C,
    ids: IdGenerator,
}

impl<C: Clock> Ledger<C> {
    /// Builds a ledger over `chart` with the given clock and id generator.
    pub fn new(chart: ChartOfAccounts, clock: C, ids: IdGenerator) -> Self {
        Self {
            chart,
            log: EventLog::new(),
            clock,
            ids,
        }
    }

    /// Validates the entry under construction and, on success, appends an
    /// [`Event::EntryPosted`] to the log. On any validation error the log is
    /// untouched.
    pub fn post(&mut self, builder: EntryBuilder) -> Result<(), LedgerError> {
        let entry = builder.build_against(&self.chart)?;
        self.append_entry(entry);
        Ok(())
    }

    fn append_entry(&mut self, entry: JournalEntry) {
        self.log.append(Event::EntryPosted(entry), &self.clock);
    }

    /// Returns the chart of accounts.
    pub fn chart(&self) -> &ChartOfAccounts {
        &self.chart
    }

    /// Returns the event log.
    pub fn log(&self) -> &EventLog {
        &self.log
    }

    /// Returns the id generator. Callers draw entry ids from here so that ids and
    /// the log come from the same deterministic lineage.
    pub fn ids(&self) -> &IdGenerator {
        &self.ids
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::VirtualClock;
    use daftari_core::{Currency, Date, Money, Timestamp};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn ledger() -> Ledger<VirtualClock> {
        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1))
    }

    fn builder(ledger: &Ledger<VirtualClock>, narration: &str) -> EntryBuilder {
        JournalEntry::builder(
            ledger.ids().peek(),
            Date::new(2024, 6, 15).unwrap(),
            narration,
        )
    }

    #[test]
    fn posting_a_valid_entry_appends_one_event() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let entry = builder(&ledger, "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        ledger.post(entry).unwrap();
        assert_eq!(ledger.log().len(), 1);
        assert_eq!(ledger.log().head_seq(), Some(0));
    }

    #[test]
    fn a_rejected_entry_leaves_the_log_untouched() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let unbalanced = builder(&ledger, "off")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(99, kes()));
        let err = ledger.post(unbalanced).unwrap_err();
        assert!(matches!(
            err,
            LedgerError::Entry(EntryError::Unbalanced { .. })
        ));
        assert!(ledger.log().is_empty());
    }

    #[test]
    fn sequence_numbers_advance_across_posts() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for _ in 0..3 {
            let entry = builder(&ledger, "fee")
                .debit(till, Money::new(100, kes()))
                .credit(revenue, Money::new(100, kes()));
            ledger.post(entry).unwrap();
        }
        assert_eq!(ledger.log().head_seq(), Some(2));
        let seqs: Vec<u64> = ledger.log().iter().map(|s| s.seq).collect();
        assert_eq!(seqs, [0, 1, 2]);
    }
}
