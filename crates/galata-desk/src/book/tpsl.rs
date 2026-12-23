//! **A position's take-profit and stop-loss** (`order-actions`,
//! `protective-orders`).
//!
//! Each covers the whole position, whatever its size when it triggers, and
//! closes it at market. A new one is one request through the environment's
//! galata-markets on the position's own account; changing a level amends
//! the desk's own order in place, and never cancels it first; clearing one
//! cancels it. Only the desk's own levels can be changed here: one an algo
//! or someone outside galata placed is shown and left as it is. Choosing
//! the control sends nothing: the form names what will be sent, the account
//! and the environment first.

use std::future::Future;
use std::pin::Pin;

use galata_desk_core::format as f;
use galata_desk_core::markets::exec::NewOrder;
use galata_desk_core::markets::hand::{Act, Acted, Change, HandOrder, Placed, Whose};
use galata_desk_core::model::{AccountRef, PositionRow};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::trade::rules::Tpsl;
use galata_desk_core::trade::{ClientId, rules};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, SharedString, Subscription, TestSupportExt, Window, div, px,
};

use super::Book;
use super::actions::{Confirming, waits};
use super::close::{Facts, key, label};
#[cfg(not(test))]
use crate::Core;
use crate::grid::{Cell, Glyph, RowButton};
use crate::theme::Palette;
use crate::ui;

/// A level resting on the position.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Standing {
    pub(super) price: Decimal,
    /// The desk's own id for it, by which it is amended and cancelled.
    /// `None` where it is not the desk's to change.
    pub(super) id: Option<String>,
    /// Who placed it, as the orders list says it.
    pub(super) whose: String,
}

/// The position's take-profit and stop-loss, as listed.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Levels {
    pub(super) tp: Option<Standing>,
    pub(super) sl: Option<Standing>,
}

impl Levels {
    fn of(&self, kind: Tpsl) -> Option<&Standing> {
        match kind {
            Tpsl::Tp => self.tp.as_ref(),
            Tpsl::Sl => self.sl.as_ref(),
        }
    }

    fn slot(&mut self, kind: Tpsl) -> &mut Option<Standing> {
        match kind {
            Tpsl::Tp => &mut self.tp,
            Tpsl::Sl => &mut self.sl,
        }
    }
}

/// The open form.
pub(super) struct Setting {
    pub(super) position: PositionRow,
    /// What rested when the form opened: what a change is measured from.
    pub(super) levels: Levels,
    pub(super) tp: Entity<InputState>,
    pub(super) sl: Entity<InputState>,
    pub(super) facts: Facts,
    _typing: Vec<Subscription>,
}

/// One request a change of levels is made of.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Step {
    Place(Tpsl, Decimal),
    Move {
        kind: Tpsl,
        id: String,
        from: Decimal,
        to: Decimal,
    },
    Remove {
        kind: Tpsl,
        id: String,
        at: Decimal,
    },
}

fn name(kind: Tpsl) -> &'static str {
    match kind {
        Tpsl::Tp => "take-profit",
        Tpsl::Sl => "stop-loss",
    }
}

fn capital(kind: Tpsl) -> &'static str {
    match kind {
        Tpsl::Tp => "Take-profit",
        Tpsl::Sl => "Stop-loss",
    }
}

fn wire_kind(kind: Tpsl) -> &'static str {
    match kind {
        Tpsl::Tp => "take_profit",
        Tpsl::Sl => "stop_loss",
    }
}

impl Step {
    fn kind(&self) -> Tpsl {
        match self {
            Step::Place(kind, _) | Step::Move { kind, .. } | Step::Remove { kind, .. } => *kind,
        }
    }

    /// `Place a stop-loss at 148`.
    fn words(&self) -> String {
        match self {
            Step::Place(kind, at) => format!("Place a {} at {}", name(*kind), rules::wire(*at)),
            Step::Move { kind, from, to, .. } => format!(
                "Move the {} from {} to {}, in place",
                name(*kind),
                rules::wire(*from),
                rules::wire(*to)
            ),
            Step::Remove { kind, at, .. } => {
                format!("Remove the {} at {}", name(*kind), rules::wire(*at))
            }
        }
    }
}

