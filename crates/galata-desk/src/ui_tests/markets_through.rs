//! Markets with an environment open (`desk-data-source`): its tiles, prices,
//! candles and list of markets are what the feed read off the stand-in
//! galata-markets, and a market galata-markets does not capture says so.
//! Nothing in a test reaches a venue. Names and figures are invented.

use std::time::Duration;

use galata_desk_core::market::feed::{MarketFeed, MarketSnapshot, system_clock};
use galata_desk_core::market::through::Timings;
use galata_desk_core::market::{MarketId, MarketPeriod};
use galata_desk_core::standin::StandIn;
use galata_desk_core::store::Store;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use crate::desk::{Desk, Room, Section};
use crate::markets::Markets;

/// What the Markets feed reads off a stand-in galata-markets for `watched`,
/// and what it asked.
fn read(watched: &[&str]) -> (MarketSnapshot, Vec<String>) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let lab = StandIn::start("development").await;
        let feed = MarketFeed::through_with(
            lab.client(),
            system_clock(),
            Timings {
                tick: Duration::from_millis(10),
                ..Timings::default()
            },
            MarketPeriod::default(),
            watched.iter().map(|coin| MarketId::new(*coin)).collect(),
        );
        feed.select(Some(MarketId::new(watched[0])));
        let mut snapshots = feed.snapshots();
        let snapshot = tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                {
                    let s = snapshots.borrow_and_update();
                    // Every captured market has its price and its period's
                    // figures, and the selected one its chart.
                    if s.chart.is_some()
                        && s.tiles.len() == watched.len()
                        && s.tiles
                            .iter()
                            .all(|t| t.unavailable || (t.live.is_some() && t.stats.is_some()))
                    {
                        return s.clone();
                    }
                }
                snapshots.changed().await.unwrap();
            }
        })
        .await
        .expect("the markets were read");
        (snapshot, lab.asked().into_iter().map(|a| a.path).collect())
    })
}

