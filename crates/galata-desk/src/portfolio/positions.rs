//! The account's positions as Markets shows them: the positions table the
//! workspace's blotter mirrors, and the Close and TP / SL the Markets panel
//! offers, which open the Portfolio section's own forms ([`ThroughPositions`]).

use galata_desk_core::trade::rules::Tpsl;

use super::*;

impl Portfolio {
    /// Open the close form for the position in `market`: the Portfolio
    /// section's, guarded and confirmed there.
    pub fn open_close(
        &mut self,
        market: &galata_desk_core::market::MarketId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.can_act_on_position(market, cx)
            && let Some(hooks) = self.actions.through_positions.clone()
        {
            (hooks.close)(market, window, cx);
        }
    }

    /// Open the take-profit and stop-loss form for the position in
    /// `market`: the Portfolio section's, guarded and confirmed there.
    pub fn open_tpsl(
        &mut self,
        market: &galata_desk_core::market::MarketId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.can_act_on_position(market, cx)
            && let Some(hooks) = self.actions.through_positions.clone()
        {
            (hooks.tpsl)(market, window, cx);
        }
    }

    /// The TP/SL cell: `160 / --`, from the open orders.
    fn tpsl_cell(&self, p: &PositionRow) -> Cell {
        let (mut tp, mut sl) = (None, None);
        for o in self.snapshot.orders.data.iter().flatten() {
            if o.dex != p.dex || o.market != p.market {
                continue;
            }
            match (o.tpsl, o.trigger_px) {
                (Some(Tpsl::Tp), Some(at)) => tp = tp.or(Some(at)),
                (Some(Tpsl::Sl), Some(at)) => sl = sl.or(Some(at)),
                _ => {}
            }
        }
        let show = |l: Option<Decimal>| {
            l.map(|at| f::price_like(at, p.entry))
                .unwrap_or_else(|| "--".into())
        };
        Cell::text(format!("{} / {}", show(tp), show(sl)))
    }

    /// Draw the positions table's rows again: the positions changed, or
    /// their take-profits and stop-losses did.
    pub(super) fn rebuild_positions(&mut self, cx: &mut Context<Self>) {
        let Some(holdings) = self.holdings() else {
            return;
        };
        let rows = holdings
            .positions
            .iter()
            .map(|p| position_row(p, Cell::default(), self.tpsl_cell(p)))
            .collect();
        let keys = holdings.positions.iter().map(position_keys).collect();
        let markets = holdings
            .positions
            .iter()
            .map(|p| {
                Some(galata_desk_core::market::MarketId::from_parts(
                    &p.dex, &p.market,
                ))
            })
            .collect();
        self.positions.update(cx, |t, cx| {
            t.delegate_mut().set_keyed_rows(rows, keys);
            t.delegate_mut().set_row_markets(markets);
            t.refresh(cx);
        });
    }
}
