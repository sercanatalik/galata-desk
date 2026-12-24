//! The blotter: the account's positions, open orders, trades and funding in
//! one panel, with a tab for each. Each tab mirrors the list another section
//! keeps (Portfolio's positions and orders, History's trades, Funding's
//! table) with the same rows and figures. Its buttons are those lists' own,
//! so a Close or Cancel opens the same confirmation and sends nothing until
//! it is confirmed.

use gpui_kit::component::Sizable;
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Subscription, TestSupportExt, Window, div};

use super::dock::{DockMeta, PanelKind, PanelRecord, dock_panel, market_name};
use super::links::LinkEvent;
use super::model::MarketsModel;
use crate::grid::{Col, Grid};
use galata_desk_core::market::MarketId;
use gpui_kit::component::button::Button;
use gpui_kit::component::table::TableEvent;

/// A blotter's tab.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlotterTab {
    #[default]
    Positions,
    Orders,
    Trades,
    Funding,
}

impl BlotterTab {
    pub const ALL: [BlotterTab; 4] = [
        BlotterTab::Positions,
        BlotterTab::Orders,
        BlotterTab::Trades,
        BlotterTab::Funding,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Positions => "Positions",
            Self::Orders => "Live orders",
            Self::Trades => "Trade history",
            Self::Funding => "Funding",
        }
    }

    /// The name a saved layout keeps it under.
    pub fn name(self) -> &'static str {
        match self {
            Self::Positions => "positions",
            Self::Orders => "orders",
            Self::Trades => "trades",
            Self::Funding => "funding",
        }
    }

    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tab| tab.name() == name)
    }
}

pub struct BlotterPanel {
    model: Entity<MarketsModel>,
    tab: BlotterTab,
    /// The tabs it offers: every one in the workspace, Live orders and
    /// Trade history under the chart.
    tabs: Vec<BlotterTab>,
    /// This market only: the selected market under the chart, the link
    /// channel's in the workspace.
    this_market: bool,
    /// Under the chart, where This market follows the selected market.
    under_chart: bool,
    /// Only this market's rows, as a linked panel asked.
    filter: Option<MarketId>,
    /// One list per tab, in `BlotterTab::ALL` order.
    tables: [Entity<TableState<Grid>>; 4],
    /// Its key and links in the workspace.
    dock: DockMeta,
    _subscriptions: Vec<Subscription>,
}

dock_panel!(BlotterPanel, PanelKind::Blotter);

impl BlotterPanel {
    pub fn new(
        model: Entity<MarketsModel>,
        tab: BlotterTab,
        dock: DockMeta,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let tables = BlotterTab::ALL.map(|tab| {
            let grid = source(&model, tab, cx);
            cx.new(|cx| {
                TableState::new(grid, window, cx)
                    .col_movable(false)
                    .row_selectable(true)
                    .col_selectable(false)
            })
        });
        let portfolio = model.read(cx).portfolio.clone();
        let mut subscriptions = vec![
            cx.observe(&portfolio, |this, _, cx| this.refresh(cx)),
            // The book's orders and the fills the model holds.
            cx.observe(&model, |this, _, cx| this.refresh(cx)),
        ];
        // Selecting a row tells the linked panels its market.
        for (ix, table) in tables.iter().enumerate() {
            crate::grid::follow_widths(table, cx);
            subscriptions.push(cx.subscribe(table, move |this, _, event: &TableEvent, cx| {
                if let TableEvent::SelectRow(row) = event {
                    this.select_row(BlotterTab::ALL[ix], *row, cx);
                }
            }));
        }
        Self {
            model,
            tab,
            tabs: BlotterTab::ALL.to_vec(),
            this_market: false,
            under_chart: false,
            filter: None,
            tables,
            dock,
            _subscriptions: subscriptions,
        }
    }

    /// The grid under the chart (`redesign-desk-markets`): Live orders and
    /// Trade history, opening on Live orders and All markets.
    pub fn under_chart(mut self) -> Self {
        self.tabs = vec![BlotterTab::Orders, BlotterTab::Trades];
        self.tab = BlotterTab::Orders;
        self.under_chart = true;
        self
    }

