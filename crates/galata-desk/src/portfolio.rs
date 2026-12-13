//! The portfolio screen: what the account is worth, how it has performed,
//! what it holds and what orders it has resting. It shows; its actions are
//! amending and cancelling those orders (`orders`), and closing positions
//! and setting their take-profit and stop-loss (`positions`).

use chrono::{DateTime, Local};
use galata_desk_core::feed::Snapshot;
use galata_desk_core::format as f;
use galata_desk_core::model::{
    BalanceRow, Holdings, OrderRow, Period, PositionRow, Scope, Series, Wallet,
};
use galata_desk_core::model::{MarginMode, Side};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::rust_decimal::prelude::ToPrimitive;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::chart::LineChart;
use gpui_kit::component::table::TableState;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, SharedString, Task, TestSupportExt, Window, div, px};

mod orders;
mod positions;
pub(crate) mod ticket;
pub use orders::ThroughPositions;
#[cfg(test)]
pub use ticket::Placer;

use crate::Core;
use crate::grid::{Cell, Col, Grid, Key, Tone};
use crate::theme::{MONO, Palette};
use crate::ui;

/// Where the book's snapshots come from.
enum Source {
    /// Every real account of the open environment (`desk-data-source`).
    Book(galata_desk_core::book::BookFeed),
    /// Nothing is read: a screenshot run's.
    #[cfg_attr(not(feature = "shot"), allow(dead_code))]
    Nothing,
}

impl Source {
    fn after_action(&self) {
        match self {
            Source::Book(feed) => feed.refresh(),
            Source::Nothing => {}
        }
    }
}

pub struct Portfolio {
    snapshot: Snapshot,
    feed: Source,
    _watch: Task<()>,
    positions: Entity<TableState<Grid>>,
    balances: Entity<TableState<Grid>>,
    orders: Entity<TableState<Grid>>,
    /// The order ticket, and the actions Markets reaches.
    actions: orders::Actions,
}

fn table(grid: Grid, window: &mut Window, cx: &mut Context<Portfolio>) -> Entity<TableState<Grid>> {
    cx.new(|cx| {
        // Only a column marked sortable offers to sort.
        TableState::new(grid, window, cx)
            .col_movable(false)
            .row_selectable(false)
            .col_selectable(false)
    })
}

