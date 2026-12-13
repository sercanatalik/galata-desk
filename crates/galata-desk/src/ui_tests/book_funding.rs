//! Funding of the open environment (`desk-data-source`): what the book's
//! positions pay and earn at the rates galata-markets states, by account,
//! and what each account paid per market.
//!
//! The section is given the book and the payments read off the stand-in
//! galata-markets, and rates as its Markets would hand them. Nothing in a
//! test reaches a venue or a real galata-markets. Names and figures are
//! invented.

use std::time::Duration;

use galata_desk_core::book::BookFeed;
use galata_desk_core::book_funding::{self, RateHistory, Rates};
use galata_desk_core::feed::Snapshot;
use galata_desk_core::funding::history::Resolution;
use galata_desk_core::markets::MarketsError;
use galata_desk_core::records::{self, Period, Records, Tab};
use galata_desk_core::standin::FUNDING_TAPE_STARTS_MICROS;
use galata_desk_core::standin::StandIn;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};
use serde_json::json;

use crate::desk::{Desk, Room};

/// The book and its funding payments, read off a stand-in galata-markets
/// after `arrange` has changed what it answers.
fn read(arrange: impl FnOnce(&StandIn)) -> (Snapshot, Records) {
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
        let paid = records::read_book(&lab.client(), &[Tab::Funding], 0, 100)
            .await
            .expect("the accounts were listed");
        (snapshot, paid)
    })
}

/// A market's funding rate over time, read off the stand-in's funding
/// tape ten days and a half hour after that tape begins.
fn tape(ticker: &str, resolution: Resolution) -> Result<RateHistory, MarketsError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let lab = StandIn::start("development").await;
        let now = FUNDING_TAPE_STARTS_MICROS + (10 * 24 * 3_600 + 1_800) * 1_000_000;
        book_funding::rate_history(&lab.client(), "hyperliquid", ticker, resolution, now).await
    })
}

fn btc() -> (String, String) {
    ("hyperliquid".into(), "BTC".into())
}

fn rates(rate: &str) -> Rates {
    [(("hyperliquid".into(), "BTC".into()), rate.parse().unwrap())].into()
}

/// The development environment open on Funding, given the book.
fn open_with(
    cx: &mut TestAppContext,
    snapshot: &Snapshot,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let (window, desk, dir) = super::environment::open_in_development(cx, 900.);
    let positions = snapshot
        .holdings
        .data
        .as_ref()
        .map(|h| h.positions.clone())
        .unwrap_or_default();
    let accounts = snapshot.book.as_ref().map_or(0, |b| b.accounts.len());
    cx.update_window(window.into(), |_, _window, cx| {
        // Funding is a tab of History.
        desk.update(cx, |desk, cx| desk.show_funding(cx));
        assert_eq!(desk.read(cx).room(), Some(Room::History));
        assert!(desk.read(cx).records_view().read(cx).showing_funding());
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| view.set_positions(positions, accounts, cx));
    })
    .unwrap();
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

fn drawn(cx: &mut TestAppContext, desk: &Entity<Desk>) -> crate::book_funding::Drawn {
    cx.update(|cx| desk.read(cx).book_funding_view().read(cx).drawn())
}

fn column(cx: &mut TestAppContext, desk: &Entity<Desk>, payments: bool, col: usize) -> Vec<String> {
    cx.update(|cx| {
        desk.read(cx)
            .book_funding_view()
            .read(cx)
            .column(payments, col, cx)
    })
}

