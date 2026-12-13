//! Portfolio as the "1 Portfolio" board draws it (`redesign-desk-portfolio`):
//! the four cards, positions grouped by account and counted in USD
//! equivalent, options at delta, the chart's opening, who made the PnL and
//! the real algos' figures.
//!
//! The section is handed what a read would give; nothing in a test reaches a
//! galata-markets. Names and figures are invented.

use galata_desk_core::algos::lines::Line;
use galata_desk_core::algos::state::State;
use galata_desk_core::book::{AccountState, Book as Accounts};
use galata_desk_core::feed::{Section, Snapshot};
use galata_desk_core::model::{AccountRef, Holdings, OptionDelta, OrderRow, PositionRow};
use galata_desk_core::placed::{Made, PlacedBy};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext};

use super::book_orders::d;
use super::book_positions::position;
use crate::book::{Book, Tab};
use crate::desk::{Desk, Room};

fn account(venue: &str, alias: &str, role: Option<&str>, equity: &str) -> AccountState {
    AccountState {
        account: AccountRef::new(venue, alias),
        name: None,
        role: role.map(str::to_string),
        equity: Some(d(equity)),
        margin_used: Some(d(equity) / d("5")),
        withdrawable: None,
        notional: None,
        absent: Vec::new(),
        problem: None,
        read_micros: Some(100),
    }
}

fn on(venue: &str, mut p: PositionRow) -> PositionRow {
    let alias = p.account.as_ref().unwrap().alias.clone();
    p.account = Some(AccountRef::new(venue, alias));
    p
}

/// The development environment open on Portfolio, given `positions`,
/// `orders` and `accounts`.
fn open(
    cx: &mut TestAppContext,
    accounts: Vec<AccountState>,
    positions: Vec<PositionRow>,
    orders: Vec<OrderRow>,
) -> (
    gpui_kit::WindowHandle<gpui_kit::base::Root>,
    Entity<Desk>,
    Entity<Book>,
    tempfile::TempDir,
) {
    let (window, desk, dir) = super::environment::open_in_development(cx, 900.);
    let book = cx.update(|cx| desk.read(cx).book_view());
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_snapshot(
                Snapshot {
                    holdings: Section {
                        data: Some(Holdings {
                            positions,
                            ..Holdings::default()
                        }),
                        fetched_at: None,
                        error: None,
                    },
                    orders: Section {
                        data: Some(orders),
                        fetched_at: None,
                        error: None,
                    },
                    book: Some(Accounts { accounts, paper: 0 }),
                    ..Snapshot::default()
                },
                cx,
            )
        })
    });
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    (window, desk, book, dir)
}

fn groups(cx: &mut TestAppContext, book: &Entity<Book>) -> Vec<String> {
    cx.update(|cx| book.read(cx).positions_by_account())
}

fn cards(cx: &mut TestAppContext, book: &Entity<Book>) -> Vec<String> {
    cx.update(|cx| book.read(cx).drawn().cards)
}

fn stop(market: &str, alias: &str, tp: bool) -> OrderRow {
    let (mut row, _) = super::book_orders::limit(1, market);
    row.account = Some(AccountRef::new("hyperliquid", alias));
    row.kind = if tp {
        "Take Profit Market"
    } else {
        "Stop Market"
    }
    .into();
    row.trigger = Some("Price".into());
    row.trigger_px = Some(d("1"));
    row.reduce_only = true;
    row
}

#[gpui_kit::test]
fn the_cards_state_value_accounts_and_venues_margin_and_protective_orders(cx: &mut TestAppContext) {
    let mut btc = position("acct", "BTC", "0.1", "101000");
    btc.liquidation = Some(d("70700"));
    let accounts = vec![
        account("hyperliquid", "acct", Some("master"), "40000"),
        account("hyperliquid", "acct_s2", Some("sub_account"), "20000"),
        account("hyperliquid", "acct_s3", Some("sub_account"), "10000"),
        account("venue-b", "main", Some("master"), "20000"),
        account("venue-b", "main_s2", Some("sub_account"), "10000"),
    ];
    let orders = vec![
        stop("BTC", "acct", false),
        stop("ETH", "acct", false),
        stop("BTC", "acct", true),
    ];
    let (_w, _desk, book, _dir) = open(cx, accounts, vec![btc], orders);
    let cards = cards(cx, &book);
    assert_eq!(cards[0], "$100,000.00 \u{00B7} 5 sub-accounts, 2 venues");
    assert_eq!(
        cards[2],
        "20.0% \u{00B7} nearest liquidation 30% away (BTC)"
    );
    assert_eq!(cards[3], "3 resting \u{00B7} 2 stops, 1 take-profit");
    // No PnL history read yet: unknown, never zero.
    assert!(cards[1].starts_with("unknown"), "{}", cards[1]);
}

