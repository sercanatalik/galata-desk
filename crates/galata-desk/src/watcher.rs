//! The Watcher section: whether galata-watcher is alive, and what it alerts
//! on. Everything shown comes from the window's [`WatcherLink`]; every
//! change is saved through it, with the version it was based on.
//!
//! **The desk only edits and shows.** Nothing here evaluates an alert or
//! sends one. While the watcher can't be reached, the section shows what it
//! last read, marked stale, and offers no edits.

use galata_desk_core::format::{self as f};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::watcher::{
    AlertRow, Direction, WatcherConfig, WatcherError, WatcherSnapshot,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, Focusable, SharedString, Subscription, TestSupportExt, Window,
    div, px,
};

use crate::level_form::{LevelForm, LevelFormEvent};
use crate::theme::{MONO, Palette};
use crate::ui;
use crate::watcher_link::{STALLED_MS, WatcherLink, ago, now_ms};

/// The least width of the Alerts and Near liquidation cards: a switch's row
/// fits in it whole.
const PAIRED_WIDTH: f32 = 320.;

/// What the section says about liquidation alerts.
pub const LIQUIDATION_NOTE: &str = "Liquidation and near-liquidation alerts can't be switched off. Only the distance can be tuned, from 2% to 50%.";

/// What the section says when a move percentage is out of range.
pub const MOVE_RANGE: &str = "The move percentage is from 0.5% to 10%. Nothing was saved.";

/// A level being edited in place.
struct Editing {
    id: String,
    price: Entity<InputState>,
    note: Entity<InputState>,
    direction: Direction,
}

/// Where a market's mark is read from: galata-markets, through Markets.
pub type MarkSource = std::rc::Rc<dyn Fn(&str, &gpui_kit::App) -> Option<Decimal>>;

pub struct WatcherSection {
    link: Entity<WatcherLink>,
    add: Entity<LevelForm>,
    /// The add form is open ("Add a level…").
    adding: bool,
    /// Each level's market mark.
    marks: Option<MarkSource>,
    /// The held positions, each a near-liquidation row.
    held: Vec<galata_desk_core::model::PositionRow>,
    editing: Option<Editing>,
    near_liq: Entity<InputState>,
    move_pct: Entity<InputState>,
    /// The outcome of the last edit, and whether it is a problem.
    message: Option<(SharedString, bool)>,
    /// The alert history is listed only when asked for.
    show_history: bool,
    /// The book's risk limits as galata-markets' risk states them: name,
    /// state, figure and limit (`redesign-desk-watcher`).
    limits: Option<Vec<crate::risk_overview::LimitRow>>,
    _changes: [Subscription; 2],
}

impl WatcherSection {
    pub fn new(link: Entity<WatcherLink>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let add = cx.new(|cx| LevelForm::open("add-level", link.clone(), window, cx));
        let near_liq = cx.new(|cx| InputState::new(window, cx).placeholder("15"));
        let move_pct = cx.new(|cx| InputState::new(window, cx).placeholder("1"));
        let on_add = cx.subscribe(&add, |this, _, event, cx| {
            match event {
                LevelFormEvent::Saved => {
                    this.message = Some(("Level saved. It is armed.".into(), false));
                    this.adding = false;
                }
                LevelFormEvent::Cancelled => this.adding = false,
            }
            cx.notify();
        });
        let link_changes = cx.observe_in(&link, window, |this, link, window, cx| {
            this.on_snapshot(&link, window, cx);
            cx.notify();
        });
        let mut this = Self {
            link: link.clone(),
            add,
            adding: false,
            marks: None,
            held: Vec::new(),
            editing: None,
            near_liq,
            move_pct,
            message: None,
            show_history: false,
            limits: None,
            _changes: [on_add, link_changes],
        };
        this.on_snapshot(&link, window, cx);
        this
    }

    /// Keep the distance and move fields in step with the watcher while the
    /// user isn't changing them.
    fn on_snapshot(
        &mut self,
        link: &Entity<WatcherLink>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((near, step)) = link
            .read(cx)
            .snapshot()
            .config
            .config()
            .map(|c| (c.near_liquidation_pct, c.move_pct))
        else {
            return;
        };
        let near_liq = self.near_liq.clone();
        follow(&near_liq, near, window, cx);
        if let Some(step) = step {
            let move_pct = self.move_pct.clone();
            follow(&move_pct, step, window, cx);
        }
    }

