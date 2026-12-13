//! The Markets section's feed read from the stand-in galata-markets
//! (`desk-data-source`): tiles, prices, candles and the list of markets with
//! no venue behind them, and a market that is not captured said to be so.
//! Names and figures are invented.

use std::time::Duration;

use galata_desk_core::market::feed::{
    ChartKey, ChartView, Connection, Listing, MarketFeed, MarketSnapshot, system_clock,
};
use galata_desk_core::market::through::{NO_SUCH_CANDLE, Timings};
use galata_desk_core::market::{MarketId, MarketPeriod};
use galata_desk_core::standin::StandIn;
use rust_decimal::Decimal;
use serde_json::json;
use tokio::sync::watch;

fn quick() -> Timings {
    Timings {
        tick: Duration::from_millis(10),
        // Long: a read at the interval is not what a test waits for.
        prices: Duration::from_secs(600),
        candles: Duration::from_secs(600),
        listing: Duration::from_secs(600),
        reopen: Duration::from_millis(50),
    }
}

fn start(lab: &StandIn, period: MarketPeriod, watched: &[&str]) -> MarketFeed {
    MarketFeed::through_with(
        lab.client(),
        system_clock(),
        quick(),
        period,
        watched.iter().map(|coin| MarketId::new(*coin)).collect(),
    )
}

async fn until(
    snapshots: &mut watch::Receiver<MarketSnapshot>,
    wanted: impl Fn(&MarketSnapshot) -> bool,
) -> MarketSnapshot {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if wanted(&snapshots.borrow_and_update()) {
                return snapshots.borrow().clone();
            }
            snapshots.changed().await.expect("the feed is running");
        }
    })
    .await
    .expect("the snapshot arrived in time")
}

fn paths(lab: &StandIn) -> Vec<String> {
    lab.asked().into_iter().map(|a| a.path).collect()
}

#[tokio::test]
async fn tiles_prices_candles_and_the_list_of_markets_come_from_galata_markets() {
    let lab = StandIn::start("lab").await;
    let feed = start(&lab, MarketPeriod::Day, &["BTC", "ETH"]);
    let mut snapshots = feed.snapshots();
    let read = until(&mut snapshots, |s| {
        s.tiles.len() == 2
            && s.tiles
                .iter()
                .all(|t| t.live.is_some() && t.stats.is_some())
    })
    .await;

    assert_eq!(read.connection, Connection::Live);
    assert!(read.last_message.is_some());
    let btc = &read.tiles[0];
    let live = btc.live.as_ref().unwrap();
    assert_eq!(
        (live.last, live.mark),
        (Decimal::from(100_000), Decimal::from(100_000))
    );
    // Open interest in the asset, at the mark.
    assert_eq!(live.open_interest_usd, Some(Decimal::from(100_000_000)));
    // What no read states is unknown, never zero.
    assert_eq!(
        (live.funding, live.oracle, live.volume_usd),
        (None, None, None)
    );
    assert_eq!(btc.max_leverage, Some(40));
    assert!(!btc.unavailable);
    // The period's figures are computed from the tape's candles.
    let stats = btc.stats.as_ref().unwrap();
    assert_eq!(stats.start, Decimal::from(100_000));
    assert_eq!(
        (stats.low, stats.high),
        (Decimal::from(99_000), Decimal::from(101_000))
    );

    // The list of markets is the captured instruments.
    let Listing::Ready(listed) = &read.listing else {
        panic!("the list was not read: {:?}", read.listing);
    };
    let names: Vec<&str> = listed.iter().map(|l| l.market.coin()).collect();
    assert_eq!(names, vec!["BTC", "ETH"]);

    let asked = paths(&lab);
    assert!(
        asked
            .iter()
            .any(|p| p == "/v1/instruments?venue=hyperliquid"),
        "{asked:?}"
    );
    assert!(
        asked
            .iter()
            .any(|p| p == "/v1/prices?venue=hyperliquid&tickers=BTC,ETH"),
        "{asked:?}"
    );
    assert!(
        asked
            .iter()
            .any(|p| p.starts_with("/v1/candles?venue=hyperliquid&ticker=BTC&period=15m&")),
        "{asked:?}"
    );
    assert!(lab.writes().is_empty());
}

