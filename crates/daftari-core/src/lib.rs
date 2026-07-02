//! Core ledger primitives for Daftari.
//!
//! All monetary amounts are exact integer minor units; the crate contains no floating
//! point in any money path. Library code never reads the wall clock and never depends
//! on `HashMap` iteration order for observable output.

#[cfg(test)]
mod tests {
    #[test]
    fn workspace_compiles_and_runs_tests() {
        assert_eq!(2 + 2, 4);
    }
}
