//! The choosing screen: shown until an environment is opened.
//!
//! The desk signs in with this Mac's Tailscale and asks for nothing. It
//! lists each of the user's devices that answers as galata-markets, under
//! the name the service states of itself, and shows no section until the
//! user chooses one. Where none can be opened it says why, each cause in
//! its own words (`desk-connection`).

use std::sync::Arc;

use galata_desk_core::discovery::{self, Discovery, Environment, Standing};
use galata_desk_core::tailscale::{self, Tailscale};
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, EventEmitter, SharedString, Task, TestSupportExt, div, px};

use crate::Core;
use crate::theme::Palette;
use crate::ui;

/// What the screen asks of the window.
#[derive(Debug, Clone, PartialEq)]
pub enum ChoosingEvent {
    /// Open this environment.
    Chosen(Environment),
}

pub struct Choosing {
    /// Tailscale's state as last read; `None` until the first read.
    tailscale: Option<Tailscale>,
    /// The environments as last read, the one chosen last first.
    list: Vec<Environment>,
    /// The environment chosen at the last run, by the name it states.
    last: Option<String>,
    /// Whether the first read has been applied: only then may the last
    /// choice open by itself.
    read_once: bool,
    /// Reads Tailscale and the tailnet again while the screen is shown.
    _reading: Task<()>,
}

impl EventEmitter<ChoosingEvent> for Choosing {}

impl Choosing {
    /// `last` is the environment chosen at the last run, offered first.
    pub fn new(last: Option<String>, cx: &mut Context<Self>) -> Self {
        Self {
            tailscale: None,
            list: Vec::new(),
            last,
            read_once: false,
            _reading: Self::keep_reading(cx),
        }
    }

    /// The screen after the user left an environment: the one left is
    /// offered first, and nothing opens by itself.
    pub fn after_leaving(last: Option<String>, cx: &mut Context<Self>) -> Self {
        Self {
            read_once: true,
            ..Self::new(last, cx)
        }
    }

    /// Read Tailscale's state and ask the tailnet, now and every few
    /// seconds for as long as the screen lives. A test applies its reads
    /// itself, through [`Choosing::read`].
    fn keep_reading(cx: &mut Context<Self>) -> Task<()> {
        if cfg!(test) {
            return Task::ready(());
        }
        let runtime = Core::get(cx).runtime.clone();
        let discovery = Arc::new(tokio::sync::Mutex::new(Discovery::new()));
        cx.spawn(async move |this, cx| {
            loop {
                let discovery = discovery.clone();
                let read = runtime.spawn(async move {
                    // The command blocks: off the async workers too.
                    let state = tokio::task::spawn_blocking(|| tailscale::read(tailscale::WAIT))
                        .await
                        .unwrap_or(Tailscale::Unreadable);
                    let list = match &state {
                        Tailscale::Running(tailnet) => discovery.lock().await.read(tailnet).await,
                        _ => Vec::new(),
                    };
                    (state, list)
                });
                let Ok((state, list)) = read.await else {
                    break;
                };
                if this
                    .update(cx, |this, cx| this.read(state, list, cx))
                    .is_err()
                {
                    break;
                }
                cx.background_executor().timer(discovery::EVERY).await;
            }
        })
    }

    /// Apply one read of Tailscale and the tailnet.
    pub fn read(
        &mut self,
        tailscale: Tailscale,
        mut list: Vec<Environment>,
        cx: &mut Context<Self>,
    ) {
        // The last choice is offered first; the rest keep discovery's order.
        if let Some(last) = &self.last {
            list.sort_by_key(|e| e.name.as_ref() != Some(last));
        }
        let first_read = !self.read_once && matches!(tailscale, Tailscale::Running(_));
        self.tailscale = Some(tailscale);
        self.list = list;
        if first_read {
            self.read_once = true;
            // The last choice opens by itself only where it says it trades
            // no real account. One that does, or does not say, is always
            // the user's own choice.
            let again = self.list.first().filter(|e| {
                self.last.is_some()
                    && e.name == self.last
                    && e.can_open()
                    && !e.needs_the_users_choice()
            });
            if let Some(environment) = again.cloned() {
                cx.emit(ChoosingEvent::Chosen(environment));
            }
        }
        cx.notify();
    }

