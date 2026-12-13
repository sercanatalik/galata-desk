//! **History: what the book's accounts did** (`desk-data-source`): the
//! trades, order updates, funding payments and transfers of every real
//! account of the open environment, each row by its account, with the
//! shown list's totals and its export as CSV.
//!
//! It is read from the environment's galata-markets by kind and nowhere
//! else. A paper account is never in it.

use std::cell::RefCell;
use std::path::PathBuf;

use galata_desk_core::format as f;
use galata_desk_core::markets::Client;
use galata_desk_core::records::{self, Period, Records as Read, Tab};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::component::v_flex;
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, SharedString, Task, TestSupportExt, Window, div, px};

#[cfg(not(test))]
use crate::Core;
use crate::grid::{Cell, Col, Grid, Tone};
use crate::theme::{MONO, Palette};
use crate::ui;

/// How often the shown period is read again while the section is open.
#[cfg(not(test))]
const EVERY: std::time::Duration = std::time::Duration::from_secs(60);

/// What the section draws, in words: for the headless tests, which cannot
/// read text off the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// `loading`, `unreachable`, `no-real-account` or `shown`.
    pub state: &'static str,
    /// What the section says above its table, each on its own line.
    pub notices: Vec<String>,
    /// The shown list's totals, each as `label: figure`.
    pub totals: Vec<String>,
    /// What the last export did.
    pub exported: Option<String>,
    /// The funding preview: `Funding, 7 days · earned … · paid … · net …`.
    pub funding_preview: String,
    /// "How fresh this is", line by line.
    pub freshness: Vec<String>,
}

pub struct Records {
    /// The environment's galata-markets; `None` in a screenshot run.
    client: Option<Client>,
    /// What was last read; `None` until a read returns.
    read: Option<Read>,
    /// Why the accounts could not be listed, when they could not.
    failed: Option<String>,
    period: Period,
    tab: Tab,
    tables: [Entity<TableState<Grid>>; 4],
    /// What the last export did, and whether it failed.
    exported: Option<(String, bool)>,
    /// The environment's Funding view, drawn as History's Funding tab
    /// (`desk-shell`).
    funding: Option<Entity<crate::book_funding::BookFunding>>,
    /// The Funding tab is shown.
    on_funding: bool,
    /// What was read, every account.
    full: Option<Read>,
    /// The account shown; `None` for every account.
    account: Option<galata_desk_core::model::AccountRef>,
    _read: Task<()>,
    drawn: RefCell<Drawn>,
}

/// A moment on this machine's clock: `Nov 3 14:05:09`.
fn when(at_micros: i64) -> String {
    chrono::DateTime::from_timestamp_micros(at_micros)
        .unwrap_or_default()
        .with_timezone(&chrono::Local)
        .format("%b %-d %H:%M:%S")
        .to_string()
}

fn table(grid: Grid, window: &mut Window, cx: &mut Context<Records>) -> Entity<TableState<Grid>> {
    cx.new(|cx| {
        TableState::new(grid, window, cx)
            .col_movable(false)
            .row_selectable(false)
            .col_selectable(false)
    })
}

/// A figure, or a dash where the venue stated none: never a zero.
fn figure(value: Option<Decimal>, write: impl Fn(Decimal) -> String) -> Cell {
    match value {
        Some(value) => Cell::text(write(value)),
        None => Cell::muted("\u{2014}"),
    }
}

fn signed(value: Option<Decimal>) -> Cell {
    match value {
        Some(value) => Cell::new(
            f::usd_signed(value),
            Tone::signed(match value {
                v if v.is_zero() => 0,
                v if v.is_sign_negative() => -1,
                _ => 1,
            }),
        ),
        None => Cell::muted("\u{2014}"),
    }
}

fn side(buy: Option<bool>) -> Cell {
    match buy {
        Some(true) => Cell::new("Buy", Tone::signed(1)),
        Some(false) => Cell::new("Sell", Tone::signed(-1)),
        None => Cell::muted("\u{2014}"),
    }
}

fn plain(value: Decimal) -> String {
    value.normalize().to_string()
}

fn ix(tab: Tab) -> usize {
    Tab::ALL.iter().position(|t| *t == tab).unwrap_or(0)
}

