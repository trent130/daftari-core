use std::collections::BTreeMap;

use serde::Deserialize;
use thiserror::Error;

use crate::account::{Account, AccountId, AccountType};
use crate::currency::Currency;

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
    /// A re-parenting operation targeted an account id not present in the chart.
    #[error("account {0:?} does not exist")]
    UnknownAccount(AccountId),
    /// A parent assignment would make an account its own ancestor.
    #[error("assigning parent {parent:?} to {child:?} would create a cycle")]
    Cycle {
        /// The account being re-parented.
        child: AccountId,
        /// The proposed parent.
        parent: AccountId,
    },
    /// A chart fixture could not be parsed as JSON in the expected shape.
    #[error("malformed chart fixture: {0}")]
    MalformedFixture(String),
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

/// Wire form of one account in a chart fixture. `type` is the lower-case category
/// name; `contra` and `currency` are optional.
#[derive(Deserialize)]
struct AccountRepr {
    id: u64,
    code: String,
    name: String,
    #[serde(rename = "type")]
    account_type: AccountTypeRepr,
    #[serde(default)]
    parent: Option<u64>,
    #[serde(default)]
    currency: Option<Currency>,
    #[serde(default)]
    contra: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum AccountTypeRepr {
    Asset,
    Liability,
    Equity,
    Revenue,
    Expense,
}

impl From<AccountTypeRepr> for AccountType {
    fn from(repr: AccountTypeRepr) -> Self {
        match repr {
            AccountTypeRepr::Asset => AccountType::Asset,
            AccountTypeRepr::Liability => AccountType::Liability,
            AccountTypeRepr::Equity => AccountType::Equity,
            AccountTypeRepr::Revenue => AccountType::Revenue,
            AccountTypeRepr::Expense => AccountType::Expense,
        }
    }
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

    /// Re-parents an existing account, or detaches it when `parent` is `None`.
    ///
    /// The new parent must exist, must share the account's type, and must not be the
    /// account itself or any of its descendants; violating the last rule errors with
    /// [`ChartError::Cycle`]. Insertion alone cannot create a cycle (a new account is
    /// nobody's ancestor), so this is the only place the check is needed.
    pub fn set_parent(
        &mut self,
        child: AccountId,
        parent: Option<AccountId>,
    ) -> Result<(), ChartError> {
        let child_type = self
            .by_id
            .get(&child)
            .ok_or(ChartError::UnknownAccount(child))?
            .account_type();
        if let Some(parent_id) = parent {
            let parent_account = self
                .by_id
                .get(&parent_id)
                .ok_or(ChartError::MissingParent(parent_id))?;
            if parent_account.account_type() != child_type {
                return Err(ChartError::ParentTypeMismatch {
                    child: child_type,
                    parent: parent_account.account_type(),
                });
            }
            // Walk from the proposed parent to the root; meeting `child` on the way
            // means `parent` is inside `child`'s subtree.
            let mut cursor = Some(parent_id);
            while let Some(current) = cursor {
                if current == child {
                    return Err(ChartError::Cycle {
                        child,
                        parent: parent_id,
                    });
                }
                cursor = self.by_id.get(&current).and_then(|a| a.parent());
            }
        }
        let account = self.by_id.get_mut(&child).expect("existence checked above");
        account.set_parent_unchecked(parent);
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

    /// Returns the direct children of `parent`, sorted by account code. The order is
    /// stable across runs and independent of insertion order.
    pub fn children_of(&self, parent: AccountId) -> Vec<&Account> {
        let mut children: Vec<&Account> = self
            .by_id
            .values()
            .filter(|a| a.parent() == Some(parent))
            .collect();
        children.sort_by_key(|a| a.code().to_owned());
        children
    }

    /// Returns every account in `root`'s subtree, excluding `root` itself, in
    /// depth-first order with siblings visited in code order. The order is stable
    /// across runs and independent of insertion order.
    pub fn descendants_of(&self, root: AccountId) -> Vec<&Account> {
        let mut result = Vec::new();
        // Depth-first with an explicit stack; children are pushed in reverse code
        // order so they pop in code order.
        let mut stack: Vec<AccountId> = self
            .children_of(root)
            .iter()
            .rev()
            .map(|a| a.id())
            .collect();
        while let Some(id) = stack.pop() {
            let account = self.by_id.get(&id).expect("child ids come from the chart");
            result.push(account);
            stack.extend(self.children_of(id).iter().rev().map(|a| a.id()));
        }
        result
    }

    /// Builds a chart from a JSON fixture: an array of account objects with `id`,
    /// `code`, `name`, `type`, and optional `parent`, `currency`, and `contra`
    /// fields. Accounts are inserted in array order, so parents must precede their
    /// children. Errors with [`ChartError::MalformedFixture`] on parse failure and
    /// with the usual insertion errors on invariant violations.
    pub fn from_json(json: &str) -> Result<Self, ChartError> {
        let reprs: Vec<AccountRepr> =
            serde_json::from_str(json).map_err(|e| ChartError::MalformedFixture(e.to_string()))?;
        let mut chart = Self::new();
        for repr in reprs {
            let mut account = Account::new(
                AccountId(repr.id),
                repr.code,
                repr.name,
                repr.account_type.into(),
                repr.parent.map(AccountId),
                repr.currency,
            );
            if repr.contra {
                account = account.contra();
            }
            chart.insert(account)?;
        }
        Ok(chart)
    }

    /// Iterates every account id in the chart in ascending order.
    pub fn account_ids(&self) -> impl Iterator<Item = AccountId> + '_ {
        self.by_id.keys().copied()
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
    fn set_parent_rejects_a_direct_cycle() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(asset(1, "1000", None)).unwrap();
        assert_eq!(
            chart.set_parent(AccountId(1), Some(AccountId(1))),
            Err(ChartError::Cycle {
                child: AccountId(1),
                parent: AccountId(1),
            })
        );
    }

