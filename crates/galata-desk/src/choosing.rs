//! The choosing screen: shown until an environment is opened.
//!
//! The desk signs in with this Mac's Tailscale and asks for nothing. It
//! lists each of the user's devices that answers as galata-markets, under
//! the name the service states of itself, and shows no section until the
//! user chooses one. Where none can be opened it says why, each cause in
//! its own words (`desk-connection`).

use std::sync::Arc;

use galata_desk_core::discovery::{self, Cause, Discovery, Environment, Standing};
use galata_desk_core::markets::Grants;
use galata_desk_core::tailscale::{self, Tailscale};
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, EventEmitter, SharedString, Task, TestSupportExt, div, px};

use crate::Core;
use crate::theme::Palette;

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
    /// The row picked: what the grants panel speaks of.
    picked: usize,
    /// What the picked environment states this login is granted: `None`
    /// until read, `Some(None)` where it does not state its grants.
    grants: Option<Option<Grants>>,
    /// Reads the picked environment's grants.
    _grants: Task<()>,
    /// Reads Tailscale and the tailnet again while the screen is shown.
    _reading: Task<()>,
}

/// What every sign-in panel says of the tailnet's devices.
const TAILNET_NOTE: &str = "Any device signed in to the tailnet as you has the same rights. Remove a device from the tailnet to take them away.";

/// The rights the desk is built to use, said where an environment does not
/// state its own (design D4).
const DESK_RIGHTS: [&str; 4] = [
    "Read markets, accounts, risk and signals",
    "Enable, disable, pause and resume algos",
    "Halt an execution account. Resuming one is the operator's.",
    "Place real orders on shared accounts, within their limits",
];

impl EventEmitter<ChoosingEvent> for Choosing {}

