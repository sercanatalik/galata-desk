//! The Risk section: the book's risk as galata-markets serves it. The view
//! is given snapshots directly, as its feed would hand them over, on a fixed
//! clock; nothing in a test reaches galata-markets.

use std::sync::Arc;

use galata_desk_core::risk::{BookRisk, RiskError, RiskSnapshot};
use gpui_kit::test::{TestQueryExt, TestWindowExt};
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use super::watcher::open_tall;
use crate::desk::Desk;
use crate::risk::Risk;

const NOW: u64 = 1_794_873_600_000;

/// An invented book: two factors, one limit set.
fn measured(minutes_ago: u64) -> BookRisk {
    let at = (NOW - minutes_ago * 60_000) * 1000;
    serde_json::from_str(&format!(
        r#"{{"position": 12, "measurement": {{"schema": 1, "measured_at": {at},
        "var_99_usd": 1250.4, "returns": 399, "gross_usd": 48210.75,
        "factors": [{{"factor": "ETH", "exposure_usd": -18210.75, "component_var_usd": 345.1, "share_pct": 27.6}},
                    {{"factor": "BTC", "exposure_usd": 30000.0, "component_var_usd": 905.3, "share_pct": 72.4}}],
        "unmeasured": [],
        "limits": {{"var_99": {{"state": "within", "figure": 1250.4, "limit": 5000.0}},
                    "gross": {{"state": "not_set"}}}},
        "proxy": "Derive options count by their stated delta"}}}}"#
    ))
    .unwrap()
}

fn unmeasured() -> BookRisk {
    let at = (NOW - 60_000) * 1000;
    serde_json::from_str(&format!(
        r#"{{"position": 13, "measurement": {{"measured_at": {at}, "var_99_usd": null,
        "gross_usd": 12000.0, "factors": [{{"factor": "NVDA", "exposure_usd": 12000.0}}],
        "unmeasured": [{{"what": "NVDA", "why": "no daily history"}}],
        "limits": {{"var_99": {{"state": "unmeasured"}}}}}}}}"#
    ))
    .unwrap()
}

/// An invented schema 2 book: HYPE held as spot and perpetual, ETH as a
/// perpetual against short options, and USDC as collateral.
fn schema_2() -> BookRisk {
    let at = (NOW - 60_000) * 1000;
    serde_json::from_str(&format!(
        r#"{{"position": 20, "measurement": {{"schema": 2, "measured_at": {at},
        "var_99_usd": 300.0, "returns": 399, "gross_usd": 9600.0,
        "factors": [{{"factor": "HYPE", "exposure_usd": 6000.0, "component_var_usd": 290.0, "share_pct": 96.7}},
                    {{"factor": "ETH", "exposure_usd": 400.0, "component_var_usd": 10.0, "share_pct": 3.3}}],
        "unmeasured": [], "limits": {{}},
        "breakdown": [
          {{"factor": "ETH", "spot_usd": 0.0, "perp_usd": 2000.0, "options_usd": -1600.0, "net_usd": 400.0,
            "legs": [{{"venue": "derive-xyz", "account": "s1", "instrument": "ETH-PERP", "leg": "perp", "units": 1.0, "usd": 2000.0}},
                     {{"venue": "derive-xyz", "account": "s1", "instrument": "ETH-20261225-2000-C", "leg": "option", "units": -0.8, "usd": -1600.0}}]}},
          {{"factor": "HYPE", "spot_usd": 4000.0, "perp_usd": 2000.0, "options_usd": 0.0, "net_usd": 6000.0,
            "legs": [{{"venue": "hyperliquid", "account": "acct", "instrument": "HYPE", "leg": "spot", "units": 100.0, "usd": 4000.0}},
                     {{"venue": "hyperliquid", "account": "acct", "instrument": "HYPE", "leg": "perp", "units": 50.0, "usd": 2000.0}}]}}],
        "options": {{"gamma_loss_99_usd": 195.0, "vega_loss_usd": 300.0, "vega_shock_points": 5.0,
          "underlyings": [{{"factor": "ETH", "gamma": -0.02, "vega": -60.0, "gamma_loss_99_usd": 195.0, "vega_loss_usd": 300.0}}],
          "unmeasured": []}},
        "stablecoins": [{{"venue": "derive-xyz", "account": "s1", "asset": "USDC", "amount": 5000.0}}]}}}}"#
    ))
    .unwrap()
}

