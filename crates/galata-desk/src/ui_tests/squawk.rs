//! Squawk, driven by real clicks in a headless window (from
//! galata-controlroom, with its assertions as they were; the control room's
//! voice address and token settings have no counterpart here).
//!
//! No voice service is read and no sound is made: each test hands the
//! section the readings it would have read and the clips it would have
//! fetched, and a stand-in player records what it was asked to play. Every
//! text is invented.

use std::cell::RefCell;
use std::rc::Rc;

use galata_desk_core::squawk::{State, Topic};
use galata_desk_core::voice::{Clip, Entry, Health, Model, Reading, Today, VoiceError};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Task, TestAppContext, WindowHandle, base::Root};

use super::algos::{click, open, shown};
use crate::desk::{Desk, Room};
use crate::player::Player;
use crate::squawk::Squawk;

const NOW: u64 = 1_800_000_000_000;
const MINUTE: u64 = 60_000;

/// What the stand-in player was asked, and what it reports.
#[derive(Default)]
struct Heard {
    /// Every call, in order: `play 3 @1.0`, `stop`, `pause`.
    calls: Vec<String>,
    /// How far the clip is, and whether it has ended.
    at: Option<(u64, bool)>,
}

struct StandIn(Rc<RefCell<Heard>>);

impl Player for StandIn {
    fn play(&mut self, clip: &[u8], volume: f32) -> Result<(), String> {
        let mut heard = self.0.borrow_mut();
        // The stand-in clip of entry N is N bytes of N.
        heard.calls.push(format!("play {} @{volume}", clip.len()));
        heard.at = Some((0, false));
        Ok(())
    }
    fn stop(&mut self) {
        let mut heard = self.0.borrow_mut();
        heard.calls.push("stop".into());
        heard.at = None;
    }
    fn pause(&mut self) {
        self.0.borrow_mut().calls.push("pause".into());
    }
    fn resume(&mut self) {
        self.0.borrow_mut().calls.push("resume".into());
    }
    fn set_volume(&mut self, volume: f32) {
        self.0.borrow_mut().calls.push(format!("volume {volume}"));
    }
    fn at(&self) -> Option<(u64, bool)> {
        self.0.borrow().at
    }
}

struct Stage {
    window: WindowHandle<Root>,
    room: Entity<Desk>,
    view: Entity<Squawk>,
    heard: Rc<RefCell<Heard>>,
    /// The movers the section asked the service for.
    movers: Rc<RefCell<Vec<u8>>>,
    dir: tempfile::TempDir,
}

/// The window with Squawk showing, a stand-in player, and a stand-in voice
/// service that holds every clip but entry 99's.
fn stage(cx: &mut TestAppContext) -> Stage {
    let (window, room, dir) = open(cx);
    let heard: Rc<RefCell<Heard>> = Rc::default();
    let movers: Rc<RefCell<Vec<u8>>> = Rc::default();
    let (player, asked) = (heard.clone(), movers.clone());
    let view = cx
        .update_window(window.into(), |_, _, cx| {
            let view = room.read(cx).squawk_view();
            view.update(cx, |view, _| {
                view.set_player(Box::new(StandIn(player)));
                view.stand_in(
                    Rc::new(|seq, _| {
                        Task::ready(if seq == 99 {
                            Err(VoiceError::Gone)
                        } else {
                            Ok(vec![seq as u8; seq as usize])
                        })
                    }),
                    Rc::new(move |n, _| {
                        asked.borrow_mut().push(n);
                        Task::ready(Ok(n))
                    }),
                    Rc::new(|| NOW),
                );
            });
            room.update(cx, |room, cx| room.toggle_squawk(cx));
            view
        })
        .unwrap();
    let stage = Stage {
        window,
        room,
        view,
        heard,
        movers,
        dir,
    };
    // A first, empty reading: what arrives after it is live.
    stage.read(cx, vec![]);
    stage
}

fn entry(seq: u64, topic: Topic) -> Entry {
    Entry {
        seq,
        topic,
        kind: "example".into(),
        time_ms: NOW,
        text: format!("text {seq}"),
        script: format!("script {seq}"),
        speak: true,
        clip: Some(Clip { ms: 4000 }),
    }
}

