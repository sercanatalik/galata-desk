//! A paper account's strategies (`add-strategy-attribution`,
//! `strategy-desk-view`): listed with their totals, drilled into down to the
//! fills, following the account's reads, and offered by the ticket. Nothing
//! here reaches galata-markets: the view is given what it would read.

use std::str::FromStr;

use galata_desk_core::market::MarketId;
use galata_desk_core::paper::{
    InstrumentRow, Instruments, Strategies, StrategyRow, strategy_fills_of,
};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};
use serde_json::json;

use super::paper::{open_with_paper, redraw, show};
use crate::portfolio::Portfolio;

fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn strategy(name: &str, total: &str) -> StrategyRow {
    StrategyRow {
        name: name.into(),
        realised: Some(d("0")),
        unrealised: Some(d(total)),
        fees: d("0"),
        funding: d("0"),
        total: Some(d(total)),
        net_exposure: d("1000"),
        stale: false,
    }
}

fn listing(rows: Vec<StrategyRow>, computed_at: i64) -> Strategies {
    Strategies {
        epoch: 1,
        computed_at,
        rows,
        total_includes_unrealised: true,
        ..Strategies::default()
    }
}

fn instrument(ticker: &str, leg: &str, size: &str) -> InstrumentRow {
    InstrumentRow {
        ticker: ticker.into(),
        leg: leg.into(),
        size: d(size),
        entry: Some(d("3000")),
        entry_unknown: false,
        opening: None,
        mark: Some(d("3000")),
        realised: Some(d("0")),
        unrealised: Some(d("0")),
        fees: d("0"),
        funding: d("0"),
        total: Some(d("0")),
        spot: if leg == "spot" { d("9000") } else { d("0") },
        perp: if leg == "perp" { d("-9000") } else { d("0") },
        options: d("0"),
        net: if leg == "spot" { d("9000") } else { d("-9000") },
        stale: false,
    }
}

/// `paper/alpha` shown, on its Strategies tab.
fn on_strategies(
    cx: &mut TestAppContext,
) -> (WindowHandle<Root>, Entity<Portfolio>, tempfile::TempDir) {
    let (window, desk, dir) = open_with_paper(cx, true);
    let view = show(cx, window, &desk, Some("alpha"));
    cx.update_window(window.into(), |_, window, cx| {
        window.within("holdings").click(3usize, cx);
    })
    .unwrap();
    redraw(cx, window);
    (window, view, dir)
}

fn give(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    view: &Entity<Portfolio>,
    s: Strategies,
) {
    cx.update_window(window.into(), |_, _, cx| {
        view.update(cx, |v, cx| v.set_strategies(s, cx));
    })
    .unwrap();
    redraw(cx, window);
}

