//! **Order actions reached from the Markets position panel**
//! (`order-actions`, "Same guards in Markets").
//!
//! The panel lists the market's open orders; its Cancel on one of them and
//! its Cancel all open this section's own confirmations, on the Orders tab:
//! a cancel of one of the desk's own orders, or a cancel of the desk's own
//! orders in that market, take-profit and stop-loss orders left unless
//! included. Only the desk's own orders are offered, and only while the
//! environment answers. Nothing is sent before the user confirms.

use galata_desk_core::market::MarketId;
use galata_desk_core::markets::hand::Whose;
use gpui_kit::{Context, Window};

use super::Book;

impl Book {
    /// Whether the listed order `oid` can be cancelled from the panel: it is
    /// the desk's own, the environment answers and nothing is in progress.
    pub fn cancellable_from_markets(&self, oid: u64) -> bool {
        !self.acting()
            && self.unanswered().is_none()
            && self
                .snapshot
                .orders
                .data
                .as_deref()
                .unwrap_or(&[])
                .iter()
                .find(|o| o.oid == oid)
                .is_some_and(|o| matches!(self.whose(o), Whose::Desk { .. }))
    }

    /// The accounts the desk has orders of its own on in `market`.
    fn own_accounts_in(&self, market: &MarketId) -> Vec<galata_desk_core::model::AccountRef> {
        let mut accounts = Vec::new();
        for o in self.snapshot.orders.data.as_deref().unwrap_or(&[]) {
            if o.market == market.ticker()
                && o.dex == market.dex()
                && matches!(self.whose(o), Whose::Desk { .. })
                && let Some(account) = &o.account
                && !accounts.contains(account)
            {
                accounts.push(account.clone());
            }
        }
        accounts
    }

    /// Whether Cancel all can be used from the panel for `market`.
    pub fn market_cancellable_from_markets(&self, market: &MarketId) -> bool {
        !self.acting() && self.unanswered().is_none() && !self.own_accounts_in(market).is_empty()
    }

    /// The panel's Cancel on `oid`: the Orders tab's confirmation opens.
    pub fn open_cancel_from_markets(
        &mut self,
        oid: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.cancellable_from_markets(oid) {
            self.tab = super::Tab::Orders;
            self.press_order("cancel-order", oid, window, cx);
        }
    }

    /// The panel's Cancel all for `market`: the confirmation of a cancel of
    /// several opens on the first account the desk has orders on there,
    /// limited to that market.
    pub fn open_cancel_market_from_markets(&mut self, market: &MarketId, cx: &mut Context<Self>) {
        if !self.market_cancellable_from_markets(market) {
            return;
        }
        let Some(account) = self.own_accounts_in(market).into_iter().next() else {
            return;
        };
        self.tab = super::Tab::Orders;
        self.open_cancel_many(cx);
        self.choose_many_account(account, cx);
        self.choose_many_market(
            Some((market.ticker().to_string(), market.dex().to_string())),
            cx,
        );
    }
}
