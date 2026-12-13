//! The window, driven by real clicks in a headless window.
//!
//! The venue is pointed at a closed local port, so nothing here touches the
//! network: these tests are about what the controls do, not what they show.

use std::sync::Arc;

use galata_desk_core::store::Store;
use gpui_kit::test::{TestEventExt, TestQueryExt, TestWindowExt};
use gpui_kit::{
    AppContext, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowHandle, WindowOptions,
    base::Root, px, size,
};

use std::sync::Arc as StdArc;

use galata_desk_core::market::MarketId;
use galata_desk_core::market::feed::{Listed, Listing, MarketSnapshot, Tile};
use galata_desk_core::market::watchlist::Watchlist;
use galata_desk_core::model::{MarginMode, Side};
use galata_desk_core::model::{OrderRow, PositionRow};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::trade::assets::Asset;
use galata_desk_core::trade::rules::Tpsl;

use crate::Core;
use crate::desk::Desk;
use crate::market_position;
use crate::markets::Markets;
use crate::portfolio::Portfolio;

/// The window's size unless a test says otherwise.
fn default_size() -> gpui_kit::Size<gpui_kit::Pixels> {
    size(
        px(crate::DEFAULT_WINDOW_WIDTH),
        px(crate::DEFAULT_WINDOW_HEIGHT),
    )
}

fn open_sized(
    cx: &mut TestAppContext,
    window_size: gpui_kit::Size<gpui_kit::Pixels>,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    open_prepared(cx, tempfile::tempdir().unwrap(), window_size)
}

/// The same, on a directory the test has prepared.
fn open_prepared(
    cx: &mut TestAppContext,
    dir: tempfile::TempDir,
    window_size: gpui_kit::Size<gpui_kit::Pixels>,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let (window, desk) = open_at(cx, dir.path(), window_size);
    environment::list(cx, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("environment-0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    (window, desk, dir)
}

/// Open the app on a directory the test has prepared, as `main` does: on
/// the choosing screen, with no section until an environment is opened.
/// Tests never touch the real keychain: this one is empty.
fn open_at(
    cx: &mut TestAppContext,
    dir: &std::path::Path,
    window_size: gpui_kit::Size<gpui_kit::Pixels>,
) -> (WindowHandle<Root>, Entity<Desk>) {
    open_at_with(
        cx,
        dir,
        window_size,
        &galata_desk_core::secrets::MemorySecrets::default(),
    )
}

/// The same, with `keychain` standing in for the system's.
fn open_at_with(
    cx: &mut TestAppContext,
    dir: &std::path::Path,
    window_size: gpui_kit::Size<gpui_kit::Pixels>,
    keychain: &dyn galata_desk_core::secrets::Secrets,
) -> (WindowHandle<Root>, Entity<Desk>) {
    let store = Store::at(dir);
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    let (window, desk) = cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::install(cx);
        // The workspace's panels can be rebuilt from a saved layout.
        crate::markets::dock::register(cx);
        cx.set_global(Core::start(Arc::new(runtime), store, keychain));
        let (window, desk) = gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds {
                    origin: Point::default(),
                    size: window_size,
                })),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| Desk::with_environments(window, cx)),
        )
        .unwrap();
        (window.downcast::<Root>().unwrap(), desk)
    });
    (window, desk)
}

// ---- Shared helpers --------------------------------------------------------

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

fn click(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) {
    cx.update_window(window.into(), |_, window, cx| window.click(id, cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
}

/// A resting limit order.
fn a_limit(oid: u64, market: &str, side: Side, size: &str, price: &str) -> OrderRow {
    OrderRow {
        client_id: None,
        account: None,
        placed_ms: 1_794_900_000_000 + oid,
        market: market.into(),
        dex: String::new(),
        kind: "Limit".into(),
        side,
        remaining: size.parse().unwrap(),
        original: size.parse().unwrap(),
        price: price.parse().unwrap(),
        reduce_only: false,
        trigger: None,
        oid,
        tif: Some("Gtc".into()),
        amendable: true,
        asset: None,
        trigger_px: None,
        tpsl: None,
    }
}

/// Open the development environment on files a test has prepared.
fn reopen(
    cx: &mut TestAppContext,
    dir: &std::path::Path,
    window_size: gpui_kit::Size<gpui_kit::Pixels>,
) -> (WindowHandle<Root>, Entity<Desk>) {
    let (window, desk) = open_at(cx, dir, window_size);
    environment::list(cx, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // Development, chosen last time and trading no real account, may
        // have opened by itself.
        if window.try_find("environment-0").is_some() {
            window.click("environment-0", cx);
        }
    })
    .unwrap();
    cx.run_until_parked();
    (window, desk)
}

fn short(market: &str, dex: &str, value: i64) -> PositionRow {
    PositionRow {
        asset: None,
        size: -Decimal::ONE,
        ..position(market, dex, value)
    }
}

// ---- The Markets section -------------------------------------------------

fn watchlist(coins: &[&str]) -> Watchlist {
    Watchlist::from_markets(coins.iter().map(|c| MarketId::new(*c)))
}

/// Open the development environment with, optionally, a watchlist saved.
fn open_with(
    cx: &mut TestAppContext,
    list: Option<&[&str]>,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    if let Some(coins) = list {
        Store::at(dir.path())
            .save_watchlist(&watchlist(coins))
            .unwrap();
    }
    open_prepared(
        cx,
        dir,
        size(
            px(crate::DEFAULT_WINDOW_WIDTH),
            px(crate::DEFAULT_WINDOW_HEIGHT),
        ),
    )
}

/// Choose a period from the Markets period menu, by its name there.
fn choose_period(window: &mut gpui_kit::Window, name: &str, cx: &mut gpui_kit::App) {
    window.click("mperiod", cx);
    window.render_frame(cx);
    // The menu floats outside any element with an id: click where its item is.
    let item = window.find_by_label(name).bounds().center();
    window.pointer_move(item, None, cx);
    window.pointer_down(item, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(item, gpui_kit::MouseButton::Left, cx);
    window.render_frame(cx);
}

/// Click Markets in the section switch and return the view.
fn go_to_markets(
    window: WindowHandle<Root>,
    desk: &Entity<Desk>,
    cx: &mut TestAppContext,
) -> Entity<Markets> {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        desk.update(cx, |desk, cx| {
            desk.show_room(crate::desk::Room::Markets, cx)
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        desk.read(cx).markets_view().expect("Markets was opened")
    })
    .unwrap()
}

fn position(market: &str, dex: &str, value: i64) -> PositionRow {
    PositionRow {
        account: None,
        asset: None,
        market: market.into(),
        dex: dex.into(),
        leverage: 10,
        mode: MarginMode::Cross,
        size: Decimal::ONE,
        value: Decimal::from(value),
        entry: Decimal::ONE,
        mark: None,
        pnl: Decimal::ZERO,
        roe: Decimal::ZERO,
        liquidation: None,
        margin: Decimal::ZERO,
        funding: Decimal::ZERO,
        option: None,
    }
}

/// What the feed would report for these markets, with this list of markets
/// on offer.
fn snapshot(watched: &[&str], listed: &[&str]) -> MarketSnapshot {
    MarketSnapshot {
        tiles: watched
            .iter()
            .map(|coin| Tile {
                class: Default::default(),
                stale_secs: None,
                market: MarketId::new(*coin),
                live: None,
                stats: None,
                max_leverage: Some(10),
                unavailable: false,
            })
            .collect(),
        listing: Listing::Ready(StdArc::new(
            listed
                .iter()
                .map(|coin| Listed {
                    market: MarketId::new(*coin),
                    max_leverage: 10,
                })
                .collect(),
        )),
        ..MarketSnapshot::default()
    }
}

#[gpui_kit::test]
fn the_period_and_colour_controls_each_select(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC"]));
    let markets = go_to_markets(window, &desk, cx);
    for (name, period) in [
        ("3 minutes", "3m"),
        ("5 minutes", "5m"),
        ("15 minutes", "15m"),
        ("30 minutes", "30m"),
        ("1 hour", "1H"),
        ("24 hours", "24H"),
        ("7 days", "7D"),
    ] {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            choose_period(window, name, cx);
            assert!(
                markets
                    .read(cx)
                    .selections(cx)
                    .starts_with(&format!("period={period} ")),
                "{name}"
            );
        })
        .unwrap();
        // The menu closes on its own turn.
        cx.run_until_parked();
    }
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        for (ix, colour) in ["Change", "Volatility", "Funding"].iter().enumerate() {
            window.within("colour").click(ix, cx);
            assert!(
                markets
                    .read(cx)
                    .selections(cx)
                    .ends_with(&format!("colour={colour}"))
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn clicking_a_tile_selects_its_market_and_pointing_does_not(cx: &mut TestAppContext) {
    let (window, desk, dir) = open_with(cx, Some(&["BTC", "ETH", "SOL"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        // The first market is selected until another is chosen.
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("BTC"));
        assert!(window.try_find("market-panel").is_some());

        // Pointing at tiles changes nothing but which one offers Remove.
        window.hover(("tile", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).hovered_market(cx).as_deref(), Some("ETH"));
        window.hover(("tile", 2usize), cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("BTC"));

        // A click selects.
        window.click(("tile", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("ETH"));

        // Clicking the selected tile leaves it selected.
        window.click(("tile", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("ETH"));
    })
    .unwrap();
    // Remembered at once, with the list unchanged.
    let stored = Store::at(dir.path()).watchlist().unwrap();
    assert_eq!(stored.selected(), Some(&MarketId::new("ETH")));
    assert_eq!(stored.markets().len(), 3);
}

#[gpui_kit::test]
fn enter_or_space_on_a_focused_tile_selects_it(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH", "SOL"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        // Focus alone does not select.
        markets.update(cx, |view, cx| view.focus_market("ETH", window, cx));
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("BTC"));
        window.press("enter", cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("ETH"));

        markets.update(cx, |view, cx| view.focus_market("SOL", window, cx));
        window.render_frame(cx);
        window.press("space", cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("SOL"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_selection_is_restored_at_start(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let mut list = watchlist(&["BTC", "ETH", "SOL"]);
    list.select(&MarketId::new("SOL"));
    Store::at(dir.path()).save_watchlist(&list).unwrap();
    let (window, desk, _dir) = open_prepared(cx, dir, default_size());
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("SOL"));
    })
    .unwrap();
}

#[gpui_kit::test]
fn with_nothing_watched_there_is_no_panel(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&[]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(markets.read(cx).selected_market(cx), None);
        assert!(window.try_find("market-panel").is_none());
        assert!(window.try_find("add-first").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_remembered_watchlist_is_shown_as_it_was_left(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["SOL", "xyz:NVDA", "BTC"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        // Even when the account holds other things.
        let portfolio = desk.read(cx).environment_account();
        portfolio.update(cx, |view, cx| {
            view.set_positions(vec![position("ETH", "", 1)], cx)
        });
        window.render_frame(cx);
        assert_eq!(markets.read(cx).watched(cx), ["SOL", "xyz:NVDA", "BTC"]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_panel_is_detail_then_chart_then_position_and_the_detail_has_no_account_figures(
    cx: &mut TestAppContext,
) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(charted("BTC", &["BTC", "ETH"], 40), cx)
        });
        give_account(&desk, Some(vec![position("BTC", "", 61_619)]), None, cx);
        markets.update(cx, |view, cx| view.focus_market("BTC", window, cx));
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);

        let detail = window.find("market-detail").bounds();
        let plot = window.find("chart-plot").bounds();
        let axis = window.find("chart-price-axis").bounds();
        let column = window.find("position-panel").bounds();
        assert!(detail.right() <= plot.left(), "{detail:?} {plot:?}");
        assert!(axis.right() <= column.left(), "{axis:?} {column:?}");

        // The size is the position panel's, not the detail's.
        let size = window.find("position-size").bounds();
        assert!(column.contains(&size.center()), "{size:?} {column:?}");
        assert!(!detail.contains(&size.center()));
        let model = markets.read(cx).position_panel(cx).unwrap();
        let market_position::Holding::Held(held) = model.holding else {
            panic!("BTC is held")
        };
        assert_eq!(held.size, "+1 BTC");
    })
    .unwrap();
}

#[gpui_kit::test]
fn at_the_smallest_window_the_three_columns_and_the_axes_all_show(cx: &mut TestAppContext) {
    let smallest = size(px(crate::MIN_WINDOW_WIDTH), px(crate::MIN_WINDOW_HEIGHT));
    let dir = tempfile::tempdir().unwrap();
    let coins = ["BTC", "ETH", "SOL", "HYPE", "DOGE"];
    Store::at(dir.path())
        .save_watchlist(&watchlist(&coins))
        .unwrap();
    let (window, desk, _dir) = open_prepared(cx, dir, smallest);
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        let mut snapshot = charted("BTC", &coins, 40);
        snapshot.tiles = priced_snapshot(&coins).tiles;
        markets.update(cx, |view, cx| view.set_snapshot(snapshot, cx));
        give_account(&desk, Some(vec![position("BTC", "", 1_000)]), None, cx);
        markets.update(cx, |view, cx| view.focus_market("BTC", window, cx));
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);

        let panel = window.find("market-panel").bounds();
        let detail = window.find("market-detail").bounds();
        let plot = window.find("chart-plot").bounds();
        let axis = window.find("chart-price-axis").bounds();
        let times = window.find("chart-time-axis").bounds();
        let column = window.find("position-panel").bounds();
        let width = px(crate::MIN_WINDOW_WIDTH);
        assert!(column.right() <= width && column.right() <= panel.right());
        assert!(detail.left() >= panel.left());
        assert!(
            axis.right() <= column.left(),
            "the price axis is cut: {axis:?} {column:?}"
        );
        assert!(
            times.bottom() <= panel.bottom(),
            "the time axis is cut: {times:?} {panel:?}"
        );
        assert!(
            plot.size.width >= px(300.),
            "the chart is too narrow: {plot:?}"
        );
        let tiles = window.find("tiles").bounds();
        let first = window.find(("tile", 0usize)).bounds();
        assert!(first.bottom() <= tiles.bottom(), "no whole row of tiles");
    })
    .unwrap();
}

// ---- Tiles coloured by their move ------------------------------------------

/// A snapshot whose tiles have a change over the period, in watchlist order.
fn moving(changes: &[(&str, f64)]) -> MarketSnapshot {
    use galata_desk_core::market::candles::Stats;
    let coins: Vec<&str> = changes.iter().map(|(coin, _)| *coin).collect();
    let mut snapshot = snapshot(&coins, &coins);
    for (tile, (_, change)) in snapshot.tiles.iter_mut().zip(changes) {
        tile.stats = Some(Stats {
            start: Decimal::ONE,
            change: *change,
            low: Decimal::ONE,
            high: Decimal::ONE,
            marker: 0.5,
            volatility: Some(1.0),
            mean: None,
            sd: None,
        });
    }
    snapshot
}