    fn snapshot<'a>(&self, cx: &'a gpui_kit::App) -> &'a WatcherSnapshot {
        self.link.read(cx).snapshot()
    }

    /// Save `edit` and say how it went.
    fn save(
        &mut self,
        edit: impl FnOnce(&mut WatcherConfig) + Send + 'static,
        done: &'static str,
        cx: &mut Context<Self>,
    ) {
        if self.snapshot(cx).editable().is_none() {
            return;
        }
        let saving = self.link.update(cx, |link, cx| link.save(edit, cx));
        cx.spawn(async move |this, cx| {
            let outcome = saving.await;
            let _ = this.update(cx, |this, cx| {
                this.message = Some(match outcome {
                    Ok(_) => (done.into(), false),
                    Err(e) => (outcome_message(&e).into(), true),
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn delete(&mut self, id: String, cx: &mut Context<Self>) {
        self.save(
            move |c| c.levels.retain(|l| l.id.as_deref() != Some(id.as_str())),
            "Level deleted.",
            cx,
        );
    }

    fn rearm(&mut self, id: String, cx: &mut Context<Self>) {
        self.save(
            move |c| {
                if let Some(level) = c
                    .levels
                    .iter_mut()
                    .find(|l| l.id.as_deref() == Some(id.as_str()))
                {
                    level.rearm();
                }
            },
            "Level re-armed.",
            cx,
        );
    }

    fn start_edit(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(level) = self
            .snapshot(cx)
            .config
            .config()
            .and_then(|c| {
                c.levels
                    .iter()
                    .find(|l| l.id.as_deref() == Some(id.as_str()))
            })
            .cloned()
        else {
            return;
        };
        let price = cx.new(|cx| {
            InputState::new(window, cx).default_value(level.price.normalize().to_string())
        });
        let note = cx.new(|cx| {
            InputState::new(window, cx).default_value(level.note.clone().unwrap_or_default())
        });
        self.editing = Some(Editing {
            id,
            price,
            note,
            direction: level.direction,
        });
        cx.notify();
    }

    fn save_edit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else { return };
        let Some(price) = editing
            .price
            .read(cx)
            .value()
            .trim()
            .replace(',', "")
            .parse::<Decimal>()
            .ok()
            .filter(|p| *p > Decimal::ZERO)
        else {
            self.message = Some(("Enter a price above zero. Nothing was saved.".into(), true));
            cx.notify();
            return;
        };
        let note = Some(editing.note.read(cx).value().trim().to_string()).filter(|n| !n.is_empty());
        let (id, direction) = (editing.id.clone(), editing.direction);
        self.editing = None;
        self.save(
            move |c| {
                if let Some(level) = c
                    .levels
                    .iter_mut()
                    .find(|l| l.id.as_deref() == Some(id.as_str()))
                {
                    level.price = price;
                    level.direction = direction;
                    level.note = note;
                }
            },
            "Level saved.",
            cx,
        );
    }

    fn set_stop_alerts(&mut self, on: bool, cx: &mut Context<Self>) {
        let done = if on {
            "Stop alerts on."
        } else {
            "Stop alerts off."
        };
        self.save(move |c| c.stop_alerts = on, done, cx);
    }

    fn set_pnl_summary(&mut self, on: bool, cx: &mut Context<Self>) {
        let done = if on {
            "PnL summary on."
        } else {
            "PnL summary off."
        };
        self.save(move |c| c.pnl_summary = Some(on), done, cx);
    }

    fn set_market_update(&mut self, on: bool, cx: &mut Context<Self>) {
        let done = if on {
            "Market update on."
        } else {
            "Market update off."
        };
        self.save(move |c| c.market_update = Some(on), done, cx);
    }

    fn set_move_alerts(&mut self, on: bool, cx: &mut Context<Self>) {
        let done = if on {
            "Move alerts on."
        } else {
            "Move alerts off."
        };
        self.save(move |c| c.move_alerts = Some(on), done, cx);
    }

    fn save_move_pct(&mut self, cx: &mut Context<Self>) {
        let text = self
            .move_pct
            .read(cx)
            .value()
            .trim()
            .trim_end_matches('%')
            .to_string();
        let Some(pct) = text
            .parse::<Decimal>()
            .ok()
            .filter(|p| *p >= Decimal::new(5, 1) && *p <= Decimal::TEN)
        else {
            self.message = Some((MOVE_RANGE.into(), true));
            cx.notify();
            return;
        };
        self.save(
            move |c| c.move_pct = Some(pct),
            "Move percentage saved.",
            cx,
        );
    }

    fn save_near_liq(&mut self, cx: &mut Context<Self>) {
        let text = self
            .near_liq
            .read(cx)
            .value()
            .trim()
            .trim_end_matches('%')
            .to_string();
        let Some(pct) = text
            .parse::<Decimal>()
            .ok()
            .filter(|p| *p >= Decimal::TWO && *p <= Decimal::new(50, 0))
        else {
            self.message = Some((
                "The distance is from 2% to 50%. Nothing was saved.".into(),
                true,
            ));
            cx.notify();
            return;
        };
        self.save(move |c| c.near_liquidation_pct = pct, "Distance saved.", cx);
    }

    /// The health line: a short state and whether it needs attention.
    fn health_state(&self, now: u64, cx: &gpui_kit::App) -> (String, bool) {
        match self.snapshot(cx).health.as_ref().and_then(|h| h.last_ok_ms) {
            None => ("The watcher has not checked the account yet.".into(), true),
            Some(t) if now.saturating_sub(t) > STALLED_MS => (
                format!(
                    "The watcher has not checked the account since {}.",
                    ago(now, t)
                ),
                true,
            ),
            Some(_) => ("Checking normally".into(), false),
        }
    }

    /// The stale banner, while the watcher can't be read.
    fn stale_banner(&self, now: u64, cx: &gpui_kit::App) -> Option<String> {
        let s = self.snapshot(cx);
        let problem = s.problem?;
        Some(match s.reached_ms {
            Some(t) => format!(
                "{} Showing what was read {}. Edits are off until it answers.",
                problem.message(),
                ago(now, t)
            ),
            None => format!("{} Nothing has been read from it yet.", problem.message()),
        })
    }

    /// The watcher's health on one line, with the button that shows the
    /// alert history.
    fn health_line(&self, now: u64, cx: &mut Context<Self>) -> AnyElement {
        let s = self.snapshot(cx);
        let (state, attention) = self.health_state(now, cx);
        let colour = if attention {
            Palette::amber()
        } else {
            Palette::gain()
        };
        let config = s.config.config();
        let health = s.health.clone();
        let sent = s.alerts.len();
        let part = |text: String| div().text_color(Palette::muted()).child(text);
        let dot = || div().text_color(Palette::line()).child("\u{b7}");
        let last_check = health
            .as_ref()
            .and_then(|h| h.last_ok_ms)
            .map(|t| format!("last check {}", ago(now, t)))
            .unwrap_or_else(|| "never checked".into());
        let watching = config
            .map(|c| {
                format!(
                    "{} \u{b7} {}",
                    c.watched(),
                    c.network.label().to_lowercase()
                )
            })
            .unwrap_or_else(|| "not configured".into());
        let error = match health.as_ref().and_then(|h| h.last_error.clone()) {
            Some(e) => match health.as_ref().and_then(|h| h.last_error_ms) {
                Some(t) => format!("last error {e} ({})", ago(now, t)),
                None => format!("last error {e}"),
            },
            None => "no errors".into(),
        };
        let label = if self.show_history {
            "Hide alert history".to_string()
        } else {
            format!("Alert history ({sent})")
        };
        ui::panel()
            .id("watcher-health-line")
            .border_color(if attention || s.problem.is_some() {
                Palette::amber().opacity(0.5)
            } else {
                Palette::line()
            })
            .px_4()
            .py_2()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .items_center()
                    .text_size(px(12.5))
                    .child(
                        div()
                            .id("watcher-health")
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(colour)
                            .child(state)
                            .test_support(),
                    )
                    .child(dot())
                    .child(part(last_check))
                    .child(dot())
                    .child(div().font_family(MONO).child(watching))
                    .when_some(config, |d, c| {
                        d.child(dot()).child(part(format!("config v{}", c.version)))
                    })
                    .child(dot())
                    .child(part(error))
                    .child(div().flex_1())
                    .child(Button::new("alert-history").small().label(label).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.show_history = !this.show_history;
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    fn levels_panel(&self, editable: bool, cx: &mut Context<Self>) -> AnyElement {
        let levels = self
            .snapshot(cx)
            .config
            .config()
            .map(|c| c.levels.clone())
            .unwrap_or_default();
        let liquidation = self.liquidation_rows_panel(cx);
        // "Add a level…" opens the add form; nothing is saved until it is.
        let add = match self.adding {
            true => div().pb_2().child(self.add.clone()).into_any_element(),
            false => div()
                .pb_2()
                .child(
                    Button::new("add-level-open")
                        .small()
                        .outline()
                        .label("Add a level\u{2026}")
                        .disabled(!editable)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.adding = true;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        };
        let rows = levels.into_iter().enumerate().map(|(ix, level)| {
            let id = level.id.clone().unwrap_or_default();
            let editing = self.editing.as_ref().filter(|e| e.id == id);
            let state = div()
                .text_color(if level.fired().is_some() {
                    Palette::muted()
                } else {
                    Palette::amber()
                })
                .child(self.level_state(&level, cx));
            let row = h_flex()
                .id(("level-row", ix))
                .gap_3()
                .py(px(6.))
                .border_b_1()
                .border_color(Palette::line())
                .child(
                    div()
                        .w(px(110.))
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .child(level.market.clone()),
                );
            let row = match editing {
                Some(e) => {
                    let dir = |d: Direction, cx: &mut Context<Self>| {
                        let b = Button::new(SharedString::from(format!("edit-{}", d.label())))
                            .small()
                            .label(d.label());
                        let b = if e.direction == d {
                            b.primary()
                        } else {
                            b.ghost()
                        };
                        b.on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(e) = &mut this.editing {
                                e.direction = d;
                            }
                            cx.notify();
                        }))
                    };
                    row.child(div().w(px(110.)).child(Input::new(&e.price).small()))
                        .child(dir(Direction::Above, cx))
                        .child(dir(Direction::Below, cx))
                        .child(div().flex_1().child(Input::new(&e.note).small()))
                        .child(
                            Button::new("edit-save")
                                .small()
                                .primary()
                                .label("Save")
                                .disabled(!editable)
                                .on_click(cx.listener(|this, _, _, cx| this.save_edit(cx))),
                        )
                        .child(Button::new("edit-cancel").small().label("Cancel").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.editing = None;
                                cx.notify();
                            }),
                        ))
                }
                None => {
                    let (id_edit, id_delete, id_rearm) = (id.clone(), id.clone(), id.clone());
                    let fired = level.fired().is_some();
                    row.child(
                        div()
                            .w(px(110.))
                            .font_family(MONO)
                            .child(f::price(level.price)),
                    )
                    .child(div().w(px(60.)).child(level.direction.label()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(Palette::muted())
                            .child(level.note.clone().unwrap_or_default()),
                    )
                    .child(div().w(px(230.)).text_size(px(12.5)).child(state))
                    .when(fired, |d| {
                        d.child(
                            Button::new(("level-rearm", ix))
                                .small()
                                .label("Re-arm")
                                .disabled(!editable)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.rearm(id_rearm.clone(), cx)
                                })),
                        )
                    })
                    .child(
                        Button::new(("level-edit", ix))
                            .small()
                            .ghost()
                            .label("Edit")
                            .disabled(!editable)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.start_edit(id_edit.clone(), window, cx)
                            })),
                    )
                    .child(
                        Button::new(("level-delete", ix))
                            .small()
                            .ghost()
                            .label("Delete")
                            .disabled(!editable)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.delete(id_delete.clone(), cx)
                            })),
                    )
                }
            };
            row.into_any_element()
        });
        ui::panel()
            .px_5()
            .py_4()
            .gap_2()
            .child(heading("CALL LEVELS"))
            .child(ui::label(
                "Each fires once when the price crosses it, judged on the minute's high and low, then waits to be re-armed. Armed levels are drawn on the Markets chart.",
            ))
            .child(add)
            .children(rows)
            .child(liquidation)
            .into_any_element()
    }

    fn stops_panel(&self, editable: bool, cx: &mut Context<Self>) -> AnyElement {
        let on = self.stop_alerts_on(cx);
        let summary = self.pnl_summary_on(cx);
        let update = self.market_update_on(cx);
        let moves = self.move_alerts_on(cx);
        let mut about =
            "An alert each time a take-profit or stop-loss order fills, on every ticker"
                .to_string();
        about.push_str(match (summary.is_some(), update.is_some()) {
            (true, true) => {
                ", a PnL summary every half hour and the watchlist's prices every 15 minutes, from 07:00 to 23:00."
            }
            (true, false) => ", and a PnL summary every half hour from 07:00 to 22:30.",
            (false, true) => {
                ", and the watchlist's prices every 15 minutes from 07:00 to 22:45."
            }
            (false, false) => ".",
        });
        if moves.is_some() {
            about.push_str(" And day and night, each time a watched market moves the set percentage from the price it was last alerted at.");
        }
        ui::panel()
            .id("alerts-panel")
            .px_5()
            .py_4()
            .gap_2()
            .child(heading("ALERTS"))
            .child(ui::label(about))
            .child(
                h_flex()
                    .gap_3()
                    .py(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child("Take-profit and stop-loss fills"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(Palette::muted())
                            .child(if on { "on" } else { "off" }),
                    )
                    .child(
                        Switch::new("stop-alerts")
                            .checked(on)
                            .disabled(!editable)
                            .accessibility_label("Take-profit and stop-loss alerts")
                            .on_click(
                                cx.listener(|this, on: &bool, _, cx| this.set_stop_alerts(*on, cx)),
                            ),
                    ),
            )
            .children(summary.map(|on| {
                h_flex()
                    .gap_3()
                    .py(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child("PnL summary every half hour"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(Palette::muted())
                            .child(if on { "on" } else { "off" }),
                    )
                    .child(
                        Switch::new("pnl-summary")
                            .checked(on)
                            .disabled(!editable)
                            .accessibility_label("PnL summary every half hour")
                            .on_click(
                                cx.listener(|this, on: &bool, _, cx| this.set_pnl_summary(*on, cx)),
                            ),
                    )
            }))
            .children(update.map(|on| {
                h_flex()
                    .gap_3()
                    .py(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child("Market update every 15 minutes"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(Palette::muted())
                            .child(if on { "on" } else { "off" }),
                    )
                    .child(
                        Switch::new("market-update")
                            .checked(on)
                            .disabled(!editable)
                            .accessibility_label("Market update every 15 minutes")
                            .on_click(cx.listener(|this, on: &bool, _, cx| {
                                this.set_market_update(*on, cx)
                            })),
                    )
            }))
            .children(moves.map(|on| {
                h_flex()
                    .gap_3()
                    .py(px(4.))
                    .child(div().flex_1().min_w_0().child("Move alerts at"))
                    .child(div().w(px(56.)).child(Input::new(&self.move_pct).small()))
                    .child("%")
                    .child(
                        Button::new("move-pct-save")
                            .small()
                            .label("Save")
                            .disabled(!editable)
                            .on_click(cx.listener(|this, _, _, cx| this.save_move_pct(cx))),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(Palette::muted())
                            .child(if on { "on" } else { "off" }),
                    )
                    .child(
                        Switch::new("move-alerts")
                            .checked(on)
                            .disabled(!editable)
                            .accessibility_label("Move alerts")
                            .on_click(
                                cx.listener(|this, on: &bool, _, cx| this.set_move_alerts(*on, cx)),
                            ),
                    )
            }))
            .test_support()
            .into_any_element()
    }

    /// The move alerts switch's state, when the watcher reports the setting.
    fn move_alerts_on(&self, cx: &gpui_kit::App) -> Option<bool> {
        self.snapshot(cx)
            .config
            .config()
            .and_then(|c| c.move_alerts)
    }

    /// The market update switch's state, when the watcher reports the
    /// setting: the watchlist's last prices and 24-hour changes, on Telegram.
    fn market_update_on(&self, cx: &gpui_kit::App) -> Option<bool> {
        self.snapshot(cx)
            .config
            .config()
            .and_then(|c| c.market_update)
    }

    /// The PnL summary switch's state, when the watcher reports the setting.
    fn pnl_summary_on(&self, cx: &gpui_kit::App) -> Option<bool> {
        self.snapshot(cx)
            .config
            .config()
            .and_then(|c| c.pnl_summary)
    }

    /// The switch's state: the watcher's, or on before it has been read.
    fn stop_alerts_on(&self, cx: &gpui_kit::App) -> bool {
        self.snapshot(cx)
            .config
            .config()
            .is_none_or(|c| c.stop_alerts)
    }

    fn liquidation_panel(&self, editable: bool, cx: &mut Context<Self>) -> AnyElement {
        ui::panel()
            .px_5()
            .py_4()
            .gap_2()
            .child(heading("NEAR LIQUIDATION"))
            .child(
                h_flex()
                    .gap_3()
                    .child("Alert within")
                    .child(div().w(px(70.)).child(Input::new(&self.near_liq).small()))
                    .child("%")
                    .child(
                        Button::new("near-liq-save")
                            .small()
                            .label("Save")
                            .disabled(!editable)
                            .on_click(cx.listener(|this, _, _, cx| this.save_near_liq(cx))),
                    ),
            )
            .child(ui::label(LIQUIDATION_NOTE))
            .into_any_element()
    }

    fn history_panel(&self, now: u64, cx: &mut Context<Self>) -> AnyElement {
        let alerts = self.snapshot(cx).alerts.clone();
        let empty = alerts.is_empty();
        let rows = alerts
            .into_iter()
            .take(50)
            .enumerate()
            .map(|(ix, a)| alert_row(ix, &a, now));
        ui::panel()
            .id("alert-history-list")
            .px_5()
            .py_3()
            .gap_1()
            .when(empty, |d| d.child(ui::label("Nothing sent yet.")))
            .children(rows)
            .test_support()
            .into_any_element()
    }
}

/// Show the watcher's `value` in `input`, unless the user is typing there.
fn follow(input: &Entity<InputState>, value: Decimal, window: &mut Window, cx: &mut gpui_kit::App) {
    let text = value.normalize().to_string();
    let focused = input.read(cx).focus_handle(cx).is_focused(window);
    if !focused && input.read(cx).value() != text.as_str() {
        input.update(cx, |i, cx| i.set_value(text, window, cx));
    }
}

fn heading(text: &'static str) -> gpui_kit::Div {
    div()
        .text_size(px(12.))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .text_color(Palette::muted())
        .child(text)
}

fn alert_row(ix: usize, a: &AlertRow, _now: u64) -> AnyElement {
    let tag = |text: &'static str, colour: gpui_kit::Hsla| {
        div()
            .px(px(6.))
            .rounded(px(4.))
            .text_size(px(11.))
            .font_family(MONO)
            .text_color(colour)
            .bg(colour.opacity(0.12))
            .child(text)
    };
    h_flex()
        .id(("alert", ix))
        .gap_3()
        .py(px(5.))
        .border_b_1()
        .border_color(Palette::line())
        .child(
            div()
                .w(px(90.))
                .flex_shrink_0()
                .font_family(MONO)
                .text_size(px(11.5))
                .text_color(Palette::muted())
                .child(clock(a.event_ms)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(12.5))
                .child(a.text.clone()),
        )
        .when(a.late, |d| {
            d.child(
                tag("late", Palette::amber())
                    .id(("alert-late", ix))
                    .test_support(),
            )
        })
        .child(if a.delivered {
            tag("delivered", Palette::gain())
                .id(("alert-delivered", ix))
                .test_support()
        } else {
            tag("not delivered", Palette::loss())
                .id(("alert-undelivered", ix))
                .test_support()
        })
        .test_support()
        .into_any_element()
}

/// A time as the user's clock shows it: `03:12` today, `19 Nov 03:12`
/// before.
pub fn clock(ms: u64) -> String {
    use chrono::{Local, TimeZone};
    let Some(at) = Local.timestamp_millis_opt(ms as i64).single() else {
        return String::new();
    };
    if at.date_naive() == Local::now().date_naive() {
        at.format("%H:%M").to_string()
    } else {
        at.format("%-d %b %H:%M").to_string()
    }
}

/// What to tell the user when the watcher didn't save an edit.
pub fn outcome_message(e: &WatcherError) -> String {
    match e {
        WatcherError::Changed { .. } => {
            "Not saved: the configuration changed elsewhere. The newer one is shown; make the change again if you still want it.".into()
        }
        WatcherError::Refused { problems } => format!("Not saved. The watcher found: {}", problems.join("; ")),
        other => format!("Not saved. {other}"),
    }
}

impl gpui_kit::Render for WatcherSection {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = now_ms();
        let editable = self.snapshot(cx).editable().is_some();
        let banner = self.stale_banner(now, cx);
        div()
            .id("watcher-section")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .p_5()
                    .gap_4()
                    .when_some(banner, |d, text| d.child(ui::notice(text)))
                    .children(self.message.clone().map(|(text, problem)| {
                        div()
                            .id("watcher-message")
                            .text_size(px(12.5))
                            .text_color(if problem {
                                Palette::loss()
                            } else {
                                Palette::muted()
                            })
                            .child(text)
                    }))
                    .child(self.levels_panel(editable, cx))
                    .child(self.limits_panel(now, cx))
                    .child(
                        h_flex()
                            .gap_4()
                            .items_start()
                            // Side by side where each has room for its
                            // controls, else one above the other.
                            .flex_wrap()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(PAIRED_WIDTH))
                                    .child(self.stops_panel(editable, cx)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(PAIRED_WIDTH))
                                    .child(self.liquidation_panel(editable, cx)),
                            ),
                    )
                    .child(self.health_line(now, cx))
                    .when(self.show_history, |d| d.child(self.history_panel(now, cx))),
            )
            .test_support()
    }
}