#[gpui_kit::test]
fn a_position_without_a_known_rate_says_unknown_and_the_totals_name_it(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, &snapshot);
    assert!(found(cx, window, "book-funding"));
    assert!(found(cx, window, "funding-summary"));
    let said = drawn(cx, &desk);
    assert_eq!(said.state, "shown");
    // No rate was handed over: not a flow of zero.
    assert_eq!(said.summary[0], "Per hour: unknown");
    assert_eq!(said.summary[1], "Per day: unknown");
    assert_eq!(said.notices.len(), 1, "{:?}", said.notices);
    assert!(
        said.notices[0].starts_with("No funding rate is known for hyperliquid/acct BTC"),
        "{}",
        said.notices[0]
    );
    assert!(found(cx, window, "funding-notice-0"));
    let rate = column(cx, &desk, false, 4);
    assert!(
        !rate.is_empty() && rate.iter().all(|r| r == "Unknown"),
        "{rate:?}"
    );
    let hourly = column(cx, &desk, false, 6);
    assert!(hourly.iter().all(|r| r == "Unknown"), "{hourly:?}");
    // The payments are still being read: no empty table stands in.
    assert_eq!(said.payments, "loading");
    assert!(found(cx, window, "funding-payments-loading"));
}

#[gpui_kit::test]
fn with_a_rate_each_position_shows_what_it_pays_by_account(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, &snapshot);
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| view.set_rates(rates("0.0001"), cx));
    });
    render(cx, window);
    let said = drawn(cx, &desk);
    assert!(said.notices.is_empty(), "{:?}", said.notices);
    // Each account's row is its own.
    let mut accounts = column(cx, &desk, false, 0);
    accounts.sort();
    accounts.dedup();
    assert!(
        accounts.contains(&"hyperliquid/acct".to_string()),
        "{accounts:?}"
    );
    assert_eq!(column(cx, &desk, false, 4)[0], "+0.0100%");
    // A long pays a positive rate: every stand-in position is long.
    let hourly = column(cx, &desk, false, 6);
    assert!(
        hourly.iter().all(|flow| flow.starts_with("-$")),
        "{hourly:?}"
    );
    assert!(
        said.summary[0].starts_with("Per hour: -$"),
        "{:?}",
        said.summary
    );
    assert_eq!(said.summary[3], "Earning: 0");
}

#[gpui_kit::test]
fn the_periods_payments_are_summed_by_account_and_market_and_export(cx: &mut TestAppContext) {
    let (snapshot, paid) = read(|_| {});
    let (window, desk, dir) = open_with(cx, &snapshot);
    let path = dir.path().join("by-market.csv");
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| {
            view.set_payments(paid, cx);
            view.export_to(path.clone(), cx);
        });
    });
    render(cx, window);
    assert_eq!(drawn(cx, &desk).payments, "shown");
    let mut accounts = column(cx, &desk, true, 0);
    accounts.sort();
    assert_eq!(accounts, ["hyperliquid/acct", "hyperliquid/acct_s2"]);
    assert_eq!(column(cx, &desk, true, 3), ["$0.12", "$0.12"]);
    assert_eq!(column(cx, &desk, true, 5), ["-$0.12", "-$0.12"]);
    assert!(found(cx, window, "funding-exported"));
    assert_eq!(
        drawn(cx, &desk).exported.as_deref(),
        Some("Exported 2 rows to by-market.csv.")
    );
    let written = std::fs::read_to_string(&path).unwrap();
    assert!(written.starts_with("venue,account,market,payments,paid,received,net\n"));
    assert!(
        written.contains("hyperliquid,acct_s2,BTC,1,0.12,0,-0.12"),
        "{written}"
    );
}

