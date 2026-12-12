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
