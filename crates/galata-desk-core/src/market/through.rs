//! **The watched markets, read from galata-markets** (`desk-data-source`):
//! the same snapshot the Markets section has always been given, with no
//! request to a venue behind it.
//!
//! * The list of markets is the instruments galata-markets captures. A
//!   watched market that is not among them is marked, and nothing is asked
//!   for it: it is not fetched from anywhere else.
//! * Prices are read at an interval, and at once when the market live
//!   stream says a mark moved. The stream also states what a price read does
//!   not: the oracle, the premium and the funding rate. Until it has, each
//!   is unknown, and is never a zero.
//! * Candles are the tape's, at the periods it offers. It offers no 3-day
//!   candle, so the one period built from it has no chart here.
//! * 24-hour volume is not captured, and is unknown.

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use rust_decimal::Decimal;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;

use super::candles::{Candle, chart, stats};
use super::feed::{
    Chart, ChartKey, ChartView, Clock, Command, Connection, Listed, Listing, Live, MarketFeed,
    MarketSnapshot, Tile, system_clock,
};
use super::{Interval, MarketId, MarketPeriod, PERPS_VENUE};
use crate::markets::Client;
use crate::markets::data::Bar;

/// Why a chart built from 3-day candles cannot be shown.
pub const NO_SUCH_CANDLE: &str = "galata-markets has no 3-day candles, so this period has no chart";

/// How old a price may be before it is shown as stale
/// (`desk-data-source`, "A figure states its age when it is old").
pub const PRICE_ALLOWANCE: Duration = Duration::from_secs(60);

/// A stale price's age as a tile carries it: to the ten seconds under a
/// minute and to the minute after, so that a snapshot changes when what is
/// shown does and not every tick.
fn stale_secs(age_ms: u64) -> Option<u64> {
    let secs = age_ms / 1_000;
    if secs <= PRICE_ALLOWANCE.as_secs() {
        return None;
    }
    Some(if secs < 120 {
        secs / 10 * 10
    } else {
        secs / 60 * 60
    })
}

/// How often each thing is read.
#[derive(Debug, Clone, Copy)]
pub struct Timings {
    /// How often the loop looks for work, and publishes at most.
    pub tick: Duration,
    /// How often prices are read when the stream has said nothing.
    pub prices: Duration,
    pub candles: Duration,
    pub listing: Duration,
    /// How long after the stream ends it is opened again.
    pub reopen: Duration,
}

impl Default for Timings {
    fn default() -> Self {
        Self {
            tick: Duration::from_millis(500),
            prices: Duration::from_secs(2),
            candles: Duration::from_secs(30),
            listing: Duration::from_secs(600),
            reopen: Duration::from_secs(3),
        }
    }
}

fn dec(value: &Value) -> Option<Decimal> {
    match value {
        Value::String(s) => Decimal::from_str(s).ok(),
        Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

/// What a price read gave of one ticker.
#[derive(Default, Clone)]
struct Read {
    last: Option<Decimal>,
    mark: Option<Decimal>,
    index: Option<Decimal>,
    open_interest: Option<Decimal>,
    /// When the price was true, as galata-markets states it.
    at_micros: Option<i64>,
}

/// What the live stream has said of one ticker.
#[derive(Default, Clone)]
struct Said {
    oracle: Option<Decimal>,
    premium: Option<Decimal>,
    funding: Option<Decimal>,
    open_interest: Option<Decimal>,
}

struct Held {
    candles: Vec<Candle>,
    read_at: Instant,
    failed: bool,
}

/// The stream's task, stopped when it is let go.
struct Stream(JoinHandle<()>);

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.abort();
    }
}