    /// All markets, or this market only.
    pub fn set_this_market(&mut self, this: bool, cx: &mut Context<Self>) {
        self.this_market = this;
        let market = if !this {
            None
        } else if self.under_chart {
            self.model.read(cx).selected().cloned()
        } else {
            self.filter.clone()
        };
        self.filter = None;
        self.set_filter(market, cx);
        cx.notify();
    }

    /// Apply a linked panel's event: a filter. This never publishes.
    pub fn apply(&mut self, event: &LinkEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let LinkEvent::FilterBlotter(market) = event {
            self.set_filter(market.clone(), cx);
        }
    }

    pub fn set_tab(&mut self, tab: BlotterTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            self.refresh(cx);
        }
    }

    /// The row drawn at `row` on `tab` was selected: tell the linked panels
    /// its market, and to show only its rows.
    pub fn select_row(&mut self, tab: BlotterTab, row: usize, cx: &mut Context<Self>) {
        let ix = BlotterTab::ALL.iter().position(|t| *t == tab).unwrap_or(0);
        let Some(market) = self.tables[ix].read(cx).delegate().market_at(row).cloned() else {
            return;
        };
        self.dock.publish(LinkEvent::SetMarket(market.clone()), cx);
        self.dock
            .publish(LinkEvent::FilterBlotter(Some(market)), cx);
    }

    /// Show only `market`'s rows, or every row.
    fn set_filter(&mut self, market: Option<MarketId>, cx: &mut Context<Self>) {
        if self.filter != market {
            self.filter = market;
            self.refresh(cx);
        }
    }

    /// The tab shown, and the rows of one tab as text in a column, for
    /// tests.
    #[cfg(test)]
    pub fn shown_tab(&self) -> BlotterTab {
        self.tab
    }

    #[cfg(test)]
    pub fn column(&self, tab: BlotterTab, col: usize, cx: &App) -> Vec<String> {
        let at = BlotterTab::ALL.iter().position(|t| *t == tab).unwrap_or(0);
        self.tables[at].read(cx).delegate().column_texts(col)
    }

    #[cfg(test)]
    pub fn this_market(&self) -> bool {
        self.this_market
    }

    /// The market the rows are filtered to, for tests.
    #[cfg(test)]
    pub fn filter(&self) -> Option<&MarketId> {
        self.filter.as_ref()
    }

    /// Copy each list's rows again from the section that keeps it.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        for (ix, tab) in BlotterTab::ALL.into_iter().enumerate() {
            let grid = source(&self.model, tab, cx);
            let only = self.filter.clone();
            self.tables[ix].update(cx, |t, cx| {
                t.delegate_mut().copy_rows_from(&grid, only.as_ref());
                t.refresh(cx);
            });
        }
        cx.notify();
    }

    /// What the blotter saves in a layout: its tab.
    pub fn record(&self, cx: &App) -> PanelRecord {
        let mut record = self.dock.record(PanelKind::Blotter, None, None, cx);
        record.tab = Some(self.tab.name().to_string());
        record
    }

    pub fn title_text(&self, _: &App) -> String {
        "Blotter".to_string()
    }
}

/// A copy of the list `tab` mirrors, as its section has it now. A section
/// not there yet gives an empty list.
fn source(model: &Entity<MarketsModel>, tab: BlotterTab, cx: &mut App) -> Grid {
    let portfolio = model.read(cx).portfolio.clone();
    let book = model.read(cx).book.clone();
    match tab {
        BlotterTab::Positions => portfolio.read(cx).positions_grid(cx).mirror(),
        // With an environment open, its book's orders: whose each is, what
        // becomes of it if the execution service stops, actions only on
        // the desk's own.
        BlotterTab::Orders => match &book {
            Some(book) => book.read(cx).orders_grid(cx).mirror(),
            None => portfolio.read(cx).orders_grid(cx).mirror(),
        },
        BlotterTab::Trades => trades_grid(&model.read(cx).trades),
        BlotterTab::Funding => Grid::new(vec![Col::text("Funding", 200.)], "No funding"),
    }
}

