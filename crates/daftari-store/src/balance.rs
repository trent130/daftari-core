use std::collections::BTreeMap;

use thiserror::Error;

use daftari_core::{AccountId, Currency, Direction, Money};

use crate::clock::Clock;
use crate::event::Event;
use crate::ledger::Ledger;

/// Errors produced when deriving balances.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BalanceError {
    /// The balance was requested for an account id not in the chart.
    #[error("unknown account {0:?}")]
    UnknownAccount(AccountId),
    /// A single `Money` was requested for an account whose postings span more
    /// than one currency; use the per-currency view instead.
    #[error("account {0:?} holds balances in multiple currencies")]
    MultiCurrency(AccountId),
    /// A single `Money` was requested for a multi-currency account that has no
    /// postings, so no denomination can be inferred for the zero.
    #[error("account {0:?} has no postings and no fixed currency")]
    NoCurrency(AccountId),
    /// A windowed query was given `from > to`.
    #[error(transparent)]
    InvertedRange(#[from] daftari_core::InvertedRange),
    /// Deriving a balance exceeded the representable minor-unit range.
    #[error("balance overflow for account {account:?} in {currency}")]
    Overflow {
        /// The account whose derived balance could not be represented.
        account: AccountId,
        /// The currency whose minor-unit total overflowed.
        currency: Currency,
    },
}

pub(crate) fn checked_posting_total(
    total: i128,
    amount: i128,
    direction: Direction,
    account: AccountId,
    currency: Currency,
) -> Result<i128, BalanceError> {
    let next = match direction {
        Direction::Debit => total.checked_add(amount),
        Direction::Credit => total.checked_sub(amount),
    };
    next.ok_or(BalanceError::Overflow { account, currency })
}

pub(crate) fn checked_balance_add(
    lhs: i128,
    rhs: i128,
    account: AccountId,
    currency: Currency,
) -> Result<i128, BalanceError> {
    lhs.checked_add(rhs)
        .ok_or(BalanceError::Overflow { account, currency })
}

pub(crate) fn checked_balance_sign(
    raw: i128,
    sign: i128,
    account: AccountId,
    currency: Currency,
) -> Result<i128, BalanceError> {
    raw.checked_mul(sign)
        .ok_or(BalanceError::Overflow { account, currency })
}

impl<C: Clock> Ledger<C> {
    /// Folds the log into the raw balance of `account`: Σ debits − Σ credits in
    /// minor units, split per currency.
    ///
    /// "Raw" means unsigned by convention: a debit-heavy account is positive and a
    /// credit-heavy account is negative regardless of the account's type. Sign
    /// interpretation happens in the normal-balance layer, not here.
    ///
    /// When this ledger was seeded from a snapshot (see [`crate::Snapshot`]),
    /// the fold starts from the snapshot's restored balance for `account`
    /// instead of zero - the log then holds only the tail of events after the
    /// snapshot, and the result is identical to folding the full history.
    pub fn raw_balances(
        &self,
        account: AccountId,
    ) -> Result<BTreeMap<Currency, i128>, BalanceError> {
        let mut totals: BTreeMap<Currency, i128> = self
            .restored_currencies(account)
            .into_iter()
            .map(|currency| (currency, self.restored_offset(account, currency)))
            .collect();
        for sequenced in self.log().iter() {
            let Event::EntryPosted { entry, .. } = &sequenced.event;
            for posting in entry.postings() {
                if posting.account() != account {
                    continue;
                }
                let slot = totals.entry(posting.amount().currency()).or_insert(0);
                *slot = checked_posting_total(
                    *slot,
                    posting.amount().minor_units(),
                    posting.direction(),
                    account,
                    posting.amount().currency(),
                )?;
            }
        }
        Ok(totals)
    }

