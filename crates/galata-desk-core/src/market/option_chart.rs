//! **An option's chart** (`markets-workspace`): the window it covers, the
//! bars galata-markets answers kept current, and the candle still forming,
//! extended from the option's live quote.
//!
//! ```text
//!   window     the period's chart span ending now, or at expiry once past it
//!   history    /v1/candles?series=mark and ?series=iv, loaded once
//!   tail       the last two bars asked again every few seconds, replacing
//!              what is held by open time; older bars roll off the window
//!   live       the newest candle follows the quote's mark (and the line its
//!              volatility): the tape is written in batches, so its newest
//!              minutes are not readable for a while
//! ```
//!
//! Pure: no clock and no I/O. The desk's model asks and redraws.

use rust_decimal::Decimal;

use super::candles::Candle;
use super::{Interval, MarketPeriod};

/// How often a live option chart asks for its last bars again.
pub const TAIL_EVERY_MS: u64 = 5_000;

/// What an option chart covers, as of `now_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Window {
    /// The first candle's open, aligned to the interval.
    pub from_ms: u64,
    /// Exclusive: now, or the expiry once it has passed.
    pub to_ms: u64,
    /// Whether the option is still trading: a chart of an expired one is
    /// loaded once and never asked again.
    pub live: bool,
}

/// The window a chart of `period` covers at `now_ms`, ending at the expiry
/// once it has passed.
pub fn window(period: MarketPeriod, now_ms: u64, expiry_ms: Option<u64>) -> Window {
    let live = expiry_ms.is_none_or(|expiry| now_ms < expiry);
    let to_ms = match expiry_ms {
        Some(expiry) if !live => expiry,
        _ => now_ms,
    };
    let width = period.interval().millis();
    let from = to_ms.saturating_sub(period.chart_millis());
    Window {
        from_ms: from - from % width,
        to_ms: to_ms.max(1),
        live,
    }
}

/// Where the next tail request starts: the open of the second newest bar
/// held, so the bar that just closed settles as well as the one forming.
pub fn tail_from(candles: &[Candle], window: Window) -> u64 {
    candles
        .iter()
        .rev()
        .nth(1)
        .or(candles.first())
        .map_or(window.from_ms, |c| c.open_ms)
}

/// Take a fresh answer for the tail: each bar replaces the one held at its
/// open time, or is added in order, and bars that opened before `keep_from_ms`
/// roll off.
pub fn merge(held: &mut Vec<Candle>, fresh: Vec<Candle>, keep_from_ms: u64) {
    for bar in fresh {
        match held.binary_search_by_key(&bar.open_ms, |c| c.open_ms) {
            Ok(at) => held[at] = bar,
            Err(at) => held.insert(at, bar),
        }
    }
    held.retain(|c| c.open_ms >= keep_from_ms);
}

/// The candles with the live value at `at_ms` folded into the candle it falls
/// in: the newest one, moved, or a new one opened at that value. A value
/// older than the newest candle changes nothing.
pub fn with_live(
    candles: &[Candle],
    interval: Interval,
    at_ms: u64,
    value: Decimal,
) -> Vec<Candle> {
    let mut out = candles.to_vec();
    let width = interval.millis();
    let open_ms = at_ms - at_ms % width;
    match out.last_mut() {
        Some(last) if last.open_ms == open_ms => {
            last.high = last.high.max(value);
            last.low = last.low.min(value);
            last.close = value;
        }
        Some(last) if last.open_ms > open_ms => {}
        _ => out.push(Candle {
            open_ms,
            open: value,
            high: value,
            low: value,
            close: value,
        }),
    }
    out
}

/// The latest an option of this venue name can expire, where its terms are
/// not known: the end of the day it names, in UTC. Derive names an option
/// `BTC-20261225-60000-P`; its hour of expiry depends on the underlying, so
/// only the day is certain.
pub fn expiry_bound_of_name(name: &str) -> Option<u64> {
    let date = name.split('-').nth(1)?;
    if date.len() != 8 || !date.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let (y, m, d): (i64, i64, i64) = (
        date[..4].parse().ok()?,
        date[4..6].parse().ok()?,
        date[6..].parse().ok()?,
    );
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from((days + 1) * 86_400_000).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    const HOUR: u64 = 3_600_000;
    /// 2026-11-25 00:00 UTC.
    const T0: u64 = 1_795_564_800_000;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    fn c(open_ms: u64, close: &str) -> Candle {
        Candle {
            open_ms,
            open: d(close),
            high: d(close),
            low: d(close),
            close: d(close),
        }
    }

    #[test]
    fn a_live_options_window_ends_now_and_an_expired_ones_at_expiry() {
        let now = T0 + 10 * HOUR + 7 * 60_000;
        let week = window(MarketPeriod::Week, now, Some(T0 + 30 * 24 * HOUR));
        assert!(week.live);
        assert_eq!(week.to_ms, now);
        assert_eq!(week.from_ms % (2 * HOUR), 0, "aligned to the 2h candles");
        assert!(week.from_ms <= now - 7 * 24 * HOUR);

        let expiry = T0 + 8 * HOUR;
        let gone = window(MarketPeriod::Day, now, Some(expiry));
        assert!(!gone.live, "past its expiry: never asked again");
        assert_eq!(gone.to_ms, expiry);
        assert_eq!(gone.from_ms, expiry - 24 * HOUR);
    }

    #[test]
    fn the_tail_replaces_bars_by_open_time_and_the_window_rolls() {
        let mut held = vec![c(T0, "1"), c(T0 + HOUR, "2"), c(T0 + 2 * HOUR, "3")];
        let w = Window {
            from_ms: T0,
            to_ms: T0 + 3 * HOUR,
            live: true,
        };
        assert_eq!(tail_from(&held, w), T0 + HOUR, "the bar that closed, too");
        merge(
            &mut held,
            vec![c(T0 + 2 * HOUR, "3.5"), c(T0 + 3 * HOUR, "4")],
            T0 + HOUR,
        );
        let closes: Vec<Decimal> = held.iter().map(|c| c.close).collect();
        assert_eq!(closes, [d("2"), d("3.5"), d("4")]);
    }

    #[test]
    fn the_live_quote_moves_the_forming_candle_or_opens_the_next() {
        let held = vec![Candle {
            open_ms: T0,
            open: d("100"),
            high: d("104"),
            low: d("99"),
            close: d("101"),
        }];
        let moved = with_live(&held, Interval::H2, T0 + HOUR, d("106"));
        assert_eq!(moved.len(), 1);
        assert_eq!((moved[0].high, moved[0].close), (d("106"), d("106")));
        assert_eq!(moved[0].open, d("100"), "its open stays");

        let next = with_live(&held, Interval::H2, T0 + 2 * HOUR + 1, d("98"));
        assert_eq!(next.len(), 2);
        assert_eq!(next[1].open_ms, T0 + 2 * HOUR);
        assert_eq!((next[1].open, next[1].close), (d("98"), d("98")));

        let stale = with_live(&held, Interval::H2, T0 - 1, d("1"));
        assert_eq!(stale, held, "an older value changes nothing");
    }

    #[test]
    fn an_unknown_options_expiry_is_bounded_by_the_day_it_names() {
        // 2026-12-25 ends at 2026-12-26 00:00 UTC.
        assert_eq!(
            expiry_bound_of_name("BTC-20261225-60000-P"),
            Some(1_798_243_200_000)
        );
        assert_eq!(expiry_bound_of_name("BTC-PERP"), None);
        assert_eq!(expiry_bound_of_name("BTC-20261345-1-C"), None);
    }
}