/// The book's fills, newest first, each with who placed it where
/// galata-markets states it and unknown otherwise.
fn trades_grid(trades: &[galata_desk_core::records::Trade]) -> Grid {
    use galata_desk_core::format as f;
    let mut grid = Grid::new(
        vec![
            Col::text("Time", 140.),
            Col::text("Market", 120.),
            Col::text("Account", 170.),
            Col::text("Side", 60.),
            Col::number("Size", 100.),
            Col::number("Price", 110.),
            Col::number("Fee", 90.),
            Col::number("Closed PnL", 110.),
            Col::text("Placed by", 180.),
        ],
        "No fills",
    );
    let mut sorted: Vec<&galata_desk_core::records::Trade> = trades.iter().collect();
    sorted.sort_by_key(|t| std::cmp::Reverse(t.at_micros));
    let when = |at: i64| {
        chrono::DateTime::from_timestamp_micros(at)
            .map(|t| t.format("%m-%d %H:%M:%S").to_string())
            .unwrap_or_default()
    };
    let rows = sorted
        .iter()
        .map(|t| {
            vec![
                crate::grid::Cell::muted(when(t.at_micros)),
                crate::grid::Cell::text(t.market.clone()),
                crate::grid::Cell::muted(t.account.label()),
                crate::grid::Cell::text(match t.buy {
                    Some(true) => "Buy",
                    Some(false) => "Sell",
                    None => "\u{2014}",
                }),
                crate::grid::Cell::text(f::amount(t.size)),
                crate::grid::Cell::text(f::price(t.price)),
                crate::grid::Cell::text(t.fee.map_or("\u{2014}".into(), f::usd)),
                crate::grid::Cell::text(t.closed_pnl.map_or("\u{2014}".into(), f::usd_signed)),
                crate::grid::Cell::text(t.placed_by.words()),
            ]
        })
        .collect();
    grid.set_rows(rows);
    grid.set_row_markets(
        sorted
            .iter()
            .map(|t| Some(MarketId::new(&t.market)))
            .collect(),
    );
    grid
}

impl Render for BlotterPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ix = BlotterTab::ALL
            .iter()
            .position(|t| *t == self.tab)
            .unwrap_or(0);
        let shown = self.tabs.iter().position(|t| *t == self.tab).unwrap_or(0);
        let tabs = self.tabs.clone();
        let labels: Vec<String> = self
            .tabs
            .iter()
            .map(|tab| {
                let at = BlotterTab::ALL.iter().position(|t| t == tab).unwrap_or(0);
                format!(
                    "{} ({})",
                    tab.label(),
                    self.tables[at].read(cx).delegate().row_count()
                )
            })
            .collect();
        v_flex()
            .id("blotter")
            .size_full()
            .track_focus(&self.dock.focus)
            .child(
                h_flex()
                    .p_2()
                    .gap_3()
                    .child(
                        TabBar::new("blotter-tabs")
                            .segmented()
                            .xsmall()
                            .selected_index(shown)
                            .on_click(cx.listener(move |this, ix: &usize, _, cx| {
                                this.set_tab(tabs[*ix], cx)
                            }))
                            .children(labels),
                    )
                    .child(
                        TabBar::new("blotter-scope")
                            .segmented()
                            .xsmall()
                            .selected_index(usize::from(self.this_market))
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                this.set_this_market(*ix == 1, cx)
                            }))
                            .children(["All markets", "This market"]),
                    )
                    .children((self.tab == BlotterTab::Trades).then(|| {
                        Button::new("blotter-full-history")
                            .xsmall()
                            .outline()
                            .label("Open full history")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(open) = this.model.read(cx).open_history.clone() {
                                    open(cx);
                                }
                            }))
                    }))
                    .children(self.filter.clone().map(|market| {
                        // The filter a linked panel set; pressing it shows every row.
                        Button::new("blotter-filter")
                            .xsmall()
                            .outline()
                            .label(format!("Showing {} \u{d7}", market_name(&market)))
                            .on_click(cx.listener(|this, _, _, cx| this.set_filter(None, cx)))
                    })),
            )
            .child(
                div().flex_1().min_h_0().child(
                    DataTable::new(&self.tables[ix])
                        .stripe(false)
                        .bordered(false),
                ),
            )
            .test_support()
    }
}
