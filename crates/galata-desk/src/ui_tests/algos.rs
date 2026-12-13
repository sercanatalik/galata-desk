//! The Algos section, driven by real clicks in a headless window (from
//! galata-controlroom, with its assertions as they were).
//!
//! No galata-markets is read: each test hands the section the snapshots it
//! would have read, and answers its writes itself. Every name is a
//! placeholder and every figure invented.
//!
//! The desk holds no token and no address: the section reads the open
//! environment's galata-markets, so the two tests of the control room's
//! token settings have no counterpart here, and a refused token is a login
//! not admitted.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use galata_desk_core::algos::feed::{Detail, Snapshot};
use galata_desk_core::algos::state::State;
use galata_desk_core::markets::{MarketsError, PeriodFigures, Reset, Switch, Switched};
use galata_desk_core::rust_decimal;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, Task, TestAppContext, WindowHandle, base::Root};
use serde_json::{Value, json};

use crate::algos::{Algos, Drawn, TRADES_AT_ONCE, Write, Wrote};
use crate::desk::{Desk, Room};

/// The time every test is at, in milliseconds.
const NOW: u64 = 1_800_000_000_000;
const S: i64 = 1_000_000;

fn now() -> i64 {
    NOW as i64 * 1_000
}

/// The window with an environment open and Algos showing.
pub(super) fn open(
    cx: &mut TestAppContext,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    open_tall(cx, crate::DEFAULT_WINDOW_HEIGHT)
}

/// A window tall enough to click what sits below the fold of the default.
fn open_tall(
    cx: &mut TestAppContext,
    height: f32,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let (window, desk, dir) = super::environment::open_in_development(cx, height);
    // An environment opens on its Portfolio.
    cx.update(|cx| desk.update(cx, |desk, cx| desk.show_room(Room::Algos, cx)));
    cx.run_until_parked();
    (window, desk, dir)
}

/// The writes the section sent, in order.
type Sent = Rc<RefCell<Vec<Write>>>;

/// Stand in for galata-markets: answer the section's writes with these, in
/// order, and keep what it sent.
fn stand_in(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    room: &Entity<Desk>,
    answers: Vec<Result<Wrote, MarketsError>>,
) -> Sent {
    let sent: Sent = Rc::default();
    let answers = Rc::new(RefCell::new(VecDeque::from(answers)));
    let kept = sent.clone();
    cx.update_window(window.into(), |_, _, cx| {
        room.read(cx).algos_view().update(cx, |view, _| {
            view.stand_in(
                Rc::new(move |write, _| {
                    kept.borrow_mut().push(write.clone());
                    let answer = answers
                        .borrow_mut()
                        .pop_front()
                        .expect("the test answers every write it expects");
                    Task::ready(answer)
                }),
                Rc::new(|| NOW),
            )
        });
    })
    .unwrap();
    sent
}

fn algos(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    room: &Entity<Desk>,
) -> Entity<Algos> {
    cx.update_window(window.into(), |_, _, cx| room.read(cx).algos_view())
        .unwrap()
}