struct State {
    client: Client,
    clock: Clock,
    timings: Timings,
    period: MarketPeriod,
    watched: Vec<MarketId>,
    selected: Option<MarketId>,
    charts: HashSet<ChartKey>,
    listing: Listing,
    /// The captured tickers and each one's maximum leverage, once read.
    captured: Option<HashMap<String, Option<u32>>>,
    /// Each captured ticker's asset class.
    classes: HashMap<String, super::feed::AssetClass>,
    listing_at: Option<Instant>,
    read: HashMap<String, Read>,
    said: HashMap<String, Said>,
    candles: HashMap<(String, Interval), Held>,
    prices_at: Option<Instant>,
    /// The stream said a mark moved: read prices now.
    moved: bool,
    connection: Connection,
    last_message: Option<SystemTime>,
    stream: Option<(Vec<String>, Stream)>,
}

/// The candles the tape offers for an interval; `None` for the one it does
/// not.
fn offered(interval: Interval) -> Option<&'static str> {
    match interval {
        Interval::D3 => None,
        other => Some(other.as_str()),
    }
}

fn candle(bar: &Bar) -> Option<Candle> {
    // A bar no source covers states no prices: it is no candle.
    if bar.gap {
        return None;
    }
    Some(Candle {
        open_ms: u64::try_from(bar.start_micros / 1_000).ok()?,
        open: Decimal::from_str(&bar.open).ok()?,
        high: Decimal::from_str(&bar.high).ok()?,
        low: Decimal::from_str(&bar.low).ok()?,
        close: Decimal::from_str(&bar.close).ok()?,
    })
}

impl State {
    fn captures(&self, market: &MarketId) -> Option<bool> {
        self.captured
            .as_ref()
            .map(|c| c.contains_key(market.ticker()))
    }

    /// Every market something is shown of, each once.
    fn shown(&self) -> Vec<MarketId> {
        let mut all = self.watched.clone();
        for market in self
            .selected
            .iter()
            .chain(self.charts.iter().map(|k| &k.market))
        {
            if !all.contains(market) {
                all.push(market.clone());
            }
        }
        all
    }

    /// The tickers to ask galata-markets of: what is shown, and captured or
    /// not yet known to be otherwise.
    fn tickers(&self) -> Vec<String> {
        let mut tickers: Vec<String> = self
            .shown()
            .iter()
            .filter(|m| self.captures(m) != Some(false))
            .map(|m| m.ticker().to_string())
            .collect();
        tickers.sort();
        tickers.dedup();
        tickers
    }

    /// The candle series something shown is built from.
    fn wanted(&self) -> HashSet<(String, Interval)> {
        let mut keys = HashSet::new();
        let mut want = |market: &MarketId, period: MarketPeriod| {
            if self.captures(market) != Some(false) && offered(period.interval()).is_some() {
                keys.insert((market.ticker().to_string(), period.interval()));
            }
        };
        for market in self.watched.iter().chain(self.selected.iter()) {
            want(market, self.period);
        }
        for key in &self.charts {
            want(&key.market, key.period);
        }
        keys
    }

    async fn read_listing(&mut self) {
        self.listing_at = Some(Instant::now());
        match self.client.instruments(PERPS_VENUE).await {
            Ok(instruments) => {
                let mut captured = HashMap::new();
                let mut listed = Vec::new();
                for instrument in instruments {
                    let reference = instrument.reference.as_ref();
                    // Options and spot are not this list's.
                    let kind = reference.and_then(|r| r["contract_type"].as_str());
                    if kind.is_some_and(|k| k != "perp") {
                        continue;
                    }
                    let leverage = reference
                        .and_then(|r| r["max_leverage"].as_u64())
                        .and_then(|l| u32::try_from(l).ok());
                    captured.insert(instrument.ticker.clone(), leverage);
                    self.classes.insert(
                        instrument.ticker.clone(),
                        super::feed::AssetClass::of(reference),
                    );
                    listed.push(Listed {
                        market: MarketId::new(instrument.ticker),
                        // Zero where the reference states none: unknown.
                        max_leverage: leverage.unwrap_or(0),
                    });
                }
                self.captured = Some(captured);
                self.listing = Listing::Ready(Arc::new(listed));
            }
            // What was known stays: a failed read does not un-capture.
            Err(_) if self.captured.is_none() => self.listing = Listing::Failed,
            Err(_) => {}
        }
    }

