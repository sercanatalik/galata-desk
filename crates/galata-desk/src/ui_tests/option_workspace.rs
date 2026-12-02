//! A Derive option in the workspace's panels (`markets-workspace`): its
//! chart from galata-markets — mark candles and a volatility line — its
//! detail, its position and the ticket that never takes it. galata-markets
//! is played here by the answers it would give; nothing reaches it.

use galata_desk_core::market::candles::Candle;
use galata_desk_core::market::feed::ChartKey;
use galata_desk_core::market::shared::{OptionQuote, Row};
use galata_desk_core::market::{MarketId, MarketPeriod};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::component::dock::DockLayout;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext};

use super::{panels_of, snapshot, workspace_with};
use crate::markets::dock::PanelKind;
use crate::markets::{ChartPanel, Markets};

/// A put expiring at 08:00 UTC on 2030-12-27.
const PUT: &str = "BTC-20301227-60000-P";
const EXPIRY_MICROS: i64 = 1_924_588_800_000_000;
/// One that expired at 08:00 UTC on 2026-11-27.
const OLD_PUT: &str = "BTC-20261127-50000-P";
const OLD_EXPIRY_MICROS: i64 = 1_795_766_400_000_000;
const HOUR: u64 = 3_600_000;

fn put() -> MarketId {
    MarketId::option(PUT)
}

fn d(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn option_row(name: &str, expiry_micros: i64, expired: bool) -> Row {
    serde_json::from_value(serde_json::json!({
        "key": format!("derive-xyz.main.{name}"), "venue": "derive-xyz", "ticker": name,
        "venue_name": name, "kind": "option", "pinned": false, "underlying": "BTC",
        "strike": "60000", "expiry_micros": expiry_micros, "right": "put",
        "expired": expired
    }))
    .unwrap()
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64
}

/// `n` candles of `width` ending with the one forming now, the `k`th closing
/// at `100 + k`; and the volatility, a point per candle, from 0.50 up.
fn answered(n: u64, width: u64, end_ms: u64) -> (Vec<Candle>, Vec<Candle>) {
    let last = end_ms - end_ms % width;
    let candle = |k: u64, close: Decimal| Candle {
        open_ms: last - (n - 1 - k) * width,
        open: close - Decimal::ONE,
        high: close + Decimal::TWO,
        low: close - Decimal::TWO,
        close,
    };
    let mark = (0..n).map(|k| candle(k, Decimal::from(100 + k))).collect();
    let iv = (0..n)
        .map(|k| candle(k, d("0.50") + Decimal::new(k as i64, 4)))
        .collect();
    (mark, iv)
}

/// A workspace with one chart of `market`, at `period`, galata-markets
/// following a list holding the put.
fn option_chart(
    cx: &mut TestAppContext,
    market: &str,
    period: MarketPeriod,
    share: bool,
) -> (
    gpui_kit::WindowHandle<gpui_kit::base::Root>,
    Entity<Markets>,
    Entity<ChartPanel>,
    tempfile::TempDir,
) {
    let coin = format!("derive-xyz/{market}");
    let (window, _desk, markets, _keys, dir) = workspace_with(cx, &["BTC"], |panel, w, cx| {
        DockLayout::h_split().child(panel(PanelKind::Chart, Some(&coin), w, cx), None)
    });
    let chart = cx.update(|cx| panels_of::<ChartPanel>(&markets, cx)[0].clone());
    cx.update(|cx| {
        chart.update(cx, |c, cx| c.set_period(Some(period), cx));
        if share {
            markets.update(cx, |view, cx| {
                view.share(
                    Some(vec![
                        option_row(PUT, EXPIRY_MICROS, false),
                        option_row(OLD_PUT, OLD_EXPIRY_MICROS, true),
                    ]),
                    None,
                    cx,
                );
                view.set_snapshot(snapshot(&["BTC"], &["BTC"]), cx);
            });
        }
    });
    (window, markets, chart, dir)
}

fn key(market: &str, period: MarketPeriod) -> ChartKey {
    ChartKey {
        market: MarketId::option(market),
        period,
    }
}

fn answer(
    markets: &Entity<Markets>,
    key: &ChartKey,
    answer: Option<(Vec<Candle>, Vec<Candle>)>,
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        let model = markets.read(cx).model();
        model.update(cx, |m, cx| m.set_option_chart(key, answer, cx));
    });
}