/// Hand the section what a read returned.
fn read(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    room: &Entity<Desk>,
    snapshot: Snapshot,
) {
    let view = algos(cx, window, room);
    cx.update_window(window.into(), |_, _, cx| {
        view.update(cx, |view, cx| view.set_snapshot(snapshot, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

/// What the section draws now.
fn drawn(cx: &mut TestAppContext, window: WindowHandle<Root>, room: &Entity<Desk>) -> Drawn {
    let view = algos(cx, window, room);
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        view.read(cx).drawn()
    })
    .unwrap()
}

pub(super) fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
}

pub(super) fn shown(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> bool {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

// ---- what galata-markets would have answered ------------------------------------

fn status(freshness: &str, follows: &str, phase: &str, paused: Value) -> Value {
    json!({"freshness": freshness, "follows": follows,
           "written_at_micros": if freshness == "stale" { now() - 240 * S } else { now() - 4 * S },
           "run": "r1", "phase": phase, "enabled": true, "paused": paused,
           "last_market_micros": now() - 3 * S, "last_order": null, "last_failure": null,
           "starts": [{"at_micros": now() - 3600 * S, "outcome": "started"}]})
}

fn algo(name: &str, venue: &str, enabled: bool, paused: bool, status: Value) -> Value {
    let n = &name[1..];
    json!({"name": name, "strategy": format!("s{n}"), "venue": venue, "alias": format!("p{n}"),
           "enabled": enabled, "paused": paused, "changed_by": "controlboard", "changed_at": 1,
           "status": status})
}

fn running(name: &str) -> Value {
    algo(
        name,
        "paper",
        true,
        false,
        status("fresh", "yes", "running", json!(false)),
    )
}

fn disabled(name: &str) -> Value {
    algo(
        name,
        "paper",
        false,
        false,
        status("fresh", "yes", "disabled", json!(false)),
    )
}

fn figures(total: &str) -> PeriodFigures {
    PeriodFigures {
        epoch: Some(3),
        total_includes_unrealised: false,
        figures: serde_json::from_value(json!({
            "realised": total, "unrealised": null, "fees": "1.5", "funding": "-0.25",
            "total": total, "stale": false}))
        .ok(),
    }
}

fn fills(count: usize) -> Value {
    Value::Array(
        (0..count)
            .map(|i| {
                json!({"at_micros": now() - (i as i64 + 1) * 3600 * S, "ticker": "BTC",
                       "side": if i % 2 == 0 { "bid" } else { "ask" }, "size": "0.5",
                       "price": format!("{}", 1000 + i), "fee": "0.01", "closed_pnl": null,
                       "order_id": format!("a1-r1-{i}")})
            })
            .collect(),
    )
}

fn counts(fills: u64, counters: Value) -> Value {
    json!({"from_micros": now() - 86_400 * S, "fills": fills, "orders_placed": 9,
           "orders_refused": 1, "counters": counters})
}

fn detail(name: &str, counters: Value) -> Detail {
    Detail {
        account: None,
        orders: None,
        name: name.into(),
        asked_epoch: None,
        figures: vec![
            figures("12.4"),
            figures("80.1"),
            figures("-20"),
            figures("310.05"),
        ],
        holdings: serde_json::from_value(json!([
            {"ticker": "BTC", "size": "0.5", "entry": "1001", "mark": "1003", "unrealised": "1"}
        ]))
        .unwrap(),
        fills: serde_json::from_value(fills(60)).unwrap(),
        activity: serde_json::from_value(json!({"epoch": 3, "periods": {
            "24h": counts(4, counters.clone()), "7d": counts(20, counters.clone()),
            "30d": counts(60, counters.clone()), "epoch": counts(60, counters)}}))
        .ok(),
        changes: serde_json::from_value(json!([
            {"action": "pause", "by": "controlboard", "at": now() - 60 * S, "cancelled": 2},
            {"action": "enable", "by": "operator", "at": now() - 3600 * S}
        ]))
        .unwrap(),
    }
}

fn snapshot(algos: Vec<Value>, detail: Option<Detail>) -> Snapshot {
    Snapshot {
        asked: true,
        algos: serde_json::from_value(Value::Array(algos)).unwrap(),
        detail,
        problem: None,
        reached_ms: Some(NOW),
    }
}

fn switched(cancelled: Option<u64>, unacknowledged: &[&str]) -> Result<Wrote, MarketsError> {
    Ok(Wrote::Switched(Switched {
        changed: true,
        cancelled,
        unacknowledged: unacknowledged.iter().map(|s| s.to_string()).collect(),
    }))
}

// ---- the connection --------------------------------------------------------------

#[gpui_kit::test]
fn a_login_not_admitted_and_a_silent_galata_markets_are_each_said(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    let failed = |problem| Snapshot {
        asked: true,
        problem: Some(problem),
        ..Snapshot::default()
    };
    read(cx, window, &room, failed(MarketsError::NotAdmitted));
    assert_eq!(drawn(cx, window, &room).state, "not-admitted");
    assert!(shown(cx, window, "algos-not-admitted"));

    read(cx, window, &room, failed(MarketsError::Unreachable));
    assert_eq!(drawn(cx, window, &room).state, "unreachable");
    assert!(shown(cx, window, "algos-unreachable"));

    read(cx, window, &room, snapshot(vec![], None));
    assert_eq!(drawn(cx, window, &room).state, "empty");
}

// ---- reading -----------------------------------------------------------------------

#[gpui_kit::test]
fn the_section_opens_on_a_problem_and_an_algo_is_chosen_by_a_click(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    let not_reporting = algo(
        "a2",
        "paper",
        true,
        false,
        status("stale", "unknown", "running", json!(false)),
    );
    read(
        cx,
        window,
        &room,
        snapshot(vec![running("a1"), not_reporting, disabled("a3")], None),
    );
    let d = drawn(cx, window, &room);
    assert_eq!(d.list, ["a1: Running", "a2: Not reporting", "a3: Disabled"]);
    assert_eq!(
        d.warnings,
        ["a2: Enabled, and its runner is not reporting."]
    );
    assert_eq!(d.chosen, "a2", "it opens on the first that needs attention");
    assert!(d.runner.contains("last reported 4 min ago"), "{}", d.runner);

    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("algo-row", 0usize), cx);
    })
    .unwrap();
    let d = drawn(cx, window, &room);
    assert_eq!(d.chosen, "a1");
    assert_eq!(d.header, "a1 \u{b7} Running \u{b7} s1 \u{b7} paper/p1");

    // A later read keeps the choice.
    read(
        cx,
        window,
        &room,
        snapshot(vec![running("a1"), disabled("a3")], None),
    );
    assert_eq!(drawn(cx, window, &room).chosen, "a1");
}

#[gpui_kit::test]
fn the_detail_shows_pnl_holdings_activity_and_changes(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    let counters = json!({"stops": 2, "stuck_cancels": null});
    read(
        cx,
        window,
        &room,
        snapshot(vec![running("a1")], Some(detail("a1", counters))),
    );
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.tiles,
        [
            "24 hours: +$12.40 | realised +$12.40, fees $1.50, funding -$0.25",
            "1 week: +$80.10 | realised +$80.10, fees $1.50, funding -$0.25",
            "1 month: -$20.00 | realised -$20.00, fees $1.50, funding -$0.25",
            "All time (epoch 3): +$310.05 | realised +$310.05, fees $1.50, funding -$0.25",
        ]
    );
    // The Now tab: each holding's USD value, then a net row
    // (`redesign-desk-algos`: assertion changed from the moved test).
    assert_eq!(
        d.holdings,
        [
            "BTC 0.5 entry 1001 mark 1003 value $501.50 unrealised +$1.00",
            "Net value $501.50 unrealised +$1.00"
        ]
    );
    // An algo that counts stops: its counters sit under the names it gave,
    // and one it cannot state is unknown, never zero.
    assert_eq!(
        d.activity,
        [
            "Fills: 4, 20, 60, 60",
            "Orders placed: 9, 9, 9, 9",
            "Orders refused: 1, 1, 1, 1",
            "Stops: 2, 2, 2, 2",
            "Stuck cancels: unknown, unknown, unknown, unknown",
        ]
    );
    // Reading the changes, on their own tab: newest first, with who and
    // what was cancelled.
    click(cx, window, "tab-changes");
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.changes,
        [
            "Paused by controlboard, 2 orders cancelled",
            "Enabled by operator"
        ]
    );
}

#[gpui_kit::test]
fn an_algo_that_declares_no_counters_and_a_real_account(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    let real = algo(
        "a1",
        "hyperliquid",
        true,
        false,
        status("fresh", "yes", "running", json!(false)),
    );
    let mut of = detail("a1", json!({}));
    of.figures.iter_mut().for_each(|f| f.epoch = None);
    read(cx, window, &room, snapshot(vec![real], Some(of)));
    let d = drawn(cx, window, &room);
    assert_eq!(d.activity.last().unwrap(), "no counters declared");
    assert_eq!(d.activity.len(), 4);
    assert!(
        d.tiles[3].starts_with("All time (whole history): "),
        "{}",
        d.tiles[3]
    );
    assert_eq!(d.epoch, "", "a real account has no epochs to choose");
    // A real account is halted, never reset (`redesign-desk-algos`); here
    // its execution account is not read, so Halt says why it is off.
    assert_eq!(
        d.controls[2],
        "Halt account: unavailable (Its execution account cannot be read from galata-exec's report.)"
    );
    assert!(!d.controls.iter().any(|c| c.starts_with("Reset")));
}

