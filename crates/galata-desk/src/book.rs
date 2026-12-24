//! **Portfolio: the whole book** (`desk-data-source`): what every real
//! account of the open environment is worth, the margin it uses, what it
//! holds and what orders it has resting, each row by its account.
//!
//! It is read from the environment's galata-markets and nowhere else. A
//! paper account is never in it; those are Algos'. An open order of the
//! desk's own can be cancelled and amended here (`actions`); every other
//! row is shown only.

use std::cell::RefCell;

#[cfg(not(test))]
use galata_desk_core::book::BookFeed;
use galata_desk_core::book::{AccountState, Book as Accounts};
use galata_desk_core::book_history::{History, PERIODS};
use galata_desk_core::feed::Snapshot;
use galata_desk_core::format as f;
use galata_desk_core::markets::Client;
use galata_desk_core::model::{AccountRef, Period, Scope, Series};
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::v_flex;
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, SharedString, Task, TestSupportExt, Window, div, px};

#[cfg(not(test))]
use crate::Core;
use crate::grid::{Cell, Col, Grid};
use crate::portfolio::{balance_row, history_chart};
use crate::theme::{MONO, Palette};
use crate::ui;

mod actions;
mod cancel_many;
mod close;
mod from_markets;
mod grouped;
mod made;
mod tpsl;
#[cfg(test)]
pub use actions::{Actor, Confirming};
#[cfg(test)]
pub use close::{Closer, Facts};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tab {
    Positions,
    Orders,
    Balances,
    /// Who made the last 24 hours' PnL.
    WhoMadeIt,
    /// Every real algo's figures.
    Algos,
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
    /// The chart: `loading`, `unread`, `none` or `shown`.
    pub chart: &'static str,
    /// The chart's points: when, in microseconds, and the figure.
    pub chart_points: Vec<(i64, String)>,
    /// What the chart says of itself, each on its own line.
    pub chart_notes: Vec<String>,
    /// The four cards, each as `figure · what it means`.
    pub cards: Vec<String>,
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
    /// The accounts' PnL history, once read.
    history: Option<History>,
    period: Period,
    series: Series,
    /// The accounts the history was last asked for, and when.
    #[cfg(not(test))]
    history_asked: Option<(Vec<AccountRef>, std::time::Instant)>,
    _history: Task<()>,
    /// The time a headless test says it is, in microseconds: it reads the
    /// stand-in, whose figures are of the first millisecond.
    #[cfg(test)]
    now_micros: i64,
    /// Cancel and amend, on the desk's own orders.
    acts: actions::Acts,
    drawn: RefCell<Drawn>,
    /// The positions by account, as drawn, line by line (for the tests).
    groups: RefCell<Vec<String>>,
    /// Who made the PnL, and the algos' figures.
    figures: made::Figures,
    #[cfg_attr(test, allow(dead_code))]
    figures_task: Task<()>,
}

/// How often the history is read again: the ledger writes a point per read
/// of the account, which is far slower than its state changes.
#[cfg(not(test))]
const HISTORY_EVERY: std::time::Duration = std::time::Duration::from_secs(300);

