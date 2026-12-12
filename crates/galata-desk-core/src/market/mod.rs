//! Markets, as distinct from the account: what a perpetual market is doing
//! now and over a period. Public data only; nothing here knows an address.

pub mod about;
pub mod candles;
pub mod feed;
pub mod fill_history;
pub mod fills;
pub mod history;
pub mod option_chart;
pub mod option_positions;
pub mod pnl;
pub mod shared;
pub mod sort;
pub mod through;
pub mod watchlist;
pub mod ws;

use std::fmt;

/// The venue of options a watchlist can hold (`dynamic-watchlist-on-bus`).
pub const OPTIONS_VENUE: &str = "derive-xyz";

/// The venue every perpetual here is on.
pub const PERPS_VENUE: &str = "hyperliquid";

/// A watched market: a Hyperliquid perpetual by the venue's own coin name,
/// `BTC` on the main dex or `xyz:NVDA` on a builder-deployed one, or a Derive
/// option by its venue name, held as `derive-xyz/BTC-20261225-60000-P` — a
/// form no coin name takes, so the two never meet.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MarketId(String);

impl MarketId {
    pub fn new(coin: impl Into<String>) -> Self {
        Self(coin.into())
    }

    /// A Derive option, by the venue's name for it.
    pub fn option(name: &str) -> Self {
        Self(format!("{OPTIONS_VENUE}/{name}"))
    }

    /// Whether it is an option: shown from galata-markets, never asked of
    /// Hyperliquid.
    pub fn is_option(&self) -> bool {
        self.0
            .strip_prefix(OPTIONS_VENUE)
            .is_some_and(|rest| rest.starts_with('/'))
    }

    /// The venue it is on.
    pub fn venue(&self) -> &'static str {
        if self.is_option() {
            OPTIONS_VENUE
        } else {
            PERPS_VENUE
        }
    }

    /// The venue's own name, without any dex prefix: `NVDA`,
    /// `BTC-20261225-60000-P`.
    pub fn venue_name(&self) -> &str {
        match self.0.split_once('/') {
            Some((_, name)) if self.is_option() => name,
            _ => self.ticker(),
        }
    }

    /// Its key in the shared watchlist: `hyperliquid.main.BTC`,
    /// `hyperliquid.xyz.NVDA`, `derive-xyz.main.BTC-20261225-60000-P`.
    pub fn key(&self) -> String {
        let dex = if self.is_option() || self.dex().is_empty() {
            "main"
        } else {
            self.dex()
        };
        format!("{}.{dex}.{}", self.venue(), self.venue_name())
    }

    /// The market a shared watchlist key names, or `None` for a key of
    /// another venue or shape.
    pub fn from_key(key: &str) -> Option<Self> {
        let mut parts = key.splitn(3, '.');
        let (venue, dex, name) = (parts.next()?, parts.next()?, parts.next()?);
        if name.is_empty() {
            return None;
        }
        match venue {
            PERPS_VENUE if dex == "main" => Some(Self::new(name)),
            PERPS_VENUE => Some(Self::from_parts(dex, name)),
            OPTIONS_VENUE => Some(Self::option(name)),
            _ => None,
        }
    }

    /// From a dex name (empty for the main dex) and a ticker.
    pub fn from_parts(dex: &str, ticker: &str) -> Self {
        if dex.is_empty() {
            Self(ticker.to_string())
        } else {
            Self(format!("{dex}:{ticker}"))
        }
    }

    /// The venue's coin name, as it appears in queries and subscriptions.
    pub fn coin(&self) -> &str {
        &self.0
    }

    /// The builder dex's name; empty for the main dex.
    pub fn dex(&self) -> &str {
        self.0.split_once(':').map(|(dex, _)| dex).unwrap_or("")
    }

    /// The ticker without any dex prefix: `NVDA`. An option's is its venue
    /// name.
    pub fn ticker(&self) -> &str {
        if self.is_option() {
            return self.0.split_once('/').map(|(_, n)| n).unwrap_or(&self.0);
        }
        self.0.split_once(':').map(|(_, t)| t).unwrap_or(&self.0)
    }
}

impl fmt::Display for MarketId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The period a tile's change, range and volatility cover: a rolling window
/// ending now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MarketPeriod {
    Min3,
    Min5,
    Min15,
    Min30,
    Hour,
    #[default]
    Day,
    Week,
    /// 30 days.
    Month,
    /// 90 days.
    Quarter,
    /// 180 days.
    HalfYear,
    /// 365 days.
    Year,
}

