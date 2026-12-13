//! The choosing screen (`desk-connection`): what it lists, what it says
//! where nothing can be opened, and what a choice does. The screen is given
//! its reads directly, as its reader would hand them over; nothing in a
//! test runs Tailscale or reaches a galata-markets. Names are invented.

use std::cell::RefCell;
use std::rc::Rc;

use galata_desk_core::discovery::{Environment, Standing};
use galata_desk_core::markets::Address;
use galata_desk_core::tailscale::{Device, Tailnet, Tailscale};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowHandle, WindowOptions,
    base::Root, px, size,
};

use crate::choosing::{Choosing, ChoosingEvent};

fn running() -> Tailscale {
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

fn environment(
    name: Option<&str>,
    device: &str,
    real: Option<bool>,
    standing: Standing,
) -> Environment {
    Environment {
        device: device.to_string(),
        address: Address::of_device(&format!("{device}.example-net.ts.net")).unwrap(),
        name: name.map(str::to_string),
        trades_real_accounts: real,
        standing,
    }
}

fn well() -> Standing {
    Standing::Open {
        state: Some("well".into()),
    }
}

fn development() -> Environment {
    environment(Some("development"), "mac-one", Some(false), well())
}

fn production() -> Environment {
    environment(Some("production"), "mac-two", Some(true), well())
}

type Chosen = Rc<RefCell<Vec<Environment>>>;

/// The screen in a window of its own, remembering `last`, and every
/// environment it asks the window to open.
fn open(
    cx: &mut TestAppContext,
    last: Option<&str>,
) -> (WindowHandle<Root>, Entity<Choosing>, Chosen) {
    let last = last.map(str::to_string);
    let chosen: Chosen = Rc::default();
    let (window, view) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(cx);
        let (window, view) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: size(px(1100.), px(760.)),
                })),
                ..Default::default()
            },
            cx,
            |_, cx| cx.new(|cx| Choosing::new(last, cx)),
        )
        .unwrap();
        (window.downcast::<Root>().unwrap(), view)
    });
    let kept = chosen.clone();
    cx.update(|cx| {
        cx.subscribe(&view, move |_, event: &ChoosingEvent, _| {
            let ChoosingEvent::Chosen(environment) = event;
            kept.borrow_mut().push(environment.clone());
        })
        .detach();
    });
    (window, view, chosen)
}

fn read(
    cx: &mut TestAppContext,
    view: &Entity<Choosing>,
    tailscale: Tailscale,
    list: Vec<Environment>,
) {
    cx.update(|cx| view.update(cx, |view, cx| view.read(tailscale, list, cx)));
    cx.run_until_parked();
}

fn says(cx: &mut TestAppContext, view: &Entity<Choosing>) -> Vec<String> {
    cx.update(|cx| {
        view.read(cx)
            .list()
            .iter()
            .map(Choosing::row_says)
            .collect()
    })
}