/// Open the development environment and go to its Risk.
fn go_to_risk(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<Root>,
    Entity<Desk>,
    Entity<Risk>,
    tempfile::TempDir,
) {
    let (window, desk, dir) = open_tall(cx);
    let risk = cx
        .update_window(window.into(), |_, window, cx| {
            window.render_frame(cx);
            let risk = desk.read(cx).risk_view().unwrap();
            risk.update(cx, |view, _| view.set_clock(Arc::new(|| NOW)));
            desk.update(cx, |desk, cx| desk.show_room(crate::desk::Room::Risk, cx));
            risk
        })
        .unwrap();
    redraw(cx, window);
    (window, desk, risk, dir)
}

fn give(cx: &mut TestAppContext, window: WindowHandle<Root>, risk: &Entity<Risk>, s: RiskSnapshot) {
    cx.update_window(window.into(), |_, _, cx| {
        risk.update(cx, |view, cx| view.set_snapshot(s, cx));
    })
    .unwrap();
    redraw(cx, window);
}

fn redraw(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
}

fn answered(book: BookRisk) -> RiskSnapshot {
    RiskSnapshot {
        book: Some(book),
        problem: None,
        reached_ms: Some(NOW),
        asked: true,
    }
}

#[gpui_kit::test]
fn a_measured_book_shows_its_figures_factors_limits_and_time(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(measured(3)));
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert_eq!(d.state, "measured");
        assert_eq!(
            d.cards,
            vec![
                "1-day VaR 99%: $1,250",
                "Gross exposure: $48,211",
                "Largest factor: BTC 72%",
            ]
        );
        // Largest exposure first.
        assert_eq!(d.factors, vec!["BTC +$30,000 72.4%", "ETH -$18,211 27.6%"]);
        assert_eq!(
            d.limits,
            vec![
                "Gross exposure: not set",
                "1-day VaR 99%: within: $1,250 of $5,000"
            ]
        );
        assert_eq!(d.measured, "Measured 3 minutes ago.");
        assert!(d.reasons.is_empty());
        assert!(window.try_find("risk-unmeasured").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_unmeasured_book_names_what_and_why_and_shows_no_var(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(unmeasured()));
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert_eq!(d.state, "unmeasured");
        assert_eq!(d.reasons, vec!["NVDA: no daily history"]);
        assert_eq!(d.cards[0], "1-day VaR 99%: \u{2014}");
        assert!(window.try_find("risk-unmeasured").is_some());
        assert_eq!(d.limits, vec!["1-day VaR 99%: unmeasured"]);
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_old_measurement_says_so_and_a_failed_read_keeps_the_last(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(
        cx,
        window,
        &risk,
        RiskSnapshot {
            problem: Some(RiskError::Unreachable),
            ..answered(measured(40))
        },
    );
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert_eq!(d.state, "measured");
        assert!(
            d.measured.contains("galata-risk may have stopped"),
            "{}",
            d.measured
        );
        assert_eq!(d.problem, "galata-markets did not answer.");
        assert!(window.try_find("risk-stale").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn with_no_answer_risk_says_why_and_shows_no_figure(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    for (problem, state) in [
        (RiskError::NotAdmitted, "unreachable"),
        (RiskError::NotMeasured, "not-measured"),
    ] {
        give(
            cx,
            window,
            &risk,
            RiskSnapshot {
                book: None,
                problem: Some(problem),
                reached_ms: None,
                asked: true,
            },
        );
        cx.update_window(window.into(), |_, _, cx| {
            let d = risk.read(cx).drawn();
            assert_eq!(d.state, state);
            assert!(d.cards.is_empty());
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn no_control_on_the_risk_screen_trades(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(measured(1)));
    cx.update_window(window.into(), |_, window, _| {
        for forbidden in [
            "Trade", "Buy", "Sell", "Close", "Cancel", "Deposit", "Withdraw", "Transfer",
        ] {
            assert!(
                window.find_all_by_label(forbidden).is_empty(),
                "a `{forbidden}` control is in a read-only section"
            );
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn spot_and_perpetual_on_one_ticker_show_each_leg_and_the_net(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(schema_2()));
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert_eq!(
            d.basis,
            vec![
                "HYPE spot +$4,000 perp +$2,000 options $0 net +$6,000",
                "ETH spot $0 perp +$2,000 options -$1,600 net +$400",
            ]
        );
        assert!(
            d.legs
                .contains(&"HYPE hyperliquid/acct HYPE spot +$4,000".to_string()),
            "{:?}",
            d.legs
        );
        assert!(
            d.legs
                .contains(&"HYPE hyperliquid/acct HYPE perp +$2,000".to_string())
        );
        assert_eq!(d.stablecoins, vec!["derive-xyz/s1 USDC 5,000"]);
        assert!(d.not_measured.is_empty());
        assert!(window.try_find("risk-basis").is_some());
        assert!(window.try_find("risk-stablecoins").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn options_held_show_gamma_and_vega_beside_the_var(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(schema_2()));
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert_eq!(
            d.cards[0], "1-day VaR 99%: $300",
            "the VaR is unchanged by them"
        );
        assert!(
            d.cards.contains(&"Gamma loss 99%: $195".to_string()),
            "{:?}",
            d.cards
        );
        assert!(
            d.cards.contains(&"Vega loss +5 vol: $300".to_string()),
            "{:?}",
            d.cards
        );
        assert_eq!(
            d.options,
            vec!["ETH gamma $195 vega $300", "Total gamma $195 vega $300"]
        );
        assert!(window.try_find("risk-options").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_schema_1_measurement_states_the_breakdown_as_not_measured(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(measured(1)));
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert_eq!(d.state, "measured");
        assert_eq!(
            d.cards.len(),
            3,
            "VaR, gross and factor only: {:?}",
            d.cards
        );
        assert!(
            d.not_measured.contains("not measured"),
            "{}",
            d.not_measured
        );
        assert!(d.basis.is_empty() && d.options.is_empty());
        assert!(window.try_find("risk-basis-not-measured").is_some());
        assert!(window.try_find("risk-basis").is_none());
    })
    .unwrap();
}

/// An invented schema 3 book: the schema 2 book, with ETH's options measured
/// non-linearly (the option-risk spec's hedged straddle) and BTC's options
/// unmeasured for want of pricing, and one put awaiting settlement.
fn schema_3() -> BookRisk {
    let mut book = schema_2();
    book.measurement.schema = 3;
    let expiry = (NOW + 4 * 86_400_000 + 18 * 3_600_000) * 1000;
    book.measurement.option_risk = Some(
        serde_json::from_str(&format!(
            r#"{{"shocks": [-0.1, 0.0, 0.1],
            "underlyings": [
              {{"factor": "BTC", "mark": 60000.0,
                "greeks_usd": {{"delta": 24000.0, "gamma_1pct": -1440.0, "vega_point": -90.0, "theta_day": 40.0}},
                "ladder": null, "expiries": null,
                "unmeasured": [{{"what": "derive-xyz/s1 BTC-20261225-60000-P", "why": "capture serves no pricing for it"}}]}},
              {{"factor": "ETH", "mark": 2000.0,
                "greeks_usd": {{"delta": -663.0, "gamma_1pct": -1920.0, "vega_point": -22.0, "theta_day": 78.0}},
                "ladder": {{"spot": [1800.0, 2000.0, 2200.0],
                  "options_delta_usd": [14040.0, -663.0, -16839.0], "net_delta_usd": [23040.0, 9337.0, -5839.0],
                  "pnl_usd": [-1828.0, 0.0, 108.0], "gamma_1pct_usd": [-815.0, -1919.0, -1042.0],
                  "options_delta_usd_at_zero_venue": -663.0}},
                "expiries": [{{"expiry_micros": {expiry}, "left_seconds": 410400, "contracts": -20.0,
                  "delta_usd": -663.0, "gamma_1pct_usd": -1920.0, "vega_point_usd": -22.0, "theta_day_usd": 78.0}}],
                "unmeasured": []}}],
            "totals_usd": {{"delta": 23337.0, "gamma_1pct": -3360.0, "vega_point": -112.0, "theta_day": 118.0}},
            "awaiting_settlement": [{{"name": "derive-xyz/s1 ETH-20261129-1800-P", "amount": 3.0}}]}}"#
        ))
        .unwrap(),
    );
    book
}

#[gpui_kit::test]
fn an_underlyings_option_risk_shows_greeks_ladders_and_expiries(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(schema_3()));
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert_eq!(
            d.greeks[1],
            "ETH delta -$663 gamma/1% -$1,920 vega/vol -$22 theta/day +$78"
        );
        assert_eq!(
            d.ladder,
            vec![
                "ETH -10% spot $1,800 net +$23,040 options +$14,040 pnl -$1,828 gamma -$815",
                "ETH 0 spot $2,000 net +$9,337 options -$663 pnl $0 gamma -$1,919",
                "ETH +10% spot $2,200 net -$5,839 options -$16,839 pnl +$108 gamma -$1,042",
            ]
        );
        assert_eq!(d.expiries.len(), 1);
        assert!(
            d.expiries[0].contains("4d 18h -20 -$663"),
            "{}",
            d.expiries[0]
        );
        assert_eq!(d.settling, vec!["derive-xyz/s1 ETH-20261129-1800-P 3"]);
        assert!(window.try_find("risk-option-risk-ETH").is_some());
        assert!(window.try_find("risk-ladder-ETH").is_some());
        assert_eq!(d.cards[0], "1-day VaR 99%: $300", "the VaR is unchanged");
    })
    .unwrap();
}

#[gpui_kit::test]
fn ladders_unmeasured_for_one_underlying_name_why(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(schema_3()));
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert_eq!(
            d.greeks[0], "BTC delta +$24,000 gamma/1% -$1,440 vega/vol -$90 theta/day +$40",
            "its greeks are still shown"
        );
        assert_eq!(
            d.option_reasons,
            vec!["BTC derive-xyz/s1 BTC-20261225-60000-P: capture serves no pricing for it"]
        );
        assert!(
            d.ladder.iter().all(|l| l.starts_with("ETH")),
            "no BTC ladder"
        );
        assert!(window.try_find("risk-option-risk-BTC").is_some());
        assert!(window.try_find("risk-ladder-BTC").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_schema_2_measurement_states_the_option_risk_as_not_measured(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(schema_2()));
    cx.update_window(window.into(), |_, window, cx| {
        let d = risk.read(cx).drawn();
        assert!(!d.options.is_empty(), "its option losses still show");
        assert!(
            d.option_risk_not_measured.contains("not measured"),
            "{}",
            d.option_risk_not_measured
        );
        assert!(d.greeks.is_empty() && d.ladder.is_empty());
        assert!(window.try_find("risk-option-risk-not-measured").is_some());
    })
    .unwrap();
}

// ---- add-strategy-risk ------------------------------------------------------------

/// An invented book of VaR 1,000: `trend` 1,500 of it, `carry` hedging 500.
fn with_strategies(unmeasured_strategy: bool) -> BookRisk {
    let mut book = measured(1);
    let m = &mut book.measurement;
    m.var_99_usd = Some(1000.0);
    let s: serde_json::Value = if unmeasured_strategy {
        serde_json::json!({"strategies": [], "diversification_usd": null,
            "strategies_unmeasured": [{"what": "derive-xyz/s1 ETH-20261225-2000-C",
                                       "why": "its venue states no delta for it"}]})
    } else {
        serde_json::json!({"strategies": [
            {"strategy": "carry", "exposure_usd": {"BTC": -20000.0}, "var_alone_usd": 500.0,
             "var_share_usd": -500.0, "share_pct": -50.0},
            {"strategy": "trend", "exposure_usd": {"BTC": 60000.0}, "var_alone_usd": 1500.0,
             "var_share_usd": 1500.0, "share_pct": 150.0}],
            "diversification_usd": 1000.0, "strategies_unmeasured": []})
    };
    m.strategies = serde_json::from_value(s["strategies"].clone()).unwrap();
    m.diversification_usd = s["diversification_usd"].as_f64();
    m.strategies_unmeasured = serde_json::from_value(s["strategies_unmeasured"].clone()).unwrap();
    book
}

#[gpui_kit::test]
fn two_strategies_are_listed_a_hedge_said_as_such(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(with_strategies(false)));
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find("risk-strategies").is_some());
        let drawn = risk.read(cx).drawn();
        assert_eq!(
            drawn.strategies,
            vec![
                "trend $1,500 $1,500 150.0%".to_string(),
                "carry $500 -$500 hedges -50.0%".to_string(),
            ]
        );
        assert_eq!(drawn.diversification, "Diversification $1,000");
        assert!(drawn.strategy_reasons.is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_unmeasured_strategy_is_named_with_no_figures(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(with_strategies(true)));
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find("risk-strategies").is_some());
        let drawn = risk.read(cx).drawn();
        assert!(drawn.strategies.is_empty());
        assert_eq!(
            drawn.strategy_reasons,
            vec!["derive-xyz/s1 ETH-20261225-2000-C: its venue states no delta for it".to_string()]
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_measurement_without_strategies_shows_no_table(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(measured(1)));
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find("risk-strategies").is_none());
    })
    .unwrap();
}