    #[test]
    fn set_parent_rejects_an_indirect_cycle() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(asset(1, "1000", None)).unwrap();
        chart.insert(asset(2, "1100", Some(AccountId(1)))).unwrap();
        chart.insert(asset(3, "1110", Some(AccountId(2)))).unwrap();
        // Hanging the root under its grandchild would close the loop 1 -> 3 -> 2 -> 1.
        assert_eq!(
            chart.set_parent(AccountId(1), Some(AccountId(3))),
            Err(ChartError::Cycle {
                child: AccountId(1),
                parent: AccountId(3),
            })
        );
        // The failed attempt must not have modified the tree.
        assert_eq!(chart.get(AccountId(1)).unwrap().parent(), None);
    }

    #[test]
    fn set_parent_allows_moves_within_a_valid_deep_tree() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(asset(1, "1000", None)).unwrap();
        chart.insert(asset(2, "1100", Some(AccountId(1)))).unwrap();
        chart.insert(asset(3, "1110", Some(AccountId(2)))).unwrap();
        chart.insert(asset(4, "1200", Some(AccountId(1)))).unwrap();
        // Moving a leaf across the tree is legal.
        chart.set_parent(AccountId(3), Some(AccountId(4))).unwrap();
        assert_eq!(
            chart.get(AccountId(3)).unwrap().parent(),
            Some(AccountId(4))
        );
        // Detaching is legal too.
        chart.set_parent(AccountId(3), None).unwrap();
        assert_eq!(chart.get(AccountId(3)).unwrap().parent(), None);
    }

    #[test]
    fn children_are_sorted_by_code_regardless_of_insertion_order() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(asset(1, "1000", None)).unwrap();
        // Insert children out of code order and with ids out of order.
        chart.insert(asset(5, "1300", Some(AccountId(1)))).unwrap();
        chart.insert(asset(2, "1100", Some(AccountId(1)))).unwrap();
        chart.insert(asset(9, "1200", Some(AccountId(1)))).unwrap();
        let codes: Vec<&str> = chart
            .children_of(AccountId(1))
            .iter()
            .map(|a| a.code())
            .collect();
        assert_eq!(codes, ["1100", "1200", "1300"]);
    }

    #[test]
    fn a_leaf_has_no_children_or_descendants() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(asset(1, "1000", None)).unwrap();
        assert!(chart.children_of(AccountId(1)).is_empty());
        assert!(chart.descendants_of(AccountId(1)).is_empty());
    }

    #[test]
    fn descendants_walk_the_subtree_depth_first_in_code_order() {
        let mut chart = ChartOfAccounts::new();
        chart.insert(asset(1, "1000", None)).unwrap();
        chart.insert(asset(3, "1200", Some(AccountId(1)))).unwrap();
        chart.insert(asset(2, "1100", Some(AccountId(1)))).unwrap();
        chart.insert(asset(4, "1110", Some(AccountId(2)))).unwrap();
        chart.insert(asset(5, "1210", Some(AccountId(3)))).unwrap();
        let codes: Vec<&str> = chart
            .descendants_of(AccountId(1))
            .iter()
            .map(|a| a.code())
            .collect();
        assert_eq!(codes, ["1100", "1110", "1200", "1210"]);
    }

    #[test]
    fn from_json_loads_the_sample_fixture() {
        let json = include_str!("../../../fixtures/chart.json");
        let chart = ChartOfAccounts::from_json(json).unwrap();
        assert_eq!(chart.len(), 8);
        let cash = chart.get_by_code("1000").unwrap();
        assert_eq!(cash.name(), "Cash and bank");
        assert_eq!(cash.account_type(), AccountType::Asset);
        let mpesa = chart.get_by_code("1010").unwrap();
        assert_eq!(mpesa.parent(), Some(cash.id()));
        assert_eq!(mpesa.currency().unwrap().code(), "KES");
        let depreciation = chart.get_by_code("1510").unwrap();
        assert!(depreciation.is_contra());
    }

    #[test]
    fn from_json_rejects_malformed_fixtures() {
        assert!(matches!(
            ChartOfAccounts::from_json("not json"),
            Err(ChartError::MalformedFixture(_))
        ));
        let bad_type = r#"[{"id":1,"code":"1000","name":"Cash","type":"treasure"}]"#;
        assert!(matches!(
            ChartOfAccounts::from_json(bad_type),
            Err(ChartError::MalformedFixture(_))
        ));
    }

    #[test]
    fn from_json_surfaces_invariant_violations() {
        let orphan = r#"[{"id":1,"code":"1000","name":"Cash","type":"asset","parent":9}]"#;
        assert_eq!(
            ChartOfAccounts::from_json(orphan).unwrap_err(),
            ChartError::MissingParent(AccountId(9))
        );
    }

    #[test]
    fn lookup_misses_return_none() {
        let chart = ChartOfAccounts::new();
        assert!(chart.is_empty());
        assert_eq!(chart.get(AccountId(9)), None);
        assert_eq!(chart.get_by_code("9999"), None);
    }
}
