//! The window: the choosing screen until the user opens an environment,
//! then that environment's sections, every one read through its
//! galata-markets (`desk-connection`).

use galata_desk_core::store::QuickSizes;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::{ActiveTheme, Icon, IconName, Sizable, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Subscription, TestSupportExt, Window, deferred, div};

use crate::Core;
use crate::algos::Algos;
use crate::book::Book;
use crate::book_funding::BookFunding;
use crate::choosing::{Choosing, ChoosingEvent};
use crate::environment::Environment;
use crate::markets::Markets;
use crate::portfolio::Portfolio;
use crate::records::Records;
use crate::risk::Risk;
use crate::settings::{Settings, SettingsEvent};
use crate::squawk::Squawk;
use crate::theme::Palette;
use crate::watcher::WatcherSection;
use crate::watcher_link::WatcherLink;

/// Where the window stands with environments (`desk-connection`).
// One per window: the open environment's size costs nothing to carry.
#[allow(clippy::large_enum_variant)]
enum Stage {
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
        /// The book's risk, read through the environment.
        risk: Entity<Risk>,
        /// The environment's watcher, reached through its galata-markets,
        /// and the section that shows it.
        watcher_link: Entity<WatcherLink>,
        watcher: Entity<WatcherSection>,
        /// The environment's algos, read for as long as it is open.
        algos: Entity<Algos>,
        /// Squawk lives as long as the environment is open, so its clips
        /// play whichever section is showing.
        squawk: Entity<Squawk>,
        /// Which of the environment's sections is showing.
        room: Room,
        /// The user asked to switch while an order action awaited its
        /// answer, and has not yet confirmed leaving it.
        leaving: bool,
        _changes: Subscription,
        /// Tells the sections that send whether the environment answers.
        _guards: Subscription,
        /// Hands Algos the lines Portfolio reads.
        _algo_lines: Subscription,
        /// Hands Watcher the book's risk limits.
        _limits: Subscription,
        /// Hands Watcher the held positions, and redraws its marks.
        _held: Vec<Subscription>,
        /// Hands Markets' grid the book's orders and History's fills.
        _grid_inputs: Vec<Subscription>,
    },
}

/// The sections of the open environment, in the top bar's order
/// (`desk-shell`): Funding is a tab of History, and Squawk is no section:
/// it plays whichever is shown, and its panel opens from the footer.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Room {
    /// The whole book: every real account.
    Portfolio,
    Markets,
    Algos,
    /// The book's risk, as galata-risk measures it.
    Risk,
    /// What the book's accounts did, and what its positions pay and earn
    /// in funding.
    History,
    /// What galata-watcher watches and says.
    Watcher,
}

impl Room {
    /// Every section, in the top bar's order.
    pub const ALL: [Room; 6] = [
        Room::Portfolio,
        Room::Markets,
        Room::Algos,
        Room::Risk,
        Room::History,
        Room::Watcher,
    ];

    /// The section's name on its tab.
    pub fn name(self) -> &'static str {
        match self {
            Room::Portfolio => "Portfolio",
            Room::Markets => "Markets",
            Room::Algos => "Algos",
            Room::Risk => "Risk",
            Room::History => "History",
            Room::Watcher => "Watcher",
        }
    }
}

/// What Watcher's Squawk panel says of following the environment.
pub fn squawk_note(environment: &str) -> String {
    format!(
        "Squawk follows the environment: these are {environment}'s clips. Switching stops them at once, and nothing queued carries over. The watcher and the voice service are found through {environment}'s galata-markets, so there is no address or token to enter for either."
    )
}

/// The environment marker in words: `production · REAL ACCOUNTS`.
pub fn marker_words(name: &str, real: bool, answering: bool) -> String {
    let mut words = name.to_string();
    if real {
        words.push_str(" \u{00B7} REAL ACCOUNTS");
    }
    if !answering {
        words.push_str(" \u{00B7} NOT ANSWERING");
    }
    words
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
    /// The settings page, while it is open over the current screen. The
    /// screen underneath is kept, so closing settings returns to it as it was.
    settings: Option<(Entity<Settings>, Subscription)>,
    /// What this start removed of what the desk kept before, until the user
    /// dismisses it. It is said at one start only.
    leftovers_note: Option<String>,
}