    async fn read_prices(&mut self) {
        self.prices_at = Some(Instant::now());
        self.moved = false;
        let tickers = self.tickers();
        if tickers.is_empty() {
            return;
        }
        let mut answered = true;
        // At most 500 tickers are answered at a time.
        for some in tickers.chunks(500) {
            match self.client.prices(PERPS_VENUE, some, None).await {
                Ok(prices) => {
                    for (ticker, price) in prices.prices {
                        let figure = |timed: &Option<crate::markets::data::Timed>| {
                            timed
                                .as_ref()
                                .and_then(|t| Decimal::from_str(&t.value).ok())
                        };
                        self.read.insert(
                            ticker,
                            Read {
                                last: figure(&price.price).or(figure(&price.mid)),
                                mark: figure(&price.mark),
                                index: price
                                    .index
                                    .as_deref()
                                    .and_then(|i| Decimal::from_str(i).ok()),
                                open_interest: price
                                    .open_interest
                                    .as_deref()
                                    .and_then(|i| Decimal::from_str(i).ok()),
                                // The newest of what it states a time for.
                                at_micros: [&price.price, &price.mid, &price.mark]
                                    .into_iter()
                                    .filter_map(|t| t.as_ref().map(|t| t.at_micros))
                                    .max(),
                            },
                        );
                    }
                }
                Err(_) => answered = false,
            }
        }
        if answered {
            self.connection = Connection::Live;
            self.last_message = Some(SystemTime::now());
        } else if matches!(self.connection, Connection::Live) {
            self.connection = Connection::Down {
                since: SystemTime::now(),
            };
        }
    }

    async fn read_candles(&mut self) {
        let wanted = self.wanted();
        self.candles.retain(|key, _| wanted.contains(key));
        let now_ms = (self.clock)();
        for key in wanted {
            let due = self.candles.get(&key).is_none_or(|held| {
                held.read_at.elapsed() >= self.timings.candles
                    // A failed first read is tried again sooner.
                    || (held.failed && held.candles.is_empty()
                        && held.read_at.elapsed() >= self.timings.prices)
            });
            let Some(period) = offered(key.1).filter(|_| due) else {
                continue;
            };
            let from_ms = now_ms.saturating_sub(key.1.longest_window());
            let read = self
                .client
                .candles(
                    PERPS_VENUE,
                    &key.0,
                    period,
                    from_ms as i64 * 1_000,
                    // The bar still forming is part of it.
                    (now_ms + key.1.millis()) as i64 * 1_000,
                )
                .await;
            let held = match read {
                Ok(read) => Held {
                    candles: read.bars.iter().filter_map(candle).collect(),
                    read_at: Instant::now(),
                    failed: false,
                },
                Err(_) => Held {
                    // The last candles stay.
                    candles: self
                        .candles
                        .remove(&key)
                        .map(|h| h.candles)
                        .unwrap_or_default(),
                    read_at: Instant::now(),
                    failed: true,
                },
            };
            self.candles.insert(key, held);
        }
    }

    /// One stream for the tickers as they now are.
    fn keep_stream(&mut self, events: &mpsc::UnboundedSender<Value>) {
        let tickers = self.tickers();
        let same = self
            .stream
            .as_ref()
            .is_some_and(|(of, task)| *of == tickers && !task.0.is_finished());
        if same {
            return;
        }
        self.stream = None;
        if tickers.is_empty() {
            return;
        }
        let (client, events, reopen) = (self.client.clone(), events.clone(), self.timings.reopen);
        // At most 50 tickers a stream; the rest are read at the interval.
        let of: Vec<String> = tickers.iter().take(50).cloned().collect();
        let task = tokio::spawn(async move {
            let opened = client
                .market_live(PERPS_VENUE, &of, &["marks", "funding"], None, None)
                .await;
            if let Ok(mut stream) = opened {
                while let Ok(Some(event)) = stream.next().await {
                    if events.send(event.data).is_err() {
                        return;
                    }
                }
            }
            tokio::time::sleep(reopen).await;
        });
        self.stream = Some((tickers, Stream(task)));
    }