#[gpui_kit::test]
fn older_trades_are_shown_on_request_and_an_earlier_epoch_is_chosen(cx: &mut TestAppContext) {
    let (window, room, _dir) = open_tall(cx, 4200.);
    stand_in(cx, window, &room, vec![]);
    read(
        cx,
        window,
        &room,
        snapshot(vec![running("a1")], Some(detail("a1", json!({})))),
    );
    click(cx, window, "tab-trades");
    let d = drawn(cx, window, &room);
    assert_eq!(d.trades.len(), TRADES_AT_ONCE);
    assert_eq!(d.trades[0], "BTC Buy 0.5 @ 1000 order a1-r1-0");
    assert!(d.older);
    assert_eq!(d.epoch, "Epoch 3, the current one");

    click(cx, window, "older-trades");
    assert_eq!(drawn(cx, window, &room).trades.len(), 2 * TRADES_AT_ONCE);
    click(cx, window, "older-trades");
    let d = drawn(cx, window, &room);
    assert_eq!(d.trades.len(), 60);
    assert!(!d.older);

    // The last 24 hours hold 24 of them.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.within("trades-period").click(0usize, cx);
    })
    .unwrap();
    assert_eq!(drawn(cx, window, &room).trades.len(), 24);

    // An earlier epoch is asked for, and shown once it is read.
    click(cx, window, "epoch-earlier");
    let view = algos(cx, window, &room);
    assert_eq!(
        cx.update_window(window.into(), |_, _, cx| view.read(cx).shown_epoch())
            .unwrap(),
        Some(2)
    );
    let mut earlier = detail("a1", json!({}));
    earlier.asked_epoch = Some(2);
    read(
        cx,
        window,
        &room,
        snapshot(vec![running("a1")], Some(earlier)),
    );
    let d = drawn(cx, window, &room);
    assert_eq!(d.epoch, "Epoch 2, an earlier one");
    assert_eq!(d.tiles[0], "24 hours: current epoch only");
    click(cx, window, "epoch-current");
    assert_eq!(
        cx.update_window(window.into(), |_, _, cx| view.read(cx).shown_epoch())
            .unwrap(),
        None
    );
}

#[gpui_kit::test]
fn when_galata_markets_stops_answering_the_last_figures_stay_and_are_said_to_be_old(
    cx: &mut TestAppContext,
) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    let read_once = snapshot(vec![running("a1")], Some(detail("a1", json!({}))));
    read(cx, window, &room, read_once.clone());
    assert_eq!(drawn(cx, window, &room).notice, "");

    let mut failed = read_once.clone();
    failed.problem = Some(MarketsError::Unreachable);
    failed.reached_ms = Some(NOW - 42_000);
    read(cx, window, &room, failed);
    let d = drawn(cx, window, &room);
    assert_eq!(d.state, "shown");
    assert_eq!(
        d.notice,
        "galata-markets did not answer. Showing what was read 42 s ago; trying again every few seconds."
    );
    assert_eq!(d.tiles.len(), 4, "the last figures stay on screen");
    assert!(shown(cx, window, "algos-notice"));

    // It answers again: the notice goes.
    read(cx, window, &room, read_once);
    assert_eq!(drawn(cx, window, &room).notice, "");
}

// ---- the controls ----------------------------------------------------------------

#[gpui_kit::test]
fn reset_on_a_running_algo_is_unavailable_and_says_why(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    let sent = stand_in(cx, window, &room, vec![]);
    read(cx, window, &room, snapshot(vec![running("a1")], None));
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.controls,
        [
            "Pause: available",
            "Disable: available",
            "Reset paper account: unavailable (Disable a1 first: an account is not reset under a running algo.)",
        ]
    );
    click(cx, window, "control-reset");
    assert_eq!(
        drawn(cx, window, &room).dialog,
        "",
        "an unavailable control opens nothing"
    );
    assert!(sent.borrow().is_empty());
}

#[gpui_kit::test]
fn disabling_asks_first_and_keeping_things_as_they_are_sends_nothing(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    let sent = stand_in(cx, window, &room, vec![switched(Some(3), &[])]);
    read(cx, window, &room, snapshot(vec![running("a1")], None));

    click(cx, window, "control-disable");
    assert_eq!(drawn(cx, window, &room).dialog, "Disable a1?");
    // The confirmation names the environment the switch is made in.
    assert_eq!(
        drawn(cx, window, &room).dialog_environment,
        "development, which trades no real account"
    );
    assert!(shown(cx, window, "confirm-disable"));
    click(cx, window, crate::dialog::KEEP);
    let d = drawn(cx, window, &room);
    assert_eq!(d.dialog, "");
    assert_eq!(d.report, "");
    assert!(
        sent.borrow().is_empty(),
        "keeping things as they are sends nothing"
    );

    click(cx, window, "control-disable");
    click(cx, window, crate::dialog::GO);
    assert_eq!(
        *sent.borrow(),
        [Write::Switch {
            name: "a1".into(),
            switch: Switch::Disable
        }]
    );
    let d = drawn(cx, window, &room);
    assert_eq!(d.report, "a1 is disabled. 3 resting orders cancelled.");
    assert!(!d.report_problem);
    assert!(shown(cx, window, "dismiss-report"));
}

#[gpui_kit::test]
fn a_cancel_not_acknowledged_is_marked_as_a_problem(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![switched(Some(1), &["a1-r1-7"])]);
    read(cx, window, &room, snapshot(vec![running("a1")], None));
    click(cx, window, "control-disable");
    click(cx, window, crate::dialog::GO);
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.report,
        "a1 is disabled. 1 resting order cancelled. 1 cancel was not acknowledged, so that order may still rest: a1-r1-7."
    );
    assert!(d.report_problem);
}

#[gpui_kit::test]
fn pausing_then_a_runner_that_follows(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    let sent = stand_in(
        cx,
        window,
        &room,
        vec![switched(Some(2), &[]), switched(None, &[])],
    );
    read(cx, window, &room, snapshot(vec![running("a1")], None));
    click(cx, window, "control-pause");
    assert_eq!(drawn(cx, window, &room).dialog, "Pause a1?");
    click(cx, window, crate::dialog::GO);
    assert_eq!(
        *sent.borrow(),
        [Write::Switch {
            name: "a1".into(),
            switch: Switch::Pause
        }]
    );
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.report,
        "a1 is paused. 2 resting orders that would add cancelled."
    );

    // A read from before the pause proves nothing.
    read(cx, window, &room, snapshot(vec![running("a1")], None));
    assert!(
        drawn(cx, window, &room)
            .awaiting
            .contains("Waiting for its runner")
    );

    // The record is paused; the runner has yet to read it.
    let paused = |follows: &str, runner: Value| {
        algo(
            "a1",
            "paper",
            true,
            true,
            status("fresh", follows, "running", runner),
        )
    };
    read(
        cx,
        window,
        &room,
        snapshot(vec![paused("no", json!(false))], None),
    );
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.awaiting,
        "galata-markets has it paused. Waiting for its runner to follow\u{2026}"
    );
    assert!(shown(cx, window, "awaiting-runner"));

    read(
        cx,
        window,
        &room,
        snapshot(vec![paused("yes", json!(true))], None),
    );
    let d = drawn(cx, window, &room);
    assert_eq!(d.awaiting, "Its runner confirmed: it reads paused.");
    assert_eq!(d.list, ["a1: Paused"]);
    assert_eq!(d.controls[0], "Resume: available");

    // Resuming is the same control.
    click(cx, window, "control-resume");
    assert_eq!(drawn(cx, window, &room).dialog, "Resume a1?");
    click(cx, window, crate::dialog::GO);
    assert_eq!(sent.borrow().len(), 2);
    assert_eq!(drawn(cx, window, &room).report, "a1 is resumed.");
}