// ---- Risk at a glance (`redesign-desk-risk`) ----------------------------------

fn glance(var: f64, limit: f64, books: bool) -> BookRisk {
    let at = (NOW - 60_000) * 1000;
    let books = if books {
        r#", "books": {"groups": [
            {"name": "Main", "configured": ["hyperliquid/example-main"], "accounts": ["hyperliquid/example-main"],
             "gross_usd": 30000.0, "net_usd": 8000.0, "var_alone_usd": 400.0, "share_pct": 66.0, "vega": 0.0},
            {"name": "NonLinear", "configured": ["derive-xyz/*"], "accounts": ["derive-xyz/example-options"],
             "gross_usd": 10000.0, "net_usd": 3000.0, "var_alone_usd": 250.0, "share_pct": 34.0, "vega": 120.0}
        ], "unmeasured": []}"#
    } else {
        ""
    };
    serde_json::from_str(&format!(
        r#"{{"position": 20, "measurement": {{"schema": 1, "measured_at": {at},
        "var_99_usd": {var}, "gross_usd": 45000.0, "net_usd": 12000.0, "factors": [], "unmeasured": [],
        "limits": {{"var_99": {{"state": "within", "figure": {var}, "limit": {limit}}},
                    "gross": {{"state": "not_set"}}}}{books}}}}}"#
    ))
    .unwrap()
}