#[gpui_kit::test]
fn three_strategies_are_listed_with_their_figures_marked_paper(cx: &mut TestAppContext) {
    let (window, view, _dir) = on_strategies(cx);
    give(
        cx,
        window,
        &view,
        listing(
            vec![
                strategy("basis-carry", "12.5"),
                strategy("hyperliquid", "-3"),
                strategy("derive-xyz", "0"),
            ],
            1_795_981_706_000_000,
        ),
    );
    cx.update_window(window.into(), |_, window, _| {
        for id in [
            "strategy-basis-carry",
            "strategy-hyperliquid",
            "strategy-derive-xyz",
        ] {
            assert!(window.try_find(id).is_some(), "{id} listed");
        }
        assert!(
            window.try_find("strategies-paper").is_some(),
            "marked PAPER"
        );
        assert!(
            window.try_find("strategies-computed").is_some(),
            "says when it was computed"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_strategy_is_drilled_into_its_instruments_and_fills(cx: &mut TestAppContext) {
    let (window, view, _dir) = on_strategies(cx);
    give(
        cx,
        window,
        &view,
        listing(vec![strategy("basis-carry", "0")], 1),
    );
    cx.update_window(window.into(), |_, window, cx| {
        window.click("strategy-basis-carry", cx);
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(view.read(cx).drill().chosen.as_deref(), Some("basis-carry"));
        view.update(cx, |v, cx| {
            v.set_instruments(
                Ok(Instruments {
                    strategy: "basis-carry".into(),
                    computed_at: 1,
                    rows: vec![
                        instrument("ETH", "perp", "-3"),
                        instrument("UETH", "spot", "3"),
                    ],
                }),
                cx,
            )
        });
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        assert!(window.try_find("instrument-ETH").is_some());
        assert!(
            window.try_find("instrument-UETH").is_some(),
            "the spot leg beside it"
        );
        window.click("instrument-ETH", cx);
    })
    .unwrap();
    redraw(cx, window);
    let fills = strategy_fills_of(&json!({"rows": [
        {"ticker": "ETH", "order_id": "7", "side": "ask", "size": "3", "price": "3000",
         "fee": "0.5", "at_micros": 2_000_000, "trade_id": "7-1"}
    ]}));
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(view.read(cx).drill().ticker.as_deref(), Some("ETH"));
        view.update(cx, |v, cx| v.set_strategy_fills(Ok(fills), cx));
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, window, _| {
        assert!(
            window.try_find("strategy-fill-0").is_some(),
            "its fill, with its order"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_figures_follow_the_accounts_reads(cx: &mut TestAppContext) {
    let (window, view, _dir) = on_strategies(cx);
    give(cx, window, &view, listing(vec![strategy("trend", "1")], 1));
    // The next read, after a fill under `trend`.
    give(
        cx,
        window,
        &view,
        listing(vec![strategy("trend", "7.25")], 2),
    );
    cx.update_window(window.into(), |_, _, cx| {
        let total = view.read(cx).strategies().unwrap().rows[0].total;
        assert_eq!(total, Some(d("7.25")));
    })
    .unwrap();
    // A stale mark is shown stale, not as a figure.
    let mut stale = strategy("trend", "0");
    stale.total = None;
    stale.unrealised = None;
    stale.stale = true;
    give(cx, window, &view, listing(vec![stale], 3));
    cx.update_window(window.into(), |_, window, cx| {
        assert!(view.read(cx).strategies().unwrap().rows[0].total.is_none());
        assert!(window.try_find("strategy-trend").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_ticket_offers_every_strategy_the_account_has_used(cx: &mut TestAppContext) {
    let (window, view, _dir) = on_strategies(cx);
    // Used before this desk opened: it came from the account, not the session.
    give(
        cx,
        window,
        &view,
        listing(vec![strategy("carry-2025", "0"), strategy("trend", "0")], 1),
    );
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |v, cx| {
            v.open_ticket(MarketId::new("HYPE"), true, window, cx)
        });
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(view.read(cx).offered_strategies(), ["carry-2025", "trend"]);
        window.click(("ticket-strategy-used", 0usize), cx);
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(
            view.read(cx).ticket_strategy_text(cx),
            Some("carry-2025".into())
        );
    })
    .unwrap();
}

// ---- add-strategy-risk ------------------------------------------------------------

fn paper_risk(text: &str) -> galata_desk_core::risk::BookRisk {
    serde_json::from_str(text).unwrap()
}

#[gpui_kit::test]
fn an_algos_account_shows_its_strategys_var(cx: &mut TestAppContext) {
    let (window, view, _dir) = on_strategies(cx);
    give(cx, window, &view, listing(vec![strategy("mm", "4")], 1));
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(
            view.read(cx).strategy_var("mm"),
            Some(("\u{2014}".to_string(), "\u{2014}".to_string())),
            "not measured yet: dashes"
        );
        view.update(cx, |v, cx| {
            v.set_paper_risk(
                Ok(paper_risk(
                    r#"{"position": 3, "measurement": {"schema": 3, "measured_at": 1795981706000000,
                    "account": "paper/algo-mm", "var_99_usd": 300.0, "unmeasured": [], "limits": {},
                    "strategies": [{"strategy": "mm", "exposure_usd": {"ETH": 6000.0},
                        "var_alone_usd": 300.0, "var_share_usd": 300.0, "share_pct": 100.0}],
                    "diversification_usd": 0.0, "strategies_unmeasured": []}}"#,
                )),
                cx,
            )
        });
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        let v = view.read(cx);
        assert_eq!(
            v.strategy_var("mm"),
            Some(("$300".to_string(), "$300".to_string()))
        );
        let line = v.account_var_line().unwrap();
        assert!(
            line.starts_with("Account VaR 99% $300, measured "),
            "{line}"
        );
        assert!(window.try_find("strategies-account-var").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn an_unmeasured_paper_account_says_so(cx: &mut TestAppContext) {
    let (window, view, _dir) = on_strategies(cx);
    give(cx, window, &view, listing(vec![strategy("mm", "4")], 1));
    cx.update_window(window.into(), |_, _, cx| {
        view.update(cx, |v, cx| {
            v.set_paper_risk(
                Ok(paper_risk(
                    r#"{"position": 4, "measurement": {"schema": 3, "measured_at": 1795981706000000,
                    "account": "paper/algo-mm", "var_99_usd": null,
                    "unmeasured": [{"what": "PURR", "why": "no daily history for this factor"}],
                    "limits": {}, "strategies": [],
                    "strategies_unmeasured": [{"what": "PURR", "why": "no daily history for this factor"}]}}"#,
                )),
                cx,
            )
        });
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        let v = view.read(cx);
        let line = v.account_var_line().unwrap();
        assert!(
            line.contains("not measured (PURR: no daily history for this factor)"),
            "{line}"
        );
        assert_eq!(v.strategy_var("mm").unwrap().0, "\u{2014}");
        assert_eq!(
            v.strategies_risk_reasons(),
            vec!["PURR: no daily history for this factor".to_string()]
        );
        assert!(window.try_find("strategies-risk-reason-0").is_some());
    })
    .unwrap();
}