#[gpui_kit::test]
fn a_switch_with_no_runner_reporting_says_none_confirms_it(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![switched(None, &[])]);
    let never = json!({"freshness": "never", "follows": "unknown", "starts": []});
    read(
        cx,
        window,
        &room,
        snapshot(vec![algo("a1", "paper", false, false, never.clone())], None),
    );
    click(cx, window, "control-enable");
    click(cx, window, crate::dialog::GO);
    read(
        cx,
        window,
        &room,
        snapshot(vec![algo("a1", "paper", true, false, never)], None),
    );
    assert_eq!(
        drawn(cx, window, &room).awaiting,
        "galata-markets has it enabled. No runner is reporting, so none confirms it."
    );
}

#[gpui_kit::test]
fn resetting_takes_a_starting_cash_and_begins_a_new_epoch(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    let sent = stand_in(
        cx,
        window,
        &room,
        vec![
            Err(MarketsError::Refused(
                "algo a1 trades paper/p1 and is enabled: disable it first, then reset".into(),
            )),
            Ok(Wrote::Reset(Reset { epoch: 4 })),
        ],
    );
    read(
        cx,
        window,
        &room,
        snapshot(vec![disabled("a1")], Some(detail("a1", json!({})))),
    );
    assert_eq!(
        drawn(cx, window, &room).controls[2],
        "Reset paper account: available"
    );
    click(cx, window, "control-reset");
    let d = drawn(cx, window, &room);
    assert_eq!(d.dialog, "Reset paper/p1?");
    assert_eq!(d.dialog_problem, "");

    // Without a cash amount nothing is sent.
    click(cx, window, crate::dialog::GO);
    assert!(sent.borrow().is_empty());
    let view = algos(cx, window, &room);
    let type_cash = |cx: &mut TestAppContext, text: &'static str| {
        cx.update_window(window.into(), |_, window, cx| {
            view.update(cx, |view, cx| view.set_cash(text, window, cx))
        })
        .unwrap();
    };
    type_cash(cx, "lots");
    assert!(
        drawn(cx, window, &room)
            .dialog_problem
            .starts_with("Enter the starting cash")
    );
    click(cx, window, crate::dialog::GO);
    assert!(sent.borrow().is_empty());

    // A refusal is said in plain words.
    type_cash(cx, "50,000");
    click(cx, window, crate::dialog::GO);
    assert_eq!(
        *sent.borrow(),
        [Write::Reset {
            name: "a1".into(),
            alias: "p1".into(),
            cash: "50000".into()
        }]
    );
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.report,
        "Not done. galata-markets refused: algo a1 trades paper/p1 and is enabled: disable it first, then reset."
    );
    assert!(d.report_problem);

    click(cx, window, "control-reset");
    type_cash(cx, "50000");
    click(cx, window, crate::dialog::GO);
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.report,
        "paper/p1 is reset: epoch 4 has begun. Its earlier epochs stay readable."
    );
    assert!(!d.report_problem);
    assert_eq!(sent.borrow().len(), 2);
}

#[gpui_kit::test]
fn a_refusal_is_said_in_plain_words_and_an_unanswered_write_is_never_sent_again(
    cx: &mut TestAppContext,
) {
    let (window, room, _dir) = open(cx);
    let sent = stand_in(
        cx,
        window,
        &room,
        vec![
            Err(MarketsError::Refused(
                "a1 trades a real account and has no limits".into(),
            )),
            Err(MarketsError::Unanswered),
        ],
    );
    let real = algo(
        "a1",
        "hyperliquid",
        false,
        false,
        status("fresh", "yes", "disabled", json!(false)),
    );
    read(cx, window, &room, snapshot(vec![real], None));

    // Enabling a real-account algo without limits.
    click(cx, window, "control-enable");
    click(cx, window, crate::dialog::GO);
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.report,
        "Not done. galata-markets refused: a1 trades a real account and has no limits."
    );
    assert!(d.report_problem);
    assert_eq!(
        d.awaiting, "",
        "nothing changed, so no runner is waited for"
    );

    // A write that is not answered.
    click(cx, window, "control-enable");
    click(cx, window, crate::dialog::GO);
    let d = drawn(cx, window, &room);
    assert!(
        d.report.contains("may or may not have gone through"),
        "{}",
        d.report
    );
    assert!(d.report.contains("nothing was sent again"), "{}", d.report);
    assert!(d.report_problem);
    assert_eq!(sent.borrow().len(), 2, "each confirmation sent one request");
    let view = algos(cx, window, &room);
    assert!(
        cx.update_window(window.into(), |_, _, cx| view.read(cx).pending().is_none())
            .unwrap()
    );
}

// ---- the Limits and Params tabs (add-algo-params) -----------------------------

/// An algo on a real account with classes, limits and params, its runner
/// declaring params under names the app has never been built against.
fn tuned(enabled: bool, in_use_stop: i64) -> Value {
    let mut a = algo(
        "a1",
        "hyperliquid",
        enabled,
        false,
        status(
            "fresh",
            "yes",
            if enabled { "running" } else { "disabled" },
            json!(false),
        ),
    );
    a["scope"] = json!([
        {"venue": "hyperliquid", "ticker": "BTC", "class": "crypto"},
        {"venue": "hyperliquid", "ticker": "xyz:GOLD", "class": "commodities"},
        {"venue": "hyperliquid", "ticker": "xyz:SKHX", "class": "equities"}
    ]);
    a["limits"] = json!({"order_usd": "100", "instrument_usd": "500", "gross_usd": "2000",
                         "classes": {"commodities": {"instrument_usd": "300"}}});
    a["params"] = json!({"zeta_budget": {"equities": "180"}, "zeta_stops": 3});
    a["status"]["params"] = json!({
        "reported": "yes",
        "declared": [
            {"name": "zeta_budget", "kind": "usd", "default": "228", "min": "50", "max": "400",
             "unit": "$", "group": "Sizing", "help": "A budget per class", "per": "class",
             "applies": "live", "riskier": "higher"},
            {"name": "zeta_stops", "kind": "int", "default": 3, "min": "2", "max": "6",
             "group": "Grid", "help": "Steps to the stop", "riskier": "higher"},
            {"name": "zeta_floor", "kind": "percent", "default": "0.5", "min": "0.1", "max": "2",
             "group": "Grid", "help": "The narrowest step", "riskier": "lower"},
            {"name": "zeta_mode", "kind": "choice", "default": "entry",
             "choices": ["entry", "level", "off"], "applies": "at_start", "group": "Grid",
             "help": "How it stops"}
        ],
        "in_use": {"zeta_budget": {"commodities": "228", "crypto": "228", "equities": "180"},
                   "zeta_stops": in_use_stop, "zeta_floor": "0.5", "zeta_mode": "entry"},
        "unfit": []
    });
    a
}

