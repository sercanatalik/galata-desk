//! Small pieces every screen is built from.

use galata_desk_core::algos::state::State;
use galata_desk_core::venue::VenueError;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Div, Hsla, Pixels, SharedString, div, px};

use crate::theme::{MONO, Palette};

/// A surface resting on the window's ground.
pub fn panel() -> Div {
    v_flex()
        .bg(Palette::panel())
        .border_1()
        .border_color(Palette::line())
        .rounded(px(10.))
        .overflow_hidden()
}

/// A small label above or beside a figure.
pub fn label(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(12.5))
        .text_color(Palette::muted())
        .child(text.into())
}

/// A figure: monospaced, so digits line up.
pub fn figure(text: impl Into<SharedString>, size: Pixels) -> Div {
    div().font_family(MONO).text_size(size).child(text.into())
}

/// A placeholder bar in the shape of a figure not yet loaded.
pub fn placeholder(width: Pixels, height: Pixels) -> impl IntoElement {
    Skeleton::new().w(width).h(height).rounded(px(4.))
}

/// One line of a key-value list: a label on the left, a figure on the right.
pub fn row(name: impl Into<SharedString>, value: impl IntoElement) -> Div {
    h_flex()
        .justify_between()
        .h(px(30.))
        .child(label(name).text_size(px(13.5)))
        .child(value)
}

/// The colour of a signed amount: gain, loss, or plain for zero.
pub fn tone_of(sign: i32) -> Hsla {
    match sign {
        s if s > 0 => Palette::gain(),
        s if s < 0 => Palette::loss(),
        _ => Palette::text(),
    }
}

/// A failure in words a person would use.
pub fn explain(error: &VenueError) -> String {
    match error {
        VenueError::RateLimited => {
            "Hyperliquid asked the app to slow down. It is waiting longer between refreshes.".into()
        }
        VenueError::Unreachable(_) => {
            "Hyperliquid could not be reached. Check the network connection.".into()
        }
        VenueError::Status(code) => format!("Hyperliquid answered with an error (HTTP {code})."),
        VenueError::Shape { query, .. } => {
            format!("Hyperliquid's answer to `{query}` was not in the expected form.")
        }
    }
}

/// An amber notice across the top of a section.
pub fn notice(text: impl Into<SharedString>) -> Div {
    h_flex()
        .px_3()
        .py_2()
        .gap_3()
        .bg(Palette::amber_ground())
        .border_1()
        .border_color(Palette::amber_line())
        .rounded(px(8.))
        .text_size(px(13.))
        .text_color(Palette::amber_text())
        .child(div().flex_1().child(text.into()))
}

/// A pencil: amend. From the Lucide set, as the kit's own icons are; the
/// kit's default bundle does not carry this one.
pub fn pencil_icon() -> gpui_kit::component::Icon {
    gpui_kit::component::Icon::default().data(include_bytes!("../../../assets/icons/pencil.svg"))
}

/// A door with an arrow out: disconnect.
pub fn log_out_icon() -> gpui_kit::component::Icon {
    gpui_kit::component::Icon::default().data(include_bytes!("../../../assets/icons/log-out.svg"))
}

/// An arrow down to a tray: export.
pub fn download_icon() -> gpui_kit::component::Icon {
    gpui_kit::component::Icon::default().data(include_bytes!("../../../assets/icons/download.svg"))
}

/// A list with a cross: cancel all.
pub fn list_cross_icon() -> gpui_kit::component::Icon {
    gpui_kit::component::Icon::default().data(include_bytes!("../../../assets/icons/list-x.svg"))
}

// ---- the Algos section's pieces (from galata-controlroom) -------------------

/// A section's heading inside a panel: small capitals.
pub fn heading(text: &'static str) -> Div {
    div()
        .text_size(px(11.5))
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_color(Palette::faint())
        .child(text)
}

fn icon(data: &'static [u8]) -> Icon {
    Icon::default().data(data)
}

/// Two bars: pause. From the Lucide set, as the kit's own icons are.
pub fn pause_icon() -> Icon {
    icon(include_bytes!("../../../assets/icons/pause.svg"))
}

/// A triangle pointing right: resume.
pub fn resume_icon() -> Icon {
    icon(include_bytes!("../../../assets/icons/play.svg"))
}

/// A broken ring with a stroke: enable, disable.
pub fn power_icon() -> Icon {
    icon(include_bytes!("../../../assets/icons/power.svg"))
}

/// An arrow turning back: reset.
pub fn reset_icon() -> Icon {
    icon(include_bytes!("../../../assets/icons/rotate-ccw.svg"))
}

/// A triangle with a stroke: attention.
pub fn attention_icon() -> Icon {
    icon(include_bytes!("../../../assets/icons/triangle-alert.svg"))
}

/// A state's colour. Never the only sign of it: see [`state_mark`].
pub fn state_colour(state: State) -> Hsla {
    match state {
        State::Running | State::Starting => Palette::mint(),
        State::Paused | State::NotReporting => Palette::amber(),
        State::Failed => Palette::rose(),
        State::Disabled | State::Unknown => Palette::muted(),
    }
}

/// **A state's mark: a shape of its own, in its colour**, so that no state
/// is told from another by colour alone.
///
/// ```text
///   running        a filled circle       mint
///   starting       a ring                mint
///   paused         two bars              amber
///   disabled       a ring                grey
///   not reporting  a triangle            amber
///   failed         a filled square       rose
///   unknown        a dash                grey
/// ```
pub fn state_mark(state: State) -> AnyElement {
    let colour = state_colour(state);
    let frame = || {
        div()
            .size(px(12.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
    };
    match state {
        State::Running => frame()
            .child(div().size(px(10.)).rounded_full().bg(colour))
            .into_any_element(),
        State::Starting | State::Disabled => frame()
            .child(
                div()
                    .size(px(10.))
                    .rounded_full()
                    .border_2()
                    .border_color(colour),
            )
            .into_any_element(),
        State::Paused => frame()
            .gap(px(2.))
            .child(div().w(px(3.)).h(px(10.)).rounded(px(1.)).bg(colour))
            .child(div().w(px(3.)).h(px(10.)).rounded(px(1.)).bg(colour))
            .into_any_element(),
        State::NotReporting => frame()
            .child(attention_icon().size(px(13.)).text_color(colour))
            .into_any_element(),
        State::Failed => frame()
            .child(div().size(px(9.)).rounded(px(1.5)).bg(colour))
            .into_any_element(),
        State::Unknown => frame()
            .child(div().w(px(9.)).h(px(2.)).bg(colour))
            .into_any_element(),
    }
}

/// A state's mark and its name together.
pub fn state_badge(state: State) -> Div {
    h_flex().gap(px(6.)).child(state_mark(state)).child(
        div()
            .text_size(px(12.5))
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(state_colour(state))
            .child(state.label()),
    )
}
