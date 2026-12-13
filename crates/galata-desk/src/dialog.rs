//! A confirmation dialog's pieces, and the strip that says what a write did.
//!
//! Lifted out of galata-desk's order dialogs, with nothing of an order or a
//! wallet left in them. A dialog names what will happen in plain words, and
//! its two buttons are the same everywhere: the safe one keeps things as they
//! are, the other does what the title says.

use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Entity, FocusHandle, SharedString, TestSupportExt, div, px};

use crate::theme::{MONO, Palette};
use crate::ui;

/// The id of the button that keeps things as they are.
pub const KEEP: &str = "dialog-keep";
/// The id of the button that goes ahead.
pub const GO: &str = "dialog-confirm";

/// A dialog's panel over a dimmed screen. The caller closes it on Escape
/// with [`gpui_kit::KeyDownEvent`] on the element this returns, and gives
/// the focus handle that was focused when the dialog opened.
pub fn frame(
    id: &'static str,
    focus: &FocusHandle,
    title: impl Into<SharedString>,
    body: AnyElement,
    buttons: AnyElement,
) -> gpui_kit::Stateful<gpui_kit::Div> {
    div()
        .id("dialog-scrim")
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .bg(gpui_kit::hsla(0., 0., 0.03, 0.62))
        .child(
            ui::panel()
                .id(id)
                .w(px(470.))
                .max_w_full()
                .px_5()
                .py_4()
                .gap_3()
                .shadow_lg()
                .track_focus(focus)
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(title.into()),
                )
                .child(body)
                .child(buttons)
                .test_support(),
        )
}

/// Rows of a name and its value.
pub fn facts(rows: Vec<(&'static str, AnyElement)>) -> AnyElement {
    v_flex()
        .border_1()
        .border_color(Palette::rule())
        .rounded(px(8.))
        .children(rows.into_iter().enumerate().map(|(i, (name, value))| {
            h_flex()
                .justify_between()
                .gap_3()
                .px_3()
                .py(px(7.))
                .when(i > 0, |d| d.border_t_1().border_color(Palette::rule()))
                .child(ui::label(name))
                .child(value)
        }))
        .into_any_element()
}

/// A quiet line of explanation.
pub fn note(text: impl Into<SharedString>) -> AnyElement {
    div()
        .text_size(px(12.5))
        .text_color(Palette::muted())
        .child(text.into())
        .into_any_element()
}

/// A figure or a name in the monospaced face.
pub fn mono(text: impl Into<SharedString>) -> AnyElement {
    div()
        .font_family(MONO)
        .text_size(px(12.5))
        .child(text.into())
        .into_any_element()
}

/// What a form says about its values: what will be sent, or what to fix.
pub fn message_line(id: &'static str, text: impl Into<SharedString>, problem: bool) -> AnyElement {
    div()
        .id(id)
        .text_size(px(12.5))
        .text_color(if problem {
            Palette::amber_text()
        } else {
            Palette::text()
        })
        .child(text.into())
        .test_support()
        .into_any_element()
}

/// A labelled input.
pub fn field(label: impl Into<SharedString>, input: &Entity<InputState>) -> AnyElement {
    v_flex()
        .gap(px(4.))
        .child(ui::label(label))
        .child(Input::new(input))
        .into_any_element()
}

/// The safe choice: close the dialog, send nothing. Give it `on_click`.
pub fn keep_button(label: &'static str) -> Button {
    Button::new(KEEP).outline().label(label)
}

/// Do what the dialog says. Give it `on_click`.
pub fn go_button(label: impl Into<SharedString>, enabled: bool) -> Button {
    Button::new(GO).primary().label(label).disabled(!enabled)
}

/// The dialog's two buttons, the safe one first.
pub fn buttons(keep: Button, go: Button) -> AnyElement {
    h_flex()
        .justify_end()
        .gap_2()
        .child(keep)
        .child(go)
        .into_any_element()
}

/// **What a write did**, in one strip under the controls: plain where it
/// went as asked, amber where the operator should look. Give `dismiss` an
/// `on_click`.
pub fn result_strip(text: impl Into<SharedString>, problem: bool, dismiss: Button) -> AnyElement {
    let (ground, line, colour) = if problem {
        (
            Palette::amber_ground(),
            Palette::amber_line(),
            Palette::amber_text(),
        )
    } else {
        (Palette::raise(), Palette::line(), Palette::text())
    };
    h_flex()
        .id("result-strip")
        .px_3()
        .py_2()
        .gap_3()
        .bg(ground)
        .border_1()
        .border_color(line)
        .rounded(px(8.))
        .text_size(px(13.))
        .text_color(colour)
        .when(problem, |d| {
            d.child(
                ui::attention_icon()
                    .size(px(14.))
                    .text_color(Palette::amber()),
            )
        })
        .child(div().flex_1().child(text.into()))
        .child(dismiss)
        .test_support()
        .into_any_element()
}