fn tuned_detail() -> Detail {
    let mut d = detail("a1", json!({}));
    d.holdings = serde_json::from_value(json!([
        {"ticker": "BTC", "size": "0.004", "mark": "50000"},
        {"ticker": "xyz:SKHX", "size": "-9", "mark": "50"}
    ]))
    .unwrap();
    d
}

fn type_in(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    room: &Entity<Desk>,
    key: &str,
    text: &str,
) {
    let view = algos(cx, window, room);
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |v, cx| v.type_field(key, text, window, cx))
    })
    .unwrap();
    cx.run_until_parked();
}

#[gpui_kit::test]
fn the_limits_tab_shows_each_class_and_a_holding_near_its_cap(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, Vec::new());
    read(
        cx,
        window,
        &room,
        snapshot(vec![tuned(true, 3)], Some(tuned_detail())),
    );
    assert_eq!(drawn(cx, window, &room).tab, "Now");
    click(cx, window, "tab-limits");
    let d = drawn(cx, window, &room);
    assert_eq!(d.tab, "Limits");
    let lines = d.limits.join("\n");
    assert!(
        lines.contains("crypto: order $100.00 (default) · instrument $500.00 (default)"),
        "a class following the default: {lines}"
    );
    assert!(
        lines.contains("commodities: order $100.00 (default) · instrument $300.00 (own)"),
        "{lines}"
    );
    assert!(lines.contains("BTC: $200.00 of $500.00"), "{lines}");
    assert!(
        lines.contains("xyz:SKHX: $450.00 of $500.00 · near its cap"),
        "{lines}"
    );
    assert!(!lines.contains("BTC: $200.00 of $500.00 · near"), "{lines}");
    assert!(lines.contains("held $650.00"), "{lines}");
}

#[gpui_kit::test]
fn the_params_tab_is_drawn_from_a_declaration_it_has_never_seen(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, Vec::new());
    // The runner still runs zeta_stops at 4: the change to 3 is not yet followed.
    read(
        cx,
        window,
        &room,
        snapshot(vec![tuned(true, 4)], Some(tuned_detail())),
    );
    click(cx, window, "tab-params");
    let d = drawn(cx, window, &room);
    assert_eq!(d.params_state, "shown");
    assert_eq!(
        d.params,
        [
            "zeta_budget [commodities]: $228 default",
            "zeta_budget [crypto]: $228 default",
            "zeta_budget [equities]: $180 set",
            "zeta_stops: 3 set · saved, not yet followed",
            "zeta_floor: 0.5% default",
            "zeta_mode: entry default",
        ]
    );
}

#[gpui_kit::test]
fn an_edit_says_what_it_will_do_and_a_value_out_of_range_blocks_review(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, Vec::new());
    read(
        cx,
        window,
        &room,
        snapshot(vec![tuned(true, 3)], Some(tuned_detail())),
    );
    click(cx, window, "tab-params");
    click(cx, window, "edit-params");
    type_in(cx, window, &room, "param-zeta_stops-algo", "4");
    type_in(cx, window, &room, "param-zeta_budget-equities", "150");
    let d = drawn(cx, window, &room);
    assert!(
        d.edits
            .contains(&"param-zeta_stops-algo: riskier · needs the algo disabled".to_string()),
        "a raise on a running algo: {:?}",
        d.edits
    );
    assert!(
        d.edits
            .contains(&"param-zeta_budget-equities: less risk · applies now".to_string()),
        "{:?}",
        d.edits
    );
    assert!(!d.review_blocked);
    type_in(cx, window, &room, "param-zeta_floor-algo", "0.05");
    let d = drawn(cx, window, &room);
    assert!(
        d.edits
            .iter()
            .any(|e| e.starts_with("param-zeta_floor-algo: Outside the allowed 0.1 – 2")),
        "{:?}",
        d.edits
    );
    assert!(d.review_blocked);
    // Review cannot be chosen: nothing opens.
    click(cx, window, "edit-review");
    assert_eq!(drawn(cx, window, &room).dialog, "");
    click(cx, window, "edit-discard");
    assert!(drawn(cx, window, &room).edits.is_empty());
}

#[gpui_kit::test]
fn lowering_and_raising_in_one_edit_lowers_now_then_disables_changes_and_enables(
    cx: &mut TestAppContext,
) {
    use galata_desk_core::markets::LimitsChanged;
    let (window, room, _dir) = open_tall(cx, 1400.);
    let sent = stand_in(
        cx,
        window,
        &room,
        vec![
            Ok(Wrote::Limited(LimitsChanged {
                changed: true,
                cancelled: Some(1),
                unacknowledged: Vec::new(),
            })),
            switched(Some(2), &[]),
            Ok(Wrote::Limited(LimitsChanged {
                changed: true,
                cancelled: Some(0),
                unacknowledged: Vec::new(),
            })),
            switched(None, &[]),
        ],
    );
    read(
        cx,
        window,
        &room,
        snapshot(vec![tuned(true, 3)], Some(tuned_detail())),
    );
    click(cx, window, "tab-limits");
    click(cx, window, "edit-limits");
    type_in(cx, window, &room, "limit-equities-instrument_usd", "400");
    type_in(cx, window, &room, "limit-crypto-order_usd", "150");
    let d = drawn(cx, window, &room);
    assert!(
        d.edits
            .contains(&"limit-equities-instrument_usd: less risk · applies now".to_string()),
        "{:?}",
        d.edits
    );
    assert!(
        d.edits
            .contains(&"limit-crypto-order_usd: riskier · needs the algo disabled".to_string()),
        "{:?}",
        d.edits
    );
    click(cx, window, "edit-review");
    assert_eq!(drawn(cx, window, &room).dialog, "Change a1's limits?");
    click(cx, window, crate::dialog::GO);
    // The lowering alone went, and the raise is offered next.
    let first = sent.borrow().clone();
    assert_eq!(first.len(), 1);
    let Write::Limits { limits, .. } = &first[0] else {
        panic!("{first:?}");
    };
    assert_eq!(
        limits.classes["equities"].instrument_usd.as_deref(),
        Some("400")
    );
    assert!(!limits.classes.contains_key("crypto"), "the raise waits");
    let d = drawn(cx, window, &room);
    assert!(d.report.contains("1 resting order"), "{}", d.report);
    assert_eq!(d.dialog, "Raise a1's risk: disable it first?");
    click(cx, window, crate::dialog::GO);
    let d = drawn(cx, window, &room);
    let sent = sent.borrow().clone();
    assert_eq!(sent.len(), 4, "{sent:?}");
    assert!(matches!(
        &sent[1],
        Write::Switch {
            switch: Switch::Disable,
            ..
        }
    ));
    let Write::Limits { limits, .. } = &sent[2] else {
        panic!("{sent:?}");
    };
    assert_eq!(limits.classes["crypto"].order_usd.as_deref(), Some("150"));
    assert!(matches!(
        &sent[3],
        Write::Switch {
            switch: Switch::Enable,
            ..
        }
    ));
    assert!(d.report.contains("a1 is disabled."), "{}", d.report);
    assert!(d.report.contains("a1 is enabled."), "{}", d.report);
    assert!(!d.report_problem);
}