    /// Returns the normal balance of `account` as a typed [`Money`].
    ///
    /// The denomination is the account's fixed currency when it has one (a zero
    /// balance is zero of that currency, even with no postings). A multi-currency
    /// account resolves to the single currency its postings use, errors with
    /// [`BalanceError::MultiCurrency`] when postings span several, and with
    /// [`BalanceError::NoCurrency`] when it has no postings at all - a bare zero
    /// has no meaningful denomination.
    pub fn balance(&self, account: AccountId) -> Result<Money, BalanceError> {
        let fixed = self
            .chart()
            .get(account)
            .ok_or(BalanceError::UnknownAccount(account))?
            .currency();
        let mut normal = self.normal_balances(account)?;
        match fixed {
            Some(currency) => {
                let minor = normal.remove(&currency).unwrap_or(0);
                Ok(Money::new(minor, currency))
            }
            None => match normal.len() {
                0 => Err(BalanceError::NoCurrency(account)),
                1 => {
                    let (currency, minor) = normal.pop_first().expect("length checked");
                    Ok(Money::new(minor, currency))
                }
                _ => Err(BalanceError::MultiCurrency(account)),
            },
        }
    }

    /// Returns the normal balance of `account` split per currency, as typed
    /// [`Money`] values in deterministic (currency-code) order. Currencies with no
    /// postings do not appear; an account with no postings yields an empty map.
    pub fn balances_by_currency(
        &self,
        account: AccountId,
    ) -> Result<BTreeMap<Currency, Money>, BalanceError> {
        Ok(self
            .normal_balances(account)?
            .into_iter()
            .map(|(currency, minor)| (currency, Money::new(minor, currency)))
            .collect())
    }

    /// Rolls the whole subtree under `root` (root included) into one per-currency
    /// balance, signed by the *root's* normal side.
    ///
    /// The rollup sums raw balances and applies the root's sign once at the end.
    /// This is what makes contra children net correctly: equipment 10,000 debit
    /// with accumulated depreciation 3,000 credit rolls up to 7,000 - net book
    /// value - rather than 13,000, which is what summing each account's own
    /// normal balance would produce.
    pub fn subtree_balances(
        &self,
        root: AccountId,
    ) -> Result<BTreeMap<Currency, i128>, BalanceError> {
        let root_account = self
            .chart()
            .get(root)
            .ok_or(BalanceError::UnknownAccount(root))?;
        let sign: i128 = match root_account.normal_side() {
            Direction::Debit => 1,
            Direction::Credit => -1,
        };
        let mut totals = self.raw_balances(root)?;
        for descendant in self.chart().descendants_of(root) {
            for (currency, raw) in self.raw_balances(descendant.id())? {
                let total = totals.entry(currency).or_insert(0);
                *total = checked_balance_add(*total, raw, root, currency)?;
            }
        }
        totals
            .into_iter()
            .map(|(currency, raw)| Ok((currency, checked_balance_sign(raw, sign, root, currency)?)))
            .collect()
    }

    /// Produces the full balance picture: every account in the chart mapped to its
    /// per-currency normal balance, in deterministic (id, then currency) order.
    /// Accounts with no postings appear with an empty inner map, so the snapshot
    /// always covers the entire chart.
    pub fn all_balances(
        &self,
    ) -> Result<BTreeMap<AccountId, BTreeMap<Currency, i128>>, BalanceError> {
        self.chart()
            .account_ids()
            .map(|id| Ok((id, self.normal_balances(id)?)))
            .collect()
    }

    /// Sums raw balances across every account, per currency. In a well-formed
    /// double-entry ledger every entry adds equal debits and credits, so every
    /// total must be zero; the returned map contains only currencies whose total
    /// is *non*-zero. An empty map means the ledger identity holds.
    pub fn zero_sum_residuals(&self) -> Result<BTreeMap<Currency, i128>, BalanceError> {
        let mut totals: BTreeMap<Currency, i128> = BTreeMap::new();
        for id in self.chart().account_ids() {
            for (currency, raw) in self.raw_balances(id)? {
                let total = totals.entry(currency).or_insert(0);
                *total = checked_balance_add(*total, raw, id, currency)?;
            }
        }
        totals.retain(|_, total| *total != 0);
        Ok(totals)
    }

