//! The window: the connect screen until an account is connected, then its
//! portfolio.

use galata_desk_core::connect::{Attempt, AttemptEvent};
use galata_desk_core::network::Network;
use galata_desk_core::store::{Account, QuickSizes};
use gpui_kit::component::Disableable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{App, Context, Entity, Subscription, Task, TestSupportExt, Window, deferred, div};

use crate::Core;
use crate::algos::Algos;
use crate::book::Book;
use crate::book_funding::BookFunding;
use crate::choosing::{Choosing, ChoosingEvent};
use crate::connect::{self, ConnectState};
use crate::environment::Environment;
use crate::funding::Funding;
use crate::history::History;
use crate::markets::Markets;
use crate::portfolio::{Portfolio, PortfolioEvent};
use crate::records::Records;
use crate::risk::Risk;
use crate::settings::{Settings, SettingsEvent};
use crate::squawk::Squawk;
use crate::theme::Palette;
use crate::watcher::WatcherSection;
use crate::watcher_link::WatcherLink;
use galata_desk_core::paper::{self, PaperAccount};
use galata_desk_core::risk::MARKETS_TOKEN_NAME;
use galata_desk_core::secrets::WATCHER_TOKEN_NAME;

/// What is shown while an account is connected.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Section {
    Portfolio,
    Markets,
    Funding,
    History,
    Risk,
    /// Offered only while a watcher is connected.
    Watcher,
}

enum Screen {
    Connect(ConnectState),
    /// Both sections live for as long as the account is connected, so each
    /// keeps its selections and the portfolio keeps refreshing under Markets.
    Connected {
        section: Section,
        portfolio: Entity<Portfolio>,
        /// Created with the portfolio: it asks the venue nothing until a row
        /// is chosen, and keeps its choice while another section is shown.
        funding: Entity<Funding>,
        /// Created with the portfolio: each of its tabs asks the venue
        /// nothing until it is first shown.
        history: Entity<History>,
        /// Created with the portfolio: it asks the venue nothing until it is
        /// first shown, and keeps its choices while another section is shown.
        risk: Entity<Risk>,
        /// Created, and its stream opened, the first time Markets is chosen.
        markets: Option<Entity<Markets>>,
        _events: [Subscription; 2],
    },
}

/// Where the window stands with environments (`desk-connection`).
// One per window: the open environment's size costs nothing to carry.
#[allow(clippy::large_enum_variant)]
enum Stage {
    /// No environment layer: the sections that still read the venue for a
    /// wallet, as their own window tests open them. It goes with the wallet.
    #[cfg_attr(not(test), allow(dead_code))]
    Without,
    /// No environment is open: the choosing screen, and no section.
    Choosing {
        view: Entity<Choosing>,
        _chosen: Subscription,
    },
    /// One environment is open, and everything shown is its.
    Open {
        environment: Entity<Environment>,
        /// The environment's whole book: every real account it holds.
        book: Entity<Book>,
        /// The book as Markets reads it: the positions and orders its
        /// panels show. Never drawn as a section of its own.
        account: Entity<Portfolio>,
        /// The environment's Markets, read from its galata-markets.
        markets: Entity<Markets>,
        /// What the book's positions pay and earn in funding.
        funding: Entity<BookFunding>,
        /// Hands Funding the book's positions and the watched markets'
        /// rates as each changes.
        _funding_inputs: Vec<gpui_kit::Subscription>,
        /// What the book's accounts did: trades, orders, funding, transfers.
        records: Entity<Records>,
        /// The environment's algos, read for as long as it is open.
        algos: Entity<Algos>,
        /// Squawk lives as long as the environment is open, so its clips
        /// play whichever section is showing.
        squawk: Entity<Squawk>,
        /// Which of the environment's sections is showing; `None` while a
        /// section that still reads the venue for the wallet is.
        room: Option<Room>,
        /// The user asked to switch while an order action awaited its
        /// answer, and has not yet confirmed leaving it.
        leaving: bool,
        _changes: Subscription,
        /// Tells the sections that send whether the environment answers.
        _guards: Subscription,
    },
}

/// The sections that read the open environment's galata-markets.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Room {
    /// The whole book: every real account.
    Portfolio,
    Markets,
    /// What the book's positions pay and earn in funding.
    Funding,
    /// What the book's accounts did.
    History,
    Algos,
    Squawk,
}

impl Room {
    /// The section's name on its tab.
    pub fn name(self) -> &'static str {
        match self {
            Room::Portfolio => "Portfolio",
            Room::Markets => "Markets",
            Room::Funding => "Funding",
            Room::History => "History",
            Room::Algos => "Algos",
            Room::Squawk => "Squawk",
        }
    }
}

/// What plays Squawk's clips: this Mac's audio, or nothing in a headless
/// test or a screenshot run.
fn player() -> Box<dyn crate::player::Player> {
    #[cfg(all(target_os = "macos", not(test), not(feature = "shot")))]
    {
        Box::new(crate::player::AvPlayer::default())
    }
    #[cfg(not(all(target_os = "macos", not(test), not(feature = "shot"))))]
    {
        Box::new(crate::player::Silent)
    }
}

pub struct Desk {
    stage: Stage,
    screen: Screen,
    /// The settings page, while it is open over the current screen. The
    /// screen underneath is kept, so closing settings returns to it as it was.
    settings: Option<(Entity<Settings>, Subscription)>,
    /// The connection to galata-watcher: held while an account is connected
    /// and a watcher is saved in settings, and never otherwise, so with
    /// nothing saved no request goes to any watcher.
    watcher: Option<Entity<WatcherLink>>,
    /// The Watcher section, for as long as there is a connection to show.
    watcher_section: Option<Entity<WatcherSection>>,
    /// The paper accounts galata-markets serves this desk (`paper-desk`),
    /// as last read; empty while galata-markets is not connected.
    paper_accounts: Vec<PaperAccount>,
    /// The paper account shown in place of the connected one, by alias.
    paper_shown: Option<String>,
    /// Reading the paper accounts.
    _paper_list: Task<()>,
}

