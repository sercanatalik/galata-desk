//! **An account's strategies** (`add-strategy-attribution`,
//! `attribute-real-accounts`, `strategy-desk-view`): each strategy's PnL and
//! exposure, read from galata-markets, down from a strategy to its
//! instruments and from an instrument to its fills; and the controls that
//! move orders and opening holdings between strategies, rename a strategy,
//! and read an order's strategy history.
//!
//! **Which account**: a paper account's own, or, for the connected wallet,
//! the galata account it is linked to (`strategy-account-link`), or another
//! real account chosen in the tab. galata-markets is never told the wallet's
//! address.
//!
//! **Reads**: a paper account's totals over all of its epoch come with its
//! own reads (the paper feed's, every two seconds). Any other account or
//! period is read here, every three seconds while the tab is shown, and at
//! once after a change made from the desk. A strategy or instrument drilled
//! into is read again when the totals change.
//!
//! **A paper account's risk** (`add-strategy-risk`): galata-risk measures a
//! paper account as a book of its own, and the tab shows each strategy's VaR
//! alone and VaR share in it, and the account's VaR, as galata-markets serves
//! them, read with the same cadence. The desk computes none of them.
//!
//! **Changes** are confirmed first, sent through galata-markets, and never
//! shown as made until it says so: the tab then reads again.

use std::collections::BTreeSet;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Duration;

use galata_desk_core::paper::{
    Client, Instruments, LabelChange, Moved, RealAccount, Strategies, StrategyFill, StrategyPeriod,
};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::store::GalataAccount;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, SharedString, Task, TestSupportExt, Window, div, px};

use super::{Portfolio, Tab};
use crate::Core;
use crate::theme::Palette;
use crate::ui;

/// How often an account's strategies are read while the tab is shown.
const EVERY: Duration = Duration::from_secs(3);

/// The strategy an opening holding is under until it is moved.
pub const OPENING: &str = "opening";

/// Words galata-markets keeps for itself: never a strategy's name.
const RESERVED: [&str; 7] = [
    "orders",
    "move",
    "rename",
    "openings",
    "client-ids",
    "unattributed",
    OPENING,
];

/// **Whether `name` may be a strategy's**, as galata-markets checks it, so a
/// name it would refuse is never sent.
pub fn strategy_name_ok(name: &str) -> Result<(), &'static str> {
    let token = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !token {
        return Err("A strategy's name holds letters, digits, '-' and '_' only, at most 64.");
    }
    if RESERVED.contains(&name) {
        return Err("That word is galata-markets' own, not a strategy's name.");
    }
    Ok(())
}

/// One change to send to galata-markets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    /// Orders, with every fill of each, to a strategy.
    Move {
        account: GalataAccount,
        orders: Vec<String>,
        to: String,
    },
    /// An opening holding, whole, to a strategy.
    Opening {
        account: GalataAccount,
        ticker: String,
        to: String,
    },
    /// An opening holding back under `opening`.
    ClearOpening {
        account: GalataAccount,
        ticker: String,
    },
    /// Everything under `from` to `to`.
    Rename {
        account: GalataAccount,
        from: String,
        to: String,
    },
}

/// What sends a [`Write`]: galata-markets in the app, a stand-in in the
/// tests. It answers what to say, or why it was not done.
pub type Writer = Rc<dyn Fn(Write) -> Pin<Box<dyn Future<Output = Result<String, String>>>>>;

/// What stores an order's strategy under its client id before it is sent.
pub type Storer =
    Rc<dyn Fn(GalataAccount, String, String) -> Pin<Box<dyn Future<Output = Result<(), String>>>>>;

fn moved_text(moved: &Moved, to: &str) -> String {
    let mut text = format!(
        "Moved {} to {to}.",
        match moved.moved.len() {
            1 => "1 order".to_string(),
            n => format!("{n} orders"),
        }
    );
    if !moved.not_moved.is_empty() {
        let names: Vec<String> = moved
            .not_moved
            .iter()
            .map(|(id, why)| format!("{id} ({why})"))
            .collect();
        text.push_str(&format!(" Not moved: {}.", names.join(", ")));
    }
    text
}

/// **galata-markets as the writer**, on the I/O runtime.
pub fn writer(client: Client, runtime: std::sync::Arc<tokio::runtime::Runtime>) -> Writer {
    Rc::new(move |write: Write| {
        let client = client.clone();
        let done = runtime.spawn(async move {
            match write {
                Write::Move {
                    account,
                    orders,
                    to,
                } => client
                    .move_orders(&account, &orders, &to)
                    .await
                    .map(|m| moved_text(&m, &to)),
                Write::Opening {
                    account,
                    ticker,
                    to,
                } => client
                    .move_opening(&account, &ticker, &to)
                    .await
                    .map(|()| format!("The opening {ticker} holding is under {to}.")),
                Write::ClearOpening { account, ticker } => client
                    .clear_opening(&account, &ticker)
                    .await
                    .map(|()| format!("The opening {ticker} holding is under {OPENING} again.")),
                Write::Rename { account, from, to } => client
                    .rename(&account, &from, &to)
                    .await
                    .map(|m| moved_text(&m, &to)),
            }
            .map_err(|e| e.to_string())
        });
        Box::pin(async move {
            done.await
                .unwrap_or_else(|_| Err("The change was lost.".into()))
        })
    })
}

/// **galata-markets as the storer**, bounded: an order waits at most three
/// seconds for its strategy to be stored (design D8).
pub fn storer(client: Client, runtime: std::sync::Arc<tokio::runtime::Runtime>) -> Storer {
    Rc::new(move |account, client_id, strategy| {
        let client = client.clone();
        let done = runtime.spawn(async move {
            match tokio::time::timeout(
                Duration::from_secs(3),
                client.set_client_id(&account, &client_id, &strategy),
            )
            .await
            {
                Ok(Ok(())) => Ok(()),
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => Err("galata-markets did not answer within 3 seconds.".into()),
            }
        });
        Box::pin(async move {
            done.await
                .unwrap_or_else(|_| Err("The store was lost.".into()))
        })
    })
}

