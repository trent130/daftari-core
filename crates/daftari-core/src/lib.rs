//! Core ledger primitives for Daftari.
//!
//! All monetary amounts are exact integer minor units; the crate contains no floating
//! point in any money path. Library code never reads the wall clock and never depends
//! on `HashMap` iteration order for observable output.

mod currency;
mod error;
mod money;
mod rounding;

pub use currency::{Currency, CurrencyError, MAX_EXPONENT};
pub use error::MoneyError;
pub use money::Money;
pub use rounding::{round_div, Rounding};
