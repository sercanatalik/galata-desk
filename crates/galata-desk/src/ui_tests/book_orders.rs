//! Cancel and amend on the Orders tab of an open environment
//! (`order-actions`): only the desk's own orders carry a control, a
//! confirmation names the order, its account and the environment before
//! anything is sent, and what is confirmed is one request by the order's id.
//!
//! The tab is given the accounts' orders, the desk's own as the execution
//! route lists them, and what stands in for galata-markets. Nothing in a
//! test reaches a galata-markets or a venue. Names and figures are invented.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use galata_desk_core::feed::{Section, Snapshot};
use galata_desk_core::markets::exec::OpenOrder;
use galata_desk_core::markets::hand::{Act, Acted, Change, Refuser};
use galata_desk_core::model::{AccountRef, OrderRow};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::venue::Side;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use crate::book::{Actor, Book, Tab};

pub(super) fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

const MINE: &str = "0x000000000000000000000000000000a1";
const MY_STOP: &str = "0x000000000000000000000000000000a2";
/// `ga`, then algo number 7.
const ALGOS: &str = "0x67610007000000010000000000000002";

fn order(oid: u64, alias: &str, client_id: Option<&str>) -> OrderRow {
    OrderRow {
        account: Some(AccountRef::new("hyperliquid", alias)),
        placed_ms: 1_000,
        market: "NVDA".into(),
        dex: String::new(),
        kind: "Limit".into(),
        side: Side::Buy,
        remaining: d("12"),
        original: d("12"),
        price: d("154.20"),
        reduce_only: false,
        trigger: None,
        oid,
        client_id: client_id.map(str::to_string),
        tif: Some("Gtc".into()),
        amendable: false,
        asset: None,
        trigger_px: None,
        tpsl: None,
    }
}

/// The desk's resting buy and its stop on the shared account, an order
/// placed at the venue on the same account, and an algo's on its own.
fn orders() -> Vec<OrderRow> {
    let mut stop = order(2, "acct", Some(MY_STOP));
    stop.kind = "Stop Market".into();
    stop.side = Side::Sell;
    stop.trigger = Some("Price below 140".into());
    stop.trigger_px = Some(d("140"));
    stop.reduce_only = true;
    stop.tif = None;
    vec![
        order(1, "acct", Some(MINE)),
        stop,
        order(3, "acct", None),
        order(4, "acct_s3", Some(ALGOS)),
    ]
}

fn own() -> Vec<OpenOrder> {
    serde_json::from_value(serde_json::json!([
        {"client_order_id": "d-1", "cloid": MINE, "coin": "NVDA", "side": "bid"},
        {"client_order_id": "d-2", "cloid": MY_STOP, "coin": "NVDA", "side": "ask",
         "type": "stop_loss"},
    ]))
    .unwrap()
}

/// What stands in for galata-markets: every change sent, and the answers
/// to give in turn (done where none is staged).
#[derive(Default)]
pub(super) struct Staged {
    pub(super) sent: RefCell<Vec<Change>>,
    pub(super) answers: RefCell<VecDeque<Acted>>,
}

impl Staged {
    fn actor(self: &Rc<Self>) -> Actor {
        let staged = self.clone();
        Rc::new(move |change| {
            staged.sent.borrow_mut().push(change);
            let acted = staged
                .answers
                .borrow_mut()
                .pop_front()
                .unwrap_or(Acted::Done);
            Box::pin(std::future::ready(acted))
        })
    }
}

type Opened = (
    WindowHandle<Root>,
    Entity<Book>,
    Rc<Staged>,
    tempfile::TempDir,
);

/// Production open on its Orders tab, listing the usual orders.
fn open(cx: &mut TestAppContext) -> Opened {
    open_listing(cx, orders(), own())
}

/// Production open on its Orders tab, listing `listed`, of which the
/// execution route lists `mine` as the desk's own.
pub(super) fn open_listing(
    cx: &mut TestAppContext,
    listed: Vec<OrderRow>,
    mine: Vec<OpenOrder>,
) -> Opened {
    open_listing_desk(cx, listed, mine).0
}

