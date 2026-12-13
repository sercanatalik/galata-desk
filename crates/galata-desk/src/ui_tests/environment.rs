//! Opening an environment, its marker on every section, and the switch
//! (`desk-connection`). The choosing screen is given its reads directly and
//! the open environment is told whether it answers; nothing in a test runs
//! Tailscale or reaches a galata-markets. Names are invented.

use galata_desk_core::discovery::{Environment as Found, Standing};
use galata_desk_core::markets::Address;
use galata_desk_core::store::Store;
use galata_desk_core::tailscale::{Device, Tailnet, Tailscale};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root, px, size};

use crate::desk::{Desk, Room, Section};

pub(super) fn running() -> Tailscale {
    let device = |short: &str| Device {
        name: format!("{short}.example-net.ts.net"),
        short: short.to_string(),
        online: true,
    };
    Tailscale::Running(Tailnet {
        login: "user@example.com".into(),
        this_mac: device("mac-one"),
        mine: vec![device("mac-two")],
    })
}

fn found(name: &str, device: &str, real: bool) -> Found {
    Found {
        device: device.to_string(),
        address: Address::of_device(&format!("{device}.example-net.ts.net")).unwrap(),
        name: Some(name.to_string()),
        trades_real_accounts: Some(real),
        standing: Standing::Open {
            state: Some("well".into()),
        },
    }
}

pub(super) fn both() -> Vec<Found> {
    vec![
        found("development", "mac-one", false),
        found("production", "mac-two", true),
    ]
}

/// The app as it opens, with a wallet account remembered or not.
pub(super) fn open(
    cx: &mut TestAppContext,
    remembered: bool,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (window, desk) = super::open_at_as(
        cx,
        dir.path(),
        remembered,
        size(
            px(crate::DEFAULT_WINDOW_WIDTH),
            px(crate::DEFAULT_WINDOW_HEIGHT),
        ),
        true,
    );
    (window, desk, dir)
}

/// The app with the development environment open and no wallet remembered,
/// on its Portfolio; in a window this tall.
pub(super) fn open_in_development(
    cx: &mut TestAppContext,
    height: f32,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (window, desk) = super::open_at_as(
        cx,
        dir.path(),
        false,
        size(px(crate::DEFAULT_WINDOW_WIDTH), px(height)),
        true,
    );
    list(cx, &desk);
    click(cx, window, "environment-0");
    (window, desk, dir)
}

/// The tailnet is read with both environments listed.
pub(super) fn list(cx: &mut TestAppContext, desk: &Entity<Desk>) {
    cx.update(|cx| {
        let choosing = desk.read(cx).choosing_view().expect("the choosing screen");
        choosing.update(cx, |view, cx| view.read(running(), both(), cx));
    });
    cx.run_until_parked();
}

fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

fn says(cx: &mut TestAppContext, desk: &Entity<Desk>) -> Option<String> {
    cx.update(|cx| desk.read(cx).environment().map(|e| e.read(cx).says()))
}

#[gpui_kit::test]
fn no_section_shows_until_an_environment_is_chosen_and_the_choice_is_remembered(
    cx: &mut TestAppContext,
) {
    let (window, desk, dir) = open(cx, true);
    list(cx, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("choosing").is_some());
        // No section, no account and no marker: nothing is open.
        assert!(window.try_find("sections").is_none());
        assert!(window.try_find("environment-marker").is_none());
        assert!(desk.read(cx).portfolio_view().is_none());
        assert!(desk.read(cx).environment().is_none());
    })
    .unwrap();
    assert_eq!(Store::at(dir.path()).last_environment(), None);

    // Development is listed first.
    click(cx, window, "environment-0");
    assert_eq!(says(cx, &desk).as_deref(), Some("development"));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("choosing").is_none());
        assert!(window.try_find("environment-marker").is_some());
        assert!(desk.read(cx).portfolio_view().is_some());
    })
    .unwrap();
    assert_eq!(
        Store::at(dir.path()).last_environment().as_deref(),
        Some("development")
    );
}

