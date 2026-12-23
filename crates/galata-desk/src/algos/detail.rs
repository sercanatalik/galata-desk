//! **An algo's detail, as the board lays it out** (`redesign-desk-algos` D7).
//!
//! ```text
//!   a1  REAL  ● Running
//!   Trades hyperliquid/acct · s1 · run r1
//!   ▲ Its runner has not reported for 6 minutes: …          (when needed)
//!   [Runner] [Market data] [Orders] [Account]                four checks
//!   controls, with the reason under any that is unavailable
//!   Made and done, under one period switch
//!   [Now] [Past trades] [Limits] [Params] [Changes]
//! ```
//!
//! The four shapes are the board's: ● running (and starting, with its
//! word), ◐ paused, ▲ needs attention, □ disabled. Each state keeps its word
//! beside its shape, so no state is told by shape or colour alone.

use galata_desk_core::algos::feed::Detail;
use galata_desk_core::algos::format as f;
use galata_desk_core::algos::state::State;
use galata_desk_core::markets::{Algo, Check, ExecAccount};
use galata_desk_core::model::{OrderRow, Side};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Hsla, SharedString, TestSupportExt, div, px};

use crate::theme::{MONO, Palette};
use crate::ui;

/// The board's shape for a state. Unknown, an algo whose status is not
/// served, reads with the disabled shape and its own word: it is not counted
/// as needing attention, and is not running.
pub fn shape(state: State) -> &'static str {
    match state {
        State::Running | State::Starting => "\u{25CF}",
        State::Paused => "\u{25D0}",
        State::NotReporting | State::Failed => "\u{25B2}",
        State::Disabled | State::Unknown => "\u{25A1}",
    }
}

/// A state's shape, in its colour.
pub fn mark(state: State) -> AnyElement {
    div()
        .w(px(12.))
        .flex_shrink_0()
        .text_size(px(12.))
        .text_color(ui::state_colour(state))
        .child(shape(state))
        .into_any_element()
}

/// A state's shape and its word.
pub fn badge(state: State) -> gpui_kit::Div {
    gpui_kit::component::h_flex()
        .gap(px(6.))
        .child(mark(state))
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .text_color(ui::state_colour(state))
                .child(state.label()),
        )
}

/// `REAL` or `PAPER`, read from the record's venue (design D2).
pub fn tag(algo: &Algo) -> &'static str {
    if algo.on_paper() { "PAPER" } else { "REAL" }
}

/// What it trades: its account, strategy, run, and for a paper algo its
/// epoch.
pub fn trades_line(algo: &Algo, epoch: Option<u32>) -> String {
    let mut parts = vec![format!("Trades {}", algo.account()), algo.strategy.clone()];
    if let Some(run) = algo.status.as_ref().and_then(|s| s.run.as_ref()) {
        parts.push(format!("run {run}"));
    }
    if algo.on_paper() {
        parts.push(match epoch {
            Some(e) => format!("epoch {e}"),
            None => "epoch not stated".into(),
        });
    }
    parts.join(" \u{b7} ")
}

/// A span in words: `6 minutes`, `40 seconds`, `2 hours`.
fn span(seconds: i64) -> String {
    let plural = |n: i64, one: &str| {
        if n == 1 {
            format!("1 {one}")
        } else {
            format!("{n} {one}s")
        }
    };
    match seconds.max(0) {
        s if s < 60 => plural(s, "second"),
        s if s < 3_600 => plural(s / 60, "minute"),
        s if s < 86_400 => plural(s / 3_600, "hour"),
        s => plural(s / 86_400, "day"),
    }
}