impl Choosing {
    /// `last` is the environment chosen at the last run, offered first.
    pub fn new(last: Option<String>, cx: &mut Context<Self>) -> Self {
        Self {
            tailscale: None,
            list: Vec::new(),
            last,
            read_once: false,
            picked: 0,
            grants: None,
            _grants: Task::ready(()),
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
        // The pick follows its environment, by address, through a new read.
        let picked_address = self.list.get(self.picked).map(|e| e.address.clone());
        self.list = list;
        let picked = picked_address
            .and_then(|a| self.list.iter().position(|e| e.address == a))
            .or_else(|| self.list.iter().position(Environment::can_open))
            .unwrap_or(0);
        if picked != self.picked || self.grants.is_none() {
            self.pick(picked, cx);
        }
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

    /// The user picked the row at `index`: the grants panel speaks of it.
    pub fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        self.picked = index;
        self.grants = None;
        self._grants = Task::ready(());
        #[cfg(not(test))]
        if let Some(environment) = self.list.get(index).filter(|e| e.can_open()) {
            let client = galata_desk_core::markets::Client::new(environment.address.clone());
            let runtime = Core::get(cx).runtime.clone();
            self._grants = cx.spawn(async move |this, cx| {
                let read = runtime.spawn(async move { client.grants().await });
                // A read that fails says nothing: the desk's own words stand.
                let grants = match read.await {
                    Ok(Ok(grants)) => grants,
                    _ => None,
                };
                let _ = this.update(cx, |this, cx| {
                    this.grants = Some(grants);
                    cx.notify();
                });
            });
        }
        cx.notify();
    }

    /// What the picked environment states (tests).
    #[cfg(test)]
    pub fn set_grants(&mut self, grants: Option<Grants>, cx: &mut Context<Self>) {
        self.grants = Some(grants);
        cx.notify();
    }

    /// What the grants panel says, line by line: its heading first.
    pub fn allows(&self) -> Vec<String> {
        let name = self
            .list
            .get(self.picked)
            .map(Environment::label)
            .unwrap_or_default();
        match &self.grants {
            Some(Some(grants)) => {
                let mut lines = vec![format!("What this sign-in allows in {name}")];
                let r = &grants.reads;
                let mut reads = Vec::new();
                if r.markets {
                    reads.push("markets");
                }
                if r.accounts {
                    reads.push("accounts");
                }
                if r.risk {
                    reads.push("risk");
                }
                if r.paper {
                    reads.push("paper accounts");
                }
                if !reads.is_empty() {
                    lines.push(format!("Read {}", reads.join(", ")));
                }
                if grants.algos.switch {
                    lines.push("Enable, disable, pause and resume algos".into());
                }
                match (grants.execution.halt, grants.execution.resume) {
                    (true, true) => lines.push("Halt and resume an execution account".into()),
                    (true, false) => lines
                        .push("Halt an execution account. Resuming one is the operator's.".into()),
                    _ => {}
                }
                if grants.real_orders.is_empty() {
                    lines.push("No real order can be placed here".into());
                } else {
                    let accounts: Vec<String> = grants
                        .real_orders
                        .iter()
                        .map(|a| format!("{}/{}", a.venue, a.alias))
                        .collect();
                    lines.push(format!(
                        "Place real orders on {}, within their limits",
                        accounts.join(", ")
                    ));
                }
                lines
            }
            Some(None) => {
                let mut lines = vec![format!(
                    "{name} has not stated its grants. The desk is built to:"
                )];
                lines.extend(DESK_RIGHTS.map(str::to_string));
                lines
            }
            None => vec![format!("Reading what {name} grants this login\u{2026}")],
        }
    }

    /// How many devices answered as galata-markets at the last read.
    pub fn answered(&self) -> usize {
        discovery::answered(&self.list)
    }

    /// The cause that applies, where nothing can be opened.
    pub fn applying(&self) -> Option<Cause> {
        discovery::applying(self.tailscale.as_ref()?, &self.list)
    }

    /// The tag and detail line of a row: one word the user reads first,
    /// and what it means, as the service states it (design D5).
    pub fn tag(environment: &Environment) -> (&'static str, String) {
        let health = match &environment.standing {
            Standing::Open { state: Some(state) } => format!("services report {state}"),
            Standing::Open { state: None } => "services not read".to_string(),
            Standing::Refused => "does not admit this login".to_string(),
            Standing::NotAnswering => String::new(),
        };
        match (&environment.standing, environment.trades_real_accounts) {
            (Standing::NotAnswering, _) => (
                "NOT ANSWERING",
                "Listed on the tailnet, but its health check did not answer.".into(),
            ),
            (_, Some(true)) => ("REAL ACCOUNTS", format!("Trades real accounts; {health}.")),
            (_, Some(false)) => ("PAPER ONLY", format!("Paper accounts only; {health}.")),
            (_, None) => (
                "REAL ACCOUNTS",
                format!("Does not say whether it trades real accounts; {health}."),
            ),
        }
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
        let muted = !environment.can_open();
        let (tag, detail) = Self::tag(environment);
        let real = tag == "REAL ACCOUNTS";
        // A shape and a word as well as a colour.
        let shape = match tag {
            "REAL ACCOUNTS" => "\u{25B2}",
            "NOT ANSWERING" => "\u{25CB}",
            _ => "\u{25A1}",
        };
        let picked = index == self.picked;
        let label = environment.label();
        h_flex()
            .id(SharedString::from(format!("environment-row-{index}")))
            .px_4()
            .py_3()
            .gap_4()
            .items_center()
            .bg(Palette::raise())
            .rounded(px(8.))
            .border_1()
            .border_color(if picked {
                Palette::text()
            } else if real && !muted {
                Palette::amber_line()
            } else {
                Palette::raise()
            })
            .on_click(cx.listener(move |this, _, _, cx| this.pick(index, cx)))
            .aria_label(format!("{label} {tag} {detail}"))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .id(SharedString::from(format!("environment-tag-{index}")))
                                    .text_size(px(11.5))
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .text_color(if real {
                                        Palette::amber_text()
                                    } else {
                                        Palette::muted()
                                    })
                                    .aria_label(tag)
                                    .child(SharedString::from(format!("{shape} {tag}")))
                                    .test_support(),
                            )
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .text_color(if muted {
                                        Palette::muted()
                                    } else {
                                        Palette::text()
                                    })
                                    .child(SharedString::from(label.clone())),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(Palette::muted())
                            .child(SharedString::from(detail)),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(Palette::muted())
                            .child(SharedString::from(format!("on {}", environment.device))),
                    ),
            )
            .child(
                Button::new(SharedString::from(format!("environment-{index}")))
                    .primary()
                    .small()
                    .label(SharedString::from(format!("Open {label}")))
                    .disabled(muted)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(index, cx))),
            )
            .test_support()
    }

    /// Every cause the desk checks, the one that applies marked with what
    /// to do (design D2).
    fn causes(&self, applying: Cause) -> impl IntoElement {
        let specific = self.cause();
        v_flex()
            .id("causes")
            .gap_1()
            .children(Cause::ALL.iter().enumerate().map(|(ix, cause)| {
                let marked = *cause == applying;
                let words = if marked {
                    specific
                        .clone()
                        .unwrap_or_else(|| cause.words().to_string())
                } else {
                    cause.words().to_string()
                };
                let line = h_flex()
                    .id(SharedString::from(format!("cause-{ix}")))
                    .gap_2()
                    .text_size(px(13.))
                    .text_color(if marked {
                        Palette::amber_text()
                    } else {
                        Palette::muted()
                    })
                    .child(if marked { "\u{25B6}" } else { "\u{00B7}" })
                    .child(SharedString::from(words.clone()));
                if marked {
                    v_flex()
                        .id("no-environment")
                        .gap_1()
                        .aria_label(format!("{words} {}", cause.remedy()))
                        .child(line.test_support())
                        .child(
                            div()
                                .pl_5()
                                .text_size(px(12.5))
                                .child(SharedString::from(cause.remedy())),
                        )
                        .test_support()
                        .into_any_element()
                } else {
                    line.test_support().into_any_element()
                }
            }))
            .test_support()
    }

    /// What opening the picked environment lets this login do.
    fn allows_panel(&self) -> impl IntoElement {
        let lines = self.allows();
        v_flex()
            .id("sign-in-allows")
            .gap_1()
            .p_4()
            .rounded(px(8.))
            .bg(Palette::raise())
            .aria_label(format!("{}. {TAILNET_NOTE}", lines.join(". ")))
            .children(lines.iter().enumerate().map(|(ix, line)| {
                let first = ix == 0;
                div()
                    .text_size(px(if first { 13.5 } else { 12.5 }))
                    .font_weight(if first {
                        gpui_kit::FontWeight::SEMIBOLD
                    } else {
                        gpui_kit::FontWeight::NORMAL
                    })
                    .text_color(if first {
                        Palette::text()
                    } else {
                        Palette::muted()
                    })
                    .child(SharedString::from(line.clone()))
            }))
            .child(
                div()
                    .pt_2()
                    .text_size(px(12.))
                    .text_color(Palette::muted())
                    .child(TAILNET_NOTE),
            )
            .test_support()
    }
}

