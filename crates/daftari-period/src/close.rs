use thiserror::Error;

use daftari_core::{AccountId, AccountType, Direction, EntryId};
use daftari_store::{BalanceError, Clock, Draft, Ledger, LedgerError};

use crate::calendar::FiscalCalendar;
use crate::lock::LockRegistry;
use crate::period::Period;

/// Error produced by [`closing_entry_for`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ClosingError {
    /// `calendar` has no retained-earnings account configured; see
    /// [`FiscalCalendar::set_retained_earnings`].
    #[error("no retained-earnings account configured on the calendar")]
    MissingRetainedEarnings,
    /// A balance query needed to compute the closing entry failed.
    #[error(transparent)]
    Balance(#[from] BalanceError),
}

/// Error produced by [`close_period`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ClosePeriodError {
    /// Computing the closing entry failed.
    #[error(transparent)]
    Closing(#[from] ClosingError),
    /// Posting the closing entry to the ledger failed.
    #[error(transparent)]
    Ledger(#[from] LedgerError),
}

/// Builds (but does not post) the closing entry for `period`: every revenue and
/// expense account's movement *within that period* - not its lifetime balance -
/// is zeroed out, and the net is routed to the calendar's configured
/// retained-earnings account.
///
/// Zeroing an account means posting on the side opposite its current balance:
/// a revenue account sitting net-credit (the usual case) gets a debit of that
/// amount; if the period's movement happened to leave it net-debit instead
/// (heavy refunds, say), it gets a credit instead. Each zeroed account pairs
/// with a matching leg to retained earnings in the same currency, so the
/// entry balances per currency by construction. Accounts with zero movement in
/// the period are skipped entirely - no zero-amount legs.
///
/// The returned [`Draft`] is dated on the period's end date and is not yet
/// posted; callers post it themselves (optionally through
/// [`crate::post_guarded`], though the period being closed would need to
/// remain unlocked until after the closing entry itself is posted).
pub fn closing_entry_for<C: Clock>(
    period: &Period,
    calendar: &FiscalCalendar,
    ledger: &Ledger<C>,
) -> Result<Draft, ClosingError> {
    let retained_earnings = calendar
        .retained_earnings()
        .ok_or(ClosingError::MissingRetainedEarnings)?;
    let mut draft = ledger.draft(period.end(), format!("Closing entry: {}", period.label()));
    for id in ledger.chart().account_ids() {
        let account = ledger
            .chart()
            .get(id)
            .expect("id came from the chart itself");
        if !matches!(
            account.account_type(),
            AccountType::Revenue | AccountType::Expense
        ) {
            continue;
        }
        let movement = ledger.balance_between(id, period.start(), period.end())?;
        for (currency, normal_amount) in movement {
            let sign: i128 = match account.normal_side() {
                Direction::Debit => 1,
                Direction::Credit => -1,
            };
            let raw = normal_amount * sign;
            if raw == 0 {
                continue;
            }
            let (zero_direction, retained_direction) = if raw > 0 {
                (Direction::Credit, Direction::Debit)
            } else {
                (Direction::Debit, Direction::Credit)
            };
            let magnitude = raw.unsigned_abs();
            let amount = daftari_core::Money::new(magnitude as i128, currency);
            draft = leg(draft, id, zero_direction, amount);
            draft = leg(draft, retained_earnings, retained_direction, amount);
        }
    }
    Ok(draft)
}

/// Closes `period`: computes and posts its closing entry, then locks the
/// period so no further postings - including another closing entry - can
/// land inside it. The closing entry itself is posted *before* the lock takes
/// effect, so it is not rejected by the very lock it causes; there is no
/// circular dependency between posting and locking here, only a fixed order.
///
/// **Idempotent by lock state, not by recomputing and comparing.** If
/// `period.id()` is already locked in `locks`, this returns `Ok(None)`
/// immediately without touching the ledger at all - no second closing entry,
/// no second rollup, retained earnings unchanged. This is stronger than
/// relying on the zeroed-movement math to make a second attempt a no-op: it
/// also avoids posting an entry with too few legs (every account already at
/// zero movement) which would otherwise surface as an unrelated
/// `EntryError::TooFewPostings`.
///
/// On success while the period was still open, the period is locked in
/// `locks` and `Ok(Some(id))` is returned. On failure - whether computing or
/// posting the entry - the period is left unlocked and (if posting failed)
/// the log is untouched, matching `Ledger::post`'s own all-or-nothing
/// guarantee.
///
/// ```
/// use daftari_core::{ChartOfAccounts, Currency, Date, Money, Timestamp};
/// use daftari_store::{FixedClock, IdGenerator, Ledger};
/// use daftari_period::{FiscalCalendar, LockRegistry, Period, PeriodId, close_period};
///
/// # let chart_json = r#"[
/// #   {"id": 10, "code": "1010", "name": "Cash", "type": "asset"},
/// #   {"id": 40, "code": "4000", "name": "Revenue", "type": "revenue"},
/// #   {"id": 30, "code": "3000", "name": "Equity", "type": "equity"}
/// # ]"#;
/// let chart = ChartOfAccounts::from_json(chart_json).unwrap();
/// let mut ledger = Ledger::new(chart, FixedClock(Timestamp(0)), IdGenerator::new(1));
/// let till = ledger.chart().get_by_code("1010").unwrap().id();
/// let revenue = ledger.chart().get_by_code("4000").unwrap().id();
/// let equity = ledger.chart().get_by_code("3000").unwrap().id();
/// let kes = Currency::new("KES", 2).unwrap();
///
/// let mut calendar = FiscalCalendar::new();
/// let june = Period::new(
///     PeriodId(1),
///     Date::new(2024, 6, 1).unwrap(),
///     Date::new(2024, 6, 30).unwrap(),
///     "June 2024",
/// ).unwrap();
/// calendar.insert(june.clone()).unwrap();
/// calendar.set_retained_earnings(equity);
///
/// let draft = ledger
///     .draft(Date::new(2024, 6, 15).unwrap(), "fee")
///     .debit(till, Money::new(1_000, kes))
///     .credit(revenue, Money::new(1_000, kes));
/// ledger.post(draft).unwrap();
///
/// let mut locks = LockRegistry::new();
/// close_period(&june, &calendar, &mut locks, &mut ledger).unwrap();
/// assert!(locks.is_locked(june.id()));
/// assert_eq!(
///     ledger.normal_balances(equity).unwrap().get(&kes),
///     Some(&1_000)
/// );
/// ```
pub fn close_period<C: Clock>(
    period: &Period,
    calendar: &FiscalCalendar,
    locks: &mut LockRegistry,
    ledger: &mut Ledger<C>,
) -> Result<Option<EntryId>, ClosePeriodError> {
    if locks.is_locked(period.id()) {
        return Ok(None);
    }
    let draft = closing_entry_for(period, calendar, ledger)?;
    let id = ledger.post(draft)?;
    locks.lock(period.id());
    Ok(Some(id))
}

fn leg(
    draft: Draft,
    account: AccountId,
    direction: Direction,
    amount: daftari_core::Money,
) -> Draft {
    match direction {
        Direction::Debit => draft.debit(account, amount),
        Direction::Credit => draft.credit(account, amount),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::period::PeriodId;
    use daftari_core::{ChartOfAccounts, Currency, Date, Money, Timestamp};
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

    fn june() -> Period {
        Period::new(PeriodId(1), d(6, 1), d(6, 30), "June 2024").unwrap()
    }

    #[test]
    fn missing_retained_earnings_is_reported_before_touching_the_ledger() {
        let calendar = FiscalCalendar::new();
        let ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let err = closing_entry_for(&june(), &calendar, &ledger).unwrap_err();
        assert_eq!(err, ClosingError::MissingRetainedEarnings);
    }

    #[test]
    fn closing_zeroes_revenue_into_retained_earnings() {
        let mut calendar = FiscalCalendar::new();
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        calendar.set_retained_earnings(equity);
        let draft = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(draft).unwrap();

        let closing = closing_entry_for(&june(), &calendar, &ledger).unwrap();
        ledger.post(closing).unwrap();

        // Revenue is zeroed; equity received the credit.
        assert_eq!(
            ledger
                .raw_balances_as_of(revenue, d(6, 30))
                .unwrap()
                .get(&kes())
                .copied()
                .unwrap_or(0),
            0
        );
        assert_eq!(
            ledger.normal_balances(equity).unwrap().get(&kes()),
            Some(&1_000)
        );
        assert!(ledger.is_zero_sum().unwrap());
    }

    #[test]
    fn closing_nets_revenue_and_expense_into_retained_earnings() {
        let mut calendar = FiscalCalendar::new();
        // Chart fixture has no expense account; add one via a fresh chart with
        // an expense leaf for this test.
        let mut extended = chart();
        extended
            .insert(daftari_core::Account::new(
                daftari_core::AccountId(95),
                "5000",
                "Rent expense",
                AccountType::Expense,
                None,
                None,
            ))
            .unwrap();
        let mut ledger = Ledger::new(extended, FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        let expense = ledger.chart().get_by_code("5000").unwrap().id();
        calendar.set_retained_earnings(equity);

        let income = ledger
            .draft(d(6, 10), "fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(income).unwrap();
        let rent = ledger
            .draft(d(6, 20), "rent")
            .debit(expense, Money::new(400, kes()))
            .credit(payable, Money::new(400, kes()));
        ledger.post(rent).unwrap();

        let closing = closing_entry_for(&june(), &calendar, &ledger).unwrap();
        ledger.post(closing).unwrap();

        // Net income 600 lands in equity.
        assert_eq!(
            ledger.normal_balances(equity).unwrap().get(&kes()),
            Some(&600)
        );
        assert!(ledger.is_zero_sum().unwrap());
    }

    #[test]
    fn close_period_posts_the_entry_and_locks_the_period() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(june()).unwrap();
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        calendar.set_retained_earnings(equity);
        let draft = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(draft).unwrap();

        let mut locks = LockRegistry::new();
        assert!(!locks.is_locked(PeriodId(1)));
        close_period(&june(), &calendar, &mut locks, &mut ledger).unwrap();
        assert!(locks.is_locked(PeriodId(1)));
        assert_eq!(
            ledger.normal_balances(equity).unwrap().get(&kes()),
            Some(&1_000)
        );
    }

    #[test]
    fn closing_an_already_closed_period_is_a_no_op() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(june()).unwrap();
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        calendar.set_retained_earnings(equity);
        let draft = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(draft).unwrap();

        let mut locks = LockRegistry::new();
        let first = close_period(&june(), &calendar, &mut locks, &mut ledger).unwrap();
        assert!(first.is_some());
        let after_first_close = ledger.log().len();
        let retained_after_first = ledger.normal_balances(equity).unwrap();

        // A second close call is a pure no-op: no new event, no changed
        // balances, and it reports Ok(None) rather than an error.
        let second = close_period(&june(), &calendar, &mut locks, &mut ledger).unwrap();
        assert!(second.is_none());
        assert_eq!(ledger.log().len(), after_first_close);
        assert_eq!(
            ledger.normal_balances(equity).unwrap(),
            retained_after_first
        );
    }

    #[test]
    fn revenue_and_expense_read_zero_after_close_and_prior_periods_are_untouched() {
        let mut calendar = FiscalCalendar::new();
        let may = Period::new(PeriodId(2), d(5, 1), d(5, 31), "May 2024").unwrap();
        calendar.insert(may.clone()).unwrap();
        calendar.insert(june()).unwrap();
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        calendar.set_retained_earnings(equity);

        // May is closed first, rolling 500 into equity.
        let may_fee = ledger
            .draft(d(5, 15), "may fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(may_fee).unwrap();
        let mut locks = LockRegistry::new();
        close_period(&may, &calendar, &mut locks, &mut ledger).unwrap();
        let equity_after_may = ledger.normal_balances(equity).unwrap();
        assert_eq!(equity_after_may.get(&kes()), Some(&500));

        // June has its own revenue; pre-close it reads nonzero.
        let june_fee = ledger
            .draft(d(6, 15), "june fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(june_fee).unwrap();
        let pre_close_movement = ledger.balance_between(revenue, d(6, 1), d(6, 30)).unwrap();
        assert_eq!(pre_close_movement.get(&kes()), Some(&1_000));

        close_period(&june(), &calendar, &mut locks, &mut ledger).unwrap();

        // Post-close: June's movement nets to zero.
        let post_close_movement = ledger.balance_between(revenue, d(6, 1), d(6, 30)).unwrap();
        assert!(post_close_movement.get(&kes()).copied().unwrap_or(0) == 0);

        // May's already-closed balance is completely untouched by June's close.
        assert_eq!(
            ledger.balance_between(revenue, d(5, 1), d(5, 31)).unwrap(),
            std::collections::BTreeMap::new()
        );
        assert_eq!(
            ledger.normal_balances(equity).unwrap().get(&kes()),
            Some(&1_500)
        );
    }

    #[test]
    fn a_post_into_a_closed_period_is_rejected_by_the_guard() {
        let mut calendar = FiscalCalendar::new();
        calendar.insert(june()).unwrap();
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        calendar.set_retained_earnings(equity);
        let opening = ledger
            .draft(d(6, 15), "fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(opening).unwrap();

        let mut locks = LockRegistry::new();
        close_period(&june(), &calendar, &mut locks, &mut ledger).unwrap();

        // A late entry trying to land back in June is rejected by the guard,
        // using the same lock the close established.
        let late = ledger
            .draft(d(6, 20), "late correction")
            .debit(till, Money::new(50, kes()))
            .credit(revenue, Money::new(50, kes()));
        let err = crate::post_guarded(&calendar, &locks, &mut ledger, late).unwrap_err();
        assert!(matches!(
            err,
            crate::GuardedPostError::Locked(crate::GuardError::PeriodLocked {
                period: PeriodId(1),
                ..
            })
        ));
        // Equity is unaffected by the rejected attempt.
        assert_eq!(
            ledger.normal_balances(equity).unwrap().get(&kes()),
            Some(&1_000)
        );
    }

    #[test]
    fn close_period_failure_leaves_the_period_unlocked() {
        let calendar = FiscalCalendar::new();
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let mut locks = LockRegistry::new();
        // No retained-earnings account configured: closing must fail.
        let err = close_period(&june(), &calendar, &mut locks, &mut ledger).unwrap_err();
        assert!(matches!(err, ClosePeriodError::Closing(_)));
        assert!(!locks.is_locked(PeriodId(1)));
        assert!(ledger.log().is_empty());
    }

    #[test]
    fn closing_balances_each_currency_independently() {
        let mut calendar = FiscalCalendar::new();
        let mut ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        calendar.set_retained_earnings(equity);
        let usd = daftari_core::Currency::new("USD", 2).unwrap();

        let kes_fee = ledger
            .draft(d(6, 10), "kes fee")
            .debit(till, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(kes_fee).unwrap();
        let usd_fee = ledger
            .draft(d(6, 12), "usd fee")
            .debit(usd_account, Money::new(300, usd))
            .credit(revenue, Money::new(300, usd));
        ledger.post(usd_fee).unwrap();

        let closing = closing_entry_for(&june(), &calendar, &ledger).unwrap();
        ledger.post(closing).unwrap();

        // Each currency zeroes and rolls up independently; neither leaks into
        // the other.
        assert_eq!(
            ledger
                .raw_balances_as_of(revenue, d(6, 30))
                .unwrap()
                .get(&kes()),
            Some(&0)
        );
        assert_eq!(
            ledger
                .raw_balances_as_of(revenue, d(6, 30))
                .unwrap()
                .get(&usd),
            Some(&0)
        );
        assert_eq!(
            ledger.normal_balances(equity).unwrap().get(&kes()),
            Some(&1_000)
        );
        assert_eq!(
            ledger.normal_balances(equity).unwrap().get(&usd),
            Some(&300)
        );
        assert!(ledger.is_zero_sum().unwrap());
    }

    #[test]
    fn an_account_with_no_movement_in_the_period_produces_no_legs_for_it() {
        let mut calendar = FiscalCalendar::new();
        let ledger = Ledger::new(chart(), FixedClock(Timestamp(0)), IdGenerator::new(1));
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        calendar.set_retained_earnings(equity);
        // No postings at all this period.
        let closing = closing_entry_for(&june(), &calendar, &ledger).unwrap();
        assert_eq!(closing.leg_value_dates().len(), 0);
    }
}
