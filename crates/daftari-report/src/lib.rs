//! Reporting support for daftari: multi-currency valuation, FX gain/loss, and
//! (in later phases) reconciliation matching and standard reports.

mod fx_change;
mod valuation;

pub use fx_change::fx_gain_loss;
pub use valuation::{valuation, ValuationError};
