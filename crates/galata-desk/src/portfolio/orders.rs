//! What the Portfolio section's account does for Markets: the order ticket
//! of an open environment, and the position and order actions Markets
//! reaches, each of which the environment's Portfolio section guards,
//! confirms and sends ([`ThroughPositions`]). Nothing here signs or reaches
//! a venue: an order goes to the environment's galata-markets.

use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use galata_desk_core::market::MarketId;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{App, FocusHandle, KeyDownEvent};

use super::*;

/// An environment's position actions, as the Markets position panel
/// reaches them: the environment's Portfolio section guards and sends
/// every one.
#[derive(Clone)]
#[allow(clippy::type_complexity)]
pub struct ThroughPositions {
    /// Why the position shown for a market cannot be acted on, as a
    /// heading and a sentence.
    pub blocked: Rc<dyn Fn(&MarketId, &App) -> Option<(String, String)>>,
    /// Whether an action is with galata-markets and not yet answered.
    pub acting: Rc<dyn Fn(&App) -> bool>,
    /// Open the close form for the position shown for a market.
    pub close: Rc<dyn Fn(&MarketId, &mut Window, &mut App)>,
    /// Open the take-profit and stop-loss form for the position shown for a
    /// market.
    pub tpsl: Rc<dyn Fn(&MarketId, &mut Window, &mut App)>,
    /// Whether a listed order can be cancelled: one of the desk's own, in an
    /// environment that answers.
    pub cancellable: Rc<dyn Fn(u64, &App) -> bool>,
    /// Open the confirmation that cancels one listed order.
    pub cancel: Rc<dyn Fn(u64, &mut Window, &mut App)>,
    /// Whether the desk has orders of its own in a market to cancel.
    pub market_cancellable: Rc<dyn Fn(&MarketId, &App) -> bool>,
    /// Open the confirmation that cancels the desk's own orders in a market.
    pub cancel_market: Rc<dyn Fn(&MarketId, &mut Window, &mut App)>,
}

/// An order the ticket sent that galata-markets has not yet answered.
pub(super) struct Pending;

/// What the last action came to.
pub(super) struct Report {
    pub(super) text: SharedString,
    /// What was not done, when only part was.
    pub(super) more: Option<SharedString>,
    pub(super) problem: bool,
}

pub struct Actions {
    /// The order ticket. It has a slot of its own, apart from the
    /// confirmations, so it can stay open in a docked panel while one of
    /// them is open over the screen.
    pub(super) ticket: Option<Box<super::ticket::Ticket>>,
    /// A ticket panel is docked in the Markets workspace: the ticket is drawn
    /// there, not over the screen.
    pub(super) ticket_docked: bool,
    /// How many ticket panels exist, and whether they are on screen.
    pub(super) ticket_panels: usize,
    pub(super) ticket_panels_shown: bool,
    /// Fetching what the ticket needs: its market, the account's limits in
    /// it, and its mid.
    pub(super) ticket_pricing: Option<Task<()>>,
    /// Where the environment's accounts are read from.
    pub(super) exec_client: Option<galata_desk_core::markets::Client>,
    /// The environment's execution accounts: `None` until read, or why
    /// they could not be.
    pub(super) exec: Option<Result<Vec<galata_desk_core::markets::ExecAccount>, String>>,
    pub(super) exec_read: Option<Task<()>>,
    /// What places an order through galata-markets, where a test or a
    /// screenshot run stands in for it.
    pub(super) placer: Option<super::ticket::Placer>,
    /// The open environment has stopped answering: nothing can be sent.
    pub(super) not_answering: bool,
    /// The open environment, as a confirmation names it.
    pub(super) environment: Option<String>,
    /// An environment's position actions, which its Portfolio section
    /// guards and sends.
    pub(super) through_positions: Option<ThroughPositions>,
    /// The strategies algos hold, each with its algo's name: an order by
    /// hand is never placed under one.
    pub(super) algo_strategies: Vec<(String, String)>,
    /// Each account's strategies, as galata-markets lists them.
    pub(super) account_strategies: std::collections::HashMap<(String, String), Vec<String>>,
    /// The strategies this desk placed under since it started, latest first.
    pub(super) used_strategies: Vec<String>,
    pub(super) pending: Option<Pending>,
    pub(super) report: Option<Report>,
    pub(super) task: Option<Task<()>>,
    pub(super) focus: FocusHandle,
    /// How many times the orders were asked for again after an action.
    pub(super) refreshes: usize,
}