/// How long a watcher's read of the limits stays its word that it reads
/// them.
const LIMITS_READ_STALE_MS: u64 = 30 * 60 * 1000;

impl WatcherSection {
    /// The book's risk limits, from the open environment's risk.
    pub fn set_limits(
        &mut self,
        limits: Option<Vec<crate::risk_overview::LimitRow>>,
        cx: &mut Context<Self>,
    ) {
        if self.limits != limits {
            self.limits = limits;
            cx.notify();
        }
    }

    /// One whole-book row per risk limit: alert when it is crossed, its
    /// state (close from 85%), and whether the watcher reads the limits.
    pub fn limit_rows(&self, now_ms: u64, cx: &gpui_kit::App) -> Vec<String> {
        let reading = self
            .snapshot(cx)
            .health
            .as_ref()
            .and_then(|h| h.limits.as_ref())
            .map(|l| l.reading(now_ms, LIMITS_READ_STALE_MS));
        let reads = match reading {
            Some(true) => "the watcher reads the limits",
            Some(false) => "the watcher is not reading the limits",
            None => "whether the watcher reads the limits is unknown",
        };
        let Some(limits) = &self.limits else {
            return vec![format!(
                "Whole book: the risk limits are being read; {reads}"
            )];
        };
        if limits.is_empty() {
            return vec![format!("Whole book: no risk limit is stated; {reads}")];
        }
        limits
            .iter()
            .map(|(name, state, figure, limit)| {
                let state = match (state.as_str(), figure, limit) {
                    ("within", Some(f), Some(l)) if *l > 0.0 && f / l * 100.0 >= crate::risk_overview::CLOSE_PCT => {
                        format!("close, {:.0}% of the limit", f / l * 100.0)
                    }
                    ("within", _, _) => "within".to_string(),
                    ("breached", _, _) => "breached".to_string(),
                    ("not_set", _, _) => "not set".to_string(),
                    (other, _, _) => other.replace('_', " "),
                };
                format!("Whole book \u{00B7} {name} \u{00B7} alert when the limit is crossed \u{00B7} {state} \u{00B7} {reads}")
            })
            .collect()
    }

