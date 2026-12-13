//! The desk's frame around every section (`desk-shell`): the six tabs, the
//! environment marker, and the footer that states each service under every
//! section, unknown never well, the open environment's alone.
//!
//! Nothing in a test reaches a galata-markets, a watcher or a voice
//! service: the environment and Squawk are handed what a read would give.
//! Names are invented.

use galata_desk_core::services::{Exec, Standing, Watcher};
use galata_desk_core::voice::{Reading, VoiceError};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use super::environment::{click, list, open};
use crate::desk::{Desk, Room};

/// Production, which trades real accounts, open on its book.
fn production(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let (window, desk, dir) = open(cx);
    list(cx, &desk);
    click(cx, window, "environment-1");
    (window, desk, dir)
}

fn services(cx: &mut TestAppContext, desk: &Entity<Desk>, exec: Exec, watcher: Watcher) {
    cx.update(|cx| {
        let environment = desk.read(cx).environment().expect("an environment is open");
        environment.update(cx, |e, cx| e.set_services(exec, watcher, cx));
    });
}

/// The voice service answered a read, or failed one.
fn voice(cx: &mut TestAppContext, desk: &Entity<Desk>, problem: Option<VoiceError>) {
    cx.update(|cx| {
        let squawk = desk.read(cx).squawk_view();
        squawk.update(cx, |view, cx| {
            view.reading(
                Reading {
                    entries: vec![],
                    health: None,
                    problem,
                },
                cx,
            )
        });
    });
}

/// What the footer says on `room`, after drawing it.
fn footer_on(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    desk: &Entity<Desk>,
    room: Room,
) -> Vec<String> {
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| desk.show_room(room, cx));
        window.render_frame(cx);
        assert!(
            window.try_find("footer").is_some(),
            "{room:?} has the footer"
        );
        crate::footer::said(desk.read(cx), cx)
            .expect("a footer")
            .words()
    })
    .unwrap()
}

/// Each footer item's standing, by its words.
fn standings(cx: &mut TestAppContext, desk: &Entity<Desk>) -> Vec<(String, Standing)> {
    cx.update(|cx| {
        crate::footer::said(desk.read(cx), cx)
            .expect("a footer")
            .items
            .into_iter()
            .map(|i| (i.text, i.standing))
            .collect()
    })
}

#[gpui_kit::test]
fn the_tabs_are_six_and_funding_is_in_history(cx: &mut TestAppContext) {
    let (window, desk, _dir) = production(cx);
    assert_eq!(
        Room::ALL.map(Room::name),
        [
            "Portfolio",
            "Markets",
            "Algos",
            "Risk",
            "History",
            "Watcher"
        ]
    );
    // "Funding is in History": its Funding tab draws the Funding view.
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| desk.show_funding(cx));
        window.render_frame(cx);
        assert_eq!(desk.read(cx).room(), Some(Room::History));
        assert!(desk.read(cx).records_view().read(cx).showing_funding());
        assert!(
            window.try_find("funding-loading").is_some()
                || window.try_find("book-funding").is_some(),
            "the Funding view is drawn"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_marker_names_the_environment_first(cx: &mut TestAppContext) {
    let (window, desk, _dir) = production(cx);
    let marker = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window
                .try_find("environment-marker")
                .and_then(|m| m.label().map(str::to_string))
        })
        .unwrap()
    };
    assert_eq!(
        marker(cx).as_deref(),
        Some("production \u{00B7} REAL ACCOUNTS")
    );
    cx.update(|cx| {
        let environment = desk.read(cx).environment().unwrap();
        environment.update(cx, |e, cx| e.set_answering(false, cx));
    });
    assert_eq!(
        marker(cx).as_deref(),
        Some("production \u{00B7} REAL ACCOUNTS \u{00B7} NOT ANSWERING")
    );
}

#[gpui_kit::test]
fn everything_well_reads_the_same_on_every_section(cx: &mut TestAppContext) {
    let (window, desk, _dir) = production(cx);
    services(
        cx,
        &desk,
        Exec::Venues(vec![("venue-a".into(), Standing::Ok)]),
        Watcher::Ok,
    );
    voice(cx, &desk, None);
    for room in [Room::Portfolio, Room::Risk] {
        let words = footer_on(cx, window, &desk, room);
        assert_eq!(words[0], "Squawk on", "{room:?}");
        assert!(words[1].starts_with("galata-markets ") && words[1].ends_with(" s ago"));
        assert_eq!(
            &words[2..],
            ["galata-exec ok", "watcher ok", "voice ok"],
            "{room:?}"
        );
    }
    assert!(standings(cx, &desk).iter().all(|(_, s)| *s == Standing::Ok));
}

