/// The side of the ledger a balance naturally sits on.
///
/// This is both the "normal balance" side of an account type and, from Phase 4
/// onward, the direction of a posting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Direction {
    /// The left side: increases assets and expenses.
    Debit,
    /// The right side: increases liabilities, equity, and revenue.
    Credit,
}

impl Direction {
    /// Returns the opposite side.
    pub fn opposite(&self) -> Self {
        match self {
            Direction::Debit => Direction::Credit,
            Direction::Credit => Direction::Debit,
        }
    }
}

/// The five fundamental account categories of double-entry bookkeeping.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AccountType {
    /// Resources owned: cash, receivables, inventory.
    Asset,
    /// Obligations owed: payables, loans.
    Liability,
    /// The owners' residual claim.
    Equity,
    /// Income earned in the period.
    Revenue,
    /// Costs incurred in the period.
    Expense,
}

impl AccountType {
    /// Returns the side on which this account type normally carries its balance:
    /// debit for assets and expenses, credit for liabilities, equity, and revenue.
    pub fn normal_side(&self) -> Direction {
        match self {
            AccountType::Asset | AccountType::Expense => Direction::Debit,
            AccountType::Liability | AccountType::Equity | AccountType::Revenue => {
                Direction::Credit
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_and_expenses_are_normally_debit() {
        assert_eq!(AccountType::Asset.normal_side(), Direction::Debit);
        assert_eq!(AccountType::Expense.normal_side(), Direction::Debit);
    }

    #[test]
    fn liabilities_equity_and_revenue_are_normally_credit() {
        assert_eq!(AccountType::Liability.normal_side(), Direction::Credit);
        assert_eq!(AccountType::Equity.normal_side(), Direction::Credit);
        assert_eq!(AccountType::Revenue.normal_side(), Direction::Credit);
    }

    #[test]
    fn opposite_flips_the_side() {
        assert_eq!(Direction::Debit.opposite(), Direction::Credit);
        assert_eq!(Direction::Credit.opposite(), Direction::Debit);
    }
}