impl Actions {
    pub fn new(cx: &mut Context<Portfolio>) -> Self {
        Self {
            ticket: None,
            ticket_docked: false,
            ticket_panels: 0,
            ticket_panels_shown: true,
            ticket_pricing: None,
            exec_client: None,
            exec: None,
            exec_read: None,
            placer: None,
            not_answering: false,
            environment: None,
            through_positions: None,
            algo_strategies: Vec::new(),
            account_strategies: Default::default(),
            used_strategies: Vec::new(),
            pending: None,
            report: None,
            task: None,
            focus: cx.focus_handle(),
            refreshes: 0,
        }
    }
}

impl Portfolio {
    /// Nothing is with galata-markets: another action can start.
    pub(super) fn can_act(&self) -> bool {
        self.actions.pending.is_none()
    }

    /// Markets' Cancel on one listed order: the Portfolio section's
    /// confirmation opens, for one of the desk's own.
    pub fn open_cancel(&mut self, oid: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(hooks) = self.actions.through_positions.clone()
            && (hooks.cancellable)(oid, cx)
        {
            (hooks.cancel)(oid, window, cx);
        }
    }

    /// Whether the listed order `oid` can be cancelled from Markets.
    pub fn order_cancellable(&self, oid: u64, cx: &App) -> bool {
        self.actions
            .through_positions
            .as_ref()
            .is_some_and(|hooks| (hooks.cancellable)(oid, cx))
    }

    /// Whether Cancel all can be used from Markets for `market`.
    pub fn market_cancellable(&self, market: &MarketId, cx: &App) -> bool {
        self.actions
            .through_positions
            .as_ref()
            .is_some_and(|hooks| (hooks.market_cancellable)(market, cx))
    }

    /// Markets' Cancel all for `market`: the Portfolio section's
    /// confirmation opens, on the desk's own orders there.
    pub fn open_cancel_market(
        &mut self,
        market: &MarketId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(hooks) = self.actions.through_positions.clone()
            && (hooks.market_cancellable)(market, cx)
        {
            (hooks.cancel_market)(market, window, cx);
        }
    }

    /// The open environment, for the ticket's confirmation to name.
    pub fn set_environment(&mut self, words: String) {
        self.actions.environment = Some(words);
    }

    /// How an environment's position actions are reached.
    pub fn set_through_positions(&mut self, hooks: ThroughPositions) {
        self.actions.through_positions = Some(hooks);
    }

    /// Whether the open environment is answering: while it is not, the
    /// ticket cannot send and no position action can be used.
    pub fn set_answering(&mut self, answering: bool, cx: &mut Context<Self>) {
        if self.actions.not_answering == answering {
            self.actions.not_answering = !answering;
            cx.notify();
        }
    }

    /// Why the position shown for `market` cannot be acted on, as a heading
    /// and a sentence. `None` while it can be.
    pub fn position_blocked(&self, market: &MarketId, cx: &App) -> Option<(String, String)> {
        if self.actions.not_answering {
            return Some((
                "The environment is not answering".into(),
                "Position actions cannot be used: The environment is not answering.".into(),
            ));
        }
        (self.actions.through_positions.as_ref()?.blocked)(market, cx)
    }

    /// Whether the position shown for `market` can be acted on now.
    pub fn can_act_on_position(&self, market: &MarketId, cx: &App) -> bool {
        self.position_blocked(market, cx).is_none()
            && self
                .actions
                .through_positions
                .as_ref()
                .is_some_and(|hooks| !(hooks.acting)(cx))
    }

