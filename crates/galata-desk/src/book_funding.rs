//! **Funding: what the book pays and earns** (`desk-data-source`): each
//! open position's funding at the current rate and since it opened, by
//! account, and what each account paid and received per market over a
//! period.
//!
//! Positions are the book's and payments are account history, both from
//! the environment's galata-markets. A rate is the one its Markets section
//! holds for a watched market; no venue is asked. A position in a market
//! that is not watched says its rate is unknown.

use std::cell::RefCell;
use std::path::PathBuf;

use galata_desk_core::book_funding::{self, MarketPayments, Rates, Row};
use galata_desk_core::format as f;
use galata_desk_core::markets::Client;
use galata_desk_core::model::{AccountRef, PositionRow};
#[cfg(not(test))]
use galata_desk_core::records::{self, Tab};
use galata_desk_core::records::{Period, Records as Read};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::component::button::Button;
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

/// How often the payments are read again while the view lives.
#[cfg(not(test))]
const EVERY: std::time::Duration = std::time::Duration::from_secs(300);

/// What the section draws, in words: for the headless tests, which cannot
/// read text off the window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawn {
    /// `loading`, `no-real-account` or `shown`.
    pub state: &'static str,
    /// The book's funding at current rates, each as `label: figure`.
    pub summary: Vec<String>,
    /// What the section says above its tables, each on its own line.
    pub notices: Vec<String>,
    /// The payments table: `loading`, `unread` or `shown`.
    pub payments: &'static str,
    /// What the last export did.
    pub exported: Option<String>,
}

pub struct BookFunding {
    /// The environment's galata-markets; `None` in a screenshot run.
    client: Option<Client>,
    /// The book's open positions; `None` until the book is read.
    held: Option<Vec<PositionRow>>,
    /// Whether the environment holds a real account, once known.
    real_accounts: Option<usize>,
    rates: Rates,
    /// The funding payments last read; `None` until a read returns.
    paid: Option<Read>,
    /// Why the payments could not be read, when they could not.
    failed: Option<String>,
    by_market: Vec<MarketPayments>,
    period: Period,
    positions: Entity<TableState<Grid>>,
    payments: Entity<TableState<Grid>>,
    exported: Option<(String, bool)>,
    _read: Task<()>,
    drawn: RefCell<Drawn>,
}

fn table(
    grid: Grid,
    window: &mut Window,
    cx: &mut Context<BookFunding>,
) -> Entity<TableState<Grid>> {
    cx.new(|cx| {
        TableState::new(grid, window, cx)
            .col_movable(false)
            .row_selectable(false)
            .col_selectable(false)
    })
}

fn tone(value: Decimal) -> Tone {
    Tone::signed(match value {
        v if v.is_zero() => 0,
        v if v.is_sign_negative() => -1,
        _ => 1,
    })
}

/// A signed dollar flow to four places: an hour's funding is often cents.
fn flow(value: Option<Decimal>) -> Cell {
    match value {
        Some(value) => {
            let sign = if value.is_sign_negative() { "-" } else { "+" };
            Cell::new(format!("{sign}${:.4}", value.abs()), tone(value))
        }
        None => Cell::muted("Unknown"),
    }
}

fn account(account: &Option<AccountRef>) -> Cell {
    Cell::muted(account.as_ref().map(AccountRef::label).unwrap_or_default())
}

fn position_cells(row: &Row) -> Vec<Cell> {
    vec![
        account(&row.account),
        Cell::text(row.market.clone()),
        Cell::new(row.size.normalize().to_string(), tone(row.size)),
        Cell::text(f::usd(row.value)),
        match row.rate {
            Some(rate) => Cell::new(f::funding_hourly(rate), tone(rate)),
            None => Cell::muted("Unknown"),
        },
        match row.yearly_rate() {
            Some(_) => Cell::new(
                f::funding_yearly(row.rate.unwrap_or_default()),
                tone(row.rate.unwrap_or_default()),
            ),
            None => Cell::muted("Unknown"),
        },
        flow(row.per_hour),
        flow(row.per_day()),
        Cell::new(f::usd_signed(row.since_open), tone(row.since_open)),
    ]
}

