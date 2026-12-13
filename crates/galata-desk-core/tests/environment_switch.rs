//! A switch of environment against the stand-in galata-markets
//! (`desk-connection`, "The user can switch environment"): every reader a
//! section owns is started on one environment, and when the desk lets go
//! of them, as it does on a switch, that environment sees every live
//! stream close and is asked nothing more. The environment entered was
//! never asked anything by them. Names and figures are invented.
//!
//! That a switch does let go of every section, and shows none of their
//! figures, is the desk's own window test
//! (`a_switch_drops_everything_of_the_environment_left_and_opens_nothing_by_itself`).

use std::time::Duration;

use galata_desk_core::algos::feed::Feed as AlgosFeed;
use galata_desk_core::book::BookFeed;
use galata_desk_core::market::feed::{MarketFeed, system_clock};
use galata_desk_core::market::through::Timings;
use galata_desk_core::market::{MarketId, MarketPeriod};
use galata_desk_core::standin::StandIn;

const QUICK: Duration = Duration::from_millis(20);

async fn within(what: &str, done: impl Fn() -> bool) {
    tokio::time::timeout(Duration::from_secs(3), async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what}"));
}

#[tokio::test]
async fn leaving_an_environment_closes_every_stream_and_asks_it_nothing_more() {
    let production = StandIn::trading_real_accounts("production").await;
    let development = StandIn::start("development").await;

    // Every reader the sections of an open environment own, reading often:
    // the Portfolio section's book, the book as Markets reads it, the
    // Markets feed, and the Algos section's.
    let book = BookFeed::start_every(production.client(), QUICK);
    let held = BookFeed::start_every(production.client(), QUICK);
    let markets = MarketFeed::through_with(
        production.client(),
        system_clock(),
        Timings {
            tick: Duration::from_millis(10),
            prices: QUICK,
            candles: QUICK,
            listing: QUICK,
            reopen: Duration::from_millis(50),
        },
        MarketPeriod::Day,
        vec![MarketId::new("BTC")],
    );
    let algos = AlgosFeed::start_every(production.client(), QUICK);

    // Each live stream is open: one of the accounts for each book, and the
    // watched market's.
    within("the three live streams open", || {
        production.open_streams().len() == 3
    })
    .await;
    let open = production.open_streams();
    assert_eq!(
        open.iter()
            .filter(|path| path.starts_with("/v1/accounts/live"))
            .count(),
        2,
        "{open:?}"
    );
    assert!(
        open.iter().any(|path| path.starts_with("/v1/live?")),
        "{open:?}"
    );
    within("the algos are read", || {
        production
            .asked()
            .iter()
            .any(|asked| asked.path.starts_with("/v1/algos"))
    })
    .await;

    // The switch: the desk lets go of every section, and with it of every
    // reader.
    drop((book, held, markets, algos));
    within("every stream of the environment left closes", || {
        production.open_streams().is_empty()
    })
    .await;
    assert_eq!(production.closed_streams(), 3);

    // And nothing reads it any more: several intervals pass with no request.
    tokio::time::sleep(Duration::from_millis(60)).await;
    let asked = production.asked().len();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        production.asked().len(),
        asked,
        "the environment left is still being read"
    );

    // The environment entered was asked nothing by the one left.
    assert!(development.asked().is_empty(), "{:?}", development.asked());
    assert!(development.open_streams().is_empty());
}
