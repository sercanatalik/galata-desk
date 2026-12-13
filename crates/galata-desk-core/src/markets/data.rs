//! **What galata-markets holds of the accounts and the markets**: the
//! accounts and each one's state now and history, prices now, candles and
//! instruments. Rows are the ledger projection's own columns, decimals as
//! exact text, so each section reads the columns it shows from them.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_json::Value;

use super::{Client, MarketsError};

/// One account galata-markets holds, named by venue and alias, never an
/// address.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Account {
    pub venue: String,
    pub alias: String,
    /// The venue's own name for it, where it has one.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub paper: bool,
    /// `master` or `sub_account`, as its ledger last recorded it; `None`
    /// where none is recorded, or from a galata-markets that states none.
    #[serde(default)]
    pub role: Option<String>,
    /// When the ledger last finished reading the account's events, in
    /// microseconds (`redesign-desk-history`); `None` where not stated.
    #[serde(default)]
    pub events_read_micros: Option<i64>,
    /// A paper account's epoch.
    #[serde(default)]
    pub epoch: Option<u32>,
    /// Each kind's newest time; `None` for a kind held of no time yet.
    #[serde(default)]
    pub kinds: BTreeMap<String, Option<i64>>,
}

impl Account {
    /// `<venue>/<alias>`.
    pub fn label(&self) -> String {
        format!("{}/{}", self.venue, self.alias)
    }
}

#[derive(Deserialize)]
struct Accounts {
    #[serde(default)]
    accounts: Vec<Account>,
}

/// One state kind's newest set.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Set {
    /// When the ledger read it.
    pub read_micros: i64,
    /// `stream` or `projection`.
    #[serde(default)]
    pub source: Option<String>,
    /// Its position in the account stream, where it came from there.
    #[serde(default)]
    pub position: Option<u64>,
    /// Empty for a flat account: read, and holding nothing.
    #[serde(default)]
    pub rows: Vec<Value>,
}

/// What an account holds now: each state kind's newest set.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Now {
    #[serde(default)]
    pub kinds: BTreeMap<String, Set>,
    /// The kinds held nowhere: unknown, never empty.
    #[serde(default)]
    pub absent: Vec<String>,
    /// Whether the account stream was read; without it a set may be older
    /// than the stream's.
    #[serde(default)]
    pub stream_reached: Option<bool>,
}

impl Now {
    /// A kind's rows; `None` where galata-markets holds none of the kind,
    /// which is not the same as an empty set.
    pub fn rows(&self, kind: &str) -> Option<&[Value]> {
        self.kinds.get(kind).map(|set| set.rows.as_slice())
    }
}

/// One kind's rows over a window, oldest first.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct History {
    #[serde(default)]
    pub rows: Vec<Value>,
    /// Up to where the projection answered; the stream answered after it.
    #[serde(default)]
    pub bound_micros: Option<i64>,
    /// The stream position read to: the live stream continues after it.
    #[serde(default)]
    pub position: Option<u64>,
}

/// A value and when it was true.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Timed {
    pub value: String,
    pub at_micros: i64,
}

/// The best bid and ask, with their sizes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Book {
    #[serde(default)]
    pub bid: Option<String>,
    #[serde(default)]
    pub bid_size: Option<String>,
    #[serde(default)]
    pub ask: Option<String>,
    #[serde(default)]
    pub ask_size: Option<String>,
    pub at_micros: i64,
}

/// One ticker's prices now, from the market window.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Price {
    /// The mid, or the mark where there is none.
    #[serde(default)]
    pub price: Option<Timed>,
    #[serde(default)]
    pub mid: Option<Timed>,
    #[serde(default)]
    pub mark: Option<Timed>,
    #[serde(default)]
    pub book: Option<Book>,
    #[serde(default)]
    pub index: Option<String>,
    #[serde(default)]
    pub open_interest: Option<String>,
    /// With `since`: the highest and lowest price since that moment.
    #[serde(default)]
    pub high: Option<Timed>,
    #[serde(default)]
    pub low: Option<Timed>,
    /// An option's pricing, as the venue printed it.
    #[serde(default)]
    pub pricing: Option<Value>,
}

/// Prices now for the tickers asked.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Prices {
    #[serde(default)]
    pub prices: BTreeMap<String, Price>,
    /// Tickers the window holds nothing of: not captured, or silent.
    #[serde(default)]
    pub absent: Vec<String>,
}

/// One candle, decimals as exact text.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Bar {
    pub start_micros: i64,
    pub open: String,
    pub high: String,
    pub low: String,
    pub close: String,
    /// `None` on a sampled series, which has no volume.
    #[serde(default)]
    pub volume: Option<String>,
    /// Whether every source of the bar was held.
    #[serde(default)]
    pub complete: bool,
    /// Whether no source of the bar was held.
    #[serde(default)]
    pub gap: bool,
    /// `false` on the bar still forming.
    #[serde(default)]
    pub is_final: bool,
}

