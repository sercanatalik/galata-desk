//! Close, close with a limit and Close all on the Positions tab of an open
//! environment (`order-actions`): each is confirmed first, naming the
//! account and the environment, and each request is one reduce-only order
//! on the other side of the position, on the position's own account.
//!
//! The tab is given the positions, what a read of each market returned, and
//! what stands in for galata-markets. Nothing in a test reaches a
//! galata-markets or a venue. Names and figures are invented.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use galata_desk_core::feed::{Section, Snapshot};
use galata_desk_core::markets::hand::{Answered, HandOrder, Placed, Refuser};
use galata_desk_core::model::MarginMode;
use galata_desk_core::model::{AccountRef, Holdings, PositionRow};
use galata_desk_core::trade::assets::Asset;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use super::book_orders::{click, d};
use crate::book::{Book, Closer, Facts, Tab};

pub(super) fn position(alias: &str, market: &str, size: &str, mark: &str) -> PositionRow {
    let (size, mark) = (d(size), d(mark));
    PositionRow {
        account: Some(AccountRef::new("hyperliquid", alias)),
        market: market.into(),
        dex: String::new(),
        leverage: 5,
        mode: MarginMode::Cross,
        size,
        value: (size * mark).abs(),
        entry: mark,
        mark: Some(mark),
        pnl: d("0"),
        roe: d("0"),
        liquidation: None,
        margin: d("100"),
        funding: d("0"),
        asset: None,
        option: None,
    }
}

/// A market whose sizes have two decimals, at `mid`.
pub(super) fn facts(mid: &str) -> Facts {
    Facts::Got {
        asset: Asset {
            number: 0,
            sz_decimals: 2,
            spot: false,
        },
        mid: Some(d(mid)),
    }
}

/// What stands in for galata-markets: every order sent, and the outcomes
/// to give in turn (filled whole where none is staged).
#[derive(Default)]
pub(super) struct Staged {
    pub(super) sent: RefCell<Vec<HandOrder>>,
    pub(super) answers: RefCell<VecDeque<Placed>>,
}

impl Staged {
    pub(super) fn closer(self: &Rc<Self>) -> Closer {
        let staged = self.clone();
        Rc::new(move |order| {
            staged.sent.borrow_mut().push(order);
            let placed = staged
                .answers
                .borrow_mut()
                .pop_front()
                .unwrap_or(Placed::Filled {
                    size: None,
                    average: None,
                });
            Box::pin(std::future::ready(Answered {
                placed,
                repeat: false,
            }))
        })
    }

    /// Each order sent, as its account, market, side, size, price, time in
    /// force and whether it is reduce-only.
    fn orders(&self) -> Vec<String> {
        self.sent
            .borrow()
            .iter()
            .map(|sent| {
                let o = &sent.order;
                assert!(!o.client_order_id.is_empty(), "each carries an id");
                format!(
                    "{}/{} {} {} {} at {} {}{}",
                    sent.venue,
                    sent.alias,
                    o.ticker,
                    o.side.as_deref().unwrap_or("?"),
                    o.size.as_deref().unwrap_or("?"),
                    o.price.as_deref().unwrap_or("?"),
                    o.time_in_force.as_deref().unwrap_or("?"),
                    if o.reduce_only { " reduce-only" } else { "" }
                )
            })
            .collect()
    }
}

pub(super) type Opened = (
    WindowHandle<Root>,
    Entity<Book>,
    Rc<Staged>,
    tempfile::TempDir,
);

/// Production open on its Positions tab, holding `positions`.
pub(super) fn open(cx: &mut TestAppContext, positions: Vec<PositionRow>) -> Opened {
    open_desk(cx, positions).0
}

