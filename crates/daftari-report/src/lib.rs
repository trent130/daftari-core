//! Reporting support for daftari: multi-currency valuation, FX gain/loss, and
//! (in later phases) reconciliation matching and standard reports.

mod valuation;

pub use valuation::{valuation, ValuationError};
