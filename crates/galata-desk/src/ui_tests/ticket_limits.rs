//! The ticket's sizes and figures in an environment (`order-actions`;
//! design, gap 2, decided by the owner on 2026-12-13): galata-markets does
//! not state what an account can trade, so the share buttons are shares of
//! this login's order limit and the ticket says so; leverage is shown only
//! where a position is held, from its row; no available margin is shown.
//! An order can carry a take-profit and stop-loss. Nothing in a test reaches
//! a galata-markets. Names and figures are invented.

use std::cell::RefCell;
use std::rc::Rc;

use galata_desk_core::markets::hand::{Answered, HandOrder, Placed};
use galata_desk_core::markets::{ExecAccount, OrderLimits};
use galata_desk_core::model::AccountRef;
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::trade::rules::SizeUnit;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use super::ticket_accounts::{open_ticket, open_with, two_venues};
use crate::portfolio::Portfolio;

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

/// The accounts, the first with an order limit of $1,000 where `limited`.
fn accounts(limited: bool) -> Vec<ExecAccount> {
    let mut accounts = two_venues();
    if limited {
        accounts[0].limits = Some(OrderLimits {
            order_usd: Some("1000".into()),
            instrument_usd: Some("5000".into()),
            price_band_pct: Some("50".into()),
            ..Default::default()
        });
    }
    accounts
}

type Sent = Rc<RefCell<Vec<HandOrder>>>;

/// HYPE's ticket open to buy with a limit at `limit`, its market read.
fn ticket(
    cx: &mut TestAppContext,
    limited: bool,
    limit: &str,
) -> (
    WindowHandle<Root>,
    Entity<Portfolio>,
    Sent,
    tempfile::TempDir,
) {
    let (window, _desk, book, dir) = open_with(cx, accounts(limited));
    let sent: Sent = Rc::default();
    let into = sent.clone();
    cx.update(|cx| {
        book.update(cx, |view, _| {
            view.set_placer(Rc::new(move |order| {
                into.borrow_mut().push(order);
                Box::pin(std::future::ready(Answered {
                    placed: Placed::Resting,
                    repeat: false,
                }))
            }))
        })
    });
    open_ticket(cx, window, &book, "hyperliquid", "HYPE");
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| {
            view.set_ticket_facts(2, d("66.5"), cx);
            view.set_ticket_for_test(Some(true), Some(false), Some(SizeUnit::Usd), None, None, cx);
            view.type_ticket("", limit, window, cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
    (window, book, sent, dir)
}

fn label(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> Option<String> {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find(id)
            .and_then(|found| found.label().map(str::to_string))
    })
    .unwrap()
}

fn press_share(cx: &mut TestAppContext, window: WindowHandle<Root>, pct: u64) {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("ticket-share", pct), cx);
        window.render_frame(cx);
    })
    .unwrap();
}

fn size(cx: &mut TestAppContext, book: &Entity<Portfolio>) -> Option<String> {
    cx.update(|cx| book.read(cx).ticket_size_text(cx))
}

#[gpui_kit::test]
fn the_share_buttons_are_shares_of_the_order_limit_and_the_ticket_says_so(cx: &mut TestAppContext) {
    let (window, book, sent, _dir) = ticket(cx, true, "50");
    assert_eq!(
        label(cx, window, "ticket-share-basis").as_deref(),
        Some(
            "The shares are of this login\u{2019}s order limit, $1,000.00, not of what the account can trade."
        )
    );
    // Half the limit, in dollars.
    press_share(cx, window, 50);
    assert_eq!(size(cx, &book).as_deref(), Some("500"));
    // A quarter of it, in the coin at the order's price: $250 at 50.
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_ticket_for_test(None, None, Some(SizeUnit::Coin), None, None, cx)
        })
    });
    press_share(cx, window, 25);
    assert_eq!(size(cx, &book).as_deref(), Some("5"));
    // The whole limit is an order the ticket can send.
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_ticket_for_test(None, None, Some(SizeUnit::Usd), None, None, cx)
        })
    });
    press_share(cx, window, 100);
    assert_eq!(size(cx, &book).as_deref(), Some("1000"));
    assert_eq!(
        cx.update(|cx| book.read(cx).ticket_state(cx)).map(|s| s.1),
        Some(true)
    );
    assert!(sent.borrow().is_empty(), "a share sends nothing");
}

#[gpui_kit::test]
fn without_an_order_limit_the_shares_cannot_be_pressed_and_say_why(cx: &mut TestAppContext) {
    let (window, book, _sent, _dir) = ticket(cx, false, "50");
    assert_eq!(
        label(cx, window, "ticket-share-basis").as_deref(),
        Some("The shares need this login\u{2019}s order limit, which is not stated.")
    );
    let disabled = cx
        .update_window(window.into(), |_, window, _| {
            window.find(("ticket-share", 50u64)).disabled()
        })
        .unwrap();
    assert_eq!(disabled, Some(true));
    assert_eq!(size(cx, &book).as_deref(), Some(""));
}

#[gpui_kit::test]
fn leverage_is_shown_only_where_a_position_is_held_and_no_available_margin(
    cx: &mut TestAppContext,
) {
    let (window, book, _sent, _dir) = ticket(cx, true, "50");
    // Nothing held: the position, and no leverage and no available margin.
    assert_eq!(
        label(cx, window, "ticket-account-facts").as_deref(),
        Some("Position")
    );
    assert_eq!(label(cx, window, "ticket-leverage"), None);

    // HYPE held in the account the ticket trades from, at 5x cross.
    let mut held = super::position("HYPE", "", 133);
    held.account = Some(AccountRef::new("hyperliquid", "acct"));
    held.size = d("2");
    held.leverage = 5;
    cx.update(|cx| book.update(cx, |view, cx| view.set_positions(vec![held], cx)));
    assert_eq!(
        label(cx, window, "ticket-account-facts").as_deref(),
        Some("Position, Leverage")
    );
    assert_eq!(
        label(cx, window, "ticket-leverage").as_deref(),
        Some("5x Cross")
    );
}

#[gpui_kit::test]
fn an_order_carries_its_take_profit_and_stop_loss(cx: &mut TestAppContext) {
    let (window, book, sent, _dir) = ticket(cx, true, "50");
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| {
            view.set_ticket_for_test(None, None, Some(SizeUnit::Coin), None, Some(true), cx);
            view.type_ticket("2", "50", window, cx);
            view.type_ticket_levels("60", "45", window, cx);
        });
        window.render_frame(cx);
        assert!(window.try_find("ticket-tpsl").is_some(), "offered");
        window.click("dialog-confirm", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let sent = sent.borrow();
    assert_eq!(sent.len(), 1, "one request");
    let order = &sent[0].order;
    assert_eq!(order.take_profit.as_deref(), Some("60"));
    assert_eq!(order.stop_loss.as_deref(), Some("45"));
    assert_eq!(order.kind, None, "a limit order carrying both");
}