impl Desk {
    /// The window with no environment layer, as the sections' own window
    /// tests open it until each section reads through galata-markets.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // A remembered account opens straight to its portfolio.
        let screen = match Core::get(cx).store.account() {
            Some(account) => Self::portfolio(account, None, window, cx),
            None => Screen::Connect(ConnectState::Idle { notice: None }),
        };
        #[allow(unused_mut)]
        let mut this = Self {
            stage: Stage::Without,
            screen,
            settings: None,
            watcher: None,
            watcher_section: None,
            paper_accounts: Vec::new(),
            paper_shown: None,
            _paper_list: Task::ready(()),
        };
        this.reconnect_watcher(window, cx);
        this.reload_paper(cx);
        #[cfg(feature = "shot")]
        if std::env::var("GALATA_DESK_SHOT_STATE")
            .unwrap_or_default()
            .split(',')
            .any(|kv| kv == "settings=1")
        {
            this.open_settings(window, cx);
        }
        this
    }

    /// The window as the app opens it: the choosing screen, and no section
    /// until the user opens an environment.
    pub fn with_environments(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let last = Core::get(cx).store.last_environment();
        let choosing = cx.new(|cx| Choosing::new(last, cx));
        let stage = Self::choosing_stage(choosing, window, cx);
        #[allow(unused_mut)]
        let mut this = Self {
            stage,
            screen: Screen::Connect(ConnectState::Idle { notice: None }),
            settings: None,
            watcher: None,
            watcher_section: None,
            paper_accounts: Vec::new(),
            paper_shown: None,
            _paper_list: Task::ready(()),
        };
        #[cfg(feature = "shot")]
        this.stage_for_shot(window, cx);
        this
    }

    /// `GALATA_DESK_SHOT_STATE`, comma-separated: `demo` opens an invented
    /// environment on its Algos section, with the algos that section stages
    /// for itself; `squawk=1` opens it on Squawk, with invented entries; `book=1` on
    /// Portfolio, with an invented book;
    /// `real=1` makes it one that trades real accounts. A screenshot run
    /// reads no galata-markets and remembers nothing.
    #[cfg(feature = "shot")]
    fn stage_for_shot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use galata_desk_core::discovery::{Environment as Found, Standing};
        use galata_desk_core::markets::Address;
        let state = std::env::var("GALATA_DESK_SHOT_STATE").unwrap_or_default();
        let has = |key: &str| state.split(',').any(|kv| kv == key);
        if ![
            "demo",
            "squawk=1",
            "book=1",
            "markets=1",
            "history=1",
            "funding=1",
        ]
        .into_iter()
        .any(has)
        {
            return;
        }
        let real = has("real=1");
        self.enter_environment(
            Found {
                device: "mac-one".into(),
                address: Address::on_this_mac(9),
                name: Some(if real { "production" } else { "development" }.into()),
                trades_real_accounts: Some(real),
                standing: Standing::Open {
                    state: Some("well".into()),
                },
            },
            window,
            cx,
        );
        if has("markets=1") {
            self.show_room(Room::Markets, cx);
        } else if has("funding=1") {
            self.show_room(Room::Funding, cx);
            if let Stage::Open { funding, .. } = &self.stage {
                funding.update(cx, |view, cx| view.stage_for_shot(cx));
            }
        } else if has("history=1") {
            self.show_room(Room::History, cx);
            if let Stage::Open { records, .. } = &self.stage {
                records.update(cx, |view, cx| view.stage_for_shot(cx));
            }
        } else if has("book=1") {
            if let Stage::Open { book, .. } = &self.stage {
                book.update(cx, |view, cx| view.stage_for_shot(cx));
            }
        } else if has("squawk=1") {
            self.show_room(Room::Squawk, cx);
            if let Stage::Open { squawk, .. } = &self.stage {
                squawk.update(cx, |view, cx| view.stage_for_shot(cx));
            }
        } else {
            self.show_room(Room::Algos, cx);
        }
    }

    fn choosing_stage(
        choosing: Entity<Choosing>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stage {
        let chosen = cx.subscribe_in(&choosing, window, |this, _, event, window, cx| {
            let ChoosingEvent::Chosen(found) = event;
            this.open_environment(found.clone(), window, cx);
        });
        Stage::Choosing {
            view: choosing,
            _chosen: chosen,
        }
    }

    /// Open the environment the user chose, and remember it by its name.
    fn open_environment(
        &mut self,
        found: galata_desk_core::discovery::Environment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(name) = &found.name {
            // A choice that could not be saved is still opened.
            let _ = Core::get(cx).store.remember_environment(name);
        }
        self.enter_environment(found, window, cx);
    }

    /// Build the environment and its sections.
    fn enter_environment(
        &mut self,
        found: galata_desk_core::discovery::Environment,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // As it states of itself: `None` where it does not say.
        let real = found.trades_real_accounts;
        let environment = cx.new(|cx| Environment::new(found, cx));
        let _changes = cx.observe(&environment, |_, _, cx| cx.notify());
        // The sections are built only now: nothing reads before a choice.
        // A screenshot run is given what it shows, and reads nothing.
        let client = (!cfg!(feature = "shot")).then(|| environment.read(cx).client());
        let named = (environment.read(cx).name(), real);
        let book = cx.new(|cx| {
            let mut book = Book::new(client.clone(), window, cx);
            book.set_environment(named.0, named.1);
            book
        });
        let held = cx.new(|cx| Portfolio::new_book(client.clone(), window, cx));
        // Position actions reached from Markets are the Portfolio section's:
        // it guards each by the position's account and sends it.
        let desk = cx.weak_entity();
        let environment_words = crate::environment::words(&environment.read(cx).name(), real);
        held.update(cx, |held, _| {
            held.set_environment(environment_words.clone());
            let (blocked, acting, close) = (book.downgrade(), book.downgrade(), book.downgrade());
            held.set_through_positions(crate::portfolio::ThroughPositions {
                blocked: std::rc::Rc::new(move |market, cx| {
                    blocked
                        .upgrade()
                        .and_then(|book| book.read(cx).position_blocked(market))
                }),
                acting: std::rc::Rc::new(move |cx| {
                    acting
                        .upgrade()
                        .is_some_and(|book| book.read(cx).action_in_progress())
                }),
                close: std::rc::Rc::new(move |market, window, cx| {
                    let _ = close.update(cx, |book, cx| book.open_close_in(market, window, cx));
                    // The form is the Portfolio section's, so it is shown.
                    let desk = desk.clone();
                    cx.defer(move |cx| {
                        let _ = desk.update(cx, |desk, cx| desk.show_room(Room::Portfolio, cx));
                    });
                }),
            });
        });
        // While the environment is not answering, nothing can be sent.
        let _guards = cx.observe(&environment, {
            let (book, held) = (book.clone(), held.clone());
            move |_, environment, cx| {
                let answering = environment.read(cx).answering();
                book.update(cx, |book, cx| book.set_answering(answering, cx));
                held.update(cx, |held, cx| held.set_answering(answering, cx));
            }
        });
        let markets = {
            // Always the environment's own client, a screenshot run's too:
            // without one Markets would read the venue.
            let (held, client) = (held.clone(), environment.read(cx).client());
            cx.new(|cx| Markets::new(held, Some(client), window, cx))
        };
        let records = cx.new(|cx| Records::new(client.clone(), window, cx));
        let funding = cx.new(|cx| BookFunding::new(client.clone(), window, cx));
        let funding_inputs = vec![
            cx.observe(&held, {
                let funding = funding.clone();
                move |_, held, cx| {
                    let held = held.read(cx);
                    // Nothing is handed over before the book is read.
                    let (Some(positions), Some(accounts)) =
                        (held.positions().map(<[_]>::to_vec), held.real_accounts())
                    else {
                        return;
                    };
                    funding.update(cx, |view, cx| view.set_positions(positions, accounts, cx));
                }
            }),
            cx.observe(&markets, {
                let funding = funding.clone();
                move |_, markets, cx| {
                    let rates = markets.read(cx).funding_rates(cx);
                    // A test or a screenshot run hands the view its rates;
                    // the markets there state none.
                    let staged = cfg!(any(test, feature = "shot"));
                    if !(staged && rates.is_empty()) {
                        funding.update(cx, |view, cx| view.set_rates(rates, cx));
                    }
                }
            }),
        ];
        let algos = cx.new(|cx| {
            let mut algos = Algos::new(client.clone(), window, cx);
            algos.set_environment(environment_words.clone());
            algos
        });
        let name = environment.read(cx).name();
        let squawk = cx.new(|cx| Squawk::new(player(), client, name, cx));
        let account = Core::get(cx).store.account();
        self.stage = Stage::Open {
            environment,
            book,
            account: held,
            markets,
            funding,
            _funding_inputs: funding_inputs,
            records,
            algos,
            squawk,
            // An environment opens on its book.
            room: Some(Room::Portfolio),
            leaving: false,
            _changes,
            _guards,
        };
        self.screen = match account {
            Some(account) => Self::portfolio(account, None, window, cx),
            None => Screen::Connect(ConnectState::Idle { notice: None }),
        };
        self.reconnect_watcher(window, cx);
        self.reload_paper(cx);
        cx.notify();
    }

    /// The sections that still read the venue for the wallet, in the top
    /// bar's order; none while no wallet is connected.
    fn wallet_sections(&self) -> Vec<Section> {
        if !matches!(self.screen, Screen::Connected { .. }) {
            return Vec::new();
        }
        // A paper account has no venue history: History reads the connected
        // wallet's, so it is not offered beside one.
        // An open environment has its own Markets, Funding and History,
        // which read its galata-markets: the wallet's are not offered
        // beside them.
        let open = matches!(self.stage, Stage::Open { .. });
        let mut sections = vec![Section::Portfolio];
        if !open {
            sections.extend([Section::Markets, Section::Funding]);
        }
        if self.paper_shown.is_none() && !open {
            sections.push(Section::History);
        }
        sections.push(Section::Risk);
        if self.watcher_section.is_some() {
            sections.push(Section::Watcher);
        }
        sections
    }

    /// Show Algos or Squawk.
    pub fn show_room(&mut self, to: Room, cx: &mut Context<Self>) {
        if let Stage::Open { room, .. } = &mut self.stage {
            *room = Some(to);
            cx.notify();
        }
    }

    /// The top bar's tab at `ix` was chosen: the book, Markets, Funding and
    /// History first, then the wallet's sections (one tab for the wallet while none is
    /// connected), then Algos and Squawk.
    pub(crate) fn show_tab(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        const FIRST: [Room; 4] = [Room::Portfolio, Room::Markets, Room::Funding, Room::History];
        let Some(ix) = ix.checked_sub(FIRST.len()) else {
            return self.show_room(FIRST[ix], cx);
        };
        let wallet = self.wallet_sections();
        let first_room = wallet.len().max(1);
        match ix.checked_sub(first_room) {
            Some(0) => self.show_room(Room::Algos, cx),
            Some(_) => self.show_room(Room::Squawk, cx),
            None => {
                if let Stage::Open { room, .. } = &mut self.stage {
                    *room = None;
                }
                match wallet.get(ix) {
                    Some(section) => self.show(*section, window, cx),
                    None => cx.notify(),
                }
            }
        }
    }

    /// The user asked to switch environment. With an order action awaiting
    /// its answer the desk says so, and leaves only once it is answered or
    /// the user confirms leaving it.
    pub fn ask_to_switch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Open {
            environment,
            leaving,
            ..
        } = &mut self.stage
        else {
            return;
        };
        if environment.read(cx).action_in_progress() && !*leaving {
            *leaving = true;
            cx.notify();
            return;
        }
        self.leave_environment(window, cx);
    }

    /// Stay in the environment after all.
    fn stay(&mut self, cx: &mut Context<Self>) {
        if let Stage::Open { leaving, .. } = &mut self.stage {
            *leaving = false;
            cx.notify();
        }
    }

    /// Drop the open environment and everything of its, then show the
    /// choosing screen. Nothing of the one left is shown again.
    fn leave_environment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Stage::Open {
            environment,
            squawk,
            ..
        } = &self.stage
        else {
            return;
        };
        let left = environment.read(cx).name();
        // What is playing stops now, not when the view is let go.
        squawk.update(cx, |view, _| view.leave());
        // Every section, stream and connection first; then the environment.
        self.settings = None;
        self.paper_shown = None;
        self.paper_accounts.clear();
        self._paper_list = Task::ready(());
        self.screen = Screen::Connect(ConnectState::Idle { notice: None });
        self.set_watcher_link(None, None, cx);
        let choosing = cx.new(|cx| Choosing::after_leaving(Some(left), cx));
        self.stage = Self::choosing_stage(choosing, window, cx);
        cx.notify();
    }

    /// The open environment's marker for the top bar: its name and, where
    /// it trades real accounts, a shape and a word as well as a colour.
    fn environment_marker(&self, cx: &mut Context<Self>) -> Option<gpui_kit::AnyElement> {
        let Stage::Open {
            environment,
            leaving,
            ..
        } = &self.stage
        else {
            return None;
        };
        let (name, real, answering) = {
            let e = environment.read(cx);
            (e.name(), e.trades_real_accounts(), e.answering())
        };
        let tone = if real {
            Palette::amber()
        } else {
            Palette::muted()
        };
        let mut marker = h_flex()
            .id("environment-marker")
            .gap_1()
            .px_2()
            .rounded(gpui_kit::px(5.))
            .bg(tone.opacity(0.16))
            .text_color(tone)
            .text_size(gpui_kit::px(11.5))
            .font_weight(gpui_kit::FontWeight::SEMIBOLD);
        if real {
            marker = marker.child("\u{25B2}").child("REAL ACCOUNTS");
        }
        marker = marker.child(gpui_kit::SharedString::from(name.clone()));
        if !answering {
            marker = marker.child("NOT ANSWERING");
        }
        let mut row = h_flex().gap_2().child(marker.test_support()).child(
            Button::new("switch-environment")
                .ghost()
                .small()
                .label("Switch")
                .tooltip("Leave this environment and choose another")
                .on_click(cx.listener(|this, _, window, cx| this.ask_to_switch(window, cx))),
        );
        if *leaving {
            row = row
                .child(
                    div()
                        .id("switch-in-progress")
                        .text_size(gpui_kit::px(12.))
                        .text_color(Palette::amber())
                        .child(gpui_kit::SharedString::from(format!(
                            "An order action on {name} is awaiting its answer."
                        )))
                        .test_support(),
                )
                .child(
                    Button::new("switch-anyway")
                        .small()
                        .label("Leave it and switch")
                        .on_click(
                            cx.listener(|this, _, window, cx| this.leave_environment(window, cx)),
                        ),
                )
                .child(
                    Button::new("switch-stay")
                        .ghost()
                        .small()
                        .label("Stay")
                        .on_click(cx.listener(|this, _, _, cx| this.stay(cx))),
                );
        }
        Some(row.into_any_element())
    }

    /// Show the settings page over the current screen.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        let view = cx.new(|cx| Settings::new(window, cx));
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            SettingsEvent::Network(network) => this.set_network(*network, window, cx),
            SettingsEvent::MainnetTrading(allowed) => this.set_mainnet_trading(*allowed, cx),
            SettingsEvent::QuickSizes(list) => this.set_quick_sizes(list.clone(), cx),
            SettingsEvent::Watcher(url) => this.set_watcher(url.clone(), window, cx),
            SettingsEvent::Markets(url) => this.set_markets(url.clone(), cx),
            SettingsEvent::Link => this.relink(cx),
            SettingsEvent::Done => this.close_settings(cx),
        });
        let link = self.watcher.clone();
        let environment = match &self.stage {
            Stage::Open { environment, .. } => Some(environment.read(cx).name()),
            _ => None,
        };
        view.update(cx, |view, cx| {
            view.set_environment(environment);
            view.set_link(link, cx)
        });
        self.settings = Some((view, events));
        cx.notify();
    }

    /// Read the book's risk from this galata-markets from now on, or from
    /// none, and remember it.
    fn set_markets(
        &mut self,
        url: Option<galata_desk_core::risk::MarketsUrl>,
        cx: &mut Context<Self>,
    ) {
        cx.global_mut::<Core>().markets_url = url;
        let core = Core::get(cx);
        // A choice that could not be saved still applies until the app quits.
        let _ = core.store.save_settings(&core.settings());
        self.reload_paper(cx);
        if let Screen::Connected { risk, markets, .. } = &self.screen {
            risk.update(cx, |risk, cx| risk.reconnect(cx));
            // And the shared watchlist, which is galata-markets' too.
            if let Some(markets) = markets {
                markets.update(cx, |view, cx| view.reconnect_shared(cx));
            }
        }
    }

    /// Connect to this watcher from now on, or to none, and remember it.
    fn set_watcher(
        &mut self,
        url: Option<galata_desk_core::watcher::WatcherUrl>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.global_mut::<Core>().watcher_url = url;
        let core = Core::get(cx);
        // A choice that could not be saved still applies until the app quits.
        let _ = core.store.save_settings(&core.settings());
        self.reconnect_watcher(window, cx);
    }

    /// Hold a connection to the saved watcher while an account is connected,
    /// a new one each time this is called, and none otherwise; and hand it to
    /// every view that shows the watcher.
    fn reconnect_watcher(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // An open environment names its own watcher: galata-markets forwards
        // to it, and nothing of the watcher's is kept on this Mac.
        let client = match &self.stage {
            Stage::Open { environment, .. } => Some(galata_desk_core::watcher::Client::through(
                environment.read(cx).client(),
            )),
            _ => {
                let core = Core::get(cx);
                let token = core.secrets.get(WATCHER_TOKEN_NAME).ok().flatten();
                core.watcher_url
                    .clone()
                    .zip(token)
                    .map(|(url, token)| galata_desk_core::watcher::Client::new(url, token))
            }
        };
        let (link, section) = match (&self.screen, client) {
            (Screen::Connected { .. }, Some(client)) => {
                let link = WatcherLink::start_with(client, cx);
                let section = {
                    let link = link.clone();
                    cx.new(|cx| WatcherSection::new(link, window, cx))
                };
                (Some(link), Some(section))
            }
            _ => (None, None),
        };
        self.set_watcher_link(link, section, cx);
    }

    /// Hand `link` to every view that shows the watcher. Without one, the
    /// Watcher section goes, and the window leaves it if it was shown.
    fn set_watcher_link(
        &mut self,
        link: Option<Entity<WatcherLink>>,
        section: Option<Entity<WatcherSection>>,
        cx: &mut Context<Self>,
    ) {
        self.watcher = link.clone();
        self.watcher_section = section;
        if self.watcher_section.is_none()
            && let Screen::Connected { section, .. } = &mut self.screen
            && *section == Section::Watcher
        {
            *section = Section::Portfolio;
        }
        if let Some((settings, _)) = &self.settings {
            let link = link.clone();
            settings.update(cx, |view, cx| view.set_link(link, cx));
        }
        if let Screen::Connected {
            markets: Some(markets),
            ..
        } = &self.screen
        {
            let link = link.clone();
            markets.update(cx, |view, cx| view.set_watcher(link, cx));
        }
        if let Stage::Open { markets, .. } = &self.stage {
            markets.update(cx, |view, cx| view.set_watcher(link, cx));
        }
        cx.notify();
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
        // A key may have been saved or removed while settings was open.
        self.reconsider_trading(cx);
        cx.notify();
    }

    /// Allow or forbid order actions on the main network, and remember it.
    fn set_mainnet_trading(&mut self, allowed: bool, cx: &mut Context<Self>) {
        cx.global_mut::<Core>().allow_mainnet_trading = allowed;
        let core = Core::get(cx);
        let _ = core.store.save_settings(&core.settings());
        self.reconsider_trading(cx);
        cx.notify();
    }

    /// Use these quick sizes in the order ticket from now on, and remember
    /// them. A list that could not be saved still applies until the app quits.
    fn set_quick_sizes(&mut self, list: QuickSizes, cx: &mut Context<Self>) {
        cx.global_mut::<Core>().quick_sizes = list;
        let core = Core::get(cx);
        let _ = core.store.save_settings(&core.settings());
        // The page's preview shows the list in use.
        if let Some((settings, _)) = &self.settings {
            settings.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    /// Have the portfolio look again at whether orders can be acted on.
    fn reconsider_trading(&mut self, cx: &mut Context<Self>) {
        if let Screen::Connected { portfolio, .. } = &self.screen {
            portfolio.update(cx, |view, cx| view.reconsider_trading(cx));
        }
    }

    /// Show another network from now on: remember the choice, and build the
    /// connected sections afresh, since each reads the venue's addresses and
    /// opens its connections when it is created.
    fn set_network(&mut self, network: Network, window: &mut Window, cx: &mut Context<Self>) {
        if Core::get(cx).network == network {
            return;
        }
        cx.global_mut::<Core>().network = network;
        // A choice that could not be saved still applies until the app quits.
        let core = Core::get(cx);
        let _ = core.store.save_settings(&core.settings());
        if matches!(self.screen, Screen::Connected { .. })
            && let Some(account) = Core::get(cx).store.account()
        {
            self.paper_shown = None;
            self.screen = Self::portfolio(account, None, window, cx);
            self.reconnect_watcher(window, cx);
        }
        // Each network has its own API key.
        if let Some((settings, _)) = &self.settings {
            settings.update(cx, |view, cx| view.reload(cx));
        }
        cx.notify();
    }

    /// galata-markets' paper client, where an address and a token are saved.
    fn paper_client(cx: &App) -> Option<paper::Client> {
        let core = Core::get(cx);
        let token = core.secrets.get(MARKETS_TOKEN_NAME).ok().flatten()?;
        Some(paper::Client::new(core.markets_url.clone()?, token))
    }

    /// **Give a real portfolio its strategies' source**: galata-markets, the
    /// wallet's link, and the real accounts galata-markets serves the desk,
    /// read once.
    fn link_strategies(
        view: &Entity<Portfolio>,
        wallet: &galata_desk_core::connect::Address,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = Self::paper_client(cx) else {
            return;
        };
        let linked = Core::get(cx).store.link(wallet);
        let real = crate::portfolio::strategies::Real {
            client: Some(client.clone()),
            linked,
            others: Vec::new(),
            writer: None,
            storer: None,
        };
        view.update(cx, |v, cx| v.set_real(real, cx));
        if cfg!(test) {
            return;
        }
        let runtime = Core::get(cx).runtime.clone();
        let view = view.downgrade();
        cx.spawn(async move |_, cx| {
            let read = runtime.spawn(async move { client.real_accounts().await });
            if let Ok(Ok(others)) = read.await {
                let _ = view.update(cx, |v, cx| v.set_real_accounts(others, cx));
            }
        })
        .detach();
    }

    /// The wallet's link changed: the connected account's portfolio reads
    /// its strategies under the new one.
    fn relink(&mut self, cx: &mut Context<Self>) {
        if self.paper_shown.is_some() {
            return;
        }
        let Some(account) = Core::get(cx).store.account() else {
            return;
        };
        if let Screen::Connected { portfolio, .. } = &self.screen {
            let portfolio = portfolio.clone();
            Self::link_strategies(&portfolio, &account.address, cx);
        }
    }

    /// Read again which paper accounts galata-markets serves this desk.
    fn reload_paper(&mut self, cx: &mut Context<Self>) {
        let Some(client) = Self::paper_client(cx) else {
            self.paper_accounts.clear();
            cx.notify();
            return;
        };
        // The headless tests set the accounts directly, and a screenshot
        // names no paper account: the pictures are published.
        if cfg!(test) || cfg!(feature = "shot") {
            return;
        }
        let runtime = Core::get(cx).runtime.clone();
        self._paper_list = cx.spawn(async move |this, cx| {
            let read = runtime.spawn(async move { client.accounts().await });
            let accounts = read.await.ok().and_then(Result::ok).unwrap_or_default();
            let _ = this.update(cx, |this, cx| this.set_paper_accounts(accounts, cx));
        });
    }

    /// The paper accounts the desk may show.
    pub fn set_paper_accounts(&mut self, accounts: Vec<PaperAccount>, cx: &mut Context<Self>) {
        self.paper_accounts = accounts;
        cx.notify();
    }

    /// **Show a paper account, or the connected one** (`paper-desk`): the
    /// screen is built again around it, in the Portfolio section. An open
    /// ticket goes with the screen it was opened on, so a paper order is never
    /// carried over to the real account, nor the reverse.
    pub fn show_account(
        &mut self,
        alias: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(account) = Core::get(cx).store.account() else {
            return;
        };
        let paper = alias.as_ref().and_then(|alias| {
            let account = self
                .paper_accounts
                .iter()
                .find(|a| &a.alias == alias)?
                .clone();
            Some((account, Self::paper_client(cx)?))
        });
        self.paper_shown = paper.as_ref().map(|(a, _)| a.alias.clone());
        self.screen = Self::portfolio(account, paper, window, cx);
        cx.notify();
    }

    fn portfolio(
        account: Account,
        paper: Option<(PaperAccount, paper::Client)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Screen {
        let address = account.address.as_str().to_string();
        let real = paper.is_none();
        let wallet = account.address.clone();
        let view = cx.new(|cx| match paper {
            Some((paper, client)) => {
                Portfolio::new_paper(account.address, paper, client, window, cx)
            }
            None => Portfolio::new(account.address, window, cx),
        });
        // The connected wallet's strategies, where galata-markets is
        // connected: by the galata account it is linked to
        // (`strategy-account-link`).
        if real {
            Self::link_strategies(&view, &wallet, cx);
        }
        let events = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            PortfolioEvent::Disconnect => this.disconnect(cx),
            PortfolioEvent::OpenSettings => this.open_settings(window, cx),
        });
        // The window draws the portfolio's freshness and footer itself, in
        // every section, so it redraws when the portfolio changes.
        let changes = cx.observe(&view, |_, _, cx| cx.notify());
        let funding = cx.new(|cx| Funding::new(view.clone(), cx));
        let history = {
            let portfolio = view.clone();
            cx.new(|cx| History::new(portfolio, address, window, cx))
        };
        // The book's risk is galata-markets', not this account's.
        let risk = cx.new(Risk::new);
        #[allow(unused_mut)]
        let mut screen = Screen::Connected {
            section: Section::Portfolio,
            portfolio: view,
            funding,
            history,
            risk,
            markets: None,
            _events: [events, changes],
        };
        #[cfg(feature = "shot")]
        if std::env::var("GALATA_DESK_SHOT_STATE")
            .unwrap_or_default()
            .split(',')
            .any(|kv| kv == "section=markets")
        {
            Self::open_section(&mut screen, Section::Markets, None, window, cx);
        }
        #[cfg(feature = "shot")]
        if std::env::var("GALATA_DESK_SHOT_STATE")
            .unwrap_or_default()
            .split(',')
            .any(|kv| kv == "section=funding")
        {
            Self::open_section(&mut screen, Section::Funding, None, window, cx);
        }
        #[cfg(feature = "shot")]
        if std::env::var("GALATA_DESK_SHOT_STATE")
            .unwrap_or_default()
            .split(',')
            .any(|kv| kv == "section=history")
        {
            Self::open_section(&mut screen, Section::History, None, window, cx);
        }
        screen
    }

    /// Show a section, creating the Markets view on its first use.
    fn open_section(
        screen: &mut Screen,
        to: Section,
        through: Option<galata_desk_core::markets::Client>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Screen::Connected {
            section,
            portfolio,
            funding,
            history,
            markets,
            ..
        } = screen
        {
            if to == Section::Markets && markets.is_none() {
                let portfolio = portfolio.clone();
                let view = cx.new(|cx| Markets::new(portfolio, through, window, cx));
                let (history, funding) = (history.clone(), funding.clone());
                view.update(cx, |view, cx| view.set_sources(history, funding, cx));
                *markets = Some(view);
            }
            // The watchlist may have changed in Markets since Funding was
            // last shown.
            if to == Section::Funding {
                funding.update(cx, |view, cx| view.refresh_watchlist(cx));
            }
            // History loads and refreshes only while it is shown.
            if (to == Section::History) != (*section == Section::History) {
                history.update(cx, |view, cx| view.set_shown(to == Section::History, cx));
            }
            *section = to;
        }
    }

    pub fn show(&mut self, to: Section, window: &mut Window, cx: &mut Context<Self>) {
        if to == Section::Watcher && self.watcher_section.is_none() {
            return;
        }
        let opening_markets = matches!(&self.screen, Screen::Connected { markets: None, .. })
            && to == Section::Markets;
        // With an environment open, Markets reads its galata-markets. A
        // screenshot run reads nothing.
        let through = match &self.stage {
            Stage::Open { environment, .. } if !cfg!(feature = "shot") => {
                Some(environment.read(cx).client())
            }
            _ => None,
        };
        Self::open_section(&mut self.screen, to, through, window, cx);
        // A Markets view made just now learns of the watcher.
        if opening_markets
            && let Screen::Connected {
                markets: Some(markets),
                ..
            } = &self.screen
        {
            let link = self.watcher.clone();
            markets.update(cx, |view, cx| view.set_watcher(link, cx));
        }
        cx.notify();
    }

    fn idle(&mut self, notice: Option<&str>, cx: &mut Context<Self>) {
        self.screen = Screen::Connect(ConnectState::Idle {
            notice: notice.map(|n| n.to_string().into()),
        });
        self.set_watcher_link(None, None, cx);
    }

    /// Forget the account and go back to the connect screen. Dropping the
    /// portfolio view stops its refreshing.
    fn disconnect(&mut self, cx: &mut Context<Self>) {
        let notice = Core::get(cx)
            .store
            .forget()
            .err()
            .map(|e| format!("The stored account could not be removed: {e}"));
        self.idle(notice.as_deref(), cx);
    }

    pub fn cancel_connect(&mut self, cx: &mut Context<Self>) {
        // Replacing the state drops the task that holds the attempt.
        self.idle(None, cx);
    }

    pub fn start_connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let runtime = core.runtime.clone();
        let project_id = core.store.project_id();

        let task = cx.spawn_in(window, async move |this, cx| {
            // The bridge needs the I/O runtime to listen; this executor only
            // waits for what it reports.
            let started = runtime.spawn(Attempt::start(project_id)).await;
            let mut attempt = match started {
                Ok(Ok(attempt)) => attempt,
                Ok(Err(error)) => {
                    let _ = this.update(cx, |this, cx| this.idle(Some(&error.to_string()), cx));
                    return;
                }
                Err(_) => {
                    let _ = this.update(cx, |this, cx| {
                        this.idle(Some("The local connection server could not start."), cx)
                    });
                    return;
                }
            };

            let url = attempt.url().to_string();
            let waiting = this.update(cx, |this, cx| {
                if let Screen::Connect(ConnectState::Starting { _task }) = std::mem::replace(
                    &mut this.screen,
                    Screen::Connect(ConnectState::Idle { notice: None }),
                ) {
                    this.screen = Screen::Connect(ConnectState::Waiting {
                        url: url.clone().into(),
                        rejected: None,
                        _task,
                    });
                    cx.open_url(&url);
                    cx.notify();
                    true
                } else {
                    false
                }
            });
            if !matches!(waiting, Ok(true)) {
                return;
            }

            while let Some(event) = attempt.next_event().await {
                let done = this.update_in(cx, |this, window, cx| {
                    this.on_attempt_event(event, window, cx)
                });
                if !matches!(done, Ok(false)) {
                    return;
                }
            }
        });
        self.screen = Screen::Connect(ConnectState::Starting { _task: task });
        cx.notify();
    }

    /// Returns whether the attempt is over.
    fn on_attempt_event(
        &mut self,
        event: AttemptEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match event {
            AttemptEvent::Rejected(_) => {
                if let Screen::Connect(ConnectState::Waiting { rejected, .. }) = &mut self.screen {
                    *rejected = Some(
                        "The proof did not match: the signature was not made by the address the wallet reported. The account was not connected. You can try again in the browser page."
                            .into(),
                    );
                    cx.notify();
                }
                false
            }
            AttemptEvent::Expired => {
                self.idle(
                    Some("The connection attempt expired after five minutes. Start again."),
                    cx,
                );
                true
            }
            AttemptEvent::Connected(address) => {
                let account = Account::proven_now(address);
                let stored = Core::get(cx).store.remember(&account);
                self.paper_shown = None;
                self.screen = Self::portfolio(account, None, window, cx);
                self.reconnect_watcher(window, cx);
                if let (Err(error), Screen::Connected { portfolio, .. }) = (stored, &self.screen) {
                    portfolio.update(cx, |view, cx| {
                        view.warn(
                            format!("The account could not be remembered for next launch: {error}"),
                            cx,
                        )
                    });
                }
                // Bring the app forward: the user is looking at the browser.
                cx.activate(true);
                window.activate_window();
                cx.notify();
                true
            }
        }
    }
}

