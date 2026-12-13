//! **The Limits and Params tabs** of an algo's detail (`add-algo-params`).
//!
//! ```text
//!   [Overview] [Limits] [Params]
//!
//!   Limits   defaults and gross, then each class of the scope with its
//!            figures (its own, or the default) and each instrument's
//!            holding against its cap; at 85% or more it needs attention.
//!   Params   whatever the algo's runner declared, by group: its value in
//!            use, default, allowed values, how it is set, when it applies
//!            and which way is riskier. The tab knows no param by name.
//! ```
//!
//! **An edit says what it will do before it is sent**: applies now, at the
//! next start, needs the algo disabled, or is not allowed. Review confirms
//! what may go now; what needs the algo disabled is offered next, as one
//! sequence: disable, change, and enable again where chosen.

use std::collections::BTreeMap;

use galata_desk_core::algos::format as f;
use galata_desk_core::markets::Algo;
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::tuning::{
    self, Effect, LimitField, LimitsDraft, ParamField, ParamSpec, ParamsDraft, ParamsStatus,
};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, Hsla, SharedString, TestSupportExt, Window, div, px,
};
use serde_json::Value;

use super::{Algos, Dialog, Drawn, Write};
use crate::dialog;
use crate::theme::{MONO, Palette};
use crate::ui;

/// The detail's tabs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Tab {
    /// Holdings and resting orders (`redesign-desk-algos`).
    #[default]
    Now,
    Trades,
    Limits,
    Params,
    Changes,
}

impl Tab {
    fn name(self) -> &'static str {
        match self {
            Tab::Now => "Now",
            Tab::Trades => "Past trades",
            Tab::Changes => "Changes",
            Tab::Limits => "Limits",
            Tab::Params => "Params",
        }
    }
}

/// One field being edited: what it was when editing began, and its input
/// (for a number) or its chosen value (for on/off or a choice).
pub struct Field {
    /// The text it started from; empty for a default.
    pub was: String,
    pub input: Option<Entity<InputState>>,
    pub chosen: Option<String>,
}

/// An edit in progress, of one algo's limits or params.
pub struct Editing {
    pub name: String,
    pub tab: Tab,
    pub limits: BTreeMap<LimitField, Field>,
    pub params: BTreeMap<ParamField, Field>,
}

/// A limit's key for an element id and a test.
pub fn limit_key(field: &LimitField) -> String {
    format!(
        "limit-{}-{}",
        field.0.as_deref().unwrap_or("default"),
        field.1
    )
}

/// A param's key for an element id and a test.
pub fn param_key(field: &ParamField) -> String {
    format!("param-{}-{}", field.0, field.1.as_deref().unwrap_or("algo"))
}

fn id(text: String) -> ElementId {
    ElementId::Name(SharedString::from(text))
}

fn tone(effect: &Effect) -> Hsla {
    match effect {
        Effect::NeedsDisabled => Palette::amber_text(),
        Effect::NotAllowed(_) => Palette::rose(),
        _ => Palette::muted(),
    }
}

fn usd(text: Option<&str>) -> String {
    text.map(|t| f::usd(t, false))
        .unwrap_or_else(|| "none".into())
}

fn cell(text: impl Into<SharedString>, width: f32) -> gpui_kit::Div {
    div()
        .w(px(width))
        .flex_shrink_0()
        .font_family(MONO)
        .text_size(px(12.5))
        .child(text.into())
}

fn head(text: &'static str, width: f32) -> gpui_kit::Div {
    div()
        .w(px(width))
        .flex_shrink_0()
        .text_size(px(11.5))
        .text_color(Palette::faint())
        .child(text)
}

/// The params an algo's status serves, where it serves any.
fn params_status(algo: &Algo) -> Option<&ParamsStatus> {
    algo.status.as_ref()?.params.as_ref()
}

/// The keys a param is shown under: the algo's, each class of the scope, or
/// each instrument.
fn keys_of(spec: &ParamSpec, algo: &Algo) -> Vec<Option<String>> {
    match spec.per.as_str() {
        "class" => {
            let mut classes: Vec<String> =
                algo.scope.iter().filter_map(|e| e.class.clone()).collect();
            classes.sort();
            classes.dedup();
            classes.into_iter().map(Some).collect()
        }
        "instrument" => algo
            .scope
            .iter()
            .map(|e| Some(format!("{}:{}", e.venue, e.ticker)))
            .collect(),
        _ => vec![None],
    }
}

/// A stored value as text an input starts from: what was typed for it.
fn raw(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        other => other.to_string(),
    }
}

impl Algos {
    // ---- the tab bar ---------------------------------------------------------