#[gpui_kit::test]
fn the_environment_is_named_on_every_section_and_real_accounts_are_marked(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open(cx, true);
    list(cx, &desk);
    click(cx, window, "environment-1");
    assert_eq!(
        says(cx, &desk).as_deref(),
        Some("production, trades real accounts")
    );
    for section in [
        Section::Portfolio,
        Section::Markets,
        Section::Funding,
        Section::History,
        Section::Risk,
    ] {
        cx.update_window(window.into(), |_, window, cx| {
            desk.update(cx, |desk, cx| desk.show(section, window, cx));
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(desk.read(cx).section(), Some(section));
            assert!(
                window.try_find("environment-marker").is_some(),
                "{section:?} does not name the environment"
            );
            assert!(
                window.try_find("switch-environment").is_some(),
                "{section:?}"
            );
        })
        .unwrap();
    }
    // With settings open over the section, too.
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| desk.open_settings(window, cx));
        window.render_frame(cx);
        assert!(window.try_find("environment-marker").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_environment_that_stops_answering_says_so(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open(cx, true);
    list(cx, &desk);
    click(cx, window, "environment-1");
    cx.update(|cx| {
        let environment = desk.read(cx).environment().unwrap();
        environment.update(cx, |e, cx| e.set_answering(false, cx));
    });
    cx.run_until_parked();
    assert_eq!(
        says(cx, &desk).as_deref(),
        Some("production, trades real accounts, not answering")
    );
    cx.update(|cx| {
        let environment = desk.read(cx).environment().unwrap();
        environment.update(cx, |e, cx| e.set_answering(true, cx));
    });
    assert_eq!(
        says(cx, &desk).as_deref(),
        Some("production, trades real accounts")
    );
}

#[gpui_kit::test]
fn a_switch_drops_everything_of_the_environment_left_and_opens_nothing_by_itself(
    cx: &mut TestAppContext,
) {
    let (window, desk, _dir) = open(cx, true);
    list(cx, &desk);
    click(cx, window, "environment-0");
    // Open Markets too, so every section entity is alive.
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| desk.show(Section::Markets, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let (left, portfolio, markets) = cx.update(|cx| {
        let desk = desk.read(cx);
        (
            desk.environment().unwrap().downgrade(),
            desk.portfolio_view().unwrap().downgrade(),
            desk.markets_view().unwrap().downgrade(),
        )
    });

    click(cx, window, "switch-environment");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("choosing").is_some());
        assert!(window.try_find("sections").is_none());
        assert!(window.try_find("environment-marker").is_none());
        let desk = desk.read(cx);
        assert!(desk.environment().is_none());
        assert!(desk.portfolio_view().is_none() && desk.markets_view().is_none());
        assert!(desk.funding_view().is_none() && desk.risk_view().is_none());
    })
    .unwrap();
    // Nothing holds the environment left, or a section of its.
    cx.update(|_| {
        assert!(
            left.upgrade().is_none(),
            "the environment left is still held"
        );
        assert!(portfolio.upgrade().is_none(), "its portfolio is still held");
        assert!(markets.upgrade().is_none(), "its markets are still held");
    });

    // Development was just left: it trades no real account and was the last
    // choice, and still it does not open again by itself.
    list(cx, &desk);
    assert!(says(cx, &desk).is_none());
    // The other one is the user's to open.
    click(cx, window, "environment-1");
    assert_eq!(
        says(cx, &desk).as_deref(),
        Some("production, trades real accounts")
    );
}

#[gpui_kit::test]
fn a_switch_with_an_action_in_progress_waits_for_its_answer_or_the_users_word(
    cx: &mut TestAppContext,
) {
    let (window, desk, _dir) = open(cx, true);
    list(cx, &desk);
    click(cx, window, "environment-1");
    let environment = cx.update(|cx| desk.read(cx).environment().unwrap());
    cx.update(|cx| environment.update(cx, |e, cx| e.begin_action(cx)));

    // Asked to switch: the desk says an action is in progress, and stays.
    click(cx, window, "switch-environment");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("switch-in-progress").is_some());
        assert!(desk.read(cx).environment().is_some());
        assert!(window.try_find("choosing").is_none());
    })
    .unwrap();
    // Staying puts the question away.
    click(cx, window, "switch-stay");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("switch-in-progress").is_none());
        assert!(desk.read(cx).environment().is_some());
    })
    .unwrap();

    // Once it is answered, the switch goes ahead with no question.
    cx.update(|cx| environment.update(cx, |e, cx| e.end_action(cx)));
    drop(environment);
    click(cx, window, "switch-environment");
    cx.update(|cx| assert!(desk.read(cx).environment().is_none()));

    // Or the user confirms leaving it.
    list(cx, &desk);
    click(cx, window, "environment-1");
    cx.update(|cx| {
        let environment = desk.read(cx).environment().unwrap();
        environment.update(cx, |e, cx| e.begin_action(cx));
    });
    click(cx, window, "switch-environment");
    cx.update(|cx| assert!(desk.read(cx).environment().is_some()));
    click(cx, window, "switch-anyway");
    cx.update(|cx| {
        assert!(desk.read(cx).environment().is_none());
        assert!(desk.read(cx).choosing_view().is_some());
    });
}