impl Portfolio {
    /// **The book of an open environment**, as the account behind its
    /// Markets section: every real account's positions and open orders from
    /// its galata-markets, with no wallet and no venue. It shows; it sends no
    /// order. `client` is `None` in a screenshot run, which reads nothing.
    pub fn new_book(
        client: Option<galata_desk_core::markets::Client>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut actions = orders::Actions::new(cx);
        actions.exec_client = client.clone();
        // The headless tests give the views that read it their figures.
        let (source, snapshots) = match client.filter(|_| !cfg!(test)) {
            Some(client) => {
                let feed = {
                    let _io = Core::get(cx).runtime.enter();
                    galata_desk_core::book::BookFeed::start(client)
                };
                let snapshots = feed.snapshots();
                (Source::Book(feed), snapshots)
            }
            None => {
                let (_, snapshots) = tokio::sync::watch::channel(Snapshot::default());
                (Source::Nothing, snapshots)
            }
        };
        Self::build(source, snapshots, actions, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn build(
        feed: Source,
        snapshots: tokio::sync::watch::Receiver<Snapshot>,
        actions: orders::Actions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        #[allow(unused_mut)]
        let mut snapshots = snapshots;
        // In the headless tests the view is given its snapshots directly. The
        // feed still runs, on the I/O runtime's threads, and a wake-up from
        // one of them is activity the deterministic test scheduler refuses:
        // so there the view does not listen to it.
        #[cfg(test)]
        let watch = {
            drop(snapshots);
            Task::ready(())
        };
        #[cfg(not(test))]
        let watch = cx.spawn(async move |this, cx| {
            while snapshots.changed().await.is_ok() {
                let snapshot = snapshots.borrow_and_update().clone();
                if this
                    .update(cx, |this, cx| this.apply(snapshot, cx))
                    .is_err()
                {
                    break;
                }
            }
        });

        let positions = Grid::new(
            vec![
                // Every figure can be sorted by; the controls cannot.
                Col::text("Market", 170.).sortable(),
                Col::number("Size", 170.).sortable(),
                Col::number("Position value", 140.).sortable(),
                Col::number("Entry price", 110.).sortable(),
                Col::number("Mark price", 110.).sortable(),
                Col::number("PNL (ROE)", 200.).sortable(),
                Col::number("Liq. price", 110.).sortable(),
                Col::number("Margin", 170.).sortable(),
                Col::number("Funding", 110.).sortable(),
                // Close at a limit, close at market. The buttons name
                // themselves. Pinned with TP/SL, so a narrow window scrolls
                // the figures and keeps the controls in view.
                Col::number("Close", 150.).pinned(),
                Col::number("TP/SL", 180.).pinned(),
            ],
            "No open positions",
        );
        let balances = Grid::new(
            vec![
                Col::text("Asset", 170.),
                Col::number("Total", 190.),
                Col::number("On hold", 170.),
                Col::number("Available", 190.),
                Col::number("USD value", 170.),
            ],
            "No balances",
        );
        let orders = Grid::new(
            vec![
                Col::text("Placed", 160.),
                Col::text("Market", 170.),
                Col::text("Type", 130.),
                Col::text("Side", 70.),
                Col::number("Size (left / original)", 220.),
                Col::number("Price", 130.),
                Col::text("Conditions", 260.),
                // Amend and Cancel. The buttons name themselves.
                Col::number(" ", 84.),
            ],
            "No open orders",
        );
        #[allow(unused_mut)]
        let mut this = Self {
            snapshot: Snapshot::default(),
            feed,
            _watch: watch,
            positions: table(positions, window, cx),
            balances: table(balances, window, cx),
            orders: table(orders, window, cx),
            actions,
        };
        this
    }

    /// The positions list as Portfolio draws it, for a blotter to mirror:
    /// its buttons are Portfolio's own.
    pub fn positions_grid<'a>(&self, cx: &'a gpui_kit::App) -> &'a Grid {
        self.positions.read(cx).delegate()
    }

    /// The open orders list as Portfolio draws it, for a blotter to mirror.
    pub fn orders_grid<'a>(&self, cx: &'a gpui_kit::App) -> &'a Grid {
        self.orders.read(cx).delegate()
    }

    fn apply(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let holdings_changed = snapshot.holdings.data != self.snapshot.holdings.data;
        if holdings_changed && let Some(holdings) = &snapshot.holdings.data {
            let rows = holdings.balances.iter().map(balance_row).collect();
            self.balances.update(cx, |t, cx| {
                t.delegate_mut().set_rows(rows);
                t.refresh(cx);
            });
        }
        let orders_changed = snapshot.orders.data != self.snapshot.orders.data;
        self.snapshot = snapshot;
        if orders_changed {
            // Rebuilds the positions too: their TP/SL come from the orders.
            self.rebuild_orders(cx);
        } else if holdings_changed {
            self.rebuild_positions(cx);
        }
        cx.notify();
    }

    /// Draw the orders and positions tables' rows again: the orders changed
    /// (and with them the positions' take-profits and stop-losses), or what
    /// can be done with either did.
    fn rebuild_orders(&mut self, cx: &mut Context<Self>) {
        self.rebuild_positions(cx);
        let Some(orders) = &self.snapshot.orders.data else {
            return;
        };
        let rows = orders
            .iter()
            .map(|o| order_row(o, Cell::default()))
            .collect();
        let markets = orders
            .iter()
            .map(|o| {
                Some(galata_desk_core::market::MarketId::from_parts(
                    &o.dex, &o.market,
                ))
            })
            .collect();
        self.orders.update(cx, |t, cx| {
            t.delegate_mut().set_rows(rows);
            t.delegate_mut().set_row_markets(markets);
            t.refresh(cx);
        });
    }

    fn holdings(&self) -> Option<&Holdings> {
        self.snapshot.holdings.data.as_ref()
    }

    /// The account's latest fills, once they have loaded. The Markets chart
    /// marks them.
    pub fn fills(&self) -> Option<&galata_desk_core::market::fills::Fills> {
        self.snapshot.fills.data.as_ref()
    }

    /// The account's open positions, once they have loaded. The Markets
    /// section marks the markets among them.
    pub fn positions(&self) -> Option<&[PositionRow]> {
        self.holdings().map(|h| h.positions.as_slice())
    }

    /// How many real accounts the book holds, once it has been read; `None`
    /// for a wallet's portfolio.
    pub fn real_accounts(&self) -> Option<usize> {
        self.snapshot.book.as_ref().map(|book| book.accounts.len())
    }

    /// The account's open orders, once they have loaded. The Markets chart
    /// draws their levels.
    pub fn orders(&self) -> Option<&[OrderRow]> {
        self.snapshot.orders.data.as_deref()
    }
}