/// Candles at a period.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Candles {
    #[serde(default)]
    pub bars: Vec<Bar>,
    /// Where the tape ends; `None` where it holds none of the venue.
    #[serde(default)]
    pub bound: Option<Value>,
    /// The `[from, to)` spans no source covers.
    #[serde(default)]
    pub unsourced: Vec<Value>,
}

/// One instrument and what the tape holds for it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Instrument {
    pub venue: String,
    pub ticker: String,
    #[serde(default)]
    pub datasets: Vec<String>,
    /// Its reference data; `None` where none is held yet.
    #[serde(default)]
    pub reference: Option<Value>,
}

/// One instrument's funding rows from the tape, over a window.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FundingTape {
    /// Where the tape ends for the venue; `None` where it holds none of it.
    #[serde(default)]
    pub bound: Option<u64>,
    /// Oldest first, in the tape's own columns: `at_micros`, `rate` as an
    /// exact decimal string, `next_micros`, `premium`.
    #[serde(default)]
    pub rows: Vec<Value>,
}

impl Client {
    /// `GET /v1/accounts`: every account held, real and paper.
    pub async fn accounts(&self) -> Result<Vec<Account>, MarketsError> {
        Ok(self.get::<Accounts>("/v1/accounts").await?.accounts)
    }

    /// `GET /v1/accounts/{venue}/{alias}/now`.
    pub async fn account_now(&self, venue: &str, alias: &str) -> Result<Now, MarketsError> {
        self.get(&format!("/v1/accounts/{venue}/{alias}/now")).await
    }

    /// `GET /v1/accounts/{venue}/{alias}/{kind}?from&to`: one kind's rows
    /// over a window of venue time, in microseconds. More than 31 days or
    /// 200,000 rows is refused, never cut short.
    pub async fn account_history(
        &self,
        venue: &str,
        alias: &str,
        kind: &str,
        from_micros: i64,
        to_micros: i64,
    ) -> Result<History, MarketsError> {
        self.get(&format!(
            "/v1/accounts/{venue}/{alias}/{kind}?from={from_micros}&to={to_micros}"
        ))
        .await
    }

    /// `GET /v1/prices`: each ticker's newest mid and mark, and with
    /// `since_micros` its range since then. At most 500 tickers.
    pub async fn prices(
        &self,
        venue: &str,
        tickers: &[String],
        since_micros: Option<i64>,
    ) -> Result<Prices, MarketsError> {
        if tickers.is_empty() {
            return Ok(Prices {
                prices: BTreeMap::new(),
                absent: Vec::new(),
            });
        }
        // Tickers are letters, digits, `-`, `_` and `:`: nothing to escape.
        let mut path = format!("/v1/prices?venue={venue}&tickers={}", tickers.join(","));
        if let Some(since) = since_micros {
            path.push_str(&format!("&since={since}"));
        }
        self.get(&path).await
    }

    /// `GET /v1/candles?format=json`: an instrument's candles at a period.
    pub async fn candles(
        &self,
        venue: &str,
        ticker: &str,
        period: &str,
        from_micros: i64,
        to_micros: i64,
    ) -> Result<Candles, MarketsError> {
        self.get(&format!(
            "/v1/candles?venue={venue}&ticker={ticker}&period={period}\
             &from={from_micros}&to={to_micros}&format=json"
        ))
        .await
    }

    /// `GET /v1/tape/funding?format=json&every`: an instrument's funding
    /// over `[from, to)`, in microseconds, as the newest row of each span of
    /// `every_micros`. A row is placed by its venue time, or by when it was
    /// received where the venue stated none. More than 31 days is refused,
    /// never cut short.
    pub async fn funding_tape(
        &self,
        venue: &str,
        ticker: &str,
        from_micros: i64,
        to_micros: i64,
        every_micros: i64,
    ) -> Result<FundingTape, MarketsError> {
        self.get(&format!(
            "/v1/tape/funding?venue={venue}&ticker={ticker}\
             &from={from_micros}&to={to_micros}&format=json&every={every_micros}"
        ))
        .await
    }

    /// `GET /v1/instruments?venue`: every instrument of a venue.
    pub async fn instruments(&self, venue: &str) -> Result<Vec<Instrument>, MarketsError> {
        self.get(&format!("/v1/instruments?venue={venue}")).await
    }

    /// `GET /v1/venues`: each venue, its dexes and its capture's health.
    pub async fn venues(&self) -> Result<Value, MarketsError> {
        self.get("/v1/venues").await
    }
}
