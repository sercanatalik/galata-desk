//! The whole book against the stand-in galata-markets (`desk-data-source`,
//! "The whole book is shown, real accounts only"): every real account read
//! together, a paper account in none of it, the read repeated when the live
//! stream speaks, and the stream closed when the reader goes. Names and
//! figures are invented.

use std::time::Duration;

use galata_desk_core::book::BookFeed;
use galata_desk_core::feed::Snapshot;
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::standin::StandIn;
use serde_json::json;
use tokio::sync::watch;

const SLOW: Duration = Duration::from_secs(600);

/// The next snapshot that satisfies `wanted`, within two seconds.
async fn until(
    snapshots: &mut watch::Receiver<Snapshot>,
    wanted: impl Fn(&Snapshot) -> bool,
) -> Snapshot {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if wanted(&snapshots.borrow_and_update()) {
                return snapshots.borrow().clone();
            }
            snapshots.changed().await.expect("the reader is running");
        }
    })
    .await
    .expect("the book was read in time")
}

fn nows(stand_in: &StandIn) -> usize {
    stand_in
        .asked()
        .iter()
        .filter(|a| a.path.ends_with("/now"))
        .count()
}

#[tokio::test]
async fn two_real_accounts_are_shown_with_their_total_and_the_paper_account_is_not() {
    let lab = StandIn::start("lab").await;
    let feed = BookFeed::start_every(lab.client(), SLOW);
    let mut snapshots = feed.snapshots();
    let read = until(&mut snapshots, |s| s.book.is_some()).await;
    let book = read.book.unwrap();
    assert_eq!(
        book.accounts
            .iter()
            .map(|a| a.account.label())
            .collect::<Vec<_>>(),
        vec!["hyperliquid/acct", "hyperliquid/acct_s2"]
    );
    assert_eq!(book.paper, 1);
    assert!(!book.holds_no_real_account());
    // Each account's value, and the two together.
    assert_eq!(book.equity(), Some(Decimal::from(20_000)));
    assert!(book.unread().is_empty());
    assert_eq!(book.accounts[0].absent, vec!["portfolio_margin"]);

    let holdings = read.holdings.data.unwrap();
    assert_eq!(holdings.perps_equity, Decimal::from(20_000));
    let positions: Vec<(String, &str, Option<Decimal>, u32)> = holdings
        .positions
        .iter()
        .map(|p| {
            (
                p.account.as_ref().unwrap().label(),
                p.market.as_str(),
                p.liquidation,
                p.leverage,
            )
        })
        .collect();
    assert_eq!(
        positions,
        vec![
            (
                "hyperliquid/acct".into(),
                "BTC",
                Some(Decimal::from(60_000)),
                10
            ),
            (
                "hyperliquid/acct_s2".into(),
                "BTC",
                Some(Decimal::from(60_000)),
                10
            ),
        ]
    );
    assert_eq!(book.margin_used(), Some(Decimal::from(1_000)));
    assert_eq!(book.accounts[0].withdrawable, Some(Decimal::from(9_500)));
    assert_eq!(holdings.balances.len(), 2);
    // The first account's orders: a resting limit and its position's stop.
    let orders = read.orders.data.unwrap();
    let said: Vec<_> = orders
        .iter()
        .map(|o| {
            (
                o.account.as_ref().unwrap().label(),
                o.kind.as_str(),
                o.reduce_only,
                o.trigger.as_deref(),
                o.trigger_px,
            )
        })
        .collect();
    assert_eq!(
        said,
        vec![
            ("hyperliquid/acct".into(), "Limit", false, None, None),
            (
                "hyperliquid/acct".into(),
                "Stop Market",
                true,
                Some("Price below 90000"),
                Some(Decimal::from(90_000))
            ),
        ]
    );
    assert!(read.holdings.error.is_none());

    // Nothing of the paper account was asked for, and nothing was written.
    assert!(
        lab.asked().iter().all(|a| !a.path.contains("p1")),
        "{:?}",
        lab.asked()
    );
    assert!(lab.writes().is_empty());
}

