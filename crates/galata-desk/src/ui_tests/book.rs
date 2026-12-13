//! Portfolio: the whole book of the open environment (`desk-data-source`,
//! "The whole book is shown, real accounts only").
//!
//! The section is given what the book's reader read off the stand-in
//! galata-markets, which serves two real accounts and one paper account.
//! Nothing in a test reaches a venue or a real galata-markets. Names and
//! figures are invented.

use std::time::Duration;

use galata_desk_core::book::BookFeed;
use galata_desk_core::book_history::History;
use galata_desk_core::feed::Snapshot;
use galata_desk_core::model::{AccountRef, Period, Series};
use galata_desk_core::standin::StandIn;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};
use serde_json::json;

use crate::book::Tab;
use crate::desk::{Desk, Room};

/// What the book's reader reads off a stand-in galata-markets, after
/// `arrange` has changed what the stand-in answers; and what it was asked.
fn read(arrange: impl FnOnce(&StandIn)) -> (Snapshot, Vec<String>) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let lab = StandIn::start("development").await;
        arrange(&lab);
        let feed = BookFeed::start_every(lab.client(), Duration::from_secs(600));
        let mut snapshots = feed.snapshots();
        let snapshot = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if snapshots.borrow_and_update().book.is_some() {
                    return snapshots.borrow().clone();
                }
                snapshots.changed().await.unwrap();
            }
        })
        .await
        .expect("the book was read");
        let asked = lab.asked().into_iter().map(|a| a.path).collect();
        (snapshot, asked)
    })
}

/// What the history's reader reads off a stand-in galata-markets for its
/// two real accounts, after `arrange`.
pub(super) fn read_history(arrange: impl FnOnce(&StandIn)) -> History {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let lab = StandIn::start("development").await;
        arrange(&lab);
        let accounts = [
            AccountRef::new("hyperliquid", "acct"),
            AccountRef::new("hyperliquid", "acct_s2"),
        ];
        galata_desk_core::book_history::read(&lab.client(), &accounts, 100).await
    })
}

fn drawn(cx: &mut TestAppContext, desk: &Entity<Desk>) -> crate::book::Drawn {
    cx.update(|cx| desk.read(cx).book_view().read(cx).drawn())
}

/// The development environment open, its Portfolio given `snapshot`.
fn open_with(
    cx: &mut TestAppContext,
    snapshot: Snapshot,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let (window, desk, dir) = super::environment::open_in_development(cx, 900.);
    cx.update(|cx| {
        let book = desk.read(cx).book_view();
        book.update(cx, |view, cx| view.set_snapshot(snapshot, cx));
    });
    render(cx, window);
    (window, desk, dir)
}

fn render(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
}

