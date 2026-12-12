//! **Portfolio: the whole book** (`desk-data-source`): what every real
//! account of the open environment is worth, the margin it uses, what it
//! holds and what orders it has resting, each row by its account.
//!
//! It is read from the environment's galata-markets and nowhere else. A
//! paper account is never in it; those are Algos'. This view shows: acting
//! on a row comes with the order ticket.

use std::cell::RefCell;

#[cfg(not(test))]
use galata_desk_core::book::BookFeed;
use galata_desk_core::book::{AccountState, Book as Accounts};
use galata_desk_core::feed::Snapshot;
use galata_desk_core::format as f;
use galata_desk_core::markets::Client;
use galata_desk_core::model::{AccountRef, OrderRow, PositionRow};
use gpui_kit::component::h_flex;
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, SharedString, Task, TestSupportExt, Window, div, px};

#[cfg(not(test))]
use crate::Core;
use crate::grid::{Cell, Col, Grid, Key};
use crate::portfolio::{balance_row, order_row, position_keys, position_row};
use crate::theme::{MONO, Palette};
use crate::ui;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Positions,
    Orders,
    Balances,
}

/// What the section draws, in words: for the headless tests, which cannot
/// read text off the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// `loading`, `unreachable`, `no-real-account` or `shown`.
    pub state: &'static str,
    /// One line per real account: its label, its value, and whether that is
    /// as last read.
    pub accounts: Vec<String>,
    /// The book's value, or `unknown`.
    pub total: String,
    /// The margin in use across the book, or `unknown`.
    pub margin: String,
    /// What the section says above its tables, each on its own line.
    pub notices: Vec<String>,
}

pub struct Book {
    snapshot: Snapshot,
    /// The environment's galata-markets; `None` in a screenshot run.
    client: Option<Client>,
    #[cfg(not(test))]
    feed: Option<BookFeed>,
    _watch: Task<()>,
    tab: Tab,
    positions: Entity<TableState<Grid>>,
    orders: Entity<TableState<Grid>>,
    balances: Entity<TableState<Grid>>,
    drawn: RefCell<Drawn>,
}

fn table(grid: Grid, window: &mut Window, cx: &mut Context<Book>) -> Entity<TableState<Grid>> {
    cx.new(|cx| {
        TableState::new(grid, window, cx)
            .col_movable(false)
            .row_selectable(false)
            .col_selectable(false)
    })
}

fn account_cell(account: &Option<AccountRef>) -> Cell {
    Cell::muted(account.as_ref().map(AccountRef::label).unwrap_or_default())
}

fn position_cells(p: &PositionRow) -> Vec<Cell> {
    // The portfolio's own cells, without its two columns of controls.
    let mut cells = position_row(p, Cell::default(), Cell::default());
    cells.truncate(cells.len() - 2);
    cells.insert(0, account_cell(&p.account));
    cells
}

fn position_sort_keys(p: &PositionRow) -> Vec<Key> {
    let mut keys = position_keys(p);
    keys.truncate(keys.len() - 2);
    keys.insert(
        0,
        Key::Text(
            p.account
                .as_ref()
                .map(AccountRef::label)
                .unwrap_or_default(),
        ),
    );
    keys
}

fn order_cells(o: &OrderRow) -> Vec<Cell> {
    let mut cells = order_row(o, Cell::default());
    cells.truncate(cells.len() - 1);
    cells.insert(0, account_cell(&o.account));
    cells
}

