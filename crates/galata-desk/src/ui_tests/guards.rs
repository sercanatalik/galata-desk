//! Where an action cannot be sent, it cannot be chosen, and the place
//! offering it says why (`order-actions`): the open environment is not
//! answering, the account does not take this login's orders by hand, or
//! the account is halted. The same guards hold on the Positions tab, the
//! Orders tab, the Markets position panel and the order ticket.
//!
//! Nothing in a test reaches a galata-markets or a venue. Names and
//! figures are invented.

use galata_desk_core::market::MarketId;
use galata_desk_core::model::OrderRow;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use super::book_positions::{facts, open_desk, position, press};
use super::ticket_accounts::{account, open_ticket, open_with, two_venues};
use crate::book::Book;
use crate::desk::{Desk, Room};

fn answering(cx: &mut TestAppContext, desk: &Entity<Desk>, answering: bool) {
    cx.update(|cx| {
        let environment = desk.read(cx).environment().expect("an environment is open");
        environment.update(cx, |e, cx| e.set_answering(answering, cx));
    });
    cx.run_until_parked();
}

fn controls(
    cx: &mut TestAppContext,
    book: &Entity<Book>,
    market: &str,
) -> Vec<(&'static str, bool)> {
    cx.update(|cx| book.read(cx).position_controls())
        .into_iter()
        .find(|listed| listed.0 == market)
        .expect("the position is listed")
        .2
}

fn names(cx: &mut TestAppContext, book: &Entity<Book>, market: &str) -> Vec<String> {
    cx.update(|cx| book.read(cx).position_control_names(market))
}

const OFF: [(&str, bool); 2] = [("close-limit", false), ("close-market", false)];
const ON: [(&str, bool); 2] = [("close-limit", true), ("close-market", true)];

#[gpui_kit::test]
fn an_algo_accounts_position_cannot_be_closed_and_its_controls_say_why(cx: &mut TestAppContext) {
    // One position on an account that takes hand orders, one on the algo
    // account.
    let ((window, book, staged, _dir), desk) = open_desk(
        cx,
        vec![
            position("acct", "NVDA", "10", "154"),
            position("acct_s3", "ETH", "2", "2000"),
        ],
    );
    assert_eq!(controls(cx, &book, "NVDA"), ON);
    assert_eq!(controls(cx, &book, "ETH"), OFF);
    assert_eq!(
        names(cx, &book, "ETH"),
        [
            "Close at limit: Only its algos trade this account.",
            "Close at market: Only its algos trade this account.",
        ]
    );
    // Choosing it anyway opens nothing.
    press(cx, window, &book, "close-market", "ETH");
    assert_eq!(cx.update(|cx| book.read(cx).closing(cx)), None);
    // Close all covers the other account's position only.
    assert_eq!(
        cx.update(|cx| book.read(cx).close_accounts())
            .iter()
            .map(|a| a.label())
            .collect::<Vec<_>>(),
        ["hyperliquid/acct"]
    );
    // The Markets position panel says the same of it.
    let held = cx.update(|cx| desk.read(cx).environment_account());
    cx.update(|cx| {
        let held = held.read(cx);
        assert_eq!(
            held.position_blocked(&MarketId::new("ETH"), cx),
            Some((
                "Only its algos trade this account".to_string(),
                "Position actions cannot be used: Only its algos trade this account.".to_string()
            ))
        );
        assert!(!held.can_act_on_position(&MarketId::new("ETH"), cx));
        assert!(held.can_act_on_position(&MarketId::new("NVDA"), cx));
    });
    assert!(staged.sent.borrow().is_empty());
}