fn found(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> bool {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

/// Every cell of every table of the section, as text.
fn every_cell(cx: &mut TestAppContext, desk: &Entity<Desk>) -> Vec<String> {
    cx.update(|cx| {
        let book = desk.read(cx).book_view();
        let book = book.read(cx);
        let mut cells = Vec::new();
        for (tab, cols) in [(Tab::Positions, 9), (Tab::Orders, 8), (Tab::Balances, 6)] {
            for col in 0..cols {
                cells.extend(book.column(tab, col, cx));
            }
        }
        cells
    })
}

#[gpui_kit::test]
fn an_environment_opens_on_its_book_before_anything_is_read(cx: &mut TestAppContext) {
    let (window, desk, _dir) = super::environment::open_in_development(cx, 900.);
    assert_eq!(cx.update(|cx| desk.read(cx).room()), Some(Room::Portfolio));
    // Not read yet is said, and is neither an empty table nor a zero.
    assert!(found(cx, window, "book-loading"));
    assert!(!found(cx, window, "book-total"));
    let drawn = cx.update(|cx| desk.read(cx).book_view().read(cx).drawn());
    assert_eq!(drawn.state, "loading");
    assert!(drawn.accounts.is_empty());
}

#[gpui_kit::test]
fn the_book_shows_both_real_accounts_with_their_total(cx: &mut TestAppContext) {
    let (snapshot, asked) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, snapshot);

    assert!(found(cx, window, "book-total"));
    assert!(found(cx, window, "book-margin"));
    let drawn = cx.update(|cx| desk.read(cx).book_view().read(cx).drawn());
    assert_eq!(drawn.state, "shown");
    // Each account by its venue and alias, and the two together.
    assert_eq!(
        drawn.accounts,
        vec![
            "hyperliquid/acct: $10,000.00",
            "hyperliquid/acct_s2: $10,000.00"
        ]
    );
    assert_eq!(drawn.total, "$20,000.00");
    assert_eq!(drawn.margin, "$1,000.00");
    assert!(drawn.notices.is_empty(), "{:?}", drawn.notices);
    assert!(found(cx, window, "book-account-0") && found(cx, window, "book-account-1"));
    assert!(!found(cx, window, "book-account-2"));

    // Positions and open orders, each row by its account.
    let (positions, markets, orders, kinds, conditions) = cx.update(|cx| {
        let book = desk.read(cx).book_view();
        let book = book.read(cx);
        (
            book.column(Tab::Positions, 0, cx),
            book.column(Tab::Positions, 1, cx),
            book.column(Tab::Orders, 0, cx),
            book.column(Tab::Orders, 3, cx),
            book.column(Tab::Orders, 7, cx),
        )
    });
    // Grouped by account (`redesign-desk-portfolio`): each group's header
    // names its account first; the position rows name the market.
    let headers: Vec<&String> = positions.iter().filter(|c| c.contains("REAL")).collect();
    assert!(
        headers[0].starts_with("hyperliquid/acct \u{00B7} REAL"),
        "{headers:?}"
    );
    assert!(
        headers[1].starts_with("hyperliquid/acct_s2 \u{00B7} REAL"),
        "{headers:?}"
    );
    let markets: Vec<&String> = markets.iter().filter(|m| !m.is_empty()).collect();
    assert!(markets.iter().all(|m| m.starts_with("BTC")), "{markets:?}");
    assert_eq!(orders, vec!["hyperliquid/acct", "hyperliquid/acct"]);
    assert_eq!(kinds, vec!["Limit", "Stop Market"]);
    assert!(conditions[1].contains("Reduce only"), "{conditions:?}");
    assert!(
        conditions[1].contains("Price below 90000"),
        "{conditions:?}"
    );

    // It was read from galata-markets, and nothing was written.
    assert!(asked.contains(&"/v1/accounts".to_string()), "{asked:?}");
    assert!(asked.contains(&"/v1/accounts/hyperliquid/acct/now".to_string()));
    assert!(asked.contains(&"/v1/accounts/hyperliquid/acct_s2/now".to_string()));
}

#[gpui_kit::test]
fn a_paper_account_in_the_environment_is_nowhere_in_portfolio(cx: &mut TestAppContext) {
    let (snapshot, asked) = read(|_| {});
    // The environment holds one: the reader counted it, and read none of it.
    assert_eq!(snapshot.book.as_ref().unwrap().paper, 1);
    assert!(asked.iter().all(|path| !path.contains("p1")), "{asked:?}");

    let (_window, desk, _dir) = open_with(cx, snapshot);
    let drawn = cx.update(|cx| desk.read(cx).book_view().read(cx).drawn());
    // Not among the accounts, and in no total: two real accounts only.
    assert_eq!(drawn.accounts.len(), 2);
    assert!(
        drawn
            .accounts
            .iter()
            .all(|a| !a.contains("paper") && !a.contains("p1")),
        "{:?}",
        drawn.accounts
    );
    assert_eq!(drawn.total, "$20,000.00");
    // In no row of any table.
    let cells = every_cell(cx, &desk);
    assert!(!cells.is_empty());
    assert!(
        cells
            .iter()
            .all(|c| !c.contains("paper/") && !c.contains("p1")),
        "{cells:?}"
    );
}

#[gpui_kit::test]
fn an_environment_with_no_real_account_says_so_and_shows_no_table(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|lab| {
        lab.answers(
            "GET",
            "/v1/accounts",
            200,
            json!({"stream_reached": true, "accounts": [
                {"venue": "paper", "alias": "p1", "name": null, "paper": true, "epoch": 3,
                 "kinds": {"positions": 100}}]}),
        );
    });
    let (window, desk, _dir) = open_with(cx, snapshot);
    assert!(found(cx, window, "book-no-real-account"));
    // No total, and no empty table standing in for a book.
    assert!(!found(cx, window, "book-total"));
    let drawn = cx.update(|cx| desk.read(cx).book_view().read(cx).drawn());
    assert_eq!(drawn.state, "no-real-account");
    assert_eq!(
        drawn.notices,
        vec!["This environment holds no real account. Its paper account is in Algos."]
    );
    assert!(every_cell(cx, &desk).is_empty());
}

