//! The settings page: the order ticket's quick sizes, and the accounts the
//! open environment's watcher watches. The desk keeps no address, no token
//! and no key: an environment is reached by this Mac's Tailscale login.

use std::collections::BTreeSet;

use galata_desk_core::store::{QuickSizeRule, QuickSizes};
use galata_desk_core::watcher::{ConfigState, WatchedAccount};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, ElementId, Entity, EventEmitter, Focusable, SharedString, Subscription,
    TestSupportExt, Window, div, px,
};

use crate::Core;
use crate::theme::{MONO, Palette};
use crate::ui;
use crate::watcher_link::WatcherLink;

/// What the page says about quick sizes.
pub const QUICK_SIZES_NOTE: &str = "The dollar amounts the order ticket offers as Quick buttons. Each is the order's value, not its margin. Up to four, from $10. Saved as you type once every amount is valid; until then the last valid list stays in use.";

/// What the page says about the watcher.
pub const WATCHER_NOTE: &str = "galata-watcher sends Telegram alerts for the environment's accounts while the desk is closed. Choose here the accounts it watches; its health, call levels and stop alerts are in the Watcher section.";

/// What the page says about the accounts the watcher watches.
pub const WATCHED_NOTE: &str = "The accounts galata-markets serves the watcher, by venue and alias. Watching every account includes one added later, such as a new Derive subaccount.";

/// What the page asks of the window.
pub enum SettingsEvent {
    /// Offer these quick sizes in the order ticket. Only a list that keeps
    /// every rule is ever sent.
    QuickSizes(QuickSizes),
    /// Go back to where the user was.
    Done,
}

/// The accounts the watcher lists, as far as the page knows them.
#[derive(Debug, Clone, PartialEq)]
enum Listing {
    NotAsked,
    Asking,
    Listed(Vec<WatchedAccount>),
    Failed(String),
}

/// What the watcher watches, or is being chosen to watch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Watching {
    /// Every account galata-markets serves it.
    Every,
    These(BTreeSet<WatchedAccount>),
}

impl Watching {
    fn of(accounts: Option<&Vec<WatchedAccount>>) -> Self {
        match accounts {
            None => Watching::Every,
            Some(named) => Watching::These(named.iter().cloned().collect()),
        }
    }

    fn watches(&self, account: &WatchedAccount) -> bool {
        match self {
            Watching::Every => true,
            Watching::These(set) => set.contains(account),
        }
    }

    /// As the configuration writes it: no account named, or these.
    fn written(&self) -> Option<Vec<WatchedAccount>> {
        match self {
            Watching::Every => None,
            Watching::These(set) => Some(set.iter().cloned().collect()),
        }
    }
}

pub struct Settings {
    /// One field per quick size, in the order the user arranged them.
    quick: Vec<Entity<InputState>>,
    _quick_typing: Vec<Subscription>,
    /// The outcome of the last watcher action, and whether it is a problem.
    watcher_message: Option<(SharedString, bool)>,
    /// The accounts the watcher lists, asked once it is configured.
    listing: Listing,
    /// The choice being made of what it watches; `None` while untouched,
    /// which shows what it watches now.
    chosen: Option<Watching>,
    /// The open environment's watcher, while one is open.
    link: Option<Entity<WatcherLink>>,
    _link_changes: Option<Subscription>,
    /// The open environment's name, while one is open.
    environment: Option<String>,
}

impl EventEmitter<SettingsEvent> for Settings {}