#[gpui_kit::test]
fn a_halted_accounts_position_cannot_be_closed_and_its_orders_can_still_be_cancelled(
    cx: &mut TestAppContext,
) {
    let ((_window, book, staged, _dir), _desk) =
        open_desk(cx, vec![position("acct", "NVDA", "10", "154")]);
    // The desk's resting order and its stop on the same account.
    let (listed, own): (Vec<OrderRow>, Vec<_>) = [
        super::book_orders::limit(1, "NVDA"),
        super::book_orders::stop(2, "NVDA"),
    ]
    .into_iter()
    .unzip();
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_listed_orders(listed, cx);
            view.set_own_orders(
                "hyperliquid",
                "acct",
                serde_json::from_value(serde_json::Value::Array(own)).unwrap(),
                cx,
            );
            // The account is halted.
            view.set_exec_accounts(vec![account("hyperliquid", "acct", "shared", true)], cx);
        })
    });
    assert_eq!(controls(cx, &book, "NVDA"), OFF);
    assert_eq!(
        names(cx, &book, "NVDA"),
        [
            "Close at limit: The account is halted.",
            "Close at market: The account is halted.",
        ]
    );
    assert!(!cx.update(|cx| book.read(cx).can_close_all()));
    // Cancelling the resting order and the stop-loss can still be used; an
    // amendment, which places an order, cannot.
    assert_eq!(
        cx.update(|cx| book.read(cx).order_controls())
            .into_iter()
            .map(|listed| listed.2)
            .collect::<Vec<_>>(),
        [
            vec![("amend-order", false), ("cancel-order", true)],
            vec![("cancel-order", true)],
        ]
    );
    assert!(cx.update(|cx| book.read(cx).can_cancel_many()));
    assert!(staged.sent.borrow().is_empty());
}