    fn limits_panel(&self, now_ms: u64, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.limit_rows(now_ms, cx);
        v_flex()
            .id("watcher-limits")
            .gap_1()
            .aria_label(rows.join(". "))
            .child(heading("RISK LIMITS"))
            .children(rows.into_iter().map(|r| ui::label(SharedString::from(r))))
            .test_support()
            .into_any_element()
    }
}

#[cfg(test)]
impl WatcherSection {
    pub fn history_shown(&self) -> bool {
        self.show_history
    }

    pub fn add_form(&self) -> Entity<LevelForm> {
        self.add.clone()
    }

    pub fn message(&self) -> Option<(String, bool)> {
        self.message.as_ref().map(|(t, p)| (t.to_string(), *p))
    }

    pub fn health_text(&self, cx: &gpui_kit::App) -> (String, bool) {
        self.health_state(now_ms(), cx)
    }

    pub fn banner(&self, cx: &gpui_kit::App) -> Option<String> {
        self.stale_banner(now_ms(), cx)
    }

    pub fn stop_alerts_shown(&self, cx: &gpui_kit::App) -> bool {
        self.stop_alerts_on(cx)
    }

    /// The PnL summary switch as drawn: `None` when it is not shown.
    pub fn pnl_summary_shown(&self, cx: &gpui_kit::App) -> Option<bool> {
        self.pnl_summary_on(cx)
    }