impl Book {
    pub fn new(client: Option<Client>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let positions = Grid::new(
            vec![
                Col::text("Account", 190.).sortable(),
                Col::text("Market", 170.).sortable(),
                Col::number("Size", 170.).sortable(),
                Col::number("Position value", 140.).sortable(),
                Col::number("Entry price", 110.).sortable(),
                Col::number("Mark price", 110.).sortable(),
                Col::number("PNL (ROE)", 200.).sortable(),
                Col::number("Liq. price", 110.).sortable(),
                Col::number("Margin", 170.).sortable(),
                Col::number("Funding", 110.).sortable(),
            ],
            "No open positions",
        );
        let orders = Grid::new(
            vec![
                Col::text("Account", 190.),
                Col::text("Placed", 160.),
                Col::text("Market", 170.),
                Col::text("Type", 170.),
                Col::text("Side", 70.),
                Col::number("Size (left / original)", 220.),
                Col::number("Price", 130.),
                Col::text("Conditions", 300.),
            ],
            "No open orders",
        );
        let balances = Grid::new(
            vec![
                Col::text("Account", 190.),
                Col::text("Asset", 170.),
                Col::number("Total", 190.),
                Col::number("On hold", 170.),
                Col::number("Available", 190.),
                Col::number("USD value", 170.),
            ],
            "No balances",
        );
        let mut this = Self {
            snapshot: Snapshot::default(),
            client,
            #[cfg(not(test))]
            feed: None,
            _watch: Task::ready(()),
            tab: Tab::Positions,
            positions: table(positions, window, cx),
            orders: table(orders, window, cx),
            balances: table(balances, window, cx),
            drawn: RefCell::default(),
        };
        this.start(cx);
        this
    }