impl Settings {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            quick: Vec::new(),
            _quick_typing: Vec::new(),
            watcher_message: None,
            listing: Listing::NotAsked,
            chosen: None,
            link: None,
            _link_changes: None,
            environment: None,
        };
        let amounts = Core::get(cx).quick_sizes.amounts().to_vec();
        this.set_quick_fields(&amounts, window, cx);
        this
    }

    /// asked for here.
    pub fn set_environment(&mut self, name: Option<String>) {
        self.environment = name;
    }

    /// Use this connection to the watcher, or none. The window calls this
    /// whenever its connection changes.
    pub fn set_link(&mut self, link: Option<Entity<WatcherLink>>, cx: &mut Context<Self>) {
        self._link_changes = link.as_ref().map(|l| {
            cx.observe(l, |this, _, cx| {
                this.list_when_configured(cx);
                cx.notify()
            })
        });
        self.link = link;
        self.listing = Listing::NotAsked;
        self.chosen = None;
        self.list_when_configured(cx);
        cx.notify();
    }

    /// What the watcher's configuration watches now, once it has one.
    fn watching_now(&self, cx: &gpui_kit::App) -> Option<Watching> {
        let config = self.link.as_ref()?.read(cx).snapshot().config.config()?;
        Some(Watching::of(config.accounts.as_ref()))
    }

    /// What the page shows as watched: the choice being made, or else what
    /// the watcher watches now.
    fn watching_shown(&self, cx: &gpui_kit::App) -> Option<Watching> {
        self.chosen.clone().or_else(|| self.watching_now(cx))
    }

    /// Ask the watcher for its accounts once it has a configuration, and
    /// not again until asked.
    fn list_when_configured(&mut self, cx: &mut Context<Self>) {
        if self.listing == Listing::NotAsked && self.watching_now(cx).is_some() {
            self.list_accounts(cx);
        }
    }

    fn list_accounts(&mut self, cx: &mut Context<Self>) {
        let Some(link) = self.link.clone() else {
            return;
        };
        self.listing = Listing::Asking;
        let asking = link.update(cx, |link, cx| link.accounts(cx));
        cx.spawn(async move |this, cx| {
            let answer = asking.await;
            let _ = this.update(cx, |this, cx| {
                this.listing = match answer {
                    Ok(listed) => {
                        Listing::Listed(listed.accounts.iter().map(|a| a.account()).collect())
                    }
                    Err(e) => Listing::Failed(e.to_string()),
                };
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The accounts the choice is made among: those listed, and any the
    /// configuration names that galata-markets no longer lists.
    fn choosable(&self, cx: &gpui_kit::App) -> Vec<WatchedAccount> {
        let mut all: BTreeSet<WatchedAccount> = match &self.listing {
            Listing::Listed(listed) => listed.iter().cloned().collect(),
            _ => BTreeSet::new(),
        };
        if let Some(Watching::These(named)) = self.watching_now(cx) {
            all.extend(named);
        }
        all.into_iter().collect()
    }

    /// Choose every account, or, unticking it, each listed one by name.
    fn choose_every(&mut self, on: bool, cx: &mut Context<Self>) {
        self.chosen = Some(if on {
            Watching::Every
        } else {
            Watching::These(self.choosable(cx).into_iter().collect())
        });
        cx.notify();
    }

    fn choose_account(&mut self, account: WatchedAccount, on: bool, cx: &mut Context<Self>) {
        let mut set: BTreeSet<WatchedAccount> = match self.watching_shown(cx) {
            Some(Watching::These(set)) => set,
            _ => self.choosable(cx).into_iter().collect(),
        };
        if on {
            set.insert(account);
        } else {
            set.remove(&account);
        }
        self.chosen = Some(Watching::These(set));
        cx.notify();
    }

    /// A choice that differs from what is watched and names at least one
    /// account.
    fn choice_to_save(&self, cx: &gpui_kit::App) -> Option<Watching> {
        let chosen = self.chosen.clone()?;
        let valid = !matches!(&chosen, Watching::These(set) if set.is_empty());
        (valid && Some(&chosen) != self.watching_now(cx).as_ref()).then_some(chosen)
    }

    /// Save the choice with a versioned save. Only venues and aliases are
    /// sent; never an address.
    fn save_accounts(&mut self, cx: &mut Context<Self>) {
        let (Some(link), Some(choice)) = (self.link.clone(), self.choice_to_save(cx)) else {
            return;
        };
        let written = choice.written();
        let saving = link.update(cx, |link, cx| link.save(move |c| c.accounts = written, cx));
        cx.spawn(async move |this, cx| {
            let outcome = saving.await;
            let _ = this.update(cx, |this, cx| {
                this.watcher_message = Some(match outcome {
                    Ok(saved) => {
                        this.chosen = None;
                        (
                            format!("Saved. The watcher watches {}.", saved.watched()).into(),
                            false,
                        )
                    }
                    Err(e) => (e.to_string().into(), true),
                });
                cx.notify();
            });
        })
        .detach();
    }

    /// The watcher answers but has never been configured.
    fn watcher_unconfigured(&self, cx: &gpui_kit::App) -> bool {
        self.link
            .as_ref()
            .is_some_and(|l| l.read(cx).snapshot().config == ConfigState::Missing)
    }

    /// Replace the quick size fields with one per amount.
    fn set_quick_fields(&mut self, amounts: &[u64], window: &mut Window, cx: &mut Context<Self>) {
        self.quick.clear();
        self._quick_typing.clear();
        for amount in amounts {
            self.push_quick_field(&amount.to_string(), window, cx);
        }
    }

    fn push_quick_field(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("10000"));
        input.update(cx, |input, cx| {
            input.set_value(text.to_string(), window, cx)
        });
        self._quick_typing
            .push(cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.quick_changed(cx);
                }
            }));
        self.quick.push(input);
    }

    fn quick_texts(&self, cx: &gpui_kit::App) -> Vec<String> {
        self.quick
            .iter()
            .map(|input| input.read(cx).value().to_string())
            .collect()
    }

    fn quick_check(&self, cx: &gpui_kit::App) -> Result<QuickSizes, Vec<Option<QuickSizeRule>>> {
        let texts = self.quick_texts(cx);
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        QuickSizes::check(&texts)
    }

    /// The fields changed: when they make a valid list that differs from the
    /// one in use, ask for it to be used and saved. Otherwise the last valid
    /// list stays in use, and the fields say what is wrong.
    fn quick_changed(&mut self, cx: &mut Context<Self>) {
        if let Ok(list) = self.quick_check(cx)
            && list != Core::get(cx).quick_sizes
        {
            cx.emit(SettingsEvent::QuickSizes(list));
        }
        cx.notify();
    }

    fn add_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.quick.len() >= QuickSizes::MOST {
            return;
        }
        self.push_quick_field("", window, cx);
        if let Some(input) = self.quick.last() {
            let focus = input.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        self.quick_changed(cx);
    }

    fn remove_quick(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self.quick.len() <= 1 || ix >= self.quick.len() {
            return;
        }
        self.quick.remove(ix);
        drop(self._quick_typing.remove(ix));
        self.quick_changed(cx);
    }

    fn reset_quick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_quick_fields(&QuickSizes::DEFAULT, window, cx);
        self.quick_changed(cx);
    }

    fn quick_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let problems = match self.quick_check(cx) {
            Ok(_) => vec![None; self.quick.len()],
            Err(problems) => problems,
        };
        let texts = self.quick_texts(cx);
        let only = self.quick.len() == 1;
        let in_use = Core::get(cx).quick_sizes.clone();
        let is_default = texts.iter().map(String::as_str).eq(QuickSizes::DEFAULT
            .map(|a| a.to_string())
            .iter()
            .map(String::as_str));
        let fields = self.quick.iter().enumerate().map(|(ix, input)| {
            // An empty field is still being written: no reason yet.
            let problem = problems
                .get(ix)
                .copied()
                .flatten()
                .filter(|_| !texts[ix].trim().is_empty());
            let name = format!("Quick size {}", ix + 1);
            v_flex()
                .id(ElementId::NamedInteger(
                    "quick-size-field".into(),
                    ix as u64,
                ))
                .w(px(132.))
                .gap(px(4.))
                .child(
                    Input::new(input)
                        .aria_label(name.clone())
                        .prefix(
                            div()
                                .font_family(MONO)
                                .text_color(Palette::muted())
                                .child("$"),
                        )
                        .suffix(
                            Button::new(("quick-size-remove", ix))
                                .ghost()
                                .xsmall()
                                .label("\u{d7}")
                                .accessibility_label(format!("Remove {name}"))
                                .disabled(only)
                                .on_click(
                                    cx.listener(move |this, _, _, cx| this.remove_quick(ix, cx)),
                                ),
                        ),
                )
                .child(
                    div()
                        .id(("quick-size-problem", ix))
                        .min_h(px(15.))
                        .text_size(px(11.5))
                        .text_color(Palette::loss())
                        .when_some(problem, |d, rule| {
                            d.aria_label(rule.message()).child(rule.message())
                        }),
                )
        });
        ui::panel()
            .px_5()
            .py_4()
            .gap_3()
            .child(Self::heading("QUICK ORDER SIZES"))
            .child(ui::label(QUICK_SIZES_NOTE))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(10.))
                    .items_start()
                    .children(fields)
                    .when(self.quick.len() < QuickSizes::MOST, |row| {
                        row.child(
                            Button::new("quick-size-add")
                                .outline()
                                .label("Add a size")
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.add_quick(window, cx)),
                                ),
                        )
                    }),
            )
            .child(
                h_flex()
                    .id("quick-size-preview")
                    .gap(px(6.))
                    .pt_3()
                    .border_t_1()
                    .border_color(Palette::line())
                    .child(
                        div()
                            .mr(px(6.))
                            .text_size(px(12.5))
                            .text_color(Palette::muted())
                            .child("In the ticket"),
                    )
                    .children(in_use.amounts().iter().map(|amount| {
                        div()
                            .id(("quick-size-preview", *amount))
                            .px(px(10.))
                            .py(px(4.))
                            .border_1()
                            .border_color(Palette::line())
                            .rounded(px(7.))
                            .font_family(MONO)
                            .text_size(px(12.5))
                            .aria_label(QuickSizes::label(*amount))
                            .child(QuickSizes::label(*amount))
                    }))
                    .child(div().flex_1())
                    .child(
                        Button::new("quick-size-reset")
                            .small()
                            .outline()
                            .label("Reset to $5k, $10k, $25k")
                            .disabled(is_default)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.reset_quick(window, cx)),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn heading(text: impl Into<SharedString>) -> gpui_kit::Div {
        div()
            .text_size(px(12.))
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(Palette::muted())
            .child(text.into())
    }

    fn accounts_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let shown = self.watching_shown(cx);
        let every = shown == Some(Watching::Every);
        let choices: Vec<AnyElement> = self
            .choosable(cx)
            .into_iter()
            .enumerate()
            .map(|(ix, account)| {
                let on = shown.as_ref().is_some_and(|w| w.watches(&account));
                let label = format!("{} \u{b7} {}", account.venue, account.alias);
                Checkbox::new(("watch-account", ix))
                    .label(label)
                    .checked(on)
                    .on_click(cx.listener(move |this, on: &bool, _, cx| {
                        this.choose_account(account.clone(), *on, cx)
                    }))
                    .into_any_element()
            })
            .collect();
        let listing: AnyElement = match &self.listing {
            Listing::NotAsked | Listing::Asking => {
                ui::label("Asking the watcher for its accounts\u{2026}").into_any_element()
            }
            Listing::Failed(why) => h_flex()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .text_color(Palette::loss())
                        .text_size(px(12.5))
                        .child(why.clone()),
                )
                .child(
                    Button::new("list-accounts")
                        .small()
                        .label("Try again")
                        .on_click(cx.listener(|this, _, _, cx| this.list_accounts(cx))),
                )
                .into_any_element(),
            Listing::Listed(_) => v_flex()
                .gap(px(6.))
                .child(
                    Checkbox::new("watch-every")
                        .label("Every account")
                        .checked(every)
                        .on_click(cx.listener(|this, on: &bool, _, cx| this.choose_every(*on, cx))),
                )
                .children(choices)
                .into_any_element(),
        };
        v_flex()
            .id("watched-accounts")
            .gap(px(6.))
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .text_size(px(12.5))
                    .child("Watched accounts"),
            )
            .child(ui::label(WATCHED_NOTE))
            .child(listing)
            .child(
                h_flex().child(
                    Button::new("save-accounts")
                        .small()
                        .primary()
                        .label("Save accounts")
                        .disabled(self.choice_to_save(cx).is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.save_accounts(cx))),
                ),
            )
            .into_any_element()
    }

    fn watcher_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let configured = self
            .link
            .as_ref()
            .is_some_and(|l| l.read(cx).snapshot().config.config().is_some());
        let body: AnyElement = match &self.environment {
            Some(name) => div()
                .id("watcher-through-environment")
                .text_size(px(13.))
                .child(gpui_kit::SharedString::from(format!(
                    "Reached through {name}'s galata-markets. No address and no token is kept on this Mac."
                )))
                .test_support()
                .into_any_element(),
            None => div()
                .id("watcher-no-environment")
                .text_size(px(13.))
                .child("Open an environment to choose what its watcher watches.")
                .test_support()
                .into_any_element(),
        };
        ui::panel()
            .px_5()
            .py_4()
            .gap_3()
            .child(Self::heading("WATCHER"))
            .child(ui::label(WATCHER_NOTE))
            .child(body)
            .when(self.environment.is_some() && configured, |d| {
                d.child(self.accounts_panel(cx))
            })
            .when(self.watcher_unconfigured(cx), |d| {
                d.child(ui::notice(
                    "The watcher has no configuration yet. Write its first one, with its Telegram chat, as galata-watcher's README shows.",
                ))
            })
            .children(self.watcher_message.clone().map(|(text, problem)| {
                div()
                    .text_size(px(12.5))
                    .text_color(if problem { Palette::loss() } else { Palette::muted() })
                    .child(text)
            }))
            .into_any_element()
    }
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The page scrolls when the window is shorter than its sections.
        div()
            .id("settings-page")
            .size_full()
            .overflow_y_scroll()
            .child(
                h_flex().w_full().justify_center().p_5().child(
                    v_flex()
                        .w(px(680.))
                        .max_w_full()
                        .flex_shrink_0()
                        .gap_4()
                        .child(
                            h_flex()
                                .child(
                                    div()
                                        .text_size(px(20.))
                                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                        .child("Settings"),
                                )
                                .child(div().flex_1())
                                .child(
                                    Button::new("settings-done").small().label("Done").on_click(
                                        cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::Done)),
                                    ),
                                ),
                        )
                        .child(self.quick_panel(cx))
                        .child(self.watcher_panel(cx)),
                ),
            )
            .test_support()
    }
}