/// The same, with the desk it is open in.
pub(super) fn open_listing_desk(
    cx: &mut TestAppContext,
    listed: Vec<OrderRow>,
    mine: Vec<OpenOrder>,
) -> (Opened, gpui_kit::Entity<crate::desk::Desk>) {
    let (window, desk, dir) = super::environment::open(cx, false);
    super::environment::list(cx, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // The second environment listed trades real accounts.
        window.click("environment-1", cx);
    })
    .unwrap();
    cx.run_until_parked();
    // An environment that trades real accounts is opened by the user's
    // choice, confirmed.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        if window.try_find("environment-open-confirm").is_some() {
            window.click("environment-open-confirm", cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
    let staged = Rc::new(Staged::default());
    let book = cx.update(|cx| desk.read(cx).book_view());
    let actor = staged.actor();
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            let snapshot = Snapshot {
                orders: Section {
                    data: Some(listed),
                    fetched_at: None,
                    error: None,
                },
                ..Snapshot::default()
            };
            view.set_snapshot(snapshot, cx);
            view.set_exec_accounts(super::ticket_accounts::two_venues(), cx);
            view.set_own_orders("hyperliquid", "acct", mine, cx);
            view.set_algo_numbers(&[(7, "trend-bot")], cx);
            view.set_actor(actor);
            view.set_tab(Tab::Orders, cx);
        })
    });
    ((window, book, staged, dir), desk)
}

fn press(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    book: &Entity<Book>,
    id: &'static str,
    oid: u64,
) {
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| view.press_order(id, oid, window, cx));
        window.render_frame(cx);
    })
    .unwrap();
}

pub(super) fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(id, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
}

#[gpui_kit::test]
fn actions_are_offered_only_on_the_desks_own_orders(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    let listed = cx.update(|cx| book.read(cx).order_controls());
    assert_eq!(
        listed,
        [
            // The desk's own limit order: both.
            (
                1,
                "the desk".to_string(),
                vec![("amend-order", true), ("cancel-order", true)]
            ),
            // The desk's own stop: cancelled the same way, never amended.
            (2, "the desk".to_string(), vec![("cancel-order", true)]),
            // Placed at the venue: listed as such, with no control.
            (3, "placed outside galata".to_string(), vec![]),
            // An algo's, under the algo's name, with no control.
            (4, "trend-bot".to_string(), vec![]),
        ]
    );
    // And choosing one anyway opens nothing and sends nothing.
    for oid in [3, 4] {
        press(cx, window, &book, "cancel-order", oid);
        assert_eq!(cx.update(|cx| book.read(cx).confirming(cx)), None);
    }
    press(cx, window, &book, "amend-order", 2);
    assert_eq!(cx.update(|cx| book.read(cx).confirming(cx)), None);
    assert!(staged.sent.borrow().is_empty());
}

#[gpui_kit::test]
fn cancelling_a_limit_order_is_confirmed_then_sent_by_its_id(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    press(cx, window, &book, "cancel-order", 1);
    // The confirmation names the market, side, size and price, the account
    // and its venue, and the environment.
    let said = cx
        .update(|cx| book.read(cx).confirming(cx))
        .expect("a confirmation is open");
    assert_eq!(
        said.lines,
        [
            "Buy 12 NVDA at 154.20",
            "Account: hyperliquid/acct",
            "Environment: production, which trades real accounts",
        ]
    );
    assert!(staged.sent.borrow().is_empty(), "choosing sends nothing");

    // Backing out leaves the order untouched.
    click(cx, window, "dialog-keep");
    assert_eq!(cx.update(|cx| book.read(cx).confirming(cx)), None);
    assert!(staged.sent.borrow().is_empty());

    // Confirmed: one cancel, of that order, by its id.
    press(cx, window, &book, "cancel-order", 1);
    click(cx, window, "dialog-confirm");
    assert_eq!(
        *staged.sent.borrow(),
        [Change {
            venue: "hyperliquid".into(),
            alias: "acct".into(),
            id: "d-1".into(),
            act: Act::Cancel,
        }]
    );
    assert_eq!(
        cx.update(|cx| book.read(cx).order_reported()),
        Some(("Cancelled: Buy 12 NVDA at 154.20.".to_string(), false))
    );
    // The lists are asked for again, and once the order is gone from them
    // it leaves the list.
    assert_eq!(cx.update(|cx| book.read(cx).order_reloads()), 1);
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            let snapshot = Snapshot {
                orders: Section {
                    data: Some(orders().into_iter().filter(|o| o.oid != 1).collect()),
                    fetched_at: None,
                    error: None,
                },
                ..Snapshot::default()
            };
            view.set_snapshot(snapshot, cx);
        })
    });
    let left: Vec<u64> = cx
        .update(|cx| book.read(cx).order_controls())
        .into_iter()
        .map(|o| o.0)
        .collect();
    assert_eq!(left, [2, 3, 4]);
}