    /// Read the environment's book from the beginning. The headless tests
    /// hand the view its snapshots.
    fn start(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(test))]
        if let Some(client) = self.client.clone() {
            let feed = {
                let _io = Core::get(cx).runtime.enter();
                BookFeed::start(client)
            };
            let mut snapshots = feed.snapshots();
            self._watch = cx.spawn(async move |this, cx| {
                while snapshots.changed().await.is_ok() {
                    let snapshot = snapshots.borrow_and_update().clone();
                    if this
                        .update(cx, |this: &mut Self, cx| this.set_snapshot(snapshot, cx))
                        .is_err()
                    {
                        break;
                    }
                }
            });
            self.feed = Some(feed);
        }
        #[cfg(test)]
        let _ = (&self.client, &cx);
    }

    /// What a read returned.
    pub fn set_snapshot(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let holdings_changed = snapshot.holdings.data != self.snapshot.holdings.data;
        let orders_changed = snapshot.orders.data != self.snapshot.orders.data;
        self.snapshot = snapshot;
        if holdings_changed && let Some(holdings) = &self.snapshot.holdings.data {
            let rows = holdings.positions.iter().map(position_cells).collect();
            let keys = holdings.positions.iter().map(position_sort_keys).collect();
            self.positions.update(cx, |t, cx| {
                t.delegate_mut().set_keyed_rows(rows, keys);
                t.refresh(cx);
            });
            let rows = holdings
                .balances
                .iter()
                .map(|b| {
                    let mut cells = balance_row(b);
                    cells.insert(0, account_cell(&b.account));
                    cells
                })
                .collect();
            self.balances.update(cx, |t, cx| {
                t.delegate_mut().set_rows(rows);
                t.refresh(cx);
            });
        }
        if orders_changed && let Some(orders) = &self.snapshot.orders.data {
            let rows = orders.iter().map(order_cells).collect();
            self.orders.update(cx, |t, cx| {
                t.delegate_mut().set_rows(rows);
                t.refresh(cx);
            });
        }
        cx.notify();
    }

    fn accounts(&self) -> Option<&Accounts> {
        self.snapshot.book.as_ref()
    }

    /// How fresh the book is, for the top bar.
    pub fn status(&self) -> String {
        match (&self.snapshot.holdings.error, self.accounts()) {
            (Some(_), Some(_)) => "book as last read".into(),
            (Some(_), None) => "book not read".into(),
            (None, Some(book)) => match book.accounts.len() {
                0 => "no real account".into(),
                1 => "1 account".into(),
                n => format!("{n} accounts"),
            },
            (None, None) => "reading the book\u{2026}".into(),
        }
    }

    /// The same, as the top bar draws it.
    pub fn status_mark(&self) -> AnyElement {
        let mark = match (&self.snapshot.holdings.error, self.accounts()) {
            (Some(_), _) => galata_desk_core::algos::state::State::NotReporting,
            (None, Some(_)) => galata_desk_core::algos::state::State::Running,
            (None, None) => galata_desk_core::algos::state::State::Starting,
        };
        h_flex()
            .id("book-status")
            .gap(px(6.))
            .mr_2()
            .text_size(px(12.))
            .text_color(Palette::muted())
            .child(ui::state_mark(mark))
            .child(self.status())
            .test_support()
            .into_any_element()
    }

    fn account_line(state: &AccountState) -> String {
        let value = match state.equity {
            Some(value) => f::usd(value),
            None => "unknown".into(),
        };
        let name = state
            .name
            .as_deref()
            .map(|n| format!(" ({n})"))
            .unwrap_or_default();
        let old = if state.problem.is_some() {
            ", as last read"
        } else {
            ""
        };
        format!("{}{name}: {value}{old}", state.account.label())
    }

    /// What is said, and the state the section is in.
    fn describe(&self) -> Drawn {
        let mut drawn = Drawn::default();
        let failed = self.snapshot.holdings.error.as_ref();
        let Some(book) = self.accounts() else {
            drawn.state = if failed.is_some() {
                "unreachable"
            } else {
                "loading"
            };
            if let Some(e) = failed {
                drawn
                    .notices
                    .push(format!("The book could not be read: {e}."));
            }
            return drawn;
        };
        if book.holds_no_real_account() {
            drawn.state = "no-real-account";
            drawn.notices.push(match book.paper {
                0 => "This environment holds no account.".into(),
                1 => {
                    "This environment holds no real account. Its paper account is in Algos.".into()
                }
                n => format!(
                    "This environment holds no real account. Its {n} paper accounts are in Algos."
                ),
            });
            return drawn;
        }
        drawn.state = "shown";
        drawn.accounts = book.accounts.iter().map(Self::account_line).collect();
        drawn.total = book.equity().map_or("unknown".into(), f::usd);
        drawn.margin = book.margin_used().map_or("unknown".into(), f::usd);
        let unread = book.unread();
        if !unread.is_empty() {
            drawn.notices.push(format!(
                "The total leaves out {}: its value is not known.",
                unread.join(", ")
            ));
        }
        for state in &book.accounts {
            if let Some(problem) = &state.problem {
                drawn.notices.push(format!(
                    "{} could not be read, and is shown as last read. {problem}",
                    state.account.label()
                ));
            }
        }
        if failed.is_some() && book.accounts.iter().all(|a| a.problem.is_none()) {
            drawn
                .notices
                .push("galata-markets is not answering: the book is as last read.".into());
        }
        drawn
    }

    fn said(id: &'static str, title: &'static str, text: String) -> AnyElement {
        div()
            .size_full()
            .p_3()
            .child(
                ui::panel()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        div()
                            .id(id)
                            .text_size(px(16.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(title)
                            .test_support(),
                    )
                    .child(ui::label(text)),
            )
            .into_any_element()
    }

    fn summary(&self, drawn: &Drawn, book: &Accounts) -> AnyElement {
        let figure = |label: &'static str, id: &'static str, value: &str| {
            v_flex().gap_1().child(ui::heading(label)).child(
                div()
                    .id(id)
                    .font_family(MONO)
                    .text_size(px(26.))
                    .text_color(if value == "unknown" {
                        Palette::muted()
                    } else {
                        Palette::text()
                    })
                    .child(SharedString::from(value.to_string()))
                    .test_support(),
            )
        };
        let accounts = book.accounts.iter().enumerate().map(|(ix, state)| {
            let value = match state.equity {
                Some(value) => (f::usd(value), Palette::text()),
                // Unknown is said, never drawn as zero.
                None => ("unknown".to_string(), Palette::muted()),
            };
            h_flex()
                .id(SharedString::from(format!("book-account-{ix}")))
                .gap_3()
                .py(px(5.))
                .border_t_1()
                .border_color(Palette::rule())
                .child(
                    div()
                        .font_family(MONO)
                        .text_size(px(12.5))
                        .child(state.account.label()),
                )
                .children(
                    state
                        .name
                        .clone()
                        .map(|name| ui::label(SharedString::from(name))),
                )
                .child(div().flex_1())
                .children(state.problem.is_some().then(|| {
                    div()
                        .text_size(px(12.))
                        .text_color(Palette::amber_text())
                        .child("as last read")
                }))
                .child(
                    div()
                        .font_family(MONO)
                        .text_size(px(13.))
                        .text_color(value.1)
                        .child(value.0),
                )
                .test_support()
        });
        ui::panel()
            .px_5()
            .py_4()
            .gap_3()
            .child(
                h_flex()
                    .gap(px(48.))
                    .child(figure("BOOK VALUE", "book-total", &drawn.total))
                    .child(figure("MARGIN USED", "book-margin", &drawn.margin)),
            )
            .child(v_flex().children(accounts))
            .children((book.paper > 0).then(|| {
                ui::label(match book.paper {
                    1 => "1 paper account is not part of the book. It is in Algos.".to_string(),
                    n => format!("{n} paper accounts are not part of the book. They are in Algos."),
                })
            }))
            .into_any_element()
    }

    fn tables(&self, cx: &mut Context<Self>) -> AnyElement {
        let holdings = self.snapshot.holdings.data.as_ref();
        let count = |n: Option<usize>, name: &str| match n {
            Some(n) => format!("{name} ({n})"),
            None => name.to_string(),
        };
        let labels = vec![
            count(holdings.map(|h| h.positions.len()), "Positions"),
            count(
                self.snapshot.orders.data.as_ref().map(Vec::len),
                "Open orders",
            ),
            count(holdings.map(|h| h.balances.len()), "Balances"),
        ];
        let tabs = TabBar::new("book-tabs")
            .underline()
            .selected_index(match self.tab {
                Tab::Positions => 0,
                Tab::Orders => 1,
                Tab::Balances => 2,
            })
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.tab = [Tab::Positions, Tab::Orders, Tab::Balances][*ix];
                cx.notify();
            }))
            .children(labels);
        let (state, loaded) = match self.tab {
            Tab::Positions => (&self.positions, holdings.is_some()),
            Tab::Orders => (&self.orders, self.snapshot.orders.data.is_some()),
            Tab::Balances => (&self.balances, holdings.is_some()),
        };
        let body: AnyElement = if loaded {
            DataTable::new(state)
                .stripe(false)
                .bordered(false)
                .into_any_element()
        } else {
            // Rows in the shape of the table to come: never an empty table
            // for what has not been read.
            v_flex()
                .p_4()
                .gap_3()
                .children((0..5).map(|_| ui::placeholder(px(9999.), px(18.))))
                .into_any_element()
        };
        ui::panel()
            .flex_1()
            .min_h_0()
            .child(h_flex().px_2().pt_1().flex_shrink_0().child(tabs))
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

