//! Bank statement reconciliation for daftari: ingesting external statement
//! lines, normalising them, and matching them against ledger postings.

mod line;
mod sign;
mod statement;

pub use line::{StatementLine, StatementLineId};
pub use sign::{normalize_sign, NormalizedAmount};
pub use statement::{LoadError, Statement};