#[gpui_kit::test]
fn an_account_that_could_not_be_read_is_left_out_of_the_total_and_said(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|lab| {
        lab.answers(
            "GET",
            "/v1/accounts/hyperliquid/acct_s2/now",
            503,
            json!({"error": "the ledger is not answering"}),
        );
    });
    let (window, desk, _dir) = open_with(cx, snapshot);
    let drawn = cx.update(|cx| desk.read(cx).book_view().read(cx).drawn());
    assert_eq!(drawn.state, "shown");
    assert_eq!(
        drawn.accounts[1],
        "hyperliquid/acct_s2: unknown, as last read"
    );
    // The total is of what was read, and says what it leaves out.
    assert_eq!(drawn.total, "$10,000.00");
    assert!(
        drawn.notices[0].contains("leaves out hyperliquid/acct_s2"),
        "{:?}",
        drawn.notices
    );
    assert!(found(cx, window, "book-notice-0"));
}

#[gpui_kit::test]
fn leaving_the_environment_drops_its_book(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, snapshot);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("switch-environment", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert!(!found(cx, window, "book"));
    assert!(cx.update(|cx| desk.read(cx).environment().is_none()));
}

#[gpui_kit::test]
fn the_chart_is_drawn_from_the_accounts_history_as_pnl_or_value(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, snapshot);
    // Until the history is read the chart is a placeholder, not a line.
    assert!(found(cx, window, "book-chart-loading"));
    assert_eq!(drawn(cx, &desk).chart, "loading");

    let history = read_history(|_| {});
    cx.update(|cx| {
        let book = desk.read(cx).book_view();
        // The section opens on value over 30 days (`redesign-desk-portfolio`);
        // PnL is chosen here.
        book.update(cx, |view, cx| {
            view.set_history(history, cx);
            view.set_series(galata_desk_core::model::Series::Pnl, cx);
            view.set_period(galata_desk_core::model::Period::Week, cx);
        });
    });
    render(cx, window);
    assert!(found(cx, window, "book-chart"));
    let pnl = drawn(cx, &desk);
    assert_eq!(pnl.chart, "shown");
    // PnL first: the change in the two accounts' PnL together.
    assert_eq!(
        pnl.chart_points,
        vec![(20, "0".into()), (50, "500".into()), (90, "1200".into())]
    );

    cx.update(|cx| {
        let book = desk.read(cx).book_view();
        book.update(cx, |view, cx| view.set_series(Series::AccountValue, cx));
    });
    render(cx, window);
    assert_eq!(
        drawn(cx, &desk).chart_points,
        vec![
            (20, "18800".into()),
            (50, "19300".into()),
            (90, "20000".into())
        ]
    );
    // The stand-in's history begins inside every period: the chart says
    // where its line begins.
    let notes = drawn(cx, &desk).chart_notes;
    assert!(notes[0].starts_with("History begins "), "{notes:?}");
    assert!(
        notes[0].ends_with("the ledger reads no further back."),
        "{notes:?}"
    );
    assert!(found(cx, window, "book-chart-note-0"));
}