impl Records {
    pub fn new(client: Option<Client>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let trades = Grid::new(
            vec![
                Col::text("Time", 150.),
                Col::text("Account", 190.),
                Col::text("Market", 150.),
                Col::text("Side", 70.),
                Col::text("Direction", 130.),
                Col::number("Price", 120.),
                Col::number("Size", 120.),
                Col::number("Value", 130.),
                Col::number("Fee", 130.),
                Col::number("Closed PNL", 130.),
                Col::text("Liquidity", 90.),
                Col::text("Placed by", 190.),
            ],
            "No fills in this period",
        );
        let orders = Grid::new(
            vec![
                Col::text("Time", 150.),
                Col::text("Account", 190.),
                Col::text("Market", 150.),
                Col::text("Side", 70.),
                Col::text("Type", 130.),
                Col::number("Size", 120.),
                Col::number("Left", 120.),
                Col::number("Price", 120.),
                Col::number("Trigger", 120.),
                Col::text("Status", 150.),
                Col::text("Placed by", 190.),
                Col::text("Order", 150.),
            ],
            "No order updates in this period",
        );
        let funding = Grid::new(
            vec![
                Col::text("Time", 150.),
                Col::text("Account", 190.),
                Col::text("Market", 150.),
                Col::number("Payment", 140.),
                Col::number("Position size", 140.),
                Col::number("Rate", 130.),
            ],
            "No funding payments in this period",
        );
        let transfers = Grid::new(
            vec![
                Col::text("Time", 150.),
                Col::text("Account", 190.),
                Col::text("Type", 190.),
                Col::text("Token", 90.),
                Col::number("Amount", 140.),
                Col::text("Direction", 90.),
                Col::number("Margin effect", 140.),
                Col::text("Other side", 180.),
                Col::number("Fee", 110.),
            ],
            "No transfers in this period",
        );
        let mut this = Self {
            client,
            read: None,
            failed: None,
            period: Period::default(),
            tab: Tab::default(),
            tables: [
                table(trades, window, cx),
                table(orders, window, cx),
                table(funding, window, cx),
                table(transfers, window, cx),
            ],
            exported: None,
            funding: None,
            on_funding: false,
            full: None,
            account: None,
            _read: Task::ready(()),
            drawn: RefCell::default(),
        };
        this.start(cx);
        this
    }