impl Section {
    /// The section's name on its tab.
    pub fn name(self) -> &'static str {
        match self {
            Section::Portfolio => "Portfolio",
            Section::Markets => "Markets",
            Section::Funding => "Funding",
            Section::History => "History",
            Section::Risk => "Risk",
            Section::Watcher => "Watcher",
        }
    }
}

impl Desk {
    /// **Which account is shown** (`paper-desk`): the connected wallet and each
    /// paper account galata-markets serves this desk. With galata-markets not
    /// connected, the desk says paper trading needs it.
    fn account_picker(&self, cx: &mut Context<Self>) -> gpui_kit::AnyElement {
        if self.paper_accounts.is_empty() {
            let connected = Self::paper_client(cx).is_some();
            return Button::new("paper-unavailable")
                .ghost()
                .small()
                .label("Paper")
                .disabled(true)
                .tooltip(if connected {
                    "No paper account: create one through galata-markets"
                } else {
                    "Paper trading needs galata-markets: connect it in Settings"
                })
                .into_any_element();
        }
        let mut names = vec!["Wallet".to_string()];
        names.extend(self.paper_accounts.iter().map(PaperAccount::label));
        let chosen = self
            .paper_shown
            .as_ref()
            .and_then(|alias| self.paper_accounts.iter().position(|a| &a.alias == alias))
            .map_or(0, |i| i + 1);
        let aliases: Vec<String> = self
            .paper_accounts
            .iter()
            .map(|a| a.alias.clone())
            .collect();
        TabBar::new("account-picker")
            .segmented()
            .small()
            .selected_index(chosen)
            .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                let alias = ix.checked_sub(1).and_then(|i| aliases.get(i).cloned());
                if alias != this.paper_shown {
                    this.show_account(alias, window, cx);
                }
            }))
            .children(names)
            .into_any_element()
    }
}