/// The same, with the desk it is open in.
pub(super) fn open_desk(
    cx: &mut TestAppContext,
    positions: Vec<PositionRow>,
) -> (Opened, Entity<crate::desk::Desk>) {
    let ((window, book, _orders, dir), desk) =
        super::book_orders::open_listing_desk(cx, Vec::new(), Vec::new());
    let staged = Rc::new(Staged::default());
    let closer = staged.closer();
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            let snapshot = Snapshot {
                holdings: Section {
                    data: Some(Holdings {
                        positions,
                        ..Holdings::default()
                    }),
                    fetched_at: None,
                    error: None,
                },
                ..Snapshot::default()
            };
            view.set_snapshot(snapshot, cx);
            view.set_closer(closer);
            view.set_tab(Tab::Positions, cx);
        })
    });
    ((window, book, staged, dir), desk)
}

fn long_nvda() -> PositionRow {
    position("acct", "NVDA", "10", "154")
}

pub(super) fn press(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    book: &Entity<Book>,
    id: &'static str,
    market: &str,
) {
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| {
            let key = view
                .position_controls()
                .into_iter()
                .find(|listed| listed.0 == market)
                .expect("the position is listed")
                .1;
            view.press_position(id, key, window, cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
}

fn with_facts(cx: &mut TestAppContext, book: &Entity<Book>, read: Facts) {
    cx.update(|cx| book.update(cx, |view, cx| view.set_close_facts(read, cx)));
}

fn reported(cx: &mut TestAppContext, book: &Entity<Book>) -> Option<(String, bool)> {
    cx.update(|cx| book.read(cx).order_reported())
}

#[gpui_kit::test]
fn a_market_close_sends_the_size_and_worst_price_shown(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx, vec![long_nvda()]);
    assert_eq!(
        cx.update(|cx| book.read(cx).position_controls())[0].2,
        [("close-limit", true), ("close-market", true)]
    );
    press(cx, window, &book, "close-market", "NVDA");
    // It waits for the market to be read, and cannot be sent meanwhile.
    let said = cx.update(|cx| book.read(cx).closing(cx)).unwrap();
    assert_eq!(said.title, "Close at market");
    assert_eq!(said.problem.as_deref(), Some("Reading the market\u{2026}"));
    assert!(!said.can_send);
    click(cx, window, "dialog-confirm");
    assert!(staged.sent.borrow().is_empty());

    // The whole position, at no worse than 5% under the price of 154; the
    // confirmation names the account, its venue and the environment.
    with_facts(cx, &book, facts("154"));
    let said = cx.update(|cx| book.read(cx).closing(cx)).unwrap();
    assert_eq!(
        said.lines,
        [
            "Position: Long 10 NVDA",
            "Sell 10 NVDA at no worse than 146.3, reduce-only: it fills at once or not at all",
            "Account: hyperliquid/acct",
            "Environment: production, which trades real accounts",
        ]
    );
    assert!(said.can_send);

    // A quarter, rounded down to the size step.
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| view.pick_close_share(25, window, cx));
    })
    .unwrap();
    assert_eq!(
        cx.update(|cx| book.read(cx).close_size(cx)).as_deref(),
        Some("2.5")
    );
    assert!(staged.sent.borrow().is_empty(), "nothing is sent yet");

    click(cx, window, "dialog-confirm");
    assert_eq!(
        staged.orders(),
        ["hyperliquid/acct NVDA sell 2.5 at 146.3 ioc reduce-only"]
    );
    assert_eq!(
        reported(cx, &book),
        Some(("Closed 2.5 NVDA.".to_string(), false))
    );
    assert_eq!(cx.update(|cx| book.read(cx).order_reloads()), 1);
}