#[gpui_kit::test]
fn algos_and_squawk_sit_beside_the_other_sections_and_name_the_environment(
    cx: &mut TestAppContext,
) {
    // An environment opens on its book, a wallet remembered or not.
    let (window, desk, _dir) = open(cx, true);
    list(cx, &desk);
    click(cx, window, "environment-1");
    cx.update(|cx| assert_eq!(desk.read(cx).room(), Some(Room::Portfolio)));
    for room in [
        Room::Portfolio,
        Room::Markets,
        Room::Funding,
        Room::History,
        Room::Risk,
        Room::Watcher,
        Room::Algos,
        Room::Squawk,
    ] {
        cx.update(|cx| desk.update(cx, |desk, cx| desk.show_room(room, cx)));
        cx.run_until_parked();
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(desk.read(cx).room(), Some(room));
            assert!(
                window.try_find("environment-marker").is_some(),
                "{room:?} does not name the environment"
            );
            assert!(window.try_find("footer").is_some(), "{room:?}");
        })
        .unwrap();
    }
    // To the wallet's portfolio, which sits after the environment's own
    // six, and back to the book, the first tab.
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| desk.show_tab(6, window, cx));
        assert_eq!(desk.read(cx).room(), None);
        assert_eq!(desk.read(cx).section(), Some(Section::Portfolio));
        desk.update(cx, |desk, cx| desk.show_tab(0, window, cx));
        assert_eq!(desk.read(cx).room(), Some(Room::Portfolio));
    })
    .unwrap();
}

#[gpui_kit::test]
fn with_no_wallet_the_environment_opens_on_its_book_and_its_algos_are_connected(
    cx: &mut TestAppContext,
) {
    let (_window, desk, _dir) = open_in_development(cx, crate::DEFAULT_WINDOW_HEIGHT);
    cx.update(|cx| {
        assert_eq!(desk.read(cx).room(), Some(Room::Portfolio));
        // The section reads the environment's galata-markets: nothing to set.
        assert!(desk.read(cx).algos_view().read(cx).connected());
    });
}

#[gpui_kit::test]
fn the_watcher_and_the_voice_service_are_the_environments_with_nothing_in_settings(
    cx: &mut TestAppContext,
) {
    let (window, desk, dir) = open(cx, true);
    // Nothing connects before an environment is open.
    cx.update(|cx| assert!(desk.read(cx).watcher_link().is_none()));
    list(cx, &desk);
    click(cx, window, "environment-0");
    cx.update(|cx| {
        let desk = desk.read(cx);
        assert!(desk.watcher_link().is_some(), "the watcher is connected");
        assert_ne!(
            desk.squawk_view().read(cx).status(),
            "voice not set",
            "the voice service is connected"
        );
        // No address and no token was saved to make that so.
        let core = crate::Core::get(cx);
        assert!(core.watcher_url.is_none() && core.markets_url.is_none());
    });
    let on_disk: String = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(|e| std::fs::read_to_string(e.unwrap().path()).ok())
        .collect();
    assert!(
        !on_disk.contains("http") && !on_disk.to_lowercase().contains("token"),
        "{on_disk}"
    );

    // Settings asks for neither: the fields are gone.
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| desk.open_settings(window, cx));
        window.render_frame(cx);
        assert!(window.try_find("watcher-through-environment").is_some());
        for gone in [
            "save-watcher",
            "test-watcher",
            "remove-watcher",
            "save-markets",
            "remove-markets",
        ] {
            assert!(window.try_find(gone).is_none(), "{gone} is still offered");
        }
    })
    .unwrap();

    // Leaving the environment leaves its watcher too.
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| desk.ask_to_switch(window, cx));
        assert!(desk.read(cx).watcher_link().is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn risk_and_the_watcher_are_the_environments_with_nothing_saved_and_go_with_it(
    cx: &mut TestAppContext,
) {
    // No wallet remembered, and nothing saved in Settings.
    let (window, desk, _dir) = open(cx, false);
    list(cx, &desk);
    click(cx, window, "environment-0");
    let (risk, watcher, link) = cx
        .update(|cx| desk.read(cx).environment_risk_and_watcher())
        .expect("the environment holds both");
    // Both are tabs of the environment, after History.
    for (tab, room) in [(4, Room::Risk), (5, Room::Watcher)] {
        cx.update_window(window.into(), |_, window, cx| {
            desk.update(cx, |desk, cx| desk.show_tab(tab, window, cx));
            window.render_frame(cx);
            assert_eq!(desk.read(cx).room(), Some(room));
            assert!(window.try_find("environment-marker").is_some(), "{room:?}");
        })
        .unwrap();
    }
    cx.update(|cx| {
        // Risk reads the environment: it never asks for an address or a
        // token in Settings.
        assert_ne!(risk.read(cx).drawn().state, "not-connected");
        // Every view is handed the environment's own watcher.
        assert_eq!(desk.read(cx).watcher_link(), Some(link.clone()));
    });
    let held = (risk.downgrade(), watcher.downgrade(), link.downgrade());
    drop((risk, watcher, link));
    let (risk, watcher, link) = held;

    click(cx, window, "switch-environment");
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.update(|cx| {
        assert!(desk.read(cx).environment_risk_and_watcher().is_none());
        assert!(desk.read(cx).watcher_link().is_none());
    });
    cx.update(|_| {
        assert!(risk.upgrade().is_none(), "its Risk is still held");
        assert!(watcher.upgrade().is_none(), "its Watcher is still held");
        assert!(link.upgrade().is_none(), "its watcher link is still held");
    });
}
