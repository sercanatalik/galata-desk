//! Markets as the "2 Markets and the order ticket" board draws it
//! (`redesign-desk-markets`): tiles grouped by asset class with each group's
//! size and PnL, colour by PnL, what becomes of an order if the execution
//! service stops, and the ticket's REAL accounts, its route and its review.
//!
//! Nothing in a test reaches a galata-markets: the stand-in answers. Names
//! and figures are invented.

use galata_desk_core::market::MarketId;
use galata_desk_core::market::feed::{AssetClass, Tile};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};

use super::book_orders::{limit, stop};
use super::markets_through::{open_on_markets, read};
use super::ticket_accounts::{open_ticket, open_with, two_venues};
use crate::book::Tab;
use crate::market_tile::ColourBy;
use crate::markets::tiles::class_groups;

fn tile(ticker: &str, class: AssetClass) -> Tile {
    Tile {
        class,
        market: MarketId::new(ticker),
        live: None,
        stats: None,
        max_leverage: None,
        unavailable: false,
        stale_secs: None,
        age_secs: None,
    }
}

#[gpui_kit::test]
fn tiles_are_grouped_by_class_in_the_classes_order(cx: &mut TestAppContext) {
    // Three classes watched: crypto first, then equities, then commodities,
    // each keeping the user's order.
    let tiles = vec![
        tile("GOLD", AssetClass::Commodities),
        tile("BTC", AssetClass::Crypto),
        tile("NVDA", AssetClass::Equities),
        tile("ETH", AssetClass::Crypto),
        tile("ODD", AssetClass::Other),
    ];
    let groups = class_groups(&tiles, &[0, 1, 2, 3, 4], |_| None);
    let by: Vec<_> = groups.iter().map(|g| (g.class, g.tiles.clone())).collect();
    assert_eq!(
        by,
        [
            (AssetClass::Crypto, vec![1, 3]),
            (AssetClass::Equities, vec![2]),
            (AssetClass::Commodities, vec![0]),
            (AssetClass::Other, vec![4]),
        ]
    );
    // Nothing held or traded: flat.
    assert_eq!(groups[1].heading(), "Equities, 1 market, flat");

    // In the window: the stand-in states BTC as crypto and nothing of ETH.
    let (snapshot, _) = read(&["BTC", "ETH"]);
    let (window, _desk, markets, _dir) = open_on_markets(cx, &["BTC", "ETH"]);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx));
        window.render_frame(cx);
        assert_eq!(
            markets.read(cx).tile_group_headings(cx),
            ["Crypto, 1 market, flat", "Other, 1 market, flat"]
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_groups_heading_sums_its_markets_pnl(_cx: &mut TestAppContext) {
    let tiles = vec![
        tile("A", AssetClass::Crypto),
        tile("B", AssetClass::Crypto),
        tile("C", AssetClass::Crypto),
        tile("D", AssetClass::Crypto),
    ];
    let pnl = |m: &MarketId| match m.ticker() {
        "A" => Some((Decimal::from(100), false)),
        "B" => Some((Decimal::from(-50), false)),
        "C" => Some((Decimal::from(20), false)),
        _ => None,
    };
    let groups = class_groups(&tiles, &[0, 1, 2, 3], pnl);
    assert_eq!(groups[0].heading(), "Crypto, 4 markets, class PnL +$70");
}

#[gpui_kit::test]
fn pnl_is_a_colour_measure_with_its_legend(_cx: &mut TestAppContext) {
    assert!(ColourBy::ALL.contains(&ColourBy::Pnl));
    assert_eq!(ColourBy::Pnl.label(), "PnL");
    let (low, steps, high) = crate::market_tile::legend(ColourBy::Pnl, Default::default());
    assert_eq!(
        (low.as_str(), high.as_str()),
        ("largest loss", "largest gain")
    );
    assert_eq!(steps.len(), 7);
    // No PnL: the plain panel; the largest gain at full strength.
    let plain = crate::market_tile::background_pnl(None, 100.0);
    assert_ne!(
        crate::market_tile::background_pnl(Some(100.0), 100.0),
        plain
    );
    assert_eq!(crate::market_tile::background_pnl(Some(5.0), 0.0), plain);
}

#[gpui_kit::test]
fn live_orders_say_what_happens_if_exec_stops(cx: &mut TestAppContext) {
    // The desk's limit order and its stop, and an order placed at the venue.
    let (mut outside, _) = limit(3, "BTC");
    outside.client_id = None;
    let (rows, own): (Vec<_>, Vec<_>) = [limit(1, "BTC"), stop(2, "BTC")].into_iter().unzip();
    let mut rows = rows;
    rows.push(outside);
    let (_window, book, _staged, _dir) = super::book_orders::open_listing(
        cx,
        rows,
        serde_json::from_value(serde_json::Value::Array(own)).unwrap(),
    );
    let stops = cx.update(|cx| book.read(cx).column(Tab::Orders, 8, cx));
    assert_eq!(stops, ["cancelled", "keeps resting", "keeps resting"]);
}

#[gpui_kit::test]
fn the_ticket_marks_each_account_real_says_how_it_sends_and_reviews_in_dollars(
    cx: &mut TestAppContext,
) {
    let (window, _desk, book, _dir) = open_with(cx, two_venues());
    open_ticket(cx, window, &book, "hyperliquid", "BTC");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let first = window.find(("ticket-account", 0usize));
        assert_eq!(first.label(), Some("acct, real account"));
        assert!(window.try_find("ticket-sent-through").is_some());
    })
    .unwrap();
    assert_eq!(
        crate::portfolio::ticket::review_label("Buy", Decimal::from(10_000), "BTC"),
        "Review: Buy $10,000 BTC"
    );
    let _ = book;
}