#[tokio::test]
async fn a_market_that_is_not_captured_is_marked_and_nothing_is_asked_for_it() {
    let lab = StandIn::start("lab").await;
    let feed = start(&lab, MarketPeriod::Day, &["BTC", "DOGE"]);
    feed.set_charts([ChartKey {
        market: MarketId::new("DOGE"),
        period: MarketPeriod::Day,
    }]);
    let mut snapshots = feed.snapshots();
    let read = until(&mut snapshots, |s| {
        s.tiles.len() == 2
            && s.tiles[0].stats.is_some()
            && s.tiles[1].unavailable
            && !s.charts.is_empty()
    })
    .await;
    let doge = &read.tiles[1];
    assert!(doge.live.is_none() && doge.stats.is_none());
    assert!(matches!(
        read.charts.values().next(),
        Some(ChartView::Unavailable(why)) if why.contains("does not capture")
    ));
    // Once the list is known, no price or candle of it is asked for.
    let asked = paths(&lab);
    assert!(
        !asked.iter().any(|p| p.contains("ticker=DOGE")),
        "candles were asked for a market not captured: {asked:?}"
    );
}

#[tokio::test]
async fn the_selected_markets_chart_is_the_tapes_candles_and_a_3_day_period_has_none() {
    let lab = StandIn::start("lab").await;
    let feed = start(&lab, MarketPeriod::Hour, &["BTC"]);
    feed.select(Some(MarketId::new("BTC")));
    let year = ChartKey {
        market: MarketId::new("BTC"),
        period: MarketPeriod::Year,
    };
    feed.set_charts([year.clone()]);
    let mut snapshots = feed.snapshots();
    let read = until(&mut snapshots, |s| {
        s.chart.is_some() && !s.charts.is_empty()
    })
    .await;
    let chart = read.chart.unwrap();
    assert_eq!(chart.candles.len(), 2);
    // The candle still forming ends at the live price.
    assert_eq!(chart.candles[1].close, Decimal::from(100_000));
    assert_eq!(read.charts[&year], ChartView::Unavailable(NO_SUCH_CANDLE));
    assert!(!paths(&lab).iter().any(|p| p.contains("period=3d")));
}