    /// One market event, as the bus carried it.
    fn hear(&mut self, data: &Value) {
        let Some(ticker) = data["address"]["Venue"]["ticker"].as_str() else {
            return;
        };
        let said = self.said.entry(ticker.to_string()).or_default();
        let event = &data["event"];
        if let Some(mark) = event.get("Mark") {
            said.oracle = dec(&mark["oracle"]).or(said.oracle);
            said.premium = dec(&mark["premium"]).or(said.premium);
            said.open_interest = dec(&mark["open_interest"]).or(said.open_interest);
            // The prices are read whole: the stream says that, not what.
            self.moved = true;
        } else if let Some(funding) = event.get("Funding") {
            said.funding = dec(&funding["rate"]).or(said.funding);
            said.premium = dec(&funding["premium"]).or(said.premium);
        }
        self.last_message = Some(SystemTime::now());
    }

    fn live(&self, market: &MarketId) -> Option<Live> {
        let read = self.read.get(market.ticker())?;
        let last = read.last.or(read.mark)?;
        let mark = read.mark.unwrap_or(last);
        let said = self.said.get(market.ticker()).cloned().unwrap_or_default();
        Some(Live {
            last,
            mark,
            oracle: said.oracle.or(read.index),
            premium: said.premium,
            funding: said.funding,
            volume_usd: None,
            open_interest_usd: said
                .open_interest
                .or(read.open_interest)
                .map(|held| held * mark),
        })
    }

    /// A market's candles over the newest `window_ms`.
    fn window(&self, market: &MarketId, interval: Interval, window_ms: u64) -> Option<Vec<Candle>> {
        let held = self.candles.get(&(market.ticker().to_string(), interval))?;
        let from = (self.clock)().saturating_sub(window_ms);
        Some(
            held.candles
                .iter()
                .filter(|c| c.open_ms + interval.millis() > from)
                .cloned()
                .collect(),
        )
    }

    fn chart_of(&self, market: &MarketId, period: MarketPeriod) -> ChartView {
        if self.captures(market) == Some(false) {
            return ChartView::Unavailable("galata-markets does not capture this market");
        }
        let interval = period.interval();
        if offered(interval).is_none() {
            return ChartView::Unavailable(NO_SUCH_CANDLE);
        }
        let key = (market.ticker().to_string(), interval);
        match (
            self.window(market, interval, period.chart_millis()),
            self.candles.get(&key),
        ) {
            (Some(window), _) if !window.is_empty() => ChartView::Ready(Chart {
                market: market.clone(),
                interval,
                candles: chart(&window, self.live(market).map(|l| l.last)),
            }),
            (_, Some(held)) if held.failed => ChartView::Failed,
            _ => ChartView::Loading,
        }
    }

