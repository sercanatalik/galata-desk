//! **The owner's position in a Derive option**, read-only
//! (`markets-workspace`), from every Derive subaccount galata-markets lets
//! the desk read: its size and value, PNL against the premium, terms,
//! greeks, margin, the subaccounts holding it, its recent fills and resting
//! orders. No alert, close, cancel or order: options are not traded here.

use std::time::SystemTime;

use galata_desk_core::format as f;
use galata_desk_core::market::MarketId;
use galata_desk_core::market::option_positions::{OptionPosition, RECENT_TRADES, Trade};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Entity, Hsla, TestSupportExt, div, px};

use super::model::{DeriveState, MarketsModel};
use super::{expiry_time, greek_text, section_title, time_left};
use crate::portfolio::{Portfolio, PortfolioEvent};
use crate::theme::{MONO, Palette};
use crate::ui;

/// An option's strike and right, from its terms or, failing them, its
/// venue name: `ETH-20301227-1600-P`.
fn strike_and_put(model: &MarketsModel, market: &MarketId) -> Option<(Decimal, bool)> {
    if let Some(t) = model.watchlist.as_ref().and_then(|w| w.terms(market)) {
        return Some((t.strike.parse().ok()?, t.right != "call"));
    }
    let mut parts = market.venue_name().split('-').skip(2);
    let strike = parts.next()?.replace('_', ".").parse().ok()?;
    Some((strike, parts.next()? != "C"))
}

/// What a fill of `size` at `price` reads as: `Sold 2 @ 154.25`.
fn trade_text(t: &Trade) -> (String, String) {
    (
        if t.bought { "Bought" } else { "Sold" }.to_string(),
        format!("{} @ {}", t.size.normalize(), f::price(t.price)),
    )
}

/// How long ago, shortly: `3d`, `5h`, `12m`, `now`.
fn age(at_ms: u64, now_ms: u64) -> String {
    let s = now_ms.saturating_sub(at_ms) / 1_000;
    match s {
        s if s >= 86_400 => format!("{}d", s / 86_400),
        s if s >= 3_600 => format!("{}h", s / 3_600),
        s if s >= 60 => format!("{}m", s / 60),
        _ => "now".to_string(),
    }
}

