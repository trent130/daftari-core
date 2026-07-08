//! Fiscal calendar and period management for daftari.
//!
//! A `Period` is a named, inclusive span of dates; a `FiscalCalendar` holds an
//! ordered, non-overlapping set of them and answers "which period does this
//! date belong to."

mod calendar;
mod close;
mod generate;
mod guard;
mod lock;
mod period;

pub use calendar::{CalendarError, FiscalCalendar};
pub use close::{close_period, closing_entry_for, ClosePeriodError, ClosingError};
pub use generate::{fiscal_year_periods, monthly_periods};
pub use guard::{check_lock, post_guarded, GuardError, GuardedPostError};
pub use lock::LockRegistry;
pub use period::{InvertedPeriod, Period, PeriodId};
