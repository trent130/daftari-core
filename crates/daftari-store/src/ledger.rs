use thiserror::Error;

use daftari_core::{
    AccountId, ChartOfAccounts, Currency, Date, Direction, EntryError, EntryId, JournalEntry, Money,
};

use std::collections::BTreeMap;

use crate::clock::Clock;
use crate::event::Event;
use crate::idempotency::IdempotencyKey;
use crate::ids::IdGenerator;
use crate::log::EventLog;

/// Errors produced when posting to a [`Ledger`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum LedgerError {
    /// The entry failed validation; nothing was appended.
    #[error(transparent)]
    Entry(#[from] EntryError),
}

/// An entry under construction against a [`Ledger`]: legs accumulate here and the
/// ledger assigns the id at post time.
#[derive(Debug)]
pub struct Draft {
    value_date: Date,
    narration: String,
    legs: Vec<DraftLeg>,
}

#[derive(Debug)]
struct DraftLeg {
    account: AccountId,
    direction: Direction,
    amount: Money,
    value_date: Option<Date>,
}

impl Draft {
    /// Adds a debit leg dated with the entry's value date.
    pub fn debit(self, account: AccountId, amount: Money) -> Self {
        self.leg(account, Direction::Debit, amount, None)
    }

    /// Adds a credit leg dated with the entry's value date.
    pub fn credit(self, account: AccountId, amount: Money) -> Self {
        self.leg(account, Direction::Credit, amount, None)
    }

    /// Adds a debit leg effective on `value_date` instead of the entry's date.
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
        self.legs.push(DraftLeg {
            account,
            direction,
            amount,
            value_date,
        });
        self
    }

    /// Returns the effective value date of every leg added so far, resolving
    /// each leg's own override against the draft's entry-level date - the same
    /// resolution `post` applies at commit time. Read-only inspection meant for
    /// pre-post validation (for example, checking postings against locked
    /// fiscal periods) without needing to post first.
    pub fn leg_value_dates(&self) -> Vec<Date> {
        self.legs
            .iter()
            .map(|leg| leg.value_date.unwrap_or(self.value_date))
            .collect()
    }
}

/// The write-side facade: a chart of accounts, an append-only event log, and the
/// deterministic sources of time and identity.
///
/// All posting goes through [`Ledger::post`], which validates the entry against
/// the chart *before* touching the log - a rejected entry leaves no trace.
pub struct Ledger<C: Clock> {
    chart: ChartOfAccounts,
    log: EventLog,
    clock: C,
    ids: IdGenerator,
    idempotency_index: BTreeMap<IdempotencyKey, EntryId>,
    /// Balances carried in directly from a restored snapshot rather than
    /// derived from the log. `None` means "derive everything from the log",
    /// which is the normal case; `Some` is set only by snapshot restoration.
    restored_balances: Option<BTreeMap<AccountId, BTreeMap<Currency, i128>>>,
    /// The log position a restored snapshot represents, when `restored_balances`
    /// is set.
    restored_at_seq: u64,
    /// The original sequence number up to which `replay_tail` has already
    /// applied events, so a second call resumes rather than re-applying events
    /// already folded in. `None` means no tail has been replayed yet.
    tail_applied_through: Option<u64>,
}

impl<C: Clock> Ledger<C> {
    /// Builds a ledger over `chart` with the given clock and id generator.
    pub fn new(chart: ChartOfAccounts, clock: C, ids: IdGenerator) -> Self {
        Self {
            chart,
            log: EventLog::new(),
            clock,
            ids,
            idempotency_index: BTreeMap::new(),
            restored_balances: None,
            restored_at_seq: 0,
            tail_applied_through: None,
        }
    }

    /// Reopens a ledger over an already-populated `log`: the id generator should
    /// already be seeded past the log's highest assigned id, and the idempotency
    /// index is rebuilt by scanning every event exactly once. Applying the same
    /// log twice (or opening the same log independently) produces the same
    /// index - replay never double-applies a key.
    pub fn from_log(chart: ChartOfAccounts, clock: C, ids: IdGenerator, log: EventLog) -> Self {
        let mut idempotency_index = BTreeMap::new();
        for sequenced in log.iter() {
            let Event::EntryPosted {
                entry,
                idempotency_key,
            } = &sequenced.event;
            if let Some(key) = idempotency_key {
                idempotency_index.insert(key.clone(), entry.id());
            }
        }
        Self {
            chart,
            log,
            clock,
            ids,
            idempotency_index,
            restored_balances: None,
            restored_at_seq: 0,
            tail_applied_through: None,
        }
    }