impl Desk {
    /// The window as the app opens it: the choosing screen, and no section
    /// until the user opens an environment.
    pub fn with_environments(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let last = Core::get(cx).store.last_environment();
        let choosing = cx.new(|cx| Choosing::new(last, cx));
        let stage = Self::choosing_stage(choosing, window, cx);
        #[allow(unused_mut)]
        let mut this = Self {
            stage,
            settings: None,
            leftovers_note: Core::get(cx).leftovers_note.clone(),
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
            self.show_funding(cx);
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
            self.toggle_squawk(cx);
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
            let (blocked, acting, close, tpsl) = (
                book.downgrade(),
                book.downgrade(),
                book.downgrade(),
                book.downgrade(),
            );
            let tpsl_desk = desk.clone();
            let (cancellable, cancel, market_cancellable, cancel_market) = (
                book.downgrade(),
                book.downgrade(),
                book.downgrade(),
                book.downgrade(),
            );
            let (cancel_desk, market_desk) = (desk.clone(), desk.clone());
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
                tpsl: std::rc::Rc::new(move |market, window, cx| {
                    let _ = tpsl.update(cx, |book, cx| book.open_tpsl_in(market, window, cx));
                    let desk = tpsl_desk.clone();
                    cx.defer(move |cx| {
                        let _ = desk.update(cx, |desk, cx| desk.show_room(Room::Portfolio, cx));
                    });
                }),
                cancellable: std::rc::Rc::new(move |oid, cx| {
                    cancellable
                        .upgrade()
                        .is_some_and(|book| book.read(cx).cancellable_from_markets(oid))
                }),
                cancel: std::rc::Rc::new(move |oid, window, cx| {
                    let _ = cancel.update(cx, |book, cx| {
                        book.open_cancel_from_markets(oid, window, cx)
                    });
                    let desk = cancel_desk.clone();
                    cx.defer(move |cx| {
                        let _ = desk.update(cx, |desk, cx| desk.show_room(Room::Portfolio, cx));
                    });
                }),
                market_cancellable: std::rc::Rc::new(move |market, cx| {
                    market_cancellable
                        .upgrade()
                        .is_some_and(|book| book.read(cx).market_cancellable_from_markets(market))
                }),
                cancel_market: std::rc::Rc::new(move |market, _, cx| {
                    let _ = cancel_market.update(cx, |book, cx| {
                        book.open_cancel_market_from_markets(market, cx)
                    });
                    let desk = market_desk.clone();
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
            cx.new(|cx| Markets::new(held, client, window, cx))
        };
        let records = cx.new(|cx| Records::new(client.clone(), window, cx));
        // Markets' grid: the book's open orders, and the fills History reads.
        markets.update(cx, |view, cx| view.set_book(book.clone(), cx));
        let _grid_inputs = vec![
            cx.observe(&records, {
                let markets = markets.clone();
                move |_, records, cx| {
                    let trades = records.read(cx).trades();
                    markets.update(cx, |view, cx| view.set_trades(trades, cx));
                }
            }),
            cx.observe(&book, {
                let markets = markets.clone();
                move |_, _, cx| markets.update(cx, |_, cx| cx.notify())
            }),
        ];
        {
            let desk = cx.weak_entity();
            markets.update(cx, |view, cx| {
                view.set_open_history(
                    std::rc::Rc::new(move |cx| {
                        let _ = desk.update(cx, |desk, cx| desk.show_room(Room::History, cx));
                    }),
                    cx,
                )
            });
        }
        let funding = cx.new(|cx| BookFunding::new(client.clone(), window, cx));
        // Funding is a tab of History, drawing the same view.
        records.update(cx, |records, _| records.set_funding_view(funding.clone()));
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
        // Portfolio's "Open Algos" shows the Algos section.
        {
            let desk = cx.weak_entity();
            book.update(cx, |book, _| {
                book.set_open_algos(std::rc::Rc::new(move |cx| {
                    let _ = desk.update(cx, |desk, cx| desk.show_room(Room::Algos, cx));
                }))
            });
        }
        let algos = cx.new(|cx| {
            let mut algos = Algos::new(client.clone(), window, cx);
            algos.set_environment(environment_words.clone());
            algos
        });
        // The Algos section's cards are drawn from the same lines Portfolio
        // reads for its algo performance: read once.
        let risk = {
            let client = client.clone();
            cx.new(|cx| Risk::of_environment(client, cx))
        };
        // Risk's Protection panel counts what the book reads.
        let _algo_lines = cx.observe(&book, {
            let (algos, risk) = (algos.clone(), risk.clone());
            move |_, book, cx| {
                let (lines, protection) = {
                    let book = book.read(cx);
                    (book.algo_lines(), book.protection())
                };
                algos.update(cx, |view, cx| view.set_lines(lines, cx));
                risk.update(cx, |view, cx| view.set_protection(Some(protection), cx));
            }
        });
        // The watcher answers through galata-markets' forwarding: nothing of
        // it is kept on this Mac.
        let watcher_link = WatcherLink::start_with(
            galata_desk_core::watcher::Client::through(environment.read(cx).client()),
            cx,
        );
        let watcher = {
            let link = watcher_link.clone();
            cx.new(|cx| WatcherSection::new(link, window, cx))
        };
        // Watcher's whole-book rows read the environment's risk limits.
        let _limits = cx.observe(&risk, {
            let watcher = watcher.clone();
            move |_, risk, cx| {
                let limits = risk.read(cx).limits();
                watcher.update(cx, |view, cx| view.set_limits(limits, cx));
            }
        });
        // Markets draws the watcher's call levels from the same link.
        markets.update(cx, |view, cx| {
            view.set_watcher(Some(watcher_link.clone()), cx)
        });
        // Watcher's rows: each level's market mark, and each held position
        // against its liquidation price (`redesign-desk-watcher`).
        watcher.update(cx, |view, _| {
            let markets = markets.downgrade();
            view.set_mark_source(std::rc::Rc::new(move |market, cx| {
                markets.upgrade()?.read(cx).mark_of(market, cx)
            }));
        });
        let _held = vec![
            cx.observe(&book, {
                let watcher = watcher.clone();
                move |_, book, cx| {
                    let held = book.read(cx).held_positions();
                    watcher.update(cx, |view, cx| view.set_held(held, cx));
                }
            }),
            cx.observe(&markets, {
                let watcher = watcher.clone();
                move |_, _, cx| watcher.update(cx, |_, cx| cx.notify())
            }),
        ];
        let name = environment.read(cx).name();
        let squawk = cx.new(|cx| Squawk::new(player(), client, name, cx));
        self.stage = Stage::Open {
            environment,
            book,
            account: held,
            markets,
            funding,
            _funding_inputs: funding_inputs,
            records,
            risk,
            watcher_link,
            watcher,
            algos,
            squawk,
            // An environment opens on its book.
            room: Room::Portfolio,
            leaving: false,
            _changes,
            _guards,
            _algo_lines,
            _limits,
            _held,
            _grid_inputs,
        };
        cx.notify();
    }

    /// Show one of the environment's sections.
    pub fn show_room(&mut self, to: Room, cx: &mut Context<Self>) {
        if let Stage::Open { room, .. } = &mut self.stage {
            *room = to;
            cx.notify();
        }
    }

    /// Show History on its Funding tab: what the Funding section was.
    #[cfg_attr(not(any(test, feature = "shot")), allow(dead_code))]
    pub fn show_funding(&mut self, cx: &mut Context<Self>) {
        if let Stage::Open { records, .. } = &self.stage {
            records.update(cx, |records, cx| records.show_funding(cx));
        }
        self.show_room(Room::History, cx);
    }

    /// Show Squawk's panel: it lives in Watcher.
    pub fn toggle_squawk(&mut self, cx: &mut Context<Self>) {
        self.show_room(Room::Watcher, cx);
    }

    /// The top bar's tab at `ix` was chosen.
    pub(crate) fn show_tab(&mut self, ix: usize, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(room) = Room::ALL.get(ix) {
            self.show_room(*room, cx);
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
        // Every section, stream and connection goes with the environment.
        self.settings = None;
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
        // The name first, then REAL ACCOUNTS with its shape, then NOT
        // ANSWERING (`desk-shell`).
        marker = marker.child(gpui_kit::SharedString::from(name.clone()));
        if real {
            marker = marker
                .child("\u{00B7}")
                .child("\u{25B2}")
                .child("REAL ACCOUNTS");
        }
        if !answering {
            marker = marker.child("\u{00B7}").child("NOT ANSWERING");
        }
        marker = marker.aria_label(marker_words(&name, real, answering));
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
        let events = cx.subscribe_in(&view, window, |this, _, event, _, cx| match event {
            SettingsEvent::QuickSizes(list) => this.set_quick_sizes(list.clone(), cx),
            SettingsEvent::Done => this.close_settings(cx),
        });
        let (environment, link) = match &self.stage {
            Stage::Open {
                environment,
                watcher_link,
                ..
            } => (
                Some(environment.read(cx).name()),
                Some(watcher_link.clone()),
            ),
            _ => (None, None),
        };
        view.update(cx, |view, cx| {
            view.set_environment(environment);
            view.set_link(link, cx)
        });
        self.settings = Some((view, events));
        cx.notify();
    }

    pub fn close_settings(&mut self, cx: &mut Context<Self>) {
        self.settings = None;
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
            .child(div().text_color(Palette::muted()).child("desk"));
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

        // Until an environment is open the choosing screen is all there is.
        let (switch, bar_end, body, footer) = match &self.stage {
            Stage::Choosing { view, .. } => (None, None, view.clone().into_any_element(), None),
            Stage::Open {
                book,
                account,
                markets,
                funding,
                records,
                risk,
                watcher,
                algos,
                squawk,
                room,
                environment,
                ..
            } => {
                let names: Vec<&'static str> = Room::ALL.iter().map(|r| r.name()).collect();
                let chosen = Room::ALL.iter().position(|r| r == room).unwrap_or(0);
                let tabs = TabBar::new("sections")
                    .segmented()
                    .small()
                    .selected_index(chosen)
                    .on_click(cx.listener(|this, ix: &usize, window, cx| {
                        this.show_tab(*ix, window, cx);
                    }))
                    .children(names);
                {
                    {
                        let shown = *room;
                        let status = match shown {
                            Room::Portfolio => book.read(cx).status_mark(),
                            Room::Markets => markets.update(cx, |view, cx| view.status(cx)),
                            // Its Funding tab says the Funding view's own state.
                            Room::History if records.read(cx).showing_funding() => {
                                funding.read(cx).status_mark()
                            }
                            Room::History => records.read(cx).status_mark(),
                            // Both read the environment's galata-markets,
                            // whose state the book's mark says.
                            Room::Risk | Room::Watcher => book.read(cx).status_mark(),
                            Room::Algos => algos.read(cx).status(),
                        };
                        let footer = crate::footer::draw(
                            &crate::footer::Footer::read(
                                environment.read(cx),
                                squawk.read(cx),
                                crate::footer::now_ms(),
                            ),
                            cx,
                        );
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
                            Room::History => records.clone().into_any_element(),
                            Room::Risk => risk.clone().into_any_element(),
                            // Squawk is controlled from Watcher
                            // (`redesign-desk-watcher`): its panel, its
                            // messages and its settings beside the levels.
                            Room::Watcher => h_flex()
                                .size_full()
                                .items_start()
                                .child(div().flex_1().min_w_0().h_full().child(watcher.clone()))
                                .child(
                                    v_flex()
                                        .id("squawk-panel")
                                        .w(gpui_kit::px(520.))
                                        .flex_shrink_0()
                                        .h_full()
                                        .border_l_1()
                                        .border_color(Palette::line())
                                        .child(
                                            div()
                                                .id("squawk-follows")
                                                .px_4()
                                                .pt_3()
                                                .text_size(gpui_kit::px(12.))
                                                .text_color(Palette::muted())
                                                .child(gpui_kit::SharedString::from(squawk_note(
                                                    &environment.read(cx).name(),
                                                )))
                                                .test_support(),
                                        )
                                        .child(div().flex_1().min_h_0().child(squawk.clone()))
                                        .test_support(),
                                )
                                .into_any_element(),
                            Room::Algos => algos.clone().into_any_element(),
                        };
                        (Some(tabs), Some(status), body, Some(footer))
                    }
                }
            }
        };
        let marker = self.environment_marker(cx);

        // Settings is drawn over whichever screen is current, which stays as
        // it is underneath.
        let (switch, body) = match &self.settings {
            Some((settings, _)) => (None, settings.clone().into_any_element()),
            None => (switch, body),
        };

        let leftovers = self.leftovers_note.clone().map(|note| {
            h_flex()
                .id("leftovers-note")
                .w_full()
                .aria_label(note.clone())
                .px_4()
                .py_2()
                .gap_3()
                .border_b_1()
                .border_color(Palette::line())
                .text_size(gpui_kit::px(12.5))
                .child(div().flex_1().min_w_0().child(note))
                .child(
                    Button::new("leftovers-dismiss")
                        .flex_shrink_0()
                        .small()
                        .ghost()
                        .label("Dismiss")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.leftovers_note = None;
                            cx.notify();
                        })),
                )
                .test_support()
        });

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
            .children(leftovers)
            .child(div().flex_1().min_h_0().child(body))
            .children(footer)
    }
}

