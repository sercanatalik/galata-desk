//! **A paper account's strategies** (`add-strategy-attribution`,
//! `strategy-desk-view`): each strategy's PnL and exposure, read from
//! galata-markets, and down from a strategy to its instruments and from an
//! instrument to its fills.
//!
//! The totals come with the account's own reads (the paper feed's, every two
//! seconds and at once after an order action), so they follow the account
//! without being asked. A strategy or instrument chosen is read again when
//! those totals change.
//!
//! **Read-only**: nothing here moves an order or renames a strategy. The
//! routes exist for a later change; the panel offers no control for them.

use galata_desk_core::market::fills::Fills;
use galata_desk_core::paper::{Instruments, Strategies};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, SharedString, Task, TestSupportExt, div, px};

use super::Portfolio;
use crate::Core;
use crate::theme::Palette;
use crate::ui;

/// What is drilled into, and what was read for it.
#[derive(Default)]
pub struct Drill {
    /// The strategy chosen.
    pub chosen: Option<String>,
    /// Its instruments, or why they were not read.
    pub instruments: Option<Result<Instruments, String>>,
    /// The instrument chosen in it.
    pub ticker: Option<String>,
    /// That strategy's fills in it, newest first.
    pub fills: Option<Result<Fills, String>>,
    /// The totals the drilled levels were last read against.
    read_at: i64,
    task: Option<Task<()>>,
}

fn money(value: Decimal) -> String {
    let rounded = value.round_dp(2).normalize();
    if rounded.is_zero() {
        "0".into()
    } else {
        rounded.to_string()
    }
}

fn maybe(value: Option<Decimal>) -> String {
    value.map_or_else(|| "stale".into(), money)
}