    /// Populates this (freshly constructed, empty-log) ledger from `snapshot`:
    /// balances become the snapshot's recorded numbers rather than a log fold,
    /// and the idempotency index is rebuilt from the snapshot's key/id pairs.
    pub(crate) fn seed_from_snapshot(&mut self, snapshot: &crate::snapshot::Snapshot) {
        self.restored_balances = Some(
            snapshot
                .balances
                .iter()
                .map(|(id, pairs)| (*id, pairs.iter().cloned().collect()))
                .collect(),
        );
        self.restored_at_seq = snapshot.at_seq;
        self.idempotency_index = snapshot.idempotency_index.iter().cloned().collect();
    }

    /// Starts a draft entry dated `value_date`. The ledger assigns the entry id
    /// itself when the draft is posted, keeping id assignment inside one
    /// deterministic lineage.
    pub fn draft(&self, value_date: Date, narration: impl Into<String>) -> Draft {
        Draft {
            value_date,
            narration: narration.into(),
            legs: Vec::new(),
        }
    }

    /// Validates `draft` and, on success, assigns the next [`EntryId`], appends an
    /// [`Event::EntryPosted`], and returns the assigned id. On any validation
    /// error - including an unknown account or a currency-policy violation - the
    /// log and the id sequence are untouched.
    pub fn post(&mut self, draft: Draft) -> Result<EntryId, LedgerError> {
        self.commit(draft, None)
    }

    /// Like [`Ledger::post`], with a client-supplied [`IdempotencyKey`] recorded
    /// alongside the committed entry.
    ///
    /// **Identity contract:** deduplication keys on the string alone, never on
    /// the draft's contents. A second call with a seen key returns the original
    /// [`EntryId`] even if the draft this time differs - the key is a promise
    /// "this logical attempt happened once," and payload drift on a retry is
    /// treated as the same attempt, not validated against the original.
    /// Callers that need drift detection must compare payloads themselves before
    /// posting.
    pub fn post_with_key(
        &mut self,
        draft: Draft,
        key: IdempotencyKey,
    ) -> Result<EntryId, LedgerError> {
        // A key seen before returns the original id: no validation, no new
        // event, no id consumed. The retry is a no-op by design.
        if let Some(&existing) = self.idempotency_index.get(&key) {
            return Ok(existing);
        }
        self.commit(draft, Some(key))
    }

    fn commit(
        &mut self,
        draft: Draft,
        key: Option<IdempotencyKey>,
    ) -> Result<EntryId, LedgerError> {
        // Build against the id the generator will hand out next: full validation
        // must succeed before the generator advances, so a rejected draft never
        // burns an id.
        let mut builder = JournalEntry::builder(self.ids.peek(), draft.value_date, draft.narration);
        for leg in draft.legs {
            builder = match (leg.direction, leg.value_date) {
                (Direction::Debit, Some(date)) => builder.debit_on(leg.account, leg.amount, date),
                (Direction::Debit, None) => builder.debit(leg.account, leg.amount),
                (Direction::Credit, Some(date)) => builder.credit_on(leg.account, leg.amount, date),
                (Direction::Credit, None) => builder.credit(leg.account, leg.amount),
            };
        }
        let entry = builder.build_against(&self.chart)?;
        let id = self.ids.next_entry_id();
        debug_assert_eq!(id, entry.id());
        if let Some(key) = key.clone() {
            self.idempotency_index.insert(key, id);
        }
        self.log.append(
            Event::EntryPosted {
                entry,
                idempotency_key: key,
            },
            &self.clock,
        );
        Ok(id)
    }

    /// Returns every posting against `account`, ordered by `(value_date, seq)`:
    /// business-date order first, log order as the tie-break within a date. Each
    /// item carries the sequence number of the entry that produced it.
    pub fn postings_for(&self, account: AccountId) -> Vec<(u64, &daftari_core::Posting)> {
        let mut postings: Vec<(u64, &daftari_core::Posting)> = self
            .log
            .iter()
            .flat_map(|sequenced| {
                let Event::EntryPosted { entry, .. } = &sequenced.event;
                entry
                    .postings()
                    .iter()
                    .filter(move |p| p.account() == account)
                    .map(move |p| (sequenced.seq, p))
            })
            .collect();
        postings.sort_by_key(|(seq, posting)| (posting.value_date(), *seq));
        postings
    }