#[tokio::test]
async fn an_environment_with_paper_accounts_only_holds_no_real_account() {
    let lab = StandIn::start("lab").await;
    lab.answers(
        "GET",
        "/v1/accounts",
        200,
        json!({"stream_reached": true, "accounts": [
            {"venue": "paper", "alias": "p1", "name": null, "paper": true, "epoch": 3,
             "kinds": {"positions": 100}}]}),
    );
    let feed = BookFeed::start_every(lab.client(), SLOW);
    let mut snapshots = feed.snapshots();
    let read = until(&mut snapshots, |s| s.book.is_some()).await;
    let book = read.book.unwrap();
    assert!(book.holds_no_real_account());
    assert_eq!((book.paper, book.equity()), (1, None));
    // No account state was read and no stream opened: there is no book.
    assert_eq!(nows(&lab), 0);
    assert!(lab.open_streams().is_empty());
}

#[tokio::test]
async fn the_book_is_read_again_when_the_stream_speaks_and_the_stream_closes_with_the_reader() {
    let lab = StandIn::start("lab").await;
    let feed = BookFeed::start_every(lab.client(), SLOW);
    let mut snapshots = feed.snapshots();
    until(&mut snapshots, |s| s.book.is_some()).await;
    assert_eq!(nows(&lab), 2, "each real account once");
    // One stream, of the two real accounts.
    tokio::time::timeout(Duration::from_secs(2), async {
        while lab.open_streams().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the live stream opens");
    let open = lab.open_streams();
    assert_eq!(open.len(), 1, "{open:?}");
    assert!(
        open[0].contains("hyperliquid/acct,hyperliquid/acct_s2") && !open[0].contains("p1"),
        "{open:?}"
    );

    // Something changed: the accounts are read again, with no interval due.
    lab.send("/v1/accounts/live", Some(10), Some("positions"), json!({}));
    tokio::time::timeout(Duration::from_secs(2), async {
        while nows(&lab) < 4 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the stream's word causes a read");

    // The reader goes: its stream is closed.
    drop(feed);
    tokio::time::timeout(Duration::from_secs(2), async {
        while !lab.open_streams().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the stream closes with the reader");
    assert_eq!(lab.closed_streams(), 1);
}

#[tokio::test]
async fn an_account_that_cannot_be_read_is_said_and_the_other_is_still_shown() {
    let lab = StandIn::start("lab").await;
    lab.answers(
        "GET",
        "/v1/accounts/hyperliquid/acct_s2/now",
        503,
        json!({"error": "the ledger is not answering"}),
    );
    let feed = BookFeed::start_every(lab.client(), SLOW);
    let mut snapshots = feed.snapshots();
    let read = until(&mut snapshots, |s| s.book.is_some()).await;
    let book = read.book.unwrap();
    assert!(book.accounts[0].problem.is_none());
    assert!(book.accounts[1].problem.is_some());
    // Its value is unknown, and the total says which account it leaves out.
    assert_eq!(book.accounts[1].equity, None);
    assert_eq!(book.equity(), Some(Decimal::from(10_000)));
    assert_eq!(book.unread(), vec!["hyperliquid/acct_s2"]);
    let holdings = read.holdings.data.unwrap();
    assert_eq!(holdings.positions.len(), 1);
    assert!(
        read.holdings.error.is_some(),
        "the section says a read failed"
    );
}

mod history {
    use galata_desk_core::book_history::{self, Point};
    use galata_desk_core::model::{AccountRef, Period};
    use galata_desk_core::rust_decimal::Decimal;
    use galata_desk_core::standin::StandIn;
    use serde_json::json;

    fn accounts() -> Vec<AccountRef> {
        vec![
            AccountRef::new("hyperliquid", "acct"),
            AccountRef::new("hyperliquid", "acct_s2"),
        ]
    }

    fn figures(points: &[Point]) -> Vec<(i64, Decimal)> {
        points.iter().map(|p| (p.at_micros, p.value)).collect()
    }

    #[tokio::test]
    async fn the_books_value_and_pnl_are_the_accounts_together_from_where_each_has_a_point() {
        let lab = StandIn::start("lab").await;
        let history = book_history::read(&lab.client(), &accounts(), 100).await;
        assert_eq!(history.reaches_micros(), Some(10));
        assert!(history.unread().is_empty());

        // No point at 10: the second account has none yet, and a sum
        // without it would not be the book.
        let value = history.value(Period::Day);
        assert_eq!(
            figures(&value.points),
            vec![
                (20, Decimal::from(18_800)),
                (50, Decimal::from(19_300)),
                (90, Decimal::from(20_000)),
            ]
        );
        assert!(value.without.is_empty());

        // The change in each account's PnL since the period's first point.
        // The restarting window's figure at 50 is not read as PnL.
        let pnl = history.pnl(Period::Day);
        assert_eq!(
            figures(&pnl.points),
            vec![
                (20, Decimal::ZERO),
                (50, Decimal::from(500)),
                (90, Decimal::from(1_200)),
            ]
        );

        // It asked for 31 days of each real account, and nothing else.
        let asked: Vec<String> = lab.asked().into_iter().map(|a| a.path).collect();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(asked[0].starts_with("/v1/accounts/hyperliquid/acct/pnl_history?from="));
        assert!(asked[0].ends_with("&to=100"), "{asked:?}");
    }

    #[tokio::test]
    async fn an_account_with_no_history_is_named_and_a_ledger_with_none_reaches_nowhere() {
        let lab = StandIn::start("lab").await;
        let none = json!({"kind": "pnl_history", "bound_micros": 90, "position": 9, "rows": []});
        lab.answers(
            "GET",
            "/v1/accounts/hyperliquid/acct_s2/pnl_history",
            200,
            none.clone(),
        );
        let history = book_history::read(&lab.client(), &accounts(), 100).await;
        let value = history.value(Period::Week);
        assert_eq!(value.without, vec!["hyperliquid/acct_s2"]);
        assert_eq!(value.points.len(), 3, "the other account's is still shown");

        lab.answers(
            "GET",
            "/v1/accounts/hyperliquid/acct/pnl_history",
            200,
            none,
        );
        let history = book_history::read(&lab.client(), &accounts(), 100).await;
        assert_eq!(history.reaches_micros(), None);
        assert!(history.value(Period::Month).points.is_empty());
        assert!(history.pnl(Period::Month).points.is_empty());
    }

    #[tokio::test]
    async fn a_history_that_cannot_be_read_is_a_problem_and_not_an_empty_one() {
        let lab = StandIn::start("lab").await;
        lab.answers(
            "GET",
            "/v1/accounts/hyperliquid/acct/pnl_history",
            503,
            json!({"error": "the ledger is not answering"}),
        );
        let history = book_history::read(&lab.client(), &accounts(), 100).await;
        assert_eq!(history.unread(), vec!["hyperliquid/acct"]);
    }

    #[test]
    fn a_period_shows_only_its_own_points() {
        use galata_desk_core::book_history::{AccountSeries, History};
        const DAY: i64 = 86_400_000_000;
        let at = |days_ago: i64, value: i64| Point {
            at_micros: 40 * DAY - days_ago * DAY,
            value: Decimal::from(value),
        };
        let history = History {
            accounts: vec![AccountSeries {
                account: AccountRef::new("venue", "a"),
                value: vec![at(20, 1), at(5, 2), at(0, 3)],
                pnl: vec![at(20, 10), at(5, 25), at(0, 40)],
                problem: None,
            }],
            read_micros: 40 * DAY,
        };
        assert_eq!(history.value(Period::Day).points.len(), 1);
        assert_eq!(history.value(Period::Week).points.len(), 2);
        assert_eq!(history.value(Period::Month).points.len(), 3);
        // PnL is the change since the period's own first point.
        let week: Vec<Decimal> = history
            .pnl(Period::Week)
            .points
            .iter()
            .map(|p| p.value)
            .collect();
        assert_eq!(week, vec![Decimal::ZERO, Decimal::from(15)]);
    }
}