/// One sentence on what is wrong with an algo that needs attention, and
/// what it means.
pub fn banner(algo: &Algo, state: State, now_ms: u64) -> Option<String> {
    let status = algo.status.as_ref()?;
    match state {
        State::NotReporting => Some(match status.written_at_micros {
            Some(at) if status.freshness == "stale" => format!(
                "Its runner has not reported for {}: its resting orders are not being managed.",
                span((now_ms as i64 - at / 1_000) / 1_000)
            ),
            _ if status.freshness == "never" => {
                "Its runner has never reported: its resting orders are not being managed."
                    .to_string()
            }
            _ => "Its runner does not agree with its record: its resting orders are not being \
                  managed as the record says."
                .to_string(),
        }),
        State::Failed => {
            let what = status
                .last_failure
                .as_ref()
                .and_then(|failure| failure.what.clone())
                .unwrap_or_else(|| "no reason stated".into());
            Some(format!(
                "Its runner failed ({what}): its resting orders are not being managed until it \
                 starts again."
            ))
        }
        _ => None,
    }
}

/// One of the four checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Health {
    pub id: &'static str,
    pub name: &'static str,
    pub word: String,
    pub line: String,
    pub wrong: bool,
}

impl Health {
    /// As a test reads it.
    pub fn text(&self) -> String {
        format!(
            "{}: {} | {}{}",
            self.name,
            self.word,
            self.line,
            if self.wrong { " | wrong" } else { "" }
        )
    }
}

/// The check of one resting order, joined by its venue client id, else
/// by the runner's own id.
pub fn check_of<'a>(order: &OrderRow, checks: Option<&'a [Check]>) -> Option<&'a Check> {
    let id = order.client_id.as_deref()?;
    checks?.iter().find(|c| {
        c.cloid
            .as_deref()
            .is_some_and(|cloid| cloid.eq_ignore_ascii_case(id))
            || c.client_order_id == id
    })
}

/// The four checks: the runner's report, market data, orders and the
/// account.
pub fn health(algo: &Algo, detail: Option<&Detail>, now_ms: u64) -> [Health; 4] {
    let status = algo.status.as_ref();
    let ago = |at: i64| f::ago(at, now_ms);
    let runner = match status {
        None => Health {
            id: "health-runner",
            name: "Runner",
            word: "not served".into(),
            line: "This galata-markets serves no runner status.".into(),
            wrong: algo.enabled,
        },
        Some(s) => {
            let agrees = match s.follows.as_str() {
                "yes" => "agrees with its record",
                "no" => "does not agree with its record yet",
                _ => "agreement unknown",
            };
            let when = match s.written_at_micros {
                Some(at) => format!("reported {}", ago(at)),
                None => "never reported".into(),
            };
            Health {
                id: "health-runner",
                name: "Runner",
                word: s.freshness.clone(),
                line: format!("{when} \u{b7} {agrees}"),
                wrong: algo.enabled && (s.freshness != "fresh" || s.follows == "no"),
            }
        }
    };
    let market = match status.and_then(|s| s.last_market_micros) {
        Some(at) => Health {
            id: "health-market",
            name: "Market data",
            word: "reading".into(),
            line: format!("last {}", ago(at)),
            wrong: algo.enabled && (now_ms as i64 - at / 1_000) > 60_000,
        },
        None => Health {
            id: "health-market",
            name: "Market data",
            word: "not reading".into(),
            line: "The runner states no market data.".into(),
            wrong: algo.enabled,
        },
    };
    let checks = status.and_then(|s| s.checks.as_deref());
    let orders = match detail.and_then(|d| d.orders.as_ref()) {
        None => Health {
            id: "health-orders",
            name: "Orders",
            word: "unknown".into(),
            line: "Its account's orders cannot be read.".into(),
            wrong: false,
        },
        Some(orders) => {
            let stuck: Vec<&Check> = orders
                .iter()
                .filter_map(|o| check_of(o, checks))
                .filter(|c| c.stuck())
                .collect();
            let word = if stuck.is_empty() {
                format!("{} resting", orders.len())
            } else {
                format!("{} resting, {} stuck", orders.len(), stuck.len())
            };
            let line = match (checks, stuck.first()) {
                (None, _) => "No check stated: its runner reports none.".to_string(),
                (Some(_), None) => "None stuck by its own check.".to_string(),
                (Some(_), Some(c)) => match c.check.as_deref() {
                    Some("cancel_unconfirmed") => "A cancel is not confirmed.".to_string(),
                    Some("unacked") => "An order is not acknowledged.".to_string(),
                    Some("crossed_unfilled") => "An order crossed and is not filled.".to_string(),
                    _ => format!("An order reads {}.", c.words()),
                },
            };
            Health {
                id: "health-orders",
                name: "Orders",
                word,
                line,
                wrong: !stuck.is_empty(),
            }
        }
    };
    let account = if algo.on_paper() {
        let epoch = detail
            .and_then(|d| d.figures.last())
            .and_then(|f| f.epoch)
            .or_else(|| {
                detail
                    .and_then(|d| d.activity.as_ref())
                    .and_then(|a| a.epoch)
            });
        Health {
            id: "health-account",
            name: "Account",
            word: "paper".into(),
            line: match epoch {
                Some(e) => format!("{} \u{b7} epoch {e}", algo.account()),
                None => format!("{} \u{b7} epoch not stated", algo.account()),
            },
            wrong: false,
        }
    } else {
        account_health(algo, detail.and_then(|d| d.account.as_ref()), now_ms)
    };
    [runner, market, orders, account]
}