#[gpui_kit::test]
fn a_7d_option_chart_draws_mark_candles_and_its_volatility_on_its_own_axis(
    cx: &mut TestAppContext,
) {
    let (window, markets, chart, _dir) = option_chart(cx, PUT, MarketPeriod::Week, true);
    let week = key(PUT, MarketPeriod::Week);
    answer(&markets, &week, Some(answered(84, 2 * HOUR, now_ms())), cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(chart.read(cx).drawn_chart().0, "chart");
        assert!(window.try_find("chart-plot").is_some());
        assert!(window.try_find("iv-line").is_some(), "the volatility line");
        assert!(
            window.try_find("chart-iv-axis").is_some(),
            "on its own axis"
        );
        assert!(window.try_find("chart-price-axis").is_some());
        assert_eq!(chart.read(cx).drawn_chart().1, 0, "no fills read");
        let title = chart.read(cx).title_text(cx);
        assert!(title.contains(PUT) && title.contains("7D"), "{title}");
        assert!(
            window.try_find("chart-loading").is_none()
                && window.try_find("chart-loading-still").is_none()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_option_chart_marks_the_derive_fills_on_their_candles(cx: &mut TestAppContext) {
    use galata_desk_core::market::option_positions::{DeriveBook, Trade};
    let (window, markets, chart, _dir) = option_chart(cx, PUT, MarketPeriod::Week, true);
    let model = cx.update(|cx| markets.read(cx).model());
    assert!(
        cx.update(|cx| model.read(cx).derive_read()),
        "a chart alone reads the subaccounts for its trades"
    );
    let week = key(PUT, MarketPeriod::Week);
    let now = now_ms();
    answer(&markets, &week, Some(answered(84, 2 * HOUR, now)), cx);
    let trade = |alias: &str, bought, size, at_ms| Trade {
        alias: alias.into(),
        bought,
        size: d(size),
        price: d("120"),
        realised: None,
        at_ms,
    };
    let book = DeriveBook {
        aliases: vec!["alpha_s1".into(), "beta_s3".into()],
        fills: Some(
            [(
                PUT.to_string(),
                vec![
                    trade("alpha_s1", false, "5", now - 5 * HOUR),
                    trade("beta_s3", false, "10", now - 30 * HOUR),
                    trade("alpha_s1", true, "2", now - 60 * HOUR),
                    // Before the chart begins: not marked.
                    trade("alpha_s1", true, "1", now - 20 * 24 * HOUR),
                ],
            )]
            .into(),
        ),
        ..DeriveBook::default()
    };
    cx.update(|cx| model.update(cx, |m, cx| m.set_derive_for_test(Some(book), cx)));
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let (state, bought, sold, _) = chart.read(cx).drawn_chart();
        assert_eq!((state, bought, sold), ("chart", 1, 2));
    })
    .unwrap();
    cx.update(|cx| chart.update(cx, |c, cx| c.set_market(Some(MarketId::new("BTC")), cx)));
    assert!(
        !cx.update(|cx| model.read(cx).derive_read()),
        "no option shown: not read"
    );
}

#[gpui_kit::test]
fn an_option_chart_never_reaches_the_feed_and_stops_when_no_panel_shows_it(
    cx: &mut TestAppContext,
) {
    let (_window, markets, chart, _dir) = option_chart(cx, PUT, MarketPeriod::Day, true);
    cx.update(|cx| {
        let model = markets.read(cx).model();
        assert_eq!(
            model.read(cx).option_chart_keys(),
            [key(PUT, MarketPeriod::Day)]
        );
        assert!(
            model.read(cx).snapshot_chart_keys().is_empty(),
            "nothing asked of the venue's feed"
        );
        assert!(
            model
                .read(cx)
                .quoted_option_names()
                .contains(&PUT.to_string()),
            "its live mark is read"
        );
        chart.update(cx, |c, cx| c.set_market(Some(MarketId::new("BTC")), cx));
        assert!(
            model.read(cx).option_chart_keys().is_empty(),
            "no panel shows it: no longer asked for"
        );
    });
}

#[gpui_kit::test]
fn the_newest_candle_follows_the_live_mark(cx: &mut TestAppContext) {
    let (window, markets, chart, _dir) = option_chart(cx, PUT, MarketPeriod::Week, true);
    let week = key(PUT, MarketPeriod::Week);
    let (mark, iv) = answered(84, 2 * HOUR, now_ms());
    let held_close = mark.last().unwrap().close;
    answer(&markets, &week, Some((mark, iv)), cx);
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.quote_option(
                PUT,
                OptionQuote {
                    mark: Some(d("250.5")),
                    iv: Some(d("0.61")),
                    ..Default::default()
                },
                cx,
            )
        });
        window.render_frame(cx);
        let model = markets.read(cx).model();
        let view = model.read(cx).chart_view_for_test(&week);
        let last = view.last().unwrap();
        assert_ne!(held_close, d("250.5"));
        assert_eq!(last.close, d("250.5"), "the live mark");
        assert_eq!(last.high, d("250.5"), "it moved the high");
        assert_eq!(
            model
                .read(cx)
                .option_iv_for_test(&week)
                .last()
                .unwrap()
                .close,
            d("0.61")
        );
        assert_eq!(chart.read(cx).drawn_chart().0, "chart");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_compact_option_chart_shows_its_candles_and_line_without_axes(cx: &mut TestAppContext) {
    let coin = format!("derive-xyz/{PUT}");
    let (window, _desk, markets, _keys, _dir) = workspace_with(cx, &["BTC"], |panel, w, cx| {
        DockLayout::h_split()
            .child(
                panel(PanelKind::Chart, Some(&coin), w, cx),
                Some(gpui_kit::px(180.)),
            )
            .child(panel(PanelKind::Detail, Some("BTC"), w, cx), None)
    });
    cx.update(|cx| {
        markets.update(cx, |view, cx| {
            view.share(Some(vec![option_row(PUT, EXPIRY_MICROS, false)]), None, cx)
        })
    });
    answer(
        &markets,
        &key(PUT, MarketPeriod::Day),
        Some(answered(96, HOUR / 4, now_ms())),
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert!(window.try_find("chart-plot").is_some());
        assert!(window.try_find("iv-line").is_some());
        assert!(
            window.try_find("chart-price-axis").is_none(),
            "no price axis"
        );
        assert!(
            window.try_find("chart-iv-axis").is_none(),
            "nor a volatility one"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn without_galata_markets_an_option_chart_says_so_rather_than_loading(cx: &mut TestAppContext) {
    let (window, _markets, chart, _dir) = option_chart(cx, PUT, MarketPeriod::Day, false);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(chart.read(cx).drawn_chart().0, "unavailable");
        assert!(window.try_find("chart-unavailable").is_some());
        assert!(window.try_find("chart-loading").is_none());
        assert!(window.try_find("chart-loading-still").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_failed_load_is_said_and_a_later_answer_draws_the_candles(cx: &mut TestAppContext) {
    let (window, markets, chart, _dir) = option_chart(cx, PUT, MarketPeriod::Day, true);
    let day = key(PUT, MarketPeriod::Day);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            chart.read(cx).drawn_chart().0,
            "loading",
            "before any answer"
        );
    })
    .unwrap();
    answer(&markets, &day, None, cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(chart.read(cx).drawn_chart().0, "failed");
        assert!(window.try_find("chart-failed").is_some());
    })
    .unwrap();
    answer(&markets, &day, Some(answered(96, HOUR / 4, now_ms())), cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(chart.read(cx).drawn_chart().0, "chart");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_record_shorter_than_the_period_is_drawn_and_says_where_it_begins(cx: &mut TestAppContext) {
    let (window, markets, chart, _dir) = option_chart(cx, PUT, MarketPeriod::Month, true);
    // Three 8h bars: a day of record in a 30D chart.
    answer(
        &markets,
        &key(PUT, MarketPeriod::Month),
        Some(answered(3, 8 * HOUR, now_ms())),
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(chart.read(cx).drawn_chart().0, "chart");
        assert!(window.try_find("option-chart-note").is_some());
        let note = chart.read(cx).drawn_note().unwrap();
        assert!(note.starts_with("Recorded since"), "{note}");
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_expired_options_chart_shows_its_candles_up_to_expiry_and_says_so(cx: &mut TestAppContext) {
    let (window, markets, chart, _dir) = option_chart(cx, OLD_PUT, MarketPeriod::Day, true);
    let expiry_ms = (OLD_EXPIRY_MICROS / 1_000) as u64;
    answer(
        &markets,
        &key(OLD_PUT, MarketPeriod::Day),
        Some(answered(96, HOUR / 4, expiry_ms - 1)),
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        markets.update(cx, |view, cx| {
            view.quote_option(
                OLD_PUT,
                OptionQuote {
                    mark: Some(d("999")),
                    ..Default::default()
                },
                cx,
            )
        });
        window.render_frame(cx);
        assert_eq!(chart.read(cx).drawn_chart().0, "chart");
        assert!(window.try_find("option-chart-note").is_some());
        let note = chart.read(cx).drawn_note().unwrap();
        assert!(note.starts_with("Expired"), "{note}");
        let model = markets.read(cx).model();
        let candles = model
            .read(cx)
            .chart_view_for_test(&key(OLD_PUT, MarketPeriod::Day));
        assert_ne!(
            candles.last().unwrap().close,
            d("999"),
            "an expired option's chart takes no live mark"
        );
    })
    .unwrap();
}

/// A workspace with a detail panel of `market`, galata-markets following a
/// list holding the live put and the expired one.
fn option_detail(
    cx: &mut TestAppContext,
    market: &str,
) -> (
    gpui_kit::WindowHandle<gpui_kit::base::Root>,
    Entity<Markets>,
    Entity<crate::markets::DetailPanel>,
    tempfile::TempDir,
) {
    let (window, _desk, markets, _keys, dir) = workspace_with(cx, &["BTC"], |panel, w, cx| {
        DockLayout::h_split().child(panel(PanelKind::Detail, Some(market), w, cx), None)
    });
    let detail = cx.update(|cx| panels_of::<crate::markets::DetailPanel>(&markets, cx)[0].clone());
    cx.update(|cx| {
        markets.update(cx, |view, cx| {
            view.share(
                Some(vec![
                    option_row(PUT, EXPIRY_MICROS, false),
                    option_row(OLD_PUT, OLD_EXPIRY_MICROS, true),
                ]),
                None,
                cx,
            );
            view.set_snapshot(snapshot(&["BTC"], &["BTC"]), cx);
        })
    });
    (window, markets, detail, dir)
}

#[gpui_kit::test]
fn a_detail_panel_following_an_option_shows_its_detail_and_no_order_control(
    cx: &mut TestAppContext,
) {
    let (window, markets, detail, _dir) = option_detail(cx, "BTC");
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("market-detail").is_some(), "BTC's detail");
        assert!(window.try_find("trade-buy").is_some());
        // Selected on its channel: the link sets the panel's market.
        detail.update(cx, |d, cx| d.set_market(Some(put()), cx));
        window.render_frame(cx);
        assert!(
            window.try_find("option-panel").is_some(),
            "the option's detail"
        );
        assert!(
            window.try_find("market-detail").is_none(),
            "no oracle, premium or funding"
        );
        assert!(window.try_find("trade-buy").is_none(), "no Buy / Long");
        assert!(window.try_find("trade-sell").is_none(), "no Sell / Short");
        assert!(
            window.try_find("option-waiting").is_some(),
            "figures not yet arrived: placeholders"
        );
        markets.update(cx, |view, cx| {
            view.quote_option(
                PUT,
                OptionQuote {
                    price: Some(d("1515")),
                    mark: Some(d("1512.4")),
                    iv: Some(d("0.52")),
                    delta: Some(d("-0.31")),
                    ..Default::default()
                },
                cx,
            )
        });
        window.render_frame(cx);
        assert!(window.try_find("option-waiting").is_none(), "filled");
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_expired_option_shows_its_terms_and_that_it_has_expired(cx: &mut TestAppContext) {
    let coin = format!("derive-xyz/{OLD_PUT}");
    let (window, _markets, _detail, _dir) = option_detail(cx, &coin);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("option-panel").is_some());
        assert!(
            window.try_find("option-expired").is_some(),
            "says it has expired"
        );
        assert!(
            window.try_find("option-waiting").is_none(),
            "and waits for no figures"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_unwatched_option_a_panel_shows_has_its_figures_read(cx: &mut TestAppContext) {
    // A remembered layout's detail panel names an option no longer watched.
    let coin = "derive-xyz/BTC-20301227-70000-P";
    let (_window, markets, detail, _dir) = option_detail(cx, coin);
    cx.update(|cx| {
        let model = markets.read(cx).model();
        assert!(
            model
                .read(cx)
                .quoted_option_names()
                .contains(&"BTC-20301227-70000-P".to_string()),
            "{:?}",
            model.read(cx).quoted_option_names()
        );
        detail.update(cx, |d, cx| d.set_market(Some(MarketId::new("BTC")), cx));
        assert!(
            !model
                .read(cx)
                .quoted_option_names()
                .contains(&"BTC-20301227-70000-P".to_string()),
            "no panel shows it: no longer read"
        );
    });
}

#[gpui_kit::test]
fn the_ticket_keeps_its_market_when_an_option_is_selected_on_its_channel(cx: &mut TestAppContext) {
    use crate::portfolio::Staged;
    let (window, desk, markets, _keys, _dir) =
        workspace_with(cx, &["BTC", "ETH"], |panel, w, cx| {
            DockLayout::h_split().child(panel(PanelKind::Ticket, None, w, cx), None)
        });
    let staged = std::rc::Rc::new(Staged::new(Ok(())));
    let portfolio = cx.update(|cx| desk.read(cx).portfolio_view().unwrap());
    cx.update(|cx| portfolio.update(cx, |p, _| p.use_trading(staged.clone())));
    let _ = markets;
    cx.update_window(window.into(), |_, window, cx| {
        portfolio.update(cx, |p, cx| {
            p.show_ticket_market(MarketId::new("ETH"), window, cx)
        });
        assert_eq!(
            portfolio.read(cx).ticket_open().map(|t| t.0),
            Some("ETH".into())
        );
        // What a link does when the channel's market becomes an option.
        portfolio.update(cx, |p, cx| p.show_ticket_market(put(), window, cx));
        portfolio.update(cx, |p, cx| p.fill_ticket_limit(put(), d("100"), window, cx));
        assert_eq!(
            portfolio.read(cx).ticket_open(),
            Some(("ETH".into(), true, true)),
            "still ETH, still at market"
        );
    })
    .unwrap();
    assert!(staged.placed.borrow().is_empty(), "nothing is sent");
}

// ---- The option position panel --------------------------------------------

/// An option the venue names `name`, with its strike and right.
fn option_terms(name: &str, strike: &str, right: &str, expiry_micros: i64, expired: bool) -> Row {
    serde_json::from_value(serde_json::json!({
        "key": format!("derive-xyz.main.{name}"), "venue": "derive-xyz", "ticker": name,
        "venue_name": name, "kind": "option", "pinned": false, "underlying": "ETH",
        "strike": strike, "expiry_micros": expiry_micros, "right": right,
        "expired": expired
    }))
    .unwrap()
}

const SHORT_PUT: &str = "ETH-20301227-1600-P";
const LONG_CALL: &str = "ETH-20301227-1900-C";
const SETTLING_PUT: &str = "ETH-20261127-1600-P";

/// One subaccount's `now`: `amount` of `instrument` at `entry`.
#[allow(clippy::too_many_arguments)]
fn holding(
    instrument: &str,
    amount: &str,
    entry: &str,
    mark: &str,
    upnl: &str,
    delta: &str,
) -> serde_json::Value {
    let value = (d(amount) * d(mark)).to_string();
    serde_json::json!({"rows": [{
        "ticker": instrument, "instrument_type": "option", "amount": amount,
        "average_price": entry, "mark_price": mark, "mark_value": value,
        "unrealised_pnl": upnl, "delta": delta, "gamma": "0.00084", "vega": "2.72",
        "theta": "-0.82", "initial_margin": "1104", "maintenance_margin": "756"
    }]})
}

/// A Derive book of subaccounts, each with its `now` and fills.
fn book(
    subaccounts: &[(&str, serde_json::Value, serde_json::Value)],
    fills: Option<Vec<(&str, serde_json::Value)>>,
) -> galata_desk_core::market::option_positions::DeriveBook {
    use galata_desk_core::market::option_positions::{
        DeriveBook, sort_fills, take_fills, take_now,
    };
    let mut book = DeriveBook {
        aliases: subaccounts.iter().map(|(a, _, _)| a.to_string()).collect(),
        ..DeriveBook::default()
    };
    for (alias, positions, orders) in subaccounts {
        take_now(
            &mut book,
            alias,
            &serde_json::json!({"kinds": {"position_state": positions, "orders": orders}}),
        );
    }
    book.fills = fills.map(|all| {
        let mut out = std::collections::BTreeMap::new();
        for (alias, answer) in all {
            take_fills(&mut out, alias, &answer);
        }
        sort_fills(&mut out);
        out
    });
    book
}

fn no_orders() -> serde_json::Value {
    serde_json::json!({"rows": []})
}

/// A workspace with a position panel of `name`, `width` wide, the list
/// holding the three options, and the index at 1,665.85.
fn option_position(
    cx: &mut TestAppContext,
    name: &str,
    width: Option<f32>,
) -> (
    gpui_kit::WindowHandle<gpui_kit::base::Root>,
    Entity<Markets>,
    Entity<crate::markets::PositionPanel>,
    tempfile::TempDir,
) {
    let coin = format!("derive-xyz/{name}");
    let (window, _desk, markets, _keys, dir) = workspace_with(cx, &["BTC"], |panel, w, cx| {
        DockLayout::h_split()
            .child(
                panel(PanelKind::Position, Some(&coin), w, cx),
                width.map(gpui_kit::px),
            )
            .child(panel(PanelKind::Chart, Some("BTC"), w, cx), None)
    });
    let position =
        cx.update(|cx| panels_of::<crate::markets::PositionPanel>(&markets, cx)[0].clone());
    cx.update(|cx| {
        markets.update(cx, |view, cx| {
            view.share(
                Some(vec![
                    option_terms(SHORT_PUT, "1600", "put", EXPIRY_MICROS, false),
                    option_terms(LONG_CALL, "1900", "call", EXPIRY_MICROS, false),
                    option_terms(SETTLING_PUT, "1600", "put", OLD_EXPIRY_MICROS, true),
                ]),
                None,
                cx,
            );
            view.set_snapshot(snapshot(&["BTC"], &["BTC"]), cx);
            for option in [SHORT_PUT, LONG_CALL] {
                view.quote_option(
                    option,
                    OptionQuote {
                        index: Some(d("1665.85")),
                        ..Default::default()
                    },
                    cx,
                );
            }
            view.quote_option(
                SETTLING_PUT,
                OptionQuote {
                    index: Some(d("1612.40")),
                    ..Default::default()
                },
                cx,
            );
        })
    });
    (window, markets, position, dir)
}

fn give(
    markets: &Entity<Markets>,
    book: Option<galata_desk_core::market::option_positions::DeriveBook>,
    cx: &mut TestAppContext,
) {
    cx.update(|cx| {
        let model = markets.read(cx).model();
        model.update(cx, |m, cx| m.set_derive_for_test(book, cx));
    });
}

fn label(window: &gpui_kit::Window, id: &'static str) -> String {
    window.find(id).label().unwrap_or_default().to_string()
}

/// alpha_s1 short 3 at 158, beta_s3 short 2 at 154.25, a resting buy, and
/// eight fills over the window.
fn short_put_book() -> galata_desk_core::market::option_positions::DeriveBook {
    let fill = |side: &str, size: &str, price: &str, pnl: &str, days_ago: u64| {
        let at = (now_ms() - days_ago * 86_400_000) * 1_000;
        serde_json::json!({"ticker": SHORT_PUT, "side": side, "size": size, "price": price,
            "closed_pnl": pnl, "at_micros": at})
    };
    book(
        &[
            (
                "alpha_s1",
                holding(SHORT_PUT, "-3", "158", "114.1", "131.7", "-0.379"),
                serde_json::json!({"rows": [{"ticker": SHORT_PUT, "side": "bid", "order_type": "limit",
                    "size": "2", "remaining": "2", "limit_price": "95"}]}),
            ),
            (
                "beta_s3",
                holding(SHORT_PUT, "-2", "154.25", "114.1", "80.3", "-0.379"),
                no_orders(),
            ),
        ],
        Some(vec![
            (
                "alpha_s1",
                serde_json::json!({"rows": [
                    fill("bid", "1", "121", "37", 5), fill("ask", "2", "156", "0", 9),
                    fill("ask", "2", "160", "0", 11), fill("ask", "1", "150", "0", 20),
                    fill("bid", "1", "140", "10", 25)]}),
            ),
            (
                "beta_s3",
                serde_json::json!({"rows": [
                    fill("ask", "2", "154.25", "0", 3), fill("bid", "2", "88.1", "41.8", 18),
                    fill("ask", "2", "109", "0", 28)]}),
            ),
        ]),
    )
}

#[gpui_kit::test]
fn a_short_put_held_in_two_subaccounts_is_summed_read_only(cx: &mut TestAppContext) {
    let (window, markets, _position, _dir) = option_position(cx, SHORT_PUT, None);
    give(&markets, Some(short_put_book()), cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        assert_eq!(label(window, "position-side"), "Short 5");
        assert_eq!(label(window, "option-held-in"), "Derive \u{b7} 2 accounts");
        let size = label(window, "position-size");
        assert!(size.starts_with("-5") && size.contains("570.50"), "{size}");
        let pnl = label(window, "position-pnl");
        assert!(
            pnl.contains("212.00") && pnl.contains("27.1%") && pnl.ends_with("of premium"),
            "{pnl}"
        );
        assert_eq!(label(window, "option-break-even"), "1,443.50");
        let delta = label(window, "Delta");
        assert!(
            delta.contains("+37.9%") && delta.contains("+$3,156.79"),
            "{delta}"
        );
        assert!(
            window.try_find("option-margin").is_some(),
            "a short's margin"
        );
        assert!(window.try_find(("by-account", 0usize)).is_some());
        assert!(window.try_find(("by-account", 1usize)).is_some());
        assert!(
            window.try_find("position-alerts").is_none(),
            "no alert bell"
        );
        assert!(window.try_find("option-read-only").is_some());
        // The resting order, listed, with nothing to cancel it.
        assert!(window.try_find(("option-order", 0usize)).is_some());
        assert!(window.try_find("cancel-order").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_five_newest_of_many_fills_are_listed_newest_first(cx: &mut TestAppContext) {
    let (window, markets, _position, _dir) = option_position(cx, SHORT_PUT, None);
    give(&markets, Some(short_put_book()), cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find(("option-trade", 4usize)).is_some());
        assert!(
            window.try_find(("option-trade", 5usize)).is_none(),
            "five, of eight"
        );
        assert_eq!(label(window, "option-trades-note"), "last 5 \u{b7} 31 days");
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_long_call_in_one_subaccount_shows_its_cost_and_no_margin(cx: &mut TestAppContext) {
    let (window, markets, _position, _dir) = option_position(cx, LONG_CALL, None);
    let fill = |size: &str, price: &str, days_ago: u64| {
        serde_json::json!({"ticker": LONG_CALL, "side": "bid", "size": size, "price": price,
            "closed_pnl": "0", "at_micros": (now_ms() - days_ago * 86_400_000) * 1_000})
    };
    give(
        &markets,
        Some(book(
            &[(
                "alpha_s1",
                holding(LONG_CALL, "10", "52.4", "67.9", "155", "0.3169"),
                no_orders(),
            )],
            Some(vec![(
                "alpha_s1",
                serde_json::json!({"rows": [fill("4", "55.85", 6), fill("6", "50.10", 8)]}),
            )]),
        )),
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(label(window, "position-side"), "Long 10");
        assert!(label(window, "position-pnl").ends_with("of cost"));
        assert_eq!(label(window, "option-break-even"), "1,952.40");
        assert!(
            window.try_find("option-margin").is_none(),
            "a long has none"
        );
        assert!(
            window.try_find("option-by-account").is_none(),
            "one subaccount"
        );
        assert_eq!(
            label(window, "option-held-in"),
            "alpha_s1",
            "named in the header"
        );
        assert_eq!(label(window, "option-trades-note"), "2 in 31 days");
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_option_no_subaccount_holds_is_flat_with_its_history(cx: &mut TestAppContext) {
    let (window, markets, _position, _dir) = option_position(cx, SHORT_PUT, None);
    let fill = |side: &str, price: &str, pnl: &str, days_ago: u64| {
        serde_json::json!({"ticker": SHORT_PUT, "side": side, "size": "3", "price": price,
            "closed_pnl": pnl, "at_micros": (now_ms() - days_ago * 86_400_000) * 1_000})
    };
    give(
        &markets,
        Some(book(
            &[
                ("alpha_s1", serde_json::json!({"rows": []}), no_orders()),
                ("beta_s3", serde_json::json!({"rows": []}), no_orders()),
            ],
            Some(vec![(
                "alpha_s1",
                serde_json::json!({"rows": [fill("ask", "129.2", "0", 15), fill("bid", "101.2", "84", 12)]}),
            )]),
        )),
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(label(window, "position-side"), "Flat");
        assert!(window.try_find("position-flat").is_some());
        assert!(
            window.try_find(("option-trade", 1usize)).is_some(),
            "both trades"
        );
        assert!(window.try_find("option-greeks").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn without_account_access_the_panel_says_so_and_offers_settings(cx: &mut TestAppContext) {
    let (window, markets, _position, _dir) = option_position(cx, SHORT_PUT, None);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.try_find("option-position-loading").is_some(),
            "placeholders until galata-markets answers"
        );
    })
    .unwrap();
    give(&markets, None, cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("option-position-unavailable").is_some());
        assert!(window.try_find("option-position-settings").is_some());
        assert!(window.try_find("position-alerts").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_expired_held_option_shows_its_settlement(cx: &mut TestAppContext) {
    let (window, markets, _position, _dir) = option_position(cx, SETTLING_PUT, None);
    give(
        &markets,
        Some(book(
            &[(
                "alpha_s1",
                holding(SETTLING_PUT, "-5", "156.5", "0", "0", "0"),
                no_orders(),
            )],
            Some(vec![]),
        )),
        cx,
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(label(window, "position-side"), "Settling");
        assert!(window.try_find("option-settling").is_some());
        assert!(window.try_find("option-greeks").is_none(), "no greeks");
        assert!(window.try_find("option-margin").is_none(), "no margin");
        let settled = window.find("option-if-settled");
        assert!(settled.bounds().size.width > gpui_kit::px(0.));
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_narrow_panel_stacks_the_greeks_two_by_two(cx: &mut TestAppContext) {
    let (window, markets, _position, _dir) = option_position(cx, SHORT_PUT, Some(300.));
    give(&markets, Some(short_put_book()), cx);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.render_frame(cx);
        let (delta, gamma, vega) = (
            window.find("Delta").bounds(),
            window.find("Gamma").bounds(),
            window.find("Vega").bounds(),
        );
        assert_eq!(delta.top(), gamma.top(), "two in a row");
        assert!(
            vega.top() > delta.bottom() - gpui_kit::px(1.),
            "the next two below"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_derive_subaccounts_are_read_only_while_a_position_panel_shows_an_option(
    cx: &mut TestAppContext,
) {
    let (_window, markets, position, _dir) = option_position(cx, SHORT_PUT, None);
    cx.update(|cx| {
        let model = markets.read(cx).model();
        assert!(model.read(cx).derive_read());
        position.update(cx, |p, cx| p.set_market(Some(MarketId::new("BTC")), cx));
        assert!(!model.read(cx).derive_read(), "no option shown: not read");
    });
}
