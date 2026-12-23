//! Placing an order from the ticket of an open environment
//! (`order-actions`): one request to galata-markets for the chosen account,
//! under an id of the desk's own and the strategy named, and the outcome
//! shown as galata-markets states it for that id.
//!
//! What places stands in for galata-markets: it keeps what it was sent and
//! answers what a test stages. Nothing in a test reaches a galata-markets
//! or a venue. Names and figures are invented.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use galata_desk_core::markets::hand::{Answered, HandOrder, Placed, Refuser};
use galata_desk_core::model::AccountRef;
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::trade::rules::SizeUnit;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use super::ticket_accounts::{open_ticket, open_with, two_venues};
use crate::portfolio::Placer;
use crate::portfolio::Portfolio;

fn d(text: &str) -> Decimal {
    text.parse().unwrap()
}

/// What stands in for galata-markets: every order sent, and the answers to
/// give in turn (an order rests where none is staged).
#[derive(Default)]
struct Staged {
    sent: RefCell<Vec<HandOrder>>,
    answers: RefCell<VecDeque<Placed>>,
}

impl Staged {
    fn placer(self: &Rc<Self>) -> Placer {
        let staged = self.clone();
        Rc::new(move |order| {
            staged.sent.borrow_mut().push(order);
            let placed = staged
                .answers
                .borrow_mut()
                .pop_front()
                .unwrap_or(Placed::Resting);
            Box::pin(std::future::ready(Answered {
                placed,
                repeat: false,
            }))
        })
    }
}

type Opened = (
    WindowHandle<Root>,
    Entity<Portfolio>,
    Rc<Staged>,
    tempfile::TempDir,
);

/// The development environment open, its accounts read (their limits not
/// figures, so nothing is held against them), placing through
/// the stand-in.
fn open(cx: &mut TestAppContext) -> Opened {
    let (window, _desk, book, dir) = open_with(cx, two_venues());
    let staged = Rc::new(Staged::default());
    let placer = staged.placer();
    cx.update(|cx| book.update(cx, |view, _| view.set_placer(placer)));
    (window, book, staged, dir)
}

/// A ticket on HYPE, its size step and mid read, filled in as typed.
#[allow(clippy::too_many_arguments)]
fn fill(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    book: &Entity<Portfolio>,
    buy: bool,
    limit: Option<&str>,
    size: &str,
    strategy: &str,
) {
    open_ticket(cx, window, book, "hyperliquid", "HYPE");
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| {
            view.set_ticket_facts(2, d("66.5"), cx);
            view.set_ticket_for_test(
                Some(buy),
                Some(limit.is_none()),
                Some(SizeUnit::Coin),
                None,
                None,
                cx,
            );
            view.type_ticket(size, limit.unwrap_or(""), window, cx);
            view.type_ticket_strategy(strategy, window, cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
}

fn confirm(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    cx.update_window(window.into(), |_, window, cx| {
        window.click("dialog-confirm", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
}

fn said(cx: &mut TestAppContext, book: &Entity<Portfolio>) -> (String, Option<String>, bool) {
    cx.update(|cx| book.read(cx).orders_reported())
        .expect("the ticket shows an outcome")
}

#[gpui_kit::test]
fn a_filled_market_order_says_what_was_bought_and_the_lists_are_reloaded(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    staged.answers.borrow_mut().push_back(Placed::Filled {
        size: Some(d("1.50")),
        average: Some(d("66.81")),
    });
    fill(cx, window, &book, true, None, "1.50", "");
    let before = cx.update(|cx| book.read(cx).reloads());
    confirm(cx, window);

    assert_eq!(
        said(cx, &book),
        (
            "Bought 1.5 HYPE at an average of 66.81.".to_string(),
            None,
            false
        )
    );
    assert_eq!(cx.update(|cx| book.read(cx).reloads()), before + 1);

    // One request, for the account chosen: a market order is sent at its
    // worst price, to fill at once or not at all.
    let sent = staged.sent.borrow();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].venue.as_str(), sent[0].alias.as_str()),
        ("hyperliquid", "acct")
    );
    let order = &sent[0].order;
    assert_eq!(order.ticker, "HYPE");
    assert_eq!(order.side.as_deref(), Some("buy"));
    assert_eq!(order.size.as_deref(), Some("1.5"));
    assert_eq!(order.time_in_force.as_deref(), Some("ioc"));
    // 5% through the mid of 66.5, on the market's price step.
    assert_eq!(order.price.as_deref(), Some("69.825"));
    assert!(!order.reduce_only);
}

#[gpui_kit::test]
fn a_limit_order_that_rests_is_said_to_be_listed_in_open_orders(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    // Two HYPE are held in the sub-account and none in the master.
    let mut held = super::position("HYPE", "", 133);
    held.account = Some(AccountRef::new("hyperliquid", "acct_s2"));
    held.size = d("2");
    cx.update(|cx| book.update(cx, |view, cx| view.set_positions(vec![held], cx)));
    fill(cx, window, &book, false, Some("70"), "1.50", "");
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_ticket_for_test(None, None, None, Some(true), None, cx)
        })
    });
    // Reduce-only from the master, which holds none, cannot be sent.
    assert_eq!(
        cx.update(|cx| book.read(cx).ticket_state(cx)).map(|s| s.1),
        Some(false)
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(("ticket-account", 1usize), cx);
    })
    .unwrap();
    confirm(cx, window);

    assert_eq!(
        said(cx, &book),
        (
            "Order placed: Sell 1.5 HYPE at 70. It is resting and listed in Open orders."
                .to_string(),
            None,
            false
        )
    );
    let sent = staged.sent.borrow();
    let order = &sent[0].order;
    assert_eq!(order.side.as_deref(), Some("sell"));
    assert_eq!(order.price.as_deref(), Some("70"));
    assert_eq!(order.time_in_force.as_deref(), Some("gtc"));
    assert!(order.reduce_only);
    assert_eq!(sent[0].alias, "acct_s2");
}

