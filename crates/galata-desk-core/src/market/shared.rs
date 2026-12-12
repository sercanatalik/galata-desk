//! **The shared watchlist** (`market-watchlist`, `dynamic-watchlist-on-bus`):
//! the one list capture, the watcher and every desk follow, read and changed
//! through galata-markets.
//!
//! ```text
//!   SharedFeed   GET /v1/watchlist every two seconds → SharedState
//!   Client       add a perpetual or an option, remove one, and the
//!                candidates: perpetuals by dex, an underlying's expiries,
//!                an expiry's strikes
//! ```
//!
//! **Read every two seconds rather than streamed**, as the risk view reads
//! the book: a change made on another machine shows within the five seconds
//! `market-watchlist` allows, and the desk needs no stream reader for it.
//! galata-markets also serves `/v1/watchlist/live` for clients that want one.
//!
//! The token goes only in the `Authorization` header, only to the saved
//! address, and no error carries it or a URL.

use std::fmt;
use std::time::Duration;

use reqwest::header::AUTHORIZATION;
use reqwest::{Method, StatusCode, redirect};
use serde::Deserialize;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use super::{MarketId, OPTIONS_VENUE, PERPS_VENUE};
use crate::markets::MarketsError;
use crate::risk::MarketsUrl;

/// How often the list is read.
pub const EVERY: Duration = Duration::from_secs(2);

/// One entry, as galata-markets serves it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Row {
    /// `<venue>.<dex>.<name>`.
    pub key: String,
    pub venue: String,
    #[serde(default)]
    pub dex: Option<String>,
    pub ticker: String,
    #[serde(default)]
    pub venue_name: String,
    /// `perpetual` or `option`.
    pub kind: String,
    /// Declared in the deployment: never removed from here.
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub underlying: Option<String>,
    /// As the venue printed it.
    #[serde(default)]
    pub strike: Option<String>,
    #[serde(default)]
    pub expiry_micros: Option<i64>,
    /// `call` or `put`.
    #[serde(default)]
    pub right: Option<String>,
    /// Past its expiry: shown, not live, until removed.
    #[serde(default)]
    pub expired: bool,
}

impl Row {
    /// The market it is, or `None` for a venue the desk does not show.
    pub fn market(&self) -> Option<MarketId> {
        match self.venue.as_str() {
            PERPS_VENUE => Some(match &self.dex {
                Some(dex) => MarketId::from_parts(dex, &self.ticker),
                None => MarketId::new(self.ticker.clone()),
            }),
            OPTIONS_VENUE => Some(MarketId::option(&self.ticker)),
            _ => None,
        }
    }

    /// An option's terms, where it is one.
    pub fn terms(&self) -> Option<OptionTerms> {
        Some(OptionTerms {
            underlying: self.underlying.clone()?,
            strike: self.strike.clone()?,
            expiry_micros: self.expiry_micros?,
            right: self.right.clone()?,
        })
    }
}

/// An option's terms, as a tile names them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionTerms {
    pub underlying: String,
    pub strike: String,
    pub expiry_micros: i64,
    /// `call` or `put`.
    pub right: String,
}

impl OptionTerms {
    /// `BTC 25 Dec 26 60000 P`.
    pub fn label(&self) -> String {
        let date = date_of(self.expiry_micros);
        let right = if self.right == "call" { "C" } else { "P" };
        format!("{} {date} {} {right}", self.underlying, self.strike)
    }
}

/// `25 Dec 26`, in UTC.
pub fn date_of(micros: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = micros.div_euclid(86_400_000_000);
    // Civil from days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{d} {} {:02}", MONTHS[(m - 1) as usize], y % 100)
}

#[derive(Debug, Deserialize)]
struct ListAnswer {
    #[serde(default)]
    entries: Vec<Row>,
}

/// Why galata-markets did not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SharedError {
    #[error("galata-markets could not be reached.")]
    Unreachable,
    #[error("galata-markets refused the token.")]
    TokenRefused,
    #[error("galata-markets does not grant this token watchlist changes.")]
    NotGranted,
    /// Its own words: not listed, expired, past the venue's limit, pinned.
    #[error("{0}")]
    Refused(String),
    /// Its own words: the bus or the venue's listing is not current.
    #[error("{0}")]
    Unavailable(String),
    #[error("galata-markets answered {status}.")]
    Unexpected { status: u16 },
}