/// A real account's strategies: galata-markets, the wallet's link, and the
/// other real accounts it serves the desk.
#[derive(Clone)]
pub struct Real {
    pub client: Option<Client>,
    pub linked: Option<GalataAccount>,
    pub others: Vec<RealAccount>,
    pub writer: Option<Writer>,
    pub storer: Option<Storer>,
}

/// An order's strategy history, once read.
pub type HistoryRead = Option<Result<Vec<LabelChange>, String>>;

/// A change being confirmed.
#[derive(Debug, Clone, PartialEq)]
pub enum Editing {
    Move { orders: Vec<String> },
    Opening { ticker: String, size: Decimal },
    Rename { from: String },
}

/// What is drilled into, read and being changed.
#[derive(Default)]
pub struct Drill {
    /// The strategy chosen.
    pub chosen: Option<String>,
    /// Its instruments, or why they were not read.
    pub instruments: Option<Result<Instruments, String>>,
    /// The instrument chosen in it.
    pub ticker: Option<String>,
    /// That strategy's fills in it, newest first.
    pub fills: Option<Result<Vec<StrategyFill>, String>>,
    /// The period shown.
    pub period: StrategyPeriod,
    /// The real account shown in place of the linked one.
    pub shown: Option<GalataAccount>,
    /// The totals read here (every account and period but a paper account's
    /// whole epoch), and why the last read failed.
    pub own: Option<Strategies>,
    pub own_error: Option<String>,
    /// The fills chosen, by their orders' ids.
    pub selected: BTreeSet<String>,
    /// A change being confirmed, and the strategy typed for it.
    pub editing: Option<Editing>,
    input: Option<Entity<InputState>>,
    /// For a rename: how many orders and opening holdings it moves.
    pub counted: Option<Result<(usize, usize), String>>,
    /// A change sent and not yet answered.
    pub sending: bool,
    /// What the last change said, and whether it is a problem.
    pub notice: Option<(String, bool)>,
    /// An order's strategy history: its id, and what was read.
    pub history: Option<(String, HistoryRead)>,
    /// A paper account's risk, as last read, and why the latest read failed.
    pub risk: Option<galata_desk_core::risk::Measurement>,
    pub risk_error: Option<String>,
    risk_poll: Option<Task<()>>,
    /// The totals the drilled levels were last read against.
    read_at: i64,
    task: Option<Task<()>>,
    poll: Option<Task<()>>,
    write: Option<Task<()>>,
}

/// Whole dollars, grouped: `$1,500`.
fn usd(v: f64) -> String {
    crate::risk::usd(v)
}

/// A VaR share: negative is a hedge, and said so.
fn share(v: f64) -> String {
    if v < 0.0 {
        format!("{} (hedge)", crate::risk::usd_signed(v))
    } else {
        usd(v)
    }
}

fn money(value: Decimal) -> String {
    let rounded = value.round_dp(2).normalize();
    if rounded.is_zero() {
        "0".into()
    } else {
        rounded.to_string()
    }
}

fn maybe(value: Option<Decimal>, missing: &str) -> String {
    value.map_or_else(|| missing.into(), money)
}

fn computed(micros: i64) -> String {
    let seconds = micros / 1_000_000;
    let (h, m, s) = ((seconds / 3600) % 24, (seconds / 60) % 60, seconds % 60);
    format!("{h:02}:{m:02}:{s:02} UTC")
}