#[gpui_kit::test]
fn a_short_is_closed_by_buying_and_backing_out_sends_nothing(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx, vec![position("acct_s2", "ETH", "-3", "2000")]);
    press(cx, window, &book, "close-market", "ETH");
    with_facts(cx, &book, facts("2000"));
    // Backing out leaves the position as it was.
    click(cx, window, "dialog-keep");
    assert_eq!(cx.update(|cx| book.read(cx).closing(cx)), None);
    assert!(staged.sent.borrow().is_empty());

    press(cx, window, &book, "close-market", "ETH");
    with_facts(cx, &book, facts("2000"));
    click(cx, window, "dialog-confirm");
    // On the position's own account, the other way, 5% over the price.
    assert_eq!(
        staged.orders(),
        ["hyperliquid/acct_s2 ETH buy 3 at 2100 ioc reduce-only"]
    );
}

#[gpui_kit::test]
fn the_close_form_names_what_to_fix(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx, vec![long_nvda()]);
    press(cx, window, &book, "close-market", "NVDA");
    with_facts(cx, &book, facts("154"));
    for (size, fix) in [
        ("lots", "number"),
        // More than is held.
        ("11", "position"),
        // Finer than the size step.
        ("1.234", "decimal"),
    ] {
        cx.update_window(window.into(), |_, window, cx| {
            book.update(cx, |view, cx| view.type_close(size, "", window, cx));
        })
        .unwrap();
        let said = cx.update(|cx| book.read(cx).closing(cx)).unwrap();
        assert!(!said.can_send, "{size}");
        let problem = said.problem.unwrap_or_default();
        assert!(problem.contains(fix), "{size}: {problem}");
        click(cx, window, "dialog-confirm");
    }
    assert!(staged.sent.borrow().is_empty());

    // A market whose price cannot be read stops a market close, and says so.
    with_facts(
        cx,
        &book,
        Facts::Failed("galata-markets did not answer".into()),
    );
    let said = cx.update(|cx| book.read(cx).closing(cx)).unwrap();
    assert_eq!(
        said.problem.as_deref(),
        Some("The market could not be read: galata-markets did not answer.")
    );
    assert!(!said.can_send);
}

#[gpui_kit::test]
fn a_limit_close_sends_the_price_typed_and_rests(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx, vec![long_nvda()]);
    press(cx, window, &book, "close-limit", "NVDA");
    // A limit close needs the size step, not a price.
    with_facts(
        cx,
        &book,
        Facts::Got {
            asset: Asset {
                number: 0,
                sz_decimals: 2,
                spot: false,
            },
            mid: None,
        },
    );
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| view.type_close("4", "160.5", window, cx));
    })
    .unwrap();
    let said = cx.update(|cx| book.read(cx).closing(cx)).unwrap();
    assert_eq!(said.title, "Close with a limit order");
    assert_eq!(
        said.lines[1],
        "Sell 4 NVDA at 160.5, reduce-only: it rests until it fills or is cancelled"
    );
    staged.answers.borrow_mut().push_back(Placed::Resting);
    click(cx, window, "dialog-confirm");
    assert_eq!(
        staged.orders(),
        ["hyperliquid/acct NVDA sell 4 at 160.5 gtc reduce-only"]
    );
    assert_eq!(
        reported(cx, &book),
        Some((
            "Close order placed: Sell 4 NVDA at 160.5. It is resting and listed in Open orders."
                .to_string(),
            false
        ))
    );
}