    /// Looks up the [`EntryId`] a given idempotency key resolved to, if any.
    pub fn resolve_key(&self, key: &IdempotencyKey) -> Option<EntryId> {
        self.idempotency_index.get(key).copied()
    }

    /// Returns the idempotency index as `(key, id)` pairs in deterministic key
    /// order. Used by [`crate::Snapshot`] capture, where the index must be
    /// stored as pairs rather than a map (see `Snapshot::idempotency_index`).
    pub(crate) fn idempotency_index_entries(&self) -> Vec<(IdempotencyKey, EntryId)> {
        self.idempotency_index
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect()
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

    /// Returns the restored opening balance for `account` and `currency`, or
    /// zero when this ledger was not seeded from a snapshot or the account had
    /// no restored balance in that currency. Balance derivations fold the log
    /// starting from this offset, so a ledger built via `Ledger::new` (offset
    /// always zero) and one seeded from a snapshot behave identically once the
    /// snapshot's own postings are excluded from the log.
    pub(crate) fn restored_offset(&self, account: AccountId, currency: Currency) -> i128 {
        self.restored_balances
            .as_ref()
            .and_then(|balances| balances.get(&account))
            .and_then(|per_currency| per_currency.get(&currency))
            .copied()
            .unwrap_or(0)
    }

    /// Returns every currency with a nonzero restored opening balance for
    /// `account`. Used so balance derivations can seed all relevant currencies
    /// even ones the tail log never posts to again.
    pub(crate) fn restored_currencies(&self, account: AccountId) -> Vec<Currency> {
        self.restored_balances
            .as_ref()
            .and_then(|balances| balances.get(&account))
            .map(|per_currency| per_currency.keys().copied().collect())
            .unwrap_or_default()
    }

    /// Returns the log position this ledger's restored balances (if any) are
    /// current as of. Zero when the ledger was not seeded from a snapshot.
    pub fn restored_at_seq(&self) -> u64 {
        self.restored_at_seq
    }

    /// Replays every event from `source` whose original sequence number is
    /// `>= restored_at_seq()` - the tail of history not reflected in this
    /// ledger's restored balances - appending each into this ledger's own log.
    ///
    /// The snapshot's `at_seq` always lands on an entry boundary, since every
    /// event is exactly one journal entry: there is no such thing as "halfway
    /// through" an entry in the log. Calling this method more than once with
    /// overlapping or identical sources is safe - it resumes from the highest
    /// original sequence number already applied rather than re-applying events,
    /// so the tail is never double-counted.
    ///
    /// Events are re-appended through this ledger's own clock, so their
    /// sequence numbers in the *restored* log start fresh from zero rather than
    /// continuing the original numbering; only the restored balances plus this
    /// tail are needed to reconstruct correct account balances and the
    /// idempotency index. Date-scoped temporal queries (as-of, running
    /// balance) only see postings in the tail, since pre-snapshot postings are
    /// not replayed as individual dated events.
    pub fn replay_tail(&mut self, source: &EventLog) {
        let floor = self.tail_applied_through.unwrap_or(self.restored_at_seq);
        let mut highest_applied = self.tail_applied_through;
        for sequenced in source.iter() {
            if sequenced.seq < floor {
                continue;
            }
            let Event::EntryPosted {
                entry,
                idempotency_key,
            } = &sequenced.event;
            if let Some(key) = idempotency_key {
                self.idempotency_index.insert(key.clone(), entry.id());
            }
            self.log.append(sequenced.event.clone(), &self.clock);
            highest_applied = Some(sequenced.seq + 1);
        }
        if let Some(through) = highest_applied {
            self.tail_applied_through = Some(through);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::VirtualClock;
    use daftari_core::{Currency, Timestamp};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn ledger() -> Ledger<VirtualClock> {
        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1))
    }

    fn june15() -> Date {
        Date::new(2024, 6, 15).unwrap()
    }

    #[test]
    fn posting_a_valid_entry_appends_one_event_and_returns_its_id() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let id = ledger.post(draft).unwrap();
        assert_eq!(id, EntryId(1));
        assert_eq!(ledger.log().len(), 1);
        assert_eq!(ledger.log().head_seq(), Some(0));
    }