fn health(language: &str, unrecognised: u64) -> Health {
    Health {
        voice_model: Model {
            state: "ready".into(),
        },
        language_model: Model {
            state: language.into(),
        },
        today: Today {
            fallbacks: 2,
            unrecognised,
            failed_renders: 0,
        },
    }
}

impl Stage {
    fn update<T>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut Squawk, &mut gpui_kit::Context<Squawk>) -> T,
    ) -> T {
        let view = self.view.clone();
        let out = cx
            .update_window(self.window.into(), |_, _, cx| view.update(cx, f))
            .unwrap();
        cx.run_until_parked();
        out
    }

    /// Hand the section what a read of the feed returned.
    fn read(&self, cx: &mut TestAppContext, entries: Vec<Entry>) {
        self.update(cx, |view, cx| {
            view.reading(
                Reading {
                    entries,
                    health: None,
                    problem: None,
                },
                cx,
            )
        });
    }

    fn fail(&self, cx: &mut TestAppContext, problem: VoiceError) {
        self.update(cx, |view, cx| {
            view.reading(
                Reading {
                    entries: vec![],
                    health: None,
                    problem: Some(problem),
                },
                cx,
            )
        });
    }

    /// The playing clip has ended.
    fn end(&self, cx: &mut TestAppContext) {
        self.heard.borrow_mut().at = Some((4000, true));
        self.update(cx, |view, cx| view.tick(cx));
    }

    fn state(&self, cx: &mut TestAppContext, seq: u64) -> State {
        self.update(cx, |view, _| view.rules().item(seq).unwrap().state)
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.heard.borrow_mut().calls)
    }

    fn click(&self, cx: &mut TestAppContext, id: &'static str) {
        click(cx, self.window, id);
    }

    fn shown(&self, cx: &mut TestAppContext, id: &'static str) -> bool {
        shown(cx, self.window, id)
    }

    fn file(&self) -> serde_json::Value {
        serde_json::from_str(
            &std::fs::read_to_string(self.dir.path().join("settings.json")).unwrap_or("{}".into()),
        )
        .unwrap()
    }
}

#[gpui_kit::test]
fn a_clip_is_handed_to_the_player_while_algos_is_showing(cx: &mut TestAppContext) {
    let s = stage(cx);
    cx.update_window(s.window.into(), |_, _, cx| {
        s.room
            .update(cx, |room, cx| room.show_room(Room::Algos, cx))
    })
    .unwrap();
    assert!(!s.shown(cx, "squawk"), "Algos is showing");
    s.read(cx, vec![entry(3, Topic::Algos)]);
    assert_eq!(
        s.calls(),
        vec!["play 3 @1"],
        "entry 3's clip, fetched and played"
    );
    assert_eq!(s.state(cx, 3), State::Speaking);
    // The player reports progress, then the end.
    s.heard.borrow_mut().at = Some((1500, false));
    s.update(cx, |view, cx| view.tick(cx));
    assert_eq!(
        s.update(cx, |view, _| view.rules().playing().unwrap().at_ms),
        1500
    );
    s.end(cx);
    assert_eq!(s.state(cx, 3), State::Spoken);
    // The footer states the voice service's connection apart from galata-markets'.
    assert!(s.shown(cx, "footer-voice") && s.shown(cx, "footer-markets"));
    assert_eq!(s.update(cx, |view, _| view.status()), "voice live");
}

#[gpui_kit::test]
fn squawk_is_no_section_its_panel_opens_from_the_footer_and_it_plays_on_risk(
    cx: &mut TestAppContext,
) {
    // `desk-shell` "Squawk with no tab".
    let s = stage(cx);
    assert!(s.shown(cx, "squawk-panel") && s.shown(cx, "squawk") && s.shown(cx, "voice-service"));
    assert!(!Room::ALL.iter().any(|room| room.name() == "Squawk"));
    // The footer's Squawk item closes the panel; Risk is shown.
    cx.update_window(s.window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("footer-squawk", cx);
        s.room.update(cx, |room, cx| room.show_room(Room::Risk, cx));
    })
    .unwrap();
    assert!(!s.shown(cx, "squawk-panel"));
    // A clip arriving while Risk is shown is played.
    s.read(cx, vec![entry(7, Topic::Markets)]);
    assert!(
        cx.update(|cx| s.view.read(cx).rules().speaking().map(|i| i.entry.seq)) == Some(7),
        "the clip plays with Risk shown"
    );
}