/// A price this panel derives, the break-even or an entry averaged over
/// subaccounts: it has no precision of its own, so it is shown to the cent.
fn derived(value: Decimal) -> Decimal {
    let mut v = value.round_dp(2);
    v.rescale(2);
    v
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

fn mono(text: impl Into<String>, tone: Hsla) -> AnyElement {
    div()
        .font_family(MONO)
        .text_color(tone)
        .whitespace_nowrap()
        .child(text.into())
        .into_any_element()
}

fn row(label: &'static str, value: AnyElement) -> AnyElement {
    h_flex()
        .justify_between()
        .gap_3()
        .text_size(px(12.))
        .py(px(2.))
        .child(div().text_color(Palette::muted()).child(label))
        .child(value)
        .into_any_element()
}

fn badge(text: String, tone: Hsla) -> AnyElement {
    div()
        .id("position-side")
        .px(px(7.))
        .py(px(2.))
        .rounded(px(4.))
        .text_size(px(11.5))
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .bg(tone.opacity(0.14))
        .text_color(tone)
        .aria_label(text.clone())
        .child(text)
        .test_support()
        .into_any_element()
}

fn card(id: &'static str, big: String, small: String, tone: Hsla, small_tone: Hsla) -> AnyElement {
    v_flex()
        .id(id)
        .flex_1()
        .min_w_0()
        .px_2()
        .py(px(4.))
        .rounded(px(6.))
        .bg(Palette::raise())
        .gap(px(1.))
        .aria_label(format!("{big}, {small}"))
        .child(
            div()
                .font_family(MONO)
                .text_size(px(14.5))
                .text_color(tone)
                .whitespace_nowrap()
                .child(big),
        )
        .child(
            div()
                .font_family(MONO)
                .text_size(px(11.5))
                .text_color(small_tone)
                .whitespace_nowrap()
                .child(small),
        )
        .test_support()
        .into_any_element()
}

fn tone_of(value: Decimal) -> Hsla {
    if value > Decimal::ZERO {
        Palette::gain()
    } else if value < Decimal::ZERO {
        Palette::loss()
    } else {
        Palette::text()
    }
}

fn signed_amount(amount: Decimal) -> String {
    let text = f::amount(amount);
    if amount > Decimal::ZERO {
        format!("+{text}")
    } else {
        text
    }
}

/// **The option position panel's body** for `market`. `narrow` stacks the
/// greeks two by two.
pub(crate) fn option_position(
    model: &MarketsModel,
    market: &MarketId,
    portfolio: &Entity<Portfolio>,
    narrow: bool,
    _cx: &App,
) -> AnyElement {
    let now = now_ms();
    let header = |badge_el: Option<AnyElement>, held_in: Option<String>| {
        h_flex()
            .px_4()
            .pt(px(8.))
            .pb(px(4.))
            .gap_2()
            .items_center()
            .child(div().size(px(7.)).rounded_full().bg(Palette::amber()))
            .child(
                div()
                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                    .child("Your position"),
            )
            .children(held_in.map(|h| {
                div()
                    .id("option-held-in")
                    .text_size(px(10.5))
                    .text_color(Palette::muted())
                    .border_1()
                    .border_color(Palette::line())
                    .rounded(px(4.))
                    .px(px(6.))
                    .aria_label(h.clone())
                    .child(h)
                    .test_support()
            }))
            .child(div().flex_1())
            .children(badge_el)
    };
    let (book, read_ms) = match &model.derive {
        DeriveState::Ready { book, read_ms } => (book, *read_ms),
        DeriveState::Unavailable(why) => {
            let portfolio = portfolio.clone();
            return v_flex()
                .id("option-position-unavailable")
                .size_full()
                .child(header(None, None))
                .child(
                    v_flex()
                        .mx_4()
                        .my_2()
                        .p_2()
                        .gap_2()
                        .rounded(px(6.))
                        .bg(Palette::amber_ground())
                        .border_1()
                        .border_color(Palette::amber_line())
                        .text_size(px(12.))
                        .text_color(Palette::amber_text())
                        .child(*why)
                        .child(
                            Button::new("option-position-settings")
                                .small()
                                .label("Open Settings")
                                .on_click(move |_, _, cx| {
                                    portfolio
                                        .update(cx, |_, cx| cx.emit(PortfolioEvent::OpenSettings))
                                }),
                        ),
                )
                .child(
                    div()
                        .px_4()
                        .text_size(px(12.))
                        .text_color(Palette::muted())
                        .child("The option's figures and chart do not need it, and keep updating."),
                )
                .test_support()
                .into_any_element();
        }
        DeriveState::Idle | DeriveState::Loading | DeriveState::Failed => {
            let failed = matches!(model.derive, DeriveState::Failed);
            return v_flex()
                .id("option-position-loading")
                .size_full()
                .child(header(
                    Some(ui::placeholder(px(64.), px(18.)).into_any_element()),
                    None,
                ))
                .child(
                    h_flex()
                        .px_4()
                        .gap_2()
                        .child(ui::placeholder(px(126.), px(48.)))
                        .child(ui::placeholder(px(126.), px(48.))),
                )
                .children(failed.then(|| {
                    div()
                        .px_4()
                        .pt_2()
                        .text_size(px(12.))
                        .text_color(Palette::amber_text())
                        .child("galata-markets did not answer for the Derive subaccounts. Trying again.")
                }))
                .test_support()
                .into_any_element();
        }
    };

    let p: OptionPosition = book.position(market.venue_name());
    let quote = model.option_quotes.get(market);
    let index = quote.and_then(|q| q.index);
    let terms = strike_and_put(model, market);
    let expiry_ms = model.option_expiry_ms(market);
    let expired = model.option_expired(market);
    let held_in = match p.held.as_slice() {
        [] => None,
        [one] => Some(one.alias.clone()),
        many => Some(format!("Derive \u{b7} {} accounts", many.len())),
    };
    let mut body = v_flex().px_4().pb_2().gap(px(4.));

    // The badge: its side and size, flat, or settling.
    let badge_el = match &p.total {
        None => badge("Flat".into(), Palette::muted()),
        Some(_) if expired => badge("Settling".into(), Palette::amber()),
        Some(t) if t.amount < Decimal::ZERO => badge(
            format!("Short {}", t.amount.abs().normalize()),
            Palette::loss(),
        ),
        Some(t) => badge(format!("Long {}", t.amount.normalize()), Palette::gain()),
    };

    match &p.total {
        None => {
            let checked = if p.aliases.is_empty() {
                "No Derive subaccount is readable.".to_string()
            } else {
                format!(
                    "No {} in {}. Realised PNL, the recent trades and resting orders still show below.",
                    market.venue_name(),
                    p.aliases.join(", ")
                )
            };
            body = body
                .child(
                    div()
                        .id("position-flat")
                        .p_2()
                        .rounded(px(6.))
                        .bg(Palette::raise())
                        .text_size(px(12.))
                        .text_color(Palette::muted())
                        .child(checked)
                        .test_support(),
                )
                .children(
                    p.realised
                        .map(|r| row("Realised PNL", mono(f::usd_signed(r), tone_of(r)))),
                );
        }
        Some(t) if expired => {
            let (strike, put) = terms.unwrap_or((Decimal::ZERO, true));
            let intrinsic = index.map(|s| {
                if put {
                    (strike - s).max(Decimal::ZERO)
                } else {
                    (s - strike).max(Decimal::ZERO)
                }
            });
            let settled = intrinsic
                .zip(t.average_entry)
                .map(|(i, entry)| t.amount * (i - entry));
            body = body
                .child(
                    div()
                        .id("option-settling")
                        .p_2()
                        .rounded(px(6.))
                        .bg(Palette::raise())
                        .text_size(px(12.))
                        .text_color(Palette::muted())
                        .child(format!(
                            "Expired {}. {} {} settles at the venue's expiry price; no greeks or margin apply now.",
                            expiry_ms.map_or(String::new(), |e| expiry_time(e as i64 * 1_000)),
                            if t.amount < Decimal::ZERO { "Short" } else { "Long" },
                            t.amount.abs().normalize()
                        ))
                        .test_support(),
                )
                .child(row(
                    "Average entry",
                    mono(f::price_or(t.average_entry, "\u{2014}"), Palette::text()),
                ))
                .child(row(
                    "Index now",
                    mono(f::price_or(index, "\u{2014}"), Palette::text()),
                ))
                .child(row(
                    "Intrinsic at index now",
                    mono(f::price_or(intrinsic, "\u{2014}"), Palette::text()),
                ))
                .children(settled.map(|s| {
                    div()
                        .id("option-if-settled")
                        .child(row("If settled at index now", mono(f::usd_signed(s), tone_of(s))))
                        .test_support()
                }));
        }
        Some(t) => {
            let short = t.amount < Decimal::ZERO;
            let premium = t.average_entry.map(|e| e * t.amount.abs());
            let share = t
                .unrealised_pnl
                .zip(premium)
                .filter(|(_, p)| !p.is_zero())
                .map(|(u, p)| {
                    format!(
                        "{} of {}",
                        f::pct_signed(u / p, 1),
                        if short { "premium" } else { "cost" }
                    )
                });
            let upnl = t.unrealised_pnl.unwrap_or_default();
            body = body.child(
                h_flex()
                    .gap_2()
                    .pb(px(6.))
                    .child(card(
                        "position-size",
                        signed_amount(t.amount),
                        format!("value {}", f::usd_or_dash(t.mark_value)),
                        Palette::text(),
                        Palette::muted(),
                    ))
                    .child(card(
                        "position-pnl",
                        t.unrealised_pnl
                            .map_or_else(|| "\u{2014}".into(), f::usd_signed),
                        share.unwrap_or_default(),
                        tone_of(upnl),
                        tone_of(upnl),
                    )),
            );
            let mark = t.mark.or(quote.and_then(|q| q.mark));
            let break_even = terms
                .zip(t.average_entry)
                .map(|((k, put), e)| derived(if put { k - e } else { k + e }));
            let moneyness = terms.zip(index).map(|((k, put), s)| {
                let otm = if put { s > k } else { s < k };
                let by = ((s - k).abs() / s * Decimal::ONE_HUNDRED).round_dp(1);
                format!(
                    "{} \u{b7} {} {by}%",
                    f::price(s),
                    if otm { "OTM" } else { "ITM" }
                )
            });
            body = body
                .child(row(
                    "Average entry",
                    mono(
                        f::price_or(t.average_entry.map(derived), "\u{2014}"),
                        Palette::text(),
                    ),
                ))
                .child(row(
                    "Mark",
                    mono(f::price_or(mark, "\u{2014}"), Palette::text()),
                ))
                .child(
                    div()
                        .id("option-break-even")
                        .child(row(
                            "Break-even at expiry",
                            mono(f::price_or(break_even, "\u{2014}"), Palette::text()),
                        ))
                        .aria_label(f::price_or(break_even, ""))
                        .test_support(),
                )
                .child(row(
                    "Index \u{b7} moneyness",
                    mono(
                        moneyness.unwrap_or_else(|| "\u{2014}".into()),
                        Palette::text(),
                    ),
                ))
                .children(expiry_ms.map(|e| {
                    let micros = e as i64 * 1_000;
                    row(
                        "Expires",
                        mono(
                            format!("{} \u{b7} {}", expiry_time(micros), time_left(micros)),
                            Palette::text(),
                        ),
                    )
                }));
            // The whole position's greeks, as the venue states them per
            // contract, times the contracts.
            let cell = |label: &'static str, value: String, under: String, tone: Hsla| {
                v_flex()
                    .id(label)
                    .aria_label(format!("{label} {value} {under}"))
                    .min_w_0()
                    .px(px(7.))
                    .py(px(5.))
                    .rounded(px(6.))
                    .bg(Palette::raise())
                    .gap(px(1.))
                    .child(
                        div()
                            .text_size(px(10.5))
                            .text_color(Palette::muted())
                            .child(label),
                    )
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(12.5))
                            .text_color(tone)
                            .child(value),
                    )
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(10.5))
                            .text_color(Palette::muted())
                            .child(under),
                    )
                    .test_support()
            };
            let dash = || "\u{2014}".to_string();
            // Delta as a percent of the underlying the contracts cover, and
            // the USD it moves like: the position's delta at the index.
            let delta_usd = t.delta.zip(index).map(|(d, s)| f::usd_signed(d * s));
            let greeks = [
                cell(
                    "Delta",
                    delta_percent(t.delta, t.amount).map_or_else(dash, |p| f::pct_signed(p, 1)),
                    delta_usd.unwrap_or_default(),
                    Palette::text(),
                ),
                cell(
                    "Gamma",
                    t.gamma.map_or_else(dash, greek_text),
                    "per $1".into(),
                    Palette::text(),
                ),
                cell(
                    "Vega",
                    t.vega.map_or_else(dash, |v| f::usd_signed(v.round_dp(1))),
                    "per vol pt".into(),
                    Palette::text(),
                ),
                cell(
                    "Theta",
                    t.theta.map_or_else(dash, |v| f::usd_signed(v.round_dp(2))),
                    "per day".into(),
                    t.theta.map_or(Palette::text(), tone_of),
                ),
            ];
            body = body.child(
                v_flex()
                    .id("option-greeks")
                    .pt(px(6.))
                    .gap(px(6.))
                    .child(section_title("Greeks \u{b7} position"))
                    .child(
                        div()
                            .grid()
                            .grid_cols(if narrow { 2 } else { 4 })
                            .gap(px(6.))
                            .children(greeks),
                    )
                    .test_support(),
            );
            if short {
                body = body.child(
                    v_flex()
                        .id("option-margin")
                        .pt(px(4.))
                        .child(row(
                            "Initial margin",
                            mono(f::usd_or_dash(t.initial_margin), Palette::text()),
                        ))
                        .child(row(
                            "Maintenance margin",
                            mono(f::usd_or_dash(t.maintenance_margin), Palette::text()),
                        ))
                        .test_support(),
                );
            }
            if p.held.len() > 1 {
                let rows = p.held.iter().enumerate().map(|(i, h)| {
                    h_flex()
                        .id(("by-account", i))
                        .gap_2()
                        .text_size(px(11.5))
                        .child(div().flex_1().child(h.alias.clone()))
                        .child(mono(signed_amount(h.amount), Palette::text()))
                        .child(mono(
                            f::price_or(h.average_price, "\u{2014}"),
                            Palette::text(),
                        ))
                        .child(mono(
                            h.unrealised_pnl
                                .map_or_else(|| "\u{2014}".into(), f::usd_signed),
                            h.unrealised_pnl.map_or(Palette::text(), tone_of),
                        ))
                        .test_support()
                });
                body = body.child(
                    v_flex()
                        .id("option-by-account")
                        .pt(px(6.))
                        .gap(px(4.))
                        .border_t_1()
                        .border_color(Palette::rule())
                        .child(section_title("By account"))
                        .children(rows)
                        .test_support(),
                );
            }
        }
    }

    // The recent fills, newest first, and the resting orders: read only.
    let trades = match &p.trades {
        None => v_flex()
            .id("option-trades")
            .pt(px(6.))
            .child(section_title("Recent trades"))
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(Palette::muted())
                    .child("The trades could not be read yet."),
            )
            .test_support(),
        Some(all) => {
            let note = if all.len() > RECENT_TRADES {
                format!("last {RECENT_TRADES} \u{b7} 31 days")
            } else {
                format!("{} in 31 days", all.len())
            };
            let rows = all.iter().take(RECENT_TRADES).enumerate().map(|(i, t)| {
                let (side, what) = trade_text(t);
                h_flex()
                    .id(("option-trade", i))
                    .gap_2()
                    .text_size(px(11.5))
                    .child(mono(
                        side,
                        if t.bought {
                            Palette::gain()
                        } else {
                            Palette::loss()
                        },
                    ))
                    .child(mono(what, Palette::text()))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(Palette::muted())
                            .child(t.alias.clone()),
                    )
                    .child(mono(
                        t.realised.map_or_else(|| "\u{2014}".into(), f::usd_signed),
                        t.realised.map_or(Palette::muted(), tone_of),
                    ))
                    .child(mono(age(t.at_ms, now), Palette::muted()))
                    .test_support()
            });
            v_flex()
                .id("option-trades")
                .pt(px(6.))
                .gap(px(4.))
                .child(
                    h_flex()
                        .child(section_title("Recent trades"))
                        .child(div().flex_1())
                        .child(
                            div()
                                .id("option-trades-note")
                                .text_size(px(10.5))
                                .text_color(Palette::muted())
                                .aria_label(note.clone())
                                .child(note)
                                .test_support(),
                        ),
                )
                .children(rows)
                .test_support()
        }
    };
    let orders = v_flex()
        .id("option-orders")
        .pt(px(6.))
        .gap(px(4.))
        .child(
            h_flex()
                .child(section_title("Open orders"))
                .child(div().flex_1())
                .child(mono(p.orders.len().to_string(), Palette::muted())),
        )
        .children(p.orders.iter().enumerate().map(|(i, o)| {
            h_flex()
                .id(("option-order", i))
                .gap_2()
                .text_size(px(11.5))
                .child(mono(
                    format!(
                        "{} {} @ {} {}",
                        if o.buy { "Buy" } else { "Sell" },
                        o.size
                            .map_or_else(|| "?".into(), |s| s.normalize().to_string()),
                        f::price_or(o.price, "market"),
                        o.order_type
                    ),
                    Palette::text(),
                ))
                .child(
                    div()
                        .flex_1()
                        .text_color(Palette::muted())
                        .child(o.alias.clone()),
                )
                .test_support()
        }))
        .test_support();

    v_flex()
        .id("option-position")
        .size_full()
        .child(header(Some(badge_el), held_in))
        .child(body.child(trades).child(orders))
        .child(div().flex_1())
        .child(
            div()
                .id("option-read-only")
                .px_4()
                .py_2()
                .border_t_1()
                .border_color(Palette::rule())
                .text_size(px(11.))
                .text_color(Palette::muted())
                .child(format!(
                    "Read only \u{b7} from galata-markets \u{b7} {}",
                    match now.saturating_sub(read_ms) / 1_000 {
                        s if s < 60 => format!("{s}s ago"),
                        _ => format!("{} ago", age(read_ms, now)),
                    }
                ))
                .test_support(),
        )
        .test_support()
        .into_any_element()
}

/// The position's delta per unit of underlying its contracts cover, as a
/// fraction: a short of 5 puts at -0.379 each is long 37.9%.
fn delta_percent(delta: Option<Decimal>, amount: Decimal) -> Option<Decimal> {
    let delta = delta?;
    (!amount.is_zero()).then(|| delta / amount.abs())
}

#[cfg(test)]
mod delta_tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn delta_is_stated_per_contract_held_and_signed_by_the_position() {
        let d = |s: &str| Decimal::from_str(s).unwrap();
        // Short 5 puts at -0.379 each: the position is long.
        let p = delta_percent(Some(d("1.895")), d("-5")).unwrap();
        assert_eq!(f::pct_signed(p, 1), "+37.9%");
        assert_eq!(delta_percent(Some(d("1")), Decimal::ZERO), None);
        assert_eq!(delta_percent(None, d("3")), None);
    }
}