#[gpui_kit::test]
fn a_trigger_order_of_the_desks_is_cancelled_in_the_same_way(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    press(cx, window, &book, "cancel-order", 2);
    let said = cx.update(|cx| book.read(cx).confirming(cx)).unwrap();
    assert_eq!(
        said.lines[0],
        "Sell 12 NVDA at 154.20 (Stop Market, Price below 140)"
    );
    click(cx, window, "dialog-confirm");
    assert_eq!(staged.sent.borrow()[0].id, "d-2");
    assert_eq!(staged.sent.borrow()[0].act, Act::Cancel);
}

#[gpui_kit::test]
fn changing_the_price_amends_that_order_and_nothing_changed_cannot_be_sent(
    cx: &mut TestAppContext,
) {
    let (window, book, staged, _dir) = open(cx);
    press(cx, window, &book, "amend-order", 1);
    // The form starts from the order's price and remaining size: nothing
    // is changed yet, so it cannot be sent.
    let said = cx.update(|cx| book.read(cx).confirming(cx)).unwrap();
    assert_eq!(said.problem.as_deref(), Some("Nothing is changed."));
    assert!(!said.can_send);
    click(cx, window, "dialog-confirm");
    assert!(staged.sent.borrow().is_empty());

    // 154.20 to 153.80: the new value is shown, and that the order loses
    // its place in the queue.
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| {
            view.type_amendment("153.80", "12", window, cx)
        });
    })
    .unwrap();
    let said = cx.update(|cx| book.read(cx).confirming(cx)).unwrap();
    assert!(said.can_send);
    assert_eq!(said.lines[3], "New value: $1,845.60");
    assert!(
        said.lines[4].contains("loses its place in the queue"),
        "{:?}",
        said.lines
    );
    assert!(
        said.lines
            .contains(&"Environment: production, which trades real accounts".to_string())
    );
    click(cx, window, "dialog-confirm");
    // One amendment of that order: the price, and the size kept.
    assert_eq!(
        *staged.sent.borrow(),
        [Change {
            venue: "hyperliquid".into(),
            alias: "acct".into(),
            id: "d-1".into(),
            act: Act::Amend {
                price: Some("153.8".into()),
                size: None,
            },
        }]
    );
    assert_eq!(
        cx.update(|cx| book.read(cx).order_reported()),
        Some((
            "Amended: Buy 12 NVDA at 154.20 is now 12 at 153.8.".to_string(),
            false
        ))
    );

    // A size that is no number cannot be sent.
    press(cx, window, &book, "amend-order", 1);
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| {
            view.type_amendment("153.80", "none", window, cx)
        });
    })
    .unwrap();
    assert!(
        !cx.update(|cx| book.read(cx).confirming(cx))
            .unwrap()
            .can_send
    );
}

#[gpui_kit::test]
fn a_refusal_names_who_refused_and_a_silence_says_the_outcome_is_unknown(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    let cases = [
        (
            Acted::Refused {
                by: Refuser::Venue,
                reason: "the order was already filled".into(),
            },
            "The venue refused the cancel: the order was already filled",
        ),
        (
            Acted::Refused {
                by: Refuser::Markets,
                reason: "halted: hyperliquid/acct is halted".into(),
            },
            "galata-markets refused the cancel: halted: hyperliquid/acct is halted",
        ),
        (
            Acted::Unknown("galata-markets did not answer".into()),
            "No answer from galata-markets (galata-markets did not answer). The cancel may or may not have gone through: the order's status could not be read by its id, and the orders are being reloaded.",
        ),
    ];
    for (n, (answer, text)) in cases.into_iter().enumerate() {
        staged.answers.borrow_mut().push_back(answer);
        press(cx, window, &book, "cancel-order", 1);
        click(cx, window, "dialog-confirm");
        assert_eq!(
            cx.update(|cx| book.read(cx).order_reported()),
            Some((text.to_string(), true))
        );
        assert_eq!(cx.update(|cx| book.read(cx).order_reloads()), n + 1);
        assert_eq!(cx.update(|cx| book.read(cx).order_pending()), None);
    }
}