#[gpui_kit::test]
fn each_topic_has_a_switch_and_mute_all_restores_them(cx: &mut TestAppContext) {
    let s = stage(cx);
    // Four switches (`redesign-desk-watcher` D4): book and risk share one.
    s.click(cx, "topic-book-risk");
    assert!(!s.update(cx, |view, _| view.rules().is_on(Topic::Book)));
    assert!(!s.update(cx, |view, _| view.rules().is_on(Topic::Risk)));
    // Remembered: the settings file holds the switch, for this environment.
    assert_eq!(
        s.file()["squawk"]["off"],
        serde_json::json!(["risk", "book"])
    );
    let by_environment = s.file()["squawk"]["off_by"].clone();
    assert_eq!(
        by_environment
            .as_object()
            .map(|m| m.values().cloned().collect::<Vec<_>>()),
        Some(vec![serde_json::json!(["risk", "book"])])
    );

    s.read(cx, vec![entry(1, Topic::Book)]);
    assert_eq!((s.state(cx, 1), s.calls().len()), (State::TopicOff, 0));

    s.click(cx, "mute-all");
    assert!(s.update(cx, |view, _| {
        Topic::ALL.into_iter().all(|t| !view.rules().is_on(t))
    }));
    s.read(cx, vec![entry(2, Topic::Risk)]);
    assert_eq!(
        (s.state(cx, 2), s.calls().len()),
        (State::TopicOff, 0),
        "listed, not played"
    );
    s.click(cx, "mute-all");
    let on = s.update(cx, |view, _| Topic::ALL.map(|t| view.rules().is_on(t)));
    assert_eq!(
        on,
        [false, true, false, true, true],
        "book and risk stay off"
    );

    for (id, topic) in [
        ("topic-markets", Topic::Markets),
        ("topic-ops", Topic::Ops),
        ("topic-algos", Topic::Algos),
    ] {
        s.click(cx, id);
        assert!(!s.update(cx, |view, _| view.rules().is_on(topic)), "{id}");
    }
    // The shared switch turns both on again.
    s.click(cx, "topic-book-risk");
    assert!(s.update(cx, |view, _| view.rules().is_on(Topic::Book)));
    assert!(s.update(cx, |view, _| view.rules().is_on(Topic::Risk)));
}

#[gpui_kit::test]
fn the_speaking_panels_controls_each_do_their_one_thing(cx: &mut TestAppContext) {
    let s = stage(cx);
    s.read(
        cx,
        vec![
            entry(1, Topic::Ops),
            entry(2, Topic::Algos),
            entry(3, Topic::Algos),
        ],
    );
    assert_eq!(s.calls(), vec!["play 1 @1"]);

    s.click(cx, "sq-pause");
    assert_eq!(s.calls(), vec!["pause"]);
    s.click(cx, "sq-pause");
    assert_eq!(s.calls(), vec!["resume"]);

    s.click(cx, "sq-skip");
    assert_eq!(s.calls(), vec!["stop", "play 2 @1"]);
    assert_eq!(s.state(cx, 1), State::Skipped);

    s.click(cx, "sq-clear");
    assert_eq!(
        (s.state(cx, 3), s.calls().len()),
        (State::Skipped, 0),
        "what plays, plays on"
    );

    s.click(cx, "sq-volume-down");
    assert_eq!(s.calls(), vec!["volume 0.9"]);
    s.click(cx, "sq-volume-up");
    assert_eq!(s.calls(), vec!["volume 1"]);
    s.click(cx, "sq-volume-down");
    assert_eq!(s.file()["squawk"]["volume"], 90, "the volume is remembered");
    s.calls();

    s.click(cx, "sq-mute");
    assert_eq!(s.calls(), vec!["volume 0"]);
    s.end(cx);
    // Muted, a clip passes as if heard.
    s.read(cx, vec![entry(4, Topic::Algos)]);
    assert_eq!(
        (s.state(cx, 4), s.calls()),
        (State::Spoken, vec!["stop".to_string()])
    );
    s.click(cx, "sq-mute");

    // Previous replays the entry before; Back to live returns.
    assert!(!s.shown(cx, "sq-live") && !s.shown(cx, "sq-replaying"));
    s.click(cx, "sq-previous");
    assert_eq!(s.calls(), vec!["play 3 @0.9"]);
    assert!(
        s.shown(cx, "sq-live") && s.shown(cx, "sq-replaying"),
        "the section says it is replaying"
    );
    s.read(cx, vec![entry(5, Topic::Algos)]);
    assert_eq!(s.state(cx, 5), State::Next, "arrivals wait during a replay");
    s.click(cx, "sq-live");
    assert_eq!(s.calls(), vec!["stop", "play 5 @0.9"]);
}