#[tokio::test]
async fn the_stream_states_the_funding_rate_and_oracle_and_closes_with_the_feed() {
    let lab = StandIn::start("lab").await;
    let feed = start(&lab, MarketPeriod::Day, &["BTC"]);
    let mut snapshots = feed.snapshots();
    until(&mut snapshots, |s| {
        s.tiles.first().is_some_and(|t| t.live.is_some())
    })
    .await;
    tokio::time::timeout(Duration::from_secs(2), async {
        while lab.open_streams().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the market live stream opens");
    let open = lab.open_streams();
    assert!(
        open[0].starts_with("/v1/live?venue=hyperliquid&tickers=BTC&kinds=marks,funding"),
        "{open:?}"
    );

    let prices_before = paths(&lab)
        .iter()
        .filter(|p| p.starts_with("/v1/prices"))
        .count();
    let envelope = |event: serde_json::Value| {
        json!({"address": {"Venue": {"venue": "hyperliquid", "ticker": "BTC"}},
               "seq": 7, "at_micros": 99, "recv_micros": 100, "event": event})
    };
    lab.send(
        "/v1/live",
        Some(7),
        None,
        envelope(
            json!({"Funding": {"rate": "0.0000125", "next_micros": null, "premium": "0.0002"}}),
        ),
    );
    lab.send(
        "/v1/live",
        Some(8),
        None,
        envelope(
            json!({"Mark": {"mark": "100010", "index": null, "oracle": "99990",
                                 "open_interest": "1200", "mid": "100005", "premium": "0.0002"}}),
        ),
    );
    let read = until(&mut snapshots, |s| {
        s.tiles[0]
            .live
            .as_ref()
            .is_some_and(|l| l.funding.is_some() && l.oracle.is_some())
    })
    .await;
    let live = read.tiles[0].live.as_ref().unwrap();
    assert_eq!(live.funding, Some("0.0000125".parse().unwrap()));
    assert_eq!(live.oracle, Some(Decimal::from(99_990)));
    assert_eq!(live.premium, Some("0.0002".parse().unwrap()));
    // A mark moved: prices are read again, with no interval due.
    tokio::time::timeout(Duration::from_secs(2), async {
        while paths(&lab)
            .iter()
            .filter(|p| p.starts_with("/v1/prices"))
            .count()
            <= prices_before
        {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the stream's word causes a price read");

    drop(feed);
    tokio::time::timeout(Duration::from_secs(2), async {
        while !lab.open_streams().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("the stream closes with the feed");
}

#[tokio::test]
async fn a_galata_markets_that_stops_answering_keeps_the_last_figures_and_says_it_is_down() {
    let lab = StandIn::start("lab").await;
    let mut timings = quick();
    timings.prices = Duration::from_millis(30);
    let feed = MarketFeed::through_with(
        lab.client(),
        system_clock(),
        timings,
        MarketPeriod::Day,
        vec![MarketId::new("BTC")],
    );
    let mut snapshots = feed.snapshots();
    until(&mut snapshots, |s| s.connection == Connection::Live).await;
    lab.answers(
        "GET",
        "/v1/prices",
        503,
        json!({"error": "the window is not answering"}),
    );
    let read = until(&mut snapshots, |s| {
        matches!(s.connection, Connection::Down { .. })
    })
    .await;
    // The last price stays; the section marks how old it is.
    assert_eq!(
        read.tiles[0].live.as_ref().unwrap().last,
        Decimal::from(100_000)
    );
}

/// A clock a test moves, in milliseconds.
fn moved_clock(
    at: u64,
) -> (
    galata_desk_core::market::feed::Clock,
    std::sync::Arc<std::sync::atomic::AtomicU64>,
) {
    let now = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(at));
    let read = now.clone();
    (
        std::sync::Arc::new(move || read.load(std::sync::atomic::Ordering::SeqCst)),
        now,
    )
}

#[tokio::test]
async fn a_price_older_than_the_allowance_is_stale_with_its_age_and_keeps_its_figure() {
    // The stand-in states every price as of the first millisecond.
    let lab = StandIn::start("lab").await;
    let (clock, now) = moved_clock(30_000);
    let feed = MarketFeed::through_with(
        lab.client(),
        clock,
        quick(),
        MarketPeriod::Day,
        vec![MarketId::new("BTC")],
    );
    let mut snapshots = feed.snapshots();
    let fresh = until(&mut snapshots, |s| {
        s.tiles.first().is_some_and(|t| t.live.is_some())
    })
    .await;
    assert_eq!(
        fresh.tiles[0].stale_secs, None,
        "thirty seconds is within it"
    );

    // No newer price arrives, and time passes: prices stopped.
    now.store(95_000, std::sync::atomic::Ordering::SeqCst);
    let stale = until(&mut snapshots, |s| {
        s.tiles.first().is_some_and(|t| t.stale_secs.is_some())
    })
    .await;
    assert_eq!(stale.tiles[0].stale_secs, Some(90), "to the ten seconds");
    // The last price is still shown: it is old, not gone.
    assert_eq!(
        stale.tiles[0].live.as_ref().unwrap().last,
        Decimal::from(100_000)
    );

    now.store(60_000 * 60 * 5 + 1_000, std::sync::atomic::Ordering::SeqCst);
    let older = until(&mut snapshots, |s| {
        s.tiles.first().is_some_and(|t| t.stale_secs > Some(3_600))
    })
    .await;
    assert_eq!(older.tiles[0].stale_secs, Some(5 * 3_600), "to the minute");
    assert_eq!(galata_desk_core::market::feed::age_words(5 * 3_600), "5h");
    assert_eq!(galata_desk_core::market::feed::age_words(90), "1m");
    assert_eq!(galata_desk_core::market::feed::age_words(45), "45s");
}
