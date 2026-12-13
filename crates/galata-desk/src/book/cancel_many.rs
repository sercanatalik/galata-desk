//! **Cancel all, and cancel one market's orders** (`order-actions`).
//!
//! One action covers every order of the desk's own listed at that moment
//! on one account, in every market or in one. Take-profit and stop-loss
//! orders are left resting unless the user includes them, and the
//! confirmation lists them apart. Each order covered is cancelled by its
//! id, so the report can name each one that was not, with the reason.

use galata_desk_core::markets::hand::{Act, Acted, Change, Whose};
use galata_desk_core::model::{AccountRef, OrderRow};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::{Disableable, Sizable, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, SharedString, TestSupportExt, div, px};

use super::Book;
use super::actions::{Confirming, describe, waits};
use crate::theme::Palette;
use crate::ui;

/// What a cancel of several orders covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Many {
    account: AccountRef,
    /// One market, by its name and dex; every market where `None`.
    market: Option<(String, String)>,
    /// Take-profit and stop-loss orders are cancelled too.
    protective: bool,
}

fn market_label((market, dex): &(String, String)) -> String {
    if dex.is_empty() {
        market.clone()
    } else {
        format!("{market} ({dex})")
    }
}

fn count(n: usize) -> String {
    match n {
        1 => "1 order".into(),
        n => format!("{n} orders"),
    }
}

impl Book {
    /// Every listed order of the desk's own, with the id it is cancelled by.
    fn own_orders(&self) -> Vec<(OrderRow, String)> {
        self.snapshot
            .orders
            .data
            .as_deref()
            .unwrap_or(&[])
            .iter()
            .filter_map(|o| match self.whose(o) {
                Whose::Desk { id } => Some((o.clone(), id)),
                _ => None,
            })
            .collect()
    }

    /// The accounts the desk has orders of its own on, as listed.
    pub fn many_accounts(&self) -> Vec<AccountRef> {
        let mut accounts = Vec::new();
        for (order, _) in self.own_orders() {
            if let Some(account) = order.account
                && !accounts.contains(&account)
            {
                accounts.push(account);
            }
        }
        accounts
    }

    /// The markets the desk has orders of its own in, on the account the
    /// open confirmation is for.
    pub fn many_markets(&self) -> Vec<(String, String)> {
        let Some(many) = &self.acts.many else {
            return Vec::new();
        };
        let mut markets = Vec::new();
        for (order, _) in self.own_orders() {
            let market = (order.market, order.dex);
            if order.account.as_ref() == Some(&many.account) && !markets.contains(&market) {
                markets.push(market);
            }
        }
        markets
    }

    /// Whether Cancel all can be used: an order of the desk's own is
    /// listed, and no action is in progress.
    pub fn can_cancel_many(&self) -> bool {
        !self.acting() && self.unanswered().is_none() && !self.own_orders().is_empty()
    }

    /// Cancel all was chosen: nothing is sent, a confirmation opens on the
    /// first account the desk has orders on, for every market.
    pub fn open_cancel_many(&mut self, cx: &mut Context<Self>) {
        if !self.can_cancel_many() {
            return;
        }
        let Some(account) = self.many_accounts().into_iter().next() else {
            return;
        };
        self.acts.dialog = None;
        self.acts.closing = None;
        self.acts.tpsl = None;
        self.acts.report = None;
        self.acts.many = Some(Many {
            account,
            market: None,
            protective: false,
        });
        cx.notify();
    }

    /// Cover another account's orders: every market of it.
    pub fn choose_many_account(&mut self, account: AccountRef, cx: &mut Context<Self>) {
        if let Some(many) = &mut self.acts.many {
            many.account = account;
            many.market = None;
        }
        cx.notify();
    }

    /// Cover one market's orders, or every market's.
    pub fn choose_many_market(&mut self, market: Option<(String, String)>, cx: &mut Context<Self>) {
        if let Some(many) = &mut self.acts.many {
            many.market = market;
        }
        cx.notify();
    }

    /// Cancel take-profit and stop-loss orders too, or leave them.
    pub fn include_protective(&mut self, include: bool, cx: &mut Context<Self>) {
        if let Some(many) = &mut self.acts.many {
            many.protective = include;
        }
        cx.notify();
    }