/// Choose an order from the Markets sort menu, by its name there.
fn choose_sort(window: &mut gpui_kit::Window, name: &str, cx: &mut gpui_kit::App) {
    window.click("msort", cx);
    window.render_frame(cx);
    let item = window.find_by_label(name).bounds().center();
    window.pointer_move(item, None, cx);
    window.pointer_down(item, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(item, gpui_kit::MouseButton::Left, cx);
    window.render_frame(cx);
}

#[gpui_kit::test]
fn sorting_reorders_the_tiles_and_leaves_the_watchlist_and_selection_alone(
    cx: &mut TestAppContext,
) {
    let (window, desk, dir) = open_with(cx, Some(&["BTC", "SOL", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(moving(&[("BTC", -0.7), ("SOL", 1.3), ("ETH", 0.2)]), cx)
        });
        window.render_frame(cx);
        // The section opens in watchlist order.
        assert_eq!(markets.read(cx).drawn(cx), ["BTC", "SOL", "ETH"]);

        choose_sort(window, "Change, gainers first", cx);
        assert_eq!(markets.read(cx).drawn(cx), ["SOL", "ETH", "BTC"]);
        // Only the drawing order changed.
        assert_eq!(markets.read(cx).watched(cx), ["BTC", "SOL", "ETH"]);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("BTC"));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // A tile keeps its identity wherever it is drawn: this is ETH's.
        window.click(("tile", 2usize), cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("ETH"));
        choose_sort(window, "Change, losers first", cx);
        assert_eq!(markets.read(cx).drawn(cx), ["BTC", "ETH", "SOL"]);
    })
    .unwrap();
    let stored = Store::at(dir.path()).watchlist().unwrap();
    let stored: Vec<String> = stored.markets().iter().map(|m| m.to_string()).collect();
    assert_eq!(stored, ["BTC", "SOL", "ETH"]);
}

#[gpui_kit::test]
fn a_sorted_order_settles_instead_of_following_every_tick(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "SOL", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(moving(&[("BTC", -0.7), ("SOL", 1.3), ("ETH", 0.2)]), cx)
        });
        window.render_frame(cx);
        choose_sort(window, "Change, gainers first", cx);
        assert_eq!(markets.read(cx).drawn(cx), ["SOL", "ETH", "BTC"]);

        // BTC overtakes: within the interval the tiles stay where they are.
        markets.update(cx, |view, cx| {
            view.set_snapshot(moving(&[("BTC", 2.0), ("SOL", 1.3), ("ETH", 0.2)]), cx)
        });
        window.render_frame(cx);
        assert_eq!(markets.read(cx).drawn(cx), ["SOL", "ETH", "BTC"]);

        // Once the interval has passed, the order catches up.
        markets.update(cx, |view, cx| {
            view.age_order(cx);
            cx.notify();
        });
        window.render_frame(cx);
        assert_eq!(markets.read(cx).drawn(cx), ["BTC", "SOL", "ETH"]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn changing_the_period_reorders_at_once(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "SOL"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(moving(&[("BTC", -0.7), ("SOL", 1.3)]), cx)
        });
        window.render_frame(cx);
        choose_sort(window, "Change, gainers first", cx);
        assert_eq!(markets.read(cx).drawn(cx), ["SOL", "BTC"]);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // The new period's figures arrive with the change of period.
        markets.update(cx, |view, cx| {
            view.set_snapshot(moving(&[("BTC", 3.0), ("SOL", 1.3)]), cx)
        });
        choose_period(window, "7 days", cx);
        assert_eq!(markets.read(cx).drawn(cx), ["BTC", "SOL"]);
    })
    .unwrap();
}

// ---- Settings -------------------------------------------------------------

// ---- The chart: loading, failed, and the account's fills -------------------

use galata_desk_core::market::candles::Candle;
use galata_desk_core::market::feed::Chart;
use galata_desk_core::market::fills::{Fill, FillSide, Fills};
use galata_desk_core::market::{Interval, MarketPeriod};

const CANDLE_T0: u64 = 1_794_900_000_000;

/// A snapshot with a chart of `count` 15-minute candles for `coin`.
fn charted(coin: &str, watched: &[&str], count: u64) -> MarketSnapshot {
    let mut snapshot = snapshot(watched, watched);
    snapshot.chart = Some(Chart {
        market: MarketId::new(coin),
        interval: Interval::M15,
        candles: (0..count)
            .map(|i| Candle {
                open_ms: CANDLE_T0 + i * Interval::M15.millis(),
                open: Decimal::from(100 + i),
                high: Decimal::from(102 + i),
                low: Decimal::from(99 + i),
                close: Decimal::from(101 + i),
            })
            .collect(),
    });
    snapshot
}

fn a_fill(coin: &str, side: FillSide, candle: u64) -> Fill {
    Fill {
        coin: coin.into(),
        side,
        price: Decimal::from(100),
        size: Decimal::ONE,
        time_ms: CANDLE_T0 + candle * Interval::M15.millis() + 1,
        realised: Decimal::ZERO,
        fee: Decimal::ZERO,
        id: candle,
        ..Fill::blank()
    }
}

#[gpui_kit::test]
fn the_chart_area_shows_loading_then_failed_then_the_chart(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(MarketPeriod::default().interval(), Interval::M15);
        // No chart yet and no failure: loading, and it says what.
        markets.update(cx, |view, cx| {
            view.set_snapshot(snapshot(&["BTC", "ETH"], &["BTC", "ETH"]), cx)
        });
        window.render_frame(cx);
        assert_eq!(markets.read(cx).drawn_chart(cx).0, "loading");
        assert!(window.try_find("chart-loading").is_some());
        assert!(window.try_find("chart-failed").is_none());

        // With reduced motion asked for, the placeholders hold still and the
        // text still says what is loading.
        cx.set_reduce_motion(true);
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        assert_eq!(markets.read(cx).drawn_chart(cx).0, "loading");
        assert!(window.try_find("chart-loading-still").is_some());
        assert!(window.try_find("chart-loading").is_none());
        cx.set_reduce_motion(false);

        // The load failed: the chart area says so.
        let mut failed = snapshot(&["BTC", "ETH"], &["BTC", "ETH"]);
        failed.chart_failed = true;
        markets.update(cx, |view, cx| view.set_snapshot(failed, cx));
        window.render_frame(cx);
        assert_eq!(markets.read(cx).drawn_chart(cx).0, "failed");
        assert!(window.try_find("chart-failed").is_some());
        assert!(window.try_find("chart-loading").is_none());

        // A later attempt succeeds: the chart, and no message.
        markets.update(cx, |view, cx| {
            view.set_snapshot(charted("BTC", &["BTC", "ETH"], 40), cx)
        });
        window.render_frame(cx);
        assert_eq!(markets.read(cx).drawn_chart(cx).0, "chart");
        assert!(window.try_find("chart-failed").is_none());
        assert!(window.try_find("chart-loading").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_accounts_fills_are_marked_on_the_selected_markets_chart(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(charted("BTC", &["BTC", "ETH"], 40), cx)
        });
        window.render_frame(cx);
        // Until fills arrive the chart is drawn without marks.
        assert_eq!(markets.read(cx).drawn_chart(cx), ("chart", 0, 0, None));

        let portfolio = desk.read(cx).environment_account();
        portfolio.update(cx, |view, cx| {
            view.set_fills(
                Fills::new(vec![
                    // Two buys in candle 5 are one mark; a sell there is another.
                    a_fill("BTC", FillSide::Bought, 5),
                    a_fill("BTC", FillSide::Bought, 5),
                    a_fill("BTC", FillSide::Sold, 5),
                    a_fill("BTC", FillSide::Sold, 20),
                    // Another market's fills are not this chart's.
                    a_fill("ETH", FillSide::Bought, 7),
                ]),
                cx,
            )
        });
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        assert_eq!(markets.read(cx).drawn_chart(cx), ("chart", 1, 2, None));
        assert!(window.try_find(("fill-b", 5usize)).is_some());
        assert!(window.try_find(("fill-s", 5usize)).is_some());
        assert!(window.try_find(("fill-s", 20usize)).is_some());
        assert!(window.try_find(("fill-b", 7usize)).is_none());
        // Few fills: the venue did not cut them short, so nothing is said.
        assert!(window.try_find("trades-since").is_none());

        // The other market's chart shows its own fill and none of BTC's.
        markets.update(cx, |view, cx| {
            view.set_snapshot(charted("ETH", &["BTC", "ETH"], 40), cx)
        });
        window.click(("tile", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("ETH"));
        assert_eq!(markets.read(cx).drawn_chart(cx), ("chart", 1, 0, None));
        assert!(window.try_find(("fill-b", 7usize)).is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_chart_says_from_when_trades_are_shown_only_when_the_venue_cut_them_short(
    cx: &mut TestAppContext,
) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(charted("BTC", &["BTC"], 40), cx)
        });
        let portfolio = desk.read(cx).environment_account();
        // As many fills as the venue gives at once, the earliest in candle 30.
        let mut rows = vec![a_fill("ETH", FillSide::Bought, 30); 1999];
        rows.push(a_fill("BTC", FillSide::Sold, 35));
        portfolio.update(cx, |view, cx| view.set_fills(Fills::new(rows), cx));
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        let (state, bought, sold, since) = markets.read(cx).drawn_chart(cx);
        assert_eq!((state, bought, sold), ("chart", 0, 1));
        assert_eq!(since, Some(CANDLE_T0 + 30 * Interval::M15.millis() + 1));
        assert!(window.try_find("trades-since").is_some());
    })
    .unwrap();
}

// ---- Tiles: the range bar, position and PNL --------------------------------

/// What the figure with this id reads, in the last frame: its accessible
/// label, which is the text it shows. `None` while a placeholder stands in.
fn text_at(window: &gpui_kit::Window, id: impl Into<gpui_kit::ElementId>) -> Option<String> {
    window
        .try_find(id)
        .and_then(|e| e.label().map(str::to_string))
}

/// A tile with a live price and a period's statistics: a range of 100 to
/// 110, averaging 105 with a spread of 2.
fn priced(coin: &str, last: &str, funding: &str) -> Tile {
    use galata_desk_core::market::candles::Stats;
    use galata_desk_core::market::feed::Live;
    let px: Decimal = last.parse().unwrap();
    Tile {
        class: Default::default(),
        stale_secs: None,
        market: MarketId::new(coin),
        live: Some(Live {
            last: px,
            mark: px,
            oracle: Some(px),
            premium: None,
            funding: Some(funding.parse().unwrap()),
            volume_usd: Some(Decimal::ZERO),
            open_interest_usd: Some(Decimal::ZERO),
        }),
        stats: Some(Stats {
            start: Decimal::from(100),
            change: -0.027,
            low: Decimal::from(100),
            high: Decimal::from(110),
            marker: 0.0,
            volatility: Some(0.012),
            mean: Some(105.0),
            sd: Some(2.0),
        }),
        max_leverage: Some(10),
        unavailable: false,
    }
}

fn priced_snapshot(coins: &[&str]) -> MarketSnapshot {
    let mut snapshot = snapshot(coins, coins);
    snapshot.tiles = coins.iter().map(|c| priced(c, "100", "0.000008")).collect();
    snapshot
}

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

/// A fill `days` ago that realised `realised` and paid `fee`.
fn pnl_fill(coin: &str, days: u64, realised: &str, fee: &str, id: u64) -> Fill {
    Fill {
        coin: coin.into(),
        side: FillSide::Sold,
        price: Decimal::ONE,
        size: Decimal::ONE,
        time_ms: now_ms() - days * DAY_MS,
        realised: realised.parse().unwrap(),
        fee: fee.parse().unwrap(),
        id,
        ..Fill::blank()
    }
}

fn walked(rows: Vec<Fill>) -> Fills {
    Fills {
        rows,
        capped: false,
        walked: true,
    }
}

fn give_account(
    desk: &Entity<Desk>,
    positions: Option<Vec<PositionRow>>,
    fills: Option<Fills>,
    cx: &mut gpui_kit::App,
) {
    let portfolio = desk.read(cx).environment_account();
    portfolio.update(cx, |view, cx| {
        if let Some(positions) = positions {
            view.set_positions(positions, cx);
        }
        if let Some(fills) = fills {
            view.set_fills(fills, cx);
        }
    });
}

#[gpui_kit::test]
fn a_tile_shows_the_position_and_pnl_for_long_short_closed_and_untraded_markets(
    cx: &mut TestAppContext,
) {
    let coins = ["BTC", "xyz:NVDA", "DOGE", "xyz:GOLD"];
    let (window, desk, _dir) = open_with(cx, Some(&coins));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(priced_snapshot(&coins), cx)
        });
        give_account(
            &desk,
            Some(vec![
                PositionRow {
                    asset: None,
                    pnl: Decimal::from(-2698),
                    ..position("BTC", "", 412_300)
                },
                short("NVDA", "xyz", 18_700),
            ]),
            Some(walked(vec![
                pnl_fill("BTC", 3, "700", "25", 1),
                pnl_fill("BTC", 10, "500", "15", 2),
                // DOGE was closed 40 days ago; nothing since.
                pnl_fill("DOGE", 40, "-2180", "10", 3),
            ])),
            cx,
        );
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);

        // Long BTC: the value with a plus, and 1,200 realised less 40 in
        // fees, plus the open position's -2,698.
        assert_eq!(
            text_at(window, ("tile-pos", 0usize)).as_deref(),
            Some("+$412k")
        );
        assert_eq!(
            text_at(window, ("tile-30d", 0usize)).as_deref(),
            Some("-$1,538")
        );
        // Short NVDA: the value with a minus; no trades, no unrealised PNL.
        assert_eq!(
            text_at(window, ("tile-pos", 1usize)).as_deref(),
            Some("-$19k")
        );
        assert_eq!(text_at(window, ("tile-30d", 1usize)).as_deref(), Some("$0"));
        // DOGE: no position and nothing in 30 days, but the year still counts.
        assert_eq!(
            text_at(window, ("tile-pos", 2usize)).as_deref(),
            Some("\u{2014}")
        );
        assert_eq!(
            text_at(window, ("tile-30d", 2usize)).as_deref(),
            Some("\u{2014}")
        );
        assert_eq!(
            text_at(window, ("tile-all", 2usize)).as_deref(),
            Some("-$2,190")
        );
        // GOLD was never traded: dashes throughout.
        for id in ["tile-pos", "tile-30d", "tile-ytd", "tile-all"] {
            assert_eq!(
                text_at(window, (id, 3usize)).as_deref(),
                Some("\u{2014}"),
                "{id}"
            );
        }
        // Volatility is beside the price, and every tile is the same height.
        assert_eq!(
            text_at(window, ("tile-vol", 0usize)).as_deref(),
            Some("1.2%")
        );
        let heights: Vec<_> = (0..4usize)
            .map(|ix| window.find(("tile", ix)).bounds().size.height)
            .collect();
        assert!(heights.windows(2).all(|w| w[0] == w[1]), "{heights:?}");
    })
    .unwrap();
}