#[gpui_kit::test]
fn with_no_history_the_chart_says_how_far_back_the_ledger_reads(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, snapshot);
    let none = json!({"kind": "pnl_history", "bound_micros": 90, "position": 9, "rows": []});
    let history = read_history(|lab| {
        for alias in ["acct", "acct_s2"] {
            lab.answers(
                "GET",
                &format!("/v1/accounts/hyperliquid/{alias}/pnl_history"),
                200,
                none.clone(),
            );
        }
    });
    cx.update(|cx| {
        let book = desk.read(cx).book_view();
        book.update(cx, |view, cx| view.set_history(history, cx));
    });
    render(cx, window);
    // No line and no zero: the reason, and the ledger's reach.
    assert!(found(cx, window, "book-chart-none"));
    assert!(!found(cx, window, "book-chart"));
    let said = drawn(cx, &desk);
    assert_eq!(said.chart, "none");
    assert!(said.chart_points.is_empty());
    assert_eq!(
        said.chart_notes,
        vec![
            "The ledger holds no PnL history of these accounts in the last 31 days, which is \
             as far back as it can be asked."
        ]
    );

    // History that begins inside the period, with too little to draw: the
    // note says when it begins.
    let one = json!({"kind": "pnl_history", "rows": [
        {"window": "allTime", "at_micros": 60, "account_value": "9000", "pnl": "5"}]});
    let history = read_history(|lab| {
        lab.answers("GET", "/v1/accounts/hyperliquid/acct/pnl_history", 200, one);
        lab.answers(
            "GET",
            "/v1/accounts/hyperliquid/acct_s2/pnl_history",
            200,
            none,
        );
    });
    cx.update(|cx| {
        let book = desk.read(cx).book_view();
        book.update(cx, |view, cx| {
            view.set_history(history, cx);
            view.set_period(Period::Day, cx);
        });
    });
    render(cx, window);
    let said = drawn(cx, &desk);
    assert_eq!(said.chart, "none");
    assert!(
        said.chart_notes[0]
            .starts_with("Not enough history in this period to draw. The ledger's history begins "),
        "{:?}",
        said.chart_notes
    );
    assert!(said.chart_notes[1].starts_with("Leaves out hyperliquid/acct_s2"));
}

#[gpui_kit::test]
fn a_history_that_could_not_be_read_is_said_and_nothing_is_drawn(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, snapshot);
    let history = read_history(|lab| {
        for alias in ["acct", "acct_s2"] {
            lab.answers(
                "GET",
                &format!("/v1/accounts/hyperliquid/{alias}/pnl_history"),
                503,
                json!({"error": "the ledger is not answering"}),
            );
        }
    });
    cx.update(|cx| {
        let book = desk.read(cx).book_view();
        book.update(cx, |view, cx| view.set_history(history, cx));
    });
    render(cx, window);
    assert!(!found(cx, window, "book-chart"));
    let said = drawn(cx, &desk);
    assert_eq!(said.chart, "unread");
    assert_eq!(
        said.chart_notes,
        vec!["The accounts' history could not be read from galata-markets."]
    );
}

#[gpui_kit::test]
fn an_account_galata_markets_has_not_read_lately_is_stale_with_its_age(cx: &mut TestAppContext) {
    // The stand-in read each account's state at the first millisecond.
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, snapshot);
    assert!(!found(cx, window, "book-account-stale-0"), "fresh at first");
    assert!(drawn(cx, &desk).notices.is_empty());

    // Twelve minutes on with no newer read: past the five-minute allowance.
    cx.update(|cx| {
        let book = desk.read(cx).book_view();
        book.update(cx, |view, cx| view.set_now(12 * 60 * 1_000_000 + 100, cx));
    });
    render(cx, window);
    assert!(found(cx, window, "book-account-stale-0"));
    assert!(found(cx, window, "book-account-stale-1"));
    let said = drawn(cx, &desk);
    assert!(
        said.accounts[0].ends_with(", stale 12m"),
        "{:?}",
        said.accounts
    );
    // The figure stays: it is old, not unknown.
    assert!(
        said.accounts[0].contains("$10,000.00"),
        "{:?}",
        said.accounts
    );
    assert_eq!(
        said.notices,
        [
            "galata-markets has not read hyperliquid/acct (12m), hyperliquid/acct_s2 (12m) from \
          the venue lately: their figures are stale, and the totals include them."
        ]
    );
}