impl Portfolio {
    /// The open dialog, if any, for a section other than this one to draw
    /// over itself: the order ticket opens from Markets.
    pub fn dialog_layer(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.ticket_dialog(cx)
    }
}

fn sign(value: Decimal) -> i32 {
    if value > Decimal::ZERO {
        1
    } else if value < Decimal::ZERO {
        -1
    } else {
        0
    }
}

fn local(ms: u64) -> DateTime<Local> {
    DateTime::from_timestamp_millis(ms as i64)
        .unwrap_or_default()
        .with_timezone(&Local)
}

pub(crate) fn position_row(p: &PositionRow, buttons: Cell, tpsl: Cell) -> Vec<Cell> {
    let side = if p.is_long() { Tone::Gain } else { Tone::Loss };
    let mut market = Cell::text(p.market.clone()).and(format!("{}x", p.leverage), Tone::Muted);
    if !p.dex.is_empty() {
        market = market.and(p.dex.clone(), Tone::Tag);
    }
    vec![
        market,
        Cell::new(f::size(p.size, &p.market), side),
        Cell::new(f::usd(p.signed_value()), side),
        Cell::text(f::price(p.entry)),
        Cell::text(
            p.mark
                .map(|m| f::price_like(m, p.entry))
                .unwrap_or_else(|| "\u{2014}".into()),
        ),
        Cell::new(f::pnl_with_roe(p.pnl, p.roe), Tone::signed(sign(p.pnl))),
        Cell::text(
            p.liquidation
                .map(|l| f::price_like(l, p.entry))
                .unwrap_or_else(|| "N/A".into()),
        ),
        Cell::text(f::usd(p.margin)).and(
            match p.mode {
                MarginMode::Cross => "Cross",
                MarginMode::Isolated => "Isolated",
            },
            Tone::Muted,
        ),
        Cell::new(f::usd_signed(p.funding), Tone::signed(sign(p.funding))),
        buttons,
        tpsl,
    ]
}

/// What a position's row is sorted by, column by column: the figures
/// themselves, not their text.
pub(crate) fn position_keys(p: &PositionRow) -> Vec<Key> {
    vec![
        Key::Text(p.market.clone()),
        Key::Num(p.size),
        Key::Num(p.signed_value()),
        Key::Num(p.entry),
        Key::num(p.mark),
        Key::Num(p.pnl),
        Key::num(p.liquidation),
        Key::Num(p.margin),
        Key::Num(p.funding),
        Key::Missing,
        Key::Missing,
    ]
}