    fn snapshot(&self) -> MarketSnapshot {
        let tiles = self
            .watched
            .iter()
            .map(|market| {
                let live = self.live(market);
                let interval = self.period.interval();
                let stats = self
                    .window(market, interval, self.period.millis())
                    .and_then(|window| stats(&window, live.as_ref().map(|l| l.last)));
                Tile {
                    market: market.clone(),
                    live,
                    stats,
                    max_leverage: self
                        .captured
                        .as_ref()
                        .and_then(|c| c.get(market.ticker()).copied().flatten()),
                    unavailable: self.captures(market) == Some(false),
                    class: self
                        .classes
                        .get(market.ticker())
                        .copied()
                        .unwrap_or_default(),
                    age_secs: self
                        .read
                        .get(market.ticker())
                        .and_then(|read| read.at_micros)
                        .map(|at| {
                            let at_ms = u64::try_from(at / 1_000).unwrap_or(0);
                            (self.clock)().saturating_sub(at_ms) / 1000
                        }),
                    stale_secs: self
                        .read
                        .get(market.ticker())
                        .and_then(|read| read.at_micros)
                        .and_then(|at| {
                            let at_ms = u64::try_from(at / 1_000).unwrap_or(0);
                            stale_secs((self.clock)().saturating_sub(at_ms))
                        }),
                }
            })
            .collect();
        let selected = self
            .selected
            .as_ref()
            .map(|market| self.chart_of(market, self.period));
        MarketSnapshot {
            period: self.period,
            tiles,
            connection: self.connection,
            last_message: self.last_message,
            listing: self.listing.clone(),
            chart_failed: matches!(selected, Some(ChartView::Failed)),
            chart: match selected {
                Some(ChartView::Ready(chart)) => Some(chart),
                _ => None,
            },
            charts: self
                .charts
                .iter()
                .map(|key| (key.clone(), self.chart_of(&key.market, key.period)))
                .collect(),
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Watch(market) => {
                if !self.watched.contains(&market) {
                    self.watched.push(market);
                }
            }
            Command::Unwatch(market) => self.watched.retain(|m| *m != market),
            Command::SetPeriod(period) => self.period = period,
            Command::Select(market) => self.selected = market,
            Command::SetCharts(charts) => self.charts = charts,
            // Read it again at the next look.
            Command::RefreshListing => {
                if !matches!(self.listing, Listing::Ready(_))
                    || self
                        .listing_at
                        .is_none_or(|at| at.elapsed() >= self.timings.listing)
                {
                    self.listing_at = None;
                }
            }
        }
        // What is shown changed: its prices and candles are wanted now.
        self.prices_at = None;
    }
}

async fn run(
    mut state: State,
    tx: watch::Sender<MarketSnapshot>,
    mut commands: mpsc::UnboundedReceiver<Command>,
) {
    let (events_tx, mut events) = mpsc::unbounded_channel();
    loop {
        if state
            .listing_at
            .is_none_or(|at| at.elapsed() >= state.timings.listing)
        {
            state.read_listing().await;
        }
        if state.moved
            || state
                .prices_at
                .is_none_or(|at| at.elapsed() >= state.timings.prices)
        {
            state.read_prices().await;
        }
        state.read_candles().await;
        state.keep_stream(&events_tx);
        let next = state.snapshot();
        tx.send_if_modified(|held| {
            let changed = *held != next;
            if changed {
                *held = next;
            }
            changed
        });
        if tx.is_closed() {
            break;
        }
        tokio::select! {
            command = commands.recv() => match command {
                Some(command) => {
                    state.apply(command);
                    while let Ok(more) = commands.try_recv() {
                        state.apply(more);
                    }
                }
                // The feed was dropped.
                None => break,
            },
            Some(event) = events.recv() => {
                state.hear(&event);
                while let Ok(more) = events.try_recv() {
                    state.hear(&more);
                }
            }
            _ = tokio::time::sleep(state.timings.tick) => {}
        }
    }
}

impl MarketFeed {
    /// Start against the open environment's galata-markets, on the current
    /// Tokio runtime.
    pub fn through(client: Client, period: MarketPeriod, watched: Vec<MarketId>) -> Self {
        Self::through_with(client, system_clock(), Timings::default(), period, watched)
    }

    /// The same, with the clock and timings given.
    pub fn through_with(
        client: Client,
        clock: Clock,
        timings: Timings,
        period: MarketPeriod,
        watched: Vec<MarketId>,
    ) -> Self {
        let (tx, snapshots) = watch::channel(MarketSnapshot {
            period,
            ..MarketSnapshot::default()
        });
        let (commands, rx) = mpsc::unbounded_channel();
        let state = State {
            client,
            clock,
            timings,
            period,
            // An option's figures are read by its own panel.
            watched: watched.into_iter().filter(|m| !m.is_option()).collect(),
            selected: None,
            charts: HashSet::new(),
            listing: Listing::Loading,
            captured: None,
            classes: HashMap::new(),
            listing_at: None,
            read: HashMap::new(),
            said: HashMap::new(),
            candles: HashMap::new(),
            prices_at: None,
            moved: false,
            connection: Connection::Connecting,
            last_message: None,
            stream: None,
        };
        let task = tokio::spawn(run(state, tx, rx));
        Self::from_parts(snapshots, commands, task)
    }
}