#[gpui_kit::test]
fn at_first_start_both_environments_are_listed_and_none_is_opened(cx: &mut TestAppContext) {
    let (window, view, chosen) = open(cx, None);
    read(cx, &view, running(), vec![development(), production()]);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("choosing").is_some());
        assert!(window.try_find("environment-0").is_some());
        assert!(window.try_find("environment-1").is_some());
        assert!(window.try_find("no-environment").is_none());
        // Signed in as the login Tailscale states, and asked for nothing.
        assert_eq!(view.read(cx).login(), Some("user@example.com"));
    })
    .unwrap();
    assert_eq!(
        says(cx, &view),
        [
            "development: trades no real account; answering",
            "production: trades real accounts; answering",
        ]
    );
    // Nothing opens until the user chooses.
    assert!(chosen.borrow().is_empty());

    cx.update_window(window.into(), |_, window, cx| {
        window.click("environment-1", cx)
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(chosen.borrow().len(), 1);
    assert_eq!(chosen.borrow()[0].label(), "production");
}

#[gpui_kit::test]
fn the_last_choice_is_offered_first_and_real_accounts_are_never_opened_unasked(
    cx: &mut TestAppContext,
) {
    // Production was chosen at the last run.
    let (window, view, chosen) = open(cx, Some("production"));
    read(cx, &view, running(), vec![development(), production()]);
    assert_eq!(
        says(cx, &view)[0],
        "production: trades real accounts; answering"
    );
    // Offered first, and still the user's to choose.
    assert!(chosen.borrow().is_empty());
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("environment-0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(chosen.borrow()[0].label(), "production");
}

#[gpui_kit::test]
fn a_last_choice_that_trades_no_real_account_opens_again_once(cx: &mut TestAppContext) {
    let (_window, view, chosen) = open(cx, Some("development"));
    read(cx, &view, running(), vec![development(), production()]);
    assert_eq!(chosen.borrow().len(), 1);
    assert_eq!(chosen.borrow()[0].label(), "development");
    // A later read opens nothing again.
    read(cx, &view, running(), vec![development(), production()]);
    assert_eq!(chosen.borrow().len(), 1);

    // One that does not say what it trades is never opened unasked.
    let unnamed = environment(Some("lab"), "mac-two", None, well());
    let (_window, view, chosen) = open(cx, Some("lab"));
    read(cx, &view, running(), vec![unnamed]);
    assert!(chosen.borrow().is_empty());
}

#[gpui_kit::test]
fn an_environment_says_what_it_is_and_nothing_is_guessed(cx: &mut TestAppContext) {
    let (window, view, chosen) = open(cx, None);
    let warning = environment(
        Some("production"),
        "mac-two",
        Some(true),
        Standing::Open {
            state: Some("warning".into()),
        },
    );
    // A device named like production that states no name is not production.
    let unnamed = environment(None, "production-mac", None, well());
    let silent = environment(
        Some("staging"),
        "mac-three",
        Some(false),
        Standing::NotAnswering,
    );
    read(cx, &view, running(), vec![warning, unnamed, silent]);
    assert_eq!(
        says(cx, &view),
        [
            "production: trades real accounts; its services report warning",
            "unnamed (production-mac): does not say whether it trades real accounts; answering",
            "staging: trades no real account; not answering",
        ]
    );
    // One that is not answering cannot be chosen.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("environment-2", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(chosen.borrow().is_empty());
}

#[gpui_kit::test]
fn without_an_environment_the_screen_says_why_each_in_its_own_words(cx: &mut TestAppContext) {
    let (window, view, chosen) = open(cx, Some("development"));
    let mut said = Vec::new();
    let refused = environment(Some("production"), "mac-two", Some(true), Standing::Refused);
    let silent = environment(
        Some("development"),
        "mac-one",
        Some(false),
        Standing::NotAnswering,
    );
    let cases = [
        (
            Tailscale::Missing,
            vec![],
            "Tailscale is not installed on this Mac.",
        ),
        (
            Tailscale::Unreadable,
            vec![],
            "Tailscale on this Mac could not be read.",
        ),
        (
            Tailscale::Stopped,
            vec![],
            "Tailscale is stopped on this Mac.",
        ),
        (
            Tailscale::SignedOut,
            vec![],
            "Tailscale is signed out on this Mac.",
        ),
        (
            running(),
            vec![],
            "No device of yours on the tailnet answered as galata-markets.",
        ),
        (
            running(),
            vec![refused],
            "production does not admit this Mac's Tailscale login.",
        ),
        (running(), vec![silent], "No environment is answering."),
    ];
    for (tailscale, list, words) in cases {
        let listed = list.len();
        read(cx, &view, tailscale, list);
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(view.read(cx).cause().as_deref(), Some(words));
            assert!(window.try_find("no-environment").is_some(), "{words}");
            // Stopped, signed out, missing: no environment is listed.
            assert_eq!(
                window.try_find("environment-row-0").is_some(),
                listed > 0,
                "{words}"
            );
        })
        .unwrap();
        said.push(words);
    }
    said.sort();
    said.dedup();
    assert_eq!(said.len(), 7);
    // Nothing was opened, the remembered development not answering included.
    assert!(chosen.borrow().is_empty());

    // Before anything is read, no cause is claimed.
    let (_window, view, _) = open(cx, None);
    cx.update(|cx| assert_eq!(view.read(cx).cause(), None));
}

// ---- The redesigned screen (`redesign-desk-connect`) --------------------------

fn label_of(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    id: &'static str,
) -> Option<String> {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .and_then(|e| e.label().map(str::to_string))
    })
    .unwrap()
}

#[gpui_kit::test]
fn signed_in_says_tailscale_is_connected_the_login_and_how_many_answered(cx: &mut TestAppContext) {
    let (window, view, _) = open(cx, None);
    let refused = environment(Some("other"), "mac-three", Some(true), Standing::Refused);
    read(
        cx,
        &view,
        running(),
        vec![development(), production(), refused],
    );
    assert_eq!(
        label_of(cx, window, "signed-in").as_deref(),
        Some(
            "Tailscale is connected \u{00B7} signed in as user@example.com \u{00B7} 3 devices answered"
        )
    );
}