pub(crate) fn balance_row(b: &BalanceRow) -> Vec<Cell> {
    // Balances are shown to six decimals: enough for any token, without the
    // eighteen a raw amount can carry.
    let qty = |v: Decimal| f::amount(v.round_dp(6));
    vec![
        Cell::text(b.asset.clone()).and(
            match b.wallet {
                Wallet::Perps => "Perps",
                Wallet::Spot => "Spot",
            },
            Tone::Tag,
        ),
        Cell::text(qty(b.total)),
        Cell::muted(qty(b.on_hold)),
        Cell::text(qty(b.available)),
        Cell::text(f::usd_or_dash(b.usd)),
    ]
}

pub(crate) fn order_row(o: &OrderRow, buttons: Cell) -> Vec<Cell> {
    let (side, tone) = match o.side {
        Side::Buy => ("Buy", Tone::Gain),
        Side::Sell => ("Sell", Tone::Loss),
    };
    let mut market = Cell::text(o.market.clone());
    if !o.dex.is_empty() {
        market = market.and(o.dex.clone(), Tone::Tag);
    }
    let mut conditions = Cell::default();
    if o.reduce_only {
        conditions = conditions.and("Reduce only", Tone::Tag);
    }
    if let Some(trigger) = &o.trigger {
        conditions = conditions.and(trigger.clone(), Tone::Muted);
    }
    vec![
        Cell::muted(local(o.placed_ms).format("%b %-d %H:%M:%S").to_string()),
        market,
        Cell::text(o.kind.clone()),
        Cell::new(side, tone),
        Cell::text(f::amount(o.remaining)).and(format!("/ {}", f::amount(o.original)), Tone::Muted),
        Cell::text(f::price(o.price)),
        conditions,
        buttons,
    ]
}

/// One point of the history chart.
struct Point {
    /// The axis label. Unique per point: the chart places points by label.
    label: SharedString,
    /// The tooltip's heading: the full date and time.
    title: SharedString,
    value: f64,
}

pub(crate) fn history_chart(
    history: &[(u64, Decimal)],
    series: Series,
    scope: Scope,
    period: Period,
) -> impl IntoElement {
    let mut points: Vec<Point> = Vec::with_capacity(history.len());
    for (ms, value) in history {
        let at = local(*ms);
        points.push(Point {
            // The chart places points by label; the time itself is unique.
            // The labels people read are drawn below, by `time_ticks`.
            label: ms.to_string().into(),
            title: at.format("%b %-d %Y, %H:%M").to_string().into(),
            value: value.to_f64().unwrap_or_default(),
        });
    }
    let low = points.iter().map(|p| p.value).fold(f64::INFINITY, f64::min);
    let high = points
        .iter()
        .map(|p| p.value)
        .fold(f64::NEG_INFINITY, f64::max);
    let signed = series == Series::Pnl;

    let money = move |v: f64| {
        let d = Decimal::try_from(v).unwrap_or_default();
        if signed { f::usd_signed(d) } else { f::usd(d) }
    };

    let chart = LineChart::new(points)
        .id("history")
        // Draw in again when the selection changes, not on every refresh.
        .appear_key((series, scope, period))
        .x(|p: &Point| p.label.clone())
        .y(|p: &Point| p.value)
        .step_after()
        .stroke(Palette::amber())
        .y_axis(true)
        .y_tick_count(4)
        .y_tick_format(move |v| axis_label(v, high - low))
        .x_axis(false)
        .tooltip_title(|p: &Point| p.title.clone())
        .tooltip_value(move |_, v| money(v).into());
    // Scale to the data, with a little air above and below: an account worth
    // millions that moved by thousands should not be a flat line under the
    // top edge of an axis that starts at zero.
    let air = ((high - low) * 0.08)
        .max(high.abs().max(low.abs()) * 0.001)
        .max(0.01);
    let chart = chart.y_domain(low - air, high + air);
    let chart = if low < 0. && high > 0. {
        chart.reference_line(0.)
    } else {
        chart
    };
    let times: Vec<u64> = history.iter().map(|(ms, _)| *ms).collect();
    let ticks = time_ticks(&times, |ms, format| local(ms).format(format).to_string());
    v_flex()
        .size_full()
        .gap_1()
        .child(div().flex_1().min_h_0().child(chart))
        .child(
            h_flex()
                .justify_between()
                // The plot starts after the value axis's labels, on the left.
                .pl(px(VALUE_AXIS_WIDTH))
                .font_family(MONO)
                .text_size(px(11.))
                .text_color(Palette::muted())
                .children(ticks),
        )
}