/// The venue's name for a position's market: `NVDA`, `xyz:NVDA`.
fn coin(p: &PositionRow) -> String {
    if p.dex.is_empty() {
        p.market.clone()
    } else {
        format!("{}:{}", p.dex, p.market)
    }
}

/// What the position would make or lose closed whole at `price`:
/// `an estimated profit of $80.00`.
fn estimate(p: &PositionRow, price: Decimal) -> String {
    let result = (price - p.entry) * p.size;
    if result.is_sign_negative() && !result.is_zero() {
        format!("an estimated loss of {}", f::usd(-result))
    } else {
        format!("an estimated profit of {}", f::usd(result))
    }
}

/// The steps the form as typed asks for, or what is wrong with it and
/// whether that is a problem (rather than something still on its way).
pub(super) fn plan(
    p: &PositionRow,
    levels: &Levels,
    tp: &str,
    sl: &str,
    facts: &Facts,
) -> Result<Vec<Step>, (String, bool)> {
    let mut steps = Vec::new();
    for (kind, text) in [(Tpsl::Tp, tp.trim()), (Tpsl::Sl, sl.trim())] {
        let standing = levels.of(kind);
        // A level that is not the desk's is left as it is, whatever is
        // typed for it.
        let own = match standing {
            Some(s) if s.id.is_none() => continue,
            Some(s) => s.id.clone().map(|id| (id, s.price)),
            None => None,
        };
        if text.is_empty() {
            if let Some((id, at)) = own {
                steps.push(Step::Remove { kind, id, at });
            }
            continue;
        }
        let (asset, reference) = match facts {
            Facts::Loading => return Err(("Reading the market\u{2026}".into(), false)),
            Facts::Failed(why) => {
                return Err((format!("The market could not be read: {why}."), true));
            }
            Facts::Got { asset, mid } => match mid.or(p.mark) {
                Some(reference) => (asset, reference),
                None => {
                    return Err((
                        "galata-markets states no price for this market.".into(),
                        true,
                    ));
                }
            },
        };
        let price = rules::trigger_price(text, asset, p.is_long(), reference, kind)
            .map_err(|rule| (format!("{}: {rule}", capital(kind)), true))?;
        match own {
            Some((_, at)) if at == price => {}
            Some((id, from)) => steps.push(Step::Move {
                kind,
                id,
                from,
                to: price,
            }),
            None => steps.push(Step::Place(kind, price)),
        }
    }
    if steps.is_empty() {
        return Err(("Nothing is changed.".into(), true));
    }
    Ok(steps)
}

/// What one step came to, and whether that is a problem.
type Said = Pin<Box<dyn Future<Output = (String, bool)>>>;

fn placed_words(kind: Tpsl, at: Decimal, placed: Placed) -> (String, bool) {
    let what = format!("{} at {}", capital(kind), rules::wire(at));
    match placed {
        Placed::Resting => (format!("{what} placed: it waits for its price."), false),
        Placed::Sent => (
            format!(
                "{what} sent. galata-markets stored it and the execution service has not answered yet; the orders are being reloaded."
            ),
            false,
        ),
        Placed::Filled { .. } | Placed::Partly { .. } => (
            format!("{what}: it triggered at once and closed the position."),
            false,
        ),
        Placed::Cancelled { by, reason } => (
            format!(
                "{what} was cancelled{}{}.",
                by.map(|by| format!(" by {by}")).unwrap_or_default(),
                reason.map(|r| format!(": {r}")).unwrap_or_default()
            ),
            true,
        ),
        Placed::Refused { by, reason } => (
            format!("{} refused the {}: {reason}", by.words(), name(kind)),
            true,
        ),
        Placed::Unknown(why) => (
            format!(
                "{what}: its outcome is unknown ({why}). It may or may not have been placed; the orders are being reloaded. Check them before placing it again."
            ),
            true,
        ),
    }
}