impl MarketPeriod {
    pub const ALL: [MarketPeriod; 11] = [
        MarketPeriod::Min3,
        MarketPeriod::Min5,
        MarketPeriod::Min15,
        MarketPeriod::Min30,
        MarketPeriod::Hour,
        MarketPeriod::Day,
        MarketPeriod::Week,
        MarketPeriod::Month,
        MarketPeriod::Quarter,
        MarketPeriod::HalfYear,
        MarketPeriod::Year,
    ];

    pub fn label(self) -> &'static str {
        match self {
            MarketPeriod::Min3 => "3m",
            MarketPeriod::Min5 => "5m",
            MarketPeriod::Min15 => "15m",
            MarketPeriod::Min30 => "30m",
            MarketPeriod::Hour => "1H",
            MarketPeriod::Day => "24H",
            MarketPeriod::Week => "7D",
            MarketPeriod::Month => "30D",
            MarketPeriod::Quarter => "90D",
            MarketPeriod::HalfYear => "180D",
            MarketPeriod::Year => "1Y",
        }
    }

    /// How long the window is, in milliseconds.
    pub fn millis(self) -> u64 {
        const HOUR: u64 = 3_600_000;
        const MINUTE: u64 = 60_000;
        const DAY: u64 = 24 * HOUR;
        match self {
            MarketPeriod::Min3 => 3 * MINUTE,
            MarketPeriod::Min5 => 5 * MINUTE,
            MarketPeriod::Min15 => 15 * MINUTE,
            MarketPeriod::Min30 => 30 * MINUTE,
            MarketPeriod::Hour => HOUR,
            MarketPeriod::Day => 24 * HOUR,
            MarketPeriod::Week => 7 * DAY,
            MarketPeriod::Month => 30 * DAY,
            MarketPeriod::Quarter => 90 * DAY,
            MarketPeriod::HalfYear => 180 * DAY,
            MarketPeriod::Year => 365 * DAY,
        }
    }

    /// How much time the chart shows: the period, and never less than an
    /// hour. A period of a few minutes is a handful of candles, too few to
    /// read, so its chart shows the hour it ends.
    pub fn chart_millis(self) -> u64 {
        self.millis().max(MarketPeriod::Hour.millis())
    }

    /// The candle interval the period is built from. From an hour up, each
    /// choice gives 60 to 100 candles in the window: enough for a volatility
    /// figure and a chart, and about the same cost to load whichever period
    /// is chosen. Shorter periods use the finest candles there are.
    pub fn interval(self) -> Interval {
        match self {
            MarketPeriod::Min3
            | MarketPeriod::Min5
            | MarketPeriod::Min15
            | MarketPeriod::Min30
            | MarketPeriod::Hour => Interval::M1,
            MarketPeriod::Day => Interval::M15,
            MarketPeriod::Week => Interval::H2,
            MarketPeriod::Month => Interval::H8,
            MarketPeriod::Quarter | MarketPeriod::HalfYear => Interval::D1,
            MarketPeriod::Year => Interval::D3,
        }
    }

    /// How many candles fill the window.
    pub fn candle_count(self) -> u64 {
        self.millis() / self.interval().millis()
    }
}

/// A candle interval, as the venue names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Interval {
    M1,
    M15,
    H2,
    H8,
    D1,
    D3,
}