impl Desk {
    /// The open environment and its Squawk, for the footer.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn environment_and_squawk(&self) -> Option<(Entity<Environment>, Entity<Squawk>)> {
        match &self.stage {
            Stage::Open {
                environment,
                squawk,
                ..
            } => Some((environment.clone(), squawk.clone())),
            _ => None,
        }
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
            Stage::Open { room, .. } => Some(*room),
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

    /// Markets of the open environment.
    pub fn markets_view(&self) -> Option<Entity<Markets>> {
        match &self.stage {
            Stage::Open { markets, .. } => Some(markets.clone()),
            _ => None,
        }
    }

    /// Risk of the open environment.
    pub fn risk_view(&self) -> Option<Entity<Risk>> {
        match &self.stage {
            Stage::Open { risk, .. } => Some(risk.clone()),
            _ => None,
        }
    }

    /// The open environment's Risk, its Watcher section and the link that
    /// section reads.
    pub fn environment_risk_and_watcher(
        &self,
    ) -> Option<(Entity<Risk>, Entity<WatcherSection>, Entity<WatcherLink>)> {
        match &self.stage {
            Stage::Open {
                risk,
                watcher,
                watcher_link,
                ..
            } => Some((risk.clone(), watcher.clone(), watcher_link.clone())),
            _ => None,
        }
    }

    /// The connection to the watcher, while an environment is open.
    pub fn watcher_link(&self) -> Option<Entity<WatcherLink>> {
        match &self.stage {
            Stage::Open { watcher_link, .. } => Some(watcher_link.clone()),
            _ => None,
        }
    }

    /// The Watcher section, while an environment is open.
    pub fn watcher_section(&self) -> Option<Entity<WatcherSection>> {
        match &self.stage {
            Stage::Open { watcher, .. } => Some(watcher.clone()),
            _ => None,
        }
    }
}