fn acted_words(step: &Step, acted: Acted) -> (String, bool) {
    let kind = step.kind();
    match acted {
        Acted::Done => (
            match step {
                Step::Move { to, .. } => {
                    format!("{} moved to {}.", capital(kind), rules::wire(*to))
                }
                _ => format!("{} removed.", capital(kind)),
            },
            false,
        ),
        Acted::Sent => (
            format!(
                "{}: sent. galata-markets stored it and the execution service has not answered yet; the orders are being reloaded.",
                step.words()
            ),
            false,
        ),
        Acted::Refused { by, reason } => (
            format!("{} refused: {}: {reason}", by.words(), step.words()),
            true,
        ),
        Acted::Unknown(why) => (
            format!(
                "{}: no answer from galata-markets ({why}). It may or may not have gone through; the orders are being reloaded.",
                step.words()
            ),
            true,
        ),
    }
}

impl Book {
    /// The position's take-profit and stop-loss, from the open orders of its
    /// account: the desk's own as the execution route lists them, then any
    /// other reduce-only trigger in its market.
    pub(super) fn levels(&self, p: &PositionRow) -> Levels {
        let mut levels = Levels::default();
        let Some(account) = &p.account else {
            return levels;
        };
        let coin = coin(p);
        let own = self
            .acts
            .own
            .get(&(account.venue.clone(), account.alias.clone()));
        for o in own.into_iter().flatten() {
            let kind = match o.kind.as_deref() {
                Some("take_profit") => Tpsl::Tp,
                Some("stop_loss") => Tpsl::Sl,
                _ => continue,
            };
            let Some(price) = o.trigger_price.as_deref().and_then(|t| t.parse().ok()) else {
                continue;
            };
            if !o.coin.eq_ignore_ascii_case(&coin) || levels.of(kind).is_some() {
                continue;
            }
            *levels.slot(kind) = Some(Standing {
                price,
                // An order the desk cannot name by an id of its own (an
                // entry's child) is not changed here.
                id: o.client_order_id.clone(),
                whose: "the desk".into(),
            });
        }
        for o in self.snapshot.orders.data.iter().flatten() {
            if o.account.as_ref() != Some(account)
                || o.market != p.market
                || o.dex != p.dex
                || !o.reduce_only
                || !waits(o)
            {
                continue;
            }
            let kind = if o.kind.to_ascii_lowercase().contains("take profit") {
                Tpsl::Tp
            } else if o.kind.to_ascii_lowercase().contains("stop") {
                Tpsl::Sl
            } else {
                continue;
            };
            if levels.of(kind).is_some() {
                continue;
            }
            let whose = self.whose(o);
            if matches!(whose, Whose::Desk { .. }) {
                // The desk's own, listed by the execution route above.
                continue;
            }
            let Some(price) = o.trigger_px else { continue };
            *levels.slot(kind) = Some(Standing {
                price,
                id: None,
                whose: whose.words(),
            });
        }
        levels
    }

    /// The TP / SL cell of a position's row: its levels, and the control
    /// that changes them.
    pub(super) fn tpsl_cell(&self, p: &PositionRow) -> Cell {
        if p.account.is_none() || p.size.is_zero() {
            return Cell::default();
        }
        let levels = self.levels(p);
        let shown = |s: &Option<Standing>| {
            s.as_ref()
                .map_or_else(|| "\u{2013}".to_string(), |s| f::price(s.price))
        };
        let text = format!("{} / {}", shown(&levels.tp), shown(&levels.sl));
        let busy = self.acts.pending_tpsl == Some(key(p));
        let why = self.hand_reason(p.account.as_ref());
        let name: SharedString = match &why {
            _ if busy => "In progress\u{2026}".to_string(),
            Some(why) => format!("Set take-profit / stop-loss: {why}"),
            None => "Set take-profit / stop-loss".to_string(),
        }
        .into();
        Cell::text(text).with_buttons(vec![RowButton {
            id: "edit-tpsl",
            key: key(p),
            glyph: Glyph::Pencil,
            name,
            disabled: self.acting() || why.is_some(),
            busy,
        }])
    }