impl Render for Desk {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = h_flex()
            .gap_2()
            // The family's mark: the Galata Tower.
            .child(
                gpui_kit::svg()
                    .path(crate::theme::LOGO)
                    .size(gpui_kit::px(18.))
                    .flex_shrink_0()
                    .text_color(Palette::text()),
            )
            .child(
                div()
                    .text_color(Palette::amber())
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child("galata"),
            )
            .child(div().text_color(Palette::muted()).child("desk"))
            // Never leave it in doubt that this is not the real venue.
            .when(Core::get(cx).network.is_testnet(), |d| {
                d.child(
                    div()
                        .id("testnet-badge")
                        .ml_1()
                        .px_2()
                        .rounded(gpui_kit::px(5.))
                        .bg(Palette::amber().opacity(0.16))
                        .text_color(Palette::amber())
                        .text_size(gpui_kit::px(11.5))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child("TESTNET")
                        .test_support(),
                )
            })
            // Nor that this is not a real account.
            .when(self.paper_shown.is_some() && self.settings.is_none(), |d| {
                d.child(
                    div()
                        .id("paper-badge")
                        .ml_1()
                        .px_2()
                        .rounded(gpui_kit::px(5.))
                        .bg(Palette::amber().opacity(0.16))
                        .text_color(Palette::amber())
                        .text_size(gpui_kit::px(11.5))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child("PAPER")
                        .test_support(),
                )
            });
        let settings_button = Button::new("settings")
            .small()
            .ghost()
            .icon(Icon::new(IconName::Settings))
            .tooltip("Settings")
            .on_click(cx.listener(|this, _, window, cx| {
                if this.settings.is_some() {
                    this.close_settings(cx);
                } else {
                    this.open_settings(window, cx);
                }
            }));