#[gpui_kit::test]
fn a_refused_change_is_said_in_place_and_the_record_stays_as_stated(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    let sent = stand_in(
        cx,
        window,
        &room,
        vec![Err(MarketsError::Refused(
            "a1 is enabled, and the change to zeta_budget for equities does not lower its risk"
                .into(),
        ))],
    );
    read(
        cx,
        window,
        &room,
        snapshot(vec![tuned(true, 3)], Some(tuned_detail())),
    );
    click(cx, window, "tab-params");
    click(cx, window, "edit-params");
    type_in(cx, window, &room, "param-zeta_budget-equities", "150");
    click(cx, window, "edit-review");
    click(cx, window, crate::dialog::GO);
    let d = drawn(cx, window, &room);
    assert_eq!(sent.borrow().len(), 1);
    assert!(
        d.report.starts_with("Not done. galata-markets refused"),
        "{}",
        d.report
    );
    assert!(d.report_problem);
    assert!(
        d.params
            .contains(&"zeta_budget [equities]: $180 set".to_string()),
        "as galata-markets last stated it: {:?}",
        d.params
    );
}

#[gpui_kit::test]
fn params_that_cannot_be_shown_or_no_longer_fit_are_said(cx: &mut TestAppContext) {
    use galata_desk_core::markets::ParamsChanged;
    let (window, room, _dir) = open(cx);
    let sent = stand_in(
        cx,
        window,
        &room,
        vec![Ok(Wrote::Tuned(ParamsChanged {
            changed: true,
            params: Default::default(),
        }))],
    );
    let mut never = disabled("a1");
    never["status"] = json!({"freshness": "never", "follows": "unknown", "starts": [],
                             "params": {"reported": "never", "declared": null,
                                        "in_use": null, "unfit": []}});
    let mut old = running("a2");
    old["status"]["params"] =
        json!({"reported": "predates", "declared": null, "in_use": null, "unfit": []});
    let mut unfit = tuned(false, 3);
    unfit["name"] = json!("a3");
    unfit["params"]["levels"] = json!(4);
    unfit["status"]["params"]["unfit"] =
        json!([{"name": "levels", "reason": "no longer declared"}]);
    read(cx, window, &room, snapshot(vec![never, old, unfit], None));
    click(cx, window, "tab-params");
    let d = drawn(cx, window, &room);
    assert_eq!(d.params_state, "never");
    assert!(shown(cx, window, "params-never"));
    let view = algos(cx, window, &room);
    cx.update_window(window.into(), |_, _, cx| {
        view.update(cx, |v, cx| v.choose("a2", cx))
    })
    .unwrap();
    assert_eq!(drawn(cx, window, &room).params_state, "predates");
    cx.update_window(window.into(), |_, _, cx| {
        view.update(cx, |v, cx| v.choose("a3", cx))
    })
    .unwrap();
    let d = drawn(cx, window, &room);
    assert_eq!(d.params_state, "shown");
    assert_eq!(
        d.unfit,
        ["levels: no longer declared · its default is used"]
    );
    assert!(shown(cx, window, "params-unfit"));
    // Removing it asks first, then clears it alone.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(
            gpui_kit::ElementId::Name("remove-param-levels-algo".into()),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(drawn(cx, window, &room).dialog, "Change a3's params?");
    click(cx, window, crate::dialog::GO);
    let sent = sent.borrow().clone();
    let [Write::Params { name, batch }] = &sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(name, "a3");
    assert_eq!(batch.clear, [("levels".to_string(), None)]);
    assert!(batch.set.is_empty());
}

// ---- The redesigned top of the section (`redesign-desk-algos`) ----------------

fn line(name: &str, paper: bool, pnl: [Option<i64>; 4]) -> galata_desk_core::algos::lines::Line {
    galata_desk_core::algos::lines::Line {
        name: name.into(),
        state: State::Running,
        account: if paper {
            "paper/p1"
        } else {
            "hyperliquid/algo-acct"
        }
        .into(),
        paper,
        epoch: paper.then_some(3),
        pnl: pnl.map(|p| p.map(rust_decimal::Decimal::from)),
        trades: Some(10),
        holding_usd: Some(rust_decimal::Decimal::from(3250)),
    }
}

fn give_lines(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    room: &Entity<Desk>,
    lines: Vec<galata_desk_core::algos::lines::Line>,
) {
    let view = algos(cx, window, room);
    cx.update(|cx| view.update(cx, |view, cx| view.set_lines(Some(lines), cx)));
}

#[gpui_kit::test]
fn the_real_algos_are_totalled_with_each_ones_share_and_paper_apart(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    read(
        cx,
        window,
        &room,
        snapshot(vec![running("a1"), disabled("a2")], None),
    );
    give_lines(
        cx,
        window,
        &room,
        vec![
            line("algo-1", false, [Some(20), Some(100), Some(-50), Some(300)]),
            line("algo-2", false, [Some(-5), Some(10), Some(40), Some(40)]),
            line("paper-1", true, [Some(0), Some(30), Some(80), Some(80)]),
        ],
    );
    let d = drawn(cx, window, &room);
    assert_eq!(d.real_card[0], "2 algos \u{00B7} holding $6500 now");
    assert!(
        d.real_card[1].starts_with("24 hours + 15.00 \u{00B7} 7 days + 110.00"),
        "{}",
        d.real_card[1]
    );
    assert!(d.real_card[2].ends_with("88%"), "{}", d.real_card[2]);
    assert!(d.real_card[3].ends_with("12%"), "{}", d.real_card[3]);
    assert!(d.real_card.last().unwrap().starts_with("Total + 15.00"));
    // Paper never adds to the real total, and has its own card by epoch.
    assert_eq!(
        d.paper_card[1],
        "\u{25CF} paper-1 Running 7 days + 30.00 epoch + 80.00"
    );
    assert!(d.paper_card.iter().any(|l| l.starts_with("An epoch runs")));
    assert!(shown(cx, window, "algos-real-card") && shown(cx, window, "algos-paper-card"));
}

#[gpui_kit::test]
fn an_unknown_figure_is_never_added_and_the_total_names_who_it_leaves_out(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    read(cx, window, &room, snapshot(vec![running("a1")], None));
    give_lines(
        cx,
        window,
        &room,
        vec![
            line("algo-1", false, [Some(20), None, Some(-50), Some(300)]),
            line("algo-2", false, [Some(-5), Some(10), Some(40), Some(40)]),
        ],
    );
    let d = drawn(cx, window, &room);
    assert!(
        d.real_card[1].contains("7 days + 10.00 (leaves out algo-1)"),
        "{}",
        d.real_card[1]
    );
    assert!(d.real_card[2].contains("unknown"), "{}", d.real_card[2]);
}