#[gpui_kit::test]
fn each_tile_names_its_venue(cx: &mut TestAppContext) {
    let (snapshot, _) = read(&["BTC"]);
    let (window, _desk, markets, _dir) = open_on_markets(cx, &["BTC"]);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| view.set_snapshot(snapshot.clone(), cx));
        window.render_frame(cx);
        assert_eq!(
            window.find(("tile-venue", 0usize)).label(),
            Some("Hyperliquid")
        );
        let name = window.find(("tile", 0usize)).label().unwrap().to_string();
        assert!(name.contains(", Hyperliquid, "), "{name}");
        // The tile states the 24-hour PnL, not the longer windows.
        assert!(window.try_find(("tile-30d", 0usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_chart_draws_the_take_profit_and_the_stop_loss_apart_and_names_its_source(
    _cx: &mut TestAppContext,
) {
    // An environment's open orders state the venue's kind: a reduce-only
    // trigger is a take-profit or a stop-loss by it.
    let (stop, _) = stop(2, "BTC");
    let (mut tp, _) = super::book_orders::stop(3, "BTC");
    tp.kind = "Take Profit Market".into();
    tp.trigger_px = Some(Decimal::from(105_000));
    let (limit, _) = limit(1, "BTC");
    let levels = crate::markets::order_levels(&[limit, stop, tp], &MarketId::new("BTC"));
    let marks: Vec<_> = levels.iter().map(|l| l.mark()).collect();
    assert_eq!(marks, [None, Some("SL"), Some("TP")]);

    // The source line: the venue, through galata-markets, and the age;
    // stale is said as stale.
    let mut t = tile("BTC", AssetClass::Crypto);
    t.age_secs = Some(2);
    assert_eq!(
        crate::markets::chart::source_words(&MarketId::new("BTC"), Some(&t)),
        (
            "Hyperliquid \u{00B7} through galata-markets, 2 s ago".to_string(),
            false
        )
    );
    t.stale_secs = Some(180);
    assert_eq!(
        crate::markets::chart::source_words(&MarketId::new("BTC"), Some(&t)),
        (
            "Hyperliquid \u{00B7} through galata-markets, stale: 3 min ago".to_string(),
            true
        )
    );
}

#[gpui_kit::test]
fn live_orders_and_trade_history_sit_under_the_chart(cx: &mut TestAppContext) {
    use crate::markets::blotter::BlotterTab;
    use galata_desk_core::placed::PlacedBy;
    let fill = |at: i64, by: PlacedBy| galata_desk_core::records::Trade {
        account: galata_desk_core::model::AccountRef::new("hyperliquid", "acct"),
        at_micros: at,
        market: "BTC".into(),
        buy: Some(true),
        direction: None,
        price: Decimal::from(100),
        size: Decimal::ONE,
        value: Decimal::from(100),
        fee: None,
        fee_token: None,
        closed_pnl: None,
        taker: None,
        order_id: "1".into(),
        trade_id: "t".into(),
        placed_by: by,
        protective: false,
    };
    let (snapshot, _) = read(&["BTC", "ETH"]);
    let (window, desk, markets, _dir) = open_on_markets(cx, &["BTC", "ETH"]);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(snapshot.clone(), cx);
            view.set_trades(
                vec![
                    fill(1_000, PlacedBy::Client("desk".into())),
                    fill(2_000, PlacedBy::Unknown),
                ],
                cx,
            );
        });
        window.render_frame(cx);
        assert!(window.try_find("markets-grid").is_some());
    })
    .unwrap();
    let grid = cx.update(|cx| markets.read(cx).grid());
    // It opens on Live orders and All markets.
    cx.update(|cx| {
        assert_eq!(grid.read(cx).shown_tab(), BlotterTab::Orders);
        assert!(!grid.read(cx).this_market());
    });
    // Trade history: newest first, who placed each, unknown where not stated.
    cx.update(|cx| grid.update(cx, |g, cx| g.set_tab(BlotterTab::Trades, cx)));
    let placed = cx.update(|cx| grid.read(cx).column(BlotterTab::Trades, 8, cx));
    assert_eq!(placed, ["unknown", "By hand (desk)"]);
    // This market: the selected market's rows only.
    cx.update(|cx| grid.update(cx, |g, cx| g.set_this_market(true, cx)));
    assert!(cx.update(|cx| grid.read(cx).filter().is_some()));
    // Open full history shows History.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("blotter-full-history", cx);
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(
        cx.update(|cx| desk.read(cx).room()),
        Some(crate::desk::Room::History)
    );
}