        let (switch, bar_end, body, footer) = match &self.screen {
            Screen::Connect(state) => (
                None,
                None,
                connect::render(state, cx).into_any_element(),
                None,
            ),
            Screen::Connected {
                section,
                portfolio,
                funding,
                history,
                risk,
                markets,
                ..
            } => {
                let sections = self.wallet_sections();
                let names: Vec<&'static str> = sections.iter().map(|s| s.name()).collect();
                let chosen = sections.iter().position(|s| s == section).unwrap_or(0);
                let switch = TabBar::new("sections")
                    .segmented()
                    .small()
                    .selected_index(chosen)
                    .on_click(cx.listener(move |this, ix: &usize, window, cx| {
                        let to = sections.get(*ix).copied().unwrap_or(Section::Portfolio);
                        this.show(to, window, cx);
                    }))
                    .children(names);
                let account = portfolio.update(cx, |view, cx| view.account_controls(cx));
                // The current section says how fresh it is; the account is
                // the same in both.
                let (status, body) = match (section, markets) {
                    (Section::Markets, Some(markets)) => (
                        markets.update(cx, |view, cx| view.status(cx)),
                        // The order ticket opens from here and is the
                        // portfolio's dialog: draw it over the section.
                        div()
                            .relative()
                            .size_full()
                            .child(markets.clone())
                            .children(
                                portfolio
                                    .update(cx, |view, cx| view.dialog_layer(cx))
                                    .map(|dialog| deferred(dialog).with_priority(3)),
                            )
                            .into_any_element(),
                    ),
                    // Funding's positions and rates are the portfolio's.
                    (Section::Funding, _) => (
                        portfolio.update(cx, |view, cx| view.freshness(cx)),
                        funding.clone().into_any_element(),
                    ),
                    (Section::History, _) => (
                        portfolio.update(cx, |view, cx| view.freshness(cx)),
                        history.clone().into_any_element(),
                    ),
                    (Section::Risk, _) => (
                        portfolio.update(cx, |view, cx| view.freshness(cx)),
                        risk.clone().into_any_element(),
                    ),
                    (Section::Watcher, _) if self.watcher_section.is_some() => (
                        portfolio.update(cx, |view, cx| view.freshness(cx)),
                        self.watcher_section.clone().unwrap().into_any_element(),
                    ),
                    _ => (
                        portfolio.update(cx, |view, cx| view.freshness(cx)),
                        portfolio.clone().into_any_element(),
                    ),
                };
                let end = h_flex()
                    .gap_2()
                    .child(status)
                    .child(self.account_picker(cx))
                    .child(account)
                    .into_any_element();
                // The account in one line, under whichever section is shown.
                let footer = portfolio.read(cx).footer();
                (Some(switch), Some(end), body, Some(footer))
            }
        };

