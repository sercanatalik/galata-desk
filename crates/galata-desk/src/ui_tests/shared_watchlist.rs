//! The shared watchlist in Markets (`market-watchlist`, `markets-monitor`):
//! the list is galata-markets', played here by the states it would answer;
//! nothing in a test reaches it.

use galata_desk_core::market::shared::{Row, SharedError};
use galata_desk_core::store::Store;
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{AppContext, TestAppContext};

use super::{go_to_markets, open_with, snapshot};

fn perp(market: &str, pinned: bool) -> Row {
    let (dex, ticker) = market
        .split_once(':')
        .map_or((None, market), |(d, t)| (Some(d), t));
    serde_json::from_value(serde_json::json!({
        "key": format!("hyperliquid.{}.{ticker}", dex.unwrap_or("main")),
        "venue": "hyperliquid", "dex": dex, "ticker": ticker, "venue_name": ticker,
        "kind": "perpetual", "pinned": pinned, "expired": false
    }))
    .unwrap()
}

fn option(name: &str, strike: &str, expiry_micros: i64, expired: bool) -> Row {
    serde_json::from_value(serde_json::json!({
        "key": format!("derive-xyz.main.{name}"), "venue": "derive-xyz", "ticker": name,
        "venue_name": name, "kind": "option", "pinned": false, "underlying": "BTC",
        "strike": strike, "expiry_micros": expiry_micros, "right": "put",
        "expired": expired
    }))
    .unwrap()
}

#[gpui_kit::test]
fn the_shared_list_is_shown_pinned_first_and_the_local_one_copied_once(cx: &mut TestAppContext) {
    let (window, desk, dir) = open_with(cx, Some(&["ETH", "xyz:NVDA", "DOGE"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.share(Some(vec![perp("BTC", true), perp("ETH", true)]), None, cx);
            view.set_snapshot(snapshot(&["BTC", "ETH"], &["BTC", "ETH", "DOGE"]), cx);
        });
        window.render_frame(cx);
        assert_eq!(markets.read(cx).watched(cx), ["BTC", "ETH"]);
        assert_eq!(
            markets.read(cx).copied(cx),
            Some(vec!["xyz:NVDA".to_string(), "DOGE".to_string()]),
            "the local markets not already shared, in order; ETH not again"
        );
        assert!(
            window.try_find(("pinned", 0usize)).is_some(),
            "BTC reads as pinned"
        );
    })
    .unwrap();
    assert!(Store::at(dir.path()).shared_copied(), "once, ever");
}