impl BookFunding {
    pub fn new(client: Option<Client>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let positions = Grid::new(
            vec![
                Col::text("Account", 190.),
                Col::text("Market", 150.),
                Col::number("Size", 130.),
                Col::number("Position value", 150.),
                Col::number("Rate (1h)", 120.),
                Col::number("Yearly", 110.),
                Col::number("Per hour", 130.),
                Col::number("Per day", 130.),
                Col::number("Since open", 140.),
            ],
            "No open positions",
        );
        let payments = Grid::new(
            vec![
                Col::text("Account", 190.),
                Col::text("Market", 150.),
                Col::number("Payments", 110.),
                Col::number("Paid", 140.),
                Col::number("Received", 140.),
                Col::number("Net", 140.),
            ],
            "No funding payments in this period",
        );
        let mut this = Self {
            client,
            held: None,
            real_accounts: None,
            rates: Rates::new(),
            paid: None,
            failed: None,
            by_market: Vec::new(),
            period: Period::Week,
            positions: table(positions, window, cx),
            payments: table(payments, window, cx),
            exported: None,
            _read: Task::ready(()),
            drawn: RefCell::default(),
        };
        this.start(cx);
        this
    }

    /// Read the period's payments now and again every few minutes. The
    /// headless tests hand the view what was read.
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
                            records::read_book(
                                &client,
                                &[Tab::Funding],
                                now - period.span_micros(),
                                now,
                            )
                            .await
                        })
                        .await;
                    let taken = this.update(cx, |this: &mut Self, cx| match read {
                        Ok(Ok(read)) => this.set_payments(read, cx),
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

    fn redraw_positions(&mut self, cx: &mut Context<Self>) {
        let rows: Vec<Vec<Cell>> = self
            .held
            .as_deref()
            .map(|held| book_funding::rows(held, &self.rates))
            .unwrap_or_default()
            .iter()
            .map(position_cells)
            .collect();
        self.positions.update(cx, |t, cx| {
            t.delegate_mut().set_rows(rows);
            t.refresh(cx);
        });
        cx.notify();
    }

    /// The book's open positions, and how many real accounts it holds.
    pub fn set_positions(
        &mut self,
        held: Vec<PositionRow>,
        real_accounts: usize,
        cx: &mut Context<Self>,
    ) {
        if self.held.as_ref() == Some(&held) && self.real_accounts == Some(real_accounts) {
            return;
        }
        self.held = Some(held);
        self.real_accounts = Some(real_accounts);
        self.redraw_positions(cx);
    }

    /// The hourly rates now known, by venue and market.
    pub fn set_rates(&mut self, rates: Rates, cx: &mut Context<Self>) {
        if rates != self.rates {
            self.rates = rates;
            self.redraw_positions(cx);
        }
    }

    /// What a read of the period's payments returned.
    pub fn set_payments(&mut self, read: Read, cx: &mut Context<Self>) {
        self.failed = None;
        self.by_market = book_funding::by_market(&read.payments);
        let rows = self
            .by_market
            .iter()
            .map(|r| {
                vec![
                    Cell::muted(r.account.label()),
                    Cell::text(r.market.clone()),
                    Cell::text(r.payments.to_string()),
                    Cell::text(f::usd(r.paid)),
                    Cell::text(f::usd(r.received)),
                    Cell::new(f::usd_signed(r.net), tone(r.net)),
                ]
            })
            .collect();
        self.payments.update(cx, |t, cx| {
            t.delegate_mut().set_rows(rows);
            t.refresh(cx);
        });
        self.paid = Some(read);
        cx.notify();
    }

    /// The payments could not be read: what was read before stays shown.
    pub fn set_failed(&mut self, why: String, cx: &mut Context<Self>) {
        self.failed = Some(why);
        cx.notify();
    }

    /// Sum the payments over this period from now on: the old period's are
    /// let go until the new one is read.
    pub fn set_period(&mut self, period: Period, cx: &mut Context<Self>) {
        if period == self.period {
            return;
        }
        self.period = period;
        self.paid = None;
        self.failed = None;
        self.by_market.clear();
        self.start(cx);
        cx.notify();
    }

    pub fn status(&self) -> String {
        match &self.held {
            Some(held) => match held.len() {
                1 => "1 position".into(),
                n => format!("{n} positions"),
            },
            None => "reading the book\u{2026}".into(),
        }
    }

    pub fn status_mark(&self) -> AnyElement {
        use galata_desk_core::algos::state::State;
        let mark = match (&self.failed, &self.held) {
            (Some(_), _) => State::NotReporting,
            (None, Some(_)) => State::Running,
            (None, None) => State::Starting,
        };
        h_flex()
            .id("funding-status")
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
        let Some(held) = &self.held else {
            drawn.state = "loading";
            return drawn;
        };
        if self.real_accounts == Some(0) {
            drawn.state = "no-real-account";
            drawn.notices.push(
                "This environment holds no real account, so there is no funding to show.".into(),
            );
            return drawn;
        }
        drawn.state = "shown";
        let rows = book_funding::rows(held, &self.rates);
        let s = book_funding::summary(&rows);
        let per = |hours: i64| match s.per_hour {
            Some(flow) => {
                let flow = flow * Decimal::from(hours);
                let sign = if flow.is_sign_negative() { "-" } else { "+" };
                format!("{sign}${:.4}", flow.abs())
            }
            None => "unknown".into(),
        };
        drawn.summary = vec![
            format!("Per hour: {}", per(1)),
            format!("Per day: {}", per(24)),
            format!("Since open: {}", f::usd_signed(s.since_open)),
            format!("Earning: {}", s.earning),
            format!("Paying: {}", s.paying),
        ];
        if !s.without_rate.is_empty() {
            drawn.notices.push(format!(
                "No funding rate is known for {}, so the totals leave {} out. \
                 A rate is known for a market on the watchlist.",
                s.without_rate.join(", "),
                if s.without_rate.len() == 1 {
                    "it"
                } else {
                    "them"
                }
            ));
        }
        drawn.payments = match (&self.paid, &self.failed) {
            (Some(_), _) => "shown",
            (None, Some(_)) => "unread",
            (None, None) => "loading",
        };
        match (&self.paid, &self.failed) {
            (Some(_), Some(_)) => drawn
                .notices
                .push("galata-markets is not answering: the payments are as last read.".into()),
            (None, Some(why)) => drawn
                .notices
                .push(format!("The funding payments could not be read: {why}")),
            _ => {}
        }
        for unread in self.paid.iter().flat_map(|read| &read.unread) {
            drawn.notices.push(format!(
                "{}'s funding payments could not be read and are not in the table. {}",
                unread.account.label(),
                unread.problem
            ));
        }
        drawn
    }

    /// The payments by market as CSV, and a name for the file.
    pub fn csv(&self) -> (String, String) {
        let date = chrono::Local::now().format("%Y-%m-%d");
        (
            book_funding::csv(&self.by_market),
            format!("galata-funding-by-market-{date}.csv"),
        )
    }

    /// Write the payments by market to `path`, and say how it went.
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

    fn shown(&self, drawn: &Drawn, cx: &mut Context<Self>) -> AnyElement {
        let heading = h_flex()
            .gap_4()
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child("Funding"),
            )
            .child(ui::label(
                "What the book's positions pay and earn at current rates, and what was paid",
            ));
        let summary = h_flex()
            .id("funding-summary")
            .gap_5()
            .px_3()
            .py_2()
            .children(drawn.summary.iter().map(|figure| {
                div()
                    .font_family(MONO)
                    .text_size(px(12.5))
                    .text_color(Palette::muted())
                    .child(SharedString::from(figure.clone()))
            }))
            .test_support();
        let period = TabBar::new("funding-period")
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
        let export = Button::new("funding-export")
            .small()
            .outline()
            .icon(ui::download_icon())
            .tooltip("Export CSV")
            .on_click(cx.listener(|this, _, _, cx| this.export(cx)));
        let payments: AnyElement = match drawn.payments {
            "shown" => DataTable::new(&self.payments)
                .stripe(false)
                .bordered(false)
                .into_any_element(),
            // Not read is not none paid: no empty table stands in for it.
            "unread" => div()
                .id("funding-payments-unread")
                .test_support()
                .into_any_element(),
            _ => v_flex()
                .id("funding-payments-loading")
                .p_4()
                .gap_3()
                .children((0..3).map(|_| ui::placeholder(px(9999.), px(18.))))
                .test_support()
                .into_any_element(),
        };
        let exported = self.exported.as_ref().map(|(text, failed)| {
            div()
                .id("funding-exported")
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
            .children(drawn.notices.iter().enumerate().map(|(ix, text)| {
                div()
                    .id(SharedString::from(format!("funding-notice-{ix}")))
                    .child(ui::notice(SharedString::from(text.clone())))
                    .test_support()
            }))
            .child(
                ui::panel().flex_1().min_h_0().child(summary).child(
                    div().flex_1().min_h_0().child(
                        DataTable::new(&self.positions)
                            .stripe(false)
                            .bordered(false),
                    ),
                ),
            )
            .children(exported)
            .child(
                ui::panel()
                    .flex_1()
                    .min_h_0()
                    .child(
                        h_flex()
                            .px_3()
                            .py_2()
                            .gap_3()
                            .child(ui::heading("PAID AND RECEIVED, BY MARKET"))
                            .child(div().flex_1())
                            .child(period)
                            .child(export),
                    )
                    .child(div().flex_1().min_h_0().child(payments)),
            )
            .into_any_element()
    }
}

impl Render for BookFunding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = self.describe();
        *self.drawn.borrow_mut() = drawn.clone();
        let first = drawn.notices.first().cloned().unwrap_or_default();
        let body = match drawn.state {
            "no-real-account" => Self::said("funding-no-real-account", "No real account", first),
            "shown" => self.shown(&drawn, cx),
            _ => Self::said(
                "funding-loading",
                "Reading galata-markets\u{2026}",
                "Asking for the book's positions.".into(),
            ),
        };
        div()
            .id("book-funding")
            .size_full()
            .child(body)
            .test_support()
    }
}