#[gpui_kit::test]
fn a_refusal_names_who_refused_and_a_silence_says_the_order_may_have_gone(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    let cases = [
        (
            Placed::Refused {
                by: Refuser::Markets,
                reason: "the order is worth more than this login's order limit".into(),
            },
            "galata-markets refused the order: the order is worth more than this login's order limit",
        ),
        (
            Placed::Refused {
                by: Refuser::Exec,
                reason: "the account is halted".into(),
            },
            "The execution service refused the order: the account is halted",
        ),
        (
            Placed::Refused {
                by: Refuser::Venue,
                reason: "insufficient margin".into(),
            },
            "The venue refused the order: insufficient margin",
        ),
        (
            Placed::Unknown("galata-markets did not answer".into()),
            "The order's outcome is unknown (galata-markets did not answer). It may or may not have gone through; positions and orders are being reloaded. Check them before sending it again.",
        ),
        (
            Placed::Unknown("galata-markets states its status as unknown".into()),
            "The order's outcome is unknown (galata-markets states its status as unknown). It may or may not have gone through; positions and orders are being reloaded. Check them before sending it again.",
        ),
    ];
    for (answer, text) in cases {
        staged.answers.borrow_mut().push_back(answer);
        fill(cx, window, &book, true, Some("60"), "1", "");
        confirm(cx, window);
        assert_eq!(said(cx, &book), (text.to_string(), None, true));
        cx.update_window(window.into(), |_, window, cx| {
            window.click("ticket-done", cx);
        })
        .unwrap();
    }

    // Partly filled: what filled, and what became of the rest.
    staged.answers.borrow_mut().push_back(Placed::Partly {
        size: d("0.4"),
        average: Some(d("66.9")),
        rests: false,
    });
    fill(cx, window, &book, true, None, "1", "");
    confirm(cx, window);
    assert_eq!(
        said(cx, &book),
        (
            "Bought 0.4 of 1 HYPE at an average of 66.9.".to_string(),
            Some(
                "The rest did not fill within its worst price of 69.825; nothing is left resting."
                    .to_string()
            ),
            false
        )
    );
}

#[gpui_kit::test]
fn two_orders_are_each_sent_with_an_id_of_their_own(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    for price in ["60", "61"] {
        fill(cx, window, &book, true, Some(price), "1", "");
        confirm(cx, window);
        // Both were accepted.
        assert!(!said(cx, &book).2);
        cx.update_window(window.into(), |_, window, cx| {
            window.click("ticket-done", cx);
        })
        .unwrap();
    }
    let sent = staged.sent.borrow();
    let ids: Vec<&str> = sent
        .iter()
        .map(|o| o.order.client_order_id.as_str())
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
    for id in ids {
        // An id galata-markets takes: letters and digits, at most 64.
        assert!(id.len() == 34 && id.chars().all(|c| c.is_ascii_alphanumeric()));
    }
}

fn named(cx: &mut TestAppContext, window: WindowHandle<Root>) -> Option<String> {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find("ticket-strategy-named")
            .and_then(|found| found.label().map(str::to_string))
    })
    .unwrap()
}

#[gpui_kit::test]
fn an_empty_strategy_is_shown_and_sent_as_the_venues_name(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    fill(cx, window, &book, true, Some("60"), "1", "");
    // The ticket says an empty strategy is the venue's name, and what it
    // confirms names it.
    assert!(
        cx.update_window(window.into(), |_, window, _| {
            window.try_find("ticket-strategy-default").is_some()
        })
        .unwrap()
    );
    assert_eq!(named(cx, window).as_deref(), Some("hyperliquid"));
    // It names the environment the order goes to, with its account.
    assert_eq!(
        cx.update_window(window.into(), |_, window, _| {
            window
                .try_find("ticket-environment")
                .and_then(|found| found.label().map(str::to_string))
        })
        .unwrap()
        .as_deref(),
        Some("development, which trades no real account")
    );
    confirm(cx, window);
    // Nothing is named in the request: galata-markets places it under the
    // venue's name.
    assert_eq!(staged.sent.borrow()[0].order.strategy, None);
}