#[gpui_kit::test]
fn sorted_by_funding_the_tile_shows_the_rate_beside_the_price(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(priced_snapshot(&["BTC"]), cx)
        });
        window.render_frame(cx);
        choose_sort(
            window,
            galata_desk_core::market::sort::SortBy::Funding.words(),
            cx,
        );
        assert_eq!(
            text_at(window, ("tile-vol", 0usize)).as_deref(),
            Some("+0.0008%")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_bar_shows_how_far_the_price_is_from_its_average(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        let mut snapshot = priced_snapshot(&["BTC", "ETH"]);
        // ETH at its average; BTC at the low, 2.5 deviations below.
        snapshot.tiles[1] = priced("ETH", "105", "0");
        markets.update(cx, |view, cx| view.set_snapshot(snapshot, cx));
        window.render_frame(cx);
        assert_eq!(
            text_at(window, ("tile-sigma", 0usize)).as_deref(),
            Some("-2.5\u{3c3}")
        );
        assert_eq!(
            text_at(window, ("tile-sigma", 1usize)).as_deref(),
            Some("0.0\u{3c3}")
        );
        // A period with too few closes has a bar but no figure.
        let mut snapshot = priced_snapshot(&["BTC", "ETH"]);
        if let Some(stats) = snapshot.tiles[0].stats.as_mut() {
            stats.mean = None;
            stats.sd = None;
        }
        markets.update(cx, |view, cx| view.set_snapshot(snapshot, cx));
        window.render_frame(cx);
        assert!(window.try_find(("tile-bar", 0usize)).is_some());
        assert!(window.try_find(("tile-sigma", 0usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn position_and_pnl_wait_for_the_account_and_never_show_zeros(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        // History still loading: no bar yet.
        markets.update(cx, |view, cx| {
            view.set_snapshot(snapshot(&["BTC"], &["BTC"]), cx)
        });
        window.render_frame(cx);
        assert!(window.try_find(("tile-bar", 0usize)).is_none());

        markets.update(cx, |view, cx| {
            view.set_snapshot(priced_snapshot(&["BTC"]), cx)
        });
        window.render_frame(cx);
        assert!(window.try_find(("tile-bar", 0usize)).is_some());
        // Nothing from the account yet: placeholders, not zeros or dashes.
        for id in ["tile-pos", "tile-30d", "tile-ytd", "tile-all"] {
            assert_eq!(text_at(window, (id, 0usize)), None, "{id}");
        }

        // Positions, and only the latest fills: the PNL still waits.
        give_account(
            &desk,
            Some(vec![position("BTC", "", 5_000)]),
            Some(Fills {
                walked: false,
                ..walked(vec![pnl_fill("BTC", 1, "10", "0", 1)])
            }),
            cx,
        );
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        assert_eq!(
            text_at(window, ("tile-pos", 0usize)).as_deref(),
            Some("+$5.0k")
        );
        assert_eq!(text_at(window, ("tile-30d", 0usize)), None);

        // The walk is done: the PNL shows.
        give_account(
            &desk,
            None,
            Some(walked(vec![pnl_fill("BTC", 1, "10", "0", 1)])),
            cx,
        );
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        assert_eq!(
            text_at(window, ("tile-30d", 0usize)).as_deref(),
            Some("+$10")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_legend_says_when_pnl_is_partial(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(priced_snapshot(&["BTC"]), cx)
        });
        give_account(
            &desk,
            Some(vec![]),
            Some(walked(vec![pnl_fill("BTC", 400, "100", "0", 1)])),
            cx,
        );
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        // The legend keeps to the colour scale and the held-position dot.
        assert!(window.try_find("legend-bar").is_none());
        assert!(window.try_find("legend-strip").is_none());
        assert!(window.try_find("pnl-since").is_none());
        assert_eq!(
            text_at(window, ("tile-all", 0usize)).as_deref(),
            Some("+$100")
        );

        // The venue held older fills back: all-time is marked, and the
        // section says from when trades count.
        give_account(
            &desk,
            None,
            Some(Fills {
                capped: true,
                ..walked(vec![pnl_fill("BTC", 400, "100", "0", 1)])
            }),
            cx,
        );
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        assert!(window.try_find("pnl-since").is_some());
        assert_eq!(
            text_at(window, ("tile-all", 0usize)).as_deref(),
            Some("+$100*")
        );
        // 30 days lies within the fills held: not marked.
        assert_eq!(
            text_at(window, ("tile-30d", 0usize)).as_deref(),
            Some("\u{2014}")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_screen_reader_hears_the_tiles_figures(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["HYPE"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(priced_snapshot(&["HYPE"]), cx)
        });
        give_account(
            &desk,
            Some(vec![PositionRow {
                asset: None,
                pnl: Decimal::from(-1538),
                ..position("HYPE", "", 57_007)
            }]),
            Some(walked(vec![])),
            cx,
        );
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        assert_eq!(
            window.find(("tile", 0usize)).label(),
            Some(
                "HYPE, Crypto, last 100, -2.70%, -2.5 standard deviations from the period average, \
                 position +$57k, 30-day PNL -$1,538, year-to-date PNL -$1,538, all-time PNL -$1,538"
            )
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn at_the_smallest_window_a_whole_row_of_tiles_shows_below_the_panel(cx: &mut TestAppContext) {
    let smallest = size(px(crate::MIN_WINDOW_WIDTH), px(crate::MIN_WINDOW_HEIGHT));
    let dir = tempfile::tempdir().unwrap();
    let coins = ["BTC", "ETH", "SOL", "HYPE", "xyz:NVDA", "xyz:GOLD", "DOGE"];
    Store::at(dir.path())
        .save_watchlist(&watchlist(&coins))
        .unwrap();
    let (window, desk, _dir) = open_prepared(cx, dir, smallest);
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(priced_snapshot(&coins), cx)
        });
        give_account(
            &desk,
            Some(vec![position("BTC", "", 1_000)]),
            Some(Fills {
                capped: true,
                ..walked(vec![pnl_fill("BTC", 1, "1", "0", 1)])
            }),
            cx,
        );
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        let panel = window.find("market-panel").bounds();
        let tiles = window.find("tiles").bounds();
        let first = window.find(("tile", 0usize)).bounds();
        assert!(panel.bottom() <= tiles.top(), "{panel:?} {tiles:?}");
        assert!(
            first.bottom() <= tiles.bottom(),
            "the first row is cut off: tile {first:?}, room {tiles:?}"
        );
    })
    .unwrap();
}

// ---- What Settings keeps ----

#[gpui_kit::test]
fn settings_keeps_the_quick_sizes_and_asks_for_no_network_key_address_or_token(
    cx: &mut TestAppContext,
) {
    let (window, desk, _dir) = open_sized(cx, size(px(1320.), px(1400.)));
    let settings = open_settings(cx, window, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // The quick sizes, each in its field.
        assert_eq!(
            settings.read(cx).quick_field_texts(cx),
            ["5000", "10000", "25000"]
        );
        assert!(window.try_find("quick-size-add").is_some());
        // The environment's watcher is reached through it: nothing to type.
        assert!(window.try_find("watcher-through-environment").is_some());
        // No field or switch for a network, a key, an address or a token.
        for gone in [
            "testnet",
            "save-key",
            "remove-key",
            "mainnet-trading",
            "save-watcher",
            "test-watcher",
            "remove-watcher",
            "save-markets",
            "remove-markets",
            "wallet-link",
            "wallet-linked",
            "unlink-wallet",
        ] {
            assert!(window.try_find(gone).is_none(), "{gone} is offered");
        }
        for word in ["Testnet", "API key", "Address", "Token"] {
            assert!(
                window.find_all_by_label(word).is_empty(),
                "a `{word}` field is offered"
            );
        }
    })
    .unwrap();
}

// ---- Quick order sizes in Settings ----

use galata_desk_core::store::QuickSizes;

/// A window tall enough to show all of Settings without scrolling.
fn open_tall(cx: &mut TestAppContext) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    open_sized(cx, size(px(1320.), px(1400.)))
}

/// Open Settings and hand back its view.
fn open_settings(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    desk: &Entity<Desk>,
) -> Entity<crate::settings::Settings> {
    click(cx, window, "settings");
    cx.update_window(window.into(), |_, _, cx| {
        desk.read(cx).settings_view().unwrap()
    })
    .unwrap()
}

fn type_quick(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    settings: &Entity<crate::settings::Settings>,
    ix: usize,
    text: &str,
) {
    cx.update_window(window.into(), |_, window, cx| {
        settings.update(cx, |view, cx| view.type_quick(ix, text, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        settings.update(cx, |_, cx| cx.notify());
        window.render_frame(cx)
    })
    .unwrap();
}

fn remove_quick(cx: &mut TestAppContext, window: WindowHandle<Root>, ix: usize) {
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("quick-size-remove", ix), cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
}

fn quick_in_use(cx: &mut TestAppContext) -> Vec<u64> {
    cx.update(|cx| Core::get(cx).quick_sizes.amounts().to_vec())
}

#[gpui_kit::test]
fn quick_sizes_start_at_the_default_and_a_changed_list_is_used_and_saved(cx: &mut TestAppContext) {
    let (window, desk, dir) = open_tall(cx);
    assert_eq!(quick_in_use(cx), [5_000, 10_000, 25_000]);
    let settings = open_settings(cx, window, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(
            settings.read(cx).quick_field_texts(cx),
            ["5000", "10000", "25000"]
        );
        assert_eq!(window.find_all_by_label("Quick size 1").len(), 1);
        assert_eq!(window.find_all_by_label("Remove Quick size 3").len(), 1);
    })
    .unwrap();

    type_quick(cx, window, &settings, 0, "2000");
    type_quick(cx, window, &settings, 1, "20000");
    remove_quick(cx, window, 2);
    assert_eq!(quick_in_use(cx), [2_000, 20_000]);
    let stored = Store::at(dir.path()).settings();
    assert_eq!(stored.quick_sizes.amounts(), [2_000, 20_000]);
    // Nothing else changed: the file holds the quick sizes and no more.
    let text = std::fs::read_to_string(dir.path().join("settings.json")).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"v": 1, "quick_sizes": [2000, 20000], "leftovers_cleaned": true})
    );
}

#[gpui_kit::test]
fn quick_sizes_are_remembered_across_launches(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    Store::at(dir.path())
        .save_settings(&galata_desk_core::store::Settings {
            quick_sizes: QuickSizes::check(&["2000", "20000"]).unwrap(),
            ..Default::default()
        })
        .unwrap();
    let (_window, _desk) = open_at(
        cx,
        dir.path(),
        size(
            px(crate::DEFAULT_WINDOW_WIDTH),
            px(crate::DEFAULT_WINDOW_HEIGHT),
        ),
    );
    assert_eq!(quick_in_use(cx), [2_000, 20_000]);
}

#[gpui_kit::test]
fn a_quick_size_that_breaks_a_rule_says_why_and_changes_nothing(cx: &mut TestAppContext) {
    let (window, desk, dir) = open_tall(cx);
    let settings = open_settings(cx, window, &desk);
    let before = std::fs::read_to_string(dir.path().join("settings.json")).ok();
    for (text, reasons) in [
        ("2500.5", [Some("Whole dollars only."), None, None]),
        ("5", [Some("At least $10."), None, None]),
        // Typed while $10k is listed: both fields say so.
        (
            "10000",
            [Some("Already listed."), Some("Already listed."), None],
        ),
    ] {
        type_quick(cx, window, &settings, 0, text);
        cx.update_window(window.into(), |_, _, cx| {
            assert_eq!(settings.read(cx).quick_problems(cx), reasons, "{text}");
        })
        .unwrap();
        // The last valid list stays in use, and the file is untouched.
        assert_eq!(quick_in_use(cx), [5_000, 10_000, 25_000], "{text}");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("settings.json")).ok(),
            before,
            "{text}"
        );
    }
    // Fixed: used at once.
    type_quick(cx, window, &settings, 0, "1000");
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(settings.read(cx).quick_problems(cx), [None, None, None]);
    })
    .unwrap();
    assert_eq!(quick_in_use(cx), [1_000, 10_000, 25_000]);
}

#[gpui_kit::test]
fn add_stops_at_four_remove_at_one_and_reset_restores_the_default(cx: &mut TestAppContext) {
    let (window, desk, dir) = open_tall(cx);
    let settings = open_settings(cx, window, &desk);
    click(cx, window, "quick-size-add");
    // A new field is empty: not valid yet, says nothing, and the list in
    // use is unchanged.
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(settings.read(cx).quick_field_texts(cx).len(), 4);
        assert_eq!(settings.read(cx).quick_problems(cx), [None; 4]);
        // Four fields: no more can be added.
        assert!(window.try_find("quick-size-add").is_none());
    })
    .unwrap();
    assert_eq!(quick_in_use(cx), [5_000, 10_000, 25_000]);
    type_quick(cx, window, &settings, 3, "1000");
    assert_eq!(quick_in_use(cx), [1_000, 5_000, 10_000, 25_000]);

    for _ in 0..3 {
        remove_quick(cx, window, 0);
    }
    // The field typed last is the one left.
    assert_eq!(quick_in_use(cx), [1_000]);
    // One left: it cannot be removed.
    remove_quick(cx, window, 0);
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(settings.read(cx).quick_field_texts(cx), ["1000"]);
    })
    .unwrap();
    assert_eq!(quick_in_use(cx), [1_000]);

    click(cx, window, "quick-size-reset");
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(
            settings.read(cx).quick_field_texts(cx),
            ["5000", "10000", "25000"]
        );
    })
    .unwrap();
    assert_eq!(quick_in_use(cx), [5_000, 10_000, 25_000]);
    assert_eq!(
        Store::at(dir.path()).settings().quick_sizes,
        QuickSizes::default()
    );
}

// ---- The History section -------------------------------------------------

mod algos;
mod book;
mod book_funding;
mod book_orders;
mod book_positions;
mod book_redesign;
mod book_tpsl;
mod choosing;
mod environment;
mod guards;
mod leftovers;
mod markets_orders;
mod markets_redesign;
mod markets_through;
mod option_workspace;
mod records;
mod risk;
mod shared_watchlist;
mod shell;
mod squawk;
mod ticket_accounts;
mod ticket_limits;
mod ticket_through;
mod watcher;

// ---------------------------------------------------------------------------
// The Markets position panel.

/// ETH as an action names it, for the panel's tests.
const ETH_ASSET: Asset = Asset {
    number: 1,
    sz_decimals: 4,
    spot: false,
};

/// 13.6429 ETH long at 5x cross, as the spec's examples have it.
fn eth_long_row() -> PositionRow {
    PositionRow {
        account: None,
        asset: Some(ETH_ASSET),
        market: "ETH".into(),
        dex: String::new(),
        leverage: 5,
        mode: MarginMode::Cross,
        size: dec("13.6429"),
        value: dec("23715.42"),
        entry: dec("1733.1"),
        mark: Some(dec("1738.3")),
        pnl: dec("70.94"),
        roe: dec("0.015"),
        liquidation: Some(dec("1412.6")),
        margin: dec("4743.08"),
        funding: dec("-18.42"),
        option: None,
    }
}

fn eth_order(
    oid: u64,
    kind: &str,
    tpsl: Option<Tpsl>,
    side: Side,
    size: &str,
    at: &str,
) -> OrderRow {
    OrderRow {
        market: "ETH".into(),
        dex: String::new(),
        kind: kind.into(),
        side,
        remaining: dec(size),
        original: dec(size),
        price: dec(at),
        trigger_px: tpsl.map(|_| dec(at)),
        tpsl,
        amendable: tpsl.is_none(),
        asset: Some(ETH_ASSET),
        ..a_limit(oid, "ETH", side, size, at)
    }
}

fn eth_orders() -> Vec<OrderRow> {
    vec![
        eth_order(
            11,
            "Take Profit Market",
            Some(Tpsl::Tp),
            Side::Sell,
            "0",
            "1900",
        ),
        eth_order(12, "Stop Market", Some(Tpsl::Sl), Side::Sell, "0", "1690"),
        eth_order(13, "Limit", None, Side::Buy, "2", "1720"),
    ]
}

fn eth_fill(ago_ms: u64, side: FillSide, size: &str, at: &str, realised: &str, fee: &str) -> Fill {
    let time_ms = now_ms() - ago_ms;
    Fill {
        coin: "ETH".into(),
        side,
        price: dec(at),
        size: dec(size),
        time_ms,
        realised: dec(realised),
        fee: dec(fee),
        id: time_ms,
        ..Fill::blank()
    }
}