/// The room the chart's value axis takes on its left.
const VALUE_AXIS_WIDTH: f32 = 34.;

/// How a time on the axis is written, by how much time the chart spans: the
/// time of day for a day, the date with it for a week, the date alone for a
/// month, and the month for longer.
fn tick_format(span_ms: u64) -> &'static str {
    const HOUR: u64 = 3_600_000;
    const DAY: u64 = 24 * HOUR;
    if span_ms <= 36 * HOUR {
        "%H:%M"
    } else if span_ms <= 10 * DAY {
        "%b %-d %H:%M"
    } else if span_ms <= 400 * DAY {
        "%b %-d"
    } else {
        "%b %Y"
    }
}

/// The time axis's labels: up to five, evenly spaced from the first point to
/// the last, no two alike. `write` formats one time; it is passed in so the
/// rule can be tested without this machine's time zone.
fn time_ticks(times: &[u64], write: impl Fn(u64, &str) -> String) -> Vec<String> {
    const MOST: usize = 5;
    let (Some(first), Some(last)) = (times.first(), times.last()) else {
        return Vec::new();
    };
    let format = tick_format(last.saturating_sub(*first));
    let count = times.len().min(MOST);
    let mut labels: Vec<String> = Vec::with_capacity(count);
    for i in 0..count {
        let at = if count == 1 {
            0
        } else {
            (times.len() - 1) * i / (count - 1)
        };
        let label = write(times[at], format);
        // Two points close together can still read the same: say it once.
        if labels.last() != Some(&label) {
            labels.push(label);
        }
    }
    labels
}

/// An axis tick: abbreviated like `$3.2M`, with as many decimals as it takes
/// for neighbouring ticks to differ when the whole axis spans less than a unit.
fn axis_label(value: f64, span: f64) -> String {
    let magnitude = value.abs();
    let (unit, suffix) = if magnitude >= 1e9 {
        (1e9, "B")
    } else if magnitude >= 1e6 {
        (1e6, "M")
    } else if magnitude >= 1e3 {
        (1e3, "k")
    } else {
        (1., "")
    };
    // Four ticks divide the span in three; each step must show in the last digit.
    let places = match span / unit {
        s if s >= 3. => 0,
        s if s >= 0.3 => 1,
        s if s >= 0.03 => 2,
        _ => 3,
    };
    let sign = if value < 0. { "-" } else { "" };
    format!("{sign}${:.*}{suffix}", places, magnitude / unit)
}

#[cfg(test)]
impl Portfolio {
    /// Give the view positions, as if the venue had reported them.
    pub fn set_positions(&mut self, positions: Vec<PositionRow>, cx: &mut Context<Self>) {
        let mut snapshot = self.snapshot.clone();
        let holdings = Holdings {
            positions,
            ..Holdings::default()
        };
        snapshot.holdings.data = Some(holdings);
        snapshot.holdings.error = None;
        self.apply(snapshot, cx);
    }

    /// Give the view resting orders, as if the venue had reported them.
    pub fn set_orders(&mut self, orders: Vec<OrderRow>, cx: &mut Context<Self>) {
        let mut snapshot = self.snapshot.clone();
        snapshot.orders.data = Some(orders);
        snapshot.orders.error = None;
        self.apply(snapshot, cx);
    }