        // Until an environment is open the choosing screen is all there is.
        // Once one is, Algos and Squawk sit beside the wallet's sections.
        let (switch, bar_end, body, footer) = match &self.stage {
            Stage::Choosing { view, .. } => (None, None, view.clone().into_any_element(), None),
            Stage::Open {
                book,
                account,
                markets,
                funding,
                records,
                algos,
                squawk,
                room,
                ..
            } => {
                let wallet = self.wallet_sections();
                // The book is the environment's Portfolio. The wallet's own
                // portfolio, which still reads the venue, is named apart
                // from it until that path is removed.
                let mut names: Vec<&'static str> = vec![
                    Room::Portfolio.name(),
                    Room::Markets.name(),
                    Room::Funding.name(),
                    Room::History.name(),
                ];
                match wallet.is_empty() {
                    true => names.push("Wallet"),
                    false => names.extend(wallet.iter().map(|s| match s {
                        Section::Portfolio => "Wallet",
                        other => other.name(),
                    })),
                }
                let first_room = names.len();
                names.extend([Room::Algos.name(), Room::Squawk.name()]);
                let chosen = match (room, &self.screen) {
                    (Some(Room::Portfolio), _) => 0,
                    (Some(Room::Markets), _) => 1,
                    (Some(Room::Funding), _) => 2,
                    (Some(Room::History), _) => 3,
                    (Some(Room::Algos), _) => first_room,
                    (Some(Room::Squawk), _) => first_room + 1,
                    (None, Screen::Connected { section, .. }) => {
                        4 + wallet.iter().position(|s| s == section).unwrap_or(0)
                    }
                    (None, Screen::Connect(_)) => 4,
                };
                let tabs = TabBar::new("sections")
                    .segmented()
                    .small()
                    .selected_index(chosen)
                    .on_click(cx.listener(|this, ix: &usize, window, cx| {
                        this.show_tab(*ix, window, cx);
                    }))
                    .children(names);
                match room {
                    None => (Some(tabs), bar_end, body, footer),
                    Some(shown) => {
                        let (status, last_read) = match shown {
                            Room::Portfolio => (book.read(cx).status_mark(), String::new()),
                            Room::Markets => (
                                markets.update(cx, |view, cx| view.status(cx)),
                                String::new(),
                            ),
                            Room::Funding => (funding.read(cx).status_mark(), String::new()),
                            Room::History => (records.read(cx).status_mark(), String::new()),
                            _ => (algos.read(cx).status(), algos.read(cx).last_read()),
                        };
                        let voice = squawk.read(cx).status();
                        let footer = h_flex()
                            .id("footer")
                            .h(gpui_kit::px(30.))
                            .px_4()
                            .gap_4()
                            .border_t_1()
                            .border_color(Palette::line())
                            .text_size(gpui_kit::px(12.))
                            .text_color(Palette::muted())
                            .child(div().font_family(crate::theme::MONO).child(last_read))
                            // The voice service's connection, apart from
                            // galata-markets'.
                            .child(div().id("voice-status").child(voice).test_support())
                            .test_support()
                            .into_any_element();
                        let body = match shown {
                            Room::Portfolio => book.clone().into_any_element(),
                            // The order ticket is the account's dialog:
                            // drawn over the section it opens from.
                            Room::Markets => div()
                                .relative()
                                .size_full()
                                .child(markets.clone())
                                .children(
                                    account
                                        .update(cx, |view, cx| view.dialog_layer(cx))
                                        .map(|dialog| deferred(dialog).with_priority(3)),
                                )
                                .into_any_element(),
                            Room::Funding => funding.clone().into_any_element(),
                            Room::History => records.clone().into_any_element(),
                            Room::Algos => algos.clone().into_any_element(),
                            Room::Squawk => squawk.clone().into_any_element(),
                        };
                        (Some(tabs), Some(status), body, Some(footer))
                    }
                }
            }
            Stage::Without => (switch, bar_end, body, footer),
        };
        let marker = self.environment_marker(cx);

        // Settings is drawn over whichever screen is current, which stays as
        // it is underneath.
        let (switch, body) = match &self.settings {
            Some((settings, _)) => (None, settings.clone().into_any_element()),
            None => (switch, body),
        };

        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                TitleBar::new()
                    .child(
                        h_flex()
                            .gap_4()
                            .child(title)
                            .children(marker)
                            .children(switch),
                    )
                    .child(div().flex_1())
                    .children(bar_end)
                    .child(settings_button),
            )
            .child(div().flex_1().min_h_0().child(body))
            .children(footer)
    }
}