impl Render for Choosing {
    fn render(&mut self, _: &mut gpui_kit::Window, cx: &mut Context<Self>) -> impl IntoElement {
        let signed_in: SharedString = match (&self.tailscale, self.login()) {
            (None, _) => "Reading Tailscale on this Mac\u{2026}".into(),
            (_, Some(login)) => {
                let devices = match self.answered() {
                    1 => "1 device answered".to_string(),
                    n => format!("{n} devices answered"),
                };
                format!("Tailscale is connected \u{00B7} signed in as {login} \u{00B7} {devices}")
                    .into()
            }
            _ => "Not signed in.".into(),
        };
        let list = self.list.clone();
        let rows: Vec<_> = list
            .iter()
            .enumerate()
            .map(|(index, environment)| self.row(index, environment, cx).into_any_element())
            .collect();
        let openable = list.iter().any(Environment::can_open);
        h_flex().size_full().justify_center().items_center().child(
            v_flex()
                .id("choosing")
                .w(px(620.))
                .gap_5()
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
                        .child(
                            div()
                                .id("signed-in")
                                .text_color(Palette::muted())
                                .aria_label(signed_in.clone())
                                .child(signed_in)
                                .test_support(),
                        )
                        .child(
                            div().text_size(px(13.)).text_color(Palette::muted()).child(
                                "The desk found these galata-markets services on your tailnet. Everything you see and every order you send goes through the one you choose. It asks for no token, key or address.",
                            ),
                        ),
                )
                .children(self.applying().map(|cause| self.causes(cause)))
                .child(v_flex().gap_2().children(rows))
                .children(openable.then(|| {
                    div()
                        .id("switch-note")
                        .text_size(px(12.5))
                        .text_color(Palette::muted())
                        .child("You can switch later from the top bar. Switching closes every stream and rebuilds each section.")
                        .test_support()
                }))
                .children(openable.then(|| self.allows_panel()))
                .test_support(),
        )
    }
}
