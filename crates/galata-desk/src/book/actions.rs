//! **Cancel and amend, on the desk's own orders** (`order-actions`).
//!
//! An open order is the desk's own where the environment's execution route
//! lists it; an algo's where its client id bears an algo's mark; otherwise
//! it was placed outside galata. Only the desk's own carries a control.
//! Choosing one sends nothing: a confirmation names the order, its account
//! and the environment first. What is confirmed is one request to the
//! environment's galata-markets, and its outcome is read by the order's id.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use galata_desk_core::format as f;
use galata_desk_core::markets::ExecAccount;
use galata_desk_core::markets::exec::OpenOrder;
use galata_desk_core::markets::hand::{self, Act, Acted, Change, Whose};
use galata_desk_core::model::Side;
use galata_desk_core::model::{AccountRef, OrderRow};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Entity, Subscription, Task, TestSupportExt, Window, div, px};

use super::{Book, account_cell};
#[cfg(not(test))]
use crate::Core;
use crate::grid::{Cell, Glyph, RowButton, Tone};
use crate::portfolio::order_row;
use crate::theme::Palette;
use crate::ui;

/// What sends a cancel or an amendment and reads what became of it.
pub type Actor = Rc<dyn Fn(Change) -> Pin<Box<dyn Future<Output = Acted>>>>;

pub(super) enum Dialog {
    Cancel {
        oid: u64,
    },
    Amend {
        oid: u64,
        price: Entity<InputState>,
        size: Entity<InputState>,
        _typing: Vec<Subscription>,
    },
}

impl Dialog {
    fn oid(&self) -> u64 {
        match self {
            Dialog::Cancel { oid } | Dialog::Amend { oid, .. } => *oid,
        }
    }
}

/// What the Orders tab knows and is doing about the desk's own orders.
#[derive(Default)]
pub(super) struct Acts {
    /// The desk's own open orders, by account, as the execution route
    /// lists them.
    pub(super) own: HashMap<(String, String), Vec<OpenOrder>>,
    /// Each algo's number and name: an algo's order names it.
    pub(super) algos: Vec<(u16, String)>,
    /// The open environment's name, and whether it trades real accounts.
    pub(super) environment: Option<(String, Option<bool>)>,
    pub(super) dialog: Option<Dialog>,
    /// The order an action was sent for and not yet answered.
    pub(super) pending: Option<u64>,
    /// What the last action came to, and whether that is a problem.
    pub(super) report: Option<(String, bool)>,
    /// What stands in for galata-markets in a test.
    pub(super) actor: Option<Actor>,
    pub(super) task: Option<Task<()>>,
    /// How many times the lists were asked for again after an action.
    pub(super) reloads: usize,
    pub(super) _read: Option<Task<()>>,
    /// The environment's execution accounts: which take this login's
    /// orders by hand. `None` until read.
    pub(super) accounts: Option<Vec<ExecAccount>>,
    /// The open environment has stopped answering: nothing can be sent.
    pub(super) not_answering: bool,
    /// The open close form or Close all confirmation.
    pub(super) closing: Option<super::close::Closing>,
    /// The positions a close was sent for and not yet answered.
    pub(super) pending_close: Vec<u64>,
    /// What stands in for galata-markets when a test closes.
    pub(super) closer: Option<super::close::Closer>,
    pub(super) close_read: Option<Task<()>>,
    /// The confirmation of a cancel of several orders.
    pub(super) many: Option<super::cancel_many::Many>,
    /// The orders a cancel of several was sent for and not yet answered.
    pub(super) pending_many: Vec<u64>,
    /// The open take-profit and stop-loss form.
    pub(super) tpsl: Option<super::tpsl::Setting>,
    /// The position a change of its levels was sent for and not yet
    /// answered.
    pub(super) pending_tpsl: Option<u64>,
}

/// What a confirmation says, and whether it can be sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Confirming {
    pub title: String,
    pub lines: Vec<String>,
    /// What is wrong with an amendment as typed.
    pub problem: Option<String>,
    pub can_send: bool,
}