#[gpui_kit::test]
fn the_cards_state_var_against_its_limit_and_the_books_net_delta(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(glance(600.0, 1000.0, false)));
    let d = cx.update(|cx| risk.read(cx).drawn());
    assert_eq!(
        d.top[0],
        "VaR 99%, 1 day: $600 of $1,000 \u{00B7} 60% used \u{00B7} within limit"
    );
    assert_eq!(d.top[1], "Gross exposure: $45,000 \u{00B7} no limit set");
    assert_eq!(
        d.top[2],
        "Net delta: + $12,000 \u{00B7} long \u{00B7} 27% of gross"
    );
    // At 85% or more, close to the limit.
    give(cx, window, &risk, answered(glance(900.0, 1000.0, false)));
    let d = cx.update(|cx| risk.read(cx).drawn());
    assert!(
        d.top[0].ends_with("90% used \u{00B7} close to limit"),
        "{}",
        d.top[0]
    );
    // With no sub-book configured, the book is measured whole.
    assert_eq!(
        d.sub_books[0],
        "No sub-book is configured: the book is measured whole."
    );
}

#[gpui_kit::test]
fn the_book_is_shown_by_sub_book_with_its_whole_and_the_note(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(glance(600.0, 1000.0, true)));
    let d = cx.update(|cx| risk.read(cx).drawn());
    assert_eq!(
        d.sub_books[0],
        "Main \u{00B7} hyperliquid/example-main \u{00B7} gross $30,000 \u{00B7} net $8,000 \u{00B7} VaR $400 \u{00B7} vega 0"
    );
    assert!(d.sub_books[1].starts_with("NonLinear"));
    assert_eq!(
        d.sub_books[2],
        "Whole book \u{00B7} gross $45,000 \u{00B7} net $12,000 \u{00B7} VaR $600"
    );
    assert!(
        d.sub_books
            .last()
            .unwrap()
            .starts_with("Sub-book VaR does not add up")
    );
}

#[gpui_kit::test]
fn the_protection_panel_counts_or_says_unknown(cx: &mut TestAppContext) {
    let (window, _desk, risk, _dir) = go_to_risk(cx);
    give(cx, window, &risk, answered(glance(600.0, 1000.0, false)));
    cx.update(|cx| {
        risk.update(cx, |view, cx| view.set_protection(None, cx));
    });
    redraw(cx, window);
    let d = cx.update(|cx| risk.read(cx).drawn());
    assert_eq!(d.protection[0], "Positions with a stop: unknown");
    cx.update(|cx| {
        risk.update(cx, |view, cx| {
            view.set_protection(
                Some(crate::risk_overview::Protection {
                    positions: Some((4, 2)),
                    protective: Some(3),
                    halted: Some(0),
                }),
                cx,
            )
        });
    });
    redraw(cx, window);
    let d = cx.update(|cx| risk.read(cx).drawn());
    assert_eq!(
        &d.protection[..3],
        [
            "Positions with a stop: 2 of 4",
            "Protective orders resting: 3",
            "Execution accounts halted: 0"
        ]
    );
}
