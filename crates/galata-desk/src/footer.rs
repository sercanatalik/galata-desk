//! **One footer under every section** (`desk-shell`).
//!
//! It states the open environment's services: Squawk and its last clip,
//! galata-markets' age, galata-exec per venue, the watcher and the voice
//! service. Each state is a word and a shape as well as a colour; what
//! cannot be read is unknown, never well. It names no host, address,
//! account or figure.

use galata_desk_core::services::{self, Exec, Standing};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Hsla, SharedString, TestSupportExt, div, px};

use crate::desk::Desk;
use crate::environment::Environment;
use crate::squawk::Squawk;
use crate::theme::{MONO, Palette};

/// One item of the footer: what it says, and how it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: &'static str,
    pub text: String,
    pub standing: Standing,
}

/// What the footer says, read from the environment and Squawk.
#[derive(Debug, Clone, PartialEq)]
pub struct Footer {
    /// `Squawk on` or `Squawk muted`, then the last clip spoken and when.
    pub squawk: String,
    pub items: Vec<Item>,
}

pub fn now_ms() -> u64 {
    galata_desk_core::algos::feed::now_ms()
}

/// `2 min ago`, from a moment in milliseconds.
fn ago(now_ms: u64, then_ms: u64) -> String {
    services::age(now_ms.saturating_sub(then_ms) / 1000)
}

impl Footer {
    pub fn read(environment: &Environment, squawk: &Squawk, now_ms: u64) -> Self {
        let mut said = if squawk.muted() {
            "Squawk muted".to_string()
        } else {
            "Squawk on".to_string()
        };
        if let Some((what, at)) = squawk.last_spoken() {
            said.push_str(&format!(" · Last spoken: {what}, {}", ago(now_ms, at)));
        }
        let mut items = Vec::new();
        let markets = match environment.answered_ms() {
            Some(at) if environment.answering() => {
                let secs = now_ms.saturating_sub(at) / 1000;
                Item {
                    id: "footer-markets",
                    text: format!("galata-markets {}", services::age(secs)),
                    standing: if secs > services::MARKETS_AMBER_SECS {
                        Standing::Warning
                    } else {
                        Standing::Ok
                    },
                }
            }
            Some(at) => Item {
                id: "footer-markets",
                text: format!("galata-markets not answering, last {}", ago(now_ms, at)),
                standing: Standing::Down,
            },
            None => Item {
                id: "footer-markets",
                text: "galata-markets unknown".into(),
                standing: Standing::Unknown,
            },
        };
        items.push(markets);
        match environment.exec() {
            Exec::Unknown => items.push(Item {
                id: "footer-exec",
                text: "galata-exec unknown".into(),
                standing: Standing::Unknown,
            }),
            Exec::None => items.push(Item {
                id: "footer-exec",
                text: "galata-exec runs none".into(),
                // No service is not a fault of one.
                standing: Standing::Ok,
            }),
            Exec::Venues(venues) => {
                let one = venues.len() == 1;
                for (venue, standing) in venues {
                    items.push(Item {
                        id: "footer-exec",
                        text: if one && standing == &Standing::Ok {
                            "galata-exec ok".to_string()
                        } else {
                            format!("galata-exec {} on {venue}", standing.word())
                        },
                        standing: standing.clone(),
                    });
                }
            }
        }
        let watcher = environment.watcher();
        items.push(Item {
            id: "footer-watcher",
            text: format!("watcher {}", watcher.word()),
            standing: watcher.standing(),
        });
        let (voice, standing) = match squawk.voice_answers() {
            Some(true) => ("voice ok", Standing::Ok),
            Some(false) => ("voice not answering", Standing::Down),
            None => ("voice unknown", Standing::Unknown),
        };
        items.push(Item {
            id: "footer-voice",
            text: voice.into(),
            standing,
        });
        Footer {
            squawk: said,
            items,
        }
    }

    /// Every item's words, Squawk's first.
    #[cfg(test)]
    pub fn words(&self) -> Vec<String> {
        std::iter::once(self.squawk.clone())
            .chain(self.items.iter().map(|i| i.text.clone()))
            .collect()
    }
}

/// The shape a standing is drawn with: a filled dot for ok, a triangle for
/// warning or down, a hollow ring for unknown.
fn shape(standing: &Standing) -> &'static str {
    match standing {
        Standing::Ok => "\u{25CF}",
        Standing::Warning | Standing::Down => "\u{25B2}",
        Standing::Unknown => "\u{25CB}",
    }
}

fn tone(standing: &Standing) -> Hsla {
    match standing {
        Standing::Ok => Palette::muted(),
        _ => Palette::amber(),
    }
}

/// The footer, as drawn.
pub fn draw(footer: &Footer, cx: &mut gpui_kit::Context<Desk>) -> AnyElement {
    let squawk = Button::new("footer-squawk")
        .xsmall()
        .ghost()
        .label(SharedString::from(footer.squawk.clone()))
        .tooltip("Squawk is in Watcher")
        .on_click(cx.listener(|desk, _, _, cx| desk.toggle_squawk(cx)));
    h_flex()
        .id("footer")
        .h(px(30.))
        .px_4()
        .gap_4()
        .border_t_1()
        .border_color(Palette::line())
        .text_size(px(12.))
        .text_color(Palette::muted())
        .child(squawk)
        .child(div().flex_1())
        .children(footer.items.iter().enumerate().map(|(ix, item)| {
            // galata-exec has one item per venue; each other service one.
            let id = if item.id == "footer-exec" {
                SharedString::from(format!("footer-exec-{ix}"))
            } else {
                SharedString::from(item.id)
            };
            h_flex()
                .id(id)
                .gap_1()
                .text_color(tone(&item.standing))
                .aria_label(item.text.clone())
                .child(div().child(shape(&item.standing)))
                .child(
                    div()
                        .font_family(MONO)
                        .child(SharedString::from(item.text.clone())),
                )
                .test_support()
        }))
        .test_support()
        .into_any_element()
}

/// What the footer says now, for the window tests.
#[cfg(test)]
pub fn said(desk: &Desk, cx: &gpui_kit::App) -> Option<Footer> {
    let (environment, squawk) = desk.environment_and_squawk()?;
    Some(Footer::read(
        environment.read(cx),
        squawk.read(cx),
        now_ms(),
    ))
}
