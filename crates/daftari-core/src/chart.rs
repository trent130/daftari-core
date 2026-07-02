use std::collections::BTreeMap;

use thiserror::Error;

use crate::account::{Account, AccountId, AccountType};

/// Errors produced when building or modifying a [`ChartOfAccounts`].
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ChartError {
    /// An account was inserted with an id already present in the chart.
    #[error("account id {0:?} already exists")]
    DuplicateId(AccountId),
    /// An account was inserted with a code already used by another account.
    #[error("account code {0:?} already exists")]
    DuplicateCode(String),
    /// An account referenced a parent id not present in the chart.
    #[error("parent account {0:?} does not exist")]
    MissingParent(AccountId),
    /// An account's type differed from its parent's type. Rollups sum a subtree
    /// into the parent, which is only meaningful within one category.
    #[error("account type {child:?} does not match parent type {parent:?}")]
    ParentTypeMismatch {
        /// The type of the account being inserted.
        child: AccountType,
        /// The type of the referenced parent.
        parent: AccountType,
    },
}

/// The set of accounts a ledger posts against, indexed by id and by code.
///
/// Both indexes are `BTreeMap`s, so every traversal of the chart is
/// deterministically ordered.
#[derive(Debug, Clone, Default)]
pub struct ChartOfAccounts {
    by_id: BTreeMap<AccountId, Account>,
    id_by_code: BTreeMap<String, AccountId>,
}

impl ChartOfAccounts {
    /// Returns an empty chart.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inserts an account. Errors with [`ChartError::DuplicateId`] or
    /// [`ChartError::DuplicateCode`] when either key is already taken, with
    /// [`ChartError::MissingParent`] when the referenced parent is not in the chart,
    /// and with [`ChartError::ParentTypeMismatch`] when the parent's type differs.
    /// The chart is unchanged on error.
    pub fn insert(&mut self, account: Account) -> Result<(), ChartError> {
        if self.by_id.contains_key(&account.id()) {
            return Err(ChartError::DuplicateId(account.id()));
        }
        if self.id_by_code.contains_key(account.code()) {
            return Err(ChartError::DuplicateCode(account.code().to_owned()));
        }
        if let Some(parent_id) = account.parent() {
            let parent = self
                .by_id
                .get(&parent_id)
                .ok_or(ChartError::MissingParent(parent_id))?;
            if parent.account_type() != account.account_type() {
                return Err(ChartError::ParentTypeMismatch {
                    child: account.account_type(),
                    parent: parent.account_type(),
                });
            }
        }
        self.id_by_code
            .insert(account.code().to_owned(), account.id());
        self.by_id.insert(account.id(), account);
        Ok(())
    }

    /// Looks up an account by id.
    pub fn get(&self, id: AccountId) -> Option<&Account> {
        self.by_id.get(&id)
    }

    /// Looks up an account by its human-facing code.
    pub fn get_by_code(&self, code: &str) -> Option<&Account> {
        self.id_by_code.get(code).and_then(|id| self.by_id.get(id))
    }

    /// Returns the number of accounts in the chart.
    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    /// Returns true when the chart contains no accounts.
    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::account::AccountType;

    fn cash(id: u64, code: &str) -> Account {
        Account::new(AccountId(id), code, "Cash", AccountType::Asset, None, None)
    }

    #[test]
    fn insert_then_lookup_by_id_and_code() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(cash(1, "1000")).unwrap();
        assert_eq!(chart.get(AccountId(1)).unwrap().code(), "1000");
        assert_eq!(chart.get_by_code("1000").unwrap().id(), AccountId(1));
        assert_eq!(chart.len(), 1);
    }

    #[test]
    fn duplicate_code_is_rejected_and_chart_unchanged() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(cash(1, "1000")).unwrap();
        let err = chart.insert(cash(2, "1000")).unwrap_err();
        assert_eq!(err, ChartError::DuplicateCode("1000".to_owned()));
        assert_eq!(chart.len(), 1);
        assert_eq!(chart.get(AccountId(2)), None);
    }

    #[test]
    fn duplicate_id_is_rejected() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(cash(1, "1000")).unwrap();
        let err = chart.insert(cash(1, "2000")).unwrap_err();
        assert_eq!(err, ChartError::DuplicateId(AccountId(1)));
        assert_eq!(chart.get_by_code("2000"), None);
    }

    fn asset(id: u64, code: &str, parent: Option<AccountId>) -> Account {
        Account::new(AccountId(id), code, code, AccountType::Asset, parent, None)
    }

    #[test]
    fn child_with_matching_parent_type_is_accepted() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(asset(1, "1000", None)).unwrap();
        chart
            .insert(asset(2, "1000.01", Some(AccountId(1))))
            .unwrap();
        assert_eq!(
            chart.get(AccountId(2)).unwrap().parent(),
            Some(AccountId(1))
        );
    }

    #[test]
    fn child_with_differing_parent_type_is_rejected() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(asset(1, "1000", None)).unwrap();
        let liability = Account::new(
            AccountId(2),
            "2000",
            "Loan",
            AccountType::Liability,
            Some(AccountId(1)),
            None,
        );
        assert_eq!(
            chart.insert(liability),
            Err(ChartError::ParentTypeMismatch {
                child: AccountType::Liability,
                parent: AccountType::Asset,
            })
        );
        assert_eq!(chart.len(), 1);
    }

    #[test]
    fn missing_parent_is_rejected() {
        let mut chart = ChartOfAccounts::new();
        assert_eq!(
            chart.insert(asset(1, "1000", Some(AccountId(99)))),
            Err(ChartError::MissingParent(AccountId(99)))
        );
        assert!(chart.is_empty());
    }

    #[test]
    fn lookup_misses_return_none() {
        let chart = ChartOfAccounts::new();
        assert!(chart.is_empty());
        assert_eq!(chart.get(AccountId(9)), None);
        assert_eq!(chart.get_by_code("9999"), None);
    }
}
