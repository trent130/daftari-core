use serde::{Deserialize, Serialize};

use crate::currency::Currency;

/// Opaque identifier for an account within one chart of accounts.
///
/// Identifiers are assigned by the caller (typically a deterministic sequence);
/// this type never generates values itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AccountId(pub u64);

/// The side of the ledger a balance naturally sits on.
///
/// This is both the "normal balance" side of an account type and, from Phase 4
/// onward, the direction of a posting.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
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

/// A single account in the chart.
///
/// `code` is the human-facing identifier ("1000", "1000.01") and is unique within a
/// chart; `parent` links the account into the hierarchy; `currency` of `None` means
/// the account accepts postings in any currency, while `Some` restricts it to one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    id: AccountId,
    code: String,
    name: String,
    account_type: AccountType,
    parent: Option<AccountId>,
    currency: Option<Currency>,
    contra: bool,
}

impl Account {
    /// Builds an account. No validation happens here beyond carrying the fields;
    /// hierarchy and uniqueness rules are enforced when the account is inserted into
    /// a chart.
    pub fn new(
        id: AccountId,
        code: impl Into<String>,
        name: impl Into<String>,
        account_type: AccountType,
        parent: Option<AccountId>,
        currency: Option<Currency>,
    ) -> Self {
        Self {
            id,
            code: code.into(),
            name: name.into(),
            account_type,
            parent,
            currency,
            contra: false,
        }
    }

    /// Marks the account as a contra account and returns it. A contra account
    /// offsets its own category (accumulated depreciation against assets, sales
    /// returns against revenue) and therefore carries its normal balance on the
    /// opposite side of its type.
    pub fn contra(mut self) -> Self {
        self.contra = true;
        self
    }

    /// Returns true when the account is a contra account.
    pub fn is_contra(&self) -> bool {
        self.contra
    }

    /// Returns true when a posting denominated in `currency` may be recorded against
    /// this account. A single-currency account (currency `Some`) accepts only its own
    /// currency; a multi-currency account (currency `None`) accepts any currency.
    pub fn accepts_currency(&self, currency: Currency) -> bool {
        match self.currency {
            Some(own) => own == currency,
            None => true,
        }
    }

    /// Returns the side this account normally carries its balance on: the type's
    /// normal side, inverted for contra accounts.
    pub fn normal_side(&self) -> Direction {
        if self.contra {
            self.account_type.normal_side().opposite()
        } else {
            self.account_type.normal_side()
        }
    }

    /// Returns the account's identifier.
    pub fn id(&self) -> AccountId {
        self.id
    }

    /// Returns the human-facing account code.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Returns the display name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Returns the fundamental category of the account.
    pub fn account_type(&self) -> AccountType {
        self.account_type
    }

    /// Returns the parent account, if this account is not a root.
    pub fn parent(&self) -> Option<AccountId> {
        self.parent
    }

    /// Returns the fixed currency of the account, or `None` for a multi-currency
    /// account.
    pub fn currency(&self) -> Option<Currency> {
        self.currency
    }

    /// Overwrites the parent link without validation. Chart-level invariants (parent
    /// existence, type match, acyclicity) are the caller's responsibility; only
    /// [`ChartOfAccounts::set_parent`](crate::ChartOfAccounts::set_parent) should
    /// call this.
    pub(crate) fn set_parent_unchecked(&mut self, parent: Option<AccountId>) {
        self.parent = parent;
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
    fn account_carries_its_fields() {
        let kes = Currency::new("KES", 2).unwrap();
        let a = Account::new(
            AccountId(1),
            "1000",
            "Cash",
            AccountType::Asset,
            None,
            Some(kes),
        );
        assert_eq!(a.id(), AccountId(1));
        assert_eq!(a.code(), "1000");
        assert_eq!(a.name(), "Cash");
        assert_eq!(a.account_type(), AccountType::Asset);
        assert_eq!(a.parent(), None);
        assert_eq!(a.currency(), Some(kes));
    }

    #[test]
    fn parent_and_currency_are_optional() {
        let child = Account::new(
            AccountId(2),
            "1000.01",
            "Petty cash",
            AccountType::Asset,
            Some(AccountId(1)),
            None,
        );
        assert_eq!(child.parent(), Some(AccountId(1)));
        assert_eq!(child.currency(), None);
    }

    #[test]
    fn contra_account_inverts_its_types_normal_side() {
        let depreciation = Account::new(
            AccountId(3),
            "1500",
            "Accumulated depreciation",
            AccountType::Asset,
            None,
            None,
        )
        .contra();
        assert!(depreciation.is_contra());
        assert_eq!(depreciation.normal_side(), Direction::Credit);

        let returns = Account::new(
            AccountId(4),
            "4100",
            "Sales returns",
            AccountType::Revenue,
            None,
            None,
        )
        .contra();
        assert_eq!(returns.normal_side(), Direction::Debit);
    }

    #[test]
    fn non_contra_account_uses_its_types_normal_side() {
        let cash = Account::new(AccountId(1), "1000", "Cash", AccountType::Asset, None, None);
        assert!(!cash.is_contra());
        assert_eq!(cash.normal_side(), Direction::Debit);
    }

    #[test]
    fn single_currency_account_rejects_foreign_postings() {
        let kes = Currency::new("KES", 2).unwrap();
        let usd = Currency::new("USD", 2).unwrap();
        let cash = Account::new(
            AccountId(1),
            "1000",
            "Cash",
            AccountType::Asset,
            None,
            Some(kes),
        );
        assert!(cash.accepts_currency(kes));
        assert!(!cash.accepts_currency(usd));
    }

    #[test]
    fn multi_currency_account_accepts_any_currency() {
        let kes = Currency::new("KES", 2).unwrap();
        let jpy = Currency::new("JPY", 0).unwrap();
        let clearing = Account::new(
            AccountId(2),
            "1900",
            "FX clearing",
            AccountType::Asset,
            None,
            None,
        );
        assert!(clearing.accepts_currency(kes));
        assert!(clearing.accepts_currency(jpy));
    }

    #[test]
    fn opposite_flips_the_side() {
        assert_eq!(Direction::Debit.opposite(), Direction::Credit);
        assert_eq!(Direction::Credit.opposite(), Direction::Debit);
    }
}