    /// Give the view fills, as if the venue had reported them.
    pub fn set_fills(
        &mut self,
        fills: galata_desk_core::market::fills::Fills,
        cx: &mut Context<Self>,
    ) {
        self.snapshot.fills.data = Some(fills);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{axis_label, tick_format, time_ticks};

    const HOUR: u64 = 3_600_000;
    const DAY: u64 = 24 * HOUR;
    /// 2026-11-10 11:00 UTC.
    const T0: u64 = 1_794_308_400_000;

    fn utc(ms: u64, format: &str) -> String {
        chrono::DateTime::from_timestamp_millis(ms as i64)
            .unwrap()
            .format(format)
            .to_string()
    }

    #[test]
    fn the_time_axis_is_written_by_how_much_time_it_spans() {
        assert_eq!(tick_format(DAY), "%H:%M");
        assert_eq!(tick_format(7 * DAY), "%b %-d %H:%M");
        assert_eq!(tick_format(30 * DAY), "%b %-d");
        assert_eq!(tick_format(3 * 365 * DAY), "%b %Y");
    }

    #[test]
    fn a_week_with_several_points_a_day_repeats_no_label() {
        // A point every six hours for a week: four a day.
        let times: Vec<u64> = (0..=28).map(|i| T0 + i * 6 * HOUR).collect();
        let ticks = time_ticks(&times, utc);
        assert_eq!(
            ticks,
            [
                "Nov 10 11:00",
                "Nov 12 05:00",
                "Nov 13 23:00",
                "Nov 15 17:00",
                "Nov 17 11:00"
            ]
        );
    }

    #[test]
    fn ticks_run_from_the_first_point_to_the_last() {
        let times: Vec<u64> = (0..=96).map(|i| T0 + i * HOUR / 4).collect();
        let ticks = time_ticks(&times, utc);
        assert_eq!(ticks, ["11:00", "17:00", "23:00", "05:00", "11:00"]);
        let times: Vec<u64> = (0..=30).map(|i| T0 + i * DAY).collect();
        let ticks = time_ticks(&times, utc);
        assert_eq!(ticks.first().unwrap(), "Nov 10");
        assert_eq!(ticks.last().unwrap(), "Dec 10");
    }

    #[test]
    fn neighbouring_labels_that_read_the_same_are_said_once() {
        // Years of history with its newest points days apart: one month, once.
        let mut times: Vec<u64> = (0..4).map(|i| T0 - (1000 - i * 300) * DAY).collect();
        times.extend([T0 - DAY, T0]);
        let ticks = time_ticks(&times, utc);
        let mut once = ticks.clone();
        once.dedup();
        assert_eq!(ticks, once);
        assert!(ticks.len() < 6);
    }

    #[test]
    fn fewer_points_than_labels_are_each_labelled_once() {
        assert_eq!(time_ticks(&[T0, T0 + HOUR], utc), ["11:00", "12:00"]);
        assert_eq!(time_ticks(&[T0], utc), ["11:00"]);
        assert!(time_ticks(&[], utc).is_empty());
    }

    #[test]
    fn neighbouring_ticks_on_a_narrow_axis_differ() {
        // An account worth 3.2M that moved by 100k in the period.
        let ticks: Vec<_> = [3.13e6, 3.17e6, 3.21e6, 3.25e6]
            .iter()
            .map(|v| axis_label(*v, 0.12e6))
            .collect();
        assert_eq!(ticks, ["$3.13M", "$3.17M", "$3.21M", "$3.25M"]);
    }

    #[test]
    fn a_wide_axis_stays_short() {
        assert_eq!(axis_label(94_000., 220_000.), "$94k");
        assert_eq!(axis_label(-126_000., 220_000.), "-$126k");
        assert_eq!(axis_label(0., 220_000.), "$0");
        assert_eq!(axis_label(550., 1_650.), "$550");
        assert_eq!(axis_label(-1_100., 1_650.), "-$1.1k");
    }
}
