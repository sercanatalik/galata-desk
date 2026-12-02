//! **An option's detail** (`markets-monitor`, `markets-workspace`): its
//! terms, its figures from galata-markets and its expiry, for the fixed
//! layout's market panel and a workspace detail panel alike. No order
//! control: options are watched here, not traded.

use galata_desk_core::format as f;
use galata_desk_core::market::MarketId;
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, TestSupportExt, div, px};

use super::model::MarketsModel;
use super::{DASH, expiry_time, greek_text, time_left, vol_text};
use crate::theme::{MONO, Palette};
use crate::ui;

/// The option's detail. Before galata-markets first answers for it, its
/// figures are placeholders; once it has expired, only its terms and when.
pub(crate) fn option_detail(model: &MarketsModel, market: &MarketId) -> AnyElement {
    let terms = model
        .watchlist
        .as_ref()
        .and_then(|w| w.terms(market))
        .cloned();
    let expired = model.option_expired(market);
    let quote = model.option_quotes.get(market).cloned();
    let row = |label: &'static str, value: AnyElement| {
        h_flex()
            .gap_4()
            .child(div().w(px(150.)).text_color(Palette::muted()).child(label))
            .child(div().font_family(MONO).child(value))
    };
    let text = |s: String| div().child(s).into_any_element();
    let dash = || DASH.to_string();
    let side = |px: Option<Decimal>, size: Option<Decimal>| match (px, size) {
        (Some(px), Some(size)) => format!("{} \u{d7} {}", f::price(px), size.normalize()),
        (Some(px), None) => f::price(px),
        _ => DASH.to_string(),
    };
    let name = terms
        .as_ref()
        .map_or_else(|| market.ticker().to_string(), |t| t.label());
    let expiry = terms.as_ref().map(|t| {
        row(
            if expired { "Expired" } else { "Expires" },
            text(format!(
                "{}{}",
                expiry_time(t.expiry_micros),
                if expired {
                    String::new()
                } else {
                    format!(" (in {})", time_left(t.expiry_micros))
                }
            )),
        )
    });
    let mut panel = v_flex()
        .id("option-panel")
        .size_full()
        .p_4()
        .gap_2()
        .child(
            div()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .child(name),
        )
        .child(row("Venue name", text(market.ticker().to_string())));
    if expired {
        return panel
            .children(expiry)
            .child(
                div()
                    .id("option-expired")
                    .text_color(Palette::muted())
                    .child("Expired: no figures are quoted for it.")
                    .test_support(),
            )
            .test_support()
            .into_any_element();
    }
    let figures: Vec<(&'static str, Option<String>)> = match &quote {
        // galata-markets has not answered for it yet.
        None => [
            "Price",
            "Mark",
            "Bid",
            "Ask",
            "Implied volatility",
            "Bid / ask volatility",
            "Delta",
            "Gamma",
            "Vega",
            "Theta",
            "Index",
            "Open interest",
        ]
        .into_iter()
        .map(|label| (label, None))
        .collect(),
        Some(q) => vec![
            ("Price", Some(q.price.map_or_else(dash, f::price))),
            ("Mark", Some(q.mark.map_or_else(dash, f::price))),
            ("Bid", Some(side(q.bid, q.bid_size))),
            ("Ask", Some(side(q.ask, q.ask_size))),
            ("Implied volatility", Some(q.iv.map_or_else(dash, vol_text))),
            (
                "Bid / ask volatility",
                Some(format!(
                    "{} / {}",
                    q.bid_iv.map_or_else(dash, vol_text),
                    q.ask_iv.map_or_else(dash, vol_text)
                )),
            ),
            ("Delta", Some(q.delta.map_or_else(dash, greek_text))),
            (
                "Gamma",
                Some(q.gamma.map_or_else(dash, |g| g.normalize().to_string())),
            ),
            ("Vega", Some(q.vega.map_or_else(dash, greek_text))),
            ("Theta", Some(q.theta.map_or_else(dash, greek_text))),
            ("Index", Some(q.index.map_or_else(dash, f::price))),
            (
                "Open interest",
                Some(
                    q.open_interest
                        .map_or_else(dash, |o| o.normalize().to_string()),
                ),
            ),
        ],
    };
    let waiting = quote.is_none();
    for (label, value) in figures {
        panel = panel.child(row(
            label,
            match value {
                Some(v) => text(v),
                None => ui::placeholder(px(72.), px(12.)).into_any_element(),
            },
        ));
    }
    panel
        .children(expiry)
        .when(waiting, |p| {
            p.child(div().id("option-waiting").test_support())
        })
        .test_support()
        .into_any_element()
}