/// Markets on ETH with the account's position, orders and fills as given,
/// and this stand-in for the gate.
fn eth_panel(
    cx: &mut TestAppContext,
    positions: Option<Vec<PositionRow>>,
    orders: Vec<OrderRow>,
    fills: Option<Fills>,
) -> (
    WindowHandle<Root>,
    Entity<Desk>,
    Entity<Markets>,
    Entity<Portfolio>,
    tempfile::TempDir,
) {
    let (window, desk, dir) = open_with(cx, Some(&["ETH", "BTC"]));
    let markets = go_to_markets(window, &desk, cx);
    let portfolio = cx
        .update_window(window.into(), |_, window, cx| {
            let portfolio = desk.read(cx).environment_account();
            portfolio.update(cx, |p, cx| {
                p.set_orders(orders, cx);
                if let Some(positions) = positions {
                    p.set_positions(positions, cx);
                }
                if let Some(fills) = fills {
                    p.set_fills(fills, cx);
                }
            });
            markets.update(cx, |view, cx| {
                view.set_snapshot(charted("ETH", &["ETH", "BTC"], 40), cx);
                view.focus_market("ETH", window, cx);
            });
            window.render_frame(cx);
            portfolio
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    (window, desk, markets, portfolio, dir)
}

/// Markets on BTC, charted from 99 to 141, holding this position or none.
fn btc_chart_with(
    cx: &mut TestAppContext,
    held: Option<PositionRow>,
) -> (WindowHandle<Root>, Entity<Markets>, tempfile::TempDir) {
    let (window, desk, dir) = open_with(cx, Some(&["BTC"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.set_snapshot(charted("BTC", &["BTC"], 40), cx)
        });
        give_account(&desk, Some(held.into_iter().collect()), None, cx);
        markets.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
    })
    .unwrap();
    (window, markets, dir)
}

#[gpui_kit::test]
fn the_entry_price_is_a_line_on_the_chart_while_it_is_in_range(cx: &mut TestAppContext) {
    let held = PositionRow {
        size: dec("0.5"),
        entry: dec("120"),
        ..position("BTC", "", 60)
    };
    let (window, _markets, _dir) = btc_chart_with(cx, Some(held));
    cx.update_window(window.into(), |_, window, _| {
        let line = window.find("entry-line");
        assert_eq!(line.label(), Some("Entry 120 \u{b7} +0.5"));
        // Between the plot's top and bottom, about halfway (120 of 99..141).
        let plot = window.find("chart-plot").bounds();
        let y = line.bounds().top();
        assert!(y > plot.top() && y < plot.bottom(), "{y:?} {plot:?}");
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_entry_outside_the_candles_draws_nothing_and_leaves_the_axis_alone(cx: &mut TestAppContext) {
    let (_w, flat, _d) = btc_chart_with(cx, None);
    let flat_range = cx.update(|cx| flat.read(cx).chart_range(cx));
    assert!(flat_range.is_some());

    let held = PositionRow {
        size: dec("-0.5"),
        entry: dec("50"),
        ..position("BTC", "", 60)
    };
    let (window, markets, _dir) = btc_chart_with(cx, Some(held));
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find("entry-line").is_none());
        assert_eq!(markets.read(cx).chart_range(cx), flat_range);
    })
    .unwrap();
}

#[gpui_kit::test]
fn with_no_position_there_is_no_entry_line(cx: &mut TestAppContext) {
    let (window, _markets, _dir) = btc_chart_with(cx, None);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find("entry-line").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_position_panel_states_the_position_as_the_spec_does(cx: &mut TestAppContext) {
    let (window, _desk, _markets, _portfolio, _dir) =
        eth_panel(cx, Some(vec![eth_long_row()]), vec![], None);
    cx.update_window(window.into(), |_, window, _| {
        for label in [
            "LONG \u{b7} 5x cross",
            "size +13.6429 ETH, $23,715",
            "unrealised +$70.94, +1.50% ROE",
            "Entry price 1,733.1",
            "Mark price 1,738.3",
            "Liquidation price 1,412.6",
            "Margin $4,743 \u{b7} 5x",
            "Funding since open -$18.42",
        ] {
            assert!(
                window.try_find_by_label(label).is_some(),
                "missing `{label}`"
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn before_positions_arrive_the_panel_shows_placeholders_not_flat(cx: &mut TestAppContext) {
    let (window, _desk, markets, _portfolio, _dir) = eth_panel(cx, None, vec![], None);
    cx.update_window(window.into(), |_, window, cx| {
        let model = markets.read(cx).position_panel(cx).unwrap();
        assert_eq!(model.holding, market_position::Holding::Loading);
        assert!(window.try_find("position-side").is_none());
        assert!(window.try_find_by_label("Flat").is_none());
        assert!(window.try_find("position-flat").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn flat_says_so_and_offers_no_position_actions(cx: &mut TestAppContext) {
    let (window, _desk, _markets, _portfolio, _dir) = eth_panel(cx, Some(vec![]), vec![], None);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find_by_label("Flat").is_some());
        assert!(window.try_find("position-flat").is_some());
        assert!(window.try_find("position-close").is_none());
        assert!(window.try_find("position-tpsl").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_pnl_breakdown_starts_collapsed_opens_from_the_keyboard_and_stays_open(
    cx: &mut TestAppContext,
) {
    let fills = walked(vec![eth_fill(
        3_600_000,
        FillSide::Sold,
        "1",
        "1740",
        "-180",
        "6.2",
    )]);
    let (window, _desk, markets, _portfolio, _dir) =
        eth_panel(cx, Some(vec![eth_long_row()]), vec![], Some(fills));
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(
            window.find_by_label("PNL breakdown").expanded(),
            Some(false)
        );
        assert!(window.try_find("pnl-rows").is_none());
        // The header carries the day's total: -186.20 realised + 70.94 open.
        let model = markets.read(cx).position_panel(cx).unwrap();
        assert_eq!(model.day_total(), Some(("-$115".into(), -1)));

        markets.update(cx, |view, cx| view.focus_pnl_header(window, cx));
        window.press("enter", cx);
        window.render_frame(cx);
        assert_eq!(window.find_by_label("PNL breakdown").expanded(), Some(true));
        assert!(window.try_find("pnl-rows").is_some());
        assert!(
            window
                .try_find_by_label("24 hours: realised -$186, total -$115")
                .is_some()
        );

        // Another market keeps it open.
        markets.update(cx, |view, cx| view.focus_market("BTC", window, cx));
        window.click(("tile", 1usize), cx);
        window.render_frame(cx);
        assert_eq!(markets.read(cx).selected_market(cx).as_deref(), Some("BTC"));
        assert_eq!(window.find_by_label("PNL breakdown").expanded(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_last_trade_is_shown_or_said_to_be_none(cx: &mut TestAppContext) {
    let fills = walked(vec![
        eth_fill(3_600_000, FillSide::Sold, "1", "1700", "0", "1"),
        eth_fill(60_000, FillSide::Bought, "2.5", "1741.2", "0", "2.18"),
    ]);
    let (window, _desk, markets, _portfolio, _dir) =
        eth_panel(cx, Some(vec![eth_long_row()]), vec![], Some(fills));
    cx.update_window(window.into(), |_, window, cx| {
        let trade = markets
            .read(cx)
            .position_panel(cx)
            .unwrap()
            .trade
            .unwrap()
            .unwrap();
        let label = format!("{} Buy 2.5 at 1,741.2, fee $2.18", trade.time);
        assert!(window.try_find_by_label(&label).is_some(), "{label}");

        // BTC has no fill among those held.
        window.click(("tile", 1usize), cx);
        window.render_frame(cx);
        assert!(window.try_find_by_label("No recent trade").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn expanding_both_sections_keeps_the_panels_height_and_scrolls_within(cx: &mut TestAppContext) {
    let fills = walked(vec![eth_fill(
        60_000,
        FillSide::Bought,
        "2.5",
        "1741.2",
        "0",
        "2.18",
    )]);
    let (window, _desk, _markets, _portfolio, _dir) =
        eth_panel(cx, Some(vec![eth_long_row()]), eth_orders(), Some(fills));
    let height = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, _| {
            window.find("market-panel").bounds().size.height
        })
        .unwrap()
    };
    let before = height(cx);
    // Collapsed, everything down to Open orders fits without scrolling.
    cx.update_window(window.into(), |_, window, _| {
        let panel = window.find("market-panel").bounds();
        let orders = window.find("orders-header").bounds();
        assert!(orders.bottom() <= panel.bottom(), "{orders:?} {panel:?}");
    })
    .unwrap();
    // Open orders first: the PNL breakdown, once open, pushes it down.
    click(cx, window, "orders-header");
    click(cx, window, "pnl-header");
    assert_eq!(height(cx), before);
    cx.update_window(window.into(), |_, window, _| {
        let panel = window.find("market-panel").bounds();
        let column = window.find("position-panel").bounds();
        assert!(column.bottom() <= panel.bottom());
        assert!(window.try_find("pnl-rows").is_some());
        assert!(window.try_find("orders-list").is_some());
    })
    .unwrap();
    assert_eq!(before, px(406.));
}

// ---- Charts of their own -------------------------------------------------

#[gpui_kit::test]
fn two_charts_of_one_market_and_period_share_one_hold_and_closing_both_lets_it_go(
    cx: &mut TestAppContext,
) {
    use crate::markets::{ChartPanel, MarketSource};
    use galata_desk_core::market::MarketPeriod;
    use galata_desk_core::market::feed::ChartKey;

    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    let model = cx.update(|cx| markets.read(cx).model());
    let eth = || MarketSource::Own(Some(MarketId::new("ETH")));
    let key = |period| ChartKey {
        market: MarketId::new("ETH"),
        period,
    };
    // The windowed chart follows the selection and holds nothing.
    cx.update(|cx| assert!(model.read(cx).chart_holds().is_empty()));

    let first = cx.new(|cx| ChartPanel::new(model.clone(), eth(), cx));
    let second = cx.new(|cx| ChartPanel::new(model.clone(), eth(), cx));
    cx.update(|cx| assert_eq!(model.read(cx).chart_holds(), [(key(MarketPeriod::Day), 2)]));

    // A chart that moves to another period holds that one instead.
    second.update(cx, |chart, cx| {
        chart.set_period(Some(MarketPeriod::Week), cx)
    });
    cx.update(|cx| {
        assert_eq!(
            model.read(cx).chart_holds(),
            [(key(MarketPeriod::Day), 1), (key(MarketPeriod::Week), 1)]
        )
    });

    // Closing both lets both go.
    drop(first);
    drop(second);
    // Dropped entities are released when the app next flushes its effects.
    cx.update(|_| {});
    cx.update(|cx| assert!(model.read(cx).chart_holds().is_empty()));
}

// ---- Dock panels ---------------------------------------------------------

/// The records of every Markets panel in a saved layout, by key.
fn saved_records(
    state: &gpui_kit::component::dock::PanelState,
) -> Vec<crate::markets::dock::PanelRecord> {
    let mut records = Vec::new();
    if let Some(record) = crate::markets::dock::PanelRecord::from_state(state) {
        records.push(record);
    }
    for child in &state.children {
        records.extend(saved_records(child));
    }
    records.sort_by(|a, b| a.key.cmp(&b.key));
    records
}

#[gpui_kit::test]
fn each_panel_kind_comes_back_from_a_saved_layout_with_its_market_and_period(
    cx: &mut TestAppContext,
) {
    use crate::markets::dock::{self, PanelKind, PanelRecord, Role, SavedMarket};
    use crate::markets::{ChartPanel, DetailPanel, PositionPanel};
    use galata_desk_core::market::MarketPeriod;
    use gpui_kit::component::dock::{DockLayout, DockSkin};

    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH", "xyz:NVDA"]));
    let markets = go_to_markets(window, &desk, cx);
    let model = cx.update(|cx| markets.read(cx).model());

    cx.update_window(window.into(), |_, window, cx| {
        let new_area = |window: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
            let (area, _skin) = DockSkin::dock_area("markets-workspace", Some(1), window, cx);
            let bus = cx.new(|_| crate::markets::links::LinkBus::default());
            dock::bind(&area, &model, &bus, cx);
            area
        };
        let fresh = |kind, market: Option<&str>, interval: Option<&str>| PanelRecord {
            key: format!("{kind:?}"),
            kind,
            market: market.map(|m| SavedMarket::from(&MarketId::new(m))),
            interval: interval.map(str::to_string),
            tab: None,
            roles: [Role::Listen, Role::Off, Role::Both],
            actions: vec![],
        };
        let chart = fresh(PanelKind::Chart, Some("ETH"), Some("7d"));
        let tiles = fresh(PanelKind::Tiles, Some("BTC"), None);
        let detail = fresh(PanelKind::Detail, Some("xyz:NVDA"), None);
        let position = fresh(PanelKind::Position, Some("BTC"), None);

        let area = new_area(window, cx);
        let mut layout = DockLayout::h_split();
        for record in [&chart, &tiles, &detail, &position] {
            let home = dock::Home {
                model: model.clone(),
                area: area.downgrade(),
                bus: cx.new(|_| crate::markets::links::LinkBus::default()),
            };
            let panel = dock::new_panel(record.kind, &home, record, window, cx);
            layout = layout.child(DockLayout::tabs().panel_view(panel, cx), None);
        }
        area.update(cx, |area, cx| area.set_center(layout, window, cx));
        let saved = area.read(cx).dump(cx);
        assert_eq!(
            saved_records(&saved.center),
            {
                let mut all = vec![
                    chart.clone(),
                    tiles.clone(),
                    detail.clone(),
                    position.clone(),
                ];
                all.sort_by(|a, b| a.key.cmp(&b.key));
                all
            },
            "each panel saves its kind, market, period and links"
        );

        // Loaded into a new area, each comes back as it was.
        let restored = new_area(window, cx);
        restored
            .update(cx, |area, cx| area.load(saved.clone(), window, cx))
            .unwrap();
        let again = restored.read(cx).dump(cx);
        assert_eq!(saved_records(&again.center), saved_records(&saved.center));

        // And they are the real panels, on the same markets.
        let views: Vec<_> = {
            let area = restored.read(cx);
            area.layout(gpui_kit::component::dock::DockPlacement::Center)
                .unwrap()
                .panels()
                .filter_map(|id| area.panel(id).cloned())
                .collect()
        };
        assert_eq!(views.len(), 4);
        let mut titles: Vec<String> = Vec::new();
        for view in views {
            let view = view.view();
            if let Ok(chart) = view.clone().downcast::<ChartPanel>() {
                let chart = chart.read(cx);
                assert_eq!(chart.market(cx).as_ref().map(MarketId::coin), Some("ETH"));
                assert_eq!(chart.period(cx), MarketPeriod::Week);
                titles.push(chart.title_text(cx));
            } else if let Ok(detail) = view.clone().downcast::<DetailPanel>() {
                titles.push(detail.read(cx).title_text(cx));
            } else if let Ok(position) = view.clone().downcast::<PositionPanel>() {
                titles.push(position.read(cx).title_text(cx));
            } else {
                let tiles = view
                    .downcast::<crate::markets::TilesPanel>()
                    .expect("the fourth is the tiles");
                assert_eq!(
                    tiles.read(cx).outlined(cx).as_ref().map(MarketId::coin),
                    Some("BTC")
                );
                titles.push(tiles.read(cx).title_text(cx));
            }
        }
        titles.sort();
        assert_eq!(
            titles,
            [
                "ETH \u{b7} 7D",
                "NVDA (xyz)",
                "Position \u{b7} BTC",
                "Watchlist"
            ]
        );
        // The restored chart holds its own candles in the feed.
        assert!(
            model
                .read(cx)
                .chart_holds()
                .iter()
                .any(|(key, _)| key.market.coin() == "ETH" && key.period == MarketPeriod::Week)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn with_a_ticket_panel_buy_fills_and_focuses_it_and_opens_no_dialog(cx: &mut TestAppContext) {
    use crate::markets::TicketPanel;
    use crate::markets::dock::DockMeta;

    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    let portfolio = cx.update(|cx| desk.read(cx).environment_account());

    // Without a ticket panel, Buy opens the ticket over the screen.
    cx.update_window(window.into(), |_, window, cx| {
        give_account(&desk, Some(vec![]), None, cx);
        markets.update(cx, |view, cx| view.focus_market("BTC", window, cx));
        window.render_frame(cx);
        window.click("trade-buy", cx);
        window.render_frame(cx);
        assert_eq!(portfolio.read(cx).open_dialog(), Some("ticket"));
        assert!(window.try_find("ticket-dialog").is_some());
        portfolio.update(cx, |p, cx| p.dismiss_dialog(cx));
        window.render_frame(cx);
        assert_eq!(portfolio.read(cx).ticket_open(), None);
    })
    .unwrap();

    // With one docked, Buy fills it and puts the keyboard in it.
    let panel = cx.update(|cx| {
        let dock = DockMeta::fresh(cx);
        cx.new(|cx| TicketPanel::new(portfolio.clone(), dock, cx))
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("trade-buy", cx);
        window.render_frame(cx);
        let p = portfolio.read(cx);
        assert_eq!(p.open_dialog(), None, "no dialog over the screen");
        assert!(window.try_find("ticket-dialog").is_none());
        assert_eq!(p.ticket_open(), Some(("BTC".into(), true, true)));
        assert!(
            p.ticket_focused(window, cx),
            "the keyboard is in the ticket"
        );
    })
    .unwrap();

    // Sell on the same market keeps what was typed and changes side.
    cx.update_window(window.into(), |_, window, cx| {
        portfolio.update(cx, |p, cx| p.type_ticket("25", "", window, cx));
        window.click("trade-sell", cx);
        window.render_frame(cx);
        let p = portfolio.read(cx);
        assert_eq!(p.ticket_open(), Some(("BTC".into(), false, true)));
        assert_eq!(p.ticket_size_text(cx).as_deref(), Some("25"));
        assert_eq!(p.open_dialog(), None);
    })
    .unwrap();

    // Closing the panel takes its ticket; Buy then opens one over the screen.
    drop(panel);
    cx.update(|_| {});
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(portfolio.read(cx).ticket_open(), None);
        window.render_frame(cx);
        window.click("trade-buy", cx);
        window.render_frame(cx);
        assert_eq!(portfolio.read(cx).open_dialog(), Some("ticket"));
    })
    .unwrap();
}

// ---- The fullscreen workspace --------------------------------------------

/// Draw Markets as fullscreen, or not, and draw the window.
fn fullscreen(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    markets: &Entity<Markets>,
    on: bool,
) {
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |m, cx| m.set_fullscreen(on, cx));
        window.render_frame(cx);
        // What the switch changed shows on the next frame.
        window.render_frame(cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn entering_fullscreen_shows_the_workspace_and_leaving_shows_channel_as_market(
    cx: &mut TestAppContext,
) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH", "xyz:NVDA"]));
    let markets = go_to_markets(window, &desk, cx);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find("markets-fixed").is_some());
        assert!(window.try_find("markets-workspace").is_none());
    })
    .unwrap();

    // Entering fullscreen: the workspace, with its panels.
    fullscreen(cx, window, &markets, true);
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find("markets-workspace").is_some());
        assert!(window.try_find("markets-fixed").is_none());
        let area = markets.read(cx).workspace_area().unwrap();
        let panels = area
            .read(cx)
            .layout(gpui_kit::component::dock::DockPlacement::Center)
            .unwrap()
            .panels()
            .count();
        assert_eq!(panels, 7, "the Trader layout's panels");
        assert!(window.try_find("blotter").is_some());
        assert!(window.try_find("ticket-panel").is_some());
    })
    .unwrap();

    // Leaving while channel A shows NVDA: the fixed layout, on NVDA.
    cx.update(|cx| markets.update(cx, |m, cx| m.set_channel_a("xyz:NVDA", cx)));
    fullscreen(cx, window, &markets, false);
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find("markets-fixed").is_some());
        assert!(window.try_find("markets-workspace").is_none());
        assert_eq!(
            markets.read(cx).selected_market(cx).as_deref(),
            Some("xyz:NVDA")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn coming_back_to_fullscreen_finds_the_panels_where_they_were(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    fullscreen(cx, window, &markets, true);
    // The user changes the layout: here, a chart closed.
    let before = cx
        .update_window(window.into(), |_, window, cx| {
            use gpui_kit::component::dock::DockPlacement;
            let area = markets.read(cx).workspace_area().unwrap();
            let count = |cx: &gpui_kit::App| {
                area.read(cx)
                    .layout(DockPlacement::Center)
                    .unwrap()
                    .panels()
                    .count()
            };
            let chart = {
                let a = area.read(cx);
                a.layout(DockPlacement::Center)
                    .unwrap()
                    .panels()
                    .find_map(|id| {
                        a.panel(id)?
                            .view()
                            .downcast::<crate::markets::ChartPanel>()
                            .ok()
                    })
                    .unwrap()
            };
            let was = count(cx);
            area.update(cx, |a, cx| a.remove_panel(chart, window, cx));
            assert_eq!(count(cx), was - 1);
            // Sizes are what was last drawn.
            window.render_frame(cx);
            window.render_frame(cx);
            let state = area.read(cx).dump(cx);
            (area.entity_id(), state)
        })
        .unwrap();
    fullscreen(cx, window, &markets, false);
    fullscreen(cx, window, &markets, true);
    cx.update_window(window.into(), |_, _, cx| {
        let area = markets.read(cx).workspace_area().unwrap();
        assert_eq!(area.entity_id(), before.0, "the same workspace");
        assert_eq!(area.read(cx).dump(cx), before.1, "laid out as it was");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_panel_header_shows_its_title_channel_maximise_and_close(cx: &mut TestAppContext) {
    use crate::markets::dock::{self, PanelKind, PanelRecord, Role};
    use gpui_kit::component::dock::DockLayout;

    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    fullscreen(cx, window, &markets, true);
    let model = cx.update(|cx| markets.read(cx).model());
    let chart = cx
        .update_window(window.into(), |_, window, cx| {
            // The workspace holds one chart, of ETH, listening on channel A.
            let mut record =
                PanelRecord::fresh(PanelKind::Chart, Some(&MarketId::new("ETH")), None);
            record.roles = [Role::Listen, Role::Off, Role::Off];
            let area = markets.read(cx).workspace_area().unwrap();
            let home = dock::Home {
                model: model.clone(),
                area: area.downgrade(),
                bus: markets.read(cx).workspace_bus().unwrap(),
            };
            let panel = dock::new_panel(PanelKind::Chart, &home, &record, window, cx);
            let chart = panel
                .view()
                .downcast::<crate::markets::ChartPanel>()
                .unwrap();
            let layout = DockLayout::tabs().panel_view(panel, cx);
            area.update(cx, |a, cx| a.set_center(layout, window, cx));
            window.render_frame(cx);
            window.render_frame(cx);
            chart
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(chart.read(cx).title_text(cx), "ETH \u{b7} 24H");
        assert_eq!(window.find_all("panel-title").len(), 1);
        assert!(
            window.try_find(("channel-mark", 0usize)).is_some(),
            "channel A"
        );
        assert!(window.try_find(("channel-mark", 1usize)).is_none());
        assert!(window.try_find("zoom-in").is_some(), "maximise");
        assert!(window.try_find("panel-close").is_some(), "close");
    })
    .unwrap();

    // Close works on the last panel too: the workspace is left empty.
    cx.update_window(window.into(), |_, window, cx| {
        let area = markets.read(cx).workspace_area().unwrap();
        window.click("panel-close", cx);
        window.render_frame(cx);
        let left = area
            .read(cx)
            .layout(gpui_kit::component::dock::DockPlacement::Center)
            .unwrap()
            .panels()
            .count();
        assert_eq!(left, 0);
    })
    .unwrap();
}

/// Markets in fullscreen, its workspace laid out by `build` from new panels.
/// Returns the panels `build` made, in order, by their keys.
fn workspace_with(
    cx: &mut TestAppContext,
    markets_list: &[&str],
    build: impl FnOnce(
        &mut dyn FnMut(
            crate::markets::dock::PanelKind,
            Option<&str>,
            &mut gpui_kit::Window,
            &mut gpui_kit::App,
        ) -> gpui_kit::component::dock::DockLayout,
        &mut gpui_kit::Window,
        &mut gpui_kit::App,
    ) -> gpui_kit::component::dock::DockLayout,
) -> (
    WindowHandle<Root>,
    Entity<Desk>,
    Entity<Markets>,
    Vec<String>,
    tempfile::TempDir,
) {
    use crate::markets::dock::{self, PanelRecord};
    let (window, desk, dir) = open_with(cx, Some(markets_list));
    let markets = go_to_markets(window, &desk, cx);
    fullscreen(cx, window, &markets, true);
    let keys = cx
        .update_window(window.into(), |_, window, cx| {
            let model = markets.read(cx).model();
            let area = markets.read(cx).workspace_area().unwrap();
            let home = dock::Home {
                model,
                area: area.downgrade(),
                bus: markets.read(cx).workspace_bus().unwrap(),
            };
            let mut keys = Vec::new();
            let mut panel = |kind,
                             market: Option<&str>,
                             window: &mut gpui_kit::Window,
                             cx: &mut gpui_kit::App| {
                let market = market.map(MarketId::new);
                // Unlinked: each test sets the links it is about.
                let mut record = PanelRecord::fresh(kind, market.as_ref(), None);
                record.roles = [crate::markets::dock::Role::Off; 3];
                record.actions.clear();
                keys.push(record.key.clone());
                let view = dock::new_panel(kind, &home, &record, window, cx);
                gpui_kit::component::dock::DockLayout::tabs().panel_view(view, cx)
            };
            let layout = build(&mut panel, window, cx);
            area.update(cx, |a, cx| a.set_center(layout, window, cx));
            window.render_frame(cx);
            window.render_frame(cx);
            keys
        })
        .unwrap();
    (window, desk, markets, keys, dir)
}

/// Where each panel's title is drawn, by panel title text order of the
/// layout's panels: the bounds of every `panel-title` on screen.
fn titles(window: &gpui_kit::Window) -> Vec<gpui_kit::Bounds<gpui_kit::Pixels>> {
    window
        .find_all("panel-title")
        .into_iter()
        .map(|e| e.bounds())
        .collect()
}

/// Drag with the mouse from `from` to `to`, drawing as it goes, as a hand
/// does: drop targets appear only once the drag has been drawn. With
/// `escape`, Escape is pressed before letting go.
fn drag_drawn(
    window: &mut gpui_kit::Window,
    from: gpui_kit::Point<gpui_kit::Pixels>,
    to: gpui_kit::Point<gpui_kit::Pixels>,
    escape: bool,
    cx: &mut gpui_kit::App,
) {
    window.render_frame(cx);
    window.pointer_move(from, None, cx);
    window.pointer_down(from, gpui_kit::MouseButton::Left, cx);
    for step in 1..=8 {
        let f = step as f32 / 8.;
        let at = gpui_kit::point(from.x + (to.x - from.x) * f, from.y + (to.y - from.y) * f);
        window.pointer_move(at, Some(gpui_kit::MouseButton::Left), cx);
        window.render_frame(cx);
    }
    if escape {
        window.press("escape", cx);
    }
    window.pointer_up(to, gpui_kit::MouseButton::Left, cx);
    window.render_frame(cx);
    window.render_frame(cx);
}

/// The saved layout's tab groups, each as its panels' keys, and which of
/// them is shown.
fn groups(state: &gpui_kit::component::dock::PanelState) -> Vec<(Vec<String>, usize)> {
    use gpui_kit::component::dock::PanelInfo;
    let mut out = Vec::new();
    if let PanelInfo::Tabs { active_index } = &state.info {
        out.push((
            state
                .children
                .iter()
                .filter_map(|c| crate::markets::dock::PanelRecord::from_state(c).map(|r| r.key))
                .collect(),
            *active_index,
        ));
    }
    for child in &state.children {
        out.extend(groups(child));
    }
    out
}

#[gpui_kit::test]
fn dropping_the_blotter_on_a_charts_right_side_splits_the_chart(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, _markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::v_split()
                .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None)
                .child(panel(PanelKind::Blotter, None, window, cx), None)
        });
    cx.update_window(window.into(), |_, window, cx| {
        let before = titles(window);
        assert_eq!(before.len(), 2);
        let (chart, blotter) = (before[0], before[1]);
        assert!(
            blotter.origin.y > chart.origin.y,
            "the blotter starts below"
        );
        let chart_group = window.find_all("tab-panel")[0].bounds();
        let target = gpui_kit::point(
            chart_group.origin.x + chart_group.size.width * 0.92,
            chart_group.origin.y + chart_group.size.height * 0.5,
        );
        drag_drawn(window, blotter.center(), target, false, cx);
    })
    .unwrap();
    // The drop is told to the dock after the drag's update.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let after = titles(window);
        assert_eq!(after.len(), 2);
        assert!(
            (after[0].origin.y - after[1].origin.y).abs() < gpui_kit::px(1.),
            "side by side: {after:?}"
        );
        assert!(
            after[1].origin.x > after[0].origin.x,
            "chart left, blotter right"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn dropping_a_chart_on_anothers_centre_makes_them_tabs_and_shows_it(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None)
        });
    cx.update_window(window.into(), |_, window, cx| {
        let before = titles(window);
        let first_group = window.find_all("tab-panel")[0].bounds();
        drag_drawn(window, before[1].center(), first_group.center(), false, cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let area = markets.read(cx).workspace_area().unwrap();
        let state = area.read(cx).dump(cx);
        let found = groups(&state.center);
        assert_eq!(found.len(), 1, "one space: {found:?}");
        let (members, shown) = &found[0];
        assert_eq!(members.len(), 2);
        assert_eq!(members[*shown], keys[1], "the dropped chart is shown");
    })
    .unwrap();
}

#[gpui_kit::test]
fn escape_cancels_a_drag(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None)
        });
    let before = cx
        .update_window(window.into(), |_, window, cx| {
            let area = markets.read(cx).workspace_area().unwrap();
            let before = area.read(cx).dump(cx);
            let from = titles(window)[1].center();
            let to = window.find_all("tab-panel")[0].bounds().center();
            drag_drawn(window, from, to, true, cx);
            assert!(!cx.has_active_drag());
            before
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let area = markets.read(cx).workspace_area().unwrap();
        assert_eq!(area.read(cx).dump(cx), before, "nothing moved");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_divider_stops_where_the_panel_beside_it_is_100_points_wide(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, _markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Detail, Some("ETH"), window, cx), None)
        });
    cx.update_window(window.into(), |_, window, cx| {
        let edge = window.find_all(("resizable-handle", 0usize))[0]
            .bounds()
            .center();
        // Dragged far past the left edge.
        drag_drawn(
            window,
            edge,
            gpui_kit::point(gpui_kit::px(2.), edge.y),
            false,
            cx,
        );
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let first = window.find_all("tab-panel")[0].bounds();
        let width = f32::from(first.size.width);
        assert!(
            (99.0..=104.0).contains(&width),
            "the divider stops at 100 points: {width}"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_chart_too_narrow_for_its_axis_shows_the_candles_alone(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(
                    panel(PanelKind::Chart, Some("BTC"), window, cx),
                    Some(gpui_kit::px(180.)),
                )
                .child(panel(PanelKind::Detail, Some("ETH"), window, cx), None)
        });
    // A day of candles for the panel's own BTC chart.
    cx.update(|cx| {
        use galata_desk_core::market::feed::{ChartKey, ChartView};
        let mut snapshot = charted("BTC", &["BTC", "ETH"], 96);
        let chart = snapshot.chart.take().unwrap();
        snapshot.charts.insert(
            ChartKey {
                market: MarketId::new("BTC"),
                period: MarketPeriod::Day,
            },
            ChartView::Ready(chart),
        );
        markets.update(cx, |m, cx| m.set_snapshot(snapshot, cx));
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(
            window.try_find("chart-plot").is_some(),
            "the candles are drawn"
        );
        assert!(
            window.try_find("chart-price-axis").is_none(),
            "no price axis"
        );
        let axis = window.find("chart-time-axis").bounds();
        let labels: Vec<_> = (0..5usize)
            .filter_map(|i| window.try_find(("chart-time", i)))
            .map(|e| e.bounds())
            .collect();
        assert_eq!(labels.len(), 2, "as many labels as fit");
        for pair in labels.windows(2) {
            assert!(pair[0].right() <= pair[1].left(), "labels do not overlap");
        }
        for label in &labels {
            assert!(
                label.left() >= axis.left() && label.right() <= axis.right() + gpui_kit::px(0.5)
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn maximising_fills_the_workspace_and_restoring_puts_every_panel_back(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None)
                .child(panel(PanelKind::Blotter, None, window, cx), None)
        });
    let before = cx
        .update_window(window.into(), |_, window, cx| {
            let area = markets.read(cx).workspace_area().unwrap();
            let before = area.read(cx).dump(cx);
            assert_eq!(titles(window).len(), 3);
            let zoom = window.find_all("zoom-in")[0].bounds().center();
            window.pointer_move(zoom, None, cx);
            window.pointer_down(zoom, gpui_kit::MouseButton::Left, cx);
            window.pointer_up(zoom, gpui_kit::MouseButton::Left, cx);
            before
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let area = markets.read(cx).workspace_area().unwrap();
        assert!(area.read(cx).is_zoomed());
        assert_eq!(titles(window).len(), 1, "the one chart fills the workspace");
        window.click("zoom-out", cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let area = markets.read(cx).workspace_area().unwrap();
        assert!(!area.read(cx).is_zoomed());
        assert_eq!(titles(window).len(), 3);
        assert_eq!(
            area.read(cx).dump(cx),
            before,
            "every panel back where it was"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn closing_the_last_panel_offers_add_panel_and_the_layouts(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Detail, Some("ETH"), window, cx), None)
        });
    for _ in 0..2 {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let close = window.find_all("panel-close")[0].bounds().center();
            window.pointer_move(close, None, cx);
            window.pointer_down(close, gpui_kit::MouseButton::Left, cx);
            window.pointer_up(close, gpui_kit::MouseButton::Left, cx);
        })
        .unwrap();
    }
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find("workspace-empty").is_some());
        assert!(
            window.try_find("workspace-empty-add").is_some(),
            "Add panel"
        );
        assert!(window.try_find(("preset", 0usize)).is_some(), "a layout");
        // Choosing it fills the workspace again.
        window.click(("preset", 0usize), cx);
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find("workspace-empty").is_none());
        let area = markets.read(cx).workspace_area().unwrap();
        let panels = area
            .read(cx)
            .layout(gpui_kit::component::dock::DockPlacement::Center)
            .unwrap()
            .panels()
            .count();
        assert_eq!(panels, 7);
    })
    .unwrap();
}

/// Choose `name` from the workspace's Add panel menu.
fn add_from_menu(window: &mut gpui_kit::Window, name: &str, cx: &mut gpui_kit::App) {
    window.click("workspace-add", cx);
    window.render_frame(cx);
    let item = window.find_by_label(name).bounds().center();
    window.pointer_move(item, None, cx);
    window.pointer_down(item, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(item, gpui_kit::MouseButton::Left, cx);
    window.render_frame(cx);
}

fn center_panels(markets: &Entity<Markets>, cx: &gpui_kit::App) -> usize {
    markets
        .read(cx)
        .workspace_area()
        .unwrap()
        .read(cx)
        .layout(gpui_kit::component::dock::DockPlacement::Center)
        .unwrap()
        .panels()
        .count()
}

#[gpui_kit::test]
fn adding_a_chart_splits_the_largest_panel_and_both_charts_keep_their_own(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(
                    panel(PanelKind::Chart, Some("BTC"), window, cx),
                    Some(gpui_kit::px(1000.)),
                )
                .child(panel(PanelKind::Detail, Some("ETH"), window, cx), None)
        });
    cx.update_window(window.into(), |_, window, cx| {
        add_from_menu(window, "Chart", cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(center_panels(&markets, cx), 3);
        let area = markets.read(cx).workspace_area().unwrap();
        let found = groups(&area.read(cx).dump(cx).center);
        let order: Vec<&String> = found.iter().map(|(members, _)| &members[0]).collect();
        assert_eq!(order.len(), 3);
        assert_eq!(order[0], &keys[0], "the chart keeps its place");
        assert!(!keys.contains(order[1]), "the new chart is beside it");
        assert_eq!(order[2], &keys[1], "the detail is untouched");

        // Two charts, each with its own market and period.
        let charts: Vec<_> = {
            let a = area.read(cx);
            a.layout(gpui_kit::component::dock::DockPlacement::Center)
                .unwrap()
                .panels()
                .filter_map(|id| {
                    a.panel(id)?
                        .view()
                        .downcast::<crate::markets::ChartPanel>()
                        .ok()
                })
                .collect()
        };
        assert_eq!(charts.len(), 2);
        charts[1].update(cx, |c, cx| {
            c.set_market(Some(MarketId::new("ETH")), cx);
            c.set_period(Some(MarketPeriod::Week), cx);
        });
        window.render_frame(cx);
        let titles: Vec<String> = charts.iter().map(|c| c.read(cx).title_text(cx)).collect();
        assert!(titles.contains(&"BTC \u{b7} 24H".to_string()), "{titles:?}");
        assert!(titles.contains(&"ETH \u{b7} 7D".to_string()), "{titles:?}");
        let held = markets.read(cx).model().read(cx).chart_holds();
        assert_eq!(held.len(), 2, "two charts, two holds: {held:?}");
    })
    .unwrap();
}

#[gpui_kit::test]
fn added_tiles_show_every_watched_market(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH", "SOL"], |panel, window, cx| {
            DockLayout::h_split().child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
        });
    cx.update(|cx| {
        markets.update(cx, |m, cx| {
            m.set_snapshot(snapshot(&["BTC", "ETH", "SOL"], &["BTC", "ETH", "SOL"]), cx)
        })
    });
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find(("tile", 0usize)).is_none());
        add_from_menu(window, "Watchlist tiles", cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(center_panels(&markets, cx), 2);
        let tiles = (0..3usize)
            .filter(|i| window.try_find(("tile", *i)).is_some())
            .count();
        assert_eq!(tiles, 3, "a tile for every watched market");
        assert!(window.try_find(("tile", 3usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn there_is_only_ever_one_order_ticket(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    fullscreen(cx, window, &markets, true);
    cx.update_window(window.into(), |_, window, cx| {
        // Trader has a ticket: the menu shows it as added.
        assert_eq!(center_panels(&markets, cx), 7);
        window.click("workspace-add", cx);
        window.render_frame(cx);
        assert!(window.try_find_by_label("Order ticket (added)").is_some());
        assert!(window.try_find_by_label("Order ticket").is_none());
        window.press("escape", cx);
        markets.update(cx, |m, cx| {
            m.add_panel(crate::markets::dock::PanelKind::Ticket, window, cx)
        });
        window.render_frame(cx);
        assert_eq!(center_panels(&markets, cx), 7, "no second ticket");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_locked_layout_moves_resizes_closes_and_adds_nothing(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None)
        });
    let before = cx
        .update_window(window.into(), |_, window, cx| {
            assert!(!window.find_all("panel-close").is_empty());
            window.click("workspace-lock", cx);
            window.render_frame(cx);
            window.render_frame(cx);
            let area = markets.read(cx).workspace_area().unwrap();
            assert!(area.read(cx).is_locked());
            assert!(window.find_all("panel-close").is_empty(), "no Close");
            assert!(window.try_find(("divider-lock", 0usize)).is_some());
            let before = area.read(cx).dump(cx);
            // A header dragged onto the other chart.
            let from = titles(window)[1].center();
            let to = window.find_all("tab-panel")[0].bounds().center();
            drag_drawn(window, from, to, false, cx);
            before
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // The divider dragged far left.
        let edge = window.find_all(("resizable-handle", 0usize))[0]
            .bounds()
            .center();
        drag_drawn(
            window,
            edge,
            gpui_kit::point(gpui_kit::px(40.), edge.y),
            false,
            cx,
        );
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let area = markets.read(cx).workspace_area().unwrap();
        assert_eq!(area.read(cx).dump(cx), before, "nothing moved");
        // Nothing can be added.
        markets.update(cx, |m, cx| m.add_panel(PanelKind::Chart, window, cx));
        window.render_frame(cx);
        assert_eq!(center_panels(&markets, cx), 2);
        // Unlocked, it all comes back.
        window.click("workspace-lock", cx);
        window.render_frame(cx);
        assert!(!window.find_all("panel-close").is_empty());
        assert!(window.try_find(("divider-lock", 0usize)).is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_locked_layouts_panels_still_work(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH", "SOL"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Tiles, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
        });
    cx.update(|cx| {
        markets.update(cx, |m, cx| {
            m.set_snapshot(snapshot(&["BTC", "ETH", "SOL"], &["BTC", "ETH", "SOL"]), cx)
        })
    });
    cx.update_window(window.into(), |_, window, cx| {
        window.click("workspace-lock", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        window.click(("tile", 1usize), cx);
        window.render_frame(cx);
        let area = markets.read(cx).workspace_area().unwrap();
        let tiles = {
            let a = area.read(cx);
            a.layout(gpui_kit::component::dock::DockPlacement::Center)
                .unwrap()
                .panels()
                .find_map(|id| {
                    a.panel(id)?
                        .view()
                        .downcast::<crate::markets::TilesPanel>()
                        .ok()
                })
                .unwrap()
        };
        assert_eq!(
            tiles.read(cx).outlined(cx).as_ref().map(MarketId::coin),
            Some("ETH"),
            "the clicked tile is selected"
        );
        assert!(area.read(cx).is_locked());
    })
    .unwrap();
}

#[gpui_kit::test]
fn two_linked_charts_share_the_time_cursor_without_echoing_it(cx: &mut TestAppContext) {
    use crate::markets::ChartPanel;
    use crate::markets::dock::{Action, PanelKind, Role};
    use galata_desk_core::market::feed::{ChartKey, ChartView};
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
        });
    // Both charts send and listen on channel A, with the time cursor on.
    let bus = cx.update(|cx| markets.read(cx).workspace_bus().unwrap());
    cx.update(|cx| {
        bus.update(cx, |b, _| {
            for key in &keys {
                b.join(
                    key,
                    [Role::Both, Role::Off, Role::Off],
                    &[Action::TimeCursor],
                );
            }
        });
        let mut snapshot = charted("BTC", &["BTC", "ETH"], 96);
        let chart = snapshot.chart.take().unwrap();
        snapshot.charts.insert(
            ChartKey {
                market: MarketId::new("BTC"),
                period: MarketPeriod::Day,
            },
            ChartView::Ready(chart),
        );
        markets.update(cx, |m, cx| m.set_snapshot(snapshot, cx));
    });
    let charts: Vec<Entity<ChartPanel>> = cx.update(|cx| {
        let area = markets.read(cx).workspace_area().unwrap();
        let a = area.read(cx);
        a.layout(gpui_kit::component::dock::DockPlacement::Center)
            .unwrap()
            .panels()
            .filter_map(|id| a.panel(id)?.view().downcast::<ChartPanel>().ok())
            .collect()
    });
    let cursor = cx
        .update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            // The pointer over the first chart's candles.
            let plot = window.find_all("chart-plot")[0].bounds();
            let at = gpui_kit::point(
                plot.origin.x + plot.size.width * 0.5,
                plot.origin.y + plot.size.height * 0.5,
            );
            window.pointer_move(at, None, cx);
            window.render_frame(cx);
            let cursor = charts[0].read(cx).time_cursor();
            assert!(cursor.is_some(), "the first chart shows its cursor");
            cursor
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            charts[1].read(cx).time_cursor(),
            cursor,
            "the second chart follows"
        );
        assert_eq!(
            charts[0].read(cx).time_cursor(),
            cursor,
            "the first did not move again"
        );
        assert_eq!(
            bus.read(cx).published,
            1,
            "applying the cursor sent nothing back"
        );
        assert_eq!(window.find_all("time-cursor").len(), 2);
    })
    .unwrap();
}

// ---- Link actions ----------------------------------------------------------

/// The workspace's panels of one kind, in layout order.
fn panels_of<T: 'static>(markets: &Entity<Markets>, cx: &gpui_kit::App) -> Vec<Entity<T>> {
    let area = markets.read(cx).workspace_area().unwrap();
    let a = area.read(cx);
    a.layout(gpui_kit::component::dock::DockPlacement::Center)
        .unwrap()
        .panels()
        .filter_map(|id| a.panel(id)?.view().downcast::<T>().ok())
        .collect()
}

/// Set a workspace panel's links on the bus, by its key.
fn link(
    markets: &Entity<Markets>,
    key: &str,
    roles: [crate::markets::dock::Role; 3],
    actions: &[crate::markets::dock::Action],
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        let bus = markets.read(cx).workspace_bus().unwrap();
        bus.update(cx, |b, _| b.join(key, roles, actions));
    });
}

#[gpui_kit::test]
fn panels_follow_their_channel_and_pinned_ones_keep_their_market(cx: &mut TestAppContext) {
    use crate::markets::dock::{Action, PanelKind, Role};
    use crate::markets::{ChartPanel, PositionPanel, TilesPanel};
    use gpui_kit::component::dock::DockLayout;
    let watched = ["BTC", "ETH", "xyz:GOLD"];
    let (window, _desk, markets, keys, _dir) = workspace_with(cx, &watched, |panel, window, cx| {
        DockLayout::h_split()
            .child(panel(PanelKind::Tiles, Some("BTC"), window, cx), None)
            .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
            .child(panel(PanelKind::Position, Some("ETH"), window, cx), None)
    });
    cx.update(|cx| markets.update(cx, |m, cx| m.set_snapshot(snapshot(&watched, &watched), cx)));
    // Tiles send on A; the chart listens on A; the position panel is pinned.
    link(
        &markets,
        &keys[0],
        [Role::Send, Role::Off, Role::Off],
        &[Action::SetMarket],
        cx,
    );
    link(
        &markets,
        &keys[1],
        [Role::Listen, Role::Off, Role::Off],
        &[],
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        // Selecting the GOLD tile.
        window.click(("tile", 2usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let gold = Some("xyz:GOLD");
        let tiles = &panels_of::<TilesPanel>(&markets, cx)[0];
        assert_eq!(
            tiles.read(cx).outlined(cx).as_ref().map(MarketId::coin),
            gold,
            "the tile is outlined"
        );
        let bus = markets.read(cx).workspace_bus().unwrap();
        assert_eq!(
            bus.read(cx).market(0).map(MarketId::coin),
            gold,
            "channel A shows GOLD"
        );
        let chart = &panels_of::<ChartPanel>(&markets, cx)[0];
        assert_eq!(
            chart.read(cx).market(cx).as_ref().map(MarketId::coin),
            gold,
            "the listening chart"
        );
        let position = &panels_of::<PositionPanel>(&markets, cx)[0];
        assert_eq!(
            position.read(cx).market(cx).as_ref().map(MarketId::coin),
            Some("ETH"),
            "the pinned panel keeps its market"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_panel_on_two_channels_follows_the_last_to_change(cx: &mut TestAppContext) {
    use crate::markets::dock::{Action, PanelKind, Role};
    use crate::markets::{ChartPanel, TilesPanel};
    use gpui_kit::component::dock::DockLayout;
    let watched = ["BTC", "ETH", "SOL"];
    let (window, _desk, markets, keys, _dir) = workspace_with(cx, &watched, |panel, window, cx| {
        DockLayout::h_split()
            .child(panel(PanelKind::Tiles, Some("BTC"), window, cx), None)
            .child(panel(PanelKind::Tiles, Some("BTC"), window, cx), None)
            .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
    });
    cx.update(|cx| markets.update(cx, |m, cx| m.set_snapshot(snapshot(&watched, &watched), cx)));
    link(
        &markets,
        &keys[0],
        [Role::Send, Role::Off, Role::Off],
        &[Action::SetMarket],
        cx,
    );
    link(
        &markets,
        &keys[1],
        [Role::Off, Role::Send, Role::Off],
        &[Action::SetMarket],
        cx,
    );
    link(
        &markets,
        &keys[2],
        [Role::Listen, Role::Listen, Role::Off],
        &[],
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        let tiles = panels_of::<TilesPanel>(&markets, cx);
        tiles[0].update(cx, |t, cx| {
            t.select_for_test(&MarketId::new("ETH"), window, cx)
        });
        tiles[1].update(cx, |t, cx| {
            t.select_for_test(&MarketId::new("SOL"), window, cx)
        });
    })
    .unwrap();
    cx.update_window(window.into(), |_, _, cx| {
        let chart = &panels_of::<ChartPanel>(&markets, cx)[0];
        assert_eq!(
            chart.read(cx).market(cx).as_ref().map(MarketId::coin),
            Some("SOL")
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_selected_tile_filters_a_listening_blotter_when_that_action_is_on(cx: &mut TestAppContext) {
    use crate::markets::dock::{Action, PanelKind, Role};
    use crate::markets::{BlotterPanel, TilesPanel};
    use gpui_kit::component::dock::DockLayout;
    let watched = ["BTC", "ETH"];
    let (window, _desk, markets, keys, _dir) = workspace_with(cx, &watched, |panel, window, cx| {
        DockLayout::h_split()
            .child(panel(PanelKind::Tiles, Some("BTC"), window, cx), None)
            .child(panel(PanelKind::Blotter, None, window, cx), None)
    });
    cx.update(|cx| markets.update(cx, |m, cx| m.set_snapshot(snapshot(&watched, &watched), cx)));
    link(
        &markets,
        &keys[0],
        [Role::Send, Role::Off, Role::Off],
        &[Action::SetMarket],
        cx,
    );
    link(
        &markets,
        &keys[1],
        [Role::Listen, Role::Off, Role::Off],
        &[],
        cx,
    );
    let select = |cx: &mut TestAppContext, coin: &str| {
        cx.update_window(window.into(), |_, window, cx| {
            let tiles = panels_of::<TilesPanel>(&markets, cx);
            tiles[0].update(cx, |t, cx| {
                t.select_for_test(&MarketId::new(coin), window, cx)
            });
        })
        .unwrap();
    };
    // Filter blotter is off: the blotter shows every row.
    select(cx, "ETH");
    cx.update(|cx| {
        assert_eq!(
            panels_of::<BlotterPanel>(&markets, cx)[0].read(cx).filter(),
            None
        )
    });
    // Switched on, it shows only the selected market's rows.
    link(
        &markets,
        &keys[0],
        [Role::Send, Role::Off, Role::Off],
        &[Action::SetMarket, Action::FilterBlotter],
        cx,
    );
    select(cx, "BTC");
    cx.update(|cx| {
        let blotter = &panels_of::<BlotterPanel>(&markets, cx)[0];
        assert_eq!(blotter.read(cx).filter().map(MarketId::coin), Some("BTC"));
    });
}

#[gpui_kit::test]
fn channels_marks_differ_in_colour_and_shape(cx: &mut TestAppContext) {
    use crate::markets::ChartPanel;
    use crate::markets::dock::{self, CHANNELS, PanelKind, Role};
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None)
        });
    cx.update_window(window.into(), |_, window, cx| {
        let charts = panels_of::<ChartPanel>(&markets, cx);
        charts[0].update(cx, |c, cx| dock::set_role(c, 0, Role::Listen, window, cx));
        charts[1].update(cx, |c, cx| dock::set_role(c, 1, Role::Listen, window, cx));
        window.render_frame(cx);
        window.render_frame(cx);
        // One panel on A, the other on B, side by side.
        let a = window.find(("channel-mark", 0usize)).bounds();
        let b = window.find(("channel-mark", 1usize)).bounds();
        assert!(a.left() < b.left());
        let (_, colour_a, shape_a) = CHANNELS[0];
        let (_, colour_b, shape_b) = CHANNELS[1];
        assert_ne!(colour_a, colour_b, "colours differ");
        assert_ne!(shape_a, shape_b, "shapes differ");
        let (_, colour_c, shape_c) = CHANNELS[2];
        assert!(colour_c != colour_a && colour_c != colour_b);
        assert!(shape_c != shape_a && shape_c != shape_b);
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_chart_set_to_listen_on_b_from_its_header_shows_bs_market(cx: &mut TestAppContext) {
    use crate::markets::ChartPanel;
    use crate::markets::dock::{PanelKind, Role};
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split().child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
        });
    cx.update(|cx| {
        let bus = markets.read(cx).workspace_bus().unwrap();
        bus.update(cx, |b, _| b.set_market(1, Some(MarketId::new("ETH"))));
    });
    cx.update_window(window.into(), |_, window, cx| {
        // An unlinked chart: its header says it is pinned.
        assert!(window.try_find("channel-pinned").is_some());
        window.click("channel-menu", cx);
        window.render_frame(cx);
        let item = window
            .find_by_label("Channel B \u{b7} Listens")
            .bounds()
            .center();
        window.pointer_move(item, None, cx);
        window.pointer_down(item, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(item, gpui_kit::MouseButton::Left, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let chart = &panels_of::<ChartPanel>(&markets, cx)[0];
        assert_eq!(
            chart.read(cx).market(cx).as_ref().map(MarketId::coin),
            Some("ETH")
        );
        assert!(
            window.try_find(("channel-mark", 1usize)).is_some(),
            "the B mark"
        );
        assert!(window.try_find("channel-pinned").is_none());
        let bus = markets.read(cx).workspace_bus().unwrap();
        assert_eq!(
            bus.read(cx).roles(&keys[0]),
            [Role::Off, Role::Listen, Role::Off]
        );
        // And it saves so.
        assert_eq!(
            chart.read(cx).record(cx).roles,
            [Role::Off, Role::Listen, Role::Off]
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_links_view_lists_every_panel_with_its_role_on_each_channel(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, _markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None)
                .child(panel(PanelKind::Tiles, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Blotter, None, window, cx), None)
        });
    cx.update_window(window.into(), |_, window, cx| {
        window.click("workspace-links", cx);
        window.render_frame(cx);
        assert!(window.try_find("links-view").is_some());
        let rows = (0..8usize)
            .filter(|r| window.try_find(("link-row", *r)).is_some())
            .count();
        assert_eq!(rows, 4, "the four panels");
        for row in 0..4usize {
            for channel in 0..3usize {
                assert!(window.try_find(("link-role", row * 3 + channel)).is_some());
            }
        }
        assert!(
            window
                .try_find_by_label("Chart \u{b7} BTC, channel A: Off")
                .is_some()
        );
        assert!(
            window
                .try_find_by_label("Blotter, channel C: Off")
                .is_some()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_chart_with_sync_time_cursor_off_moves_no_other_cursor(cx: &mut TestAppContext) {
    use crate::markets::ChartPanel;
    use crate::markets::dock::{PanelKind, Role};
    use galata_desk_core::market::feed::{ChartKey, ChartView};
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
        });
    // Both charts with a new chart's links.
    let (roles, actions) = PanelKind::Chart.default_links();
    assert_eq!(roles, [Role::Both, Role::Off, Role::Off]);
    for key in &keys {
        link(&markets, key, roles, &actions, cx);
    }
    cx.update(|cx| {
        let mut snapshot = charted("BTC", &["BTC", "ETH"], 96);
        let chart = snapshot.chart.take().unwrap();
        snapshot.charts.insert(
            ChartKey {
                market: MarketId::new("BTC"),
                period: MarketPeriod::Day,
            },
            ChartView::Ready(chart),
        );
        markets.update(cx, |m, cx| m.set_snapshot(snapshot, cx));
    });
    cx.update_window(window.into(), |_, window, cx| {
        // In the links view, the first chart's "Sync time cursor" off.
        window.click("workspace-links", cx);
        window.render_frame(cx);
        window.click(("link-action", 0usize), cx);
        window.render_frame(cx);
        let bus = markets.read(cx).workspace_bus().unwrap();
        assert!(
            !bus.read(cx)
                .actions(&keys[0])
                .contains(&crate::markets::dock::Action::TimeCursor)
        );
        window.click("workspace-links", cx);
        window.render_frame(cx);
        window.render_frame(cx);
        let plot = window.find_all("chart-plot")[0].bounds();
        let at = gpui_kit::point(
            plot.origin.x + plot.size.width * 0.5,
            plot.origin.y + plot.size.height * 0.5,
        );
        window.pointer_move(at, None, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, _, cx| {
        let charts = panels_of::<ChartPanel>(&markets, cx);
        assert!(
            charts[0].read(cx).time_cursor().is_some(),
            "its own cursor moves"
        );
        assert_eq!(
            charts[1].read(cx).time_cursor(),
            None,
            "the other's does not"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_added_chart_starts_on_channel_a_with_its_actions_on(cx: &mut TestAppContext) {
    use crate::markets::dock::{Action, PanelKind, Role};
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    fullscreen(cx, window, &markets, true);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |m, cx| m.add_panel(PanelKind::Chart, window, cx));
        window.render_frame(cx);
        let bus = markets.read(cx).workspace_bus().unwrap();
        let charts = panels_of::<crate::markets::ChartPanel>(&markets, cx);
        assert_eq!(charts.len(), 3);
        for chart in &charts {
            let record = chart.read(cx).record(cx);
            assert_eq!(
                bus.read(cx).roles(&record.key),
                [Role::Both, Role::Off, Role::Off]
            );
            let actions = bus.read(cx).actions(&record.key);
            for on in [Action::SetMarket, Action::TimeCursor, Action::LimitPrice] {
                assert!(actions.contains(&on), "{on:?}");
            }
            assert!(!actions.contains(&Action::FilterBlotter));
        }
        // The Trader layout's other panels follow channel A, and the tiles
        // send on it.
        let tiles = &panels_of::<crate::markets::TilesPanel>(&markets, cx)[0];
        let key = tiles.read(cx).record(cx).key;
        assert_eq!(bus.read(cx).roles(&key), [Role::Send, Role::Off, Role::Off]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn quad_charts_is_four_equal_charts_in_two_rows_of_two(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH", "SOL", "HYPE"]));
    let markets = go_to_markets(window, &desk, cx);
    fullscreen(cx, window, &markets, true);
    cx.update_window(window.into(), |_, window, cx| {
        window.click("workspace-layout", cx);
        window.render_frame(cx);
        let item = window.find_by_label("Quad charts").bounds().center();
        window.pointer_move(item, None, cx);
        window.pointer_down(item, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(item, gpui_kit::MouseButton::Left, cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let charts = panels_of::<crate::markets::ChartPanel>(&markets, cx);
        assert_eq!(charts.len(), 4);
        assert_eq!(center_panels(&markets, cx), 4, "nothing else");
        let markets_shown: Vec<String> = charts
            .iter()
            .map(|c| c.read(cx).market(cx).unwrap().coin().to_string())
            .collect();
        assert_eq!(markets_shown.len(), 4);
        let groups: Vec<_> = window
            .find_all("tab-panel")
            .into_iter()
            .map(|e| e.bounds())
            .collect();
        assert_eq!(groups.len(), 4);
        let near =
            |a: gpui_kit::Pixels, b: gpui_kit::Pixels| (f32::from(a) - f32::from(b)).abs() <= 1.5;
        for g in &groups {
            assert!(near(g.size.width, groups[0].size.width), "{groups:?}");
            assert!(near(g.size.height, groups[0].size.height), "{groups:?}");
        }
        let mut xs: Vec<i32> = groups
            .iter()
            .map(|g| f32::from(g.origin.x) as i32)
            .collect();
        let mut ys: Vec<i32> = groups
            .iter()
            .map(|g| f32::from(g.origin.y) as i32)
            .collect();
        xs.sort();
        xs.dedup();
        ys.sort();
        ys.dedup();
        assert_eq!((xs.len(), ys.len()), (2, 2), "two by two");
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_first_workspace_is_the_trader_preset(cx: &mut TestAppContext) {
    let (window, desk, dir) = open_with(cx, Some(&["BTC", "ETH"]));
    assert!(!dir.path().join("workspace.json").exists());
    let markets = go_to_markets(window, &desk, cx);
    fullscreen(cx, window, &markets, true);
    cx.update(|cx| {
        assert_eq!(center_panels(&markets, cx), 7);
        assert_eq!(
            panels_of::<crate::markets::ChartPanel>(&markets, cx).len(),
            2
        );
        assert_eq!(
            panels_of::<crate::markets::TilesPanel>(&markets, cx).len(),
            1
        );
        assert_eq!(
            panels_of::<crate::markets::BlotterPanel>(&markets, cx).len(),
            1
        );
        assert_eq!(
            panels_of::<crate::markets::TicketPanel>(&markets, cx).len(),
            1
        );
        assert_eq!(
            panels_of::<crate::markets::PositionPanel>(&markets, cx).len(),
            1
        );
    });
}

// ---- The remembered workspace ----------------------------------------------

#[gpui_kit::test]
fn docked_detail_and_position_panels_fill_their_group(cx: &mut TestAppContext) {
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, desk, _markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Detail, Some("ETH"), window, cx), None)
                .child(panel(PanelKind::Position, Some("ETH"), window, cx), None)
        });
    cx.update_window(window.into(), |_, window, cx| {
        let fills = walked(vec![eth_fill(
            60_000,
            FillSide::Bought,
            "2.5",
            "1741.2",
            "0",
            "2.18",
        )]);
        give_account(&desk, Some(vec![eth_long_row()]), Some(fills), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let close = |a: gpui_kit::Pixels, b: gpui_kit::Pixels| (a - b).abs() <= px(1.);
        let groups: Vec<_> = window
            .find_all("panel-title")
            .into_iter()
            .map(|e| e.bounds())
            .collect();
        assert_eq!(groups.len(), 2);

        // Each fills its half of the window, well past its windowed width.
        let detail = window.find("market-detail").bounds();
        let column = window.find("position-panel").bounds();
        let half = window.bounds().size.width / 2.;
        assert!(detail.size.width > half - px(20.), "{detail:?}");
        assert!(column.size.width > half - px(20.), "{column:?}");
        assert!(detail.right() <= column.left(), "{detail:?} {column:?}");

        // The detail's buttons span it, inside its padding.
        let buy = window.find("trade-buy").bounds();
        let sell = window.find("trade-sell").bounds();
        assert!(buy.left() - detail.left() < px(20.), "{buy:?} {detail:?}");
        assert!(
            detail.right() - sell.right() < px(20.),
            "{sell:?} {detail:?}"
        );
        assert!(close(buy.size.width, sell.size.width));

        // The last trade shows in full, inside the panel.
        let trade = window.find("last-trade").bounds();
        assert!(trade.right() <= column.right(), "{trade:?} {column:?}");
    })
    .unwrap();
}

/// Press the button at `bounds`, then the menu item labelled `item`.
fn pick_from(
    window: &mut gpui_kit::Window,
    bounds: gpui_kit::Bounds<gpui_kit::Pixels>,
    item: &str,
    cx: &mut gpui_kit::App,
) {
    for (at, label) in [
        (bounds.center(), None),
        (gpui_kit::point(px(0.), px(0.)), Some(item)),
    ] {
        let at = match label {
            Some(label) => window.find_by_label(label).bounds().center(),
            None => at,
        };
        window.pointer_move(at, None, cx);
        window.pointer_down(at, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(at, gpui_kit::MouseButton::Left, cx);
        window.render_frame(cx);
    }
}

#[gpui_kit::test]
fn each_chart_picks_its_own_period_from_its_header_and_links_keep_it(cx: &mut TestAppContext) {
    use crate::markets::ChartPanel;
    use crate::markets::dock::{Action, PanelKind, Role};
    use crate::markets::links::LinkEvent;
    use crate::markets::period_item;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
        });
    let by_key = |markets: &Entity<Markets>, key: &str, cx: &gpui_kit::App| {
        panels_of::<ChartPanel>(markets, cx)
            .into_iter()
            .find(|c| c.read(cx).record(cx).key == key)
            .unwrap()
    };
    cx.update_window(window.into(), |_, window, cx| {
        // Both start at the toolbar's period.
        for key in &keys {
            assert_eq!(
                by_key(&markets, key, cx).read(cx).title_text(cx),
                "BTC \u{b7} 24H"
            );
        }
        let buttons: Vec<_> = window
            .find_all("chart-period")
            .into_iter()
            .map(|e| e.bounds())
            .collect();
        assert_eq!(buttons.len(), 2, "a period menu in each chart's header");
        let second = *buttons
            .iter()
            .max_by(|a, b| a.origin.x.partial_cmp(&b.origin.x).unwrap())
            .unwrap();
        pick_from(window, second, &period_item(MarketPeriod::Min30), cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let mut titles: Vec<String> = keys
            .iter()
            .map(|k| by_key(&markets, k, cx).read(cx).title_text(cx))
            .collect();
        titles.sort();
        assert_eq!(titles, ["BTC \u{b7} 24H", "BTC \u{b7} 30m"]);
        let held = markets.read(cx).model().read(cx).chart_holds();
        assert_eq!(held.len(), 2, "one hold per period: {held:?}");
    })
    .unwrap();

    // Both listen on A; a market sent there changes their market, not
    // their period.
    for key in &keys {
        link(&markets, key, [Role::Listen, Role::Off, Role::Off], &[], cx);
    }
    link(
        &markets,
        "sender",
        [Role::Send, Role::Off, Role::Off],
        &[Action::SetMarket],
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        let bus = markets.read(cx).workspace_bus().unwrap();
        bus.update(cx, |b, cx| {
            b.publish("sender", LinkEvent::SetMarket(MarketId::new("ETH")), cx)
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let mut titles: Vec<String> = keys
            .iter()
            .map(|k| by_key(&markets, k, cx).read(cx).title_text(cx))
            .collect();
        titles.sort();
        assert_eq!(titles, ["ETH \u{b7} 24H", "ETH \u{b7} 30m"]);
    })
    .unwrap();
}

#[test]
fn every_period_saves_under_its_own_name() {
    use crate::markets::dock::{period_name, period_named};
    // Every period comes back as itself from its saved name. Which periods a
    // chart offers is galata-markets' tape's (`markets_through`).
    for period in MarketPeriod::ALL {
        assert_eq!(
            period_named(&period_name(period)),
            Some(period),
            "{period:?}"
        );
    }
}

#[gpui_kit::test]
fn a_new_chart_starts_at_the_toolbar_period_and_keeps_it_through_a_relaunch(
    cx: &mut TestAppContext,
) {
    use crate::markets::ChartPanel;
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, window, cx| {
            DockLayout::h_split().child(panel(PanelKind::Detail, Some("BTC"), window, cx), None)
        });
    let toolbar_period = |window: &mut gpui_kit::Window, words: &str, cx: &mut gpui_kit::App| {
        let bounds = window.find("mperiod").bounds();
        pick_from(window, bounds, words, cx);
    };
    cx.update_window(window.into(), |_, window, cx| {
        toolbar_period(window, "30 minutes", cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        add_from_menu(window, "Chart", cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        toolbar_period(window, "1 hour", cx);
    })
    .unwrap();
    let title = cx
        .update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let charts = panels_of::<ChartPanel>(&markets, cx);
            assert_eq!(charts.len(), 1);
            charts[0].read(cx).title_text(cx)
        })
        .unwrap();
    assert!(
        title.ends_with("\u{b7} 30m"),
        "started at the toolbar's 30m and kept it: {title}"
    );

    // Written, then launched again on the same files.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    let (window2, desk2) = reopen(
        cx,
        dir.path(),
        size(
            px(crate::DEFAULT_WINDOW_WIDTH),
            px(crate::DEFAULT_WINDOW_HEIGHT),
        ),
    );
    let markets2 = go_to_markets(window2, &desk2, cx);
    fullscreen(cx, window2, &markets2, true);
    cx.update(|cx| {
        let charts = panels_of::<ChartPanel>(&markets2, cx);
        assert_eq!(charts.len(), 1);
        assert_eq!(
            charts[0].read(cx).title_text(cx),
            title,
            "the period came back"
        );
    });
}

#[gpui_kit::test]
fn the_workspace_and_its_links_come_back_after_a_relaunch(cx: &mut TestAppContext) {
    use crate::markets::ChartPanel;
    use crate::markets::dock::{self, PanelKind, Role};
    use gpui_kit::component::dock::DockLayout;
    let watched = ["BTC", "ETH", "SOL"];
    let (window, _desk, markets, keys, dir) = workspace_with(cx, &watched, |panel, window, cx| {
        DockLayout::h_split()
            .child(
                DockLayout::v_split()
                    .child(panel(PanelKind::Chart, Some("BTC"), window, cx), None)
                    .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None),
                None,
            )
            .child(panel(PanelKind::Chart, Some("SOL"), window, cx), None)
            .child(panel(PanelKind::Blotter, None, window, cx), None)
    });
    // The SOL chart covers a week and listens on channel B, which shows ETH
    // (so it shows ETH too); channel A shows BTC.
    cx.update_window(window.into(), |_, window, cx| {
        let bus = markets.read(cx).workspace_bus().unwrap();
        bus.update(cx, |b, _| {
            b.set_market(0, Some(MarketId::new("BTC")));
            b.set_market(1, Some(MarketId::new("ETH")));
        });
        let sol = panels_of::<ChartPanel>(&markets, cx)
            .into_iter()
            .find(|c| c.read(cx).record(cx).key == keys[2])
            .unwrap();
        sol.update(cx, |c, cx| {
            c.set_period(Some(MarketPeriod::Week), cx);
            dock::set_role(c, 1, Role::Listen, window, cx);
        });
        window.render_frame(cx);
    })
    .unwrap();
    // A second on, it has been written.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert!(dir.path().join("workspace.json").exists());
    let before = cx.update(|cx| {
        let area = markets.read(cx).workspace_area().unwrap();
        let state = area.read(cx).dump(cx);
        (saved_records(&state.center), groups(&state.center))
    });
    assert_eq!(before.0.len(), 4);

    // Launched again on the same files, in fullscreen.
    let (window2, desk2) = reopen(
        cx,
        dir.path(),
        size(
            px(crate::DEFAULT_WINDOW_WIDTH),
            px(crate::DEFAULT_WINDOW_HEIGHT),
        ),
    );
    let markets2 = go_to_markets(window2, &desk2, cx);
    fullscreen(cx, window2, &markets2, true);
    cx.update(|cx| {
        let area = markets2.read(cx).workspace_area().unwrap();
        let state = area.read(cx).dump(cx);
        assert_eq!(
            saved_records(&state.center),
            before.0,
            "the same panels, markets and links"
        );
        assert_eq!(groups(&state.center), before.1, "in the same places");
        let sol = panels_of::<ChartPanel>(&markets2, cx)
            .into_iter()
            .find(|c| c.read(cx).record(cx).key == keys[2])
            .unwrap();
        // Listening on B, it took B's market; and kept its own period.
        assert_eq!(sol.read(cx).title_text(cx), "ETH \u{b7} 7D");
        let bus = markets2.read(cx).workspace_bus().unwrap();
        assert_eq!(bus.read(cx).market(0).map(MarketId::coin), Some("BTC"));
        assert_eq!(bus.read(cx).market(1).map(MarketId::coin), Some("ETH"));
        assert_eq!(
            bus.read(cx).roles(&keys[2]),
            [Role::Off, Role::Listen, Role::Off]
        );
    });
}

#[gpui_kit::test]
fn an_unreadable_workspace_is_reset_to_trader_and_says_so(cx: &mut TestAppContext) {
    let (window, desk, dir) = open_with(cx, Some(&["BTC", "ETH"]));
    std::fs::write(dir.path().join("workspace.json"), "{ this is not a layout").unwrap();
    let markets = go_to_markets(window, &desk, cx);
    fullscreen(cx, window, &markets, true);
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(center_panels(&markets, cx), 7, "the Trader preset");
        assert!(window.try_find("workspace-reset").is_some(), "a notice");
        window.click("workspace-reset-dismiss", cx);
        window.render_frame(cx);
        assert!(window.try_find("workspace-reset").is_none(), "said once");
    })
    .unwrap();
    // The next save replaces the broken file with one that reads.
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert!(matches!(
        galata_desk_core::store::Store::at(dir.path()).workspace(),
        galata_desk_core::store::WorkspaceFile::Read(_)
    ));
}

/// Choose `label` from the workspace's Layout menu.
fn choose_layout(window: &mut gpui_kit::Window, label: &str, cx: &mut gpui_kit::App) {
    window.click("workspace-layout", cx);
    window.render_frame(cx);
    let item = window.find_by_label(label).bounds().center();
    window.pointer_move(item, None, cx);
    window.pointer_down(item, gpui_kit::MouseButton::Left, cx);
    window.pointer_up(item, gpui_kit::MouseButton::Left, cx);
    window.render_frame(cx);
}

#[gpui_kit::test]
fn a_layout_saved_by_name_is_listed_and_comes_back_when_chosen(cx: &mut TestAppContext) {
    use crate::markets::ChartPanel;
    use crate::markets::dock::PanelKind;
    use gpui_kit::component::dock::DockLayout;
    let (window, _desk, markets, _keys, dir) =
        workspace_with(cx, &["BTC", "ETH", "SOL"], |panel, window, cx| {
            DockLayout::h_split()
                .child(panel(PanelKind::Chart, Some("ETH"), window, cx), None)
                .child(panel(PanelKind::Blotter, None, window, cx), None)
        });
    let before = cx
        .update_window(window.into(), |_, window, cx| {
            let eth = &panels_of::<ChartPanel>(&markets, cx)[0];
            eth.update(cx, |c, cx| c.set_period(Some(MarketPeriod::Week), cx));
            window.render_frame(cx);
            let area = markets.read(cx).workspace_area().unwrap();
            let before = saved_records(&area.read(cx).dump(cx).center);
            // Saving it as "Macro watch".
            choose_layout(window, "Saved layouts\u{2026}", cx);
            markets.update(cx, |m, cx| m.type_layout_name("Macro watch", window, cx));
            window.click("layouts-save", cx);
            window.render_frame(cx);
            window.click("layouts-close", cx);
            window.render_frame(cx);
            before
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        // It is listed.
        window.click("workspace-layout", cx);
        window.render_frame(cx);
        assert!(window.try_find_by_label("Macro watch").is_some());
        // Another layout, then the saved one again.
        let item = window.find_by_label("Quad charts").bounds().center();
        window.pointer_move(item, None, cx);
        window.pointer_down(item, gpui_kit::MouseButton::Left, cx);
        window.pointer_up(item, gpui_kit::MouseButton::Left, cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(panels_of::<ChartPanel>(&markets, cx).len(), 4);
        choose_layout(window, "Macro watch", cx);
    })
    .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        let area = markets.read(cx).workspace_area().unwrap();
        assert_eq!(
            saved_records(&area.read(cx).dump(cx).center),
            before,
            "as it was saved"
        );
        let charts = panels_of::<ChartPanel>(&markets, cx);
        assert_eq!(charts.len(), 1);
        assert_eq!(charts[0].read(cx).title_text(cx), "ETH \u{b7} 7D");
    })
    .unwrap();
    // Renamed, it is remembered under the new name; deleted, it is gone.
    cx.update_window(window.into(), |_, window, cx| {
        choose_layout(window, "Saved layouts\u{2026}", cx);
        markets.update(cx, |m, cx| m.type_layout_name("Macro", window, cx));
        window.click(("saved-layout-rename", 0usize), cx);
        window.render_frame(cx);
        let names: Vec<String> = markets.read(cx).saved_layouts();
        assert_eq!(names, ["Macro"]);
    })
    .unwrap();
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    match galata_desk_core::store::Store::at(dir.path()).workspace() {
        galata_desk_core::store::WorkspaceFile::Read(record) => {
            assert_eq!(
                record
                    .saved
                    .iter()
                    .map(|l| l.name.as_str())
                    .collect::<Vec<_>>(),
                ["Macro"]
            );
        }
        other => panic!("{other:?}"),
    }
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("saved-layout-delete", 0usize), cx);
        window.render_frame(cx);
        assert!(markets.read(cx).saved_layouts().is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_workspace_switch_shows_it_in_any_window_until_fullscreen_changes(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(&["BTC", "ETH"]));
    let markets = go_to_markets(window, &desk, cx);
    let shows = |cx: &mut TestAppContext, id: &'static str| {
        cx.update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            window.render_frame(cx);
            window.try_find(id).is_some()
        })
        .unwrap()
    };
    let switch = |cx: &mut TestAppContext| {
        cx.update_window(window.into(), |_, window, cx| {
            window.click("workspace-toggle", cx)
        })
        .unwrap()
    };
    // Windowed: the switch turns the workspace on, and off again.
    assert!(shows(cx, "markets-fixed"));
    switch(cx);
    assert!(shows(cx, "markets-workspace"));
    cx.update(|cx| assert_eq!(center_panels(&markets, cx), 7, "Trader"));
    switch(cx);
    assert!(shows(cx, "markets-fixed"));
    // Fullscreen takes over; there the switch gives the fixed layout.
    fullscreen(cx, window, &markets, true);
    assert!(shows(cx, "markets-workspace"));
    switch(cx);
    assert!(shows(cx, "markets-fixed"));
    // Leaving fullscreen goes back to the window's own choice: fixed.
    switch(cx);
    fullscreen(cx, window, &markets, false);
    assert!(shows(cx, "markets-fixed"));
}