#[cfg(test)]
impl Desk {
    /// The choosing screen, while no environment is open.
    pub fn choosing_view(&self) -> Option<Entity<Choosing>> {
        match &self.stage {
            Stage::Choosing { view, .. } => Some(view.clone()),
            _ => None,
        }
    }

    /// The Portfolio section of the open environment: its whole book.
    pub fn book_view(&self) -> Entity<Book> {
        match &self.stage {
            Stage::Open { book, .. } => book.clone(),
            _ => panic!("no environment is open"),
        }
    }

    /// Markets of the open environment, which reads its galata-markets.
    pub fn environment_markets(&self) -> Entity<Markets> {
        match &self.stage {
            Stage::Open { markets, .. } => markets.clone(),
            _ => panic!("no environment is open"),
        }
    }

    /// Funding of the open environment.
    pub fn book_funding_view(&self) -> Entity<BookFunding> {
        match &self.stage {
            Stage::Open { funding, .. } => funding.clone(),
            _ => panic!("no environment is open"),
        }
    }

    /// History of the open environment.
    pub fn records_view(&self) -> Entity<Records> {
        match &self.stage {
            Stage::Open { records, .. } => records.clone(),
            _ => panic!("no environment is open"),
        }
    }

    /// The book as the environment's Markets reads it.
    pub fn environment_account(&self) -> Entity<Portfolio> {
        match &self.stage {
            Stage::Open { account, .. } => account.clone(),
            _ => panic!("no environment is open"),
        }
    }

