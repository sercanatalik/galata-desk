//! **Close, close with a limit, Close all** (`order-actions`).
//!
//! A close is one reduce-only order on the other side of the position,
//! placed through the environment's galata-markets on the position's own
//! account: at market it is sent at its worst price to fill at once or not
//! at all, with a limit it rests. Close all is one such order per position
//! of one account, reported together. Choosing a control sends nothing: a
//! confirmation names what will be sent, the account and the environment.

use std::future::Future;
use std::hash::{Hash, Hasher};
use std::pin::Pin;
use std::rc::Rc;

use galata_desk_core::markets::exec::NewOrder;
use galata_desk_core::markets::hand::{Answered, HandOrder, Placed};
use galata_desk_core::model::{AccountRef, PositionRow};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::trade::assets::Asset;
use galata_desk_core::trade::{ClientId, rules};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, SharedString, Subscription, TestSupportExt, Window, div, px,
};

use super::Book;
use super::actions::Confirming;
#[cfg(not(test))]
use crate::Core;
use crate::grid::{Cell, Glyph, RowButton};
use crate::theme::Palette;
use crate::ui;

/// What places a closing order through galata-markets and reads what
/// became of it.
pub type Closer = Rc<dyn Fn(HandOrder) -> Pin<Box<dyn Future<Output = Answered>>>>;

/// What a close needs to know of its market: the size step, and the price
/// a market close is measured from.
#[derive(Debug, Clone, PartialEq)]
pub enum Facts {
    Loading,
    Got { asset: Asset, mid: Option<Decimal> },
    Failed(String),
}

// One form is open at a time: its size is of no account.
#[allow(clippy::large_enum_variant)]
pub(super) enum Closing {
    One {
        position: PositionRow,
        /// At market; otherwise with a limit order.
        market: bool,
        size: Entity<InputState>,
        price: Entity<InputState>,
        facts: Facts,
        _typing: Vec<Subscription>,
    },
    /// The positions it was opened with, of one account: exactly these are
    /// closed.
    All {
        account: AccountRef,
        positions: Vec<PositionRow>,
        facts: Vec<Facts>,
    },
}

/// Read what an action on a position needs of `ticker` on `venue`: its size
/// step, and its mid where galata-markets states one.
#[cfg(not(test))]
pub(super) async fn market_facts(
    runtime: &std::sync::Arc<tokio::runtime::Runtime>,
    client: galata_desk_core::markets::Client,
    venue: String,
    ticker: String,
) -> Facts {
    let read = runtime
        .spawn(async move {
            use galata_desk_core::markets::hand;
            let listed = client
                .instruments(&venue)
                .await
                .map_err(|e| e.to_string().trim_end_matches('.').to_string())?;
            let asset = hand::asset(&listed, &ticker)
                .ok_or_else(|| "galata-markets states no size step for this market".to_string())?;
            // An action that needs no price is not stopped by one that
            // cannot be read.
            let mid = hand::mid(&client, &venue, &ticker).await.ok().flatten();
            Ok::<_, String>(Facts::Got { asset, mid })
        })
        .await;
    match read {
        Ok(Ok(facts)) => facts,
        Ok(Err(why)) => Facts::Failed(why),
        Err(_) => Facts::Failed("the read was interrupted".into()),
    }
}

/// A position's key in the table's controls.
pub(super) fn key(p: &PositionRow) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    (
        p.account.as_ref().map(|a| (&a.venue, &a.alias)),
        &p.market,
        &p.dex,
    )
        .hash(&mut hasher);
    hasher.finish()
}

pub(super) fn label(p: &PositionRow) -> String {
    if p.dex.is_empty() {
        p.market.clone()
    } else {
        format!("{} ({})", p.market, p.dex)
    }
}

fn closing_side(p: &PositionRow) -> &'static str {
    if p.is_long() { "Sell" } else { "Buy" }
}

/// A close that passed the checks: its size, the price it is sent at (the
/// worst price at market, the limit otherwise).
#[derive(Debug, Clone, Copy, PartialEq)]
struct CloseTo {
    size: Decimal,
    price: Decimal,
    market: bool,
}