fn day(micros: i64) -> String {
    chrono::DateTime::from_timestamp_micros(micros)
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

fn cells(id: SharedString, values: Vec<String>, stale: bool) -> gpui_kit::Stateful<gpui_kit::Div> {
    h_flex()
        .id(id)
        .gap_3()
        .px_2()
        .py_1()
        .text_size(px(12.5))
        .when(stale, |d| d.text_color(Palette::muted()))
        .children(values.into_iter().enumerate().map(|(i, v)| {
            div()
                .when(i == 0, |d| d.w(px(150.)))
                .when(i > 0, |d| d.w(px(96.)).text_right())
                .child(v)
        }))
}

fn header(values: &[&str]) -> AnyElement {
    cells(
        "strategies-header".into(),
        values.iter().map(|v| v.to_string()).collect(),
        true,
    )
    .into_any_element()
}

fn line(id: &'static str, text: String, problem: bool) -> AnyElement {
    div()
        .id(id)
        .px_2()
        .text_size(px(12.5))
        .text_color(if problem {
            Palette::loss()
        } else {
            Palette::muted()
        })
        .child(text)
        .test_support()
        .into_any_element()
}

impl Portfolio {
    /// The account the tab reads and writes: a paper account's own, or the
    /// real account shown.
    pub fn strategy_account(&self) -> Option<GalataAccount> {
        if let Some(paper) = &self.paper {
            return Some(GalataAccount {
                venue: galata_desk_core::paper::PAPER.into(),
                alias: paper.alias.clone(),
            });
        }
        let real = self.real.as_ref()?;
        self.drill.shown.clone().or_else(|| real.linked.clone())
    }

    /// Whether the Strategies tab is offered: a paper account, or a wallet
    /// linked to a galata account (`strategy-account-link`).
    pub fn offers_strategies(&self) -> bool {
        self.paper.is_some() || self.real.as_ref().is_some_and(|r| r.linked.is_some())
    }

    /// Whether the totals are read here rather than with the account.
    fn reads_own(&self) -> bool {
        self.paper.is_none() || self.drill.period != StrategyPeriod::All
    }

    /// The account's strategies, as last read.
    pub fn strategies(&self) -> Option<&Strategies> {
        if self.reads_own() {
            self.drill.own.as_ref()
        } else {
            self.snapshot.strategies.data.as_ref()
        }
    }

    fn strategies_error(&self) -> Option<String> {
        if self.reads_own() {
            self.drill.own_error.clone()
        } else {
            self.snapshot
                .strategies
                .error
                .as_ref()
                .map(|e| e.to_string())
        }
    }

    /// What is drilled into.
    #[cfg(test)]
    pub fn drill(&self) -> &Drill {
        &self.drill
    }

    /// The strategies the ticket offers: those this desk has just used, then
    /// every one the account has, most recent first (`strategy-desk-view`).
    /// For a real account, its linked account's.
    pub fn offered_strategies(&self) -> Vec<String> {
        if self.actions.through {
            return self.through_strategies();
        }
        let mut offered = match (&self.paper, &self.real) {
            (Some(paper), _) => paper.used.clone(),
            (None, Some(real)) if real.linked.is_some() => Vec::new(),
            _ => return Vec::new(),
        };
        // A real account's are its linked account's, whatever the tab shows.
        let linked_shown = self.paper.is_some()
            || self.drill.shown.is_none()
            || self.drill.shown == self.real.as_ref().and_then(|r| r.linked.clone());
        if linked_shown {
            for row in self.strategies().map(|s| s.rows.as_slice()).unwrap_or(&[]) {
                if !offered.contains(&row.name) && row.name != OPENING {
                    offered.push(row.name.clone());
                }
            }
        }
        offered
    }

    /// **Show a real account's strategies** (`strategy-account-link`): the
    /// wallet's link, the other real accounts, and galata-markets.
    pub fn set_real(&mut self, real: Real, cx: &mut Context<Self>) {
        self.real = Some(real);
        self.drill.own = None;
        self.drill.own_error = None;
        self.poll_strategies(cx);
        cx.notify();
    }

    /// The real accounts galata-markets serves the desk, for the tab's
    /// picker.
    pub fn set_real_accounts(&mut self, others: Vec<RealAccount>, cx: &mut Context<Self>) {
        if let Some(real) = &mut self.real {
            real.others = others;
            cx.notify();
        }
    }

    /// Read the totals here, now and every few seconds while the tab is
    /// shown: a real account's, or a paper account's over a period.
    fn poll_strategies(&mut self, cx: &mut Context<Self>) {
        self.drill.poll = None;
        if !self.reads_own() || cfg!(test) {
            return;
        }
        let (Some(account), Some(client)) = (self.strategy_account(), self.strategies_client())
        else {
            return;
        };
        let period = self.drill.period;
        let runtime = Core::get(cx).runtime.clone();
        self.drill.poll = Some(cx.spawn(async move |this, cx| {
            loop {
                let shown = this
                    .update(cx, |this, _| this.tab == Tab::Strategies)
                    .unwrap_or(false);
                if shown {
                    let (client, account) = (client.clone(), account.clone());
                    let read =
                        runtime.spawn(async move { client.strategies_in(&account, period).await });
                    let answer = match read.await {
                        Ok(answer) => answer.map_err(|e| e.to_string()),
                        Err(_) => Err("The read was lost.".into()),
                    };
                    if this
                        .update(cx, |this, cx| this.set_account_strategies(answer, cx))
                        .is_err()
                    {
                        return;
                    }
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    /// **Read a paper account's risk** every few seconds while the tab is
    /// shown (`add-strategy-risk`).
    pub fn poll_paper_risk(&mut self, cx: &mut Context<Self>) {
        self.drill.risk_poll = None;
        let Some(paper) = &self.paper else { return };
        if cfg!(test) {
            return;
        }
        let (client, alias) = (paper.client.clone(), paper.alias.clone());
        let runtime = Core::get(cx).runtime.clone();
        self.drill.risk_poll = Some(cx.spawn(async move |this, cx| {
            loop {
                let shown = this
                    .update(cx, |this, _| this.tab == Tab::Strategies)
                    .unwrap_or(false);
                if shown {
                    let (client, alias) = (client.clone(), alias.clone());
                    let read = runtime.spawn(async move { client.risk(&alias).await });
                    let answer = match read.await {
                        Ok(answer) => answer,
                        Err(_) => Err(galata_desk_core::risk::RiskError::Unreachable),
                    };
                    if this
                        .update(cx, |this, cx| this.set_paper_risk(answer, cx))
                        .is_err()
                    {
                        return;
                    }
                }
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    /// A paper account's risk, as read.
    pub fn set_paper_risk(
        &mut self,
        answer: Result<galata_desk_core::risk::BookRisk, galata_desk_core::risk::RiskError>,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(book) => {
                self.drill.risk = Some(book.measurement);
                self.drill.risk_error = None;
            }
            // Not measured yet: nothing to show, and nothing wrong.
            Err(galata_desk_core::risk::RiskError::NotMeasured) => {
                self.drill.risk = None;
                self.drill.risk_error = None;
            }
            // What was read before stays, said not to be current.
            Err(e) => self.drill.risk_error = Some(e.to_string()),
        }
        cx.notify();
    }

    /// **The account's VaR, as the heading states it**: with when it was
    /// measured, or why it cannot be; `None` for a real account, or a paper
    /// account not measured yet.
    pub fn account_var_line(&self) -> Option<String> {
        self.paper.as_ref()?;
        let m = self.drill.risk.as_ref()?;
        let when = computed(m.measured_at);
        let stale = if self.drill.risk_error.is_some() {
            ", not read since"
        } else {
            ""
        };
        Some(match m.var_99_usd {
            Some(var) if m.unmeasured.is_empty() => {
                format!("Account VaR 99% {}, measured {when}{stale}", usd(var))
            }
            _ => {
                let why: Vec<String> = m
                    .unmeasured
                    .iter()
                    .map(|u| format!("{}: {}", u.what, u.why))
                    .collect();
                format!(
                    "Account VaR not measured ({}), measured {when}{stale}",
                    why.join("; ")
                )
            }
        })
    }

    /// **A strategy's VaR alone and VaR share in a paper account**, as
    /// shown; dashes while the account's risk is not measured, and a hedge's
    /// share said as such.
    pub fn strategy_var(&self, name: &str) -> Option<(String, String)> {
        self.paper.as_ref()?;
        let m = self.drill.risk.as_ref();
        let row = m.and_then(|m| m.strategies.iter().find(|r| r.strategy == name));
        Some(match row {
            Some(r) => (usd(r.var_alone_usd), share(r.var_share_usd)),
            None => ("\u{2014}".into(), "\u{2014}".into()),
        })
    }

    /// Why no strategy's VaR is stated, where galata-risk names a reason.
    pub fn strategies_risk_reasons(&self) -> Vec<String> {
        if self.paper.is_none() {
            return Vec::new();
        }
        self.drill
            .risk
            .as_ref()
            .map(|m| {
                m.strategies_unmeasured
                    .iter()
                    .map(|u| format!("{}: {}", u.what, u.why))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn strategies_client(&self) -> Option<Client> {
        match (&self.paper, &self.real) {
            (Some(paper), _) => Some(paper.client.clone()),
            (None, Some(real)) => real.client.clone(),
            _ => None,
        }
    }

    /// The totals read here, as read.
    pub fn set_account_strategies(
        &mut self,
        answer: Result<Strategies, String>,
        cx: &mut Context<Self>,
    ) {
        match answer {
            Ok(strategies) => {
                self.drill.own = Some(strategies);
                self.drill.own_error = None;
            }
            // What was read before stays, said not to be current.
            Err(why) => self.drill.own_error = Some(why),
        }
        self.strategies_changed(cx);
        cx.notify();
    }

    /// Show this period.
    pub fn choose_period(&mut self, period: StrategyPeriod, cx: &mut Context<Self>) {
        if self.drill.period == period {
            return;
        }
        self.drill.period = period;
        self.drill.own = None;
        self.drill.own_error = None;
        self.drill.read_at = 0;
        self.poll_strategies(cx);
        self.strategies_changed(cx);
        cx.notify();
    }

    /// Show another real account's strategies, or, with `None`, the linked
    /// one's.
    pub fn choose_strategy_account(
        &mut self,
        account: Option<GalataAccount>,
        cx: &mut Context<Self>,
    ) {
        self.drill = Drill {
            period: self.drill.period,
            shown: account,
            ..Drill::default()
        };
        self.poll_strategies(cx);
        cx.notify();
    }

    /// New totals: a strategy or instrument drilled into is read again.
    pub(super) fn strategies_changed(&mut self, cx: &mut Context<Self>) {
        let at = self.strategies().map_or(0, |s| s.computed_at);
        if at == self.drill.read_at {
            return;
        }
        self.drill.read_at = at;
        if let Some(strategy) = self.drill.chosen.clone() {
            self.read_instruments(strategy, cx);
        }
        if let (Some(strategy), Some(ticker)) =
            (self.drill.chosen.clone(), self.drill.ticker.clone())
        {
            self.read_fills(strategy, ticker, cx);
        }
    }

    /// Choose a strategy, or the one chosen again to close it.
    pub fn choose_strategy(&mut self, strategy: String, cx: &mut Context<Self>) {
        if self.drill.chosen.as_deref() == Some(strategy.as_str()) {
            self.drill.chosen = None;
            self.drill.instruments = None;
            self.drill.ticker = None;
            self.drill.fills = None;
        } else {
            self.drill.chosen = Some(strategy.clone());
            self.drill.instruments = None;
            self.drill.ticker = None;
            self.drill.fills = None;
            self.read_instruments(strategy, cx);
        }
        self.drill.selected.clear();
        self.drill.history = None;
        cx.notify();
    }

    /// Choose an instrument of the chosen strategy.
    pub fn choose_instrument(&mut self, ticker: String, cx: &mut Context<Self>) {
        let Some(strategy) = self.drill.chosen.clone() else {
            return;
        };
        if self.drill.ticker.as_deref() == Some(ticker.as_str()) {
            self.drill.ticker = None;
            self.drill.fills = None;
        } else {
            self.drill.ticker = Some(ticker.clone());
            self.drill.fills = None;
            self.read_fills(strategy, ticker, cx);
        }
        self.drill.selected.clear();
        self.drill.history = None;
        cx.notify();
    }

    fn read_instruments(&mut self, strategy: String, cx: &mut Context<Self>) {
        // The headless tests give the view what it would read.
        if cfg!(test) {
            return;
        }
        let (Some(account), Some(client)) = (self.strategy_account(), self.strategies_client())
        else {
            return;
        };
        let period = self.drill.period;
        let runtime = Core::get(cx).runtime.clone();
        self.drill.task = Some(cx.spawn(async move |this, cx| {
            let read =
                runtime.spawn(async move { client.strategy_in(&account, &strategy, period).await });
            let answer = match read.await {
                Ok(answer) => answer.map_err(|e| e.to_string()),
                Err(_) => Err("The read was lost.".into()),
            };
            let _ = this.update(cx, |this, cx| this.set_instruments(answer, cx));
        }));
    }

    fn read_fills(&mut self, strategy: String, ticker: String, cx: &mut Context<Self>) {
        if cfg!(test) {
            return;
        }
        let (Some(account), Some(client)) = (self.strategy_account(), self.strategies_client())
        else {
            return;
        };
        let runtime = Core::get(cx).runtime.clone();
        self.drill.task = Some(cx.spawn(async move |this, cx| {
            let read =
                runtime.spawn(async move { client.fills_in(&account, &strategy, &ticker).await });
            let answer = match read.await {
                Ok(answer) => answer.map_err(|e| e.to_string()),
                Err(_) => Err("The read was lost.".into()),
            };
            let _ = this.update(cx, |this, cx| this.set_strategy_fills(answer, cx));
        }));
    }

    /// The chosen strategy's instruments, as read.
    pub fn set_instruments(&mut self, answer: Result<Instruments, String>, cx: &mut Context<Self>) {
        let current = match &answer {
            Ok(i) => self.drill.chosen.as_deref() == Some(i.strategy.as_str()),
            Err(_) => true,
        };
        if current {
            self.drill.instruments = Some(answer);
            cx.notify();
        }
    }

    /// The chosen instrument's fills, as read.
    pub fn set_strategy_fills(
        &mut self,
        answer: Result<Vec<StrategyFill>, String>,
        cx: &mut Context<Self>,
    ) {
        // A fill no longer listed is no longer chosen.
        if let Ok(fills) = &answer {
            let listed: BTreeSet<&String> = fills.iter().map(|f| &f.order_id).collect();
            self.drill.selected.retain(|id| listed.contains(id));
        }
        self.drill.fills = Some(answer);
        cx.notify();
    }

    /// Choose a fill's order for a move, or leave it out again.
    pub fn toggle_fill(&mut self, order_id: String, cx: &mut Context<Self>) {
        if !self.drill.selected.remove(&order_id) {
            self.drill.selected.insert(order_id);
        }
        cx.notify();
    }

    // ---- changes -------------------------------------------------------------

    /// Start confirming a change: a field for the strategy it moves to.
    pub fn start_editing(&mut self, editing: Editing, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Strategy"));
        if let Editing::Rename { from } = &editing {
            self.count_rename(from.clone(), cx);
        }
        self.drill.editing = Some(editing);
        self.drill.input = Some(input);
        self.drill.notice = None;
        cx.notify();
    }

    /// Stop confirming, sending nothing.
    pub fn cancel_editing(&mut self, cx: &mut Context<Self>) {
        self.drill.editing = None;
        self.drill.input = None;
        self.drill.counted = None;
        cx.notify();
    }

    /// Type the strategy a change moves to.
    pub fn set_edit_text(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(input) = &self.drill.input {
            input.update(cx, |input, cx| {
                input.set_value(text.to_string(), window, cx)
            });
        }
    }

    fn edit_text(&self, cx: &gpui_kit::App) -> String {
        self.drill
            .input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default()
    }

    fn count_rename(&mut self, from: String, cx: &mut Context<Self>) {
        self.drill.counted = None;
        if cfg!(test) {
            return;
        }
        let (Some(account), Some(client)) = (self.strategy_account(), self.strategies_client())
        else {
            return;
        };
        let runtime = Core::get(cx).runtime.clone();
        self.drill.task = Some(cx.spawn(async move |this, cx| {
            let read = runtime.spawn(async move { client.all_fills_in(&account, &from).await });
            let answer = match read.await {
                Ok(Ok(fills)) => {
                    let orders: BTreeSet<&String> = fills
                        .iter()
                        .filter(|f| !f.is_opening())
                        .map(|f| &f.order_id)
                        .collect();
                    let openings = fills.iter().filter(|f| f.is_opening()).count();
                    Ok((orders.len(), openings))
                }
                Ok(Err(e)) => Err(e.to_string()),
                Err(_) => Err("The read was lost.".into()),
            };
            let _ = this.update(cx, |this, cx| this.set_rename_count(answer, cx));
        }));
    }

    /// How many orders and opening holdings a rename moves, as read.
    pub fn set_rename_count(
        &mut self,
        answer: Result<(usize, usize), String>,
        cx: &mut Context<Self>,
    ) {
        self.drill.counted = Some(answer);
        cx.notify();
    }

    /// What the confirmation says, for the strategy typed.
    fn confirmation(&self, to: &str) -> String {
        match &self.drill.editing {
            Some(Editing::Move { orders }) => format!(
                "Move {} ({}) to {to}? Every fill of each order moves with it.",
                match orders.len() {
                    1 => "1 order".to_string(),
                    n => format!("{n} orders"),
                },
                orders.join(", ")
            ),
            Some(Editing::Opening { ticker, size }) => format!(
                "Move the opening {ticker} holding, {}, to {to}? All of it moves.",
                size.normalize()
            ),
            Some(Editing::Rename { from }) => {
                let mut text = match &self.drill.counted {
                    Some(Ok((orders, openings))) => format!(
                        "Rename {from} to {to}? It moves {orders} orders and {openings} opening holdings."
                    ),
                    Some(Err(why)) => {
                        format!("Rename {from} to {to}? How much it moves was not read: {why}")
                    }
                    None => format!("Rename {from} to {to}? Counting what it moves\u{2026}"),
                };
                let exists = self
                    .strategies()
                    .is_some_and(|s| s.rows.iter().any(|r| r.name == to));
                if exists {
                    text.push_str(&format!(" {to} already exists: the two will be merged."));
                }
                let venue = self.strategy_account().map(|a| a.venue);
                if venue.as_deref() == Some(from.as_str()) {
                    text.push_str(&format!(
                        " Orders placed later with no strategy will be {from} again."
                    ));
                }
                text
            }
            None => String::new(),
        }
    }

    /// What the confirmation says now.
    #[cfg(test)]
    pub fn edit_says(&self, cx: &gpui_kit::App) -> String {
        self.confirmation(&self.edit_text(cx))
    }

    /// Send the change being confirmed, if its strategy is one galata-markets
    /// would take.
    pub fn confirm_editing(&mut self, cx: &mut Context<Self>) {
        let to = self.edit_text(cx);
        if let Err(why) = strategy_name_ok(&to) {
            self.drill.notice = Some((why.into(), true));
            cx.notify();
            return;
        }
        let (Some(editing), Some(account)) = (self.drill.editing.clone(), self.strategy_account())
        else {
            return;
        };
        let write = match editing {
            Editing::Move { orders } => Write::Move {
                account,
                orders,
                to,
            },
            Editing::Opening { ticker, .. } => Write::Opening {
                account,
                ticker,
                to,
            },
            Editing::Rename { from } => Write::Rename { account, from, to },
        };
        self.drill.editing = None;
        self.drill.input = None;
        self.drill.counted = None;
        self.send_write(write, cx);
    }

    /// Return an opening holding to `opening`.
    pub fn clear_opening(&mut self, ticker: String, cx: &mut Context<Self>) {
        if let Some(account) = self.strategy_account() {
            self.send_write(Write::ClearOpening { account, ticker }, cx);
        }
    }

    fn the_writer(&self, cx: &gpui_kit::App) -> Option<Writer> {
        if let Some(writer) = self.real.as_ref().and_then(|r| r.writer.clone()) {
            return Some(writer);
        }
        let client = self.strategies_client()?;
        Some(writer(client, Core::get(cx).runtime.clone()))
    }

    fn send_write(&mut self, write: Write, cx: &mut Context<Self>) {
        let Some(writer) = self.the_writer(cx) else {
            self.drill.notice = Some(("galata-markets is not connected.".into(), true));
            cx.notify();
            return;
        };
        self.drill.sending = true;
        self.drill.notice = None;
        let reply = writer(write);
        self.drill.write = Some(cx.spawn(async move |this, cx| {
            let answer = reply.await;
            let _ = this.update(cx, |this, cx| this.written(answer, cx));
        }));
        cx.notify();
    }

    /// A change answered: say so, and read again. What is shown changes only
    /// with what galata-markets then states.
    fn written(&mut self, answer: Result<String, String>, cx: &mut Context<Self>) {
        self.drill.sending = false;
        let done = answer.is_ok();
        self.drill.notice = Some(match answer {
            Ok(said) => (said, false),
            Err(why) => (format!("Not changed: {why}"), true),
        });
        if done {
            self.drill.selected.clear();
            self.drill.read_at = 0;
            self.feed.after_action();
            self.poll_strategies(cx);
            self.strategies_changed(cx);
        }
        cx.notify();
    }

    /// Read an order's strategy history, or close it.
    pub fn open_history(&mut self, order_id: String, cx: &mut Context<Self>) {
        if self.drill.history.as_ref().map(|(id, _)| id) == Some(&order_id) {
            self.drill.history = None;
            cx.notify();
            return;
        }
        self.drill.history = Some((order_id.clone(), None));
        cx.notify();
        if cfg!(test) {
            return;
        }
        let (Some(account), Some(client)) = (self.strategy_account(), self.strategies_client())
        else {
            return;
        };
        let runtime = Core::get(cx).runtime.clone();
        self.drill.task = Some(cx.spawn(async move |this, cx| {
            let id = order_id.clone();
            let read = runtime.spawn(async move { client.label_history(&account, &id).await });
            let answer = match read.await {
                Ok(answer) => answer.map_err(|e| e.to_string()),
                Err(_) => Err("The read was lost.".into()),
            };
            let _ = this.update(cx, |this, cx| this.set_label_history(order_id, answer, cx));
        }));
    }

    /// An order's strategy history, as read.
    pub fn set_label_history(
        &mut self,
        order_id: String,
        answer: Result<Vec<LabelChange>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.drill.history.as_ref().map(|(id, _)| id) == Some(&order_id) {
            self.drill.history = Some((order_id, Some(answer)));
            cx.notify();
        }
    }

    // ---- drawing ---------------------------------------------------------------

    /// The Strategies tab's body.
    pub(super) fn strategies_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut body = v_flex()
            .id("strategies")
            .gap_1()
            .overflow_y_scroll()
            .child(self.strategies_heading(cx));
        if let Some((text, problem)) = &self.drill.notice {
            body = body.child(line("strategies-notice", text.clone(), *problem));
        }
        if self.drill.editing.is_some() {
            body = body.child(self.editor(cx));
        }
        let Some(strategies) = self.strategies() else {
            if let Some(error) = self.strategies_error() {
                return body
                    .child(line(
                        "strategies-failed",
                        format!("The strategies were not read: {error}"),
                        false,
                    ))
                    .into_any_element();
            }
            return body
                .children((0..3).map(|_| ui::placeholder(px(9999.), px(18.))))
                .into_any_element();
        };
        if !strategies.openings_unknown.is_empty() {
            body = body.child(line(
                "strategies-openings-unknown",
                format!(
                    "What was held before the history began is not known for {}: a spot pair's token is not known yet.",
                    strategies.openings_unknown.join(", ")
                ),
                false,
            ));
        }
        if strategies.rows.is_empty() {
            return body
                .child(line(
                    "strategies-empty",
                    if self.paper.is_some() {
                        "No order has filled in this epoch yet.".into()
                    } else {
                        "No order has filled in this account's history yet.".into()
                    },
                    false,
                ))
                .into_any_element();
        }
        let all = strategies.total_includes_unrealised;
        let paper = self.paper.is_some();
        let mut columns = vec![
            "Strategy",
            if all { "Total" } else { "Realised total" },
            "Realised",
            "Unrealised",
            "Fees",
            "Funding",
            "Net exposure",
        ];
        if paper {
            columns.extend(["VaR alone", "VaR share"]);
        }
        body = body.child(header(&columns));
        for (i, why) in self.strategies_risk_reasons().into_iter().enumerate() {
            body = body.child(
                div()
                    .id(SharedString::from(format!("strategies-risk-reason-{i}")))
                    .px_2()
                    .text_size(px(12.))
                    .text_color(Palette::muted())
                    .child(format!("No strategy's VaR is stated. {why}"))
                    .test_support(),
            );
        }
        let editing = self.drill.editing.is_some() || self.drill.sending;
        for row in &strategies.rows {
            let name = row.name.clone();
            let chosen = self.drill.chosen.as_deref() == Some(name.as_str());
            let renamed = name.clone();
            let mut values = vec![
                format!("{} {}", if chosen { "▾" } else { "▸" }, row.name),
                maybe(row.total, "–"),
                maybe(row.realised, "unknown"),
                maybe(row.unrealised, "stale"),
                money(row.fees),
                money(row.funding),
                money(row.net_exposure),
            ];
            if let Some((alone, share)) = self.strategy_var(&row.name) {
                values.extend([alone, share]);
            }
            body = body.child(
                h_flex()
                    .child(
                        cells(format!("strategy-{name}").into(), values, row.stale)
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_strategy(name.clone(), cx)
                            }))
                            .test_support(),
                    )
                    .when(row.name != galata_desk_core::paper::PAPER, |d| {
                        d.child(
                            Button::new(SharedString::from(format!("strategy-rename-{renamed}")))
                                .xsmall()
                                .ghost()
                                .label("Rename…")
                                .disabled(editing)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_editing(
                                        Editing::Rename {
                                            from: renamed.clone(),
                                        },
                                        window,
                                        cx,
                                    )
                                })),
                        )
                    }),
            );
            if chosen {
                body = body.child(self.instruments_body(cx));
            }
        }
        body.into_any_element()
    }

    /// Whose strategies, over which period, computed when.
    fn strategies_heading(&self, cx: &mut Context<Self>) -> AnyElement {
        let strategies = self.strategies();
        let mut heading = h_flex()
            .gap_2()
            .px_2()
            .pt_1()
            .flex_wrap()
            .text_size(px(12.))
            .text_color(Palette::muted());
        heading = match (&self.paper, self.strategy_account()) {
            (Some(_), _) => heading.child(
                div()
                    .id("strategies-paper")
                    .px_2()
                    .rounded(px(5.))
                    .bg(Palette::amber().opacity(0.16))
                    .text_color(Palette::amber())
                    .child("PAPER")
                    .test_support(),
            ),
            (None, Some(account)) => heading.child(
                div()
                    .id("strategies-account")
                    .px_2()
                    .rounded(px(5.))
                    .border_1()
                    .border_color(Palette::line())
                    .child(account.label())
                    .test_support(),
            ),
            (None, None) => heading,
        };
        // Another real account galata-markets serves the desk, shown here
        // only.
        if let Some(real) = &self.real {
            let shown = self.strategy_account();
            for (i, other) in real.others.iter().enumerate() {
                if Some(&other.account) == shown.as_ref() {
                    continue;
                }
                let account = other.account.clone();
                let linked = real.linked.as_ref() == Some(&account);
                heading = heading.child(
                    Button::new(("strategies-account-pick", i))
                        .xsmall()
                        .ghost()
                        .label(other.label())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            let to = (!linked).then(|| account.clone());
                            this.choose_strategy_account(to, cx)
                        })),
                );
            }
        }
        for period in StrategyPeriod::ALL {
            let on = self.drill.period == period;
            heading = heading.child(
                Button::new(SharedString::from(format!(
                    "strategies-period-{}",
                    period.label()
                )))
                .xsmall()
                .when(on, |b| b.primary())
                .when(!on, |b| b.ghost())
                .label(period.label())
                .on_click(cx.listener(move |this, _, _, cx| this.choose_period(period, cx))),
            );
        }
        if let Some(s) = strategies {
            let span = match (s.epoch, s.history_from) {
                (0, Some(from)) => format!("History from {}", day(from)),
                (0, None) => "History".to_string(),
                (epoch, _) => format!("Epoch {epoch}"),
            };
            heading = heading.child(
                div()
                    .id("strategies-computed")
                    .child(format!(
                        "{span}, computed {}{}",
                        computed(s.computed_at),
                        if self.strategies_error().is_some() {
                            ", not read since"
                        } else {
                            ""
                        }
                    ))
                    .test_support(),
            );
        }
        if let Some(var) = self.account_var_line() {
            heading = heading.child(div().id("strategies-account-var").child(var).test_support());
        }
        if self.drill.period != StrategyPeriod::All {
            heading = heading.child(
                div()
                    .id("strategies-now-note")
                    .child("Realised, fees and funding over the period; positions and unrealised as of now.")
                    .test_support(),
            );
        }
        heading.into_any_element()
    }

    /// The change being confirmed: the strategy it moves to, what it does,
    /// and confirm or cancel.
    fn editor(&self, cx: &mut Context<Self>) -> AnyElement {
        let to = self.edit_text(cx);
        let mut offered: Vec<String> = self
            .strategies()
            .map(|s| s.rows.iter().map(|r| r.name.clone()).collect())
            .unwrap_or_default();
        offered.retain(|n| n != OPENING);
        let what = if to.is_empty() {
            "Type or choose the strategy it moves to.".to_string()
        } else {
            self.confirmation(&to)
        };
        let mut editor = v_flex()
            .id("strategy-edit")
            .mx_2()
            .p_2()
            .gap_2()
            .border_1()
            .border_color(Palette::line())
            .rounded(px(8.))
            .text_size(px(12.5));
        if let Some(input) = &self.drill.input {
            editor = editor.child(Input::new(input));
        }
        editor = editor
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .children(offered.into_iter().enumerate().map(|(i, name)| {
                        let chosen = name.clone();
                        Button::new(("strategy-edit-offer", i))
                            .xsmall()
                            .ghost()
                            .label(name)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.set_edit_text(&chosen, window, cx);
                                cx.notify();
                            }))
                    })),
            )
            .child(div().id("strategy-edit-says").child(what).test_support())
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("strategy-edit-confirm")
                            .small()
                            .primary()
                            .label("Confirm")
                            .disabled(to.is_empty() || self.drill.sending)
                            .on_click(cx.listener(|this, _, _, cx| this.confirm_editing(cx))),
                    )
                    .child(
                        Button::new("strategy-edit-cancel")
                            .small()
                            .label("Cancel")
                            .on_click(cx.listener(|this, _, _, cx| this.cancel_editing(cx))),
                    ),
            );
        editor.into_any_element()
    }

    fn instruments_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = v_flex().pl_4().gap_1();
        let busy = self.drill.editing.is_some() || self.drill.sending;
        match &self.drill.instruments {
            None => {
                return rows
                    .child(ui::placeholder(px(9999.), px(18.)))
                    .into_any_element();
            }
            Some(Err(why)) => {
                return rows
                    .child(line("instruments-failed", why.clone(), false))
                    .into_any_element();
            }
            Some(Ok(instruments)) => {
                rows = rows.child(header(&[
                    "Instrument",
                    "Position",
                    "Entry",
                    "Mark",
                    "Unrealised",
                    "Spot",
                    "Perpetual",
                    "Options Δ",
                ]));
                for row in &instruments.rows {
                    let ticker = row.ticker.clone();
                    let chosen = self.drill.ticker.as_deref() == Some(ticker.as_str());
                    let entry = match (row.entry, row.entry_unknown) {
                        (_, true) => "unknown".to_string(),
                        (Some(e), _) => e.normalize().to_string(),
                        (None, _) => "–".to_string(),
                    };
                    let mut line_row = h_flex().child(
                        cells(
                            format!("instrument-{ticker}").into(),
                            vec![
                                format!(
                                    "{} {} ({})",
                                    if chosen { "▾" } else { "▸" },
                                    row.ticker,
                                    row.leg
                                ),
                                row.size.normalize().to_string(),
                                entry,
                                row.mark
                                    .map_or("stale".into(), |m| m.normalize().to_string()),
                                maybe(
                                    row.unrealised,
                                    if row.entry_unknown {
                                        "unknown"
                                    } else {
                                        "stale"
                                    },
                                ),
                                money(row.spot),
                                money(row.perp),
                                money(row.options),
                            ],
                            row.stale,
                        )
                        .cursor_pointer()
                        .on_click({
                            let ticker = ticker.clone();
                            cx.listener(move |this, _, _, cx| {
                                this.choose_instrument(ticker.clone(), cx)
                            })
                        })
                        .test_support(),
                    );
                    // The account's opening holding, where this strategy
                    // holds it: moved, or returned, as a whole.
                    if let Some(size) = row.opening {
                        let moving = ticker.clone();
                        line_row = line_row.child(
                            Button::new(SharedString::from(format!("opening-move-{ticker}")))
                                .xsmall()
                                .ghost()
                                .label("Move opening…")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.start_editing(
                                        Editing::Opening {
                                            ticker: moving.clone(),
                                            size,
                                        },
                                        window,
                                        cx,
                                    )
                                })),
                        );
                        if self.drill.chosen.as_deref() != Some(OPENING) {
                            let back = ticker.clone();
                            line_row = line_row.child(
                                Button::new(SharedString::from(format!("opening-clear-{ticker}")))
                                    .xsmall()
                                    .ghost()
                                    .label("Return to opening")
                                    .disabled(busy)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.clear_opening(back.clone(), cx)
                                    })),
                            );
                        }
                    }
                    rows = rows.child(line_row);
                    if chosen {
                        rows = rows.child(self.fills_body(cx));
                    }
                }
            }
        }
        rows.into_any_element()
    }

    fn fills_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = v_flex().pl_4().gap_1();
        let busy = self.drill.editing.is_some() || self.drill.sending;
        let fills = match &self.drill.fills {
            None => {
                return rows
                    .child(ui::placeholder(px(9999.), px(18.)))
                    .into_any_element();
            }
            Some(Err(why)) => {
                return rows
                    .child(line("fills-failed", why.clone(), false))
                    .into_any_element();
            }
            Some(Ok(fills)) => fills,
        };
        let selected: Vec<String> = self.drill.selected.iter().cloned().collect();
        let mut rows = rows.child(
            h_flex()
                .gap_2()
                .child(header(&["Order", "Side", "Size", "Price", "Fee"]))
                .child(
                    Button::new("strategy-move")
                        .xsmall()
                        .label(match selected.len() {
                            0 => "Move to…".to_string(),
                            n => format!("Move {n} to…"),
                        })
                        .disabled(selected.is_empty() || busy)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start_editing(
                                Editing::Move {
                                    orders: selected.clone(),
                                },
                                window,
                                cx,
                            )
                        })),
                ),
        );
        for (i, f) in fills.iter().enumerate() {
            let opening = f.is_opening();
            let picked = self.drill.selected.contains(&f.order_id);
            let (id, history_id) = (f.order_id.clone(), f.order_id.clone());
            rows = rows.child(
                h_flex()
                    .child(
                        Button::new(("strategy-fill-select", i))
                            .xsmall()
                            .ghost()
                            .label(if picked { "☑" } else { "☐" })
                            // An opening holding moves on its own, whole.
                            .disabled(opening || busy)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.toggle_fill(id.clone(), cx)),
                            ),
                    )
                    .child(
                        cells(
                            format!("strategy-fill-{i}").into(),
                            vec![
                                if opening {
                                    "opening".to_string()
                                } else {
                                    f.order_id.clone()
                                },
                                f.side.clone(),
                                f.size.normalize().to_string(),
                                f.price
                                    .map_or("unknown".into(), |p| p.normalize().to_string()),
                                money(f.fee),
                            ],
                            false,
                        )
                        .test_support(),
                    )
                    .child(
                        Button::new(("strategy-fill-history", i))
                            .xsmall()
                            .ghost()
                            .label("History")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_history(history_id.clone(), cx)
                            })),
                    ),
            );
        }
        if let Some((order_id, read)) = &self.drill.history {
            rows = rows.child(history_body(order_id, read.as_ref()));
        }
        rows.into_any_element()
    }
}