#[cfg(test)]
impl Settings {
    /// Type into the quick size field at `ix`.
    pub fn set_quick_text(
        &self,
        ix: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.quick[ix].update(cx, |input, cx| {
            input.set_value(text.to_string(), window, cx)
        });
    }

    /// Type into the quick size field at `ix`, as the keyboard does: the
    /// list is checked and, when valid, used.
    pub fn type_quick(
        &mut self,
        ix: usize,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_quick_text(ix, text, window, cx);
        self.quick_changed(cx);
    }

    /// What the quick size fields hold.
    pub fn quick_field_texts(&self, cx: &gpui_kit::App) -> Vec<String> {
        self.quick_texts(cx)
    }

    /// The reason under each quick size field, if any.
    pub fn quick_problems(&self, cx: &gpui_kit::App) -> Vec<Option<&'static str>> {
        let texts = self.quick_texts(cx);
        match self.quick_check(cx) {
            Ok(_) => vec![None; texts.len()],
            Err(problems) => problems
                .into_iter()
                .zip(&texts)
                .map(|(p, t)| {
                    p.filter(|_| !t.trim().is_empty())
                        .map(QuickSizeRule::message)
                })
                .collect(),
        }
    }

    /// The last watcher message, and whether it reports a problem.
    pub fn watcher_message(&self) -> Option<(String, bool)> {
        self.watcher_message
            .as_ref()
            .map(|(t, p)| (t.to_string(), *p))
    }

    /// The accounts the panel offers, by venue and alias, each with whether
    /// it shows it watched; and whether "Every account" is ticked.
    pub fn accounts_shown(&self, cx: &gpui_kit::App) -> (bool, Vec<(String, bool)>) {
        let shown = self.watching_shown(cx);
        let rows = self
            .choosable(cx)
            .iter()
            .map(|a| (a.to_string(), shown.as_ref().is_some_and(|w| w.watches(a))))
            .collect();
        (shown == Some(Watching::Every), rows)
    }

    /// Why the accounts could not be listed, when they could not.
    pub fn accounts_problem(&self) -> Option<String> {
        match &self.listing {
            Listing::Failed(why) => Some(why.clone()),
            _ => None,
        }
    }

    /// The panel says the watcher needs its first configuration.
    pub fn notice_unconfigured(&self, cx: &gpui_kit::App) -> bool {
        self.watcher_unconfigured(cx)
    }
}