fn account_health(algo: &Algo, account: Option<&ExecAccount>, now_ms: u64) -> Health {
    let Some(account) = account else {
        return Health {
            id: "health-account",
            name: "Account",
            word: "unknown".into(),
            line: format!("{}: galata-exec's report cannot be read.", algo.account()),
            wrong: false,
        };
    };
    let guard = match &account.guard {
        None => "no guard reports on this venue".to_string(),
        Some(guard) => match (guard.last_cancelled, guard.checked_ms) {
            (Some(c), _) => format!(
                "its guard last cancelled {} {} {}",
                c.orders,
                if c.orders == 1 { "order" } else { "orders" },
                f::ago(c.at_ms as i64 * 1_000, now_ms)
            ),
            (None, Some(at)) => format!(
                "its guard checked {}, and has never cancelled",
                f::ago(at as i64 * 1_000, now_ms)
            ),
            (None, None) => "its guard has never cancelled".to_string(),
        },
    };
    let (word, wrong) = match account.halted {
        Some(true) => ("halted", true),
        Some(false) => ("trading", false),
        None => ("unknown", false),
    };
    Health {
        id: "health-account",
        name: "Account",
        word: word.into(),
        line: match account.capabilities.as_ref().filter(|c| c.version == 1) {
            Some(c) => format!("{guard} · TP/SL {} · TWAP {}", c.protection, c.twap),
            None => guard,
        },
        wrong,
    }
}