    pub(super) fn tab_bar(&self, drawn: &mut Drawn, cx: &mut Context<Self>) -> AnyElement {
        drawn.tab = self.tab.name().to_string();
        let tab = |t: Tab, ident: &'static str| {
            let on = self.tab == t;
            Button::new(ident)
                .small()
                .label(t.name())
                .when(on, |b| b.outline())
                .when(!on, |b| b.ghost())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.tab = t;
                    cx.notify();
                }))
        };
        h_flex()
            .id("detail-tabs")
            .gap_1()
            .pb_1()
            .border_b_1()
            .border_color(Palette::rule())
            .child(tab(Tab::Now, "tab-now"))
            .child(tab(Tab::Trades, "tab-trades"))
            .child(tab(Tab::Limits, "tab-limits"))
            .child(tab(Tab::Params, "tab-params"))
            .child(tab(Tab::Changes, "tab-changes"))
            .test_support()
            .into_any_element()
    }

    fn editing_here(&self, algo: &Algo, tab: Tab) -> Option<&Editing> {
        self.editing
            .as_ref()
            .filter(|e| e.name == algo.name && e.tab == tab)
    }

    /// The Edit, Review and Discard buttons of a tab.
    fn edit_buttons(
        &self,
        algo: &Algo,
        tab: Tab,
        blocked: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.editing_here(algo, tab).is_some() {
            return h_flex()
                .gap_2()
                .child(
                    Button::new("edit-discard")
                        .small()
                        .outline()
                        .label("Discard")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.editing = None;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("edit-review")
                        .small()
                        .primary()
                        .label("Review changes")
                        .disabled(blocked || self.pending.is_some())
                        .on_click(cx.listener(|this, _, window, cx| this.review(window, cx))),
                )
                .into_any_element();
        }
        let (ident, label): (&'static str, &'static str) = match tab {
            Tab::Limits => ("edit-limits", "Edit limits"),
            _ => ("edit-params", "Edit params"),
        };
        let unavailable = tab == Tab::Params
            && params_status(algo)
                .and_then(|p| p.declared.as_ref())
                .is_none_or(|d| d.is_empty());
        Button::new(ident)
            .small()
            .primary()
            .label(label)
            .disabled(unavailable || self.pending.is_some())
            .on_click(cx.listener(move |this, _, window, cx| this.start_editing(tab, window, cx)))
            .into_any_element()
    }

    /// **Begin an edit** of the chosen algo's limits or params, each field
    /// starting from what the record holds.
    pub fn start_editing(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let Some(algo) = self.algo().cloned() else {
            return;
        };
        let input =
            |text: &str, placeholder: String, window: &mut Window, cx: &mut Context<Self>| {
                let text = text.to_string();
                cx.new(|cx| {
                    let mut state = InputState::new(window, cx).placeholder(placeholder);
                    state.set_value(text, window, cx);
                    state
                })
            };
        let mut editing = Editing {
            name: algo.name.clone(),
            tab,
            limits: BTreeMap::new(),
            params: BTreeMap::new(),
        };
        if tab == Tab::Limits {
            let limits = algo.limits.clone().unwrap_or_default();
            let mut fields: Vec<(LimitField, Option<String>, String)> = vec![
                ((None, "order_usd"), limits.order_usd.clone(), "none".into()),
                (
                    (None, "instrument_usd"),
                    limits.instrument_usd.clone(),
                    "none".into(),
                ),
                ((None, "gross_usd"), limits.gross_usd.clone(), "none".into()),
            ];
            let view = tuning::limits_view(&algo, &[]);
            for row in view.classes.iter().filter(|r| r.class.is_some()) {
                let class = row.class.clone();
                let own = class.as_ref().and_then(|c| limits.classes.get(c));
                for (name, value, default) in [
                    (
                        "order_usd",
                        own.and_then(|o| o.order_usd.clone()),
                        &limits.order_usd,
                    ),
                    (
                        "instrument_usd",
                        own.and_then(|o| o.instrument_usd.clone()),
                        &limits.instrument_usd,
                    ),
                ] {
                    fields.push((
                        (class.clone(), name),
                        value,
                        format!("default {}", default.as_deref().unwrap_or("none")),
                    ));
                }
            }
            for (field, value, placeholder) in fields {
                let was = value.unwrap_or_default();
                let entity = input(&was, placeholder, window, cx);
                editing.limits.insert(
                    field,
                    Field {
                        was,
                        input: Some(entity),
                        chosen: None,
                    },
                );
            }
        } else {
            let declared = params_status(&algo)
                .and_then(|p| p.declared.clone())
                .unwrap_or_default();
            for spec in &declared {
                for key in keys_of(spec, &algo) {
                    let field = (spec.name.clone(), key.clone());
                    let was = if spec.is_set(&algo.params, key.as_deref()) {
                        raw(&spec.in_force(&algo.params, key.as_deref()))
                    } else {
                        String::new()
                    };
                    let numeric = !matches!(spec.kind.as_str(), "bool" | "choice");
                    let entity = numeric.then(|| {
                        input(&was, format!("default {}", raw(&spec.default)), window, cx)
                    });
                    editing.params.insert(
                        field,
                        Field {
                            chosen: (!numeric).then(|| was.clone()),
                            was,
                            input: entity,
                        },
                    );
                }
            }
        }
        self.editing = Some(editing);
        cx.notify();
    }

    fn typed(field: &Field, cx: &gpui_kit::App) -> String {
        match (&field.input, &field.chosen) {
            (Some(input), _) => input.read(cx).value().trim().to_string(),
            (None, Some(chosen)) => chosen.clone(),
            (None, None) => String::new(),
        }
    }

    /// The limits edit as typed: each field that differs from where it began.
    pub(super) fn limits_draft(&self, cx: &gpui_kit::App) -> LimitsDraft {
        let mut draft = LimitsDraft::default();
        if let Some(editing) = &self.editing {
            for (field, value) in &editing.limits {
                let now = Self::typed(value, cx);
                if now != value.was {
                    draft.typed.insert(field.clone(), now);
                }
            }
        }
        draft
    }

    /// The params edit as typed: an emptied field clears its value.
    pub(super) fn params_draft(&self, cx: &gpui_kit::App) -> ParamsDraft {
        let mut draft = ParamsDraft::default();
        if let Some(editing) = &self.editing {
            for (field, value) in &editing.params {
                let now = Self::typed(value, cx);
                if now != value.was {
                    draft
                        .typed
                        .insert(field.clone(), (!now.is_empty()).then_some(now));
                }
            }
        }
        draft
    }

    /// **Review the edit**: what may go now is confirmed first; what needs
    /// the algo disabled is offered after.
    pub fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editing), Some(algo)) = (&self.editing, self.algo().cloned()) else {
            return;
        };
        let name = algo.name.clone();
        let (lines, now, later) = if editing.tab == Tab::Limits {
            let plan = self.limits_draft(cx).plan(&algo);
            if plan.blocked() {
                return;
            }
            let lines = plan
                .judged
                .iter()
                .filter(|j| j.effect != Effect::Unchanged)
                .map(|j| {
                    format!(
                        "{} {}: {} \u{2192} {} · {}",
                        j.field.0.as_deref().unwrap_or("default"),
                        j.field.1,
                        usd(j.was.as_deref()),
                        usd(j.now.as_deref()),
                        j.effect.words()
                    )
                })
                .collect::<Vec<_>>();
            let now = plan.now.map(|limits| Write::Limits {
                name: name.clone(),
                limits,
            });
            let later = plan.later.map(|limits| Write::Limits {
                name: name.clone(),
                limits,
            });
            (lines, now, later)
        } else {
            let declared = params_status(&algo)
                .and_then(|p| p.declared.clone())
                .unwrap_or_default();
            let plan = self.params_draft(cx).plan(&algo, &declared);
            if plan.blocked() {
                return;
            }
            let lines = plan
                .judged
                .iter()
                .filter(|j| j.effect != Effect::Unchanged)
                .map(|j| {
                    format!(
                        "{}{}: {} \u{2192} {} · {}",
                        j.field.0,
                        j.field
                            .1
                            .as_ref()
                            .map(|k| format!(" [{k}]"))
                            .unwrap_or_default(),
                        j.was.clone().unwrap_or_else(|| "—".into()),
                        j.now.clone().unwrap_or_else(|| "default".into()),
                        j.effect.words()
                    )
                })
                .collect::<Vec<_>>();
            let now = (!plan.now.is_empty()).then(|| Write::Params {
                name: name.clone(),
                batch: plan.now,
            });
            let later = (!plan.later.is_empty()).then(|| Write::Params {
                name: name.clone(),
                batch: plan.later,
            });
            (lines, now, later)
        };
        if lines.is_empty() {
            self.editing = None;
            cx.notify();
            return;
        }
        let dialog = match (now, later) {
            (None, Some(write)) => Dialog::Raise {
                name,
                write,
                lines,
                enable_after: algo.enabled,
            },
            (now, later) => Dialog::Tune {
                name,
                now,
                later,
                lines,
            },
        };
        self.open(dialog, window, cx);
    }

    // ---- the Limits tab --------------------------------------------------------

    pub(super) fn limits_tab(
        &self,
        algo: &Algo,
        drawn: &mut Drawn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let holdings = self
            .detail()
            .map(|d| d.holdings.clone())
            .unwrap_or_default();
        let view = tuning::limits_view(algo, &holdings);
        let editing = self.editing_here(algo, Tab::Limits);
        let plan = editing.map(|_| self.limits_draft(cx).plan(algo));
        let judged = |field: &LimitField| {
            plan.as_ref()
                .and_then(|p| p.judged.iter().find(|j| &j.field == field))
        };
        let figure_cell =
            |field: LimitField, shown: String, own: bool, drawn: &mut Drawn| -> AnyElement {
                if let Some(editing) = editing
                    && let Some(Field {
                        input: Some(input), ..
                    }) = editing.limits.get(&field)
                {
                    let effect = judged(&field).map(|j| j.effect.clone());
                    if let Some(effect) = effect.clone().filter(|e| *e != Effect::Unchanged) {
                        drawn
                            .edits
                            .push(format!("{}: {}", limit_key(&field), effect.words()));
                    }
                    return v_flex()
                        .w(px(170.))
                        .flex_shrink_0()
                        .gap(px(2.))
                        .child(
                            div()
                                .id(id(limit_key(&field)))
                                .w(px(140.))
                                .child(Input::new(input).small())
                                .test_support(),
                        )
                        .children(effect.filter(|e| *e != Effect::Unchanged).map(|e| {
                            div()
                                .text_size(px(11.))
                                .text_color(tone(&e))
                                .child(e.words())
                        }))
                        .into_any_element();
                }
                cell(shown, 170.)
                    .text_color(if own {
                        Palette::text()
                    } else {
                        Palette::muted()
                    })
                    .into_any_element()
            };
        let l = &view.limits;
        let mut lines = vec![format!(
            "default: order {} · instrument {} · gross {} · held {}",
            usd(l.order_usd.as_deref()),
            usd(l.instrument_usd.as_deref()),
            usd(l.gross_usd.as_deref()),
            view.gross_held
                .map(|h| f::usd(&h.round_dp(2).to_string(), false))
                .unwrap_or_else(|| "unknown".into())
        )];
        // The table of design D6: Scope, Per order, Per instrument, Holding,
        // Used, Set by. Gross first, holding the defaults and the gross cap,
        // then each class, then its instruments, indented.
        let used = |held: Option<Decimal>, cap: Option<Decimal>| -> String {
            match (held, cap) {
                (Some(h), Some(c)) if !c.is_zero() => {
                    format!(
                        "{}%",
                        (h / c * Decimal::from(100)).round_dp_with_strategy(
                            0,
                            galata_desk_core::rust_decimal::RoundingStrategy::MidpointAwayFromZero
                        )
                    )
                }
                _ => "\u{2014}".into(),
            }
        };
        let held_text = |held: Option<Decimal>| {
            held.map(|h| f::usd(&h.round_dp(2).to_string(), false))
                .unwrap_or_else(|| "unknown".into())
        };
        let gross_cap = l
            .gross_usd
            .as_deref()
            .and_then(|g| g.parse::<Decimal>().ok());
        let mut table = vec![format!(
            "Gross | {} | {} | {} of {} | {} | the defaults",
            usd(l.order_usd.as_deref()),
            usd(l.instrument_usd.as_deref()),
            held_text(view.gross_held),
            usd(l.gross_usd.as_deref()),
            used(view.gross_held, gross_cap),
        )];
        let defaults = h_flex()
            .py(px(6.))
            .child(cell("Gross", 150.).text_color(Palette::text()))
            .child(figure_cell(
                (None, "order_usd"),
                usd(l.order_usd.as_deref()),
                true,
                drawn,
            ))
            .child(figure_cell(
                (None, "instrument_usd"),
                usd(l.instrument_usd.as_deref()),
                true,
                drawn,
            ))
            .child(
                h_flex()
                    .w(px(220.))
                    .flex_shrink_0()
                    .gap_1()
                    .child(cell(format!("{} of", held_text(view.gross_held)), 90.))
                    .child(figure_cell(
                        (None, "gross_usd"),
                        usd(l.gross_usd.as_deref()),
                        true,
                        drawn,
                    )),
            )
            .child(cell(used(view.gross_held, gross_cap), 70.))
            .child(cell("the defaults", 130.).text_color(Palette::muted()));
        let mut rows: Vec<AnyElement> = Vec::new();
        for row in &view.classes {
            let label = row.class.clone().unwrap_or_else(|| "No class".into());
            let mark = |own: bool| if own { "own" } else { "default" };
            lines.push(format!(
                "{label}: order {} ({}) · instrument {} ({})",
                usd(row.order_usd.0.as_deref()),
                mark(row.order_usd.1),
                usd(row.instrument_usd.0.as_deref()),
                mark(row.instrument_usd.1),
            ));
            let set_by = match (row.order_usd.1, row.instrument_usd.1) {
                (true, true) => "its own".to_string(),
                (false, false) => "the default".to_string(),
                (order, instrument) => format!(
                    "order: {} \u{b7} instrument: {}",
                    if order { "own" } else { "default" },
                    if instrument { "own" } else { "default" }
                ),
            };
            table.push(format!(
                "{label} | {} | {} |  |  | {set_by}",
                usd(row.order_usd.0.as_deref()),
                usd(row.instrument_usd.0.as_deref()),
            ));
            let class_row = if let Some(class) = &row.class {
                h_flex()
                    .py(px(6.))
                    .border_t_1()
                    .border_color(Palette::rule())
                    .bg(Palette::raise())
                    .child(cell(class.clone(), 150.).text_color(Palette::text()))
                    .child(figure_cell(
                        (Some(class.clone()), "order_usd"),
                        usd(row.order_usd.0.as_deref()),
                        row.order_usd.1,
                        drawn,
                    ))
                    .child(figure_cell(
                        (Some(class.clone()), "instrument_usd"),
                        usd(row.instrument_usd.0.as_deref()),
                        row.instrument_usd.1,
                        drawn,
                    ))
                    .child(cell(String::new(), 220.))
                    .child(cell(String::new(), 70.))
                    .child(cell(set_by.clone(), 130.).text_color(Palette::muted()))
                    .into_any_element()
            } else {
                h_flex()
                    .py(px(6.))
                    .border_t_1()
                    .border_color(Palette::rule())
                    .bg(Palette::raise())
                    .child(cell("No class", 150.).text_color(Palette::muted()))
                    .child(cell("defaults", 170.).text_color(Palette::muted()))
                    .into_any_element()
            };
            rows.push(class_row);
            let cap_set_by = if row.instrument_usd.1 {
                "its class"
            } else {
                "the default"
            };
            for i in &row.instruments {
                let held = held_text(i.held);
                let cap = i
                    .cap
                    .map(|c| f::usd(&c.to_string(), false))
                    .unwrap_or_else(|| "no cap".into());
                lines.push(format!(
                    "  {}: {held} of {cap}{}",
                    i.ticker,
                    if i.attention { " · near its cap" } else { "" }
                ));
                let share = used(i.held, i.cap);
                table.push(format!(
                    "  {} |  | {cap} | {held} | {}{share} | {cap_set_by}",
                    i.ticker,
                    if i.attention { "\u{25B2} " } else { "" }
                ));
                let tone = if i.attention {
                    Palette::amber_text()
                } else {
                    Palette::text()
                };
                rows.push(
                    h_flex()
                        .id(id(format!("limit-row-{}", i.ticker)))
                        .py(px(5.))
                        .border_t_1()
                        .border_color(Palette::rule())
                        .when(i.attention, |d| d.bg(Palette::amber_ground()))
                        .child(cell(format!("    {}", i.ticker), 150.))
                        .child(cell(String::new(), 170.))
                        .child(cell(cap, 170.).text_color(Palette::muted()))
                        .child(cell(held, 220.).text_color(tone))
                        .child(
                            h_flex()
                                .w(px(70.))
                                .flex_shrink_0()
                                .gap_1()
                                .text_color(tone)
                                .when(i.attention, |d| {
                                    d.child(
                                        ui::attention_icon()
                                            .size(px(12.))
                                            .text_color(Palette::amber()),
                                    )
                                })
                                .child(cell(share, 50.).text_color(tone)),
                        )
                        .child(cell(cap_set_by, 130.).text_color(Palette::muted()))
                        .when(i.attention, |d| {
                            d.aria_label(format!("{} near its cap", i.ticker))
                        })
                        .test_support()
                        .into_any_element(),
                );
            }
        }
        drawn.limit_table = table;
        drawn.limits = lines;
        let blocked = plan.as_ref().is_some_and(|p| p.blocked());
        drawn.review_blocked = blocked;
        let rule = if algo.enabled {
            "Lowering applies while it runs, and cancels resting orders the lower figures refuse. \
             Raising needs it disabled first."
        } else {
            "It is disabled: a change is taken now and used from its next enable."
        };
        ui::panel()
            .id("limits-tab")
            .px_4()
            .py_3()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(ui::heading("LIMITS"))
                    .child(self.edit_buttons(algo, Tab::Limits, blocked, cx)),
            )
            .child(
                h_flex()
                    .pb(px(5.))
                    .child(head("SCOPE", 150.))
                    .child(head("PER ORDER", 170.))
                    .child(head("PER INSTRUMENT", 170.))
                    .child(head("HOLDING", 220.))
                    .child(head("USED", 70.))
                    .child(head("SET BY", 130.)),
            )
            .child(defaults)
            .children(rows)
            .child(dialog::note(rule))
            .test_support()
            .into_any_element()
    }

    // ---- the Params tab --------------------------------------------------------

    pub(super) fn params_tab(
        &self,
        algo: &Algo,
        drawn: &mut Drawn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let status = params_status(algo);
        let said = |id: &'static str, title: &'static str, text: &'static str| {
            v_flex()
                .id(id)
                .gap_1()
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(title),
                )
                .child(ui::label(text))
                .test_support()
                .into_any_element()
        };
        let (state, body): (&'static str, AnyElement) = match status.map(|s| s.reported.as_str()) {
            None | Some("never") if status.and_then(|s| s.declared.as_ref()).is_none() => (
                "never",
                said(
                    "params-never",
                    "Its params appear once its runner reports",
                    "Params are declared by the algo and arrive with its runner's report. Its \
                     runner reports while the algo is disabled, so starting its container is \
                     enough; nothing trades.",
                ),
            ),
            Some("predates") if status.and_then(|s| s.declared.as_ref()).is_none() => (
                "predates",
                said(
                    "params-predates",
                    "Params need a newer runner",
                    "Its runner reports, but was built before params. Rebuild its image on the \
                     current runner to see and set them.",
                ),
            ),
            _ => {
                let declared = status.and_then(|s| s.declared.clone()).unwrap_or_default();
                if declared.is_empty() {
                    (
                        "none",
                        said(
                            "params-none",
                            "It declares no params",
                            "Nothing of it can be tuned here.",
                        ),
                    )
                } else {
                    (
                        "shown",
                        self.params_rows(algo, &declared, status, drawn, cx),
                    )
                }
            }
        };
        drawn.params_state = state.to_string();
        let unfit: Vec<AnyElement> = status
            .map(|s| s.unfit.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|u| {
                let label = format!(
                    "{}{}: {} · its default is used",
                    u.name,
                    u.key
                        .as_ref()
                        .map(|k| format!(" [{k}]"))
                        .unwrap_or_default(),
                    u.reason
                );
                drawn.unfit.push(label.clone());
                let field: ParamField = (u.name.clone(), u.key.clone());
                h_flex()
                    .gap_3()
                    .py(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(12.5))
                            .text_color(Palette::amber_text())
                            .child(label),
                    )
                    .child(
                        Button::new(id(format!("remove-{}", param_key(&field))))
                            .small()
                            .outline()
                            .label("Remove")
                            .disabled(self.pending.is_some())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let name = this.chosen.clone().unwrap_or_default();
                                let batch = tuning::ParamsBatch {
                                    set: Default::default(),
                                    clear: vec![field.clone()],
                                };
                                this.open(
                                    Dialog::Tune {
                                        name: name.clone(),
                                        now: Some(Write::Params { name, batch }),
                                        later: None,
                                        lines: vec![format!(
                                            "{}: removed · its default stays in use",
                                            param_key(&field)
                                        )],
                                    },
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .into_any_element()
            })
            .collect();
        let has_unfit = !unfit.is_empty();
        let blocked = drawn.review_blocked;
        ui::panel()
            .id("params-tab")
            .px_4()
            .py_3()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(ui::heading("PARAMS"))
                    .child(self.edit_buttons(algo, Tab::Params, blocked, cx)),
            )
            .when(has_unfit, |d| {
                d.child(
                    v_flex()
                        .id("params-unfit")
                        .px_3()
                        .py_2()
                        .bg(Palette::amber_ground())
                        .border_1()
                        .border_color(Palette::amber_line())
                        .rounded(px(8.))
                        .child(
                            div()
                                .text_size(px(13.))
                                .text_color(Palette::amber_text())
                                .child("Saved values its newest declaration does not take"),
                        )
                        .children(unfit)
                        .test_support(),
                )
            })
            .child(body)
            .child(dialog::note(
                "Every order is still checked against its limits. A param shapes how it trades \
                 inside them.",
            ))
            .test_support()
            .into_any_element()
    }

    fn params_rows(
        &self,
        algo: &Algo,
        declared: &[ParamSpec],
        status: Option<&ParamsStatus>,
        drawn: &mut Drawn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let editing = self.editing_here(algo, Tab::Params);
        let plan = editing.map(|_| self.params_draft(cx).plan(algo, declared));
        drawn.review_blocked = plan.as_ref().is_some_and(|p| p.blocked());
        let in_use = status.and_then(|s| s.in_use.clone()).unwrap_or_default();
        let mut groups: Vec<String> = declared.iter().map(|p| p.group.clone()).collect();
        groups.dedup();
        let mut seen = std::collections::BTreeSet::new();
        groups.retain(|g| seen.insert(g.clone()));
        let mut out: Vec<AnyElement> = vec![
            h_flex()
                .pb(px(5.))
                .child(head("PARAM", 260.))
                .child(head("IN USE", 190.))
                .child(head("DEFAULT", 90.))
                .child(head("ALLOWED", 110.))
                .child(head("SET BY", 120.))
                .child(head("A CHANGE APPLIES", 200.))
                .into_any_element(),
        ];
        for group in groups {
            out.push(
                div()
                    .py(px(5.))
                    .px_2()
                    .bg(Palette::raise())
                    .text_size(px(12.5))
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child(if group.is_empty() {
                        "Other".to_string()
                    } else {
                        group.clone()
                    })
                    .into_any_element(),
            );
            for spec in declared.iter().filter(|p| p.group == group) {
                let riskier = match spec.riskier.as_str() {
                    "higher" => "higher",
                    "lower" => "lower",
                    _ => "either way",
                };
                // When a change takes effect, and what a riskier one needs
                // (design D6).
                let applies = match (spec.applies == "at_start", spec.riskier.as_str()) {
                    (true, _) => "at the next start".to_string(),
                    (false, "higher" | "lower") if algo.enabled => {
                        format!("now; {riskier} needs it disabled")
                    }
                    (false, _) => "now, while it runs".to_string(),
                };
                out.push(
                    h_flex()
                        .py(px(5.))
                        .border_t_1()
                        .border_color(Palette::rule())
                        .child(
                            v_flex()
                                .w(px(260.))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .font_family(MONO)
                                        .text_size(px(12.5))
                                        .child(spec.name.clone()),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.5))
                                        .text_color(Palette::muted())
                                        .child(spec.help.clone()),
                                )
                                .child(
                                    div().text_size(px(11.)).text_color(Palette::faint()).child(
                                        format!(
                                            "set per {} \u{b7} riskier when {riskier}",
                                            spec.per
                                        ),
                                    ),
                                ),
                        )
                        .child(
                            cell(
                                if spec.by_key() {
                                    "by key ↓".to_string()
                                } else {
                                    String::new()
                                },
                                190.,
                            )
                            .text_color(Palette::muted()),
                        )
                        .child(cell(spec.show(&spec.default), 90.).text_color(Palette::muted()))
                        .child(cell(spec.allowed(), 110.).text_color(Palette::muted()))
                        .child(cell(String::new(), 120.))
                        .child(cell(applies.clone(), 200.).text_color(Palette::muted()))
                        .into_any_element(),
                );
                for key in keys_of(spec, algo) {
                    let field: ParamField = (spec.name.clone(), key.clone());
                    let stored = spec.in_force(&algo.params, key.as_deref());
                    let set = spec.is_set(&algo.params, key.as_deref());
                    let used = match &key {
                        Some(k) => in_use.get(&spec.name).and_then(|v| v.get(k)).cloned(),
                        None => in_use.get(&spec.name).cloned(),
                    };
                    let unfollowed =
                        spec.applies == "live" && used.as_ref().is_some_and(|u| *u != stored);
                    let label = format!(
                        "{}{}: {} {}{}",
                        spec.name,
                        key.as_ref().map(|k| format!(" [{k}]")).unwrap_or_default(),
                        spec.show(&stored),
                        if set { "set" } else { "default" },
                        if unfollowed {
                            " · saved, not yet followed"
                        } else {
                            ""
                        }
                    );
                    drawn.params.push(label);
                    let set_by = if set { "its record" } else { "the default" };
                    drawn.params_columns.push(format!(
                        "{}{}: {set_by} | {applies}",
                        spec.name,
                        key.as_ref().map(|k| format!(" [{k}]")).unwrap_or_default(),
                    ));
                    let value: AnyElement = match editing.and_then(|e| e.params.get(&field)) {
                        Some(edit) => {
                            self.param_field(spec, &field, edit, plan.as_ref(), drawn, cx)
                        }
                        None => h_flex()
                            .gap_2()
                            .child(cell(spec.show(&stored), 90.).text_color(if set {
                                Palette::text()
                            } else {
                                Palette::muted()
                            }))
                            .when(unfollowed, |d| {
                                d.child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(Palette::amber_text())
                                        .child("saved, not yet followed"),
                                )
                            })
                            .into_any_element(),
                    };
                    out.push(
                        h_flex()
                            .py(px(4.))
                            .when(key.is_some(), |d| d.pl_4())
                            .child(
                                cell(
                                    key.clone().unwrap_or_default(),
                                    if key.is_some() { 244. } else { 260. },
                                )
                                .text_color(Palette::muted()),
                            )
                            .child(div().w(px(190.)).flex_shrink_0().child(value))
                            .child(cell(String::new(), 200.))
                            .child(cell(set_by, 120.).text_color(if set {
                                Palette::text()
                            } else {
                                Palette::muted()
                            }))
                            .into_any_element(),
                    );
                }
            }
        }
        v_flex()
            .id("params-rows")
            .children(out)
            .test_support()
            .into_any_element()
    }

    fn param_field(
        &self,
        spec: &ParamSpec,
        field: &ParamField,
        edit: &Field,
        plan: Option<&tuning::ParamsPlan>,
        drawn: &mut Drawn,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let effect = plan
            .and_then(|p| p.judged.iter().find(|j| &j.field == field))
            .map(|j| j.effect.clone())
            .filter(|e| *e != Effect::Unchanged);
        if let Some(effect) = &effect {
            drawn
                .edits
                .push(format!("{}: {}", param_key(field), effect.words()));
        }
        let key = param_key(field);
        let control: AnyElement = match (&edit.input, spec.kind.as_str()) {
            (Some(input), _) => div()
                .id(id(key.clone()))
                .w(px(140.))
                .child(Input::new(input).small())
                .test_support()
                .into_any_element(),
            (None, kind) => {
                let options: Vec<String> = if kind == "bool" {
                    vec!["on".into(), "off".into()]
                } else {
                    spec.choices.clone()
                };
                let current = edit
                    .chosen
                    .clone()
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| raw(&spec.default));
                h_flex()
                    .id(id(key.clone()))
                    .gap_1()
                    .children(options.into_iter().map(|option| {
                        let on = option == current;
                        let field = field.clone();
                        let pick = option.clone();
                        Button::new(id(format!("{key}-{option}")))
                            .small()
                            .label(option)
                            .when(on, |b| b.outline())
                            .when(!on, |b| b.ghost())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(editing) = &mut this.editing
                                    && let Some(f) = editing.params.get_mut(&field)
                                {
                                    f.chosen = Some(pick.clone());
                                }
                                cx.notify();
                            }))
                    }))
                    .test_support()
                    .into_any_element()
            }
        };
        let clear_field = field.clone();
        h_flex()
            .gap_2()
            .child(control)
            .child(
                Button::new(id(format!("{key}-default")))
                    .small()
                    .ghost()
                    .label("Use default")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if let Some(editing) = &mut this.editing
                            && let Some(f) = editing.params.get_mut(&clear_field)
                        {
                            if let Some(input) = &f.input {
                                input.update(cx, |i, cx| i.set_value(String::new(), window, cx));
                            }
                            if f.chosen.is_some() {
                                f.chosen = Some(String::new());
                            }
                        }
                        cx.notify();
                    })),
            )
            .children(effect.map(|e| {
                div()
                    .text_size(px(11.))
                    .text_color(tone(&e))
                    .child(e.words())
            }))
            .into_any_element()
    }

    // ---- the dialogs -----------------------------------------------------------

    /// The body of a Tune or Raise dialog.
    pub(super) fn tune_body(
        &self,
        dialog: &Dialog,
        algo: &Algo,
    ) -> (&'static str, String, AnyElement, String) {
        let about = vec![
            ("Account", dialog::mono(algo.account())),
            ("Strategy", dialog::mono(algo.strategy.clone())),
            ("Environment", dialog::mono(self.environment_words())),
        ];
        let changes = |lines: &[String]| {
            v_flex()
                .id("tune-changes")
                .gap(px(4.))
                .children(lines.iter().map(|l| {
                    div()
                        .font_family(MONO)
                        .text_size(px(12.))
                        .text_color(if l.contains("needs the algo disabled") {
                            Palette::amber_text()
                        } else {
                            Palette::text()
                        })
                        .child(l.clone())
                }))
                .test_support()
                .into_any_element()
        };
        match dialog {
            Dialog::Tune {
                name,
                now,
                later,
                lines,
                ..
            } => {
                let limits = matches!(now, Some(Write::Limits { .. }));
                let mut notes = Vec::new();
                if limits && algo.enabled {
                    notes.push(
                        "Each resting order the lower figures refuse is cancelled. Nothing is \
                         closed: a position over a new figure may only be reduced."
                            .to_string(),
                    );
                }
                if algo.enabled {
                    notes.push(format!(
                        "{name} keeps running. Its runner follows within seconds."
                    ));
                }
                if later.is_some() {
                    notes.push(
                        "The changes that add risk are not in this step: they need it disabled, \
                         and are offered next."
                            .into(),
                    );
                }
                (
                    "confirm-tune",
                    format!(
                        "Change {name}'s {}?",
                        if limits { "limits" } else { "params" }
                    ),
                    v_flex()
                        .gap_3()
                        .child(dialog::facts(about))
                        .child(changes(lines))
                        .children(notes.into_iter().map(dialog::note))
                        .into_any_element(),
                    "Apply now".into(),
                )
            }
            Dialog::Raise {
                name,
                lines,
                enable_after,
                ..
            } => {
                let steps = [
                    format!(
                        "1. Disable {name}. Its resting orders are cancelled; its positions are \
                         kept."
                    ),
                    "2. Make the change.".to_string(),
                    if *enable_after {
                        format!("3. Enable {name} again. It starts with the new values.")
                    } else {
                        format!("3. Leave {name} disabled.")
                    },
                ];
                (
                    "confirm-raise",
                    format!("Raise {name}'s risk: disable it first?"),
                    v_flex()
                        .gap_3()
                        .child(dialog::facts(about))
                        .child(changes(lines))
                        .children(steps.into_iter().map(dialog::note))
                        .into_any_element(),
                    if *enable_after {
                        "Disable, change, enable".into()
                    } else {
                        "Disable and change".into()
                    },
                )
            }
            _ => unreachable!("only a tune or a raise"),
        }
    }

    /// The Raise dialog's choice to enable again afterwards.
    pub(super) fn enable_after_toggle(
        &self,
        enable_after: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        Button::new("raise-enable-after")
            .small()
            .ghost()
            .label(if enable_after {
                "Enable it again afterwards: yes"
            } else {
                "Enable it again afterwards: no"
            })
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(Dialog::Raise { enable_after, .. }) = &mut this.dialog {
                    *enable_after = !*enable_after;
                }
                cx.notify();
            }))
            .into_any_element()
    }
}

#[cfg(any(test, feature = "shot"))]
impl Algos {
    /// Type into an edited field by its key, as an operator would.
    pub fn type_field(&self, key: &str, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editing) = &self.editing else {
            return;
        };
        let input = editing
            .limits
            .iter()
            .find(|(f, _)| limit_key(f) == key)
            .and_then(|(_, f)| f.input.clone())
            .or_else(|| {
                editing
                    .params
                    .iter()
                    .find(|(f, _)| param_key(f) == key)
                    .and_then(|(_, f)| f.input.clone())
            });
        if let Some(input) = input {
            input.update(cx, |i, cx| i.set_value(text.to_string(), window, cx));
        }
    }
}
