use thiserror::Error;

use daftari_core::{Date, EntryId};
use daftari_store::{Clock, Draft, Ledger, LedgerError};

use crate::calendar::FiscalCalendar;
use crate::lock::LockRegistry;
use crate::period::PeriodId;

/// Error produced when a guarded post is rejected because a posting's value
/// date falls in a locked period.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum GuardError {
    /// A posting's own value date falls within a locked period.
    #[error("posting dated {date} falls in locked period {period:?}")]
    PeriodLocked {
        /// The offending value date.
        date: Date,
        /// The locked period it falls in.
        period: PeriodId,
    },
}

/// Error produced by [`post_guarded`]: either the period-lock guard rejected
/// the draft, or the underlying ledger validation did.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum GuardedPostError {
    /// The lock guard rejected the draft before it reached the ledger.
    #[error(transparent)]
    Locked(#[from] GuardError),
    /// The ledger itself rejected the draft.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
}

/// Checks every leg of `draft` against `calendar` and `locks`, rejecting the
/// whole draft if **any** leg's own effective value date falls in a locked
/// period - not just the entry's own date (see [`GuardError::PeriodLocked`]).
/// A date outside the calendar entirely is not locked by definition and
/// passes the guard; the calendar is not required to cover every date.
pub fn check_lock(
    calendar: &FiscalCalendar,
    locks: &LockRegistry,
    draft: &Draft,
) -> Result<(), GuardError> {
    for date in draft.leg_value_dates() {
        if let Some(period) = calendar.period_for(date) {
            if locks.is_locked(period.id()) {
                return Err(GuardError::PeriodLocked {
                    date,
                    period: period.id(),
                });
            }
        }
    }
    Ok(())
}

/// Posts `draft` to `ledger`, first rejecting it if any leg's value date falls
/// in a period `locks` marks as locked. On rejection - by either the lock
/// guard or the ledger's own validation - nothing is appended and no id is
/// consumed, matching `Ledger::post`'s own all-or-nothing behavior.
pub fn post_guarded<C: Clock>(
    calendar: &FiscalCalendar,
    locks: &LockRegistry,
    ledger: &mut Ledger<C>,
    draft: Draft,
) -> Result<EntryId, GuardedPostError> {
    check_lock(calendar, locks, &draft)?;
    Ok(ledger.post(draft)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::period::Period;
    use daftari_core::{ChartOfAccounts, Currency, Money, Timestamp};
    use daftari_store::{FixedClock, IdGenerator};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn d(month: u8, day: u8) -> Date {
        Date::new(2024, month, day).unwrap()
    }

    fn chart() -> ChartOfAccounts {
        ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap()
    }

    fn calendar_with_june() -> FiscalCalendar {
        let mut calendar = FiscalCalendar::new();
        calendar
            .insert(Period::new(PeriodId(1), d(6, 1), d(6, 30), "June 2024").unwrap())
            .unwrap();
        calendar
    }

    #[test]
    fn a_post_into_a_locked_period_is_rejected() {
        let calendar = calendar_with_june();
        let mut locks = LockRegistry::new();
        locks.lock(PeriodId(1));
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        let err = post_guarded(&calendar, &locks, &mut ledger, draft).unwrap_err();
        assert_eq!(
            err,
            GuardedPostError::Locked(GuardError::PeriodLocked {
                date: d(6, 15),
                period: PeriodId(1),
            })
        );
        assert!(ledger.log().is_empty());
    }

    #[test]
    fn a_post_into_an_open_period_succeeds() {
        let calendar = calendar_with_june();
        let locks = LockRegistry::new();
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        assert!(post_guarded(&calendar, &locks, &mut ledger, draft).is_ok());
    }

    #[test]
    fn an_open_entry_date_does_not_shield_a_back_dated_locked_leg() {
        // The entry's own date is in July (open), but one leg is back-dated
        // into locked June via debit_on. The guard must catch it by inspecting
        // each leg's own effective date, not just the entry's.
        let calendar = calendar_with_june();
        let mut locks = LockRegistry::new();
        locks.lock(PeriodId(1));
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(d(7, 5), "cheque clearing back into june")
            .debit_on(till, Money::new(100, kes()), d(6, 20))
            .credit(revenue, Money::new(100, kes()));
        let err = post_guarded(&calendar, &locks, &mut ledger, draft).unwrap_err();
        assert_eq!(
            err,
            GuardedPostError::Locked(GuardError::PeriodLocked {
                date: d(6, 20),
                period: PeriodId(1),
            })
        );
        assert!(ledger.log().is_empty());
    }

    #[test]
    fn every_leg_is_checked_not_only_the_first() {
        // The first leg is fine; the second (credit) leg is the one back-dated
        // into the locked period.
        let calendar = calendar_with_june();
        let mut locks = LockRegistry::new();
        locks.lock(PeriodId(1));
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(d(7, 5), "second leg back-dated")
            .debit(till, Money::new(100, kes()))
            .credit_on(revenue, Money::new(100, kes()), d(6, 20));
        assert!(post_guarded(&calendar, &locks, &mut ledger, draft).is_err());
    }

    #[test]
    fn a_date_outside_the_calendar_is_never_locked() {
        let calendar = calendar_with_june();
        let mut locks = LockRegistry::new();
        locks.lock(PeriodId(1));
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        // December is outside the June-only calendar.
        let draft = ledger
            .draft(d(12, 1), "fee")
            .debit(till, Money::new(100, kes()))
            .credit(revenue, Money::new(100, kes()));
        assert!(post_guarded(&calendar, &locks, &mut ledger, draft).is_ok());
    }
}