impl Render for Book {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.describe();
        *self.drawn.borrow_mut() = drawn.clone();
        let first = drawn.notices.first().cloned().unwrap_or_default();
        let body = match (drawn.state, self.accounts()) {
            ("loading", _) => Self::said(
                "book-loading",
                "Reading galata-markets\u{2026}",
                "Asking for the accounts.".into(),
            ),
            ("unreachable", _) => {
                Self::said("book-unreachable", "galata-markets is not answering", first)
            }
            ("no-real-account", _) => Self::said("book-no-real-account", "No real account", first),
            (_, Some(book)) => v_flex()
                .size_full()
                .p_3()
                .gap_3()
                .children(drawn.notices.iter().enumerate().map(|(ix, text)| {
                    div()
                        .id(SharedString::from(format!("book-notice-{ix}")))
                        .child(ui::notice(SharedString::from(text.clone())))
                        .test_support()
                }))
                .child(div().flex_shrink_0().child(self.summary(&drawn, book)))
                .child(self.tables(cx))
                .into_any_element(),
            (_, None) => div().into_any_element(),
        };
        div().id("book").size_full().child(body).test_support()
    }
}

#[cfg(test)]
impl Book {
    pub fn drawn(&self) -> Drawn {
        self.drawn.borrow().clone()
    }