#[gpui_kit::test]
fn a_chosen_strategy_is_named_and_sent_with_the_order(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_strategies_read(
                &[("carry", "carry-bot")],
                "hyperliquid",
                "acct",
                &["trend", "carry", "hedge"],
                cx,
            )
        })
    });
    fill(cx, window, &book, true, Some("60"), "1", "trend");
    // The account's strategies no algo holds are offered.
    assert_eq!(
        cx.update(|cx| book.read(cx).offered_strategies()),
        ["trend", "hedge"]
    );
    assert_eq!(named(cx, window).as_deref(), Some("trend"));
    confirm(cx, window);
    assert_eq!(
        staged.sent.borrow()[0].order.strategy.as_deref(),
        Some("trend")
    );

    // The one just used is offered first from then on.
    cx.update_window(window.into(), |_, window, cx| {
        window.click("ticket-done", cx);
    })
    .unwrap();
    fill(cx, window, &book, true, Some("60"), "1", "hedge");
    confirm(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        window.click("ticket-done", cx);
    })
    .unwrap();
    fill(cx, window, &book, true, Some("60"), "1", "");
    assert_eq!(
        cx.update(|cx| book.read(cx).offered_strategies()),
        ["hedge", "trend"]
    );
}

#[gpui_kit::test]
fn a_strategy_an_algo_holds_is_said_to_be_the_algos_and_cannot_be_sent(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx);
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_strategies_read(&[("carry", "carry-bot")], "hyperliquid", "acct", &[], cx)
        })
    });
    fill(cx, window, &book, true, Some("60"), "1", "carry");
    assert_eq!(
        cx.update(|cx| book.read(cx).ticket_state(cx)),
        Some((
            "The strategy carry is the algo carry-bot\u{2019}s: an order by hand cannot be placed under it."
                .to_string(),
            false
        ))
    );
    confirm(cx, window);
    assert!(staged.sent.borrow().is_empty(), "nothing was sent");

    // A name that is no strategy's is refused before sending too.
    fill(cx, window, &book, true, Some("60"), "1", "not a name");
    assert_eq!(
        cx.update(|cx| book.read(cx).ticket_state(cx)).map(|s| s.1),
        Some(false)
    );
    confirm(cx, window);
    assert!(staged.sent.borrow().is_empty());
}

#[gpui_kit::test]
fn above_the_order_limit_the_ticket_names_the_limit_and_cannot_send(cx: &mut TestAppContext) {
    let (window, _desk, book, _dir) = open_with(cx, {
        let mut accounts = two_venues();
        accounts[0].limits = Some(galata_desk_core::markets::OrderLimits {
            order_usd: Some("1000".into()),
            instrument_usd: Some("5000".into()),
            price_band_pct: Some("5".into()),
            ..Default::default()
        });
        accounts
    });
    let staged = Rc::new(Staged::default());
    let placer = staged.placer();
    cx.update(|cx| book.update(cx, |view, _| view.set_placer(placer)));

    // The ticket shows the limits the order is held to on the account.
    fill(cx, window, &book, true, Some("66"), "10", "");
    let shown = cx
        .update_window(window.into(), |_, window, _| {
            window
                .try_find("ticket-limits")
                .and_then(|found| found.label().map(str::to_string))
        })
        .unwrap();
    assert_eq!(
        shown.as_deref(),
        Some(
            "This login\u{2019}s limits: order $1,000.00, holding in one instrument $5,000.00, price 5% through the mid"
        )
    );
    // 10 HYPE at 66 is within it.
    assert_eq!(
        cx.update(|cx| book.read(cx).ticket_state(cx)).map(|s| s.1),
        Some(true)
    );

    // 16 HYPE at 66 is worth more than the order limit.
    fill(cx, window, &book, true, Some("66"), "16", "");
    assert_eq!(
        cx.update(|cx| book.read(cx).ticket_state(cx)),
        Some((
            "The order is worth $1,056.00, more than this login\u{2019}s order limit of $1,000.00."
                .to_string(),
            false
        ))
    );
    confirm(cx, window);
    assert!(staged.sent.borrow().is_empty(), "nothing was sent");

    // A price further through the mid than the band is named too.
    fill(cx, window, &book, true, Some("72"), "1", "");
    assert_eq!(
        cx.update(|cx| book.read(cx).ticket_state(cx)),
        Some((
            "The price is 8.3% through the mid of 66.5, more than this login\u{2019}s price band of 5%."
                .to_string(),
            false
        ))
    );
}