/// What an add came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Added {
    /// Added, as this entry.
    New(Row),
    /// Already watched, pinned or not: nothing changed.
    AlreadyWatched(Row),
}

/// What to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Add {
    /// A Hyperliquid perpetual, on a builder dex or the main one.
    Perpetual { dex: Option<String>, ticker: String },
    /// A Derive option by its terms; `expiry` is `YYYY-MM-DD`, `strike` the
    /// decimal as listed, `right` `call` or `put`.
    Option {
        underlying: String,
        expiry: String,
        strike: String,
        right: String,
    },
}

impl Add {
    fn body(&self) -> serde_json::Value {
        match self {
            Add::Perpetual { dex, ticker } => serde_json::json!({
                "venue": PERPS_VENUE, "dex": dex, "ticker": ticker,
            }),
            Add::Option {
                underlying,
                expiry,
                strike,
                right,
            } => serde_json::json!({
                "venue": OPTIONS_VENUE, "underlying": underlying, "expiry": expiry,
                "strike": strike, "right": right,
            }),
        }
    }

    /// The perpetual a watched market is, to copy it: options are copied by
    /// their terms, which the local list never held.
    pub fn of_perpetual(market: &MarketId) -> Option<Add> {
        (!market.is_option()).then(|| Add::Perpetual {
            dex: (!market.dex().is_empty()).then(|| market.dex().to_string()),
            ticker: market.ticker().to_string(),
        })
    }
}

/// One perpetual galata-markets offers.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Perpetual {
    #[serde(default)]
    pub dex: Option<String>,
    pub ticker: String,
    #[serde(default)]
    pub active: bool,
    #[serde(default)]
    pub watched: bool,
}

/// One underlying with options.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Underlying {
    pub underlying: String,
    #[serde(default)]
    pub options: u64,
}

/// One expiry of an underlying's options.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Expiry {
    /// `YYYY-MM-DD`.
    pub date: String,
    pub expiry_micros: i64,
}

/// One listed side at a strike.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Side {
    pub name: String,
    #[serde(default)]
    pub watched: bool,
}

/// One strike, with the call and put listed there.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Strike {
    pub strike: String,
    #[serde(default)]
    pub call: Option<Side>,
    #[serde(default)]
    pub put: Option<Side>,
}

type Dec = rust_decimal::Decimal;

/// An option's figures now, from galata-markets' market window, each as the
/// venue printed it and `None` where it printed none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OptionQuote {
    /// The mid, or the mark where there is no mid.
    pub price: Option<Dec>,
    pub mark: Option<Dec>,
    pub bid: Option<Dec>,
    pub bid_size: Option<Dec>,
    pub ask: Option<Dec>,
    pub ask_size: Option<Dec>,
    /// The underlying's index, as the option's mark states it.
    pub index: Option<Dec>,
    pub open_interest: Option<Dec>,
    /// Implied volatility at the mark, bid and ask, as a fraction a year.
    pub iv: Option<Dec>,
    pub bid_iv: Option<Dec>,
    pub ask_iv: Option<Dec>,
    pub delta: Option<Dec>,
    pub gamma: Option<Dec>,
    pub vega: Option<Dec>,
    pub theta: Option<Dec>,
}

#[derive(Debug, Deserialize)]
struct Seen {
    value: String,
}