/// A limit order of the desk's in `market`, known by `d-<oid>`.
pub(super) fn limit(oid: u64, market: &str) -> (OrderRow, serde_json::Value) {
    let cloid = format!("0x{:032x}", 0xb0 + oid);
    let mut row = order(oid, "acct", Some(&cloid));
    row.market = market.into();
    (
        row,
        serde_json::json!({"client_order_id": format!("d-{oid}"), "cloid": cloid,
                           "coin": market, "side": "bid"}),
    )
}

/// The same, a stop-loss.
pub(super) fn stop(oid: u64, market: &str) -> (OrderRow, serde_json::Value) {
    let (mut row, own) = limit(oid, market);
    row.kind = "Stop Market".into();
    row.side = Side::Sell;
    row.trigger = Some("Price below 140".into());
    row.trigger_px = Some(d("140"));
    row.reduce_only = true;
    (row, own)
}

fn open_with(cx: &mut TestAppContext, listed: Vec<(OrderRow, serde_json::Value)>) -> Opened {
    let (rows, own): (Vec<_>, Vec<_>) = listed.into_iter().unzip();
    open_listing(
        cx,
        rows,
        serde_json::from_value(serde_json::Value::Array(own)).unwrap(),
    )
}

fn sent_ids(staged: &Staged) -> Vec<String> {
    staged
        .sent
        .borrow()
        .iter()
        .map(|change| {
            assert_eq!(change.act, Act::Cancel);
            assert_eq!(
                (change.venue.as_str(), change.alias.as_str()),
                ("hyperliquid", "acct")
            );
            change.id.clone()
        })
        .collect()
}

#[gpui_kit::test]
fn cancel_all_leaves_a_stop_resting_unless_it_is_included(cx: &mut TestAppContext) {
    // Two limit orders and a stop-loss of the desk's are listed.
    let (window, book, staged, _dir) =
        open_with(cx, vec![limit(1, "NVDA"), limit(2, "ETH"), stop(3, "NVDA")]);
    cx.update(|cx| book.update(cx, |view, cx| view.open_cancel_many(cx)));
    // The confirmation says how many it covers and lists them, the
    // protective order apart; nothing is sent yet.
    let said = cx.update(|cx| book.read(cx).cancelling_many()).unwrap();
    assert_eq!(said.title, "Cancel all orders?");
    assert_eq!(
        said.lines,
        [
            "2 orders of the desk\u{2019}s on hyperliquid/acct",
            "Buy 12 NVDA at 154.20",
            "Buy 12 ETH at 154.20",
            "Take-profit and stop-loss orders, left resting:",
            "Sell 12 NVDA at 154.20 (Stop Market, Price below 140)",
            "Account: hyperliquid/acct",
            "Environment: production, which trades real accounts",
        ]
    );
    assert!(staged.sent.borrow().is_empty());

    click(cx, window, "dialog-confirm");
    // The two are cancelled, each by its id; the stop-loss rests.
    assert_eq!(sent_ids(&staged), ["d-1", "d-2"]);
    assert_eq!(
        cx.update(|cx| book.read(cx).order_reported()),
        Some((
            "Cancelled 2 orders. 1 protective order was left resting.".to_string(),
            false
        ))
    );
    assert_eq!(cx.update(|cx| book.read(cx).order_reloads()), 1);

    // Included: all three, and the confirmation says so.
    staged.sent.borrow_mut().clear();
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.open_cancel_many(cx);
            view.include_protective(true, cx);
        })
    });
    let said = cx.update(|cx| book.read(cx).cancelling_many()).unwrap();
    assert_eq!(
        said.lines[0],
        "3 orders of the desk\u{2019}s on hyperliquid/acct"
    );
    assert!(
        said.lines
            .contains(&"Take-profit and stop-loss orders, included:".to_string())
    );
    click(cx, window, "dialog-confirm");
    assert_eq!(sent_ids(&staged), ["d-1", "d-2", "d-3"]);
    assert_eq!(
        cx.update(|cx| book.read(cx).order_reported()),
        Some(("Cancelled 3 orders.".to_string(), false))
    );
}