/// The development environment open on its Markets, watching `watched`,
/// with a wallet remembered or not.
fn open_on_markets_as(
    cx: &mut TestAppContext,
    watched: &[&str],
    remembered: bool,
) -> (
    WindowHandle<Root>,
    Entity<Desk>,
    Entity<Markets>,
    tempfile::TempDir,
) {
    let (window, desk, dir) = super::environment::open(cx, remembered);
    Store::at(dir.path())
        .save_watchlist(&super::watchlist(watched))
        .unwrap();
    super::environment::list(cx, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("environment-0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let markets = cx
        .update_window(window.into(), |_, window, cx| {
            // The tabs: the book, then Markets.
            desk.update(cx, |desk, cx| desk.show_tab(1, window, cx));
            assert_eq!(desk.read(cx).room(), Some(Room::Markets));
            window.render_frame(cx);
            desk.read(cx).environment_markets()
        })
        .unwrap();
    (window, desk, markets, dir)
}

/// The same, with no wallet remembered: an environment needs none.
fn open_on_markets(
    cx: &mut TestAppContext,
    watched: &[&str],
) -> (
    WindowHandle<Root>,
    Entity<Desk>,
    Entity<Markets>,
    tempfile::TempDir,
) {
    open_on_markets_as(cx, watched, false)
}

#[gpui_kit::test]
fn with_an_environment_open_markets_shows_what_galata_markets_serves(cx: &mut TestAppContext) {
    let (snapshot, asked) = read(&["BTC", "ETH"]);
    // Read from galata-markets' own routes, and nothing written.
    assert!(
        asked
            .iter()
            .any(|p| p.starts_with("/v1/prices?venue=hyperliquid"))
    );
    assert!(
        asked
            .iter()
            .any(|p| p.starts_with("/v1/candles?venue=hyperliquid"))
    );
    assert!(asked.iter().any(|p| p.starts_with("/v1/instruments")));

    let (window, desk, markets, _dir) = open_on_markets(cx, &["BTC", "ETH"]);
    cx.update_window(window.into(), |_, window, cx| {
        // No wallet is connected, and none was needed.
        assert!(desk.read(cx).portfolio_view().is_none());
        assert!(markets.read(cx).through_markets(cx));
        // The tape has no 3-day candle: the period built from it is not offered.
        let periods = markets.read(cx).periods_offered(cx);
        assert!(
            periods.contains(&"30D") && !periods.contains(&"1Y"),
            "{periods:?}"
        );
        // The accounts behind it are the book's, and this view sends no order.
        let account = desk.read(cx).environment_account();
        assert_eq!(
            account.read(cx).orders_unavailable().as_deref(),
            Some("This view cannot amend or cancel orders yet")
        );
        markets.update(cx, |view, cx| view.set_snapshot(snapshot, cx));
        window.render_frame(cx);
        assert!(window.try_find(("tile", 0usize)).is_some());
        assert!(window.try_find(("tile", 1usize)).is_some());
        // The selected market's panel, with its figures.
        markets.update(cx, |view, cx| view.select_for_test("BTC", cx));
        window.render_frame(cx);
        assert!(window.try_find("market-detail").is_some());
        assert!(window.try_find("panel-unavailable").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_market_that_is_not_captured_says_so(cx: &mut TestAppContext) {
    let (snapshot, asked) = read(&["BTC", "DOGE"]);
    assert!(
        snapshot.tiles[1].unavailable,
        "the stand-in captures no DOGE"
    );
    assert!(
        !asked.iter().any(|p| p.contains("ticker=DOGE")),
        "nothing is fetched for it: {asked:?}"
    );

    let (window, _desk, markets, _dir) = open_on_markets(cx, &["BTC", "DOGE"]);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(snapshot, cx);
            view.select_for_test("DOGE", cx);
        });
        window.render_frame(cx);
        // Its panel says it is not captured, and offers no order.
        assert!(window.try_find("panel-unavailable").is_some());
        assert_eq!(
            markets.read(cx).unavailable_says(cx).as_deref(),
            Some("Not captured")
        );
        assert!(window.try_find("trade-buy").is_none());
        assert!(window.try_find("market-detail").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn without_an_environment_the_wording_is_the_venues(cx: &mut TestAppContext) {
    let (window, desk, _dir) = super::open_with(cx, Some(&["BTC"]));
    let markets = super::go_to_markets(window, &desk, cx);
    cx.update(|cx| {
        assert!(!markets.read(cx).through_markets(cx));
        assert_eq!(
            markets.read(cx).unavailable_says(cx).as_deref(),
            Some("Unavailable")
        );
    });
}

#[gpui_kit::test]
fn with_a_wallet_remembered_there_is_still_one_markets_and_it_is_the_environments(
    cx: &mut TestAppContext,
) {
    let (window, desk, markets, _dir) = open_on_markets_as(cx, &["BTC"], true);
    cx.update_window(window.into(), |_, window, cx| {
        assert!(markets.read(cx).through_markets(cx));
        // After the environment's six comes the wallet's portfolio alone:
        // its Markets, Funding, History, Risk and Watcher are not offered,
        // the environment's own Risk is.
        desk.update(cx, |desk, cx| desk.show_tab(4, window, cx));
        assert_eq!(desk.read(cx).room(), Some(crate::desk::Room::Risk));
        desk.update(cx, |desk, cx| desk.show_tab(6, window, cx));
        assert_eq!(desk.read(cx).section(), Some(Section::Portfolio));
        desk.update(cx, |desk, cx| desk.show_tab(7, window, cx));
        assert_eq!(desk.read(cx).room(), Some(crate::desk::Room::Algos));
        assert!(
            desk.read(cx).markets_view().is_none(),
            "the wallet's Markets is not made"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_price_that_stopped_arriving_is_marked_stale_with_its_age(cx: &mut TestAppContext) {
    // "Prices stop": the feed marks a price older than its allowance; the
    // tile says so, with the age, and keeps the last price.
    let (mut snapshot, _) = read(&["BTC", "ETH"]);
    snapshot.tiles[0].stale_secs = Some(180);
    snapshot.tiles[1].stale_secs = None;
    let (window, _desk, markets, _dir) = open_on_markets(cx, &["BTC", "ETH"]);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx));
        window.render_frame(cx);
        let stale = window
            .try_find(("tile-stale", 0usize))
            .expect("the stale price is marked");
        assert_eq!(stale.label(), Some("stale 3m"));
        assert!(
            window.try_find(("tile-stale", 1usize)).is_none(),
            "a fresh price is not marked"
        );

        // A newer price arrives: the mark goes.
        let mut fresh = snapshot.clone();
        fresh.tiles[0].stale_secs = None;
        markets.update(cx, |view, cx| view.set_snapshot(fresh, cx));
        window.render_frame(cx);
        assert!(window.try_find(("tile-stale", 0usize)).is_none());
    })
    .unwrap();
}