#[gpui_kit::test]
fn the_list_shows_todays_entries_and_a_chosen_one_is_replayed(cx: &mut TestAppContext) {
    let s = stage(cx);
    let mut unspoken = entry(2, Topic::Markets);
    unspoken.speak = false;
    unspoken.clip = None;
    let mut yesterday = entry(1, Topic::Markets);
    yesterday.time_ms = NOW - 30 * 60 * MINUTE;
    yesterday.speak = false;
    yesterday.clip = None;
    s.read(cx, vec![yesterday, unspoken, entry(3, Topic::Risk)]);
    s.end(cx);
    // Entry 99 passes with the sound muted: listed as spoken, never fetched.
    s.click(cx, "sq-mute");
    s.read(cx, vec![entry(99, Topic::Ops)]);
    s.click(cx, "sq-mute");
    assert!(s.shown(cx, "entry-2") && s.shown(cx, "entry-3") && s.shown(cx, "entry-99"));
    assert!(
        !s.shown(cx, "entry-1"),
        "yesterday's entry is not in today's list"
    );
    assert_eq!(
        (s.state(cx, 2), s.state(cx, 3)),
        (State::Unspoken, State::Spoken)
    );
    s.calls();

    // Choosing a spoken entry replays it.
    s.click(cx, "entry-3");
    assert_eq!(s.calls(), vec!["play 3 @1"]);
    assert_eq!(s.state(cx, 3), State::Replaying);
    s.end(cx);
    s.calls();

    // An entry that was never spoken has no clip, and says so.
    s.click(cx, "entry-2");
    assert!(s.calls().is_empty() && s.shown(cx, "sq-message"));

    // A clip the service no longer holds: said, and nothing played.
    s.end(cx);
    s.click(cx, "entry-99");
    assert_eq!(
        s.update(cx, |view, _| view.rules().message().map(str::to_string))
            .as_deref(),
        Some("That clip is no longer kept.")
    );
    assert!(s.calls().iter().all(|c| !c.starts_with("play")));
    assert_eq!(s.state(cx, 99), State::NoClip);
}

#[gpui_kit::test]
fn after_a_gap_a_notice_says_what_was_missed_until_dismissed(cx: &mut TestAppContext) {
    let s = stage(cx);
    // The service could not be reached, then answers with what arrived.
    s.fail(cx, VoiceError::Unreachable);
    assert!(s.shown(cx, "sq-stale"), "the list is marked as last read");
    assert_eq!(s.update(cx, |view, _| view.status()), "voice not answering");
    let mut old_risk = entry(1, Topic::Risk);
    old_risk.time_ms = NOW - 20 * MINUTE;
    let mut fresh_risk = entry(4, Topic::Risk);
    fresh_risk.time_ms = NOW - 2 * MINUTE;
    s.read(
        cx,
        vec![
            old_risk,
            entry(2, Topic::Markets),
            entry(3, Topic::Book),
            fresh_risk,
        ],
    );
    assert_eq!(
        s.calls(),
        vec!["play 4 @1"],
        "only the fresh risk alert is spoken"
    );
    assert!(s.shown(cx, "sq-notice") && !s.shown(cx, "sq-stale"));
    // The panels stand in one column: the notice and what is speaking have
    // the panel's width, and none is squeezed.
    cx.update_window(s.window.into(), |_, window, cx| {
        window.render_frame(cx);
        let panel = window.find("squawk-panel").bounds().size.width;
        for id in ["sq-notice", "sq-speaking", "voice-service"] {
            let size = window.find(id).bounds().size;
            assert!(size.width > panel * 0.9, "{id} is {size:?} in {panel:?}");
            assert!(size.height > gpui_kit::px(40.), "{id} is {size:?}");
        }
    })
    .unwrap();
    assert_eq!(
        s.update(cx, |view, _| view.rules().notice().unwrap().missed),
        [1, 1, 1, 0, 0]
    );
    assert_eq!(s.state(cx, 2), State::Missed);
    s.click(cx, "sq-notice-dismiss");
    assert!(!s.shown(cx, "sq-notice"));
    s.read(cx, vec![entry(5, Topic::Algos)]);
    assert!(!s.shown(cx, "sq-notice"), "not shown again for that gap");
}