/// A moment, as the chart's notes write it.
fn moment(at_micros: i64) -> String {
    chrono::DateTime::from_timestamp_micros(at_micros)
        .map(|at| {
            at.with_timezone(&chrono::Local)
                .format("%b %-d %Y, %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "an unknown time".into())
}

fn table(grid: Grid, window: &mut Window, cx: &mut Context<Book>) -> Entity<TableState<Grid>> {
    let table = cx.new(|cx| {
        TableState::new(grid, window, cx)
            .col_movable(false)
            .row_selectable(false)
            .col_selectable(false)
    });
    crate::grid::follow_widths(&table, cx);
    table
}

fn account_cell(account: &Option<AccountRef>) -> Cell {
    Cell::muted(account.as_ref().map(AccountRef::label).unwrap_or_default())
}

impl Book {
    pub fn new(client: Option<Client>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Grouped by account (`redesign-desk-portfolio`): the rows keep the
        // groups' order, so no column sorts them.
        let positions = Grid::new(
            vec![
                // A group's heading runs on over the columns after it.
                Col::text("Account", 240.),
                Col::text("Market", 150.),
                Col::number("Size", 130.),
                Col::number("Mark", 110.),
                Col::number("Delta", 80.),
                Col::number("USD equivalent", 150.),
                Col::number("PnL", 120.),
                // The levels resting, and the control that changes them.
                Col::number("TP / SL", 170.),
                // Close at a limit, close at market.
                Col::number("Close", 150.).pinned(),
            ],
            "No open positions",
        )
        .on_press({
            let this = cx.weak_entity();
            std::rc::Rc::new(move |id, key, window, cx| {
                let _ = this.update(cx, |this, cx| this.press_position(id, key, window, cx));
            })
        });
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
                Col::text("If exec stops", 130.),
                Col::text("Placed by", 190.),
                Col::text("", 84.).pinned(),
            ],
            "No open orders",
        )
        .on_press({
            let this = cx.weak_entity();
            std::rc::Rc::new(move |id, oid, window, cx| {
                let _ = this.update(cx, |this, cx| this.press_order(id, oid, window, cx));
            })
        });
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
            history: None,
            // The section opens on the book's value over 30 days.
            period: Period::Month,
            series: Series::AccountValue,
            #[cfg(not(test))]
            history_asked: None,
            _history: Task::ready(()),
            #[cfg(test)]
            now_micros: 100,
            acts: Default::default(),
            drawn: RefCell::default(),
            groups: RefCell::default(),
            figures: Default::default(),
            figures_task: Task::ready(()),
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
            self.read_own_orders(cx);
            self.read_figures(cx);
        }
        #[cfg(test)]
        let _ = (&self.client, &cx);
    }

    /// Draw the positions again: after a read, and when what is in progress
    /// changes.
    fn rebuild_positions(&mut self, cx: &mut Context<Self>) {
        let Some(holdings) = &self.snapshot.holdings.data else {
            return;
        };
        let groups = grouped::groups(&holdings.positions, self.accounts());
        let blank = Cell::default;
        let mut rows = Vec::new();
        let mut lines = Vec::new();
        for g in &groups {
            let header = g.header();
            lines.push(header.clone());
            let mut cells = vec![Cell::text(header).spanning()];
            cells.extend((0..8).map(|_| blank()));
            rows.push(cells);
            for p in &g.rows {
                let delta = p
                    .delta()
                    .map_or("unknown".to_string(), |d| format!("{d:.2}"));
                let usd = p
                    .usd_equivalent()
                    .map_or("unknown".to_string(), grouped::usd_signed);
                lines.push(format!(
                    "{} {} {delta} {usd}",
                    close::label(p),
                    f::amount(p.size)
                ));
                let sign = p.pnl.cmp(&galata_desk_core::rust_decimal::Decimal::ZERO) as i32;
                rows.push(vec![
                    blank(),
                    Cell::text(close::label(p)),
                    Cell::text(f::amount(p.size)),
                    Cell::text(p.mark.map_or("unknown".to_string(), f::price)),
                    Cell::text(delta),
                    Cell::text(usd),
                    Cell::new(grouped::pnl(p.pnl), crate::grid::Tone::signed(sign)),
                    self.tpsl_cell(p),
                    self.close_buttons(p),
                ]);
            }
            lines.push(format!(
                "Net {} {}",
                grouped::usd_signed(g.net),
                grouped::pnl(g.pnl)
            ));
            let mut net = vec![Cell::muted("Net")];
            net.extend((0..4).map(|_| blank()));
            net.push(Cell::text(grouped::usd_signed(g.net)));
            net.push(Cell::text(grouped::pnl(g.pnl)));
            net.extend((0..2).map(|_| blank()));
            rows.push(net);
        }
        if !groups.is_empty() {
            let (net, gross, pnl) = grouped::whole_book(&groups);
            let line = format!(
                "Whole book \u{00B7} net {} \u{00B7} gross {} \u{00B7} PnL {}",
                grouped::usd_signed(net),
                grouped::usd_whole(gross),
                grouped::pnl(pnl)
            );
            lines.push(line.clone());
            let mut cells = vec![Cell::text(line).spanning()];
            cells.extend((0..8).map(|_| blank()));
            rows.push(cells);
        }
        *self.groups.borrow_mut() = lines;
        self.positions.update(cx, |t, cx| {
            t.delegate_mut().set_rows(rows);
            t.refresh(cx);
        });
    }

    /// What a read returned.
    pub fn set_snapshot(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        let holdings_changed = snapshot.holdings.data != self.snapshot.holdings.data;
        let orders_changed = snapshot.orders.data != self.snapshot.orders.data;
        self.snapshot = snapshot;
        if holdings_changed {
            self.rebuild_positions(cx);
        }
        if holdings_changed && let Some(holdings) = &self.snapshot.holdings.data {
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
        if orders_changed {
            self.rebuild_orders(cx);
            // A position's levels are read off its account's orders.
            if !holdings_changed {
                self.rebuild_positions(cx);
            }
        }
        #[cfg(not(test))]
        self.read_history_when_due(cx);
        cx.notify();
    }

    /// Ask for the accounts' history when the accounts changed, or it was
    /// last asked long enough ago.
    #[cfg(not(test))]
    fn read_history_when_due(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let accounts: Vec<AccountRef> = self
            .accounts()
            .map(|book| book.accounts.iter().map(|a| a.account.clone()).collect())
            .unwrap_or_default();
        if accounts.is_empty() {
            return;
        }
        let due = self
            .history_asked
            .as_ref()
            .is_none_or(|(of, at)| *of != accounts || at.elapsed() >= HISTORY_EVERY);
        if !due {
            return;
        }
        self.history_asked = Some((accounts.clone(), std::time::Instant::now()));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as i64);
        let read = Core::get(cx).runtime.spawn(async move {
            galata_desk_core::book_history::read(&client, &accounts, now).await
        });
        self._history = cx.spawn(async move |this, cx| {
            if let Ok(history) = read.await {
                let _ = this.update(cx, |this: &mut Self, cx| this.set_history(history, cx));
            }
        });
    }

    /// What a read of the accounts' history returned.
    pub fn set_history(&mut self, history: History, cx: &mut Context<Self>) {
        self.history = Some(history);
        cx.notify();
    }

    pub fn set_period(&mut self, period: Period, cx: &mut Context<Self>) {
        self.period = period;
        cx.notify();
    }

    pub fn set_series(&mut self, series: Series, cx: &mut Context<Self>) {
        self.series = series;
        cx.notify();
    }

    /// The chart's state, points and notes, into `drawn`.
    fn describe_chart(&self, drawn: &mut Drawn) {
        let Some(history) = &self.history else {
            drawn.chart = "loading";
            return;
        };
        let unread = history.unread();
        if !unread.is_empty() && unread.len() == history.accounts.len() {
            drawn.chart = "unread";
            drawn
                .chart_notes
                .push("The accounts' history could not be read from galata-markets.".into());
            return;
        }
        let pnl = self.series == Series::Pnl;
        let series = match pnl {
            true => history.pnl(self.period),
            false => history.value(self.period),
        };
        let reaches = history.reaches_micros();
        // A line needs two points; one is a figure, not a history.
        if series.points.len() < 2 {
            drawn.chart = "none";
            drawn.chart_notes.push(match reaches {
                None => "The ledger holds no PnL history of these accounts in the last 31 days, \
                         which is as far back as it can be asked."
                    .into(),
                Some(at) => format!(
                    "Not enough history in this period to draw. The ledger's history begins {}.",
                    moment(at)
                ),
            });
        } else {
            drawn.chart = "shown";
            drawn.chart_points = series
                .points
                .iter()
                .map(|p| (p.at_micros, p.value.normalize().to_string()))
                .collect();
            // The period asked for more than the ledger holds: say where
            // the line begins, so a short line is not read as a short period.
            let first = series.points[0].at_micros;
            let wanted = history.read_micros
                - match self.period {
                    Period::Day => 86_400_000_000,
                    Period::Week => 7 * 86_400_000_000,
                    _ => 30 * 86_400_000_000,
                };
            if reaches.is_some_and(|at| at > wanted) {
                drawn.chart_notes.push(format!(
                    "History begins {}: the ledger reads no further back.",
                    moment(first)
                ));
            }
        }
        // Where every account is left out there is nothing to leave them out of.
        if !series.without.is_empty() && series.without.len() < history.accounts.len() {
            drawn.chart_notes.push(match pnl {
                true => format!(
                    "Leaves out {}: no PnL since the account's start is stated for it in this period.",
                    series.without.join(", ")
                ),
                false => format!(
                    "Leaves out {}: no history of it in this period.",
                    series.without.join(", ")
                ),
            });
        }
        for label in unread {
            drawn
                .chart_notes
                .push(format!("{label}'s history could not be read."));
        }
    }

    fn chart(&self, drawn: &Drawn, cx: &mut Context<Self>) -> AnyElement {
        let series = TabBar::new("book-series")
            .segmented()
            .xsmall()
            .selected_index(if self.series == Series::Pnl { 0 } else { 1 })
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.set_series([Series::Pnl, Series::AccountValue][*ix], cx);
            }))
            .children(["PNL", "Value"]);
        let periods = TabBar::new("book-period")
            .segmented()
            .xsmall()
            .selected_index(PERIODS.iter().position(|p| *p == self.period).unwrap_or(0))
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.set_period(PERIODS[*ix], cx);
            }))
            .children(PERIODS.map(Period::label));
        let notes = drawn.chart_notes.iter().enumerate().map(|(ix, note)| {
            div()
                .id(SharedString::from(format!("book-chart-note-{ix}")))
                .text_size(px(12.))
                .text_color(Palette::muted())
                .child(SharedString::from(note.clone()))
                .test_support()
        });
        let body: AnyElement = match drawn.chart {
            "shown" => {
                let points: Vec<(u64, galata_desk_core::rust_decimal::Decimal)> = self
                    .history
                    .as_ref()
                    .map(|h| match self.series {
                        Series::Pnl => h.pnl(self.period),
                        Series::AccountValue => h.value(self.period),
                    })
                    .unwrap_or_default()
                    .points
                    .iter()
                    .map(|p| ((p.at_micros / 1_000).max(0) as u64, p.value))
                    .collect();
                div()
                    .id("book-chart")
                    .size_full()
                    .child(history_chart(&points, self.series, Scope::All, self.period))
                    .test_support()
                    .into_any_element()
            }
            "loading" => v_flex()
                .id("book-chart-loading")
                .size_full()
                .justify_center()
                .child(ui::placeholder(px(9999.), px(120.)))
                .test_support()
                .into_any_element(),
            // Nothing to draw: the notes below say why. Never a flat line.
            _ => div()
                .id("book-chart-none")
                .size_full()
                .test_support()
                .into_any_element(),
        };
        ui::panel()
            .flex_1()
            .min_w_0()
            .px_4()
            .py_3()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .child(series)
                    .child(div().flex_1())
                    .child(periods),
            )
            .child(div().flex_1().min_h_0().child(body))
            .children(notes)
            .into_any_element()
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

    /// Now, in microseconds: what an account's age is measured against.
    fn now_micros(&self) -> i64 {
        #[cfg(test)]
        return self.now_micros;
        #[cfg(not(test))]
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as i64)
    }

    /// `stale 12m`, once the account's figures are older than the allowance.
    fn stale_words(state: &AccountState, now_micros: i64) -> Option<String> {
        state
            .stale_secs(now_micros)
            .map(|secs| format!("stale {}", galata_desk_core::market::feed::age_words(secs)))
    }

    fn account_line(state: &AccountState, now_micros: i64) -> String {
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
        let stale = Self::stale_words(state, now_micros)
            .map(|words| format!(", {words}"))
            .unwrap_or_default();
        format!("{}{name}: {value}{old}{stale}", state.account.label())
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
        self.describe_chart(&mut drawn);
        let now = self.now_micros();
        drawn.accounts = book
            .accounts
            .iter()
            .map(|state| Self::account_line(state, now))
            .collect();
        // Old figures are said to be old, with their age: the total is made
        // of them.
        let stale: Vec<String> = book
            .accounts
            .iter()
            .filter_map(|state| {
                Self::stale_words(state, now)
                    .map(|words| format!("{} ({})", state.account.label(), &words[6..]))
            })
            .collect();
        if !stale.is_empty() {
            drawn.notices.push(format!(
                "galata-markets has not read {} from the venue lately: {} figures are stale, \
                 and the totals include them.",
                stale.join(", "),
                if stale.len() == 1 { "its" } else { "their" }
            ));
        }
        drawn.total = book.equity().map_or("unknown".into(), f::usd);
        let cards = self.cards(book);
        drawn.cards = [&cards.value, &cards.pnl, &cards.margin, &cards.protective]
            .iter()
            .map(|(figure, means)| format!("{figure} \u{00B7} {means}"))
            .collect();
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

    /// The four cards, worked out from what is read.
    fn cards(&self, book: &Accounts) -> grouped::Cards {
        let positions = self
            .snapshot
            .holdings
            .data
            .as_ref()
            .map_or(&[][..], |h| h.positions.as_slice());
        let orders = self.snapshot.orders.data.as_deref().unwrap_or(&[]);
        grouped::cards(book, self.history.as_ref(), positions, orders)
    }

    fn summary(&self, book: &Accounts) -> AnyElement {
        let now = self.now_micros();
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
                .children(Self::stale_words(state, now).map(|words| {
                    div()
                        .id(SharedString::from(format!("book-account-stale-{ix}")))
                        .text_size(px(12.))
                        .text_color(Palette::amber_text())
                        .child(words)
                        .test_support()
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
        let cards = self.cards(book);
        let card =
            |label: &'static str, id: &'static str, (value, means): &(String, String), tone| {
                v_flex()
                    .flex_1()
                    .gap_1()
                    .child(ui::heading(label))
                    .child(
                        div()
                            .id(id)
                            .font_family(MONO)
                            .text_size(px(20.))
                            .text_color(if value == "unknown" {
                                Palette::muted()
                            } else {
                                tone
                            })
                            .aria_label(format!("{value} \u{00B7} {means}"))
                            .child(SharedString::from(value.clone()))
                            .test_support(),
                    )
                    .child(ui::label(SharedString::from(means.clone())))
            };
        let pnl_tone = match cards.gain {
            Some(true) => Palette::gain(),
            Some(false) => Palette::loss(),
            None => Palette::text(),
        };
        ui::panel()
            .w(px(620.))
            .flex_shrink_0()
            .px_5()
            .py_4()
            .gap_3()
            .child(
                h_flex()
                    .gap_4()
                    .child(card(
                        "ACCOUNT VALUE",
                        "book-total",
                        &cards.value,
                        Palette::text(),
                    ))
                    .child(card("PNL, 24 HOURS", "book-pnl-24h", &cards.pnl, pnl_tone)),
            )
            .child(
                h_flex()
                    .gap_4()
                    .child(card(
                        "MARGIN USED",
                        "book-margin",
                        &cards.margin,
                        Palette::text(),
                    ))
                    .child(card(
                        "PROTECTIVE ORDERS",
                        "book-protective",
                        &cards.protective,
                        Palette::text(),
                    )),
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
            "Who made it, 24 hours".to_string(),
            "Algo performance".to_string(),
        ];
        let tabs = TabBar::new("book-tabs")
            .underline()
            .selected_index(match self.tab {
                Tab::Positions => 0,
                Tab::Orders => 1,
                Tab::Balances => 2,
                Tab::WhoMadeIt => 3,
                Tab::Algos => 4,
            })
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.tab = [
                    Tab::Positions,
                    Tab::Orders,
                    Tab::Balances,
                    Tab::WhoMadeIt,
                    Tab::Algos,
                ][*ix];
                cx.notify();
            }))
            .children(labels);
        let (state, loaded) = match self.tab {
            Tab::Positions => (&self.positions, holdings.is_some()),
            Tab::Orders => (&self.orders, self.snapshot.orders.data.is_some()),
            Tab::Balances | Tab::WhoMadeIt | Tab::Algos => (&self.balances, holdings.is_some()),
        };
        let body: AnyElement = if self.tab == Tab::WhoMadeIt {
            self.made_panel()
        } else if self.tab == Tab::Algos {
            self.algos_panel(cx)
        } else if loaded {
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
            .child(
                h_flex()
                    .px_2()
                    .pt_1()
                    .flex_shrink_0()
                    .child(tabs)
                    .child(div().flex_1())
                    .children((self.tab == Tab::Positions).then(|| self.close_all_button(cx)))
                    .children((self.tab == Tab::Orders).then(|| self.cancel_many_button(cx))),
            )
            .children(
                self.order_report()
                    .filter(|_| matches!(self.tab, Tab::Orders | Tab::Positions)),
            )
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
                .child(
                    h_flex()
                        .h(px(324.))
                        .flex_shrink_0()
                        .gap_3()
                        .items_stretch()
                        .child(self.summary(book))
                        .child(self.chart(&drawn, cx)),
                )
                .child(self.tables(cx))
                .into_any_element(),
            (_, None) => div().into_any_element(),
        };
        v_flex()
            .id("book")
            .relative()
            .size_full()
            // Said whatever else the section shows: nothing can be sent.
            .children(self.guard_notice())
            .child(div().flex_1().min_h_0().child(body))
            // A confirmation, over everything else here.
            .children(
                self.order_dialog(cx)
                    .or_else(|| self.many_dialog(cx))
                    .or_else(|| self.close_dialog(cx))
                    .or_else(|| self.tpsl_dialog(cx))
                    .map(|dialog| gpui_kit::deferred(dialog).with_priority(3)),
            )
            .test_support()
    }
}