#[gpui_kit::test]
fn cancelling_one_markets_orders_cancels_only_that_market(cx: &mut TestAppContext) {
    // Two ETH orders and one BTC order of the desk's are listed.
    let (window, book, staged, _dir) =
        open_with(cx, vec![limit(1, "ETH"), limit(2, "BTC"), limit(3, "ETH")]);
    cx.update(|cx| book.update(cx, |view, cx| view.open_cancel_many(cx)));
    // Only markets with an order of the desk's own are offered.
    assert_eq!(
        cx.update(|cx| book.read(cx).many_markets()),
        [
            ("ETH".to_string(), String::new()),
            ("BTC".to_string(), String::new())
        ]
    );
    // ETH is the first market offered.
    click(cx, window, "dialog-keep");
    cx.update(|cx| book.update(cx, |view, cx| view.open_cancel_many(cx)));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("cancel-scope", 0usize), cx);
    })
    .unwrap();
    // The confirmation names the market, says how many and lists them.
    let said = cx.update(|cx| book.read(cx).cancelling_many()).unwrap();
    assert_eq!(said.title, "Cancel ETH\u{2019}s orders?");
    assert_eq!(
        said.lines[..3],
        [
            "2 orders of the desk\u{2019}s on hyperliquid/acct in ETH",
            "Buy 12 ETH at 154.20",
            "Buy 12 ETH at 154.20",
        ]
    );
    click(cx, window, "dialog-confirm");
    assert_eq!(sent_ids(&staged), ["d-1", "d-3"], "the BTC order is not");
    assert_eq!(
        cx.update(|cx| book.read(cx).order_reported()),
        Some(("Cancelled 2 orders.".to_string(), false))
    );
}

#[gpui_kit::test]
fn an_order_that_was_not_cancelled_is_named_with_the_reason(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) =
        open_with(cx, vec![limit(1, "NVDA"), limit(2, "ETH"), limit(3, "BTC")]);
    // The third fills before its cancel is handled.
    staged.answers.borrow_mut().extend([
        Acted::Done,
        Acted::Done,
        Acted::Refused {
            by: Refuser::Venue,
            reason: "the order was already filled".into(),
        },
    ]);
    cx.update(|cx| book.update(cx, |view, cx| view.open_cancel_many(cx)));
    click(cx, window, "dialog-confirm");
    assert_eq!(
        cx.update(|cx| book.read(cx).order_reported()),
        Some((
            "Cancelled 2 orders. Not cancelled: Buy 12 BTC at 154.20: The venue refused the cancel: the order was already filled."
                .to_string(),
            true
        ))
    );
    assert_eq!(cx.update(|cx| book.read(cx).order_pending()), None);
}

#[gpui_kit::test]
fn with_no_order_of_the_desks_own_cancel_all_cannot_be_used(cx: &mut TestAppContext) {
    // An order placed at the venue and an algo's: none of the desk's.
    let listed = vec![order(3, "acct", None), order(4, "acct_s3", Some(ALGOS))];
    let (window, book, staged, _dir) = open_listing(cx, listed, Vec::new());
    assert!(!cx.update(|cx| book.read(cx).can_cancel_many()));
    cx.update(|cx| book.update(cx, |view, cx| view.open_cancel_many(cx)));
    assert_eq!(cx.update(|cx| book.read(cx).cancelling_many()), None);
    let _ = window;
    assert!(staged.sent.borrow().is_empty());

    // A market holding only a protective order covers nothing until it is
    // included, and cannot be sent.
    let (window, book, staged, _dir) = open_with(cx, vec![stop(1, "NVDA")]);
    cx.update(|cx| book.update(cx, |view, cx| view.open_cancel_many(cx)));
    let said = cx.update(|cx| book.read(cx).cancelling_many()).unwrap();
    assert!(!said.can_send);
    click(cx, window, "dialog-confirm");
    assert!(staged.sent.borrow().is_empty());
}