/// The worst price a market close of `p` may fill at.
fn worst(p: &PositionRow, facts: &Facts) -> Result<Decimal, (String, bool)> {
    match facts {
        Facts::Loading => Err(("Reading the market\u{2026}".into(), false)),
        Facts::Failed(why) => Err((format!("The market could not be read: {why}."), true)),
        Facts::Got { mid: None, .. } => Err((
            "galata-markets states no price for this market.".into(),
            true,
        )),
        Facts::Got {
            asset,
            mid: Some(mid),
        } => Ok(rules::slippage(
            *mid,
            !p.is_long(),
            asset,
            rules::MARKET_SLIPPAGE_PCT,
        )),
    }
}

/// Check the close form. The error says what to fix, and whether it is a
/// problem (rather than something still on its way).
fn check(
    p: &PositionRow,
    market: bool,
    size: &str,
    price: &str,
    facts: &Facts,
) -> Result<CloseTo, (String, bool)> {
    let price = if market {
        worst(p, facts)?
    } else {
        match facts {
            Facts::Got { asset, .. } => {
                rules::limit_close_price(price, asset).map_err(|r| (r.to_string(), true))?
            }
            // Only the size step is needed, and it is the same read.
            other => return Err(worst(p, other).err().unwrap_or_default()),
        }
    };
    let Facts::Got { asset, .. } = facts else {
        unreachable!("the price was had from the market's facts");
    };
    let size = rules::close_size(size, p.size, asset, price).map_err(|r| (r.to_string(), true))?;
    Ok(CloseTo {
        size,
        price,
        market,
    })
}

/// The one request a close is: reduce-only, on the other side.
fn order(p: &PositionRow, to: &CloseTo) -> Option<HandOrder> {
    let account = p.account.as_ref()?;
    Some(HandOrder {
        venue: account.venue.clone(),
        alias: account.alias.clone(),
        order: NewOrder {
            client_order_id: ClientId::fresh().hex(),
            ticker: p.market.clone(),
            dex: Some(p.dex.clone()).filter(|dex| !dex.is_empty()),
            side: Some(if p.is_long() { "sell" } else { "buy" }.to_string()),
            size: Some(rules::wire(to.size)),
            price: Some(rules::wire(to.price)),
            // At market: fill at once at the worst price or better, or not
            // at all. With a limit: rest.
            time_in_force: Some(if to.market { "ioc" } else { "gtc" }.to_string()),
            reduce_only: true,
            ..Default::default()
        },
    })
}

/// `Sell 2.5 NVDA at no worse than 146.3`.
fn sending(p: &PositionRow, to: &CloseTo) -> String {
    format!(
        "{} {} {} at {}{}",
        closing_side(p),
        rules::wire(to.size),
        label(p),
        if to.market { "no worse than " } else { "" },
        rules::wire(to.price)
    )
}

/// What a close came to, and whether that is a problem.
fn said(p: &PositionRow, to: &CloseTo, answered: Answered) -> (String, bool) {
    let average = |a: Option<Decimal>| {
        a.map(|a| format!(" at an average of {}", rules::wire(a)))
            .unwrap_or_default()
    };
    let name = label(p);
    match answered.placed {
        Placed::Filled { size, average: a } => (
            format!(
                "Closed {} {name}{}.",
                rules::wire(size.unwrap_or(to.size)),
                average(a)
            ),
            false,
        ),
        Placed::Partly {
            size,
            average: a,
            rests,
        } => (
            format!(
                "Closed {} of {} {name}{}. {}",
                rules::wire(size),
                rules::wire(to.size),
                average(a),
                if rests {
                    "The rest rests at its price, listed in Open orders."
                } else {
                    "The rest did not fill; nothing is left resting."
                }
            ),
            false,
        ),
        Placed::Resting => (
            format!(
                "Close order placed: {}. It is resting and listed in Open orders.",
                sending(p, to)
            ),
            false,
        ),
        Placed::Sent => (
            format!(
                "Close sent: {}. galata-markets stored it and the execution service has not answered yet; positions and orders are being reloaded.",
                sending(p, to)
            ),
            false,
        ),
        Placed::Cancelled { .. } if to.market => (
            format!(
                "{name}: nothing filled within the worst price of {}; the position is unchanged.",
                rules::wire(to.price)
            ),
            true,
        ),
        Placed::Cancelled { by, reason } => (
            format!(
                "{name}: the closing order was cancelled with nothing filled{}{}.",
                by.map(|by| format!(" by {by}")).unwrap_or_default(),
                reason.map(|r| format!(": {r}")).unwrap_or_default()
            ),
            true,
        ),
        Placed::Refused { by, reason } => (
            format!("{name}: {} refused the close: {reason}", by.words()),
            true,
        ),
        Placed::Unknown(why) => (
            format!(
                "{name}: the close's outcome is unknown ({why}). It may or may not have been placed; positions and orders are being reloaded. Check them before closing again."
            ),
            true,
        ),
    }
}