    /// Returns true when Σ raw balances over all accounts is zero in every
    /// currency - the fundamental double-entry identity.
    pub fn is_zero_sum(&self) -> Result<bool, BalanceError> {
        Ok(self.zero_sum_residuals()?.is_empty())
    }

    /// Folds the log into the normal balance of `account`: the raw balance signed
    /// so that an account carrying value on its normal side reads positive. An
    /// asset with net debits is positive; a liability with net credits is
    /// positive. Errors when the account is not in the chart, since the sign
    /// depends on the account's type.
    pub fn normal_balances(
        &self,
        account: AccountId,
    ) -> Result<BTreeMap<Currency, i128>, BalanceError> {
        let normal_side = self
            .chart()
            .get(account)
            .ok_or(BalanceError::UnknownAccount(account))?
            .normal_side();
        let sign: i128 = match normal_side {
            Direction::Debit => 1,
            Direction::Credit => -1,
        };
        self.raw_balances(account)?
            .into_iter()
            .map(|(currency, raw)| {
                Ok((
                    currency,
                    checked_balance_sign(raw, sign, account, currency)?,
                ))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::VirtualClock;
    use crate::ids::IdGenerator;
    use daftari_core::{ChartOfAccounts, Date, Money, Timestamp};

    fn kes() -> Currency {
        Currency::new("KES", 2).unwrap()
    }

    fn ledger() -> Ledger<VirtualClock> {
        let chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1))
    }

    fn june15() -> Date {
        Date::new(2024, 6, 15).unwrap()
    }

    #[test]
    fn a_debit_heavy_account_has_a_positive_raw_balance() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        assert_eq!(ledger.raw_balances(till).unwrap().get(&kes()), Some(&500));
    }