#[derive(Debug, Default, Deserialize)]
struct BookRow {
    #[serde(default)]
    bid: Option<String>,
    #[serde(default)]
    bid_size: Option<String>,
    #[serde(default)]
    ask: Option<String>,
    #[serde(default)]
    ask_size: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct PricingRow {
    #[serde(default)]
    iv: Option<String>,
    #[serde(default)]
    bid_iv: Option<String>,
    #[serde(default)]
    ask_iv: Option<String>,
    #[serde(default)]
    delta: Option<String>,
    #[serde(default)]
    gamma: Option<String>,
    #[serde(default)]
    vega: Option<String>,
    #[serde(default)]
    theta: Option<String>,
}

#[derive(Debug, Deserialize)]
struct PriceRow {
    #[serde(default)]
    price: Option<Seen>,
    #[serde(default)]
    mark: Option<Seen>,
    #[serde(default)]
    book: Option<BookRow>,
    #[serde(default)]
    index: Option<String>,
    #[serde(default)]
    open_interest: Option<String>,
    #[serde(default)]
    pricing: Option<PricingRow>,
}

impl PriceRow {
    fn quote(self) -> OptionQuote {
        let seen = |s: Option<Seen>| s.and_then(|s| s.value.parse().ok());
        let text = |s: Option<String>| s.and_then(|s| s.parse().ok());
        let book = self.book.unwrap_or_default();
        let pricing = self.pricing.unwrap_or_default();
        OptionQuote {
            price: seen(self.price),
            mark: seen(self.mark),
            bid: text(book.bid),
            bid_size: text(book.bid_size),
            ask: text(book.ask),
            ask_size: text(book.ask_size),
            index: text(self.index),
            open_interest: text(self.open_interest),
            iv: text(pricing.iv),
            bid_iv: text(pricing.bid_iv),
            ask_iv: text(pricing.ask_iv),
            delta: text(pricing.delta),
            gamma: text(pricing.gamma),
            vega: text(pricing.vega),
            theta: text(pricing.theta),
        }
    }
}

/// **A sampled series** galata-markets builds bars of, for an option the
/// venue gives no candles for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sampled {
    /// The venue's mark.
    Mark,
    /// The venue's implied volatility at the mark, a fraction a year.
    Iv,
}

impl Sampled {
    /// As galata-markets names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Sampled::Mark => "mark",
            Sampled::Iv => "iv",
        }
    }
}

/// One bar of `/v1/candles`, decimals as exact strings.
#[derive(Debug, Deserialize)]
struct SampledBar {
    start_micros: i64,
    open: String,
    high: String,
    low: String,
    close: String,
}

/// Fold bars into wider ones of `width_ms`, each aligned to the epoch: the
/// first open, the highest high, the lowest low and the last close.
fn fold_candles(
    candles: Vec<super::candles::Candle>,
    width_ms: u64,
) -> Vec<super::candles::Candle> {
    let mut out: Vec<super::candles::Candle> = Vec::new();
    for c in candles {
        let start = c.open_ms - c.open_ms % width_ms;
        match out.last_mut() {
            Some(last) if last.open_ms == start => {
                last.high = last.high.max(c.high);
                last.low = last.low.min(c.low);
                last.close = c.close;
            }
            _ => out.push(super::candles::Candle {
                open_ms: start,
                ..c
            }),
        }
    }
    out
}

/// galata-markets, for the shared watchlist.
#[derive(Clone)]
pub struct Client {
    pub(super) http: reqwest::Client,
    /// The full URL of the API, with no trailing slash.
    url: String,
    /// The token sent with each request; `None` through an open
    /// environment, which admits the login and takes none.
    token: Option<String>,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("token", &"<hidden>")
            .finish()
    }
}