/// The strip: four checks side by side, a wrong one in amber with ▲.
pub fn strip(checks: &[Health]) -> AnyElement {
    gpui_kit::component::h_flex()
        .id("health-strip")
        .gap_3()
        .flex_wrap()
        .children(checks.iter().map(|check| {
            let tone: Hsla = if check.wrong {
                Palette::amber_text()
            } else {
                Palette::text()
            };
            ui::panel()
                .id(check.id)
                .flex_1()
                .min_w(px(170.))
                .px_3()
                .py_2()
                .gap(px(3.))
                .when(check.wrong, |d| d.border_color(Palette::amber()))
                .child(ui::heading(check.name))
                .child(
                    gpui_kit::component::h_flex()
                        .gap(px(6.))
                        .text_size(px(14.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(tone)
                        .when(check.wrong, |d| d.child("\u{25B2}"))
                        .child(SharedString::from(check.word.clone())),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(Palette::muted())
                        .child(SharedString::from(check.line.clone())),
                )
                .aria_label(SharedString::from(check.text()))
                .test_support()
        }))
        .test_support()
        .into_any_element()
}

/// The banner across the detail, for an algo needing attention.
pub fn banner_element(text: String) -> AnyElement {
    gpui_kit::component::h_flex()
        .id("attention-banner")
        .gap_2()
        .px_3()
        .py_2()
        .rounded(px(6.))
        .bg(Palette::amber().opacity(0.12))
        .border_1()
        .border_color(Palette::amber().opacity(0.5))
        .text_size(px(13.))
        .text_color(Palette::amber_text())
        .child("\u{25B2}")
        .child(SharedString::from(text.clone()))
        .aria_label(SharedString::from(text))
        .test_support()
        .into_any_element()
}

/// A figure stated as text, or `unknown`.
fn text_or_unknown(text: Option<&String>) -> String {
    text.cloned().unwrap_or_else(|| "unknown".into())
}

/// One holding's USD value: its size at its mark, signed; `None` where
/// either is not stated.
pub fn usd_value(size: Option<&str>, mark: Option<&str>) -> Option<f64> {
    let size: f64 = size?.parse().ok()?;
    let mark: f64 = mark?.parse().ok()?;
    Some(size * mark)
}

/// A PnL: signed, `+$1.00` or `-$1.00`.
fn pnl(value: Option<f64>) -> String {
    match value {
        None => "unknown".into(),
        Some(v) => format!("{}{}", if v < 0. { "-" } else { "+" }, usd(Some(v.abs()))),
    }
}

fn usd(value: Option<f64>) -> String {
    match value {
        None => "unknown".into(),
        Some(v) => {
            let sign = if v < 0. { "-" } else { "" };
            format!("{sign}${:.2}", v.abs())
        }
    }
}

/// The Now tab: holdings with USD value and unrealised, a net row, then
/// the resting orders with the algo's own check of each.
pub fn now_tab(
    algo: &Algo,
    detail: Option<&Detail>,
    now_ms: u64,
    drawn_holdings: &mut Vec<String>,
    drawn_orders: &mut Vec<String>,
) -> AnyElement {
    let cell = |text: String, width: f32| {
        div()
            .w(px(width))
            .flex_shrink_0()
            .font_family(MONO)
            .text_size(px(12.5))
            .child(SharedString::from(text))
    };
    let head = |text: &'static str, width: f32| {
        div()
            .w(px(width))
            .flex_shrink_0()
            .text_size(px(11.5))
            .text_color(Palette::faint())
            .child(text)
    };
    let held: Vec<_> = detail
        .map(|d| {
            d.holdings
                .iter()
                .filter(|h| h.size.as_deref().is_some_and(|s| f::sign(s) != 0))
                .collect()
        })
        .unwrap_or_default();
    let holdings: AnyElement = if detail.is_none() {
        ui::placeholder(px(200.), px(14.)).into_any_element()
    } else if held.is_empty() {
        drawn_holdings.push("flat".into());
        ui::label("Flat: it holds nothing now.").into_any_element()
    } else {
        let mut net_value = Some(0.0_f64);
        let mut net_unrealised = Some(0.0_f64);
        let rows: Vec<_> = held
            .iter()
            .map(|h| {
                let value = usd_value(h.size.as_deref(), h.mark.as_deref());
                let unrealised: Option<f64> = h.unrealised.as_deref().and_then(|u| u.parse().ok());
                net_value = net_value.zip(value).map(|(a, b)| a + b);
                net_unrealised = net_unrealised.zip(unrealised).map(|(a, b)| a + b);
                let line = format!(
                    "{} {} entry {} mark {} value {} unrealised {}",
                    h.ticker,
                    text_or_unknown(h.size.as_ref()),
                    text_or_unknown(h.entry.as_ref()),
                    text_or_unknown(h.mark.as_ref()),
                    usd(value),
                    pnl(unrealised)
                );
                drawn_holdings.push(line);
                gpui_kit::component::h_flex()
                    .py(px(5.))
                    .border_t_1()
                    .border_color(Palette::rule())
                    .child(cell(h.ticker.clone(), 130.))
                    .child(cell(text_or_unknown(h.size.as_ref()), 110.))
                    .child(cell(text_or_unknown(h.entry.as_ref()), 110.))
                    .child(cell(text_or_unknown(h.mark.as_ref()), 110.))
                    .child(cell(usd(value), 120.))
                    .child(cell(pnl(unrealised), 120.))
            })
            .collect();
        drawn_holdings.push(format!(
            "Net value {} unrealised {}",
            usd(net_value),
            pnl(net_unrealised)
        ));
        gpui_kit::component::v_flex()
            .child(
                gpui_kit::component::h_flex()
                    .pb(px(5.))
                    .child(head("INSTRUMENT", 130.))
                    .child(head("SIZE", 110.))
                    .child(head("ENTRY", 110.))
                    .child(head("MARK", 110.))
                    .child(head("USD VALUE", 120.))
                    .child(head("UNREALISED", 120.)),
            )
            .children(rows)
            .child(
                gpui_kit::component::h_flex()
                    .id("holdings-net")
                    .py(px(5.))
                    .border_t_1()
                    .border_color(Palette::rule())
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(cell("Net".into(), 460.))
                    .child(cell(usd(net_value), 120.))
                    .child(cell(pnl(net_unrealised), 120.))
                    .test_support(),
            )
            .into_any_element()
    };
    let checks = algo.status.as_ref().and_then(|s| s.checks.as_deref());
    let orders: AnyElement = match detail.map(|d| d.orders.as_ref()) {
        None => ui::placeholder(px(200.), px(14.)).into_any_element(),
        Some(None) => {
            drawn_orders.push("unknown".into());
            ui::label("Its account's resting orders cannot be read.").into_any_element()
        }
        Some(Some(orders)) if orders.is_empty() => {
            drawn_orders.push("none".into());
            ui::label("No resting orders.").into_any_element()
        }
        Some(Some(orders)) => gpui_kit::component::v_flex()
            .child(
                gpui_kit::component::h_flex()
                    .pb(px(5.))
                    .child(head("INSTRUMENT", 110.))
                    .child(head("SIDE", 60.))
                    .child(head("SIZE", 100.))
                    .child(head("PRICE", 110.))
                    .child(head("AGE", 90.))
                    .child(head("ITS OWN CHECK", 220.)),
            )
            .children(orders.iter().enumerate().map(|(ix, o)| {
                let check = check_of(o, checks);
                let words = check.map_or("no check stated", Check::words);
                let stuck = check.is_some_and(Check::stuck);
                let side = match o.side {
                    Side::Buy => "Buy",
                    Side::Sell => "Sell",
                };
                let age = f::ago(o.placed_ms as i64 * 1_000, now_ms);
                drawn_orders.push(format!(
                    "{} {side} {} at {} {age}: {words}{}",
                    o.market,
                    o.remaining.normalize(),
                    o.price.normalize(),
                    if stuck { " (needs attention)" } else { "" }
                ));
                gpui_kit::component::h_flex()
                    .id(("resting-order", ix))
                    .py(px(5.))
                    .border_t_1()
                    .border_color(Palette::rule())
                    .child(cell(o.market.clone(), 110.))
                    .child(cell(side.into(), 60.))
                    .child(cell(o.remaining.normalize().to_string(), 100.))
                    .child(cell(o.price.normalize().to_string(), 110.))
                    .child(cell(age, 90.))
                    .child(
                        cell(
                            format!("{}{words}", if stuck { "\u{25B2} " } else { "" }),
                            220.,
                        )
                        .text_color(if stuck {
                            Palette::amber_text()
                        } else if check.is_none() {
                            Palette::faint()
                        } else {
                            Palette::text()
                        }),
                    )
                    .test_support()
            }))
            .into_any_element(),
    };
    gpui_kit::component::v_flex()
        .id("tab-now-body")
        .gap_3()
        .child(
            ui::panel()
                .id("holdings")
                .px_4()
                .py_3()
                .gap_2()
                .child(ui::heading("HOLDING NOW"))
                .child(holdings)
                .test_support(),
        )
        .child(
            ui::panel()
                .id("resting-orders")
                .px_4()
                .py_3()
                .gap_2()
                .child(ui::heading("RESTING ORDERS"))
                .child(orders)
                .test_support(),
        )
        .test_support()
        .into_any_element()
}