#[gpui_kit::test]
fn while_the_environment_is_not_answering_no_action_can_be_used_anywhere(cx: &mut TestAppContext) {
    let ((window, book, staged, _dir), desk) =
        open_desk(cx, vec![position("acct", "NVDA", "10", "154")]);
    let held = cx.update(|cx| desk.read(cx).environment_account());
    let nvda = MarketId::new("NVDA");
    assert!(cx.update(|cx| held.read(cx).can_act_on_position(&nvda, cx)));

    // A close form is open when the environment stops answering.
    press(cx, window, &book, "close-market", "NVDA");
    cx.update(|cx| book.update(cx, |view, cx| view.set_close_facts(facts("154"), cx)));
    assert!(cx.update(|cx| book.read(cx).closing(cx)).unwrap().can_send);
    answering(cx, &desk, false);

    // The open form cannot be sent and says why.
    let said = cx.update(|cx| book.read(cx).closing(cx)).unwrap();
    assert_eq!(
        said.problem.as_deref(),
        Some("The environment is not answering.")
    );
    assert!(!said.can_send);
    cx.update(|cx| book.update(cx, |view, cx| view.confirm_close(cx)));
    assert!(staged.sent.borrow().is_empty());
    cx.update(|cx| book.update(cx, |view, cx| view.keep_position(cx)));

    // The Positions tab says so, and its controls cannot be used.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.try_find("actions-guard").expect("the tab says so").label(),
            Some(
                "The environment is not answering. Order and position actions cannot be used until it answers again."
            )
        );
    })
    .unwrap();
    assert_eq!(controls(cx, &book, "NVDA"), OFF);
    assert!(!cx.update(|cx| book.read(cx).can_close_all()));
    assert!(!cx.update(|cx| book.read(cx).can_cancel_many()));

    // The Markets position panel: Close position cannot be used, and the
    // panel says the environment is not answering.
    cx.update(|cx| {
        let held = held.read(cx);
        assert_eq!(
            held.position_blocked(&nvda, cx)
                .map(|said| said.0)
                .as_deref(),
            Some("The environment is not answering")
        );
        assert!(!held.can_act_on_position(&nvda, cx));
    });
    cx.update_window(window.into(), |_, window, cx| {
        held.update(cx, |held, cx| held.open_close(&nvda, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| book.read(cx).closing(cx)), None);

    // Answering again, everything can be used again.
    answering(cx, &desk, true);
    assert_eq!(controls(cx, &book, "NVDA"), ON);
    assert!(cx.update(|cx| held.read(cx).can_act_on_position(&nvda, cx)));
}

#[gpui_kit::test]
fn the_markets_panels_close_opens_the_portfolio_sections_close_form(cx: &mut TestAppContext) {
    let ((window, book, staged, _dir), desk) =
        open_desk(cx, vec![position("acct", "NVDA", "10", "154")]);
    let held = cx.update(|cx| desk.read(cx).environment_account());
    let nvda = MarketId::new("NVDA");
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| desk.show_room(Room::Markets, cx));
        held.update(cx, |held, cx| held.open_close(&nvda, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    // The same form as the Positions tab's Market button opens, in the
    // Portfolio section, and nothing is sent by opening it.
    let said = cx
        .update(|cx| book.read(cx).closing(cx))
        .expect("the form is open");
    assert_eq!(said.title, "Close at market");
    assert_eq!(said.lines[0], "Position: Long 10 NVDA");
    assert_eq!(cx.update(|cx| desk.read(cx).room()), Some(Room::Portfolio));
    assert!(staged.sent.borrow().is_empty());
    // Backing out leaves the position as it was.
    cx.update(|cx| book.update(cx, |view, cx| view.keep_position(cx)));
    assert!(staged.sent.borrow().is_empty());
}

fn ticket_says(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    book: &Entity<crate::portfolio::Portfolio>,
) -> Option<(String, bool)> {
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| view.type_ticket("100", "", window, cx));
        window.render_frame(cx);
        book.read(cx).ticket_state(cx)
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_ticket_of_a_halted_account_opens_says_so_and_cannot_send(cx: &mut TestAppContext) {
    // The venue's one account that takes hand orders is halted.
    let (window, _desk, book, _dir) = open_with(
        cx,
        vec![
            account("hyperliquid", "acct", "shared", true),
            account("venue-b", "main", "shared", false),
        ],
    );
    // Buy still opens the ticket.
    open_ticket(cx, window, &book, "hyperliquid", "BTC");
    assert_eq!(
        ticket_says(cx, window, &book),
        Some((
            "hyperliquid/acct cannot be traded from: The account is halted.".to_string(),
            false
        ))
    );

    // The account last traded from, halted since, is named among several
    // that cannot be chosen.
    let (window, _desk, book, _dir) = open_with(cx, two_venues());
    cx.update(|cx| {
        crate::Core::get(cx)
            .store
            .remember_ticket_account("hyperliquid", "acct_s2")
            .unwrap();
        book.update(cx, |view, cx| {
            view.set_exec_accounts(
                vec![
                    account("hyperliquid", "acct", "algo", false),
                    account("hyperliquid", "acct_s2", "shared", true),
                ],
                cx,
            )
        });
    });
    open_ticket(cx, window, &book, "hyperliquid", "BTC");
    assert_eq!(
        ticket_says(cx, window, &book),
        Some((
            "hyperliquid/acct_s2 cannot be traded from: The account is halted.".to_string(),
            false
        ))
    );
}

#[gpui_kit::test]
fn the_ticket_says_the_environment_is_not_answering_and_cannot_send(cx: &mut TestAppContext) {
    let (window, desk, book, _dir) = open_with(cx, two_venues());
    open_ticket(cx, window, &book, "hyperliquid", "BTC");
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_ticket_facts(5, "60000".parse().unwrap(), cx)
        })
    });
    // Answering, an account is chosen and the ticket can send.
    let (said, can_send) = ticket_says(cx, window, &book).expect("the ticket is open");
    assert!(can_send, "{said}");

    answering(cx, &desk, false);
    assert_eq!(
        ticket_says(cx, window, &book),
        Some(("The environment is not answering.".to_string(), false))
    );
    // And it sends again once the environment answers.
    answering(cx, &desk, true);
    assert!(ticket_says(cx, window, &book).unwrap().1);
}