impl Client {
    pub fn new(url: MarketsUrl, token: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .redirect(redirect::Policy::none())
            .user_agent(concat!("galata-desk/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client builds with static settings");
        Self {
            http,
            url: url.as_str().to_string(),
            token: Some(token.into().trim().to_string()),
        }
    }

    /// The shared watchlist of an open environment: asked of its
    /// galata-markets as the desk's one client asks, with no address and no
    /// token of its own (`desk-data-source`).
    pub fn through(markets: &crate::markets::Client) -> Self {
        Self {
            http: markets.http(),
            url: markets.route(""),
            token: None,
        }
    }

    pub(super) fn at(&self, path: &str) -> String {
        format!("{}{path}", self.url)
    }

    pub(super) async fn answer(
        &self,
        request: reqwest::RequestBuilder,
    ) -> Result<serde_json::Value, SharedError> {
        let request = match &self.token {
            Some(token) => request.header(AUTHORIZATION, format!("Bearer {token}")),
            None => request,
        };
        let r = request
            .send()
            .await
            // The library's error names the URL; it is dropped here.
            .map_err(|_| SharedError::Unreachable)?;
        let status = r.status();
        let body: serde_json::Value = r.json().await.unwrap_or(serde_json::Value::Null);
        let said = || {
            body["error"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| format!("galata-markets answered {}.", status.as_u16()))
        };
        match status {
            StatusCode::OK | StatusCode::CREATED => Ok(body),
            StatusCode::UNAUTHORIZED => Err(SharedError::TokenRefused),
            StatusCode::FORBIDDEN => Err(SharedError::NotGranted),
            StatusCode::UNPROCESSABLE_ENTITY | StatusCode::CONFLICT => {
                Err(SharedError::Refused(said()))
            }
            StatusCode::SERVICE_UNAVAILABLE => Err(SharedError::Unavailable(said())),
            s => Err(SharedError::Unexpected { status: s.as_u16() }),
        }
    }

    pub(super) fn parsed<T: serde::de::DeserializeOwned>(
        value: serde_json::Value,
    ) -> Result<T, SharedError> {
        serde_json::from_value(value).map_err(|_| SharedError::Unexpected { status: 200 })
    }

    /// `GET /v1/watchlist`: every entry, pinned first.
    pub async fn list(&self) -> Result<Vec<Row>, SharedError> {
        let body = self.answer(self.http.get(self.at("/v1/watchlist"))).await?;
        Ok(Self::parsed::<ListAnswer>(body)?.entries)
    }

    /// `POST /v1/watchlist`.
    pub async fn add(&self, add: &Add) -> Result<Added, SharedError> {
        let body = self
            .answer(self.http.post(self.at("/v1/watchlist")).json(&add.body()))
            .await?;
        let row: Row = Self::parsed(body["entry"].clone())?;
        Ok(if body["already_watched"].as_bool().unwrap_or(false) {
            Added::AlreadyWatched(row)
        } else {
            Added::New(row)
        })
    }

    /// `DELETE /v1/watchlist/{venue}/{dex}/{name}`: whether it was there.
    pub async fn remove(&self, market: &MarketId) -> Result<bool, SharedError> {
        let dex = if market.is_option() || market.dex().is_empty() {
            "main"
        } else {
            market.dex()
        };
        let path = format!(
            "/v1/watchlist/{}/{dex}/{}",
            market.venue(),
            market.venue_name()
        );
        let body = self.answer(self.http.delete(self.at(&path))).await?;
        Ok(body["removed"].as_bool().unwrap_or(false))
    }

    /// Hyperliquid's perpetuals, by dex. Searched here, as the venue's own
    /// list is searched in the add action: a few hundred rows.
    pub async fn perpetuals(&self) -> Result<Vec<Perpetual>, SharedError> {
        let body = self
            .answer(
                self.http
                    .get(self.at(&format!("/v1/watchlist/candidates/{PERPS_VENUE}"))),
            )
            .await?;
        Self::parsed(body["perpetuals"].clone())
    }

    /// Each option's mid and mark now, by its venue name. One the window
    /// holds nothing of is left out.
    pub async fn option_quotes(
        &self,
        names: &[String],
    ) -> Result<std::collections::BTreeMap<String, OptionQuote>, SharedError> {
        if names.is_empty() {
            return Ok(Default::default());
        }
        // Venue names are letters, digits, `-` and `_`: nothing to escape.
        let path = format!(
            "/v1/prices?venue={OPTIONS_VENUE}&tickers={}",
            names.join(",")
        );
        let body = self.answer(self.http.get(self.at(&path))).await?;
        let rows: std::collections::BTreeMap<String, PriceRow> =
            Self::parsed(body["prices"].clone())?;
        Ok(rows
            .into_iter()
            .map(|(name, row)| (name, row.quote()))
            .collect())
    }

    /// **An option's bars of a sampled series** (`market-periods`): its mark
    /// as candles, or its implied volatility, at `interval` over
    /// `[from_ms, to_ms)`, oldest first, from `GET /v1/candles`. galata-markets
    /// offers no three-day bars, so those are folded here from daily ones.
    pub async fn candles(
        &self,
        market: &MarketId,
        series: Sampled,
        interval: super::Interval,
        from_ms: u64,
        to_ms: u64,
    ) -> Result<Vec<super::candles::Candle>, SharedError> {
        let (period, fold) = match interval {
            super::Interval::D3 => ("1d", 3),
            other => (other.as_str(), 1),
        };
        // Venue names are letters, digits, `-` and `_`: nothing to escape.
        let path = format!(
            "/v1/candles?venue={}&ticker={}&period={period}&series={}&from={}&to={}&format=json",
            market.venue(),
            market.venue_name(),
            series.as_str(),
            from_ms.saturating_mul(1_000),
            to_ms.saturating_mul(1_000),
        );
        let body = self.answer(self.http.get(self.at(&path))).await?;
        let bars: Vec<SampledBar> = Self::parsed(body["bars"].clone())?;
        let mut candles = Vec::with_capacity(bars.len());
        for bar in bars {
            let price = |s: &str| {
                s.parse::<rust_decimal::Decimal>()
                    .map_err(|_| SharedError::Unexpected { status: 200 })
            };
            candles.push(super::candles::Candle {
                open_ms: (bar.start_micros / 1_000) as u64,
                open: price(&bar.open)?,
                high: price(&bar.high)?,
                low: price(&bar.low)?,
                close: price(&bar.close)?,
            });
        }
        Ok(if fold > 1 {
            fold_candles(candles, interval.millis())
        } else {
            candles
        })
    }

    /// Derive's underlyings with options.
    pub async fn underlyings(&self) -> Result<Vec<Underlying>, SharedError> {
        let body = self
            .answer(
                self.http
                    .get(self.at(&format!("/v1/watchlist/candidates/{OPTIONS_VENUE}"))),
            )
            .await?;
        Self::parsed(body["underlyings"].clone())
    }

    /// An underlying's expiries.
    pub async fn expiries(&self, underlying: &str) -> Result<Vec<Expiry>, SharedError> {
        let body = self
            .answer(self.http.get(self.at(&format!(
                "/v1/watchlist/candidates/{OPTIONS_VENUE}/{underlying}"
            ))))
            .await?;
        Self::parsed(body["expiries"].clone())
    }

    /// One expiry's strikes, each with its call and put.
    pub async fn strikes(
        &self,
        underlying: &str,
        expiry: &str,
    ) -> Result<Vec<Strike>, SharedError> {
        let body = self
            .answer(self.http.get(self.at(&format!(
                "/v1/watchlist/candidates/{OPTIONS_VENUE}/{underlying}/{expiry}"
            ))))
            .await?;
        Self::parsed(body["strikes"].clone())
    }
}

/// **The same requests on the desk's one galata-markets client**
/// (`merge-controlroom-into-desk`, design D4): no token, and
/// [`MarketsError`] for what went wrong. The client above goes when the
/// Markets section reads through this one.
impl crate::markets::Client {
    /// `GET /v1/watchlist`: every entry, pinned first.
    pub async fn watchlist(&self) -> Result<Vec<Row>, MarketsError> {
        let body = self.json(Method::GET, "/v1/watchlist", None).await?;
        Ok(parsed::<ListAnswer>(body)?.entries)
    }

