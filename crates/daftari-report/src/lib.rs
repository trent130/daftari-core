//! Reporting support for daftari: multi-currency valuation, FX gain/loss, and
//! (in later phases) reconciliation matching and standard reports.

mod dated_rates;
mod fx_change;
mod valuation;

pub use dated_rates::{DatedRateError, DatedRateTable};
pub use fx_change::{fx_gain_loss, realised_fx_gain_loss, unrealised_fx_gain_loss};
pub use valuation::{valuation, ValuationError};