#[gpui_kit::test]
fn a_pinned_market_offers_no_remove_and_is_refused_by_name(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&[]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.share(Some(vec![perp("BTC", true), perp("SOL", false)]), None, cx);
            view.set_snapshot(snapshot(&["BTC", "SOL"], &["BTC", "SOL"]), cx);
        });
        window.render_frame(cx);
        window.hover(("tile", 0usize), cx);
        window.render_frame(cx);
        assert!(
            window.try_find(("remove", 0usize)).is_none(),
            "pinned: no remove"
        );
        markets.update(cx, |view, cx| view.remove_market("BTC", cx));
        assert!(
            markets
                .read(cx)
                .shared_notice(cx)
                .unwrap()
                .contains("pinned")
        );
        assert_eq!(markets.read(cx).watched(cx), ["BTC", "SOL"]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn while_galata_markets_is_unreachable_the_list_stays_and_is_read_only(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&[]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.share(Some(vec![perp("BTC", false)]), None, cx);
            view.share(
                Some(vec![perp("BTC", false)]),
                Some(SharedError::Unreachable),
                cx,
            );
            view.set_snapshot(snapshot(&["BTC"], &["BTC", "ETH"]), cx);
        });
        window.render_frame(cx);
        assert!(markets.read(cx).read_only(cx));
        assert_eq!(
            markets.read(cx).watched(cx),
            ["BTC"],
            "the last list received stays"
        );
        window.click("add-market", cx);
        window.render_frame(cx);
        assert!(window.try_find("picker-read-only").is_some());
        markets.update(cx, |view, cx| view.remove_market("BTC", cx));
        assert!(
            markets
                .read(cx)
                .shared_notice(cx)
                .unwrap()
                .contains("read-only")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_selected_market_removed_elsewhere_selects_its_neighbour(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&[]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.share(
                Some(vec![
                    perp("ETH", false),
                    perp("xyz:NVDA", false),
                    perp("xyz:SILVER", false),
                ]),
                None,
                cx,
            );
        });
        window.render_frame(cx);
        markets.update(cx, |view, cx| {
            view.select_for_test("xyz:NVDA", cx);
            view.share(
                Some(vec![perp("ETH", false), perp("xyz:SILVER", false)]),
                None,
                cx,
            );
        });
        assert_eq!(
            markets.read(cx).selected_market(cx),
            Some("xyz:SILVER".to_string())
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_option_is_a_tile_and_an_expired_one_says_so_and_can_be_removed(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&[]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.share(
                Some(vec![
                    perp("BTC", false),
                    option(
                        "BTC-20261225-60000-P",
                        "60000",
                        1_798_185_600_000_000,
                        false,
                    ),
                    option("BTC-20261127-50000-P", "50000", 1_795_766_400_000_000, true),
                ]),
                None,
                cx,
            );
            view.set_snapshot(snapshot(&["BTC"], &["BTC"]), cx);
        });
        window.render_frame(cx);
        assert_eq!(
            markets.read(cx).watched(cx),
            [
                "BTC",
                "derive-xyz/BTC-20261225-60000-P",
                "derive-xyz/BTC-20261127-50000-P"
            ]
        );
        assert!(
            window
                .find_by_label("BTC 25 Dec 26 60000 P")
                .bounds()
                .size
                .width
                > gpui_kit::px(0.)
        );
        assert!(window.try_find(("expired", 2usize)).is_some());
        window.find_by_label("Expired 27 Nov 26 08:00 UTC");
        assert!(
            window.try_find(("remove", 2usize)).is_some(),
            "expired: removable"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_options_tile_shows_its_volatility_and_delta_and_its_panel_its_detail(
    cx: &mut TestAppContext,
) {
    let (window, desk, _dir) = open_with(cx, Some(&[]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.share(
                Some(vec![
                    perp("BTC", false),
                    option(
                        "BTC-20261225-60000-P",
                        "60000",
                        1_798_185_600_000_000,
                        false,
                    ),
                ]),
                None,
                cx,
            );
            view.set_snapshot(snapshot(&["BTC"], &["BTC"]), cx);
        });
        window.render_frame(cx);
        assert!(
            window.try_find(("opt-iv", 1usize)).is_none(),
            "before figures: a placeholder"
        );
        let d = |s: &str| s.parse().unwrap();
        markets.update(cx, |view, cx| {
            view.quote_option(
                "BTC-20261225-60000-P",
                galata_desk_core::market::shared::OptionQuote {
                    price: Some(d("1515")),
                    mark: Some(d("1512.4")),
                    iv: Some(d("0.52")),
                    delta: Some(d("-0.31")),
                    ..Default::default()
                },
                cx,
            );
            view.select_option_for_test("BTC-20261225-60000-P", cx);
        });
        window.render_frame(cx);
        assert!(window.try_find(("opt-iv", 1usize)).is_some());
        assert!(window.try_find(("opt-delta", 1usize)).is_some());
        assert!(
            window.try_find("option-panel").is_some(),
            "the option's detail, not a chart"
        );
        assert!(window.try_find("chart-panel").is_none());
        assert!(window.try_find("trade-buy").is_none(), "no order control");
    })
    .unwrap();
}

fn offered(
    ticker: &str,
    dex: Option<&str>,
    active: bool,
    watched: bool,
) -> galata_desk_core::market::shared::Perpetual {
    serde_json::from_value(serde_json::json!({
        "dex": dex, "ticker": ticker, "active": active, "watched": watched
    }))
    .unwrap()
}

#[gpui_kit::test]
fn the_add_action_offers_galata_markets_perpetuals_and_options_by_their_terms(
    cx: &mut TestAppContext,
) {
    use galata_desk_core::market::shared::{Add, Side, Strike};
    let (window, desk, _dir) = open_with(cx, Some(&[]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.share(Some(vec![perp("BTC", true)]), None, cx);
            view.set_snapshot(snapshot(&["BTC"], &["BTC"]), cx);
        });
        window.render_frame(cx);
        window.click("add-market", cx);
        window.render_frame(cx);
        markets.update(cx, |view, cx| {
            view.offer(
                vec![
                    offered("TSLA", Some("xyz"), true, false),
                    offered("BTC", None, true, true),
                    offered("SOL", None, true, false),
                    offered("GONE", None, false, false),
                ],
                "BTC",
                "2026-12-25",
                vec![Strike {
                    strike: "60000".into(),
                    call: Some(Side {
                        name: "BTC-20261225-60000-C".into(),
                        watched: false,
                    }),
                    put: Some(Side {
                        name: "BTC-20261225-60000-P".into(),
                        watched: false,
                    }),
                }],
                cx,
            );
        });
        window.render_frame(cx);
        // Main dex first, delisted left out: BTC (watched), SOL, then xyz's TSLA.
        window.click(("pick", 1usize), cx);
        window.render_frame(cx);
        window.click("opt-BTC-20261225-60000-P", cx);
        window.render_frame(cx);
        assert_eq!(
            markets.read(cx).asked_adds(cx),
            [
                Add::Perpetual {
                    dex: None,
                    ticker: "SOL".into()
                },
                Add::Option {
                    underlying: "BTC".into(),
                    expiry: "2026-12-25".into(),
                    strike: "60000".into(),
                    right: "put".into(),
                },
            ]
        );
        // The watched BTC row adds nothing.
        window.click(("pick", 0usize), cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).asked_adds(cx).len(), 2);
        assert!(
            window.try_find(("pick", 3usize)).is_none(),
            "GONE is not offered"
        );
    })
    .unwrap();
}