#[gpui_kit::test]
fn the_pnl_card_is_the_change_over_24_hours_and_its_share(cx: &mut TestAppContext) {
    let accounts = vec![
        account("hyperliquid", "acct", Some("master"), "10000"),
        account("hyperliquid", "acct_s2", Some("sub_account"), "10000"),
    ];
    let (_w, _desk, book, _dir) = open(cx, accounts, Vec::new(), Vec::new());
    let history = super::book::read_history(|_| {});
    cx.update(|cx| book.update(cx, |view, cx| view.set_history(history, cx)));
    // The stand-in's PnL goes 0, 500, 1,200 over the day, on a value of
    // 18,800 at its start.
    assert_eq!(cards(cx, &book)[1], "+ $1,200.00 \u{00B7} + 6.38%");
}

#[gpui_kit::test]
fn positions_are_grouped_by_account_netted_and_the_book_totalled(cx: &mut TestAppContext) {
    let accounts = vec![
        account("hyperliquid", "acct", Some("master"), "10000"),
        account("hyperliquid", "acct_s2", Some("sub_account"), "10000"),
        account("hyperliquid", "acct_s3", None, "10000"),
    ];
    let positions = vec![
        position("acct", "BTC", "0.1", "101000"),
        position("acct", "ETH", "-1", "4050"),
        position("acct_s2", "SOL", "10", "202"),
        position("acct_s3", "XRP", "100", "2"),
    ];
    let (_w, _desk, book, _dir) = open(cx, accounts, positions, Vec::new());
    let lines = groups(cx, &book);
    assert_eq!(
        lines[0],
        "hyperliquid/acct \u{00B7} REAL \u{00B7} hyperliquid \u{00B7} master \u{00B7} net + $6,050 \u{00B7} gross $14,150"
    );
    // Largest first within the group; a short perpetual at delta 1.00.
    assert_eq!(lines[1], "BTC 0.1 1.00 + $10,100");
    assert_eq!(lines[2], "ETH -1 1.00 \u{2212} $4,050");
    assert!(lines[3].starts_with("Net + $6,050"));
    assert_eq!(
        lines[4],
        "hyperliquid/acct_s2 \u{00B7} REAL \u{00B7} hyperliquid \u{00B7} sub-account \u{00B7} net + $2,020 \u{00B7} gross $2,020"
    );
    // Role not stated: the venue alone.
    assert_eq!(
        lines[7],
        "hyperliquid/acct_s3 \u{00B7} REAL \u{00B7} hyperliquid \u{00B7} net + $200 \u{00B7} gross $200"
    );
    assert!(
        lines
            .last()
            .unwrap()
            .starts_with("Whole book \u{00B7} net + $8,270 \u{00B7} gross $16,370"),
        "{:?}",
        lines.last()
    );
}

#[gpui_kit::test]
fn with_no_open_position_no_group_is_shown(cx: &mut TestAppContext) {
    let accounts = vec![account("hyperliquid", "acct", Some("master"), "10000")];
    let (_w, _desk, book, _dir) = open(cx, accounts, Vec::new(), Vec::new());
    assert!(groups(cx, &book).is_empty());
    assert_eq!(
        cx.update(|cx| book.read(cx).column(Tab::Positions, 0, cx)),
        Vec::<String>::new()
    );
}

#[gpui_kit::test]
fn options_count_at_delta_and_one_not_stated_is_left_out(cx: &mut TestAppContext) {
    let option = |market: &str, size: &str, delta: Option<&str>, underlying: &str| {
        let mut p = on("derive-xyz", position("opts", market, size, "100"));
        p.option = Some(OptionDelta {
            delta: delta.map(d),
            underlying_mark: Some(d(underlying)),
        });
        p
    };
    let accounts = vec![account("derive-xyz", "opts", Some("sub_account"), "5000")];
    let positions = vec![
        option("ETH-C", "2", Some("0.45"), "4050"),
        option("BTC-P", "0.1", Some("-0.30"), "101000"),
        option("SOL-C", "1", None, "200"),
    ];
    let (_w, _desk, book, _dir) = open(cx, accounts, positions, Vec::new());
    let lines = groups(cx, &book);
    assert!(
        lines[0].contains("options counted at delta"),
        "{}",
        lines[0]
    );
    assert!(lines[0].contains("leaves out 1 option"), "{}", lines[0]);
    assert!(
        lines.contains(&"ETH-C 2 0.45 + $3,645".to_string()),
        "{lines:?}"
    );
    // A long put counts as short.
    assert!(
        lines.contains(&"BTC-P 0.1 -0.30 \u{2212} $3,030".to_string()),
        "{lines:?}"
    );
    assert!(
        lines.contains(&"SOL-C 1 unknown unknown".to_string()),
        "{lines:?}"
    );
    assert!(lines[0].contains("net + $615"), "{}", lines[0]);
}