#[gpui_kit::test]
fn the_list_groups_real_then_paper_and_says_how_many_need_attention(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    let real = algo(
        "a9",
        "hyperliquid",
        true,
        false,
        status("stale", "yes", "running", json!(false)),
    );
    read(cx, window, &room, snapshot(vec![running("a1"), real], None));
    let d = drawn(cx, window, &room);
    assert_eq!(d.list_heading, "2 algos \u{00B7} 1 needs attention");
    // The real algo is listed first, under REAL; the paper one under PAPER.
    assert!(d.list[0].starts_with("a9"), "{:?}", d.list);
    assert!(shown(cx, window, "algo-group-real") && shown(cx, window, "algo-group-paper"));
    // It opens on the one that needs attention.
    assert_eq!(d.chosen, "a9");
}

// ---- the detail, as the board lays it out (`redesign-desk-algos`) ----------------

fn resting(oid: u64, cloid: &str) -> galata_desk_core::model::OrderRow {
    use galata_desk_core::model::{OrderRow, Side};
    OrderRow {
        account: None,
        placed_ms: NOW - 120_000,
        market: "BTC".into(),
        dex: String::new(),
        kind: "Limit".into(),
        side: Side::Buy,
        remaining: rust_decimal::Decimal::ONE,
        original: rust_decimal::Decimal::ONE,
        price: rust_decimal::Decimal::from(1000),
        reduce_only: false,
        trigger: None,
        oid,
        client_id: Some(cloid.into()),
        tif: None,
        amendable: false,
        asset: None,
        trigger_px: None,
        tpsl: None,
    }
}

fn with_checks(mut algo: Value, checks: Value) -> Value {
    algo["status"]["checks"] = checks;
    algo
}

fn exec_account(halted: bool) -> galata_desk_core::markets::ExecAccount {
    serde_json::from_value(json!({
        "venue": "hyperliquid", "alias": "p1", "kind": "algo", "halted": halted,
        "guard": {"checked_ms": NOW - 5_000, "last_cancelled": {"at_ms": NOW - 600_000, "orders": 2}}
    }))
    .unwrap()
}

fn real(name: &str) -> Value {
    algo(
        name,
        "hyperliquid",
        true,
        false,
        status("fresh", "yes", "running", json!(false)),
    )
}

#[gpui_kit::test]
fn the_detail_names_what_a_paper_algo_trades(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    read(
        cx,
        window,
        &room,
        snapshot(vec![running("a3")], Some(detail("a3", json!({})))),
    );
    let d = drawn(cx, window, &room);
    assert_eq!(d.tag, "PAPER");
    assert_eq!(
        d.trades_line,
        "Trades paper/p3 \u{b7} s3 \u{b7} run r1 \u{b7} epoch 3"
    );
    assert_eq!(d.shapes, ["a3: \u{25CF}"]);
    assert_eq!(
        d.health[3], "Account: paper | paper/p3 \u{b7} epoch 3",
        "a paper account's epoch"
    );
}

#[gpui_kit::test]
fn the_health_strip_finds_a_stuck_cancel_and_a_halted_account(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    let a1 = with_checks(
        real("a1"),
        json!([
            {"client_order_id": "a1-r1-1", "cloid": "0xa", "check": "resting", "since_micros": 1},
            {"client_order_id": "a1-r1-2", "cloid": "0xb", "check": "cancel_unconfirmed",
             "since_micros": 2},
            {"client_order_id": "a1-r1-3", "cloid": "0xc", "check": "resting", "since_micros": 3}
        ]),
    );
    let mut of = detail("a1", json!({}));
    of.orders = Some(vec![
        resting(1, "0xa"),
        resting(2, "0xb"),
        resting(3, "0xc"),
    ]);
    of.account = Some(exec_account(true));
    read(cx, window, &room, snapshot(vec![a1], Some(of)));
    let d = drawn(cx, window, &room);
    assert_eq!(d.tag, "REAL");
    assert_eq!(
        d.health[0],
        "Runner: fresh | reported 4 s ago \u{b7} agrees with its record"
    );
    assert_eq!(d.health[1], "Market data: reading | last 3 s ago");
    assert_eq!(
        d.health[2],
        "Orders: 3 resting, 1 stuck | A cancel is not confirmed. | wrong"
    );
    assert_eq!(
        d.health[3],
        "Account: halted | its guard last cancelled 2 orders 10 min ago | wrong"
    );
    // The Now tab joins each order to its check; the stuck one is marked.
    assert_eq!(d.tab, "Now");
    assert_eq!(
        d.orders[1],
        "BTC Buy 1 at 1000 2 min ago: cancel sent, not confirmed (needs attention)"
    );
    assert_eq!(d.orders[0], "BTC Buy 1 at 1000 2 min ago: resting");
}

#[gpui_kit::test]
fn an_algo_needing_attention_says_why_and_is_marked_with_its_shape(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    let mut stale = status("stale", "yes", "running", json!(false));
    stale["written_at_micros"] = json!(now() - 360 * S);
    let a2 = algo("a2", "paper", true, false, stale);
    let paused = algo(
        "a5",
        "paper",
        true,
        true,
        status("fresh", "yes", "running", json!(true)),
    );
    read(
        cx,
        window,
        &room,
        snapshot(
            vec![running("a1"), a2, paused, disabled("a4")],
            Some(detail("a2", json!({}))),
        ),
    );
    let d = drawn(cx, window, &room);
    assert_eq!(d.chosen, "a2", "it opens on the algo needing attention");
    assert_eq!(
        d.banner,
        "Its runner has not reported for 6 minutes: its resting orders are not being managed."
    );
    assert_eq!(
        d.shapes,
        [
            "a1: \u{25CF}",
            "a2: \u{25B2}",
            "a5: \u{25D0}",
            "a4: \u{25A1}"
        ]
    );
    assert!(d.health[0].ends_with("| wrong"), "{}", d.health[0]);
}