fn computed(micros: i64) -> String {
    let seconds = micros / 1_000_000;
    let (h, m, s) = ((seconds / 3600) % 24, (seconds / 60) % 60, seconds % 60);
    format!("{h:02}:{m:02}:{s:02} UTC")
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

impl Portfolio {
    /// The account's strategies, as last read.
    pub fn strategies(&self) -> Option<&Strategies> {
        self.snapshot.strategies.data.as_ref()
    }

    /// What is drilled into.
    #[cfg(test)]
    pub fn drill(&self) -> &Drill {
        &self.drill
    }

    /// The strategies the ticket offers: those this desk has just used, then
    /// every one the account has, most recent first (`strategy-desk-view`).
    pub fn offered_strategies(&self) -> Vec<String> {
        let Some(paper) = &self.paper else {
            return Vec::new();
        };
        let mut offered = paper.used.clone();
        for row in self.strategies().map(|s| s.rows.as_slice()).unwrap_or(&[]) {
            if !offered.contains(&row.name) {
                offered.push(row.name.clone());
            }
        }
        offered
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
            self.drill = Drill {
                read_at: self.drill.read_at,
                ..Drill::default()
            };
        } else {
            self.drill.chosen = Some(strategy.clone());
            self.drill.instruments = None;
            self.drill.ticker = None;
            self.drill.fills = None;
            self.read_instruments(strategy, cx);
        }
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
        cx.notify();
    }

    fn read_instruments(&mut self, strategy: String, cx: &mut Context<Self>) {
        // The headless tests give the view what it would read.
        let Some(paper) = &self.paper else { return };
        if cfg!(test) {
            return;
        }
        let (client, alias) = (paper.client.clone(), paper.alias.clone());
        let runtime = Core::get(cx).runtime.clone();
        self.drill.task = Some(cx.spawn(async move |this, cx| {
            let read = runtime.spawn(async move { client.strategy(&alias, &strategy).await });
            let answer = match read.await {
                Ok(answer) => answer.map_err(|e| e.to_string()),
                Err(_) => Err("The read was lost.".into()),
            };
            let _ = this.update(cx, |this, cx| this.set_instruments(answer, cx));
        }));
    }

    fn read_fills(&mut self, strategy: String, ticker: String, cx: &mut Context<Self>) {
        let Some(paper) = &self.paper else { return };
        if cfg!(test) {
            return;
        }
        let (client, alias) = (paper.client.clone(), paper.alias.clone());
        let ids = paper.ids.clone();
        let runtime = Core::get(cx).runtime.clone();
        self.drill.task = Some(cx.spawn(async move |this, cx| {
            let read = runtime.spawn(async move {
                client
                    .strategy_fills(&alias, &strategy, &ticker, &ids)
                    .await
            });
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
    pub fn set_strategy_fills(&mut self, answer: Result<Fills, String>, cx: &mut Context<Self>) {
        self.drill.fills = Some(answer);
        cx.notify();
    }

    /// The Strategies tab's body.
    pub(super) fn strategies_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let section = &self.snapshot.strategies;
        let Some(strategies) = &section.data else {
            if let Some(error) = &section.error {
                return div()
                    .id("strategies-failed")
                    .p_4()
                    .text_color(Palette::muted())
                    .child(format!("The strategies were not read: {error}"))
                    .into_any_element();
            }
            return v_flex()
                .p_4()
                .gap_3()
                .children((0..3).map(|_| ui::placeholder(px(9999.), px(18.))))
                .into_any_element();
        };
        let mut body = v_flex().id("strategies").gap_1().overflow_y_scroll().child(
            h_flex()
                .gap_2()
                .px_2()
                .pt_1()
                .text_size(px(12.))
                .text_color(Palette::muted())
                .child(
                    div()
                        .id("strategies-paper")
                        .px_2()
                        .rounded(px(5.))
                        .bg(Palette::amber().opacity(0.16))
                        .text_color(Palette::amber())
                        .child("PAPER")
                        .test_support(),
                )
                .child(
                    div()
                        .id("strategies-computed")
                        .child(format!(
                            "Epoch {}, computed {}{}",
                            strategies.epoch,
                            computed(strategies.computed_at),
                            if section.error.is_some() {
                                ", not read since"
                            } else {
                                ""
                            }
                        ))
                        .test_support(),
                ),
        );
        if strategies.rows.is_empty() {
            return body
                .child(
                    div()
                        .id("strategies-empty")
                        .p_4()
                        .text_color(Palette::muted())
                        .child("No order has filled in this epoch yet."),
                )
                .into_any_element();
        }
        body = body.child(header(&[
            "Strategy",
            "Total",
            "Realised",
            "Unrealised",
            "Fees",
            "Funding",
            "Net exposure",
        ]));
        for row in &strategies.rows {
            let name = row.name.clone();
            let chosen = self.drill.chosen.as_deref() == Some(name.as_str());
            body = body.child(
                cells(
                    format!("strategy-{name}").into(),
                    vec![
                        format!("{} {}", if chosen { "▾" } else { "▸" }, row.name),
                        maybe(row.total),
                        money(row.realised),
                        maybe(row.unrealised),
                        money(row.fees),
                        money(row.funding),
                        money(row.net_exposure),
                    ],
                    row.stale,
                )
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.choose_strategy(name.clone(), cx)))
                .test_support(),
            );
            if chosen {
                body = body.child(self.instruments_body(cx));
            }
        }
        body.into_any_element()
    }

    fn instruments_body(&self, cx: &mut Context<Self>) -> AnyElement {
        let mut rows = v_flex().pl_4().gap_1();
        match &self.drill.instruments {
            None => {
                return rows
                    .child(ui::placeholder(px(9999.), px(18.)))
                    .into_any_element();
            }
            Some(Err(why)) => {
                return rows
                    .child(
                        div()
                            .id("instruments-failed")
                            .text_color(Palette::muted())
                            .child(why.clone()),
                    )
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
                    rows = rows.child(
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
                                row.entry.map_or("–".into(), |e| e.normalize().to_string()),
                                row.mark
                                    .map_or("stale".into(), |m| m.normalize().to_string()),
                                maybe(row.unrealised),
                                money(row.spot),
                                money(row.perp),
                                money(row.options),
                            ],
                            row.stale,
                        )
                        .cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_instrument(ticker.clone(), cx)
                        }))
                        .test_support(),
                    );
                    if chosen {
                        rows = rows.child(self.fills_body());
                    }
                }
            }
        }
        rows.into_any_element()
    }

    fn fills_body(&self) -> AnyElement {
        let rows = v_flex().pl_4().gap_1();
        match &self.drill.fills {
            None => rows
                .child(ui::placeholder(px(9999.), px(18.)))
                .into_any_element(),
            Some(Err(why)) => rows
                .child(
                    div()
                        .id("fills-failed")
                        .text_color(Palette::muted())
                        .child(why.clone()),
                )
                .into_any_element(),
            Some(Ok(fills)) => rows
                .child(header(&["Order", "Side", "Size", "Price", "Fee"]))
                .children(fills.rows.iter().enumerate().map(|(i, f)| {
                    cells(
                        format!("strategy-fill-{i}").into(),
                        vec![
                            f.oid.to_string(),
                            format!("{:?}", f.side),
                            f.size.normalize().to_string(),
                            f.price.normalize().to_string(),
                            money(f.fee),
                        ],
                        false,
                    )
                    .test_support()
                }))
                .into_any_element(),
        }
    }
}