    /// A table's column, as text, row by row.
    pub fn column(&self, tab: Tab, col: usize, cx: &gpui_kit::App) -> Vec<String> {
        let state = match tab {
            Tab::Positions => &self.positions,
            Tab::Orders => &self.orders,
            Tab::Balances => &self.balances,
        };
        state.read(cx).delegate().column_texts(col)
    }
}

#[cfg(feature = "shot")]
impl Book {
    /// An invented book of two accounts, for a screenshot run.
    pub fn stage_for_shot(&mut self, cx: &mut Context<Self>) {
        use galata_desk_core::book::account_rows;
        use galata_desk_core::feed::Section;
        use galata_desk_core::model::{Collateral, Holdings};
        use serde_json::json;
        let ids = galata_desk_core::paper::PaperIds::default();
        let now = |market: &str, size: &str, entry: &str, mark: &str, value: &str| {
            json!({"kinds": {
                "positions": {"rows": [{"market": market, "ticker": market, "size": size,
                    "entry_price": entry, "mark_price": mark, "liquidation_price": null,
                    "leverage": "5", "unrealised_pnl": "42.5", "margin_used": "850",
                    "position_value": "4250"}]},
                "orders": {"rows": [{"market": market, "side": "ask", "order_id": "9001",
                    "order_type": "Stop Market", "is_trigger": true, "size": size,
                    "remaining": size, "limit_price": entry, "trigger_price": entry,
                    "trigger_condition": "Price below trigger", "reduce_only": true,
                    "status": "open", "placed_micros": 1_765_500_000_000_000_i64}]},
                "balances": {"rows": [{"asset": "USDC", "total": value, "hold": "850"}]},
                "margin": {"rows": [{"account_value": value, "margin_used": "850",
                    "withdrawable": "1000", "total_notional": "4250"}]}}})
        };
        let mut holdings = Holdings {
            positions: Vec::new(),
            balances: Vec::new(),
            perps_equity: Default::default(),
            spot_equity: Default::default(),
            collateral: Collateral::Separate,
        };
        let mut orders = Vec::new();
        let mut accounts = Vec::new();
        for (alias, now) in [
            ("acct_a", now("BTC", "0.05", "85000", "85850", "12000")),
            ("acct_b", now("ETH", "1.5", "2800", "2833", "8000")),
        ] {
            let account = AccountRef::new("venue", alias);
            let (h, o, margin) = account_rows(&account, &now, &ids);
            holdings.positions.extend(h.positions);
            holdings.balances.extend(h.balances);
            holdings.perps_equity += h.perps_equity;
            orders.extend(o);
            accounts.push(AccountState {
                account,
                name: None,
                equity: margin.equity,
                margin_used: margin.used,
                withdrawable: margin.withdrawable,
                notional: margin.notional,
                absent: Vec::new(),
                problem: None,
            });
        }
        let at = Some(std::time::SystemTime::now());
        let snapshot = Snapshot {
            holdings: Section {
                data: Some(holdings),
                fetched_at: at,
                error: None,
            },
            orders: Section {
                data: Some(orders),
                fetched_at: at,
                error: None,
            },
            book: Some(Accounts { accounts, paper: 1 }),
            ..Snapshot::default()
        };
        self.set_snapshot(snapshot, cx);
    }
}
