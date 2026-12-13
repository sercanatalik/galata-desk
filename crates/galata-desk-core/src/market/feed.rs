//! The watched markets as Markets shows them: the snapshot's types, and the
//! handle to the loop that reads them from the open environment's
//! galata-markets ([`super::through`]).
//!
//! Commands go in (watch, unwatch, change the period); snapshots come out on
//! a watch channel. Dropping the feed stops all of it.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use rust_decimal::Decimal;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use super::candles::{Candle, Stats};
use super::{Interval, MarketId, MarketPeriod};

/// A market's figures as of now.
#[derive(Debug, Clone, PartialEq)]
pub struct Live {
    /// The mid price, or the mark where the venue reports no mid.
    pub last: Decimal,
    pub mark: Decimal,
    /// `None` where it is not known: galata-markets states it only once
    /// its stream has said it.
    pub oracle: Option<Decimal>,
    /// Mark over oracle, as a fraction.
    pub premium: Option<Decimal>,
    /// The hourly funding rate, as a fraction. `None` where it is not known
    /// yet: unknown, never zero.
    pub funding: Option<Decimal>,
    /// 24-hour volume in USD. `None` through galata-markets, whose capture
    /// does not read it.
    pub volume_usd: Option<Decimal>,
    /// Open interest in USD: the venue's figure in the asset, at the mark.
    pub open_interest_usd: Option<Decimal>,
}

/// One watched market, as much of it as has arrived.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub market: MarketId,
    /// `None` until the stream's first message for the market.
    pub live: Option<Live>,
    /// `None` until the market's history has loaded.
    pub stats: Option<Stats>,
    pub max_leverage: Option<u32>,
    /// The venue's list of markets is known and this one is not on it.
    pub unavailable: bool,
    /// How old the price is, in seconds, once it is older than the
    /// allowance: it is shown as stale with this age. `None` while it is
    /// fresh, and where the source states no time for it.
    pub stale_secs: Option<u64>,
    /// Its asset class, as galata-markets' reference states it.
    pub class: AssetClass,
    /// How old its newest price is, in seconds, where the source states
    /// its time (`redesign-desk-markets`, the chart's source line).
    pub age_secs: Option<u64>,
}

/// A market's asset class, in the order the section groups them
/// (`redesign-desk-markets`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum AssetClass {
    Crypto,
    Equities,
    Commodities,
    Indices,
    Fx,
    /// Not stated, or none of the others.
    #[default]
    Other,
}

impl AssetClass {
    /// From a reference row's `asset_class`.
    pub fn of(reference: Option<&serde_json::Value>) -> AssetClass {
        match reference.and_then(|r| r["asset_class"].as_str()) {
            Some("crypto") => AssetClass::Crypto,
            Some("equity") => AssetClass::Equities,
            Some("commodity") => AssetClass::Commodities,
            Some("index") => AssetClass::Indices,
            Some("fx") => AssetClass::Fx,
            _ => AssetClass::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AssetClass::Crypto => "Crypto",
            AssetClass::Equities => "Equities",
            AssetClass::Commodities => "Commodities",
            AssetClass::Indices => "Indices",
            AssetClass::Fx => "FX",
            AssetClass::Other => "Other",
        }
    }
}

/// An age as a stale figure states it: `45s`, `3m`, `2h`, `4d`.
pub fn age_words(secs: u64) -> String {
    match secs {
        s if s < 60 => format!("{s}s"),
        s if s < 3_600 => format!("{}m", s / 60),
        s if s < 86_400 => format!("{}h", s / 3_600),
        s => format!("{}d", s / 86_400),
    }
}

/// The selected market's candles over the period, for the market panel.
#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    pub market: MarketId,
    pub interval: Interval,
    /// Oldest first. The newest is the candle still forming, ending at the
    /// live last price: the same window the market's tile is computed from.
    pub candles: Vec<Candle>,
}

/// A chart a panel shows of its own: a market and a period. The period sets
/// the candle interval and how far back the chart reaches.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChartKey {
    pub market: MarketId,
    pub period: MarketPeriod,
}

/// What a panel's own chart can show so far.
#[derive(Debug, Clone, PartialEq)]
pub enum ChartView {
    /// Its history has not loaded yet.
    Loading,
    /// The last attempt to load its history failed. It is tried again.
    Failed,
    Ready(Chart),
    /// It cannot be loaded at all, and why: an option's chart with no
    /// galata-markets configured. Never left waiting.
    Unavailable(&'static str),
}

/// Whether the stream is up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Connection {
    /// Not connected yet since the feed started.
    Connecting,
    Live,
    /// Was live; lost at `since`. Reconnecting.
    Down {
        since: SystemTime,
    },
}