    /// The TP / SL control of a position's row was chosen: nothing is sent,
    /// the form opens on what rests now.
    pub(super) fn open_tpsl_form(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.acting() {
            return;
        }
        let Some(position) = self.closable().into_iter().find(|p| self::key(p) == key) else {
            return;
        };
        let levels = self.levels(&position);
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
        let start =
            |s: &Option<Standing>| s.as_ref().map(|s| rules::wire(s.price)).unwrap_or_default();
        let tp = input(start(&levels.tp), window, cx);
        let sl = input(start(&levels.sl), window, cx);
        self.acts.dialog = None;
        self.acts.many = None;
        self.acts.closing = None;
        self.acts.report = None;
        self.acts.tpsl = Some(Setting {
            position: position.clone(),
            levels,
            tp,
            sl,
            facts: Facts::Loading,
            _typing: typing,
        });
        self.read_tpsl_facts(position, cx);
        cx.notify();
    }

    /// Open the form for the position shown for `market`, on the Positions
    /// tab: what the Markets position panel's Set TP / SL does.
    pub fn open_tpsl_in(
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
            self.open_tpsl_form(key(&p), window, cx);
        }
    }

    fn read_tpsl_facts(&mut self, position: PositionRow, cx: &mut Context<Self>) {
        #[cfg(not(test))]
        if let (Some(client), Some(account)) = (self.client.clone(), position.account.clone()) {
            let runtime = Core::get(cx).runtime.clone();
            self.acts.close_read = Some(cx.spawn(async move |this, cx| {
                let facts = super::close::market_facts(
                    &runtime,
                    client,
                    account.venue,
                    position.market.clone(),
                )
                .await;
                let _ = this.update(cx, |this: &mut Self, cx| {
                    if let Some(setting) = &mut this.acts.tpsl
                        && key(&setting.position) == key(&position)
                    {
                        setting.facts = facts;
                        cx.notify();
                    }
                });
            }));
        }
        #[cfg(test)]
        let _ = (position, cx);
    }

    /// Ask for the market again after a failure.
    pub fn retry_tpsl_facts(&mut self, cx: &mut Context<Self>) {
        let Some(setting) = &mut self.acts.tpsl else {
            return;
        };
        setting.facts = Facts::Loading;
        let position = setting.position.clone();
        self.read_tpsl_facts(position, cx);
        cx.notify();
    }

    /// What the open form says.
    pub fn setting_tpsl(&self, cx: &gpui_kit::App) -> Option<Confirming> {
        let s = self.acts.tpsl.as_ref()?;
        let p = &s.position;
        let tp_text = s.tp.read(cx).value().to_string();
        let sl_text = s.sl.read(cx).value().to_string();
        let planned = plan(p, &s.levels, &tp_text, &sl_text, &s.facts);
        let mut lines = vec![format!(
            "Position: {} {} {}, entered at {}",
            if p.is_long() { "Long" } else { "Short" },
            rules::wire(p.size.abs()),
            label(p),
            rules::wire(p.entry)
        )];
        // A level that is not the desk's is named, and left as it is.
        for kind in [Tpsl::Tp, Tpsl::Sl] {
            if let Some(standing) = s.levels.of(kind).filter(|s| s.id.is_none()) {
                lines.push(format!(
                    "{} at {}, placed by {}: it is not the desk\u{2019}s and is left as it is.",
                    capital(kind),
                    rules::wire(standing.price),
                    standing.whose
                ));
            }
        }
        if let Ok(steps) = &planned {
            for step in steps {
                let mut line = step.words();
                match step {
                    Step::Place(_, at) | Step::Move { to: at, .. } => {
                        line.push_str(&format!(": {}", estimate(p, *at)));
                    }
                    Step::Remove { .. } => {}
                }
                lines.push(line);
            }
            lines.push(
                "Each covers the whole position, whatever its size when it triggers, and closes it at market."
                    .into(),
            );
        }
        let account = p.account.as_ref().map(AccountRef::label)?;
        lines.push(format!("Account: {account}"));
        lines.push(format!("Environment: {}", self.environment_words()));
        let mut said = Confirming {
            title: "Take-profit and stop-loss".into(),
            lines,
            can_send: planned.is_ok(),
            problem: planned.err().map(|(why, _)| why),
        };
        // The guard is checked again as the form stands open.
        if let Some(why) = self.hand_reason(p.account.as_ref()) {
            said.can_send = false;
            said.problem = Some(why);
        }
        Some(said)
    }

    /// The estimate shown under a typed level: `Stop-loss at 148: an
    /// estimated loss of $40.00`. `None` where nothing valid is typed.
    pub fn tpsl_estimates(&self, cx: &gpui_kit::App) -> Vec<String> {
        let Some(s) = self.acts.tpsl.as_ref() else {
            return Vec::new();
        };
        let mut said = Vec::new();
        for (kind, input) in [(Tpsl::Tp, &s.tp), (Tpsl::Sl, &s.sl)] {
            let text = input.read(cx).value().to_string();
            let reference = match &s.facts {
                Facts::Got { mid, .. } => mid.or(s.position.mark),
                _ => None,
            };
            let (Facts::Got { asset, .. }, Some(reference)) = (&s.facts, reference) else {
                continue;
            };
            if let Ok(price) =
                rules::trigger_price(&text, asset, s.position.is_long(), reference, kind)
            {
                said.push(format!(
                    "{} at {}: {}",
                    capital(kind),
                    rules::wire(price),
                    estimate(&s.position, price)
                ));
            }
        }
        said
    }

    /// Back out: nothing was sent, and the levels stay as they were.
    pub fn keep_tpsl(&mut self, cx: &mut Context<Self>) {
        self.acts.tpsl = None;
        self.acts.close_read = None;
        cx.notify();
    }

    /// The form was confirmed: one request per level that changes.
    pub fn confirm_tpsl(&mut self, cx: &mut Context<Self>) {
        if !self.setting_tpsl(cx).is_some_and(|said| said.can_send) {
            // The button is off while the form is not valid.
            return;
        }
        let Some(setting) = self.acts.tpsl.take() else {
            return;
        };
        let p = setting.position.clone();
        let Ok(steps) = plan(
            &p,
            &setting.levels,
            &setting.tp.read(cx).value(),
            &setting.sl.read(cx).value(),
            &setting.facts,
        ) else {
            return;
        };
        let Some(account) = p.account.clone() else {
            return;
        };
        let (Some(closer), Some(actor)) = (self.the_closer(cx), self.the_actor(cx)) else {
            self.acts.tpsl = Some(setting);
            return;
        };
        let answers: Vec<Said> = steps
            .iter()
            .map(|step| -> Said {
                match step {
                    Step::Place(kind, at) => {
                        let (kind, at) = (*kind, *at);
                        let placed = closer(HandOrder {
                            venue: account.venue.clone(),
                            alias: account.alias.clone(),
                            order: NewOrder {
                                client_order_id: ClientId::fresh().hex(),
                                ticker: p.market.clone(),
                                dex: Some(p.dex.clone()).filter(|dex| !dex.is_empty()),
                                // No size and no side: it covers the whole
                                // position, on the side that closes it.
                                kind: Some(wire_kind(kind).into()),
                                trigger_price: Some(rules::wire(at)),
                                ..Default::default()
                            },
                        });
                        Box::pin(async move { placed_words(kind, at, placed.await.placed) })
                    }
                    Step::Move { id, to, .. } | Step::Remove { id, at: to, .. } => {
                        let act = match step {
                            Step::Move { .. } => Act::Amend {
                                price: Some(rules::wire(*to)),
                                size: None,
                            },
                            _ => Act::Cancel,
                        };
                        let acted = actor(Change {
                            venue: account.venue.clone(),
                            alias: account.alias.clone(),
                            id: id.clone(),
                            act,
                        });
                        let step = step.clone();
                        Box::pin(async move { acted_words(&step, acted.await) })
                    }
                }
            })
            .collect();
        self.acts.close_read = None;
        self.acts.pending_tpsl = Some(key(&p));
        self.rebuild_positions(cx);
        cx.notify();
        self.acts.task = Some(cx.spawn(async move |this, cx| {
            let mut each = Vec::new();
            for answer in answers {
                each.push(answer.await);
            }
            let _ = this.update(cx, |this: &mut Self, cx| {
                let problem = each.iter().any(|(_, problem)| *problem);
                let text = each
                    .into_iter()
                    .map(|(line, _)| line)
                    .collect::<Vec<_>>()
                    .join(" ");
                this.acts.report = Some((format!("{}: {text}", label(&p)), problem));
                this.acts.pending_tpsl = None;
                this.acts.reloads += 1;
                this.reload_after_action(cx);
                this.rebuild_positions(cx);
                cx.notify();
            });
        }));
    }

    /// The open form, over the section.
    pub(super) fn tpsl_dialog(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let said = self.setting_tpsl(cx)?;
        let s = self.acts.tpsl.as_ref()?;
        let failed = matches!(s.facts, Facts::Failed(_));
        let field = |label: &'static str, input: &Entity<InputState>, fixed: bool| {
            v_flex()
                .flex_1()
                .gap(px(4.))
                .child(ui::label(label))
                .child(Input::new(input).disabled(fixed))
        };
        let fixed = |kind: Tpsl| s.levels.of(kind).is_some_and(|l| l.id.is_none());
        let estimates = self.tpsl_estimates(cx);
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
                        .id("tpsl-dialog")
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
                        .child(
                            h_flex()
                                .gap_3()
                                .child(field("Take-profit price", &s.tp, fixed(Tpsl::Tp)))
                                .child(field("Stop-loss price", &s.sl, fixed(Tpsl::Sl))),
                        )
                        .children(estimates.into_iter().map(|line| {
                            div()
                                .text_size(px(12.5))
                                .text_color(Palette::muted())
                                .child(line)
                        }))
                        .child(
                            div()
                                .id("tpsl-dialog-lines")
                                .max_h(px(260.))
                                .overflow_y_scroll()
                                .children(said.lines.iter().map(|line| {
                                    div().py(px(2.)).text_size(px(12.5)).child(line.clone())
                                })),
                        )
                        .children(said.problem.clone().map(|problem| {
                            div()
                                .id("tpsl-dialog-problem")
                                .text_size(px(12.5))
                                .text_color(Palette::amber_text())
                                .child(problem)
                                .test_support()
                        }))
                        .child(div().text_size(px(12.)).text_color(Palette::muted()).child(
                            "Clear a price to remove it. Nothing is sent until you confirm.",
                        ))
                        .child(
                            h_flex()
                                .gap_2()
                                .justify_end()
                                .children(failed.then(|| {
                                    Button::new("dialog-retry")
                                        .ghost()
                                        .label("Read again")
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.retry_tpsl_facts(cx)),
                                        )
                                }))
                                .child(
                                    Button::new("dialog-keep")
                                        .outline()
                                        .label("Back")
                                        .on_click(cx.listener(|this, _, _, cx| this.keep_tpsl(cx))),
                                )
                                .child(
                                    Button::new("dialog-confirm")
                                        .primary()
                                        .label("Confirm")
                                        .disabled(!said.can_send)
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.confirm_tpsl(cx)),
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
    /// What a read of the open TP / SL form's market returned.
    pub fn set_tpsl_facts(&mut self, read: Facts, cx: &mut Context<Self>) {
        if let Some(setting) = &mut self.acts.tpsl {
            setting.facts = read;
        }
        cx.notify();
    }

    /// Type into the open TP / SL form.
    pub fn type_tpsl(&mut self, tp: &str, sl: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(setting) = &self.acts.tpsl {
            let (a, b) = (setting.tp.clone(), setting.sl.clone());
            a.update(cx, |input, cx| input.set_value(tp.to_string(), window, cx));
            b.update(cx, |input, cx| input.set_value(sl.to_string(), window, cx));
        }
        cx.notify();
    }

    /// What the open TP / SL form holds, take-profit then stop-loss.
    pub fn tpsl_typed(&self, cx: &gpui_kit::App) -> Option<(String, String)> {
        let s = self.acts.tpsl.as_ref()?;
        Some((
            s.tp.read(cx).value().to_string(),
            s.sl.read(cx).value().to_string(),
        ))
    }

    /// Each position's market, its TP / SL cell as text, and whether its
    /// control can be used.
    pub fn tpsl_cells(&self) -> Vec<(String, String, Option<bool>)> {
        self.positions()
            .iter()
            .map(|p| {
                let cell = self.tpsl_cell(p);
                (
                    p.market.clone(),
                    cell.plain(),
                    cell.row_buttons().first().map(|b| !b.disabled),
                )
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use galata_desk_core::model::MarginMode;
    use galata_desk_core::trade::assets::Asset;

    use super::*;

    fn d(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn long(size: &str, entry: &str, mark: &str) -> PositionRow {
        PositionRow {
            account: Some(AccountRef::new("hyperliquid", "acct")),
            market: "NVDA".into(),
            dex: String::new(),
            leverage: 5,
            mode: MarginMode::Cross,
            size: d(size),
            value: d("1"),
            entry: d(entry),
            mark: Some(d(mark)),
            pnl: d("0"),
            roe: d("0"),
            liquidation: None,
            margin: d("100"),
            funding: d("0"),
            asset: None,
            option: None,
        }
    }

    fn got(mid: &str) -> Facts {
        Facts::Got {
            asset: Asset {
                number: 0,
                sz_decimals: 2,
                spot: false,
            },
            mid: Some(d(mid)),
        }
    }

    fn mine(price: &str, id: &str) -> Option<Standing> {
        Some(Standing {
            price: d(price),
            id: Some(id.into()),
            whose: "the desk".into(),
        })
    }

    #[test]
    fn a_level_is_placed_moved_in_place_or_removed() {
        let p = long("10", "152", "154");
        let none = Levels::default();
        assert_eq!(
            plan(&p, &none, "160", "148", &got("154")),
            Ok(vec![
                Step::Place(Tpsl::Tp, d("160")),
                Step::Place(Tpsl::Sl, d("148"))
            ])
        );
        let both = Levels {
            tp: mine("160", "d-1"),
            sl: mine("148", "d-2"),
        };
        assert_eq!(
            plan(&p, &both, "160", "150", &got("154")),
            Ok(vec![Step::Move {
                kind: Tpsl::Sl,
                id: "d-2".into(),
                from: d("148"),
                to: d("150"),
            }])
        );
        assert_eq!(
            plan(&p, &both, "", "148", &got("154")),
            Ok(vec![Step::Remove {
                kind: Tpsl::Tp,
                id: "d-1".into(),
                at: d("160"),
            }])
        );
        assert_eq!(
            plan(&p, &both, "160", "148", &got("154")),
            Err(("Nothing is changed.".into(), true))
        );
    }

    #[test]
    fn a_level_on_the_wrong_side_is_refused_and_one_not_the_desks_is_left() {
        let p = long("10", "152", "154");
        assert_eq!(
            plan(&p, &Levels::default(), "", "156", &got("154")),
            Err((
                "Stop-loss: A stop-loss for a long must be below the mark.".into(),
                true
            ))
        );
        let outside = Levels {
            tp: None,
            sl: Some(Standing {
                price: d("140"),
                id: None,
                whose: "placed outside galata".into(),
            }),
        };
        // Whatever is typed for it, it is not touched.
        assert_eq!(
            plan(&p, &outside, "", "", &got("154")),
            Err(("Nothing is changed.".into(), true))
        );
        assert_eq!(
            plan(&p, &outside, "", "150", &got("154")),
            Err(("Nothing is changed.".into(), true))
        );
    }

    #[test]
    fn the_estimate_is_what_the_whole_position_makes_or_loses() {
        let p = long("10", "152", "154");
        assert_eq!(estimate(&p, d("148")), "an estimated loss of $40.00");
        assert_eq!(estimate(&p, d("160")), "an estimated profit of $80.00");
    }
}