#[gpui_kit::test]
fn a_real_algos_account_is_halted_and_never_resumed_from_the_desk(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    let sent = stand_in(
        cx,
        window,
        &room,
        vec![Ok(Wrote::Halted(
            serde_json::from_value(json!({"halted": true})).unwrap(),
        ))],
    );
    cx.update_window(window.into(), |_, _, cx| {
        room.read(cx)
            .algos_view()
            .update(cx, |view, _| view.set_environment("development".into()))
    })
    .unwrap();
    let mut of = detail("a1", json!({}));
    of.account = Some(exec_account(false));
    read(cx, window, &room, snapshot(vec![real("a1")], Some(of)));
    let d = drawn(cx, window, &room);
    assert_eq!(d.controls[2], "Halt account: available");
    assert!(!d.controls.iter().any(|c| c.starts_with("Reset")));
    assert_eq!(d.health[3].split(" | ").next(), Some("Account: trading"));

    click(cx, window, "control-halt");
    let d = drawn(cx, window, &room);
    assert_eq!(d.dialog, "Halt hyperliquid/p1?");
    assert_eq!(d.dialog_environment, "development");
    assert!(shown(cx, window, "confirm-halt"));
    click(cx, window, "dialog-confirm");
    assert_eq!(
        sent.borrow().as_slice(),
        [Write::Halt {
            name: "a1".into(),
            venue: "hyperliquid".into(),
            alias: "p1".into()
        }]
    );
    let d = drawn(cx, window, &room);
    assert!(
        d.health[3].starts_with("Account: halted"),
        "{}",
        d.health[3]
    );
    assert_eq!(
        d.controls[2],
        "Halt account: unavailable (The account is halted. Resuming it is the operator's.)"
    );
    assert!(!d.controls.iter().any(|c| c.contains("Resume account")));
    assert!(
        d.report.contains("Resuming it is the operator's"),
        "{}",
        d.report
    );
}

#[gpui_kit::test]
fn made_and_done_share_one_period_and_unknown_is_never_zero(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, vec![]);
    let counters = json!({"stops": 2, "stuck_cancels": null});
    read(
        cx,
        window,
        &room,
        snapshot(vec![running("a1")], Some(detail("a1", counters))),
    );
    let d = drawn(cx, window, &room);
    assert_eq!(d.made_period, "24 hours");
    assert_eq!(
        d.made,
        [
            "24 hours: +$12.40 | realised +$12.40, fees $1.50, funding -$0.25",
            "Fills: 4",
            "Orders placed: 9",
            "Orders refused: 1",
            "Stops: 2",
            "Stuck cancels: unknown",
        ]
    );
    cx.update_window(window.into(), |_, _, cx| {
        room.read(cx)
            .algos_view()
            .update(cx, |view, cx| view.set_made_period(1, cx))
    })
    .unwrap();
    let d = drawn(cx, window, &room);
    assert_eq!(d.made_period, "7 days");
    assert_eq!(
        d.made[0],
        "1 week: +$80.10 | realised +$80.10, fees $1.50, funding -$0.25"
    );
    assert_eq!(d.made[1], "Fills: 20");
    assert_eq!(d.made[5], "Stuck cancels: unknown");
}

#[gpui_kit::test]
fn the_limits_table_has_used_and_set_by_columns_and_marks_a_holding_near_its_cap(
    cx: &mut TestAppContext,
) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, Vec::new());
    read(
        cx,
        window,
        &room,
        snapshot(vec![tuned(true, 3)], Some(tuned_detail())),
    );
    click(cx, window, "tab-limits");
    let d = drawn(cx, window, &room);
    let row = |start: &str| {
        d.limit_table
            .iter()
            .find(|l| l.starts_with(start))
            .unwrap_or_else(|| panic!("no {start} in {:?}", d.limit_table))
            .clone()
    };
    // Gross first: the defaults, then what all positions hold of the cap.
    assert_eq!(
        d.limit_table[0],
        "Gross | $100.00 | $500.00 | $650.00 of $2,000.00 | 33% | the defaults"
    );
    // A class with no figures of its own reads the defaults, set by them.
    assert!(
        row("crypto").ends_with("| the default"),
        "{}",
        row("crypto")
    );
    assert!(
        row("commodities").ends_with("| order: default \u{b7} instrument: own"),
        "{}",
        row("commodities")
    );
    // 90% of its cap: marked as needing attention; 40% is not.
    assert_eq!(
        row("  xyz:SKHX"),
        "  xyz:SKHX |  | $500.00 | $450.00 | \u{25B2} 90% | the default"
    );
    assert_eq!(
        row("  BTC"),
        "  BTC |  | $500.00 | $200.00 | 40% | the default"
    );
}

#[gpui_kit::test]
fn the_params_table_says_who_set_each_value_and_when_a_change_applies(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, Vec::new());
    read(
        cx,
        window,
        &room,
        snapshot(vec![tuned(true, 3)], Some(tuned_detail())),
    );
    click(cx, window, "tab-params");
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.params_columns,
        [
            "zeta_budget [commodities]: the default | now; higher needs it disabled",
            "zeta_budget [crypto]: the default | now; higher needs it disabled",
            "zeta_budget [equities]: its record | now; higher needs it disabled",
            "zeta_stops: its record | now; higher needs it disabled",
            "zeta_floor: the default | now; lower needs it disabled",
            "zeta_mode: the default | at the next start",
        ]
    );
}

#[gpui_kit::test]
fn an_algo_with_no_checks_reads_no_check_stated_on_each_order(cx: &mut TestAppContext) {
    let (window, room, _dir) = open(cx);
    stand_in(cx, window, &room, Vec::new());
    let mut of = detail("a1", json!({}));
    of.orders = Some(vec![resting(1, "0xa"), resting(2, "0xb")]);
    read(cx, window, &room, snapshot(vec![running("a1")], Some(of)));
    let d = drawn(cx, window, &room);
    assert_eq!(d.tab, "Now");
    assert!(
        d.orders.iter().all(|o| o.ends_with(": no check stated")),
        "{:?}",
        d.orders
    );
    assert_eq!(
        d.health[2],
        "Orders: 2 resting | No check stated: its runner reports none."
    );
}

#[gpui_kit::test]
fn past_trades_carry_their_order_and_a_desk_change_its_login(cx: &mut TestAppContext) {
    let (window, room, _dir) = open_tall(cx, 4200.);
    stand_in(cx, window, &room, Vec::new());
    let mut of = detail("a1", json!({}));
    of.changes = serde_json::from_value(json!([
        {"action": "enable", "by": "desk", "at": now() - 60 * S, "login": "owner@example.com"},
        {"action": "create", "by": "operator", "at": now() - 3600 * S}
    ]))
    .unwrap();
    read(cx, window, &room, snapshot(vec![running("a1")], Some(of)));
    click(cx, window, "tab-trades");
    let d = drawn(cx, window, &room);
    assert_eq!(d.tab, "Past trades");
    assert_eq!(d.trades[0], "BTC Buy 0.5 @ 1000 order a1-r1-0");
    assert_eq!(
        d.trades[1], "BTC Sell 0.5 @ 1001 order a1-r1-1",
        "newest first"
    );
    click(cx, window, "older-trades");
    assert_eq!(drawn(cx, window, &room).trades.len(), 2 * TRADES_AT_ONCE);
    click(cx, window, "tab-changes");
    let d = drawn(cx, window, &room);
    assert_eq!(
        d.changes,
        ["Enabled by desk (owner@example.com)", "Created by operator"]
    );
}