#[gpui_kit::test]
fn galata_exec_down_on_a_venue_is_said_on_every_section(cx: &mut TestAppContext) {
    let (window, desk, _dir) = production(cx);
    services(
        cx,
        &desk,
        Exec::Venues(vec![
            ("venue-a".into(), Standing::Ok),
            ("venue-b".into(), Standing::Down),
        ]),
        Watcher::Ok,
    );
    for room in [Room::Markets, Room::History] {
        let words = footer_on(cx, window, &desk, room);
        assert!(
            words.contains(&"galata-exec down on venue-b".to_string()),
            "{room:?}: {words:?}"
        );
        assert!(words.contains(&"galata-exec ok on venue-a".to_string()));
    }
    assert!(standings(cx, &desk).contains(&("galata-exec down on venue-b".into(), Standing::Down)));
}

#[gpui_kit::test]
fn a_deployment_with_no_execution_service_says_it_runs_none(cx: &mut TestAppContext) {
    let (window, desk, _dir) = production(cx);
    services(cx, &desk, Exec::None, Watcher::Ok);
    for room in [Room::Algos, Room::Watcher] {
        let words = footer_on(cx, window, &desk, room);
        assert!(
            words.contains(&"galata-exec runs none".to_string()),
            "{room:?}"
        );
        assert!(!words.iter().any(|w| w.contains("down")));
    }
}

#[gpui_kit::test]
fn a_watcher_that_cannot_be_read_is_unknown_never_well(cx: &mut TestAppContext) {
    let (window, desk, _dir) = production(cx);
    // Nothing read yet: every service is unknown.
    let words = footer_on(cx, window, &desk, Room::Portfolio);
    assert!(words.contains(&"galata-exec unknown".to_string()));
    assert!(words.contains(&"watcher unknown".to_string()));
    assert!(words.contains(&"voice unknown".to_string()));
    services(cx, &desk, Exec::None, Watcher::Unknown);
    for room in [Room::Risk, Room::Markets] {
        assert!(footer_on(cx, window, &desk, room).contains(&"watcher unknown".to_string()));
    }
    assert!(standings(cx, &desk).contains(&("watcher unknown".into(), Standing::Unknown)));
    // A voice service that stopped answering is said as that.
    voice(cx, &desk, Some(VoiceError::Unreachable));
    assert!(footer_on(cx, window, &desk, Room::Risk).contains(&"voice not answering".to_string()));
}

#[gpui_kit::test]
fn squawk_muted_is_said_on_every_section(cx: &mut TestAppContext) {
    let (window, desk, _dir) = production(cx);
    // Open Squawk's panel from the footer and mute it there.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("footer-squawk", cx);
        window.render_frame(cx);
        assert!(window.try_find("squawk-panel").is_some());
        window.click("sq-mute", cx);
    })
    .unwrap();
    for room in [Room::Portfolio, Room::Algos] {
        assert_eq!(
            footer_on(cx, window, &desk, room)[0],
            "Squawk muted",
            "{room:?}"
        );
    }
}

#[gpui_kit::test]
fn a_switch_drops_every_state_of_the_environment_left(cx: &mut TestAppContext) {
    let (window, desk, _dir) = production(cx);
    services(
        cx,
        &desk,
        Exec::Venues(vec![("venue-a".into(), Standing::Down)]),
        Watcher::Failing("no prices".into()),
    );
    assert!(
        footer_on(cx, window, &desk, Room::Portfolio)
            .contains(&"galata-exec down on venue-a".to_string())
    );
    click(cx, window, "switch-environment");
    list(cx, &desk);
    click(cx, window, "environment-0");
    // Development's states, being read: none of production's.
    let words = footer_on(cx, window, &desk, Room::Portfolio);
    assert!(
        !words
            .iter()
            .any(|w| w.contains("venue-a") || w.contains("failing")),
        "{words:?}"
    );
    assert!(words.contains(&"galata-exec unknown".to_string()));
    assert!(words.contains(&"watcher unknown".to_string()));
}