#[gpui_kit::test]
fn close_all_lists_one_accounts_positions_and_sends_one_order_each(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(
        cx,
        vec![
            long_nvda(),
            position("acct", "ETH", "-3", "2000"),
            position("acct_s2", "BTC", "1", "60000"),
        ],
    );
    assert!(cx.update(|cx| book.read(cx).can_close_all()));
    cx.update(|cx| book.update(cx, |view, cx| view.open_close_all(cx)));
    with_facts(cx, &book, facts("100"));
    // One account's positions, each with what will be sent; the other
    // account's position is not among them.
    let said = cx.update(|cx| book.read(cx).closing(cx)).unwrap();
    assert_eq!(
        said.lines,
        [
            "2 positions on hyperliquid/acct, at market",
            "Sell 10 NVDA at no worse than 95",
            "Buy 3 ETH at no worse than 105",
            "Each is one reduce-only order: it fills at once or not at all.",
            "Account: hyperliquid/acct",
            "Environment: production, which trades real accounts",
        ]
    );
    assert!(staged.sent.borrow().is_empty());

    // The second did not fill within its worst price.
    staged.answers.borrow_mut().extend([
        Placed::Filled {
            size: Some(d("10")),
            average: Some(d("99.5")),
        },
        Placed::Cancelled {
            by: None,
            reason: None,
        },
    ]);
    click(cx, window, "dialog-confirm");
    assert_eq!(
        staged.orders(),
        [
            "hyperliquid/acct NVDA sell 10 at 95 ioc reduce-only",
            "hyperliquid/acct ETH buy 3 at 105 ioc reduce-only",
        ]
    );
    assert_eq!(
        reported(cx, &book),
        Some((
            "1 of 2 closes went through. Closed 10 NVDA at an average of 99.5. ETH: nothing filled within the worst price of 105; the position is unchanged."
                .to_string(),
            true
        ))
    );

    // The other account's positions are closed by choosing it.
    staged.sent.borrow_mut().clear();
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.open_close_all(cx);
            view.choose_close_account(AccountRef::new("hyperliquid", "acct_s2"), cx);
            view.set_close_facts(facts("60000"), cx);
        })
    });
    click(cx, window, "dialog-confirm");
    assert_eq!(
        staged.orders(),
        ["hyperliquid/acct_s2 BTC sell 1 at 57000 ioc reduce-only"]
    );
}

#[gpui_kit::test]
fn each_close_outcome_is_said(cx: &mut TestAppContext) {
    let (window, book, staged, _dir) = open(cx, vec![long_nvda()]);
    let cases = [
        (
            Placed::Partly {
                size: d("4"),
                average: Some(d("150")),
                rests: false,
            },
            "Closed 4 of 10 NVDA at an average of 150. The rest did not fill; nothing is left resting.",
            false,
        ),
        (
            Placed::Refused {
                by: Refuser::Markets,
                reason: "halted: hyperliquid/acct is halted".into(),
            },
            "NVDA: galata-markets refused the close: halted: hyperliquid/acct is halted",
            true,
        ),
        (
            Placed::Refused {
                by: Refuser::Venue,
                reason: "reduce only order would increase position".into(),
            },
            "NVDA: The venue refused the close: reduce only order would increase position",
            true,
        ),
        (
            Placed::Unknown("galata-markets did not answer".into()),
            "NVDA: the close's outcome is unknown (galata-markets did not answer). It may or may not have been placed; positions and orders are being reloaded. Check them before closing again.",
            true,
        ),
    ];
    for (n, (placed, text, problem)) in cases.into_iter().enumerate() {
        staged.answers.borrow_mut().push_back(placed);
        press(cx, window, &book, "close-market", "NVDA");
        with_facts(cx, &book, facts("154"));
        click(cx, window, "dialog-confirm");
        assert_eq!(reported(cx, &book), Some((text.to_string(), problem)));
        // Whatever happened, both lists are asked for again.
        assert_eq!(cx.update(|cx| book.read(cx).order_reloads()), n + 1);
        assert_eq!(
            cx.update(|cx| book.read(cx).position_controls())[0].2,
            [("close-limit", true), ("close-market", true)]
        );
    }
}

#[gpui_kit::test]
fn with_no_position_close_all_cannot_be_used(cx: &mut TestAppContext) {
    let (_window, book, staged, _dir) = open(cx, Vec::new());
    assert!(!cx.update(|cx| book.read(cx).can_close_all()));
    cx.update(|cx| book.update(cx, |view, cx| view.open_close_all(cx)));
    assert_eq!(cx.update(|cx| book.read(cx).closing(cx)), None);
    assert!(staged.sent.borrow().is_empty());
}