#[cfg(test)]
impl BookFunding {
    pub fn drawn(&self) -> Drawn {
        self.drawn.borrow().clone()
    }

    /// A column of the positions table, or of the payments table.
    pub fn column(&self, payments: bool, col: usize, cx: &gpui_kit::App) -> Vec<String> {
        let state = if payments {
            &self.payments
        } else {
            &self.positions
        };
        state.read(cx).delegate().column_texts(col)
    }
}

#[cfg(feature = "shot")]
impl BookFunding {
    /// Invented positions, rates and payments, for a screenshot.
    pub fn stage_for_shot(&mut self, cx: &mut Context<Self>) {
        use galata_desk_core::records::Payment;
        use galata_desk_core::venue::MarginMode;
        let dec = |text: &str| text.parse::<Decimal>().unwrap();
        let position =
            |venue: &str, alias: &str, market: &str, size: &str, value: &str| PositionRow {
                account: Some(AccountRef::new(venue, alias)),
                market: market.into(),
                dex: String::new(),
                leverage: 3,
                mode: MarginMode::Cross,
                size: dec(size),
                value: dec(value),
                entry: Decimal::ONE,
                mark: None,
                pnl: Decimal::ZERO,
                roe: Decimal::ZERO,
                liquidation: None,
                margin: Decimal::ZERO,
                funding: dec("-1.25"),
                asset: None,
            };
        self.set_positions(
            vec![
                position("venue-a", "acct_s1", "TKNA", "2", "200"),
                position("venue-a", "acct_s2", "TKNB", "-10", "150"),
                position("venue-b", "acct_s3", "TKNC", "5", "90"),
            ],
            3,
            cx,
        );
        self.set_rates(
            [
                (
                    ("venue-a".to_string(), "TKNA".to_string()),
                    dec("0.0000125"),
                ),
                (("venue-a".to_string(), "TKNB".to_string()), dec("0.00004")),
            ]
            .into(),
            cx,
        );
        let now = chrono::Local::now().timestamp_micros();
        let payment = |alias: &str, market: &str, usdc: &str| Payment {
            account: AccountRef::new("venue-a", alias),
            at_micros: now,
            market: market.into(),
            usdc: dec(usdc),
            size: None,
            rate: None,
        };
        self.set_payments(
            Read {
                payments: vec![
                    payment("acct_s1", "TKNA", "-0.4"),
                    payment("acct_s1", "TKNA", "-0.3"),
                    payment("acct_s2", "TKNB", "0.9"),
                ],
                accounts: 3,
                ..Read::default()
            },
            cx,
        );
    }
}