    /// `POST /v1/watchlist`.
    pub async fn watch(&self, add: &Add) -> Result<Added, MarketsError> {
        let body = self
            .json(Method::POST, "/v1/watchlist", Some(add.body()))
            .await?;
        let row: Row = parsed(body["entry"].clone())?;
        Ok(if body["already_watched"].as_bool().unwrap_or(false) {
            Added::AlreadyWatched(row)
        } else {
            Added::New(row)
        })
    }

    /// `DELETE /v1/watchlist/{venue}/{dex}/{name}`: whether it was there.
    pub async fn unwatch(&self, market: &MarketId) -> Result<bool, MarketsError> {
        let dex = if market.is_option() || market.dex().is_empty() {
            "main"
        } else {
            market.dex()
        };
        let path = format!(
            "/v1/watchlist/{}/{dex}/{}",
            market.venue(),
            market.venue_name()
        );
        let body = self.json(Method::DELETE, &path, None).await?;
        Ok(body["removed"].as_bool().unwrap_or(false))
    }

    /// Hyperliquid's perpetuals, by dex. Searched here, as the venue's own
    /// list is searched in the add action: a few hundred rows.
    pub async fn perpetuals(&self) -> Result<Vec<Perpetual>, MarketsError> {
        let body = self
            .json(
                Method::GET,
                &format!("/v1/watchlist/candidates/{PERPS_VENUE}"),
                None,
            )
            .await?;
        parsed(body["perpetuals"].clone())
    }

    /// Each option's mid and mark now, by its venue name. One the window
    /// holds nothing of is left out.
    pub async fn option_quotes(
        &self,
        names: &[String],
    ) -> Result<std::collections::BTreeMap<String, OptionQuote>, MarketsError> {
        if names.is_empty() {
            return Ok(Default::default());
        }
        // Venue names are letters, digits, `-` and `_`: nothing to escape.
        let path = format!(
            "/v1/prices?venue={OPTIONS_VENUE}&tickers={}",
            names.join(",")
        );
        let body = self.json(Method::GET, &path, None).await?;
        let rows: std::collections::BTreeMap<String, PriceRow> = parsed(body["prices"].clone())?;
        Ok(rows
            .into_iter()
            .map(|(name, row)| (name, row.quote()))
            .collect())
    }

