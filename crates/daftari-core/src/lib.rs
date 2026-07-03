//! Core ledger primitives for Daftari.
//!
//! All monetary amounts are exact integer minor units; the crate contains no floating
//! point in any money path. Library code never reads the wall clock and never depends
//! on `HashMap` iteration order for observable output.
//!
//! ```
//! use daftari_core::{Currency, Money, Rounding};
//!
//! let kes = Currency::new("KES", 2)?;
//! let gross = Money::parse("1500.00 KES", kes)?;
//! let vat = gross.mul_ratio(16, 116, Rounding::HalfEven)?;
//! assert_eq!(vat.to_string(), "206.90 KES");
//! assert_eq!(gross.sub(&vat)?.to_string(), "1293.10 KES");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod account;
mod chart;
mod currency;
mod date;
mod error;
mod fx;
mod journal;
mod money;
mod rate;
mod registry;
mod rounding;
mod timestamp;

pub use account::{Account, AccountId, AccountType, Direction};
pub use chart::{ChartError, ChartOfAccounts};
pub use currency::{Currency, CurrencyError, MAX_EXPONENT};
pub use date::{Date, DateError, DateRange, InvertedRange};
pub use error::MoneyError;
pub use fx::{convert, FxError, RateTable};
pub use journal::{entries_from_json, EntryBuilder, EntryError, EntryId, JournalEntry, Posting};
pub use money::Money;
pub use rate::{Rate, RateError};
pub use registry::{CurrencyRegistry, RegistryError};
pub use rounding::{round_div, Rounding};
pub use timestamp::Timestamp;