#[gpui_kit::test]
fn payments_that_could_not_be_read_say_so_and_show_no_empty_table(cx: &mut TestAppContext) {
    let (snapshot, partly) = read(|lab| {
        lab.answers(
            "GET",
            "/v1/accounts/hyperliquid/acct_s2/funding_payments",
            503,
            json!({"error": "the ledger is not answering"}),
        );
    });
    let (window, desk, _dir) = open_with(cx, &snapshot);
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| {
            view.set_rates(rates("0.0001"), cx);
            view.set_failed("galata-markets did not answer.".into(), cx);
        });
    });
    render(cx, window);
    assert!(found(cx, window, "funding-payments-unread"));
    assert_eq!(
        drawn(cx, &desk).notices,
        ["The funding payments could not be read: galata-markets did not answer."]
    );

    // One account's payments missing: named, and the other's still shown.
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| view.set_payments(partly, cx));
    });
    render(cx, window);
    let said = drawn(cx, &desk);
    assert_eq!(said.payments, "shown");
    assert_eq!(said.notices.len(), 1, "{:?}", said.notices);
    assert!(
        said.notices[0].starts_with("hyperliquid/acct_s2's funding payments could not be read"),
        "{}",
        said.notices[0]
    );
    assert_eq!(column(cx, &desk, true, 0), ["hyperliquid/acct"]);

    // A new period lets the old period's sums go until it is read.
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| view.set_period(Period::Month, cx));
    });
    render(cx, window);
    assert_eq!(drawn(cx, &desk).payments, "loading");
}

#[gpui_kit::test]
fn before_the_book_is_read_it_says_so_and_with_no_real_account_it_says_that(
    cx: &mut TestAppContext,
) {
    let (window, desk, _dir) = super::environment::open_in_development(cx, 900.);
    cx.update_window(window.into(), |_, _window, cx| {
        desk.update(cx, |desk, cx| desk.show_funding(cx));
    })
    .unwrap();
    render(cx, window);
    assert!(found(cx, window, "funding-loading"));
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| view.set_positions(Vec::new(), 0, cx));
    });
    render(cx, window);
    assert!(found(cx, window, "funding-no-real-account"));
    assert!(
        !found(cx, window, "funding-summary"),
        "no empty table is shown"
    );
}

#[gpui_kit::test]
fn the_chosen_markets_funding_rate_is_charted_from_the_tape(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, &snapshot);
    // The book's market is chosen by itself, and nothing is drawn for it
    // before the tape is read: no flat line stands in.
    let said = drawn(cx, &desk);
    assert_eq!(said.chart_markets, ["hyperliquid BTC"]);
    assert_eq!(said.chart_market, "hyperliquid BTC");
    assert_eq!(said.chart, "loading");
    assert!(found(cx, window, "funding-chart-loading"));
    assert!(!found(cx, window, "funding-chart-plot"));

    let week = tape("BTC", Resolution::Hour).expect("the tape was read");
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| {
            view.set_rate_history(btc(), Resolution::Hour, Ok(week), cx);
        });
    });
    render(cx, window);
    assert!(found(cx, window, "funding-chart-plot"));
    let said = drawn(cx, &desk);
    assert_eq!(said.chart, "chart");
    assert_eq!(said.chart_points, 168, "seven days of hours");
    assert!(said.chart_notes.is_empty(), "{:?}", said.chart_notes);
    assert_eq!(said.chart_note, "Last 7 days \u{b7} the book is long");
    // Of every six hours on the stand-in's tape, five at 0.001% and one at
    // -0.002%.
    assert_eq!(said.chart_figures[0], "Average: +0.0005% per hour");
    assert_eq!(said.chart_figures[1], "Yearly at that average: +4.4%");
    assert_eq!(said.chart_figures[2], "Positive: 140 of 168 hours");
    assert_eq!(said.chart_figures[3], "Cumulative: +0.08%");
    // Every stand-in position is long, and longs paid on balance.
    assert!(
        said.chart_figures[4].starts_with("A long of today's size would have paid: -$"),
        "{:?}",
        said.chart_figures
    );

    // Another resolution is another window: the week is not drawn as days.
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| view.set_resolution(Resolution::Day, cx));
    });
    render(cx, window);
    assert_eq!(drawn(cx, &desk).chart, "loading");
    // Ninety days asked of a tape ten days old: it says where it begins.
    let days = tape("BTC", Resolution::Day).expect("the tape was read");
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| {
            view.set_rate_history(btc(), Resolution::Day, Ok(days), cx);
        });
    });
    render(cx, window);
    let said = drawn(cx, &desk);
    assert_eq!(said.chart, "young");
    assert_eq!(said.chart_points, 10);
    assert_eq!(said.chart_notes.len(), 1, "{:?}", said.chart_notes);
    assert!(
        said.chart_notes[0].starts_with("The tape holds funding for BTC from "),
        "{}",
        said.chart_notes[0]
    );
    assert!(found(cx, window, "funding-chart-note-0"));
    assert_eq!(said.chart_figures[2], "Positive: 10 of 10 days");
}