    /// Read the period now and again every minute, for as long as the view
    /// lives. The headless tests hand the view what was read.
    fn start(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(test))]
        if let Some(client) = self.client.clone() {
            let runtime = Core::get(cx).runtime.clone();
            let period = self.period;
            self._read = cx.spawn(async move |this, cx| {
                loop {
                    let client = client.clone();
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_micros() as i64);
                    let read = runtime
                        .spawn(async move {
                            records::read_book(&client, &Tab::ALL, now - period.span_micros(), now)
                                .await
                        })
                        .await;
                    let taken = this.update(cx, |this: &mut Self, cx| match read {
                        Ok(Ok(read)) => this.set_read(read, cx),
                        Ok(Err(e)) => this.set_failed(e.to_string(), cx),
                        Err(_) => {}
                    });
                    if taken.is_err() {
                        break;
                    }
                    cx.background_executor().timer(EVERY).await;
                }
            });
        }
        #[cfg(test)]
        let _ = (&self.client, &cx);
    }

    /// What a read returned: kept whole, shown for the account chosen.
    pub fn set_read(&mut self, read: Read, cx: &mut Context<Self>) {
        self.failed = None;
        let shown = match &self.account {
            Some(account) => read.only(account),
            None => read.clone(),
        };
        self.full = Some(read);
        self.show_read(shown, cx);
    }

    /// Show every account, or one (`redesign-desk-history`): every tab,
    /// count, total and export follows it.
    pub fn set_account(
        &mut self,
        account: Option<galata_desk_core::model::AccountRef>,
        cx: &mut Context<Self>,
    ) {
        self.account = account;
        if let Some(full) = self.full.clone() {
            self.set_read(full, cx);
        }
        cx.notify();
    }

    fn show_read(&mut self, read: Read, cx: &mut Context<Self>) {
        let who = |a: &galata_desk_core::model::AccountRef| Cell::muted(a.label());
        let rows: [Vec<Vec<Cell>>; 4] = [
            read.trades
                .iter()
                .map(|t| {
                    vec![
                        Cell::muted(when(t.at_micros)),
                        who(&t.account),
                        Cell::text(t.market.clone()),
                        side(t.buy),
                        Cell::text(t.direction.clone().unwrap_or_default()),
                        Cell::text(f::price(t.price)),
                        Cell::text(plain(t.size)),
                        Cell::text(f::usd(t.value)),
                        match (t.fee, t.fee_token.as_deref()) {
                            (Some(fee), None | Some("USDC")) => Cell::text(f::usd(fee)),
                            (Some(fee), Some(token)) => {
                                Cell::text(format!("{} {token}", plain(fee)))
                            }
                            (None, _) => Cell::muted("\u{2014}"),
                        },
                        signed(t.closed_pnl),
                        match t.taker {
                            Some(true) => Cell::text("Taker"),
                            Some(false) => Cell::text("Maker"),
                            None => Cell::muted("\u{2014}"),
                        },
                        placed(&t.placed_by, t.protective),
                    ]
                })
                .collect(),
            read.orders
                .iter()
                .map(|o| {
                    vec![
                        Cell::muted(when(o.at_micros)),
                        who(&o.account),
                        Cell::text(o.market.clone()),
                        side(o.buy),
                        Cell::text(if o.reduce_only {
                            format!("{}, reduce only", o.kind)
                        } else {
                            o.kind.clone()
                        }),
                        figure(o.size, plain),
                        figure(o.remaining, plain),
                        figure(o.price, f::price),
                        figure(o.trigger_price, f::price),
                        if o.status.is_empty() {
                            Cell::muted("Unknown")
                        } else {
                            Cell::text(o.status.clone())
                        },
                        placed(&o.placed_by, o.protective),
                        Cell::muted(o.order_id.clone()),
                    ]
                })
                .collect(),
            read.payments
                .iter()
                .map(|p| {
                    vec![
                        Cell::muted(when(p.at_micros)),
                        who(&p.account),
                        Cell::text(p.market.clone()),
                        signed(Some(p.usdc)),
                        figure(p.size, plain),
                        figure(p.rate, f::funding_hourly),
                    ]
                })
                .collect(),
            read.transfers
                .iter()
                .map(|t| {
                    vec![
                        Cell::muted(when(t.at_micros)),
                        who(&t.account),
                        Cell::text(t.kind.clone()),
                        Cell::text(t.token.clone()),
                        figure(t.amount, plain),
                        match t.incoming {
                            Some(true) => Cell::text("In"),
                            Some(false) => Cell::text("Out"),
                            None => Cell::muted("Unknown"),
                        },
                        match t.effect {
                            Some(effect) => signed(Some(effect)),
                            None => Cell::muted("Unknown"),
                        },
                        Cell::muted(t.counterparty.clone().unwrap_or_default()),
                        figure(t.fee, plain),
                    ]
                })
                .collect(),
        ];
        // Fills end with their totals row (design D3).
        let mut rows = rows;
        if !read.trades.is_empty() {
            let totals = records::trade_totals(&read.trades);
            let mut row = vec![Cell::text(format!("{} fills", read.trades.len()))];
            row.extend((0..7).map(|_| Cell::default()));
            row.push(Cell::text(f::usd(totals.fees)));
            row.push(signed(Some(totals.closed_pnl)));
            row.extend((0..2).map(|_| Cell::default()));
            rows[0].push(row);
        }
        for (state, rows) in self.tables.iter().zip(rows) {
            state.update(cx, |t, cx| {
                t.delegate_mut().set_rows(rows);
                t.refresh(cx);
            });
        }
        self.read = Some(read);
        cx.notify();
    }

    /// The accounts could not be listed: what was read before stays shown.
    pub fn set_failed(&mut self, why: String, cx: &mut Context<Self>) {
        self.failed = Some(why);
        cx.notify();
    }

    pub fn set_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.on_funding = false;
        cx.notify();
    }

    /// Every fill read, every account, newest first: Markets' trade history.
    pub fn trades(&self) -> Vec<galata_desk_core::records::Trade> {
        let mut trades = self
            .full
            .as_ref()
            .map(|r| r.trades.clone())
            .unwrap_or_default();
        trades.sort_by_key(|t| std::cmp::Reverse(t.at_micros));
        trades
    }

    /// Draw `funding` as the Funding tab.
    pub fn set_funding_view(&mut self, funding: Entity<crate::book_funding::BookFunding>) {
        self.funding = Some(funding);
    }

    /// Show the Funding tab.
    pub fn show_funding(&mut self, cx: &mut Context<Self>) {
        if self.funding.is_some() {
            self.on_funding = true;
            cx.notify();
        }
    }

    /// Whether the Funding tab is shown.
    pub fn showing_funding(&self) -> bool {
        self.on_funding && self.funding.is_some()
    }

    /// The tabs: one per list, then Funding. Each list's count is shown
    /// once it is read.
    fn tab_bar(&self, read: Option<&Read>, cx: &mut Context<Self>) -> TabBar {
        // Fills, Orders, Funding, Transfers: Funding is the Funding view,
        // which holds the payments too (decided on the owner's delegation).
        let count = |tab: Tab| match read {
            Some(read) => format!("{} ({})", tab.label(), read.rows(tab)),
            None => tab.label().to_string(),
        };
        let mut names = vec![count(Tab::Trades), count(Tab::Orders)];
        if self.funding.is_some() {
            names.push("Funding".into());
        }
        names.push(count(Tab::Transfers));
        let chosen = match (self.showing_funding(), self.tab) {
            (true, _) => 2,
            (_, Tab::Trades) => 0,
            (_, Tab::Orders) => 1,
            (_, _) => names.len() - 1,
        };
        let has_funding = self.funding.is_some();
        TabBar::new("records-tabs")
            .underline()
            .selected_index(chosen)
            .on_click(
                cx.listener(move |this, ix: &usize, _, cx| match (*ix, has_funding) {
                    (0, _) => this.set_tab(Tab::Trades, cx),
                    (1, _) => this.set_tab(Tab::Orders, cx),
                    (2, true) => this.show_funding(cx),
                    _ => this.set_tab(Tab::Transfers, cx),
                }),
            )
            .children(names)
    }

    /// Look this far back from now on: what is shown is of the old period
    /// until the new one is read, so it is let go.
    pub fn set_period(&mut self, period: Period, cx: &mut Context<Self>) {
        if period == self.period {
            return;
        }
        self.period = period;
        self.read = None;
        self.failed = None;
        self.start(cx);
        cx.notify();
    }

    pub fn status(&self) -> String {
        match (&self.failed, &self.read) {
            (Some(_), Some(_)) => "history as last read".into(),
            (Some(_), None) => "history not read".into(),
            (None, Some(read)) => format!("{} rows", read.rows(self.tab)),
            (None, None) => "reading history\u{2026}".into(),
        }
    }

    pub fn status_mark(&self) -> AnyElement {
        use galata_desk_core::algos::state::State;
        let mark = match (&self.failed, &self.read) {
            (Some(_), _) => State::NotReporting,
            (None, Some(_)) => State::Running,
            (None, None) => State::Starting,
        };
        h_flex()
            .id("records-status")
            .gap(px(6.))
            .mr_2()
            .text_size(px(12.))
            .text_color(Palette::muted())
            .child(ui::state_mark(mark))
            .child(self.status())
            .test_support()
            .into_any_element()
    }

    fn describe(&self) -> Drawn {
        let mut drawn = Drawn {
            exported: self.exported.as_ref().map(|(text, _)| text.clone()),
            ..Drawn::default()
        };
        let Some(read) = &self.read else {
            drawn.state = match &self.failed {
                Some(why) => {
                    drawn
                        .notices
                        .push(format!("History could not be read: {why}"));
                    "unreachable"
                }
                None => "loading",
            };
            return drawn;
        };
        if read.holds_no_real_account() {
            drawn.state = "no-real-account";
            drawn.notices.push(
                "This environment holds no real account, so there is no history to show. \
                 A paper account's fills are in Algos."
                    .into(),
            );
            return drawn;
        }
        drawn.state = "shown";
        if self.failed.is_some() {
            drawn
                .notices
                .push("galata-markets is not answering: history is as last read.".into());
        }
        // A list that could not be read is named: its rows are missing,
        // which is not the account having none.
        for unread in read.unread.iter().filter(|u| u.tab == self.tab) {
            drawn.notices.push(format!(
                "{}'s {} could not be read and are not listed. {}",
                unread.account.label(),
                self.tab.label().to_lowercase(),
                unread.problem
            ));
        }
        // The funding preview and how fresh the rows are
        // (`redesign-desk-history`).
        let funding = records::funding_totals(&read.payments);
        drawn.funding_preview = format!(
            "Funding, {} \u{00B7} earned {} \u{00B7} paid {} \u{00B7} net {}",
            self.period.label(),
            f::usd(funding.received),
            f::usd(funding.paid),
            f::usd_signed(funding.net)
        );
        let read_to: Vec<i64> = read.listed.iter().filter_map(|(_, at)| *at).collect();
        drawn.freshness = vec![
            match read_to.iter().min() {
                Some(at) => format!("Ledger read to {}", when(*at)),
                None => "Ledger read to: not stated".into(),
            },
            match read.trades.iter().map(|t| t.at_micros).max() {
                Some(at) => format!("Newest fill {}", when(at)),
                None => "Newest fill: none in this period".into(),
            },
            format!(
                "Accounts covered {} of {}",
                read.listed.iter().filter(|(_, at)| at.is_some()).count(),
                read.listed.len().max(read.accounts)
            ),
        ];
        for (account, _) in read.listed.iter().filter(|(_, at)| at.is_none()) {
            drawn
                .freshness
                .push(format!("{} has no read time stated", account.label()));
        }
        drawn.totals = match self.tab {
            Tab::Trades => {
                let totals = records::trade_totals(&read.trades);
                let mut said = vec![
                    format!("Trades: {}", read.trades.len()),
                    format!("Volume: {}", f::usd(totals.volume)),
                    format!("Fees: {}", f::usd(totals.fees)),
                    format!("Closed PNL: {}", f::usd_signed(totals.closed_pnl)),
                ];
                if totals.other_fees > 0 {
                    said.push(format!(
                        "Fees leave out {} charged in another token",
                        totals.other_fees
                    ));
                }
                said
            }
            Tab::Orders => vec![format!("Updates: {}", read.orders.len())],
            Tab::Funding => {
                let totals = records::funding_totals(&read.payments);
                vec![
                    format!("Payments: {}", read.payments.len()),
                    format!("Paid: {}", f::usd(totals.paid)),
                    format!("Received: {}", f::usd(totals.received)),
                    format!("Net: {}", f::usd_signed(totals.net)),
                ]
            }
            Tab::Transfers => vec![format!("Transfers: {}", read.transfers.len())],
        };
        drawn
    }

    /// The shown list as CSV, and a name for the file.
    pub fn csv(&self) -> (String, String) {
        let date = chrono::Local::now().format("%Y-%m-%d");
        let text = self
            .read
            .as_ref()
            .map(|read| records::csv(read, self.tab))
            .unwrap_or_default();
        // The file is named by the list's first word: `galata-funding-…`.
        let word = self
            .tab
            .label()
            .split_whitespace()
            .next()
            .unwrap_or("history");
        let name = format!("galata-{}-{date}.csv", word.to_lowercase());
        (text, name)
    }

    /// Write the shown list to `path`, and say how it went.
    pub fn export_to(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let (text, _) = self.csv();
        let lines = text.lines().count().saturating_sub(1);
        self.exported = Some(match std::fs::write(&path, text) {
            Ok(()) => (
                format!(
                    "Exported {lines} rows to {}.",
                    path.file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("the file")
                ),
                false,
            ),
            Err(e) => (format!("The file could not be written: {e}"), true),
        });
        cx.notify();
    }

    /// Ask where to save the shown list, then save it there.
    fn export(&mut self, cx: &mut Context<Self>) {
        let (_, name) = self.csv();
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_default();
        let downloads = home.join("Downloads");
        let folder = if downloads.is_dir() { downloads } else { home };
        let chosen = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(path))) = chosen.await {
                let _ = this.update(cx, |this, cx| this.export_to(path, cx));
            }
        })
        .detach();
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

    fn shown(&self, drawn: &Drawn, read: &Read, cx: &mut Context<Self>) -> AnyElement {
        let period = TabBar::new("records-period")
            .segmented()
            .xsmall()
            .selected_index(
                Period::ALL
                    .iter()
                    .position(|p| *p == self.period)
                    .unwrap_or(0),
            )
            .on_click(cx.listener(|this, ix: &usize, _, cx| this.set_period(Period::ALL[*ix], cx)))
            .children(Period::ALL.map(Period::label));
        let export = Button::new("records-export")
            .small()
            .outline()
            .icon(ui::download_icon())
            .tooltip("Export CSV")
            .on_click(cx.listener(|this, _, _, cx| this.export(cx)));
        let heading = h_flex()
            .gap_4()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child("History"),
            )
            .child(ui::label(match read.accounts {
                1 => {
                    "What the book's account traded, ordered, paid in funding and moved".to_string()
                }
                n => format!(
                    "What the book's {n} accounts traded, ordered, paid in funding and moved"
                ),
            }))
            .child(div().flex_1())
            .child(period)
            .child(export);
        let tabs = self.tab_bar(Some(read), cx);
        // The account choice: every account, or one.
        let listed: Vec<galata_desk_core::model::AccountRef> = self
            .full
            .as_ref()
            .map(|f| f.listed.iter().map(|(a, _)| a.clone()).collect())
            .unwrap_or_default();
        let chosen = self.account.clone();
        let mut accounts = h_flex().gap_1().flex_wrap().child(
            Button::new("records-account-all")
                .xsmall()
                .label("All sub-accounts")
                .when(chosen.is_none(), |b| b.primary())
                .when(chosen.is_some(), |b| b.ghost())
                .on_click(cx.listener(|this, _, _, cx| this.set_account(None, cx))),
        );
        for (ix, account) in listed.into_iter().enumerate() {
            let on = chosen.as_ref() == Some(&account);
            let pick = account.clone();
            accounts = accounts.child(
                Button::new(("records-account", ix))
                    .xsmall()
                    .label(account.label())
                    .when(on, |b| b.primary())
                    .when(!on, |b| b.ghost())
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.set_account(Some(pick.clone()), cx)),
                    ),
            );
        }
        let side = |id: &'static str, lines: Vec<String>| {
            ui::panel()
                .id(id)
                .px_3()
                .py_2()
                .gap(px(2.))
                .aria_label(lines.join(". "))
                .children(lines.into_iter().map(|l| ui::label(SharedString::from(l))))
                .test_support()
        };
        let preview = div()
            .id("records-funding-preview")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| this.show_funding(cx)))
            .child(side(
                "records-funding-card",
                vec![drawn.funding_preview.clone()],
            ))
            .test_support();
        let fresh = side("records-freshness", {
            let mut l = vec!["How fresh this is".to_string()];
            l.extend(drawn.freshness.iter().cloned());
            l
        });
        let totals = h_flex()
            .id("records-totals")
            .gap_5()
            .px_3()
            .py_2()
            .children(drawn.totals.iter().map(|total| {
                div()
                    .font_family(MONO)
                    .text_size(px(12.5))
                    .text_color(Palette::muted())
                    .child(SharedString::from(total.clone()))
            }))
            .test_support();
        let exported = self.exported.as_ref().map(|(text, failed)| {
            div()
                .id("records-exported")
                .text_size(px(12.))
                .text_color(if *failed {
                    Palette::amber_text()
                } else {
                    Palette::muted()
                })
                .child(SharedString::from(text.clone()))
                .test_support()
        });
        v_flex()
            .size_full()
            .p_3()
            .gap_3()
            .child(heading)
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(div().flex_1().child(accounts))
                    .child(preview)
                    .child(fresh),
            )
            .children(drawn.notices.iter().enumerate().map(|(ix, text)| {
                div()
                    .id(SharedString::from(format!("records-notice-{ix}")))
                    .child(ui::notice(SharedString::from(text.clone())))
                    .test_support()
            }))
            .children(exported)
            .child(
                ui::panel()
                    .flex_1()
                    .min_h_0()
                    .child(h_flex().px_2().pt_1().flex_shrink_0().child(tabs))
                    // Fills carry their totals as their last row.
                    .when(self.tab != Tab::Trades, |d| d.child(totals))
                    .child(
                        div().flex_1().min_h_0().child(
                            DataTable::new(&self.tables[ix(self.tab)])
                                .stripe(false)
                                .bordered(false),
                        ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Records {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.describe();
        *self.drawn.borrow_mut() = drawn.clone();
        let first = drawn.notices.first().cloned().unwrap_or_default();
        let read = self.read.clone();
        // The Funding tab draws the environment's Funding view, whatever
        // the lists' state.
        if self.showing_funding()
            && let Some(funding) = self.funding.clone()
        {
            let tabs = self.tab_bar(read.as_ref(), cx);
            return div()
                .id("records")
                .size_full()
                .child(
                    gpui_kit::component::v_flex()
                        .size_full()
                        .child(h_flex().px_3().pt_2().flex_shrink_0().child(tabs))
                        .child(div().flex_1().min_h_0().child(funding)),
                )
                .test_support();
        }
        let body = match (drawn.state, &read) {
            ("unreachable", _) => Self::said(
                "records-unreachable",
                "galata-markets is not answering",
                first,
            ),
            ("no-real-account", _) => {
                Self::said("records-no-real-account", "No real account", first)
            }
            ("shown", Some(read)) => self.shown(&drawn, read, cx),
            _ => Self::said(
                "records-loading",
                "Reading galata-markets\u{2026}",
                "Asking for the accounts' history.".into(),
            ),
        };
        div().id("records").size_full().child(body).test_support()
    }
}

#[cfg(test)]
impl Records {
    pub fn drawn(&self) -> Drawn {
        self.drawn.borrow().clone()
    }

    pub fn column(&self, tab: Tab, col: usize, cx: &gpui_kit::App) -> Vec<String> {
        self.tables[ix(tab)].read(cx).delegate().column_texts(col)
    }

    pub fn period(&self) -> Period {
        self.period
    }
}

#[cfg(feature = "shot")]
impl Records {
    /// Invented rows of two invented accounts, for a screenshot.
    pub fn stage_for_shot(&mut self, cx: &mut Context<Self>) {
        use galata_desk_core::model::AccountRef;
        use galata_desk_core::records::{OrderUpdate, Payment, Trade, Transfer, Unread};
        let dec = |text: &str| text.parse::<Decimal>().unwrap();
        let now = chrono::Local::now().timestamp_micros();
        let (one, two) = (
            AccountRef::new("venue-a", "acct_s1"),
            AccountRef::new("venue-b", "acct_s2"),
        );
        let trade =
            |account: &AccountRef, ago: i64, market: &str, buy: bool, px: &str, sz: &str| {
                let (price, size) = (dec(px), dec(sz));
                Trade {
                    account: account.clone(),
                    at_micros: now - ago * 60_000_000,
                    market: market.into(),
                    buy: Some(buy),
                    direction: Some(if buy { "Open Long" } else { "Close Long" }.into()),
                    price,
                    size,
                    value: price * size,
                    fee: Some(price * size * dec("0.0004")),
                    fee_token: None,
                    closed_pnl: (!buy).then(|| dec("12.5")),
                    taker: Some(buy),
                    order_id: "1001".into(),
                    trade_id: "t".into(),
                    placed_by: galata_desk_core::placed::PlacedBy::Unknown,
                    protective: false,
                }
            };
        let read = Read {
            trades: vec![
                trade(&one, 4, "TKNA", false, "101.5", "2"),
                trade(&two, 31, "TKNB", true, "20.25", "10"),
                trade(&one, 95, "TKNA", true, "95.25", "2"),
            ],
            orders: vec![OrderUpdate {
                account: one.clone(),
                at_micros: now - 4 * 60_000_000,
                market: "TKNA".into(),
                buy: Some(false),
                kind: "limit".into(),
                size: Some(dec("2")),
                remaining: Some(Decimal::ZERO),
                price: Some(dec("101.5")),
                trigger_price: None,
                reduce_only: true,
                status: "filled".into(),
                order_id: "1001".into(),
                placed_by: galata_desk_core::placed::PlacedBy::Unknown,
                protective: false,
            }],
            payments: vec![Payment {
                account: two.clone(),
                at_micros: now - 20 * 60_000_000,
                market: "TKNB".into(),
                usdc: dec("-0.03"),
                size: Some(dec("10")),
                rate: Some(dec("0.0000125")),
            }],
            transfers: vec![Transfer {
                account: one.clone(),
                at_micros: now - 300 * 60_000_000,
                kind: "deposit".into(),
                token: "USDC".into(),
                amount: Some(dec("500")),
                incoming: Some(true),
                effect: Some(dec("500")),
                counterparty: None,
                fee: None,
            }],
            unread: vec![Unread {
                account: two,
                tab: Tab::Trades,
                problem: galata_desk_core::markets::MarketsError::Unreachable,
            }],
            accounts: 2,
            from_micros: now - Period::Month.span_micros(),
            read_micros: now,
            listed: Vec::new(),
        };
        self.set_read(read, cx);
    }
}

/// Who placed a row's order, as History says it.
fn placed(by: &galata_desk_core::placed::PlacedBy, protective: bool) -> Cell {
    use galata_desk_core::placed::PlacedBy;
    let mut words = by.words();
    if protective {
        words = format!("{words}, protective");
    }
    match by {
        PlacedBy::Unknown => Cell::muted(words),
        _ => Cell::text(words),
    }
}