#[gpui_kit::test]
fn each_row_has_one_tag_a_detail_line_and_its_device(cx: &mut TestAppContext) {
    let (window, view, _) = open(cx, None);
    let silent = environment(
        Some("staging"),
        "mac-three",
        Some(false),
        Standing::NotAnswering,
    );
    let unnamed = environment(None, "mac-four", None, well());
    read(
        cx,
        &view,
        running(),
        vec![production(), development(), silent, unnamed],
    );
    let tags: Vec<_> = (0..4)
        .map(|i| cx.update(|cx| Choosing::tag(&view.read(cx).list()[i])))
        .collect();
    assert_eq!(tags[0].0, "REAL ACCOUNTS");
    assert!(tags[0].1.starts_with("Trades real accounts"));
    assert_eq!(tags[1].0, "PAPER ONLY");
    assert!(tags[1].1.starts_with("Paper accounts only"));
    assert_eq!(tags[2].0, "NOT ANSWERING");
    assert!(tags[2].1.contains("health check did not answer"));
    // A service that does not say is tagged as one that trades real accounts.
    assert_eq!(tags[3].0, "REAL ACCOUNTS");
    assert!(tags[3].1.starts_with("Does not say"));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        for (i, tag) in [
            "REAL ACCOUNTS",
            "PAPER ONLY",
            "NOT ANSWERING",
            "REAL ACCOUNTS",
        ]
        .iter()
        .enumerate()
        {
            let id: &'static str = [
                "environment-tag-0",
                "environment-tag-1",
                "environment-tag-2",
                "environment-tag-3",
            ][i];
            assert_eq!(window.find(id).label(), Some(*tag));
        }
        let row = window
            .find("environment-row-3")
            .label()
            .unwrap()
            .to_string();
        assert!(row.starts_with("unnamed (mac-four) REAL ACCOUNTS"), "{row}");
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_button_names_the_choice_with_the_switch_note_beside_it(cx: &mut TestAppContext) {
    let (window, view, chosen) = open(cx, None);
    read(cx, &view, running(), vec![development(), production()]);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("switch-note").is_some());
        // The open button names the environment it opens.
        window.click("environment-1", cx);
    })
    .unwrap();
    assert_eq!(chosen.borrow()[0].name.as_deref(), Some("production"));
}

#[gpui_kit::test]
fn every_cause_is_listed_and_the_one_that_applies_says_what_to_do(cx: &mut TestAppContext) {
    let (window, view, _) = open(cx, None);
    read(cx, &view, Tailscale::Stopped, vec![]);
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).applying(),
            Some(galata_desk_core::discovery::Cause::Stopped)
        )
    });
    let marked = label_of(cx, window, "no-environment").unwrap();
    assert_eq!(marked, "Tailscale is stopped on this Mac. Start Tailscale.");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        for ix in 0..5 {
            assert!(
                window
                    .try_find(gpui_kit::SharedString::from(format!("cause-{ix}")))
                    .is_some(),
                "cause {ix} is listed"
            );
        }
        assert!(window.try_find("environment-row-0").is_none());
    })
    .unwrap();
    // Refused: the environment is named, with what to do.
    let refused = environment(Some("production"), "mac-two", Some(true), Standing::Refused);
    read(cx, &view, running(), vec![refused]);
    let marked = label_of(cx, window, "no-environment").unwrap();
    assert_eq!(
        marked,
        "production does not admit this Mac's Tailscale login. Ask the owner of that environment to admit this login."
    );
}

fn grants(real: &[(&str, &str)]) -> galata_desk_core::markets::Grants {
    serde_json::from_value(serde_json::json!({
        "client": "desk",
        "reads": {"markets": true, "accounts": true, "risk": true, "paper": true},
        "algos": {"switch": true},
        "execution": {"halt": true, "resume": false},
        "real_orders": real.iter().map(|(v, a)| serde_json::json!({"venue": v, "alias": a})).collect::<Vec<_>>(),
    }))
    .unwrap()
}

#[gpui_kit::test]
fn the_panel_says_what_the_picked_environment_grants_this_login(cx: &mut TestAppContext) {
    let (window, view, _) = open(cx, None);
    read(cx, &view, running(), vec![development(), production()]);
    // Production states real orders on two shared accounts.
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.pick(1, cx);
            view.set_grants(Some(grants(&[("venue-a", "main"), ("venue-a", "sub")])), cx);
        })
    });
    let lines = cx.update(|cx| view.read(cx).allows());
    assert_eq!(
        lines,
        [
            "What this sign-in allows in production",
            "Read markets, accounts, risk, paper accounts",
            "Enable, disable, pause and resume algos",
            "Halt an execution account. Resuming one is the operator's.",
            "Place real orders on venue-a/main, venue-a/sub, within their limits",
        ]
    );
    assert!(
        label_of(cx, window, "sign-in-allows")
            .unwrap()
            .contains("Remove a device")
    );
    // Development places no real order.
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.pick(0, cx);
            view.set_grants(Some(grants(&[])), cx);
        })
    });
    assert!(
        cx.update(|cx| view.read(cx).allows())
            .contains(&"No real order can be placed here".to_string())
    );
    // An environment that does not state its grants: the desk's own words.
    cx.update(|cx| view.update(cx, |view, cx| view.set_grants(None, cx)));
    let lines = cx.update(|cx| view.read(cx).allows());
    assert_eq!(
        lines[0],
        "development has not stated its grants. The desk is built to:"
    );
    assert_eq!(lines.len(), 5);
}