    /// The orders the open confirmation is about: the plain ones, and the
    /// take-profit and stop-loss orders apart.
    #[allow(clippy::type_complexity)]
    fn many_covered(&self, many: &Many) -> (Vec<(OrderRow, String)>, Vec<(OrderRow, String)>) {
        self.own_orders()
            .into_iter()
            .filter(|(o, _)| {
                o.account.as_ref() == Some(&many.account)
                    && many
                        .market
                        .as_ref()
                        .is_none_or(|(market, dex)| &o.market == market && &o.dex == dex)
            })
            .partition(|(o, _)| !waits(o))
    }

    /// What the open confirmation of a cancel of several says.
    pub fn cancelling_many(&self) -> Option<Confirming> {
        let many = self.acts.many.as_ref()?;
        let (plain, protective) = self.many_covered(many);
        let covered = plain.len() + if many.protective { protective.len() } else { 0 };
        let place = match &many.market {
            Some(market) => format!(" in {}", market_label(market)),
            None => String::new(),
        };
        let mut lines = vec![format!(
            "{} of the desk\u{2019}s on {}{place}",
            count(covered),
            many.account.label()
        )];
        lines.extend(plain.iter().map(|(o, _)| describe(o)));
        if !protective.is_empty() {
            lines.push(if many.protective {
                "Take-profit and stop-loss orders, included:".to_string()
            } else {
                "Take-profit and stop-loss orders, left resting:".to_string()
            });
            lines.extend(protective.iter().map(|(o, _)| describe(o)));
        }
        lines.push(format!("Account: {}", many.account.label()));
        lines.push(format!("Environment: {}", self.environment_words()));
        Some(Confirming {
            title: match &many.market {
                Some(market) => format!("Cancel {}\u{2019}s orders?", market_label(market)),
                None => "Cancel all orders?".into(),
            },
            lines,
            problem: (covered == 0).then(|| "No order is covered.".to_string()),
            can_send: covered > 0,
        })
    }

    /// Back out of a cancel of several: nothing was sent.
    pub fn keep_many(&mut self, cx: &mut Context<Self>) {
        self.acts.many = None;
        cx.notify();
    }

    /// Confirmed: each order covered is cancelled by its id, one after
    /// another, and the lists are asked for again.
    pub fn confirm_cancel_many(&mut self, cx: &mut Context<Self>) {
        let Some(many) = self.acts.many.take() else {
            return;
        };
        let (mut sending, protective) = self.many_covered(&many);
        let left = if many.protective {
            sending.extend(protective);
            0
        } else {
            protective.len()
        };
        let Some(actor) = self
            .the_actor(cx)
            .filter(|_| !sending.is_empty() && self.unanswered().is_none())
        else {
            return;
        };
        self.acts.pending_many = sending.iter().map(|(o, _)| o.oid).collect();
        self.rebuild_orders(cx);
        cx.notify();
        let answers: Vec<_> = sending
            .iter()
            .map(|(_, id)| {
                actor(Change {
                    venue: many.account.venue.clone(),
                    alias: many.account.alias.clone(),
                    id: id.clone(),
                    act: Act::Cancel,
                })
            })
            .collect();
        self.acts.task = Some(cx.spawn(async move |this, cx| {
            let mut acted = Vec::new();
            for answer in answers {
                acted.push(answer.await);
            }
            let _ = this.update(cx, |this: &mut Self, cx| {
                let (mut cancelled, mut sent, mut not) = (0, 0, Vec::new());
                for ((order, _), acted) in sending.iter().zip(acted) {
                    match acted {
                        Acted::Done => cancelled += 1,
                        Acted::Sent => sent += 1,
                        Acted::Refused { by, reason } => not.push(format!(
                            "Not cancelled: {}: {} refused the cancel: {reason}",
                            describe(order),
                            by.words()
                        )),
                        Acted::Unknown(why) => not.push(format!(
                            "Not known to be cancelled: {}: no answer from galata-markets ({why})",
                            describe(order)
                        )),
                    }
                }
                let mut text = format!("Cancelled {}.", count(cancelled));
                if sent > 0 {
                    text.push_str(&format!(
                        " {} sent; the execution service has not answered yet.",
                        count(sent)
                    ));
                }
                match left {
                    0 => {}
                    1 => text.push_str(" 1 protective order was left resting."),
                    n => text.push_str(&format!(" {n} protective orders were left resting.")),
                }
                for line in &not {
                    text.push(' ');
                    text.push_str(line);
                    text.push('.');
                }
                this.acts.report = Some((text, !not.is_empty()));
                this.acts.pending_many.clear();
                this.acts.reloads += 1;
                this.reload_after_action(cx);
                this.rebuild_orders(cx);
                cx.notify();
            });
        }));
    }