fn history_body(order_id: &str, read: Option<&Result<Vec<LabelChange>, String>>) -> AnyElement {
    let what = order_id
        .strip_prefix("opening:")
        .map(|t| format!("The opening {t} holding"))
        .unwrap_or_else(|| format!("Order {order_id}"));
    let mut body = v_flex()
        .id("label-history")
        .mx_2()
        .p_2()
        .gap_1()
        .border_1()
        .border_color(Palette::line())
        .rounded(px(8.))
        .text_size(px(12.5))
        .child(div().child(format!("{what}: its strategy's changes, oldest first")))
        .test_support();
    body = match read {
        None => body.child(ui::placeholder(px(9999.), px(16.))),
        Some(Err(why)) => body.child(div().text_color(Palette::muted()).child(why.clone())),
        Some(Ok(changes)) if changes.is_empty() => body.child(
            div()
                .text_color(Palette::muted())
                .child("Never moved: it is where it was placed."),
        ),
        Some(Ok(changes)) => body.children(changes.iter().enumerate().map(|(i, c)| {
            div()
                .id(("label-change", i))
                .child(format!(
                    "{} → {}, by {}, at {}",
                    c.from,
                    c.strategy.as_deref().unwrap_or("cleared"),
                    c.by,
                    computed(c.at_micros)
                ))
                .test_support()
        })),
    };
    body.into_any_element()
}