/// `Buy 12 NVDA at 154.20`.
pub(super) fn describe(o: &OrderRow) -> String {
    let side = match o.side {
        Side::Buy => "Buy",
        Side::Sell => "Sell",
    };
    let market = if o.dex.is_empty() {
        o.market.clone()
    } else {
        format!("{} ({})", o.market, o.dex)
    };
    let mut text = format!(
        "{side} {} {market} at {}",
        f::amount(o.remaining),
        f::price(o.price)
    );
    if let Some(trigger) = &o.trigger {
        text.push_str(&format!(" ({}, {})", o.kind, trigger));
    }
    text
}

pub(super) fn waits(o: &OrderRow) -> bool {
    o.trigger.is_some() || o.trigger_px.is_some()
}

impl Book {
    /// The open environment, for a confirmation to name.
    pub fn set_environment(&mut self, name: String, real: Option<bool>) {
        self.acts.environment = Some((name, real));
    }

    /// An action was sent and is not yet answered: no other can start.
    pub(super) fn acting(&self) -> bool {
        self.acts.pending.is_some()
            || !self.acts.pending_many.is_empty()
            || !self.acts.pending_close.is_empty()
            || self.acts.pending_tpsl.is_some()
    }

    /// Whether the open environment is answering: while it is not, no
    /// action can be sent.
    pub fn set_answering(&mut self, answering: bool, cx: &mut Context<Self>) {
        if self.acts.not_answering == answering {
            self.acts.not_answering = !answering;
            self.rebuild_orders(cx);
            self.rebuild_positions(cx);
            cx.notify();
        }
    }