#[gpui_kit::test]
fn the_voice_service_panel_says_how_it_stands(cx: &mut TestAppContext) {
    let s = stage(cx);
    assert!(!s.shown(cx, "voice-unread"));
    s.update(cx, |view, cx| {
        view.set_health(health("not_ready", 1), 3);
        cx.notify();
    });
    assert!(
        s.shown(cx, "voice-unread"),
        "one message could not be read out"
    );
    // The language model being down stops nothing: a clip still plays.
    s.read(cx, vec![entry(1, Topic::Markets)]);
    assert_eq!(s.calls(), vec!["play 1 @1"]);
    s.update(cx, |view, cx| {
        view.set_health(health("ready", 0), 3);
        cx.notify();
    });
    assert!(!s.shown(cx, "voice-unread"));

    // Refused, and unreachable, are each said; the list is kept.
    s.fail(cx, VoiceError::NotAdmitted);
    assert_eq!(s.update(cx, |view, _| view.status()), "voice not admitted");
    assert!(s.shown(cx, "entry-1") && s.shown(cx, "sq-stale"));
    s.fail(cx, VoiceError::Unreachable);
    assert_eq!(s.update(cx, |view, _| view.status()), "voice not answering");
    assert!(s.shown(cx, "entry-1"));
}

#[gpui_kit::test]
fn without_a_voice_service_squawk_says_so(cx: &mut TestAppContext) {
    let s = stage(cx);
    s.update(cx, |view, cx| {
        view.not_connected();
        cx.notify();
    });
    assert!(s.shown(cx, "voice-not-set"));
    assert_eq!(s.update(cx, |view, _| view.status()), "voice not set");
    // Nothing on this Mac sets it: the environment names its voice service.
    assert!(!s.shown(cx, "voice-open-settings"));
}

#[gpui_kit::test]
fn three_or_five_movers_are_chosen_at_the_voice_service(cx: &mut TestAppContext) {
    let s = stage(cx);
    // Until the service says how many it names, there is no choice to show.
    assert!(!s.shown(cx, "movers-5"));
    s.update(cx, |view, cx| {
        view.set_health(health("ready", 0), 3);
        cx.notify();
    });
    assert!(s.shown(cx, "movers-3") && s.shown(cx, "movers-5"));
    s.click(cx, "movers-5");
    assert_eq!(*s.movers.borrow(), vec![5]);
    assert_eq!(s.update(cx, |view, _| view.movers()), Some(5));
    s.click(cx, "movers-3");
    assert_eq!(*s.movers.borrow(), vec![5, 3]);
    // No address and no token of the voice service is kept on this Mac.
    let text = std::fs::read_to_string(s.dir.path().join("settings.json")).unwrap_or_default();
    assert!(
        !text.contains("voice") && !text.to_lowercase().contains("token"),
        "{text}"
    );
}

// ---- Squawk follows the environment (`desk-connection`) --------------------------

/// Give the open environment's Squawk a stand-in player and voice service,
/// and a first, empty reading: what arrives after it is live.
fn listen(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    desk: &Entity<Desk>,
) -> (Entity<Squawk>, Rc<RefCell<Heard>>) {
    let heard: Rc<RefCell<Heard>> = Rc::default();
    let player = heard.clone();
    let view = cx
        .update_window(window.into(), |_, _, cx| {
            let view = desk.read(cx).squawk_view();
            view.update(cx, |view, _| {
                view.set_player(Box::new(StandIn(player)));
                view.stand_in(
                    Rc::new(|seq, _| Task::ready(Ok(vec![seq as u8; seq as usize]))),
                    Rc::new(|n, _| Task::ready(Ok(n))),
                    Rc::new(|| NOW),
                );
            });
            view
        })
        .unwrap();
    arrive(cx, window, &view, vec![]);
    (view, heard)
}