    /// The market update switch as drawn: `None` when it is not shown.
    pub fn market_update_shown(&self, cx: &gpui_kit::App) -> Option<bool> {
        self.market_update_on(cx)
    }

    /// The move alerts switch as drawn: `None` when it is not shown.
    pub fn move_alerts_shown(&self, cx: &gpui_kit::App) -> Option<bool> {
        self.move_alerts_on(cx)
    }

    pub fn move_pct_text(&self, cx: &gpui_kit::App) -> String {
        self.move_pct.read(cx).value().to_string()
    }

    pub fn set_move_pct_text(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.move_pct
            .update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
    }

    pub fn set_near_liq_text(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.near_liq
            .update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
    }

    pub fn set_edit_text(
        &self,
        price: &str,
        note: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(e) = &self.editing {
            e.price
                .update(cx, |i, cx| i.set_value(price.to_string(), window, cx));
            e.note
                .update(cx, |i, cx| i.set_value(note.to_string(), window, cx));
        }
    }
}

impl WatcherSection {
    /// Where each level's market mark is read from.
    pub fn set_mark_source(&mut self, marks: MarkSource) {
        self.marks = Some(marks);
    }

    /// The held positions, for their near-liquidation rows.
    pub fn set_held(
        &mut self,
        held: Vec<galata_desk_core::model::PositionRow>,
        cx: &mut Context<Self>,
    ) {
        if self.held != held {
            self.held = held;
            cx.notify();
        }
    }