#[gpui_kit::test]
fn the_chart_opens_on_value_over_30_days(cx: &mut TestAppContext) {
    let accounts = vec![account("hyperliquid", "acct", Some("master"), "10000")];
    let (_w, _desk, book, _dir) = open(cx, accounts, Vec::new(), Vec::new());
    cx.update(|cx| {
        let (series, period) = book.read(cx).chart_choice();
        assert_eq!(series, galata_desk_core::model::Series::AccountValue);
        assert_eq!(period, galata_desk_core::model::Period::Month);
    });
}

fn made(by_hand: i64, algos: i64, unknown: Option<(usize, i64)>) -> Made {
    Made {
        by_hand: Decimal::from(by_hand),
        algos: Decimal::from(algos),
        outside: Decimal::ZERO,
        unknown: unknown.map(|(n, s)| (n, Decimal::from(s))),
    }
}

#[gpui_kit::test]
fn who_made_it_splits_the_days_pnl_and_shows_unknown_only_when_any(cx: &mut TestAppContext) {
    let accounts = vec![account("hyperliquid", "acct", Some("master"), "10000")];
    let (_w, _desk, book, _dir) = open(cx, accounts, Vec::new(), Vec::new());
    cx.update(|cx| book.update(cx, |view, cx| view.set_made(Ok(made(70, 15, None)), cx)));
    let lines = cx.update(|cx| book.read(cx).who_made_it());
    assert_eq!(
        &lines[..3],
        [
            "By hand (desk) + 70.00",
            "Algos, real + 15.00",
            "Placed outside Galata 0.00"
        ]
    );
    assert!(!lines.iter().any(|l| l.starts_with("Unknown")));
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_made(Ok(made(70, 15, Some((2, 8)))), cx)
        })
    });
    let lines = cx.update(|cx| book.read(cx).who_made_it());
    assert!(lines.contains(&"Unknown + 8.00 (2 fills whose maker is not stated)".to_string()));
    // The split itself: a desk fill, an algo's, and two whose maker is not stated.
    let desk = PlacedBy::Client("desk".into());
    let unknown = PlacedBy::Unknown;
    let split = Made::of(
        [
            (&desk, Some(d("71")), Some(d("1"))),
            (&unknown, Some(d("5")), None),
            (&unknown, Some(d("3")), None),
        ]
        .into_iter(),
    );
    assert_eq!(split.by_hand, d("70"));
    assert_eq!(split.unknown, Some((2, d("8"))));
}

fn line(name: &str, paper: bool, pnl24: Option<i64>) -> Line {
    Line {
        name: name.into(),
        state: State::Running,
        account: "hyperliquid/algo-acct".into(),
        paper,
        epoch: None,
        pnl: [
            pnl24.map(Decimal::from),
            Some(Decimal::from(10)),
            Some(Decimal::ZERO),
            Some(Decimal::from(40)),
        ],
        trades: Some(12),
        holding_usd: Some(Decimal::from(1500)),
    }
}

#[gpui_kit::test]
fn algo_performance_lists_real_algos_totals_them_and_opens_algos(cx: &mut TestAppContext) {
    let accounts = vec![account("hyperliquid", "acct", Some("master"), "10000")];
    let (window, desk, book, _dir) = open(cx, accounts, Vec::new(), Vec::new());
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_algo_lines(
                vec![
                    line("algo-1", false, Some(20)),
                    line("algo-2", false, Some(-5)),
                    line("paper-algo", true, Some(99)),
                ],
                cx,
            )
        })
    });
    let lines = cx.update(|cx| book.read(cx).algo_performance());
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert!(lines[0].starts_with("algo-1 Running hyperliquid/algo-acct + 20.00"));
    assert!(
        lines[2].starts_with("Total 2 accounts + 15.00"),
        "{}",
        lines[2]
    );
    assert!(!lines.iter().any(|l| l.contains("paper-algo")));
    assert!(lines[3].starts_with("Paper algos are not shown here"));
    // One algo whose figures could not be read: the total says it leaves it out.
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_algo_lines(
                vec![line("algo-1", false, Some(20)), line("algo-2", false, None)],
                cx,
            )
        })
    });
    let lines = cx.update(|cx| book.read(cx).algo_performance());
    assert!(lines[1].contains("unknown"), "{}", lines[1]);
    assert!(
        lines[2].contains("(24 hours leaves out algo-2)"),
        "{}",
        lines[2]
    );
    // "Open Algos" shows the Algos section.
    cx.update(|cx| book.update(cx, |view, cx| view.set_tab(Tab::Algos, cx)));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("book-open-algos", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| desk.read(cx).room()), Some(Room::Algos));
}