    /// Mark the ticket's order as in progress, wait for galata-markets,
    /// report what it said, and reload the lists.
    pub(super) fn send_for<T: 'static>(
        &mut self,
        reply: Pin<Box<dyn Future<Output = T>>>,
        cx: &mut Context<Self>,
        report: impl FnOnce(T) -> Report + 'static,
    ) {
        self.actions.pending = Some(Pending);
        self.actions.report = None;
        self.rebuild_orders(cx);
        cx.notify();
        self.actions.task = Some(cx.spawn(async move |this, cx| {
            let answer = reply.await;
            let _ = this.update(cx, |this, cx| {
                this.actions.pending = None;
                let said = report(answer);
                this.actions.report = Some(said);
                // Whatever happened, the lists are asked for again now:
                // after a silence it is the only way to know.
                this.feed.after_action();
                this.actions.refreshes += 1;
                cx.notify();
            });
        }));
    }

    /// A dialog's panel over a dimmed screen. Escape backs out. A body
    /// taller than the window scrolls, and the buttons stay in view.
    pub(super) fn dialog_frame(
        &self,
        id: &'static str,
        title: String,
        body: AnyElement,
        buttons: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id("order-dialog-scrim")
            .occlude()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::hsla(0., 0., 0.03, 0.62))
            .p_4()
            .child(
                ui::panel()
                    .id(id)
                    .w(px(470.))
                    .max_w_full()
                    .max_h_full()
                    .px_5()
                    .py_4()
                    .gap_3()
                    .shadow_lg()
                    .track_focus(&self.actions.focus)
                    .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if event.keystroke.key == "escape" {
                            this.close_ticket(cx);
                        }
                    }))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .id("dialog-body")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(body),
                    )
                    .child(div().flex_shrink_0().child(buttons))
                    .test_support(),
            )
            .into_any_element()
    }
}

/// Rows of a name and its value, in a dialog.
pub(super) fn facts(rows: Vec<(&'static str, AnyElement)>) -> AnyElement {
    v_flex()
        .gap(px(7.))
        .children(rows.into_iter().map(|(name, value)| {
            h_flex()
                .gap_3()
                .items_start()
                .child(
                    div()
                        .w(px(92.))
                        .flex_shrink_0()
                        .text_color(Palette::muted())
                        .child(name),
                )
                .child(div().flex_1().min_w_0().child(value))
        }))
        .into_any_element()
}

pub(super) fn note(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_size(px(12.5))
        .text_color(Palette::muted())
        .child(text.into())
        .into_any_element()
}

/// A figure in the monospaced face.
pub(super) fn mono(text: impl Into<SharedString>) -> AnyElement {
    div()
        .font_family(MONO)
        .text_size(px(12.5))
        .child(text.into())
        .into_any_element()
}

/// What a form says about its values: what will be sent, or what to fix.
pub(super) fn message_line(id: &'static str, text: String, problem: bool) -> AnyElement {
    div()
        .id(id)
        .text_size(px(12.5))
        .text_color(if problem {
            Palette::amber_text()
        } else {
            Palette::text()
        })
        .child(text)
        .test_support()
        .into_any_element()
}

/// A labelled input.
pub(super) fn field(label: String, input: &Entity<InputState>) -> AnyElement {
    v_flex()
        .flex_1()
        .gap(px(4.))
        .child(ui::label(label))
        .child(Input::new(input))
        .into_any_element()
}

#[cfg(test)]
impl Portfolio {
    /// The last action's report: its text, what was not done, and whether it
    /// is a problem.
    pub fn orders_reported(&self) -> Option<(String, Option<String>, bool)> {
        self.actions.report.as_ref().map(|r| {
            (
                r.text.to_string(),
                r.more.as_ref().map(|m| m.to_string()),
                r.problem,
            )
        })
    }

    /// Whether the ticket is open over the screen.
    pub fn open_dialog(&self) -> Option<&'static str> {
        (self.actions.ticket.is_some() && !self.actions.ticket_docked).then_some("ticket")
    }
}