/// A market the venue lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub market: MarketId,
    pub max_leverage: u32,
}

/// The venue's list of perpetual markets, for the add action.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Listing {
    #[default]
    Loading,
    /// Main dex first, then builder dexes, each in the venue's order.
    Ready(Arc<Vec<Listed>>),
    Failed,
}

/// Everything the Markets section shows, as last known.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketSnapshot {
    pub period: MarketPeriod,
    /// In watchlist order.
    pub tiles: Vec<Tile>,
    pub connection: Connection,
    /// When the stream last said anything.
    pub last_message: Option<SystemTime>,
    pub listing: Listing,
    /// The selected market's chart, once its history has loaded. `None` with
    /// nothing selected.
    pub chart: Option<Chart>,
    /// There is no chart because the last attempt to load the selected
    /// market's history failed. It is tried again; a success clears this.
    pub chart_failed: bool,
    /// Each chart named with `set_charts`, by its market and period.
    pub charts: HashMap<ChartKey, ChartView>,
}

impl Default for MarketSnapshot {
    fn default() -> Self {
        Self {
            period: MarketPeriod::default(),
            tiles: Vec::new(),
            connection: Connection::Connecting,
            last_message: None,
            listing: Listing::Loading,
            chart: None,
            chart_failed: false,
            charts: HashMap::new(),
        }
    }
}

pub(super) enum Command {
    Watch(MarketId),
    Unwatch(MarketId),
    SetPeriod(MarketPeriod),
    Select(Option<MarketId>),
    SetCharts(HashSet<ChartKey>),
    RefreshListing,
}

/// The time in milliseconds since the epoch. Tests supply their own.
pub type Clock = Arc<dyn Fn() -> u64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or_default()
    })
}

/// A running feed. Dropping it stops the stream and the loading.
pub struct MarketFeed {
    snapshots: watch::Receiver<MarketSnapshot>,
    commands: mpsc::UnboundedSender<Command>,
    task: JoinHandle<()>,
}

impl MarketFeed {
    /// A feed run by another loop: one that reads galata-markets
    /// ([`super::through`]).
    pub(super) fn from_parts(
        snapshots: watch::Receiver<MarketSnapshot>,
        commands: mpsc::UnboundedSender<Command>,
        task: JoinHandle<()>,
    ) -> Self {
        Self {
            snapshots,
            commands,
            task,
        }
    }

    /// A receiver that always holds the latest snapshot.
    pub fn snapshots(&self) -> watch::Receiver<MarketSnapshot> {
        self.snapshots.clone()
    }

    /// Watch a Hyperliquid perpetual. **An option is refused here**, never
    /// sent to the venue: Hyperliquid hangs up on an unknown coin, and every
    /// other subscription with it. An option's figures come from galata-markets.
    pub fn watch(&self, market: MarketId) {
        if market.is_option() {
            return;
        }
        let _ = self.commands.send(Command::Watch(market));
    }

    pub fn unwatch(&self, market: MarketId) {
        let _ = self.commands.send(Command::Unwatch(market));
    }

    pub fn set_period(&self, period: MarketPeriod) {
        let _ = self.commands.send(Command::SetPeriod(period));
    }

    /// Name the market the panel shows; its candles are published with each
    /// snapshot. `None` publishes no chart.
    pub fn select(&self, market: Option<MarketId>) {
        // An option has no chart here: the panel shows its detail instead.
        let market = market.filter(|m| !m.is_option());
        let _ = self.commands.send(Command::Select(market));
    }

    /// Name every chart the panels show of their own, beside the selected
    /// market's. Each is published with each snapshot, in `charts`. A market
    /// charted here is streamed and loaded whether or not it is watched; two
    /// charts at one interval of one market share the candles. A chart left
    /// out of the next call is stopped.
    ///
    /// **An option's chart is refused here**, as [`MarketFeed::watch`]
    /// refuses the option: its candles come from galata-markets, and a key
    /// the venue does not list would wait here for ever.
    pub fn set_charts(&self, charts: impl IntoIterator<Item = ChartKey>) {
        let _ = self.commands.send(Command::SetCharts(
            charts
                .into_iter()
                .filter(|key| !key.market.is_option())
                .collect(),
        ));
    }

    /// Reload the list of markets if it failed or has grown old.
    pub fn refresh_listing(&self) {
        let _ = self.commands.send(Command::RefreshListing);
    }
}

impl Drop for MarketFeed {
    fn drop(&mut self) {
        self.task.abort();
    }
}
