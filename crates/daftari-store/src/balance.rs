use std::collections::BTreeMap;

use thiserror::Error;

use daftari_core::{AccountId, Currency, Direction};

use crate::clock::Clock;
use crate::event::Event;
use crate::ledger::Ledger;

/// Errors produced when deriving balances.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum BalanceError {
    /// The balance was requested for an account id not in the chart.
    #[error("unknown account {0:?}")]
    UnknownAccount(AccountId),
}

impl<C: Clock> Ledger<C> {
    /// Folds the log into the raw balance of `account`: Σ debits − Σ credits in
    /// minor units, split per currency.
    ///
    /// "Raw" means unsigned by convention: a debit-heavy account is positive and a
    /// credit-heavy account is negative regardless of the account's type. Sign
    /// interpretation happens in the normal-balance layer, not here.
    pub fn raw_balances(&self, account: AccountId) -> BTreeMap<Currency, i128> {
        let mut totals: BTreeMap<Currency, i128> = BTreeMap::new();
        for sequenced in self.log().iter() {
            let Event::EntryPosted(entry) = &sequenced.event;
            for posting in entry.postings() {
                if posting.account() != account {
                    continue;
                }
                let slot = totals.entry(posting.amount().currency()).or_insert(0);
                match posting.direction() {
                    Direction::Debit => *slot += posting.amount().minor_units(),
                    Direction::Credit => *slot -= posting.amount().minor_units(),
                }
            }
        }
        totals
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
        Ok(self
            .raw_balances(account)
            .into_iter()
            .map(|(currency, raw)| (currency, raw * sign))
            .collect())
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
        assert_eq!(ledger.raw_balances(till).get(&kes()), Some(&500));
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
        assert_eq!(ledger.raw_balances(revenue).get(&kes()), Some(&-500));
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
        assert_eq!(ledger.raw_balances(till).get(&kes()), Some(&500));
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
        assert_eq!(ledger.raw_balances(payable).get(&kes()), Some(&-9_000));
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
        assert_eq!(ledger.raw_balances(depreciation).get(&kes()), Some(&-1_200));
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
        assert!(ledger.raw_balances(equity).is_empty());
    }
}