#[gpui_kit::test]
fn a_market_with_no_tape_or_an_unread_one_says_so_and_draws_no_chart(cx: &mut TestAppContext) {
    let (snapshot, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, &snapshot);
    let eth = ("hyperliquid".to_string(), "ETH".to_string());
    // A watched market the book does not hold can be charted too.
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| {
            let mut rates = rates("0.0001");
            rates.insert(eth.clone(), "0.00002".parse().unwrap());
            view.set_rates(rates, cx);
            view.choose(eth.clone(), cx);
        });
    });
    render(cx, window);
    let said = drawn(cx, &desk);
    assert_eq!(said.chart_markets, ["hyperliquid BTC", "hyperliquid ETH"]);
    assert_eq!(said.chart_market, "hyperliquid ETH");
    assert_eq!(said.chart, "loading");
    assert_eq!(said.chart_note, "Last 7 days \u{b7} no position");

    // The stand-in's tape holds nothing for ETH: that is said, not drawn.
    let nothing = tape("ETH", Resolution::Hour).expect("the tape was read");
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| {
            view.set_rate_history(eth.clone(), Resolution::Hour, Ok(nothing), cx);
        });
    });
    render(cx, window);
    assert!(found(cx, window, "funding-chart-empty"));
    let said = drawn(cx, &desk);
    assert_eq!(said.chart, "empty");
    assert_eq!(
        said.chart_says,
        "The tape of this environment holds no funding rate for ETH over the last 7 days."
    );
    assert_eq!(said.chart_points, 0);

    // A read galata-markets refused is said in its words; the tables stay.
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| {
            view.set_rate_history(
                eth.clone(),
                Resolution::Hour,
                Err(MarketsError::Unreachable.to_string()),
                cx,
            );
        });
    });
    render(cx, window);
    assert!(found(cx, window, "funding-chart-failed"));
    let said = drawn(cx, &desk);
    assert_eq!(said.chart, "failed");
    assert!(
        said.chart_says.starts_with(
            "The funding rate history for ETH could not be read: galata-markets did not answer."
        ),
        "{}",
        said.chart_says
    );
    assert_eq!(said.state, "shown");
    assert!(found(cx, window, "funding-summary"));

    // What was read for one market is never drawn for another.
    cx.update(|cx| {
        let view = desk.read(cx).book_funding_view();
        view.update(cx, |view, cx| view.choose(btc(), cx));
    });
    render(cx, window);
    assert_eq!(drawn(cx, &desk).chart, "loading");
}

#[gpui_kit::test]
fn with_no_market_held_or_watched_there_is_no_chart_panel(cx: &mut TestAppContext) {
    let (window, desk, _dir) = super::environment::open_in_development(cx, 900.);
    cx.update_window(window.into(), |_, _window, cx| {
        desk.update(cx, |desk, cx| desk.show_funding(cx));
        let view = desk.read(cx).book_funding_view();
        // A real account that holds nothing, and no market watched.
        view.update(cx, |view, cx| view.set_positions(Vec::new(), 1, cx));
    })
    .unwrap();
    render(cx, window);
    assert!(found(cx, window, "funding-summary"));
    let said = drawn(cx, &desk);
    assert_eq!(said.chart, "none");
    assert!(said.chart_markets.is_empty());
    assert!(!found(cx, window, "funding-chart"));
}