    /// **An option's bars of a sampled series** (`market-periods`): its mark
    /// as candles, or its implied volatility, at `interval` over
    /// `[from_ms, to_ms)`, oldest first, from `GET /v1/candles`. galata-markets
    /// offers no three-day bars, so those are folded here from daily ones.
    pub async fn sampled_candles(
        &self,
        market: &MarketId,
        series: Sampled,
        interval: super::Interval,
        from_ms: u64,
        to_ms: u64,
    ) -> Result<Vec<super::candles::Candle>, MarketsError> {
        let (period, fold) = match interval {
            super::Interval::D3 => ("1d", 3),
            other => (other.as_str(), 1),
        };
        // Venue names are letters, digits, `-` and `_`: nothing to escape.
        let path = format!(
            "/v1/candles?venue={}&ticker={}&period={period}&series={}&from={}&to={}&format=json",
            market.venue(),
            market.venue_name(),
            series.as_str(),
            from_ms.saturating_mul(1_000),
            to_ms.saturating_mul(1_000),
        );
        let body = self.json(Method::GET, &path, None).await?;
        let bars: Vec<SampledBar> = parsed(body["bars"].clone())?;
        let mut candles = Vec::with_capacity(bars.len());
        for bar in bars {
            let price = |s: &str| {
                s.parse::<rust_decimal::Decimal>()
                    .map_err(|_| MarketsError::Unexpected { status: 200 })
            };
            candles.push(super::candles::Candle {
                open_ms: (bar.start_micros / 1_000) as u64,
                open: price(&bar.open)?,
                high: price(&bar.high)?,
                low: price(&bar.low)?,
                close: price(&bar.close)?,
            });
        }
        Ok(if fold > 1 {
            fold_candles(candles, interval.millis())
        } else {
            candles
        })
    }

    /// Derive's underlyings with options.
    pub async fn underlyings(&self) -> Result<Vec<Underlying>, MarketsError> {
        let body = self
            .json(
                Method::GET,
                &format!("/v1/watchlist/candidates/{OPTIONS_VENUE}"),
                None,
            )
            .await?;
        parsed(body["underlyings"].clone())
    }

    /// An underlying's expiries.
    pub async fn expiries(&self, underlying: &str) -> Result<Vec<Expiry>, MarketsError> {
        let body = self
            .json(
                Method::GET,
                &format!("/v1/watchlist/candidates/{OPTIONS_VENUE}/{underlying}"),
                None,
            )
            .await?;
        parsed(body["expiries"].clone())
    }

    /// One expiry's strikes, each with its call and put.
    pub async fn strikes(
        &self,
        underlying: &str,
        expiry: &str,
    ) -> Result<Vec<Strike>, MarketsError> {
        let body = self
            .json(
                Method::GET,
                &format!("/v1/watchlist/candidates/{OPTIONS_VENUE}/{underlying}/{expiry}"),
                None,
            )
            .await?;
        parsed(body["strikes"].clone())
    }
}

fn parsed<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T, MarketsError> {
    serde_json::from_value(value).map_err(|_| MarketsError::Unexpected { status: 200 })
}

/// The shared watchlist as last read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SharedState {
    /// The last list read, kept when a later read fails. `None` before the
    /// first.
    pub rows: Option<Vec<Row>>,
    /// Why the latest read failed; `None` when it succeeded.
    pub problem: Option<SharedError>,
}

impl SharedState {
    /// Whether the list can be changed now: the latest read succeeded.
    pub fn reachable(&self) -> bool {
        self.rows.is_some() && self.problem.is_none()
    }
}

/// A running reader of the shared watchlist. Dropping it stops the reading.
pub struct SharedFeed {
    states: watch::Receiver<SharedState>,
    task: JoinHandle<()>,
}

impl SharedFeed {
    /// Read `/v1/watchlist` every [`EVERY`] on the current Tokio runtime, the
    /// first time at once.
    pub fn start(client: Client) -> Self {
        Self::start_every(client, EVERY)
    }