    #[test]
    fn a_credit_heavy_account_has_a_negative_raw_balance() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        assert_eq!(
            ledger.raw_balances(revenue).unwrap().get(&kes()),
            Some(&-500)
        );
    }

    #[test]
    fn debits_and_credits_on_one_account_net_out() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let receipt = ledger
            .draft(june15(), "receipt")
            .debit(till, Money::new(800, kes()))
            .credit(revenue, Money::new(800, kes()));
        ledger.post(receipt).unwrap();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        let payment = ledger
            .draft(june15(), "supplier paid")
            .debit(payable, Money::new(300, kes()))
            .credit(till, Money::new(300, kes()));
        ledger.post(payment).unwrap();
        assert_eq!(ledger.raw_balances(till).unwrap().get(&kes()), Some(&500));
    }

    #[test]
    fn an_asset_with_net_debits_has_a_positive_normal_balance() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        assert_eq!(
            ledger.normal_balances(till).unwrap().get(&kes()),
            Some(&500)
        );
    }

    #[test]
    fn a_liability_with_net_credits_has_a_positive_normal_balance() {
        let mut ledger = ledger();
        let equipment = ledger.chart().get_by_code("1500").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        let draft = ledger
            .draft(june15(), "laptop on credit")
            .debit(equipment, Money::new(9_000, kes()))
            .credit(payable, Money::new(9_000, kes()));
        ledger.post(draft).unwrap();
        // Raw is negative (credit-heavy); normal flips it positive.
        assert_eq!(
            ledger.raw_balances(payable).unwrap().get(&kes()),
            Some(&-9_000)
        );
        assert_eq!(
            ledger.normal_balances(payable).unwrap().get(&kes()),
            Some(&9_000)
        );
    }

    #[test]
    fn a_contra_asset_with_net_credits_has_a_positive_normal_balance() {
        let mut ledger = ledger();
        // 1510 is accumulated depreciation: a contra asset, so its normal side is
        // credit even though its type is asset.
        let depreciation = ledger.chart().get_by_code("1510").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        let draft = ledger
            .draft(june15(), "monthly depreciation")
            .debit(equity, Money::new(1_200, kes()))
            .credit(depreciation, Money::new(1_200, kes()));
        ledger.post(draft).unwrap();
        assert_eq!(
            ledger.raw_balances(depreciation).unwrap().get(&kes()),
            Some(&-1_200)
        );
        assert_eq!(
            ledger.normal_balances(depreciation).unwrap().get(&kes()),
            Some(&1_200)
        );
    }

    #[test]
    fn a_contra_asset_with_net_debits_reads_negative() {
        let mut ledger = ledger();
        let depreciation = ledger.chart().get_by_code("1510").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        // A reversal larger than any accumulated balance drives the contra account
        // debit-heavy, which must present as negative in normal terms.
        let draft = ledger
            .draft(june15(), "depreciation reversal")
            .debit(depreciation, Money::new(700, kes()))
            .credit(equity, Money::new(700, kes()));
        ledger.post(draft).unwrap();
        assert_eq!(
            ledger.normal_balances(depreciation).unwrap().get(&kes()),
            Some(&-700)
        );
    }

    fn usd() -> Currency {
        Currency::new("USD", 2).unwrap()
    }

    #[test]
    fn balance_of_a_fixed_currency_account_is_typed_even_at_zero() {
        let ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        assert_eq!(ledger.balance(till).unwrap(), Money::zero(kes()));
    }

    #[test]
    fn balance_of_a_single_currency_history_resolves_that_currency() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        // 4000 is multi-currency but has only KES postings; sign is normal
        // (revenue credit-heavy reads positive).
        assert_eq!(ledger.balance(revenue).unwrap(), Money::new(500, kes()));
    }

    #[test]
    fn balance_of_a_true_multi_currency_history_errors() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let kes_fee = ledger
            .draft(june15(), "kes fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(kes_fee).unwrap();
        let usd_fee = ledger
            .draft(june15(), "usd fee")
            .debit(usd_account, Money::new(300, usd()))
            .credit(revenue, Money::new(300, usd()));
        ledger.post(usd_fee).unwrap();
        assert_eq!(
            ledger.balance(revenue).unwrap_err(),
            BalanceError::MultiCurrency(revenue)
        );
    }

    #[test]
    fn balance_of_an_unposted_floating_account_errors() {
        let ledger = ledger();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        assert_eq!(
            ledger.balance(revenue).unwrap_err(),
            BalanceError::NoCurrency(revenue)
        );
    }

    #[test]
    fn balances_by_currency_splits_and_orders_deterministically() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        // Post USD before KES: output order must still be code order (KES < USD).
        let usd_fee = ledger
            .draft(june15(), "usd fee")
            .debit(usd_account, Money::new(300, usd()))
            .credit(revenue, Money::new(300, usd()));
        ledger.post(usd_fee).unwrap();
        let kes_fee = ledger
            .draft(june15(), "kes fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(kes_fee).unwrap();
        let split = ledger.balances_by_currency(revenue).unwrap();
        let entries: Vec<(Currency, Money)> = split.into_iter().collect();
        assert_eq!(
            entries,
            [
                (kes(), Money::new(500, kes())),
                (usd(), Money::new(300, usd())),
            ]
        );
    }

    #[test]
    fn balances_by_currency_of_an_unposted_account_is_empty() {
        let ledger = ledger();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        assert!(ledger.balances_by_currency(revenue).unwrap().is_empty());
    }

    #[test]
    fn a_parent_subtree_sums_its_children() {
        let mut ledger = ledger();
        // 1000 "Cash and bank" parents 1010 (KES till) and 1020 (USD account).
        let cash = ledger.chart().get_by_code("1000").unwrap().id();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for amount in [400, 600] {
            let draft = ledger
                .draft(june15(), "fee")
                .debit(till, Money::new(amount, kes()))
                .credit(revenue, Money::new(amount, kes()));
            ledger.post(draft).unwrap();
        }
        assert_eq!(
            ledger.subtree_balances(cash).unwrap().get(&kes()),
            Some(&1_000)
        );
    }

    #[test]
    fn a_leaf_subtree_equals_its_own_normal_balance() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(750, kes()))
            .credit(revenue, Money::new(750, kes()));
        ledger.post(draft).unwrap();
        assert_eq!(
            ledger.subtree_balances(till).unwrap(),
            ledger.normal_balances(till).unwrap()
        );
    }

    #[test]
    fn a_contra_child_nets_against_its_parent_in_the_rollup() {
        let mut ledger = ledger();
        // 1500 Equipment parents 1510 Accumulated depreciation (contra).
        let equipment = ledger.chart().get_by_code("1500").unwrap().id();
        let depreciation = ledger.chart().get_by_code("1510").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        let purchase = ledger
            .draft(june15(), "laptop")
            .debit(equipment, Money::new(10_000, kes()))
            .credit(payable, Money::new(10_000, kes()));
        ledger.post(purchase).unwrap();
        let wear = ledger
            .draft(june15(), "depreciation")
            .debit(equity, Money::new(3_000, kes()))
            .credit(depreciation, Money::new(3_000, kes()));
        ledger.post(wear).unwrap();
        // Net book value, not the sum of the two normal balances (13,000).
        assert_eq!(
            ledger.subtree_balances(equipment).unwrap().get(&kes()),
            Some(&7_000)
        );
    }

    #[test]
    fn a_posted_parent_with_children_is_counted_exactly_once() {
        let mut ledger = ledger();
        let cash = ledger.chart().get_by_code("1000").unwrap().id();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        // Post directly to the parent AND to a child.
        let to_parent = ledger
            .draft(june15(), "cash directly")
            .debit(cash, Money::new(1_000, kes()))
            .credit(revenue, Money::new(1_000, kes()));
        ledger.post(to_parent).unwrap();
        let to_child = ledger
            .draft(june15(), "till")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(to_child).unwrap();
        // Parent's own postings once + child's postings once: 1,500, not 2,500
        // (parent double-added) and not 2,000 (child counted at two levels).
        assert_eq!(
            ledger.subtree_balances(cash).unwrap().get(&kes()),
            Some(&1_500)
        );
        // The child's own subtree is unaffected by the parent's direct postings.
        assert_eq!(
            ledger.subtree_balances(till).unwrap().get(&kes()),
            Some(&500)
        );
    }

    #[test]
    fn a_three_level_tree_counts_each_account_once_at_every_level() {
        // Extend the fixture chart in memory: grandchild under the KES till.
        // Building the ledger requires the chart up front, so construct a chart
        // with the extra level first.
        let mut chart =
            ChartOfAccounts::from_json(include_str!("../../../fixtures/chart.json")).unwrap();
        let till = chart.get_by_code("1010").unwrap().id();
        chart
            .insert(daftari_core::Account::new(
                daftari_core::AccountId(90),
                "1011",
                "Petty cash",
                daftari_core::AccountType::Asset,
                Some(till),
                None,
            ))
            .unwrap();
        let mut ledger = Ledger::new(chart, VirtualClock::new(Timestamp(0)), IdGenerator::new(1));
        let cash = ledger.chart().get_by_code("1000").unwrap().id();
        let petty = ledger.chart().get_by_code("1011").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for (account, amount) in [(cash, 1_000), (till, 500), (petty, 50)] {
            let draft = ledger
                .draft(june15(), "layer")
                .debit(account, Money::new(amount, kes()))
                .credit(revenue, Money::new(amount, kes()));
            ledger.post(draft).unwrap();
        }
        assert_eq!(
            ledger.subtree_balances(cash).unwrap().get(&kes()),
            Some(&1_550)
        );
        assert_eq!(
            ledger.subtree_balances(till).unwrap().get(&kes()),
            Some(&550)
        );
        assert_eq!(
            ledger.subtree_balances(petty).unwrap().get(&kes()),
            Some(&50)
        );
    }

    #[test]
    fn all_balances_covers_every_account_in_stable_order() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let draft = ledger
            .draft(june15(), "fee")
            .debit(till, Money::new(500, kes()))
            .credit(revenue, Money::new(500, kes()));
        ledger.post(draft).unwrap();
        let snapshot = ledger.all_balances().unwrap();
        assert_eq!(snapshot.len(), ledger.chart().len());
        let ids: Vec<AccountId> = snapshot.keys().copied().collect();
        let mut sorted = ids.clone();
        sorted.sort();
        assert_eq!(ids, sorted);
        assert_eq!(snapshot.get(&till).unwrap().get(&kes()), Some(&500));
        // An unposted account is present with an empty balance map.
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        assert!(snapshot.get(&equity).unwrap().is_empty());
    }

    #[test]
    fn all_balances_agrees_with_per_account_queries() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        let draft = ledger
            .draft(june15(), "supplier prepayment")
            .debit(till, Money::new(2_400, kes()))
            .credit(payable, Money::new(2_400, kes()));
        ledger.post(draft).unwrap();
        let snapshot = ledger.all_balances().unwrap();
        for (&id, balances) in &snapshot {
            assert_eq!(balances, &ledger.normal_balances(id).unwrap());
        }
    }

    #[test]
    fn the_ledger_identity_holds_after_several_entries() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let payable = ledger.chart().get_by_code("2000").unwrap().id();
        assert!(ledger.is_zero_sum().unwrap());
        for amount in [100, 2_500, 999] {
            let draft = ledger
                .draft(june15(), "fee")
                .debit(till, Money::new(amount, kes()))
                .credit(revenue, Money::new(amount, kes()));
            ledger.post(draft).unwrap();
            assert!(ledger.is_zero_sum().unwrap());
        }
        let payment = ledger
            .draft(june15(), "supplier paid")
            .debit(payable, Money::new(700, kes()))
            .credit(till, Money::new(700, kes()));
        ledger.post(payment).unwrap();
        assert!(ledger.is_zero_sum().unwrap());
        assert!(ledger.zero_sum_residuals().unwrap().is_empty());
    }

    #[test]
    fn the_ledger_identity_holds_for_multi_leg_and_multi_currency_entries() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let usd_account = ledger.chart().get_by_code("1020").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        let cash = ledger.chart().get_by_code("1000").unwrap().id();
        let mixed = ledger
            .draft(june15(), "cross-currency, multi-leg")
            .debit(till, Money::new(600, kes()))
            .debit(cash, Money::new(400, kes()))
            .credit(revenue, Money::new(1_000, kes()))
            .debit(usd_account, Money::new(250, usd()))
            .credit(revenue, Money::new(250, usd()));
        ledger.post(mixed).unwrap();
        assert!(ledger.is_zero_sum().unwrap());
    }

    #[test]
    fn normal_balance_of_an_unknown_account_errors() {
        let ledger = ledger();
        assert_eq!(
            ledger.normal_balances(AccountId(999)).unwrap_err(),
            BalanceError::UnknownAccount(AccountId(999))
        );
    }

    #[test]
    fn an_unposted_account_has_an_empty_raw_balance() {
        let ledger = ledger();
        let equity = ledger.chart().get_by_code("3000").unwrap().id();
        assert!(ledger.raw_balances(equity).unwrap().is_empty());
    }

    #[test]
    fn cumulative_raw_balance_overflow_is_typed() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for amount in [i128::MAX, 1] {
            let draft = ledger
                .draft(june15(), "overflow boundary")
                .debit(till, Money::new(amount, kes()))
                .credit(revenue, Money::new(amount, kes()));
            ledger.post(draft).unwrap();
        }

        assert_eq!(
            ledger.raw_balances(till),
            Err(BalanceError::Overflow {
                account: till,
                currency: kes(),
            })
        );
    }

    #[test]
    fn normal_sign_overflow_is_typed() {
        let mut ledger = ledger();
        let till = ledger.chart().get_by_code("1010").unwrap().id();
        let revenue = ledger.chart().get_by_code("4000").unwrap().id();
        for amount in [i128::MAX, 1] {
            let draft = ledger
                .draft(june15(), "normal sign boundary")
                .debit(till, Money::new(amount, kes()))
                .credit(revenue, Money::new(amount, kes()));
            ledger.post(draft).unwrap();
        }

        assert_eq!(
            ledger.normal_balances(revenue),
            Err(BalanceError::Overflow {
                account: revenue,
                currency: kes(),
            })
        );
    }
}