fn arrive(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    view: &Entity<Squawk>,
    entries: Vec<Entry>,
) {
    cx.update_window(window.into(), |_, _, cx| {
        view.update(cx, |view, cx| {
            view.reading(
                Reading {
                    entries,
                    health: None,
                    problem: None,
                },
                cx,
            )
        })
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn a_clip_that_arrives_while_portfolio_is_shown_plays(cx: &mut TestAppContext) {
    let (window, desk, _dir) = super::environment::open(cx);
    super::environment::list(cx, &desk);
    click(cx, window, "environment-0");
    cx.update(|cx| assert_eq!(desk.read(cx).room(), Some(crate::desk::Room::Portfolio)));
    let (view, heard) = listen(cx, window, &desk);
    arrive(cx, window, &view, vec![entry(1, Topic::Markets)]);
    assert_eq!(heard.borrow().calls, vec!["play 1 @1"]);
}

#[gpui_kit::test]
fn a_switch_stops_the_clip_drops_the_queue_and_the_next_heard_is_the_other_environments(
    cx: &mut TestAppContext,
) {
    let (window, desk, dir) = super::environment::open(cx);
    super::environment::list(cx, &desk);
    // Production: one clip playing and two queued.
    click(cx, window, "environment-1");
    let (production, heard) = listen(cx, window, &desk);
    arrive(
        cx,
        window,
        &production,
        vec![
            entry(1, Topic::Ops),
            entry(2, Topic::Ops),
            entry(3, Topic::Algos),
        ],
    );
    assert_eq!(heard.borrow().calls, vec!["play 1 @1"]);
    let waiting = cx.update(|cx| production.read(cx).rules().waiting());
    assert_eq!(waiting, 2, "two are queued");
    let left = production.downgrade();
    drop(production);

    click(cx, window, "switch-environment");
    assert_eq!(
        heard.borrow().calls,
        vec!["play 1 @1", "stop"],
        "the clip stops at once"
    );
    cx.update(|_| assert!(left.upgrade().is_none(), "its queue is gone with it"));

    // Development: its own entries, numbered by its own voice service.
    // The one just left is offered first, so development is the second row.
    super::environment::list(cx, &desk);
    click(cx, window, "environment-1");
    cx.update(|cx| {
        let environment = desk.read(cx).environment().unwrap();
        assert_eq!(environment.read(cx).says(), "development");
    });
    let (development, heard_now) = listen(cx, window, &desk);
    // Entry 1 here is not production's entry 1: it is new, and it plays.
    arrive(cx, window, &development, vec![entry(1, Topic::Ops)]);
    assert_eq!(heard_now.borrow().calls, vec!["play 1 @1"]);
    assert_eq!(
        heard.borrow().calls,
        vec!["play 1 @1", "stop"],
        "nothing of production's was played after the switch"
    );
    // Where each left off is kept apart.
    let file: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.path().join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(file["squawk"]["last"]["production"], 3, "{file}");
    assert_eq!(file["squawk"]["last"]["development"], 1, "{file}");
}

// ---- Squawk in Watcher (`redesign-desk-watcher`) --------------------------------

#[gpui_kit::test]
fn squawk_is_controlled_from_watcher_with_replay_last_and_the_note_on_switching(
    cx: &mut TestAppContext,
) {
    let s = stage(cx);
    // The footer's Squawk item shows Watcher, where the panel lives.
    assert_eq!(cx.update(|cx| s.room.read(cx).room()), Some(Room::Watcher));
    assert!(s.shown(cx, "squawk-panel") && s.shown(cx, "squawk-follows"));
    assert!(!Room::ALL.iter().any(|r| r.name() == "Squawk"));
    // A clip spoken can be replayed from the panel.
    s.read(cx, vec![entry(5, Topic::Markets)]);
    s.end(cx);
    assert!(s.shown(cx, "sq-replay-last"));
    s.click(cx, "sq-replay-last");
    assert!(s.update(cx, |view, _| view.rules().replaying()));
    // The note names the environment Squawk follows.
    assert!(crate::desk::squawk_note("development").contains("development's clips"));
}
