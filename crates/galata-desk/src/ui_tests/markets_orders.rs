//! Cancelling from the Markets position panel (`order-actions`, "Same
//! guards in Markets"): its Cancel and its Cancel all open the Portfolio
//! section's own confirmations, on the desk's own orders alone, and nothing
//! is sent until the user confirms. Nothing in a test reaches a
//! galata-markets or a venue. Names and figures are invented.

use galata_desk_core::market::MarketId;
use galata_desk_core::markets::hand::Act;
use galata_desk_core::model::OrderRow;
use gpui_kit::{AppContext, Entity, TestAppContext};

use super::book_orders::{click, limit, open_listing_desk, stop};
use crate::book::Book;
use crate::desk::{Desk, Room};
use crate::portfolio::Portfolio;

/// In NVDA: a resting buy (1) and a stop (2) of the desk's own, and an order
/// placed at the venue (3); in ETH, one of the desk's own (5).
fn listed() -> (Vec<OrderRow>, serde_json::Value) {
    let (outside, _) = limit(3, "NVDA");
    let mut outside = outside;
    outside.client_id = None;
    let mine = [limit(1, "NVDA"), stop(2, "NVDA"), limit(5, "ETH")];
    let mut rows: Vec<OrderRow> = mine.iter().map(|(r, _)| r.clone()).collect();
    rows.push(outside);
    let own = serde_json::Value::Array(mine.into_iter().map(|(_, o)| o).collect());
    (rows, own)
}

struct Opened {
    window: gpui_kit::WindowHandle<gpui_kit::base::Root>,
    desk: Entity<Desk>,
    book: Entity<Book>,
    held: Entity<Portfolio>,
    staged: std::rc::Rc<super::book_orders::Staged>,
    _dir: tempfile::TempDir,
}

/// Production open on Markets, the book and the account Markets reads both
/// listing the orders.
fn open(cx: &mut TestAppContext) -> Opened {
    let (rows, own) = listed();
    let ((window, book, staged, dir), desk) =
        open_listing_desk(cx, rows.clone(), serde_json::from_value(own).unwrap());
    let held = cx.update(|cx| desk.read(cx).environment_account());
    cx.update(|cx| {
        held.update(cx, |p, cx| p.set_orders(rows, cx));
        desk.update(cx, |d, cx| d.show_room(Room::Markets, cx));
    });
    Opened {
        window,
        desk,
        book,
        held,
        staged,
        _dir: dir,
    }
}

#[gpui_kit::test]
fn only_the_desks_own_orders_are_offered_from_markets(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update(|cx| {
        let held = o.held.read(cx);
        assert!(held.order_cancellable(1, cx));
        assert!(held.order_cancellable(2, cx));
        // Placed outside galata: shown, and not offered.
        assert!(!held.order_cancellable(3, cx));
        assert!(held.market_cancellable(&MarketId::new("NVDA"), cx));
        assert!(!held.market_cancellable(&MarketId::new("SOL"), cx));
    });
    // Choosing the order outside galata opens nothing.
    cx.update_window(o.window.into(), |_, window, cx| {
        o.held.update(cx, |p, cx| p.open_cancel(3, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(o.book.read(cx).confirming(cx), None));
}

#[gpui_kit::test]
fn cancel_from_markets_opens_the_books_confirmation_and_sends_only_once_confirmed(
    cx: &mut TestAppContext,
) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        o.held.update(cx, |p, cx| p.open_cancel(1, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let said = cx
        .update(|cx| o.book.read(cx).confirming(cx))
        .expect("the book's confirmation is open");
    assert_eq!(said.title, "Cancel this order?");
    assert!(
        said.lines
            .contains(&"Account: hyperliquid/acct".to_string())
    );
    assert_eq!(
        cx.update(|cx| o.desk.read(cx).room()),
        Some(Room::Portfolio)
    );
    assert!(
        o.staged.sent.borrow().is_empty(),
        "nothing sent before confirming"
    );
    click(cx, o.window, "dialog-confirm");
    let sent: Vec<(String, Act)> = o
        .staged
        .sent
        .borrow()
        .iter()
        .map(|c| (c.id.clone(), c.act.clone()))
        .collect();
    assert_eq!(sent, [("d-1".to_string(), Act::Cancel)]);
}

#[gpui_kit::test]
fn cancel_all_from_markets_covers_that_market_and_leaves_the_stop(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update_window(o.window.into(), |_, window, cx| {
        o.held.update(cx, |p, cx| {
            p.open_cancel_market(&MarketId::new("NVDA"), window, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    let said = cx
        .update(|cx| o.book.read(cx).cancelling_many())
        .expect("the book's cancel of several is open");
    assert_eq!(said.title, "Cancel NVDA\u{2019}s orders?");
    assert_eq!(
        said.lines[0],
        "1 order of the desk\u{2019}s on hyperliquid/acct in NVDA"
    );
    assert!(
        said.lines
            .contains(&"Take-profit and stop-loss orders, left resting:".to_string())
    );
    assert_eq!(
        cx.update(|cx| o.desk.read(cx).room()),
        Some(Room::Portfolio)
    );
    assert!(
        o.staged.sent.borrow().is_empty(),
        "nothing sent before confirming"
    );
    cx.update(|cx| o.book.update(cx, |b, cx| b.confirm_cancel_many(cx)));
    cx.run_until_parked();
    let sent: Vec<String> = o
        .staged
        .sent
        .borrow()
        .iter()
        .map(|c| c.id.clone())
        .collect();
    // The resting buy only: not the stop, not ETH's, not the venue's.
    assert_eq!(sent, ["d-1"]);
}

#[gpui_kit::test]
fn while_the_environment_is_not_answering_nothing_is_offered_from_markets(cx: &mut TestAppContext) {
    let o = open(cx);
    cx.update(|cx| {
        let environment = o.desk.read(cx).environment().unwrap();
        environment.update(cx, |e, cx| e.set_answering(false, cx));
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let held = o.held.read(cx);
        assert!(!held.order_cancellable(1, cx));
        assert!(!held.market_cancellable(&MarketId::new("NVDA"), cx));
    });
}