    /// Cancel all, beside the tabs: off while the desk has no order of its
    /// own listed.
    pub(super) fn cancel_many_button(&self, cx: &mut Context<Self>) -> AnyElement {
        Button::new("orders-cancel-all")
            .small()
            .outline()
            .label("Cancel all\u{2026}")
            .disabled(!self.can_cancel_many())
            .on_click(cx.listener(|this, _, _, cx| this.open_cancel_many(cx)))
            .into_any_element()
    }

    /// The confirmation of a cancel of several, over the section.
    pub(super) fn many_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let said = self.cancelling_many()?;
        let many = self.acts.many.as_ref()?;
        let choice = |on: bool, button: Button| {
            let button = button.small();
            if on { button.primary() } else { button.ghost() }
        };
        let accounts = self.many_accounts();
        let account_row = (accounts.len() > 1).then(|| {
            h_flex()
                .gap_1()
                .flex_wrap()
                .children(accounts.into_iter().enumerate().map(|(ix, account)| {
                    let to = account.clone();
                    choice(
                        account == many.account,
                        Button::new(("cancel-account", ix)).label(account.label()),
                    )
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.choose_many_account(to.clone(), cx)),
                    )
                }))
        });
        let scope_row = h_flex()
            .gap_1()
            .flex_wrap()
            .child(
                choice(
                    many.market.is_none(),
                    Button::new("cancel-scope-all").label("Every market"),
                )
                .on_click(cx.listener(|this, _, _, cx| this.choose_many_market(None, cx))),
            )
            .children(
                self.many_markets()
                    .into_iter()
                    .enumerate()
                    .map(|(ix, market)| {
                        let to = market.clone();
                        choice(
                            many.market.as_ref() == Some(&market),
                            Button::new(("cancel-scope", ix)).label(market_label(&market)),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.choose_many_market(Some(to.clone()), cx)
                        }))
                    }),
            );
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
                        .id("cancel-many-dialog")
                        .aria_label(said.lines.join(". "))
                        .w(px(520.))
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
                        .children(account_row)
                        .child(scope_row)
                        .child(
                            Checkbox::new("cancel-protective")
                                .label("Include take-profit and stop-loss orders")
                                .checked(many.protective)
                                .on_click(cx.listener(|this, on: &bool, _, cx| {
                                    this.include_protective(*on, cx)
                                })),
                        )
                        .child(
                            div()
                                .id("cancel-many-lines")
                                .max_h(px(260.))
                                .overflow_y_scroll()
                                .children(said.lines.iter().enumerate().map(|(ix, line)| {
                                    div()
                                        .id(SharedString::from(format!("cancel-many-line-{ix}")))
                                        .py(px(2.))
                                        .text_size(px(12.5))
                                        .child(line.clone())
                                })),
                        )
                        .children(said.problem.clone().map(|problem| {
                            div()
                                .text_size(px(12.5))
                                .text_color(Palette::amber_text())
                                .child(problem)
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
                                        .label("Keep orders")
                                        .on_click(cx.listener(|this, _, _, cx| this.keep_many(cx))),
                                )
                                .child(
                                    Button::new("dialog-confirm")
                                        .primary()
                                        .label("Cancel orders")
                                        .disabled(!said.can_send)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.confirm_cancel_many(cx)
                                        })),
                                ),
                        )
                        .test_support(),
                )
                .into_any_element(),
        )
    }
}