impl Book {
    pub(super) fn positions(&self) -> &[PositionRow] {
        self.snapshot
            .holdings
            .data
            .as_ref()
            .map_or(&[], |h| h.positions.as_slice())
    }

    /// The listed positions that can be closed: held on an account that
    /// takes this login's orders by hand, in an environment that answers.
    pub(super) fn closable(&self) -> Vec<PositionRow> {
        self.positions()
            .iter()
            .filter(|p| !p.size.is_zero() && self.hand_reason(p.account.as_ref()).is_none())
            .cloned()
            .collect()
    }

    /// The Limit and Market buttons of a position's row.
    pub(super) fn close_buttons(&self, p: &PositionRow) -> Cell {
        if p.account.is_none() || p.size.is_zero() {
            return Cell::default();
        }
        let busy = self.acts.pending_close.contains(&key(p));
        // Why it cannot be closed from here, said where the control is.
        let why = self.hand_reason(p.account.as_ref());
        let off = self.acting() || why.is_some();
        let name = |action: &str, busy: bool| -> SharedString {
            match &why {
                _ if busy => "In progress\u{2026}".to_string(),
                Some(why) => format!("{action}: {why}"),
                None => action.to_string(),
            }
            .into()
        };
        Cell::buttons(vec![
            RowButton {
                id: "close-limit",
                key: key(p),
                glyph: Glyph::Word("Limit"),
                name: name("Close at limit", false),
                disabled: off,
                busy: false,
            },
            RowButton {
                id: "close-market",
                key: key(p),
                glyph: Glyph::Word("Market"),
                name: name("Close at market", busy),
                disabled: off,
                busy,
            },
        ])
    }

    fn open_closing(&mut self, closing: Closing, cx: &mut Context<Self>) {
        self.acts.tpsl = None;
        self.acts.dialog = None;
        self.acts.many = None;
        self.acts.report = None;
        let positions = match &closing {
            Closing::One { position, .. } => vec![position.clone()],
            Closing::All { positions, .. } => positions.clone(),
        };
        self.acts.closing = Some(closing);
        self.read_close_facts(positions, cx);
        cx.notify();
    }