impl Interval {
    pub fn as_str(self) -> &'static str {
        match self {
            Interval::M1 => "1m",
            Interval::M15 => "15m",
            Interval::H2 => "2h",
            Interval::H8 => "8h",
            Interval::D1 => "1d",
            Interval::D3 => "3d",
        }
    }

    pub fn from_venue(text: &str) -> Option<Self> {
        match text {
            "1m" => Some(Interval::M1),
            "15m" => Some(Interval::M15),
            "2h" => Some(Interval::H2),
            "8h" => Some(Interval::H8),
            "1d" => Some(Interval::D1),
            "3d" => Some(Interval::D3),
            _ => None,
        }
    }

    pub fn millis(self) -> u64 {
        match self {
            Interval::M1 => 60_000,
            Interval::M15 => 15 * 60_000,
            Interval::H2 => 2 * 3_600_000,
            Interval::H8 => 8 * 3_600_000,
            Interval::D1 => 24 * 3_600_000,
            Interval::D3 => 3 * 24 * 3_600_000,
        }
    }

    /// The longest time a chart at this interval shows.
    pub fn longest_window(self) -> u64 {
        MarketPeriod::ALL
            .iter()
            .filter(|p| p.interval() == self)
            .map(|p| p.chart_millis())
            .max()
            .unwrap_or(self.millis())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_main_dex_market_has_no_dex() {
        let btc = MarketId::new("BTC");
        assert_eq!(btc.coin(), "BTC");
        assert_eq!(btc.dex(), "");
        assert_eq!(btc.ticker(), "BTC");
        assert_eq!(MarketId::from_parts("", "BTC"), btc);
    }

    #[test]
    fn a_builder_dex_market_splits_into_dex_and_ticker() {
        let nvda = MarketId::new("xyz:NVDA");
        assert_eq!(nvda.dex(), "xyz");
        assert_eq!(nvda.ticker(), "NVDA");
        assert_eq!(MarketId::from_parts("xyz", "NVDA"), nvda);
        assert_eq!(nvda.to_string(), "xyz:NVDA");
    }

    #[test]
    fn an_option_is_its_own_kind_and_keys_round_trip() {
        let put = MarketId::option("BTC-20261225-60000-P");
        assert!(put.is_option());
        assert_eq!(put.venue(), "derive-xyz");
        assert_eq!(put.ticker(), "BTC-20261225-60000-P");
        assert_eq!(put.dex(), "");
        assert_eq!(put.key(), "derive-xyz.main.BTC-20261225-60000-P");
        let nvda = MarketId::new("xyz:NVDA");
        assert!(!nvda.is_option());
        assert_eq!(nvda.key(), "hyperliquid.xyz.NVDA");
        assert_eq!(MarketId::new("BTC").key(), "hyperliquid.main.BTC");
        for m in [put, nvda, MarketId::new("BTC")] {
            assert_eq!(MarketId::from_key(&m.key()), Some(m));
        }
        assert_eq!(MarketId::from_key("rh-chain.main.TSLA"), None);
    }

    #[test]
    fn each_period_has_its_interval_and_candle_count() {
        assert_eq!(MarketPeriod::Hour.interval().as_str(), "1m");
        assert_eq!(MarketPeriod::Hour.candle_count(), 60);
        assert_eq!(MarketPeriod::Day.interval().as_str(), "15m");
        assert_eq!(MarketPeriod::Day.candle_count(), 96);
        assert_eq!(MarketPeriod::Week.interval().as_str(), "2h");
        assert_eq!(MarketPeriod::Week.candle_count(), 84);
        assert_eq!(MarketPeriod::default(), MarketPeriod::Day);
        // The long periods: 60 to 180 candles each.
        assert_eq!(MarketPeriod::Month.interval().as_str(), "8h");
        assert_eq!(MarketPeriod::Month.candle_count(), 90);
        assert_eq!(MarketPeriod::Quarter.interval().as_str(), "1d");
        assert_eq!(MarketPeriod::Quarter.candle_count(), 90);
        assert_eq!(MarketPeriod::HalfYear.interval().as_str(), "1d");
        assert_eq!(MarketPeriod::HalfYear.candle_count(), 180);
        assert_eq!(MarketPeriod::Year.interval().as_str(), "3d");
        assert_eq!(MarketPeriod::Year.candle_count(), 121);
    }

    #[test]
    fn each_period_has_its_own_label() {
        let labels: std::collections::HashSet<String> = MarketPeriod::ALL
            .iter()
            .map(|p| p.label().to_lowercase())
            .collect();
        assert_eq!(labels.len(), MarketPeriod::ALL.len(), "{labels:?}");
    }

    #[test]
    fn an_interval_keeps_its_longest_chart() {
        assert_eq!(
            Interval::D1.longest_window(),
            MarketPeriod::HalfYear.millis()
        );
        assert_eq!(Interval::D3.longest_window(), MarketPeriod::Year.millis());
        assert_eq!(Interval::M1.longest_window(), MarketPeriod::Hour.millis());
    }

    #[test]
    fn intervals_round_trip_through_the_venues_names() {
        for interval in [
            Interval::M1,
            Interval::M15,
            Interval::H2,
            Interval::H8,
            Interval::D1,
            Interval::D3,
        ] {
            assert_eq!(Interval::from_venue(interval.as_str()), Some(interval));
        }
        assert_eq!(Interval::from_venue("4h"), None);
    }
}