impl Book {
    /// The open orders as the Orders tab draws them, for Markets' grid.
    /// Every held position, as last read.
    pub fn held_positions(&self) -> Vec<galata_desk_core::model::PositionRow> {
        self.snapshot
            .holdings
            .data
            .as_ref()
            .map(|h| h.positions.clone())
            .unwrap_or_default()
    }

    pub fn orders_grid<'a>(&self, cx: &'a gpui_kit::App) -> &'a Grid {
        self.orders.read(cx).delegate()
    }
}

#[cfg(test)]
impl Book {
    /// The positions by account as drawn: each group's header, its rows,
    /// its Net row, then the Whole book line.
    pub fn positions_by_account(&self) -> Vec<String> {
        self.groups.borrow().clone()
    }

    /// The chart's series and period.
    pub fn chart_choice(&self) -> (Series, Period) {
        (self.series, self.period)
    }

    pub fn drawn(&self) -> Drawn {
        self.drawn.borrow().clone()
    }

    /// Say what time it is, in microseconds.
    pub fn set_now(&mut self, now_micros: i64, cx: &mut Context<Self>) {
        self.now_micros = now_micros;
        cx.notify();
    }

    /// A table's column, as text, row by row.
    pub fn column(&self, tab: Tab, col: usize, cx: &gpui_kit::App) -> Vec<String> {
        let state = match tab {
            Tab::Positions => &self.positions,
            Tab::Orders => &self.orders,
            Tab::Balances | Tab::WhoMadeIt | Tab::Algos => &self.balances,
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
                role: Some(
                    if accounts.is_empty() {
                        "master"
                    } else {
                        "sub_account"
                    }
                    .into(),
                ),
                equity: margin.equity,
                margin_used: margin.used,
                withdrawable: margin.withdrawable,
                notional: margin.notional,
                absent: Vec::new(),
                problem: None,
                read_micros: None,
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

        // Five days of invented history, a point every six hours.
        use galata_desk_core::book_history::{AccountSeries, Point};
        use galata_desk_core::rust_decimal::Decimal;
        const HOUR: i64 = 3_600_000_000;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_micros() as i64);
        let series = |alias: &str, start: i64, step: i64| {
            let points = |base: i64| {
                (0..20)
                    .map(|ix: i64| Point {
                        at_micros: now - (19 - ix) * 6 * HOUR,
                        value: Decimal::from(base + ix * step + (ix % 4 - 2) * 35),
                    })
                    .collect::<Vec<_>>()
            };
            AccountSeries {
                account: AccountRef::new("venue", alias),
                value: points(start),
                pnl: points(0),
                problem: None,
            }
        };
        self.set_history(
            History {
                accounts: vec![series("acct_a", 11_600, 20), series("acct_b", 7_900, 5)],
                read_micros: now,
            },
            cx,
        );
    }
}