    /// A position row's control was chosen: nothing is sent, the close
    /// form opens.
    pub fn press_position(
        &mut self,
        id: &'static str,
        key: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if id == "edit-tpsl" {
            self.open_tpsl_form(key, window, cx);
            return;
        }
        if self.acting() || !matches!(id, "close-limit" | "close-market") {
            return;
        }
        let Some(position) = self.closable().into_iter().find(|p| self::key(p) == key) else {
            return;
        };
        let mut typing = Vec::new();
        let mut input = |value: String, window: &mut Window, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx));
            input.update(cx, |input, cx| input.set_value(value, window, cx));
            typing.push(cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    cx.notify();
                }
            }));
            input
        };
        // The form starts from the whole position, at its mark.
        let size = input(rules::wire(position.size.abs()), window, cx);
        let price = input(
            position.mark.map(rules::wire).unwrap_or_default(),
            window,
            cx,
        );
        self.open_closing(
            Closing::One {
                position,
                market: id == "close-market",
                size,
                price,
                facts: Facts::Loading,
                _typing: typing,
            },
            cx,
        );
    }

    /// The accounts with a position that can be closed, as listed.
    pub fn close_accounts(&self) -> Vec<AccountRef> {
        let mut accounts = Vec::new();
        for p in self.closable() {
            if let Some(account) = p.account
                && !accounts.contains(&account)
            {
                accounts.push(account);
            }
        }
        accounts
    }

    /// Whether Close all can be used.
    pub fn can_close_all(&self) -> bool {
        !self.acting() && !self.closable().is_empty()
    }

    fn close_all_of(&mut self, account: AccountRef, cx: &mut Context<Self>) {
        let positions: Vec<_> = self
            .closable()
            .into_iter()
            .filter(|p| p.account.as_ref() == Some(&account))
            .collect();
        let facts = vec![Facts::Loading; positions.len()];
        self.open_closing(
            Closing::All {
                account,
                positions,
                facts,
            },
            cx,
        );
    }

    /// Close all was chosen: nothing is sent, a confirmation opens on the
    /// first account holding a position.
    pub fn open_close_all(&mut self, cx: &mut Context<Self>) {
        if !self.can_close_all() {
            return;
        }
        if let Some(account) = self.close_accounts().into_iter().next() {
            self.close_all_of(account, cx);
        }
    }

    /// Close another account's positions instead.
    pub fn choose_close_account(&mut self, account: AccountRef, cx: &mut Context<Self>) {
        if matches!(self.acts.closing, Some(Closing::All { .. })) {
            self.close_all_of(account, cx);
        }
    }

    /// Read each position's market for the open form. The headless tests
    /// hand the facts in.
    fn read_close_facts(&mut self, positions: Vec<PositionRow>, cx: &mut Context<Self>) {
        #[cfg(not(test))]
        if let Some(client) = self.client.clone() {
            let runtime = Core::get(cx).runtime.clone();
            self.acts.close_read = Some(cx.spawn(async move |this, cx| {
                for (i, p) in positions.iter().enumerate() {
                    let Some(account) = p.account.clone() else {
                        continue;
                    };
                    let facts =
                        market_facts(&runtime, client.clone(), account.venue, p.market.clone())
                            .await;
                    let still = this.update(cx, |this: &mut Self, cx| {
                        let wanted = key(p);
                        match &mut this.acts.closing {
                            Some(Closing::One {
                                position,
                                facts: slot,
                                ..
                            }) if key(position) == wanted => *slot = facts,
                            Some(Closing::All {
                                positions,
                                facts: slots,
                                ..
                            }) if positions.get(i).map(key) == Some(wanted) => slots[i] = facts,
                            _ => return false,
                        }
                        cx.notify();
                        true
                    });
                    if !matches!(still, Ok(true)) {
                        break;
                    }
                }
            }));
        }
        #[cfg(test)]
        let _ = (positions, cx);
    }

    /// Ask for the markets again after a failure.
    pub fn retry_close_facts(&mut self, cx: &mut Context<Self>) {
        let positions = match &mut self.acts.closing {
            Some(Closing::One {
                position, facts, ..
            }) => {
                *facts = Facts::Loading;
                vec![position.clone()]
            }
            Some(Closing::All {
                positions, facts, ..
            }) => {
                facts.iter_mut().for_each(|f| *f = Facts::Loading);
                positions.clone()
            }
            None => return,
        };
        self.read_close_facts(positions, cx);
        cx.notify();
    }

    /// Put a share of the position in the close form's size.
    pub fn pick_close_share(&mut self, pct: u32, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Closing::One {
            position,
            size,
            facts: Facts::Got { asset, .. },
            ..
        }) = &self.acts.closing
        {
            let share = rules::wire(rules::share_of(position.size, pct, asset));
            size.update(cx, |input, cx| input.set_value(share, window, cx));
            cx.notify();
        }
    }

    /// What the open close form or Close all confirmation says.
    pub fn closing(&self, cx: &gpui_kit::App) -> Option<Confirming> {
        let mut said = self.closing_form(cx)?;
        // The guard is checked again as the form stands open: an account
        // halted or an environment gone quiet meanwhile stops it.
        let account = match self.acts.closing.as_ref()? {
            Closing::One { position, .. } => position.account.as_ref(),
            Closing::All { account, .. } => Some(account),
        };
        if let Some(why) = self.hand_reason(account) {
            said.can_send = false;
            said.problem = Some(why);
        }
        Some(said)
    }

    fn closing_form(&self, cx: &gpui_kit::App) -> Option<Confirming> {
        let environment = format!("Environment: {}", self.environment_words());
        Some(match self.acts.closing.as_ref()? {
            Closing::One {
                position,
                market,
                size,
                price,
                facts,
                ..
            } => {
                let checked = check(
                    position,
                    *market,
                    &size.read(cx).value(),
                    &price.read(cx).value(),
                    facts,
                );
                let mut lines = vec![format!(
                    "Position: {} {} {}",
                    if position.is_long() { "Long" } else { "Short" },
                    rules::wire(position.size.abs()),
                    label(position)
                )];
                if let Ok(to) = &checked {
                    lines.push(format!(
                        "{}, reduce-only{}",
                        sending(position, to),
                        if to.market {
                            ": it fills at once or not at all"
                        } else {
                            ": it rests until it fills or is cancelled"
                        }
                    ));
                }
                lines.push(format!(
                    "Account: {}",
                    position.account.as_ref().map(AccountRef::label)?
                ));
                lines.push(environment);
                Confirming {
                    title: if *market {
                        "Close at market".into()
                    } else {
                        "Close with a limit order".into()
                    },
                    lines,
                    can_send: checked.is_ok(),
                    problem: checked.err().map(|(why, _)| why),
                }
            }
            Closing::All {
                account,
                positions,
                facts,
            } => {
                let mut lines = vec![match positions.len() {
                    1 => format!("1 position on {}, at market", account.label()),
                    n => format!("{n} positions on {}, at market", account.label()),
                }];
                let mut problem = None;
                for (p, facts) in positions.iter().zip(facts) {
                    match worst(p, facts) {
                        Ok(worst) => lines.push(sending(
                            p,
                            &CloseTo {
                                size: p.size.abs(),
                                price: worst,
                                market: true,
                            },
                        )),
                        Err((why, _)) => {
                            lines.push(format!(
                                "{} {} {}: {why}",
                                closing_side(p),
                                rules::wire(p.size.abs()),
                                label(p)
                            ));
                            problem.get_or_insert(why);
                        }
                    }
                }
                lines.push("Each is one reduce-only order: it fills at once or not at all.".into());
                lines.push(format!("Account: {}", account.label()));
                lines.push(environment);
                Confirming {
                    title: "Close all positions?".into(),
                    lines,
                    can_send: problem.is_none() && !positions.is_empty(),
                    problem,
                }
            }
        })
    }

    /// Why the position shown for `market` cannot be acted on, as a heading
    /// and a sentence: what the Markets position panel says. `None` while
    /// it can be, and where no position is held in it.
    pub fn position_blocked(
        &self,
        market: &galata_desk_core::market::MarketId,
    ) -> Option<(String, String)> {
        let held = self
            .positions()
            .iter()
            .find(|p| p.dex == market.dex() && p.market == market.ticker() && !p.size.is_zero());
        let why = match held {
            Some(p) => self.hand_reason(p.account.as_ref())?,
            None => self.unanswered()?.to_string(),
        };
        Some((
            why.trim_end_matches('.').to_string(),
            format!("Position actions cannot be used: {why}"),
        ))
    }

    /// Open the market-close form for the position shown for `market`, on
    /// the Positions tab: what the Markets position panel's Close does.
    pub fn open_close_in(
        &mut self,
        market: &galata_desk_core::market::MarketId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let held = self
            .closable()
            .into_iter()
            .find(|p| p.dex == market.dex() && p.market == market.ticker());
        if let Some(p) = held {
            self.tab = super::Tab::Positions;
            self.press_position("close-market", key(&p), window, cx);
        }
    }

    /// Whether an action here is with galata-markets and not yet answered.
    pub fn action_in_progress(&self) -> bool {
        self.acting()
    }

    /// Back out: nothing was sent, and the positions stay as they were.
    pub fn keep_position(&mut self, cx: &mut Context<Self>) {
        self.acts.closing = None;
        self.acts.close_read = None;
        cx.notify();
    }

    pub(super) fn the_closer(&self, cx: &gpui_kit::App) -> Option<Closer> {
        if let Some(closer) = &self.acts.closer {
            return Some(closer.clone());
        }
        #[cfg(not(test))]
        if let Some(client) = self.client.clone() {
            use galata_desk_core::markets::hand;
            let runtime = Core::get(cx).runtime.clone();
            return Some(Rc::new(move |order: HandOrder| {
                let client = client.clone();
                let placing =
                    runtime.spawn(async move { hand::place(&client, &order, &hand::WAITS).await });
                Box::pin(async move {
                    placing.await.unwrap_or(Answered {
                        placed: Placed::Unknown("the request was interrupted".into()),
                        repeat: false,
                    })
                }) as Pin<Box<dyn Future<Output = Answered>>>
            }));
        }
        let _ = cx;
        None
    }

    /// The form was confirmed: one reduce-only order per position.
    pub fn confirm_close(&mut self, cx: &mut Context<Self>) {
        if !self.closing(cx).is_some_and(|said| said.can_send) {
            // The button is off while the form is not valid.
            return;
        }
        let Some(closer) = self.the_closer(cx) else {
            return;
        };
        let closes: Vec<(PositionRow, CloseTo)> = match self.acts.closing.take() {
            Some(Closing::One {
                position,
                market,
                size,
                price,
                facts,
                ..
            }) => check(
                &position,
                market,
                &size.read(cx).value(),
                &price.read(cx).value(),
                &facts,
            )
            .map(|to| (position, to))
            .into_iter()
            .collect(),
            Some(Closing::All {
                positions, facts, ..
            }) => positions
                .into_iter()
                .zip(facts)
                .filter_map(|(p, facts)| {
                    let to = CloseTo {
                        size: p.size.abs(),
                        price: worst(&p, &facts).ok()?,
                        market: true,
                    };
                    Some((p, to))
                })
                .collect(),
            None => return,
        };
        self.acts.close_read = None;
        let several = closes.len() > 1;
        let answers: Vec<_> = closes
            .iter()
            .filter_map(|(p, to)| Some(closer(order(p, to)?)))
            .collect();
        if answers.len() != closes.len() || answers.is_empty() {
            return;
        }
        self.acts.pending_close = closes.iter().map(|(p, _)| key(p)).collect();
        self.rebuild_positions(cx);
        cx.notify();
        self.acts.task = Some(cx.spawn(async move |this, cx| {
            let mut answered = Vec::new();
            for answer in answers {
                answered.push(answer.await);
            }
            let _ = this.update(cx, |this: &mut Self, cx| {
                let each: Vec<(String, bool)> = closes
                    .iter()
                    .zip(answered)
                    .map(|((p, to), answered)| said(p, to, answered))
                    .collect();
                this.acts.report = Some(if several {
                    // Reported together: how many went through, and each
                    // one that did not, by name.
                    let done = each.iter().filter(|(_, problem)| !problem).count();
                    let mut text = match done {
                        1 => format!("1 of {} closes went through.", each.len()),
                        n => format!("{n} of {} closes went through.", each.len()),
                    };
                    for (line, _) in &each {
                        text.push(' ');
                        text.push_str(line);
                    }
                    (text, done < each.len())
                } else {
                    each.into_iter().next().unwrap_or_default()
                });
                this.acts.pending_close.clear();
                this.acts.reloads += 1;
                this.reload_after_action(cx);
                this.rebuild_positions(cx);
                cx.notify();
            });
        }));
    }

    /// Close all, beside the tabs.
    pub(super) fn close_all_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("positions-close-all")
            .small()
            .outline()
            .label("Close all\u{2026}")
            .disabled(!self.can_close_all())
            .on_click(cx.listener(|this, _, _, cx| this.open_close_all(cx)))
            .into_any_element()
    }

    /// The open close form or Close all confirmation, over the section.
    pub(super) fn close_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let said = self.closing(cx)?;
        let closing = self.acts.closing.as_ref()?;
        let failed = match closing {
            Closing::One { facts, .. } => matches!(facts, Facts::Failed(_)),
            Closing::All { facts, .. } => facts.iter().any(|f| matches!(f, Facts::Failed(_))),
        };
        let form = match closing {
            Closing::One {
                market,
                size,
                price,
                ..
            } => {
                let field = |label: &'static str, input: &Entity<InputState>| {
                    v_flex()
                        .flex_1()
                        .gap(px(4.))
                        .child(ui::label(label))
                        .child(Input::new(input))
                };
                Some(
                    v_flex()
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_3()
                                .child(field("Size", size))
                                .children((!*market).then(|| field("Limit price", price))),
                        )
                        .child(
                            h_flex()
                                .gap_1()
                                .children([25u32, 50, 75, 100].into_iter().map(|pct| {
                                    Button::new(("close-share", pct as usize))
                                        .small()
                                        .ghost()
                                        .label(format!("{pct}%"))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.pick_close_share(pct, window, cx)
                                        }))
                                })),
                        )
                        .into_any_element(),
                )
            }
            Closing::All { account, .. } => {
                let accounts = self.close_accounts();
                (accounts.len() > 1).then(|| {
                    h_flex()
                        .gap_1()
                        .flex_wrap()
                        .children(accounts.into_iter().enumerate().map(|(ix, to)| {
                            let button =
                                Button::new(("close-account", ix)).small().label(to.label());
                            let button = if &to == account {
                                button.primary()
                            } else {
                                button.ghost()
                            };
                            button.on_click(cx.listener(move |this, _, _, cx| {
                                this.choose_close_account(to.clone(), cx)
                            }))
                        }))
                        .into_any_element()
                })
            }
        };
        let one = matches!(closing, Closing::One { .. });
        Some(
            div()
                .id("order-dialog-scrim")
                .occlude()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .bg(gpui_kit::hsla(0., 0., 0.03, 0.62))
                .child(
                    ui::panel()
                        .id("close-dialog")
                        .aria_label(said.lines.join(". "))
                        .w(px(500.))
                        .max_w_full()
                        .px_5()
                        .py_4()
                        .gap_3()
                        .shadow_lg()
                        .child(
                            div()
                                .text_size(px(17.))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(said.title.clone()),
                        )
                        .children(form)
                        .child(
                            div()
                                .id("close-dialog-lines")
                                .max_h(px(260.))
                                .overflow_y_scroll()
                                .children(said.lines.iter().map(|line| {
                                    div().py(px(2.)).text_size(px(12.5)).child(line.clone())
                                })),
                        )
                        .children(said.problem.clone().map(|problem| {
                            div()
                                .id("close-dialog-problem")
                                .text_size(px(12.5))
                                .text_color(Palette::amber_text())
                                .child(problem)
                                .test_support()
                        }))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(Palette::muted())
                                .child("Nothing is sent until you confirm."),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .justify_end()
                                .children(failed.then(|| {
                                    Button::new("dialog-retry")
                                        .ghost()
                                        .label("Read again")
                                        .on_click(
                                            cx.listener(|this, _, _, cx| {
                                                this.retry_close_facts(cx)
                                            }),
                                        )
                                }))
                                .child(
                                    Button::new("dialog-keep")
                                        .outline()
                                        .label(if one {
                                            "Keep position"
                                        } else {
                                            "Keep positions"
                                        })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.keep_position(cx)),
                                        ),
                                )
                                .child(
                                    Button::new("dialog-confirm")
                                        .primary()
                                        .label(if one { "Close" } else { "Close all" })
                                        .disabled(!said.can_send)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.confirm_close(cx)),
                                        ),
                                ),
                        )
                        .test_support(),
                )
                .into_any_element(),
        )
    }
}

