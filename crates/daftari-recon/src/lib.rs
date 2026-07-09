//! Bank statement reconciliation for daftari: ingesting external statement
//! lines, normalising them, and matching them against ledger postings.

mod line;

pub use line::{StatementLine, StatementLineId};