    /// The Algos section of the open environment.
    pub fn algos_view(&self) -> Entity<Algos> {
        match &self.stage {
            Stage::Open { algos, .. } => algos.clone(),
            _ => panic!("no environment is open"),
        }
    }

    /// Squawk of the open environment.
    pub fn squawk_view(&self) -> Entity<Squawk> {
        match &self.stage {
            Stage::Open { squawk, .. } => squawk.clone(),
            _ => panic!("no environment is open"),
        }
    }

    /// Which of the environment's own sections is showing.
    pub fn room(&self) -> Option<Room> {
        match &self.stage {
            Stage::Open { room, .. } => *room,
            _ => None,
        }
    }

    /// The open environment.
    pub fn environment(&self) -> Option<Entity<Environment>> {
        match &self.stage {
            Stage::Open { environment, .. } => Some(environment.clone()),
            _ => None,
        }
    }

    /// The settings page, while it is open.
    pub fn settings_view(&self) -> Option<Entity<Settings>> {
        self.settings.as_ref().map(|(view, _)| view.clone())
    }

    /// The portfolio view, when an account is connected.
    pub fn portfolio_view(&self) -> Option<Entity<Portfolio>> {
        match &self.screen {
            Screen::Connected { portfolio, .. } => Some(portfolio.clone()),
            Screen::Connect(_) => None,
        }
    }

    /// The Funding view, when an account is connected.
    pub fn funding_view(&self) -> Option<Entity<Funding>> {
        match &self.screen {
            Screen::Connected { funding, .. } => Some(funding.clone()),
            Screen::Connect(_) => None,
        }
    }

    /// The History view, when an account is connected.
    pub fn history_view(&self) -> Option<Entity<History>> {
        match &self.screen {
            Screen::Connected { history, .. } => Some(history.clone()),
            Screen::Connect(_) => None,
        }
    }

    /// The Risk view, when an account is connected.
    pub fn risk_view(&self) -> Option<Entity<Risk>> {
        match &self.screen {
            Screen::Connected { risk, .. } => Some(risk.clone()),
            Screen::Connect(_) => None,
        }
    }

    /// The Markets view, once Markets has been opened.
    pub fn markets_view(&self) -> Option<Entity<Markets>> {
        match &self.screen {
            Screen::Connected { markets, .. } => markets.clone(),
            Screen::Connect(_) => None,
        }
    }

    /// The connection to the watcher, while there is one.
    pub fn watcher_link(&self) -> Option<Entity<WatcherLink>> {
        self.watcher.clone()
    }

    /// The Watcher section, while a watcher is connected.
    pub fn watcher_section(&self) -> Option<Entity<WatcherSection>> {
        self.watcher_section.clone()
    }

    /// Which section is shown, when an account is connected.
    pub fn section(&self) -> Option<Section> {
        match &self.screen {
            Screen::Connected { section, .. } => Some(*section),
            Screen::Connect(_) => None,
        }
    }
}