    /// The user chose the environment at `index` of the list.
    pub fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(environment) = self.list.get(index).filter(|e| e.can_open()) {
            cx.emit(ChoosingEvent::Chosen(environment.clone()));
        }
    }

    /// The login the desk is signed in as, where Tailscale is running.
    pub fn login(&self) -> Option<&str> {
        match &self.tailscale {
            Some(Tailscale::Running(tailnet)) => Some(&tailnet.login),
            _ => None,
        }
    }

    /// Why no environment can be opened, in the desk's words; `None` where
    /// one can, or nothing has been read yet.
    pub fn cause(&self) -> Option<String> {
        match self.tailscale.as_ref()? {
            Tailscale::Running(_) => discovery::none_because(&self.list).map(|why| why.words()),
            other => other.cause().map(str::to_string),
        }
    }

    /// The environments listed, in order.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn list(&self) -> &[Environment] {
        &self.list
    }

    /// What one row says: the environment's own name, what it trades and
    /// how it stands.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn row_says(environment: &Environment) -> String {
        let trades = match environment.trades_real_accounts {
            Some(true) => "trades real accounts",
            Some(false) => "trades no real account",
            None => "does not say whether it trades real accounts",
        };
        let stands = match &environment.standing {
            Standing::Open { state: Some(state) } if state != "well" => {
                format!("its services report {state}")
            }
            Standing::Open { .. } => "answering".to_string(),
            Standing::Refused => "does not admit this login".to_string(),
            Standing::NotAnswering => "not answering".to_string(),
        };
        format!("{}: {trades}; {stands}", environment.label())
    }

    fn row(
        &self,
        index: usize,
        environment: &Environment,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let real = environment.needs_the_users_choice();
        let muted = !environment.can_open();
        let stands: SharedString = match &environment.standing {
            Standing::Open { state: Some(state) } if state != "well" => {
                format!("Services report {state}").into()
            }
            Standing::Open { .. } => "Answering".into(),
            Standing::Refused => "Does not admit this login".into(),
            Standing::NotAnswering => "Not answering".into(),
        };
        // A shape and a word as well as a colour.
        let trades: SharedString = match environment.trades_real_accounts {
            Some(true) => "\u{25B2} Trades real accounts".into(),
            Some(false) => "Trades no real account".into(),
            None => "\u{25B2} Does not say whether it trades real accounts".into(),
        };
        h_flex()
            .id(SharedString::from(format!("environment-row-{index}")))
            .px_4()
            .py_3()
            .gap_4()
            .items_center()
            .bg(Palette::raise())
            .rounded(px(8.))
            .border_1()
            .border_color(if real && !muted {
                Palette::amber_line()
            } else {
                Palette::raise()
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .text_color(if muted {
                                Palette::muted()
                            } else {
                                Palette::text()
                            })
                            .child(SharedString::from(environment.label())),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .text_size(px(12.))
                            .child(
                                div()
                                    .text_color(if real {
                                        Palette::amber_text()
                                    } else {
                                        Palette::muted()
                                    })
                                    .child(trades),
                            )
                            .child(div().text_color(Palette::muted()).child(stands))
                            .child(
                                div().text_color(Palette::muted()).child(SharedString::from(
                                    format!("on {}", environment.device),
                                )),
                            ),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("environment-{index}")))
                    .primary()
                    .small()
                    .label("Open")
                    .disabled(muted)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx))),
            )
            .test_support()
    }
}

impl Render for Choosing {
    fn render(&mut self, _: &mut gpui_kit::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let signed_in: SharedString = match (&self.tailscale, self.login()) {
            (None, _) => "Reading Tailscale on this Mac\u{2026}".into(),
            (_, Some(login)) => format!("Signed in with Tailscale as {login}.").into(),
            _ => "Not signed in.".into(),
        };
        let list = self.list.clone();
        let rows: Vec<_> = list
            .iter()
            .enumerate()
            .map(|(index, environment)| self.row(index, environment, cx).into_any_element())
            .collect();
        h_flex().size_full().justify_center().items_center().child(
            v_flex()
                .id("choosing")
                .w(px(560.))
                .gap_6()
                .pb(px(60.))
                .child(
                    v_flex()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(28.))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child("Choose an environment"),
                        )
                        .child(div().text_color(Palette::muted()).child(signed_in))
                        .child(
                            div().text_size(px(13.)).text_color(Palette::muted()).child(
                                "Each is a galata-markets on one of your devices, under the name it gives itself. The desk asks for no token, key or address.",
                            ),
                        ),
                )
                .children(
                    self.cause()
                        .map(|why| ui::notice(why).id("no-environment").test_support()),
                )
                .child(v_flex().gap_2().children(rows))
                .test_support(),
        )
    }
}