    #[test]
    fn a_rejected_entry_leaves_log_and_id_sequence_untouched() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let unbalanced = ledger
            .draft(june15(), "off")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(99, kes()));
        let err = ledger.post(unbalanced).unwrap_err();
        assert!(matches!(
            err,
            LedgerError::Entry(EntryError::Unbalanced { .. })
        ));
        assert!(ledger.log().is_empty());
        // The next successful post still gets the first id from the seed.
        let ok = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        assert_eq!(ledger.post(ok).unwrap(), EntryId(1));
    }

    #[test]
    fn posting_to_an_unknown_account_is_rejected_at_the_ledger() {
        let mut ledger = ledger();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let ghost = ledger
            .draft(june15(), "ghost")
            .debit(AccountId(999), Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let err = ledger.post(ghost).unwrap_err();
        assert_eq!(
            err,
            LedgerError::Entry(EntryError::UnknownAccount(AccountId(999)))
        );
        assert!(ledger.log().is_empty());
    }

    #[test]
    fn ids_and_sequence_numbers_advance_together_across_posts() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let mut ids = Vec::new();
        for _ in 0..3 {
            let draft = ledger
                .draft(june15(), "fee")
                .debit(till, Money::new(100, kes()))
                .credit(revenue, Money::new(100, kes()));
            ids.push(ledger.post(draft).unwrap());
        }
        assert_eq!(ids, [EntryId(1), EntryId(2), EntryId(3)]);
        let seqs: Vec<u64> = ledger.log().iter().map(|s| s.seq).collect();
        assert_eq!(seqs, [0, 1, 2]);
    }

    #[test]
    fn postings_for_orders_by_value_date_then_sequence() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let june10 = Date::new(2024, 6, 10).unwrap();
        // Posted later in the log but value-dated earlier: must sort first.
        let first = ledger
            .draft(june15(), "later date")
            .debit(till, Money::new(200, kes()))
            .credit(revenue, Money::new(200, kes()));
        ledger.post(first).unwrap();
        let second = ledger
            .draft(june10, "earlier date")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        ledger.post(second).unwrap();
        let postings = ledger.postings_for(till);
        assert_eq!(postings.len(), 2);
        assert_eq!(postings[0].1.value_date(), june10);
        assert_eq!(postings[0].0, 1);
        assert_eq!(postings[1].1.value_date(), june15());
        assert_eq!(postings[1].0, 0);
    }

    #[test]
    fn postings_sharing_a_value_date_keep_log_order() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for amount in [100, 200, 300] {
            let draft = ledger
                .draft(june15(), "same day")
                .debit(till, Money::new(amount, kes()))
                .credit(revenue, Money::new(amount, kes()));
            ledger.post(draft).unwrap();
        }
        let amounts: Vec<i128> = ledger
            .postings_for(till)
            .iter()
            .map(|(_, p)| p.amount().minor_units())
            .collect();
        assert_eq!(amounts, [100, 200, 300]);
    }

    #[test]
    fn an_account_with_no_postings_yields_an_empty_view() {
        let ledger = ledger();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        assert!(ledger.postings_for(payable).is_empty());
    }

    #[test]
    fn posting_with_a_key_records_it_on_the_event() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let id = ledger
            .post_with_key(draft, IdempotencyKey::new("mpesa-abc").unwrap())
            .unwrap();
        assert_eq!(id, EntryId(1));
        let Event::EntryPosted {
            idempotency_key, ..
        } = &ledger.log().iter().next().unwrap().event;
        assert_eq!(
            idempotency_key,
            &Some(IdempotencyKey::new("mpesa-abc").unwrap())
        );
    }

    #[test]
    fn a_second_post_with_the_same_key_dedups_to_the_original_id() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let key = IdempotencyKey::new("mpesa-abc").unwrap();
        let first = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let first_id = ledger.post_with_key(first, key.clone()).unwrap();
        let retry = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let retry_id = ledger.post_with_key(retry, key).unwrap();
        assert_eq!(first_id, retry_id);
        // No second event was appended.
        assert_eq!(ledger.log().len(), 1);
    }

    #[test]
    fn dedup_returns_the_original_id_even_when_the_retry_payload_differs() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let key = IdempotencyKey::new("mpesa-abc").unwrap();
        let first = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let first_id = ledger.post_with_key(first, key.clone()).unwrap();
        // Same key, deliberately different amount and narration.
        let drifted = ledger
            .draft(june15(), "a completely different narration")
            .debit(till, Money::new(999, kes()))
            .credit(revenue, Money::new(999, kes()));
        let retry_id = ledger.post_with_key(drifted, key).unwrap();
        assert_eq!(first_id, retry_id);
        assert_eq!(ledger.log().len(), 1);
        // The committed entry is the original 100, not the drifted 999.
        assert_eq!(ledger.raw_balances(till).unwrap().get(&kes()), Some(&100));
    }

    #[test]
    fn the_idempotency_key_survives_a_log_save_and_load_round_trip() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        ledger
            .post_with_key(draft, IdempotencyKey::new("mpesa-abc").unwrap())
            .unwrap();
        let json = ledger.log().save();
        let restored = EventLog::load(&json).unwrap();
        let Event::EntryPosted {
            idempotency_key, ..
        } = &restored.iter().next().unwrap().event;
        assert_eq!(
            idempotency_key,
            &Some(IdempotencyKey::new("mpesa-abc").unwrap())
        );
    }

    #[test]
    fn resolve_key_reports_the_id_a_key_resolved_to() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let key = IdempotencyKey::new("mpesa-abc").unwrap();
        assert_eq!(ledger.resolve_key(&key), None);
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let id = ledger.post_with_key(draft, key.clone()).unwrap();
        assert_eq!(ledger.resolve_key(&key), Some(id));
    }

    #[test]
    fn replaying_a_saved_log_rebuilds_the_index_and_dedup_still_works() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let key = IdempotencyKey::new("mpesa-abc").unwrap();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let original_id = ledger.post_with_key(draft, key.clone()).unwrap();

        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        let restored_log = EventLog::load(&ledger.log().save()).unwrap();
        let mut reopened = Ledger::from_log(
            chart,
            VirtualClock::new(Timestamp(1)),
            IdGenerator::new(2),
            restored_log,
        );
        assert_eq!(reopened.resolve_key(&key), Some(original_id));

        // Re-posting the same key against the reopened ledger dedups: no new
        // event is appended, even though this is a fresh Ledger instance.
        let retry = reopened
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let retry_id = reopened.post_with_key(retry, key).unwrap();
        assert_eq!(retry_id, original_id);
        assert_eq!(reopened.log().len(), 1);
    }

    #[test]
    fn the_same_key_string_in_different_namespaces_does_not_collide() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let first = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let mpesa_id = ledger
            .post_with_key(
                first,
                IdempotencyKey::namespaced("mpesa", "retry-7").unwrap(),
            )
            .unwrap();
        let second = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let stripe_id = ledger
            .post_with_key(
                second,
                IdempotencyKey::namespaced("stripe", "retry-7").unwrap(),
            )
            .unwrap();
        assert_ne!(mpesa_id, stripe_id);
        assert_eq!(ledger.log().len(), 2);
    }

    #[test]
    fn distinct_keys_with_identical_payloads_produce_two_events() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let first = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let first_id = ledger
            .post_with_key(first, IdempotencyKey::new("key-a").unwrap())
            .unwrap();
        let second = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let second_id = ledger
            .post_with_key(second, IdempotencyKey::new("key-b").unwrap())
            .unwrap();
        assert_ne!(first_id, second_id);
        assert_eq!(ledger.log().len(), 2);
        assert_eq!(ledger.raw_balances(till).unwrap().get(&kes()), Some(&200));
    }

    #[test]
    fn posting_without_a_key_records_none() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        ledger.post(draft).unwrap();
        let Event::EntryPosted {
            idempotency_key, ..
        } = &ledger.log().iter().next().unwrap().event;
        assert_eq!(idempotency_key, &None);
    }

    #[test]
    fn leg_value_dates_resolves_defaults_and_overrides() {
        let ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let cleared = Date::new(2024, 6, 17).unwrap();
        let draft = ledger
            .draft(june15(), "cheque")
            .debit_on(till, Money::new(100, kes()), cleared)
            .credit(revenue, Money::new(100, kes()));
        assert_eq!(draft.leg_value_dates(), vec![cleared, june15()]);
    }

    #[test]
    fn a_draft_leg_can_carry_its_own_value_date() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let cleared = Date::new(2024, 6, 17).unwrap();
        let draft = ledger
            .draft(june15(), "cheque")
            .debit_on(till, Money::new(100, kes()), cleared)
            .credit(revenue, Money::new(100, kes()));
        ledger.post(draft).unwrap();
        let Event::EntryPosted { entry, .. } = &ledger.log().iter().next().unwrap().event;
        assert_eq!(entry.postings()[0].value_date(), cleared);
        assert_eq!(entry.postings()[1].value_date(), june15());
    }
}