    fn mark(&self, market: &str, cx: &gpui_kit::App) -> Option<Decimal> {
        self.marks.as_ref().and_then(|marks| marks(market, cx))
    }

    /// A level's state: fired with its time, or the market's mark and how
    /// far it is from the level, as a share of the mark to one decimal.
    fn level_state(&self, level: &galata_desk_core::watcher::Level, cx: &gpui_kit::App) -> String {
        if let Some(t) = level.fired() {
            return format!("fired {}", clock(t));
        }
        match self.mark(&level.market, cx).filter(|m| !m.is_zero()) {
            Some(mark) => format!(
                "mark {} \u{b7} waiting, {:.1}% away",
                f::price(mark),
                ((level.price - mark).abs() / mark * Decimal::from(100)).round_dp(1)
            ),
            None => "mark unknown".to_string(),
        }
    }

    /// Each call level as listed: market, alert, level and state, for tests.
    #[cfg(test)]
    pub fn level_rows(&self, cx: &gpui_kit::App) -> Vec<String> {
        self.snapshot(cx)
            .config
            .config()
            .map(|c| c.levels.clone())
            .unwrap_or_default()
            .iter()
            .map(|level| {
                format!(
                    "{} \u{b7} {} {} \u{b7} {}",
                    level.market,
                    level.direction.label(),
                    f::price(level.price),
                    self.level_state(level, cx)
                )
            })
            .collect()
    }