    /// The same, at another interval (for tests).
    pub fn start_every(client: Client, every: Duration) -> Self {
        let (tx, states) = watch::channel(SharedState::default());
        let task = tokio::spawn(async move {
            let mut ticks = tokio::time::interval(every);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let mut next = tx.borrow().clone();
                match client.list().await {
                    Ok(rows) => {
                        next.rows = Some(rows);
                        next.problem = None;
                    }
                    Err(e) => next.problem = Some(e),
                }
                if *tx.borrow() != next && tx.send(next).is_err() {
                    break;
                }
            }
        });
        Self { states, task }
    }

    /// A receiver that always holds the latest state.
    pub fn states(&self) -> watch::Receiver<SharedState> {
        self.states.clone()
    }
}

impl Drop for SharedFeed {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// **What a first connection copies** (`market-watchlist`): each local
/// market the shared list does not hold, in the local order. Options were
/// never local, so there are none to copy.
pub fn to_copy(local: &[MarketId], shared: &[Row]) -> Vec<MarketId> {
    let held: Vec<MarketId> = shared.iter().filter_map(Row::market).collect();
    local
        .iter()
        .filter(|m| !m.is_option() && !held.contains(m))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(json: serde_json::Value) -> Row {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn a_row_is_the_market_it_names() {
        let nvda = row(serde_json::json!({
            "key": "hyperliquid.xyz.NVDA", "venue": "hyperliquid", "dex": "xyz",
            "ticker": "NVDA", "venue_name": "NVDA", "kind": "perpetual", "pinned": false,
            "expired": false
        }));
        assert_eq!(nvda.market(), Some(MarketId::new("xyz:NVDA")));
        let put = row(serde_json::json!({
            "key": "derive-xyz.main.BTC-20261225-60000-P", "venue": "derive-xyz",
            "ticker": "BTC-20261225-60000-P", "venue_name": "BTC-20261225-60000-P",
            "kind": "option", "pinned": false, "underlying": "BTC", "strike": "60000",
            "expiry_micros": 1_798_185_600_000_000i64, "right": "put", "expired": false
        }));
        assert_eq!(put.market(), Some(MarketId::option("BTC-20261225-60000-P")));
        assert_eq!(put.terms().unwrap().label(), "BTC 25 Dec 26 60000 P");
    }

    #[test]
    fn an_options_figures_are_read_as_printed() {
        let row: PriceRow = serde_json::from_value(serde_json::json!({
            "price": {"value": "1515", "at_micros": 1},
            "mark": {"value": "1512.4", "at_micros": 1},
            "book": {"bid": "1500", "bid_size": "2.5", "ask": "1530", "ask_size": "1", "at_micros": 1},
            "index": "61234.5", "open_interest": "120",
            "pricing": {"iv": "0.52", "bid_iv": null, "ask_iv": "0.55", "delta": "-0.31",
                        "gamma": "0.00002", "vega": "88.1", "theta": "-41.7", "rho": null,
                        "forward": "61300", "at_micros": 1}
        }))
        .unwrap();
        let q = row.quote();
        let d = |s: &str| s.parse::<Dec>().unwrap();
        assert_eq!(q.price, Some(d("1515")));
        assert_eq!(q.bid_size, Some(d("2.5")));
        assert_eq!(q.index, Some(d("61234.5")));
        assert_eq!(q.iv, Some(d("0.52")));
        assert_eq!(q.bid_iv, None, "printed as none, read as none");
        assert_eq!(q.delta, Some(d("-0.31")));
    }

    #[test]
    fn the_copy_takes_each_local_market_not_already_shared_in_order() {
        let shared = vec![
            row(
                serde_json::json!({"key": "hyperliquid.main.BTC", "venue": "hyperliquid",
                "ticker": "BTC", "kind": "perpetual", "pinned": true}),
            ),
            row(
                serde_json::json!({"key": "hyperliquid.main.ETH", "venue": "hyperliquid",
                "ticker": "ETH", "kind": "perpetual", "pinned": true}),
            ),
        ];
        let local = [
            MarketId::new("ETH"),
            MarketId::new("xyz:NVDA"),
            MarketId::new("DOGE"),
        ];
        assert_eq!(
            to_copy(&local, &shared),
            [MarketId::new("xyz:NVDA"), MarketId::new("DOGE")]
        );
        assert_eq!(
            Add::of_perpetual(&MarketId::new("xyz:NVDA")),
            Some(Add::Perpetual {
                dex: Some("xyz".into()),
                ticker: "NVDA".into()
            })
        );
    }
}