    /// Why no action can be sent at all.
    pub(super) fn unanswered(&self) -> Option<&'static str> {
        self.acts
            .not_answering
            .then_some("The environment is not answering.")
    }

    /// Why an order by hand cannot be sent to `account`: the guard on
    /// every action that places one.
    pub(super) fn hand_reason(&self, account: Option<&AccountRef>) -> Option<String> {
        if let Some(why) = self.unanswered() {
            return Some(why.into());
        }
        let Some(account) = account else {
            return Some("It names no account.".into());
        };
        let Some(all) = &self.acts.accounts else {
            return Some("Reading the environment\u{2019}s accounts\u{2026}".into());
        };
        match all
            .iter()
            .find(|a| a.venue == account.venue && a.alias == account.alias)
        {
            None => Some("The environment lists no such execution account.".into()),
            Some(listed) => listed.takes_hand_orders().err().map(str::to_string),
        }
    }

    /// What says, above the tables, that nothing can be sent.
    pub(super) fn guard_notice(&self) -> Option<AnyElement> {
        let why = self.unanswered()?;
        let text =
            format!("{why} Order and position actions cannot be used until it answers again.");
        Some(
            div()
                .id("actions-guard")
                .aria_label(text.clone())
                .px_3()
                .py_2()
                .text_size(px(12.5))
                .text_color(Palette::amber_text())
                .child(text)
                .test_support()
                .into_any_element(),
        )
    }

    /// The open environment, as a confirmation names it.
    pub(super) fn environment_words(&self) -> String {
        match &self.acts.environment {
            Some((name, real)) => crate::environment::words(name, *real),
            None => "unknown".into(),
        }
    }

    fn order(&self, oid: u64) -> Option<&OrderRow> {
        self.snapshot
            .orders
            .data
            .as_ref()?
            .iter()
            .find(|o| o.oid == oid)
    }

    /// Whose an open order is.
    pub(super) fn whose(&self, o: &OrderRow) -> Whose {
        let own = o
            .account
            .as_ref()
            .and_then(|a| self.acts.own.get(&(a.venue.clone(), a.alias.clone())))
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        hand::whose(o.client_id.as_deref(), own, &self.acts.algos)
    }

    /// One order's cells: who placed it, and its controls where it is the
    /// desk's own.
    fn order_cells(&self, o: &OrderRow) -> Vec<Cell> {
        let whose = self.whose(o);
        let mut buttons = Vec::new();
        if matches!(whose, Whose::Desk { .. }) {
            let mine = self.acts.pending == Some(o.oid) || self.acts.pending_many.contains(&o.oid);
            // A cancel needs only an environment that answers: it can
            // still be used on a halted account. An amendment places an
            // order, so it needs an account that takes them.
            let no_cancel = self.unanswered().map(str::to_string);
            let no_amend = self.hand_reason(o.account.as_ref());
            let acting = self.acting();
            let name = |idle: &str, busy: &str, why: &Option<String>| -> gpui_kit::SharedString {
                match why {
                    _ if mine => busy.to_string(),
                    Some(why) => format!("{idle}: {why}"),
                    None => idle.to_string(),
                }
                .into()
            };
            // A trigger order's level is changed where its position is.
            if !waits(o) {
                buttons.push(RowButton {
                    id: "amend-order",
                    key: o.oid,
                    glyph: Glyph::Pencil,
                    name: name("Amend order", "In progress\u{2026}", &no_amend),
                    disabled: acting || no_amend.is_some(),
                    busy: mine,
                });
            }
            buttons.push(RowButton {
                id: "cancel-order",
                key: o.oid,
                glyph: Glyph::Cross,
                name: name("Cancel order", "In progress\u{2026}", &no_cancel),
                disabled: acting || no_cancel.is_some(),
                busy: mine,
            });
        }
        let mut cells = order_row(o, Cell::buttons(buttons));
        cells.insert(0, account_cell(&o.account));
        // What becomes of it if the execution service stops
        // (`redesign-desk-markets` D4).
        let algo_account = o.account.as_ref().is_some_and(|a| {
            self.acts
                .accounts
                .as_ref()
                .and_then(|all| {
                    all.iter()
                        .find(|x| x.venue == a.venue && x.alias == a.alias)
                })
                .is_some_and(|x| x.kind == "algo")
        });
        let protective = o.reduce_only && waits(o);
        let stops = hand::if_exec_stops(&whose, protective, algo_account);
        cells.insert(
            cells.len() - 1,
            Cell::new(
                stops,
                if stops == "cancelled" {
                    Tone::Muted
                } else {
                    Tone::Text
                },
            ),
        );
        let placed_by = match &whose {
            Whose::Desk { .. } => Cell::text(whose.words()),
            _ => Cell::new(whose.words(), Tone::Muted),
        };
        cells.insert(cells.len() - 1, placed_by);
        cells
    }

    /// Draw the orders again: after a read, and when whose they are or what
    /// is in progress changes.
    pub(super) fn rebuild_orders(&mut self, cx: &mut Context<Self>) {
        let Some(orders) = &self.snapshot.orders.data else {
            return;
        };
        let rows = orders.iter().map(|o| self.order_cells(o)).collect();
        self.orders.update(cx, |t, cx| {
            t.delegate_mut().set_rows(rows);
            t.refresh(cx);
        });
    }

    /// A row's control was chosen: nothing is sent, a confirmation opens.
    pub fn press_order(
        &mut self,
        id: &'static str,
        oid: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.acting() {
            return;
        }
        let Some(order) = self.order(oid).cloned() else {
            return;
        };
        if !matches!(self.whose(&order), Whose::Desk { .. }) || self.unanswered().is_some() {
            return;
        }
        if id == "amend-order" && self.hand_reason(order.account.as_ref()).is_some() {
            return;
        }
        self.acts.report = None;
        self.acts.many = None;
        self.acts.closing = None;
        self.acts.tpsl = None;
        self.acts.dialog = Some(match id {
            "amend-order" if !waits(&order) => {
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
                // The form starts from the order's price and what is left.
                let price = input(order.price.normalize().to_string(), window, cx);
                let size = input(order.remaining.normalize().to_string(), window, cx);
                Dialog::Amend {
                    oid,
                    price,
                    size,
                    _typing: typing,
                }
            }
            "cancel-order" => Dialog::Cancel { oid },
            _ => return,
        });
        cx.notify();
    }

    /// The amendment as typed: the price and size to send (each only where
    /// it changes) and the order's new value, or what is wrong with it.
    #[allow(clippy::type_complexity)]
    fn amendment(
        &self,
        order: &OrderRow,
        price: &Entity<InputState>,
        size: &Entity<InputState>,
        cx: &gpui_kit::App,
    ) -> Result<(Option<String>, Option<String>, Decimal), String> {
        let read = |input: &Entity<InputState>, what: &str| {
            input
                .read(cx)
                .value()
                .trim()
                .parse::<Decimal>()
                .ok()
                .filter(|v| v.is_sign_positive() && !v.is_zero())
                .ok_or_else(|| format!("The {what} is a number above zero."))
        };
        let new_price = read(price, "price")?;
        let new_size = read(size, "size")?;
        if new_price == order.price && new_size == order.remaining {
            return Err("Nothing is changed.".into());
        }
        Ok((
            (new_price != order.price).then(|| new_price.normalize().to_string()),
            (new_size != order.remaining).then(|| new_size.normalize().to_string()),
            new_price * new_size,
        ))
    }

    /// What the open confirmation says.
    pub fn confirming(&self, cx: &gpui_kit::App) -> Option<Confirming> {
        let dialog = self.acts.dialog.as_ref()?;
        let order = self.order(dialog.oid())?;
        let account = order
            .account
            .as_ref()
            .map_or_else(|| "unknown".to_string(), |a| a.label());
        let environment = self.environment_words();
        let mut lines = vec![
            describe(order),
            format!("Account: {account}"),
            format!("Environment: {environment}"),
        ];
        Some(match dialog {
            Dialog::Cancel { .. } => Confirming {
                title: "Cancel this order?".into(),
                lines,
                problem: None,
                can_send: true,
            },
            Dialog::Amend { price, size, .. } => {
                let checked = self.amendment(order, price, size, cx);
                if let Ok((_, _, value)) = &checked {
                    lines.push(format!("New value: {}", f::usd(value.round_dp(2))));
                }
                lines.push(
                    "The venue replaces the order, so it loses its place in the queue. Its side, type, time in force and reduce-only are kept."
                        .into(),
                );
                Confirming {
                    title: "Amend this order".into(),
                    lines,
                    can_send: checked.is_ok(),
                    problem: checked.err(),
                }
            }
        })
    }

    /// Back out: nothing was sent, and the order stays as it was.
    pub fn keep_order(&mut self, cx: &mut Context<Self>) {
        self.acts.dialog = None;
        cx.notify();
    }

    pub(super) fn the_actor(&self, cx: &gpui_kit::App) -> Option<Actor> {
        if let Some(actor) = &self.acts.actor {
            return Some(actor.clone());
        }
        #[cfg(not(test))]
        if let Some(client) = self.client.clone() {
            let runtime = Core::get(cx).runtime.clone();
            return Some(Rc::new(move |change: Change| {
                let client = client.clone();
                let sent = runtime
                    .spawn(async move { hand::change(&client, &change, &hand::WAITS).await });
                Box::pin(async move {
                    sent.await
                        .unwrap_or(Acted::Unknown("the request was interrupted".into()))
                }) as Pin<Box<dyn Future<Output = Acted>>>
            }));
        }
        let _ = cx;
        None
    }

    /// The confirmation was confirmed: one request to galata-markets.
    pub fn confirm_order(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.acts.dialog.take() else {
            return;
        };
        let oid = dialog.oid();
        let Some(order) = self.order(oid).cloned() else {
            return;
        };
        let (Whose::Desk { id }, Some(account), Some(actor)) = (
            self.whose(&order),
            order.account.clone(),
            self.the_actor(cx),
        ) else {
            return;
        };
        let (act, doing) = match &dialog {
            Dialog::Cancel { .. } => (Act::Cancel, "cancel"),
            Dialog::Amend { price, size, .. } => match self.amendment(&order, price, size, cx) {
                Ok((price, size, _)) => (Act::Amend { price, size }, "amendment"),
                Err(_) => {
                    // The button is off while the form is not valid.
                    self.acts.dialog = Some(dialog);
                    return;
                }
            },
        };
        let said = describe(&order);
        let after = match &act {
            Act::Cancel => None,
            Act::Amend { price, size } => Some(format!(
                "{} at {}",
                size.clone()
                    .unwrap_or_else(|| order.remaining.normalize().to_string()),
                price
                    .clone()
                    .unwrap_or_else(|| order.price.normalize().to_string()),
            )),
        };
        let answer = actor(Change {
            venue: account.venue,
            alias: account.alias,
            id,
            act,
        });
        self.acts.pending = Some(oid);
        self.rebuild_orders(cx);
        cx.notify();
        self.acts.task = Some(cx.spawn(async move |this, cx| {
            let acted = answer.await;
            let _ = this.update(cx, |this: &mut Self, cx| {
                this.acts.pending = None;
                this.acts.report = Some(match acted {
                    Acted::Done => (
                        match &after {
                            None => format!("Cancelled: {said}."),
                            Some(after) => format!("Amended: {said} is now {after}."),
                        },
                        false,
                    ),
                    Acted::Sent => (
                        format!(
                            "The {doing} of {said} was sent. galata-markets stored it and the execution service has not answered yet; the orders are being reloaded."
                        ),
                        false,
                    ),
                    Acted::Refused { by, reason } => {
                        (format!("{} refused the {doing}: {reason}", by.words()), true)
                    }
                    Acted::Unknown(why) => (
                        format!(
                            "No answer from galata-markets ({why}). The {doing} may or may not have gone through: the order's status could not be read by its id, and the orders are being reloaded."
                        ),
                        true,
                    ),
                });
                // Whatever happened, the lists are asked for again now.
                this.acts.reloads += 1;
                this.reload_after_action(cx);
                this.rebuild_orders(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn reload_after_action(&mut self, cx: &mut Context<Self>) {
        #[cfg(not(test))]
        {
            if let Some(feed) = &self.feed {
                feed.refresh();
            }
            self.read_own_orders(cx);
        }
        #[cfg(test)]
        let _ = cx;
    }

    /// Read whose the orders are: the desk's own on each account it is
    /// named on, and the algos' numbers. The headless tests hand them in.
    #[cfg(not(test))]
    pub(super) fn read_own_orders(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let runtime = Core::get(cx).runtime.clone();
        self.acts._read = Some(cx.spawn(async move |this, cx| {
            loop {
                let client = client.clone();
                let read = runtime
                    .spawn(async move {
                        let mut own = HashMap::new();
                        let accounts = client.exec_accounts().await.ok();
                        for account in accounts.clone().unwrap_or_default() {
                            if account.kind != "shared" || !account.named {
                                continue;
                            }
                            if let Ok(listed) =
                                client.open_orders(&account.venue, &account.alias).await
                            {
                                own.insert((account.venue, account.alias), listed.orders);
                            }
                        }
                        let algos = client
                            .algos()
                            .await
                            .unwrap_or_default()
                            .into_iter()
                            .filter_map(|a| Some((a.number?, a.name)))
                            .collect::<Vec<_>>();
                        (accounts, own, algos)
                    })
                    .await;
                let taken = this.update(cx, |this: &mut Self, cx| {
                    if let Ok((accounts, own, algos)) = read {
                        // A list that could not be read leaves the last one.
                        if accounts.is_some() {
                            this.acts.accounts = accounts;
                        }
                        this.acts.own = own;
                        this.acts.algos = algos;
                        this.rebuild_orders(cx);
                        this.rebuild_positions(cx);
                        cx.notify();
                    }
                });
                if taken.is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(10))
                    .await;
            }
        }));
    }

    /// What the last action came to, above the tables.
    pub(super) fn order_report(&self) -> Option<AnyElement> {
        let (text, problem) = self.acts.report.clone()?;
        Some(
            div()
                .id("orders-report")
                .aria_label(text.clone())
                .px_3()
                .py_2()
                .text_size(px(12.5))
                .text_color(if problem {
                    Palette::amber_text()
                } else {
                    Palette::text()
                })
                .child(text)
                .test_support()
                .into_any_element(),
        )
    }

    /// The open confirmation, over the section.
    pub(super) fn order_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let said = self.confirming(cx)?;
        let form = match self.acts.dialog.as_ref()? {
            Dialog::Amend { price, size, .. } => {
                let field = |label: &'static str, input: &Entity<InputState>| {
                    v_flex()
                        .flex_1()
                        .gap(px(4.))
                        .child(ui::label(label))
                        .child(Input::new(input))
                };
                Some(
                    h_flex()
                        .gap_3()
                        .child(field("Price", price))
                        .child(field("Size", size)),
                )
            }
            Dialog::Cancel { .. } => None,
        };
        let cancelling = matches!(self.acts.dialog, Some(Dialog::Cancel { .. }));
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
                        .id("order-dialog")
                        .aria_label(said.lines.join(". "))
                        .w(px(470.))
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
                        .children(
                            said.lines
                                .iter()
                                .map(|line| div().text_size(px(12.5)).child(line.clone())),
                        )
                        .children(form)
                        .children(said.problem.clone().map(|problem| {
                            div()
                                .id("order-dialog-problem")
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
                                .child(
                                    Button::new("dialog-keep")
                                        .outline()
                                        .label(if cancelling { "Keep order" } else { "Back" })
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.keep_order(cx)),
                                        ),
                                )
                                .child(
                                    Button::new("dialog-confirm")
                                        .primary()
                                        .label(if cancelling {
                                            "Cancel order"
                                        } else {
                                            "Amend order"
                                        })
                                        .disabled(!said.can_send)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.confirm_order(cx)),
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
    /// The desk's own open orders on `venue/alias`, as a read does.
    pub fn set_own_orders(
        &mut self,
        venue: &str,
        alias: &str,
        own: Vec<OpenOrder>,
        cx: &mut Context<Self>,
    ) {
        self.acts
            .own
            .insert((venue.to_string(), alias.to_string()), own);
        self.rebuild_orders(cx);
        self.rebuild_positions(cx);
        cx.notify();
    }

    /// Each algo's number and name, as a read does.
    pub fn set_algo_numbers(&mut self, algos: &[(u16, &str)], cx: &mut Context<Self>) {
        self.acts.algos = algos
            .iter()
            .map(|(n, name)| (*n, name.to_string()))
            .collect();
        self.rebuild_orders(cx);
        cx.notify();
    }

    /// Show one of the tabs.
    pub fn set_tab(&mut self, tab: super::Tab, cx: &mut Context<Self>) {
        self.tab = tab;
        cx.notify();
    }

    /// The open orders listed, as a read of the book does.
    pub fn set_listed_orders(&mut self, orders: Vec<OrderRow>, cx: &mut Context<Self>) {
        let mut snapshot = self.snapshot.clone();
        snapshot.orders.data = Some(orders);
        self.set_snapshot(snapshot, cx);
    }

    /// The environment's execution accounts, as a read does.
    pub fn set_exec_accounts(&mut self, accounts: Vec<ExecAccount>, cx: &mut Context<Self>) {
        self.acts.accounts = Some(accounts);
        self.rebuild_orders(cx);
        self.rebuild_positions(cx);
        cx.notify();
    }

    /// Send through `actor` in place of galata-markets.
    pub fn set_actor(&mut self, actor: Actor) {
        self.acts.actor = Some(actor);
    }

    /// Each listed order: its id here, who placed it, and its controls, each
    /// with whether it can be used.
    #[allow(clippy::type_complexity)]
    pub fn order_controls(&self) -> Vec<(u64, String, Vec<(&'static str, bool)>)> {
        let orders = self.snapshot.orders.data.as_deref().unwrap_or(&[]);
        orders
            .iter()
            .map(|o| {
                let cells = self.order_cells(o);
                let buttons = cells[cells.len() - 1]
                    .row_buttons()
                    .iter()
                    .map(|b| (b.id, !b.disabled))
                    .collect();
                (o.oid, cells[cells.len() - 2].plain(), buttons)
            })
            .collect()
    }

    /// Type into the open amend form.
    pub fn type_amendment(
        &mut self,
        price: &str,
        size: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Dialog::Amend {
            price: p, size: s, ..
        }) = &self.acts.dialog
        {
            let (p, s) = (p.clone(), s.clone());
            p.update(cx, |input, cx| {
                input.set_value(price.to_string(), window, cx)
            });
            s.update(cx, |input, cx| {
                input.set_value(size.to_string(), window, cx)
            });
        }
        cx.notify();
    }

    /// What the last action came to, and whether that is a problem.
    pub fn order_reported(&self) -> Option<(String, bool)> {
        self.acts.report.clone()
    }

    /// The order an action is in progress for.
    pub fn order_pending(&self) -> Option<u64> {
        self.acts.pending
    }

    /// How many times the lists were asked for again after an action.
    pub fn order_reloads(&self) -> usize {
        self.acts.reloads
    }
}