    /// One row per held position: near liquidation within the watcher's
    /// distance, its mark, and clear or near with how far it is. No edit:
    /// the distance is set in the Near liquidation panel.
    pub fn liquidation_rows(&self, cx: &gpui_kit::App) -> Vec<(String, bool)> {
        let within = self
            .snapshot(cx)
            .config
            .config()
            .map(|c| c.near_liquidation_pct);
        let within_words = within
            .map(|w| format!("within {}%", w.normalize()))
            .unwrap_or_else(|| "within the watcher's distance".into());
        self.held
            .iter()
            .filter(|p| !p.size.is_zero())
            .map(|p| {
                let account = p
                    .account
                    .as_ref()
                    .map(|a| format!(" \u{b7} {}", a.label()))
                    .unwrap_or_default();
                let mark = p.mark.filter(|m| !m.is_zero());
                let (state, near) = match (mark, p.liquidation) {
                    (_, None) => ("clear, no liquidation price".to_string(), false),
                    (None, Some(_)) => ("mark unknown".to_string(), false),
                    (Some(mark), Some(liq)) => {
                        let away = ((mark - liq).abs() / mark * Decimal::from(100)).round_dp(1);
                        match within {
                            Some(w) if away <= w => (format!("near, {away:.1}% away"), true),
                            _ => ("clear".to_string(), false),
                        }
                    }
                };
                (
                    format!(
                        "{}{account} \u{b7} near liquidation, {within_words} \u{b7} mark {} \u{b7} {state}",
                        p.market,
                        mark.map(f::price).unwrap_or_else(|| "unknown".into())
                    ),
                    near,
                )
            })
            .collect()
    }

    fn liquidation_rows_panel(&self, cx: &gpui_kit::App) -> AnyElement {
        let rows = self.liquidation_rows(cx);
        v_flex()
            .id("near-liquidation-rows")
            .pt_2()
            .children(rows.into_iter().enumerate().map(|(ix, (text, near))| {
                h_flex()
                    .id(("liq-row", ix))
                    .gap_2()
                    .py(px(5.))
                    .border_b_1()
                    .border_color(Palette::line())
                    .text_size(px(12.5))
                    .text_color(if near {
                        Palette::amber_text()
                    } else {
                        Palette::muted()
                    })
                    .when(near, |d| d.child("\u{25B2}"))
                    .child(SharedString::from(text.clone()))
                    .aria_label(SharedString::from(text))
                    .test_support()
            }))
            .test_support()
            .into_any_element()
    }
}