#[cfg(test)]
impl Book {
    /// Place through `closer` in place of galata-markets.
    pub fn set_closer(&mut self, closer: Closer) {
        self.acts.closer = Some(closer);
    }

    /// What a read of the open form's markets returned: the same for each.
    pub fn set_close_facts(&mut self, read: Facts, cx: &mut Context<Self>) {
        match &mut self.acts.closing {
            Some(Closing::One { facts, .. }) => *facts = read,
            Some(Closing::All { facts, .. }) => facts.iter_mut().for_each(|f| *f = read.clone()),
            None => {}
        }
        cx.notify();
    }

    /// Type into the open close form.
    pub fn type_close(
        &mut self,
        size: &str,
        price: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Closing::One {
            size: s, price: p, ..
        }) = &self.acts.closing
        {
            let (s, p) = (s.clone(), p.clone());
            s.update(cx, |input, cx| {
                input.set_value(size.to_string(), window, cx)
            });
            p.update(cx, |input, cx| {
                input.set_value(price.to_string(), window, cx)
            });
        }
        cx.notify();
    }

    /// The size in the open close form.
    pub fn close_size(&self, cx: &gpui_kit::App) -> Option<String> {
        match self.acts.closing.as_ref()? {
            Closing::One { size, .. } => Some(size.read(cx).value().to_string()),
            Closing::All { .. } => None,
        }
    }

    /// What each control of the position in `market` is called: where it
    /// cannot be used, its name says why.
    pub fn position_control_names(&self, market: &str) -> Vec<String> {
        self.positions()
            .iter()
            .filter(|p| p.market == market)
            .flat_map(|p| {
                self.close_buttons(p)
                    .row_buttons()
                    .iter()
                    .map(|b| b.name.to_string())
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// Each listed position's market and its controls, each with whether it
    /// can be used.
    #[allow(clippy::type_complexity)]
    pub fn position_controls(&self) -> Vec<(String, u64, Vec<(&'static str, bool)>)> {
        self.positions()
            .iter()
            .map(|p| {
                let buttons = self
                    .close_buttons(p)
                    .row_buttons()
                    .iter()
                    .map(|b| (b.id, !b.disabled))
                    .collect();
                (p.market.clone(), key(p), buttons)
            })
            .collect()
    }
}
