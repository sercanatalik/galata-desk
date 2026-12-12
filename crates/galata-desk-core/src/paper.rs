//! **Paper accounts, as galata-markets serves them** (`add-paper-trading`,
//! `paper-desk`).
//!
//! A paper account is executed by galata-paper and read, like any account,
//! from galata-markets: its state at `/v1/accounts/paper/<alias>/now`, its
//! fills from history. Its orders are placed, amended and cancelled at
//! `/v1/paper/accounts/<alias>/orders`. **Nothing here signs, reads a key, or
//! reaches a venue**: the order ticket's real path is `trade::gate`, and this
//! is the other one.
//!
//! [`PaperFeed`] keeps a paper account's [`Snapshot`] current, in the same
//! shape the connected account's feed fills, so the panels draw it unchanged.
//! What a paper account does not have (the venue's overview, funding rates)
//! stays absent.
//!
//! **An order's id is text** in galata-markets, and a number in the desk's
//! rows. The desk's own paper orders are placed with numeric ids, so they
//! read back as themselves; an order placed elsewhere with another id is
//! shown under a stable number, and [`PaperIds`] names it again for an
//! action.
//!
//! **The token goes only in the `Authorization` header, only to the saved
//! address.** No error carries the token or a URL.

use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::AUTHORIZATION;
use reqwest::{StatusCode, redirect};
use rust_decimal::Decimal;
use serde_json::{Value, json};
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::feed::{Section, Snapshot};
use crate::market::fills::{Fill, FillSide, Fills};
use crate::model::{BalanceRow, Collateral, Holdings, OrderRow, PositionRow, Wallet};
use crate::risk::MarketsUrl;
use crate::venue::{MarginMode, Side, VenueError};

/// How often a paper account's state is read.
pub const EVERY: Duration = Duration::from_secs(2);

/// How often its fills are read.
pub const FILLS_EVERY: Duration = Duration::from_secs(10);

/// How far back its fills are read: galata-markets' window limit, less a day.
const FILLS_WINDOW_MS: u64 = 30 * 86_400_000;

/// The venue paper accounts are served under.
pub const PAPER: &str = "paper";

/// Why galata-markets did not do what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PaperError {
    #[error("galata-markets did not answer.")]
    Unreachable,
    #[error("galata-markets refused the desk's token.")]
    TokenRefused,
    #[error("galata-markets does not grant this desk paper data.")]
    NotGranted,
    #[error("No paper account {0}.")]
    NoAccount(String),
    /// galata-markets refused the request and said why: a rule the order
    /// breaks, an order no longer open.
    #[error("{0}")]
    Refused(String),
    #[error("Not placed: {0}")]
    NotPlaced(String),
    #[error("galata-markets answered in a way the desk does not read (HTTP {status}).")]
    Unexpected { status: u16 },
}

/// One paper account galata-markets lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaperAccount {
    pub alias: String,
    /// Its epoch: 1 at creation, one more at each reset.
    pub epoch: u32,
}

impl PaperAccount {
    /// How the account is named on screen: `paper/alpha`.
    pub fn label(&self) -> String {
        format!("{PAPER}/{}", self.alias)
    }
}

/// An order for the paper ticket to place.
#[derive(Debug, Clone, PartialEq)]
pub struct PaperOrder {
    /// The order's id: the desk's own are numbers, so they read back as
    /// themselves ([`next_order_id`]).
    pub client_order_id: String,
    /// `hyperliquid`, `derive-xyz`, `rh-crypto`.
    pub venue: String,
    /// The instrument as the bus names it: `BTC`, `NVDA` on dex `xyz`.
    pub ticker: String,
    /// The builder dex, where not the main one.
    pub dex: Option<String>,
    pub side: Side,
    pub size: Decimal,
    /// `None` is a market order.
    pub limit_price: Option<Decimal>,
    pub reduce_only: bool,
    /// `None` is the venue's name.
    pub strategy: Option<String>,
}

impl PaperOrder {
    fn body(&self) -> Value {
        let mut body = json!({
            "client_order_id": self.client_order_id,
            "venue": self.venue,
            "ticker": self.ticker,
            "side": match self.side { Side::Buy => "buy", Side::Sell => "sell" },
            "size": self.size.normalize().to_string(),
            "type": if self.limit_price.is_some() { "limit" } else { "market" },
            "reduce_only": self.reduce_only,
        });
        if let Some(price) = self.limit_price {
            body["limit_price"] = json!(price.normalize().to_string());
        }
        if let Some(strategy) = &self.strategy {
            body["strategy"] = json!(strategy);
        }
        if let Some(dex) = &self.dex {
            body["dex"] = json!(dex);
        }
        body
    }

    /// The strategy the order will carry: the one named, or the venue's.
    pub fn strategy_shown(&self) -> &str {
        self.strategy.as_deref().unwrap_or(&self.venue)
    }
}

/// A fresh order id: a number, so the order reads back under it in the
/// desk's rows. Time-ordered and unique within the process.
pub fn next_order_id() -> String {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let micros = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_micros() as u64)
        .unwrap_or(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % 1000;
    (micros * 1000 + n).to_string()
}

/// What placing came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placed {
    pub order_id: String,
    pub strategy: String,
    /// The same order was placed before; this did not place it again.
    pub duplicate: bool,
}

/// An order's state, as galata-markets reads it from the account.
#[derive(Debug, Clone, PartialEq)]
pub struct PaperOrderState {
    /// `open`, `filled`, `cancelled`, `rejected`, `expired`.
    pub status: String,
    /// Why it reached its status, where it says.
    pub reason: Option<String>,
    pub filled: Decimal,
    pub average_price: Option<Decimal>,
    pub remaining: Option<Decimal>,
    pub strategy: Option<String>,
}

/// The desk's number for an order, and the order's own id: what an action on
/// a row is sent with.
#[derive(Debug, Clone, Default)]
pub struct PaperIds(Arc<Mutex<BTreeMap<u64, String>>>);

impl PaperIds {
    /// The number a row shows an order id under: the id itself where it is
    /// one, else a stable hash, remembered so the id can be named again.
    pub fn number(&self, id: &str) -> u64 {
        let n = id.parse::<u64>().unwrap_or_else(|_| fnv(id));
        if let Ok(mut map) = self.0.lock() {
            map.insert(n, id.to_string());
        }
        n
    }

    /// The order id a row's number stands for.
    pub fn id(&self, n: u64) -> String {
        self.0
            .lock()
            .ok()
            .and_then(|map| map.get(&n).cloned())
            .unwrap_or_else(|| n.to_string())
    }
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

// ---- reading galata-markets' rows ------------------------------------------

fn dec(row: &Value, field: &str) -> Option<Decimal> {
    match &row[field] {
        Value::String(s) => Decimal::from_str(s).ok(),
        Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

fn text<'a>(row: &'a Value, field: &str) -> Option<&'a str> {
    row[field].as_str().filter(|s| !s.is_empty())
}

fn rows<'a>(now: &'a Value, kind: &str) -> &'a [Value] {
    now["kinds"][kind]["rows"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn market_of(row: &Value) -> String {
    text(row, "market")
        .or_else(|| text(row, "ticker"))
        .unwrap_or_default()
        .to_string()
}

/// **A paper account's holdings and open orders**, from its `/now` answer.
pub fn holdings_of(now: &Value, ids: &PaperIds) -> (Holdings, Vec<OrderRow>) {
    let positions = rows(now, "positions")
        .iter()
        .map(|row| {
            let size = dec(row, "size").unwrap_or_default();
            let entry = dec(row, "entry_price").unwrap_or_default();
            let mark = dec(row, "mark");
            let margin = dec(row, "margin_used").unwrap_or_default();
            let value = dec(row, "position_value").unwrap_or_else(|| (size * entry).abs());
            let pnl = dec(row, "unrealised_pnl").unwrap_or_default();
            PositionRow {
                account: None,
                market: market_of(row),
                dex: text(row, "dex").unwrap_or_default().to_string(),
                leverage: if margin > Decimal::ZERO {
                    u32::try_from((value / margin).round().mantissa()).unwrap_or(0)
                } else {
                    0
                },
                mode: MarginMode::Cross,
                size,
                value,
                entry,
                mark,
                pnl,
                roe: if margin > Decimal::ZERO {
                    pnl / margin
                } else {
                    Decimal::ZERO
                },
                liquidation: None,
                margin,
                // galata-markets states funding as paid; the row, received.
                funding: -dec(row, "funding_since_open").unwrap_or_default(),
                asset: None,
            }
        })
        .collect();
    let balances = rows(now, "balances")
        .iter()
        .map(|row| {
            let asset = text(row, "asset").unwrap_or_default().to_string();
            let total = dec(row, "total").unwrap_or_default();
            let hold = dec(row, "hold").unwrap_or_default();
            let usdc = asset == "USDC";
            BalanceRow {
                account: None,
                wallet: if usdc { Wallet::Perps } else { Wallet::Spot },
                usd: usdc.then_some(total),
                asset,
                total,
                on_hold: hold,
                available: total - hold,
            }
        })
        .collect();
    let equity = rows(now, "margin")
        .first()
        .and_then(|row| dec(row, "account_value"))
        .unwrap_or_default();
    let orders = rows(now, "orders")
        .iter()
        .map(|row| order_row(row, ids))
        .collect();
    (
        Holdings {
            positions,
            balances,
            // A paper account's equity is one figure, spot holdings included.
            perps_equity: equity,
            spot_equity: Decimal::ZERO,
            collateral: Collateral::Separate,
        },
        orders,
    )
}

fn order_row(row: &Value, ids: &PaperIds) -> OrderRow {
    let kind = text(row, "order_type").unwrap_or("limit");
    OrderRow {
        client_id: None,
        account: None,
        placed_ms: row["placed_micros"]
            .as_i64()
            .map_or(0, |m| (m / 1000) as u64),
        market: market_of(row),
        dex: text(row, "dex").unwrap_or_default().to_string(),
        kind: if kind == "limit" {
            "Limit".into()
        } else {
            "Market".into()
        },
        side: if text(row, "side") == Some("ask") {
            Side::Sell
        } else {
            Side::Buy
        },
        remaining: dec(row, "remaining").unwrap_or_default(),
        original: dec(row, "size").unwrap_or_default(),
        price: dec(row, "limit_price").unwrap_or_default(),
        reduce_only: row["reduce_only"].as_bool().unwrap_or(false),
        trigger: None,
        oid: ids.number(text(row, "order_id").unwrap_or_default()),
        tif: text(row, "time_in_force").map(str::to_uppercase),
        amendable: kind == "limit",
        asset: None,
        trigger_px: None,
        tpsl: None,
    }
}

/// **A paper account's fills**, from a history answer.
pub fn fills_of(history: &Value, ids: &PaperIds) -> Fills {
    let rows: Vec<Fill> = history["rows"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .map(|row| Fill {
            coin: market_of(row),
            side: if text(row, "side") == Some("ask") {
                FillSide::Sold
            } else {
                FillSide::Bought
            },
            price: dec(row, "price").unwrap_or_default(),
            size: dec(row, "size").unwrap_or_default(),
            time_ms: row["at_micros"]
                .as_i64()
                .or_else(|| row["recv_micros"].as_i64())
                .map_or(0, |m| (m / 1000) as u64),
            realised: dec(row, "closed_pnl").unwrap_or_default(),
            fee: dec(row, "fee").unwrap_or_default(),
            id: fnv(text(row, "trade_id").unwrap_or_default()),
            dir: text(row, "direction").unwrap_or_default().to_string(),
            taker: row["crossed"].as_bool().unwrap_or(false),
            oid: ids.number(text(row, "order_id").unwrap_or_default()),
            hash: String::new(),
        })
        .collect();
    Fills {
        rows,
        capped: false,
        walked: true,
    }
}

// ---- strategies (`add-strategy-attribution`) --------------------------------

/// **An account's strategies**, as galata-markets folds them: a paper
/// account's epoch, or a real account's whole history; most recent first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Strategies {
    /// The paper epoch; 0 for a real account.
    pub epoch: u32,
    /// When a real account's history begins, in microseconds.
    pub history_from: Option<i64>,
    /// When galata-markets computed it, in microseconds.
    pub computed_at: i64,
    /// Whether totals include unrealised PnL: over all of the history only.
    pub total_includes_unrealised: bool,
    /// Spot tokens whose opening holding is not known.
    pub openings_unknown: Vec<String>,
    pub rows: Vec<StrategyRow>,
}

/// One strategy's totals.
#[derive(Debug, Clone, PartialEq)]
pub struct StrategyRow {
    pub name: String,
    /// `None` where some of it is unknown: a close of an opening holding
    /// with no known entry.
    pub realised: Option<Decimal>,
    /// `None` where a mark is stale.
    pub unrealised: Option<Decimal>,
    pub fees: Decimal,
    pub funding: Decimal,
    /// `None` where a mark is stale.
    pub total: Option<Decimal>,
    /// Its net exposure in USD, summed over its risk factors.
    pub net_exposure: Decimal,
    /// Some figure is stale, or some holding could not be valued.
    pub stale: bool,
}

/// One strategy's instruments.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Instruments {
    pub strategy: String,
    pub computed_at: i64,
    pub rows: Vec<InstrumentRow>,
}

/// One strategy's holding in one instrument.
#[derive(Debug, Clone, PartialEq)]
pub struct InstrumentRow {
    pub ticker: String,
    /// `spot`, `perp` or `options`.
    pub leg: String,
    pub size: Decimal,
    pub entry: Option<Decimal>,
    /// The holding's entry is not known: an opening holding the history
    /// states none for.
    pub entry_unknown: bool,
    /// The account's opening holding in it, where it has one.
    pub opening: Option<Decimal>,
    pub mark: Option<Decimal>,
    pub realised: Option<Decimal>,
    pub unrealised: Option<Decimal>,
    pub fees: Decimal,
    pub funding: Decimal,
    pub total: Option<Decimal>,
    /// Exposure in USD by leg, and net.
    pub spot: Decimal,
    pub perp: Decimal,
    pub options: Decimal,
    pub net: Decimal,
    pub stale: bool,
}

fn exposure_sum(exposure: &Value, leg: &str) -> Decimal {
    exposure
        .as_object()
        .map(|factors| factors.values().filter_map(|f| dec(f, leg)).sum())
        .unwrap_or_default()
}

/// **A strategies answer**, read.
pub fn strategies_of(answer: &Value) -> Strategies {
    let rows = answer["strategies"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|s| {
            let unvalued = s["unvalued"].as_array().is_some_and(|u| !u.is_empty());
            Some(StrategyRow {
                name: text(s, "strategy")?.to_string(),
                realised: dec(s, "realised"),
                unrealised: dec(s, "unrealised"),
                fees: dec(s, "fees").unwrap_or_default(),
                funding: dec(s, "funding").unwrap_or_default(),
                total: dec(s, "total"),
                net_exposure: exposure_sum(&s["exposure"], "net"),
                stale: s["stale"] == true || unvalued,
            })
        })
        .collect();
    Strategies {
        epoch: answer["epoch"].as_u64().unwrap_or(0) as u32,
        history_from: answer["history_from"].as_i64(),
        computed_at: answer["computed_at"].as_i64().unwrap_or_default(),
        total_includes_unrealised: answer["total_includes_unrealised"] != false,
        openings_unknown: answer["openings_unknown"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter_map(|t| t.as_str().map(str::to_string))
            .collect(),
        rows,
    }
}

/// **A strategy's instruments answer**, read.
pub fn instruments_of(answer: &Value) -> Instruments {
    let rows = answer["instruments"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|i| {
            let x = &i["exposure"];
            Some(InstrumentRow {
                ticker: text(i, "ticker")?.to_string(),
                leg: text(i, "leg").unwrap_or("perp").to_string(),
                size: dec(i, "size").unwrap_or_default(),
                entry: dec(i, "entry"),
                entry_unknown: i["entry_unknown"] == true,
                opening: dec(i, "opening"),
                mark: dec(i, "mark"),
                realised: dec(i, "realised"),
                unrealised: dec(i, "unrealised"),
                fees: dec(i, "fees").unwrap_or_default(),
                funding: dec(i, "funding").unwrap_or_default(),
                total: dec(i, "total"),
                spot: exposure_sum(x, "spot"),
                perp: exposure_sum(x, "perp"),
                options: exposure_sum(x, "options"),
                net: exposure_sum(x, "net"),
                stale: i["stale"] == true
                    || i["unvalued"].as_array().is_some_and(|u| !u.is_empty()),
            })
        })
        .collect();
    Instruments {
        strategy: text(answer, "strategy").unwrap_or_default().to_string(),
        computed_at: answer["computed_at"].as_i64().unwrap_or_default(),
        rows,
    }
}

/// **A period of the drill-down** (`strategy-desk-view`): realised PnL, fees
/// and funding over it; positions and unrealised PnL as of now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StrategyPeriod {
    Day,
    Week,
    Month,
    #[default]
    All,
}

impl StrategyPeriod {
    pub const ALL: [StrategyPeriod; 4] = [Self::Day, Self::Week, Self::Month, Self::All];

    /// As galata-markets takes it.
    pub fn query(self) -> &'static str {
        match self {
            Self::Day => "24h",
            Self::Week => "7d",
            Self::Month => "30d",
            Self::All => "all",
        }
    }

    /// As the desk shows it, as History does.
    pub fn label(self) -> &'static str {
        match self {
            Self::Day => "24H",
            Self::Week => "7D",
            Self::Month => "30D",
            Self::All => "All",
        }
    }
}

/// One fill of a strategy, as the drill-down attributes it: its order by
/// galata-markets' own id, which a move names.
#[derive(Debug, Clone, PartialEq)]
pub struct StrategyFill {
    /// The venue's order id, or `opening:<ticker>` for an opening holding.
    pub order_id: String,
    pub ticker: String,
    /// `bid` or `ask`.
    pub side: String,
    pub size: Decimal,
    /// `None` for an opening holding with no known entry.
    pub price: Option<Decimal>,
    pub fee: Decimal,
    pub at_micros: i64,
}

impl StrategyFill {
    /// Whether it is an opening holding, not an order's fill.
    pub fn is_opening(&self) -> bool {
        self.order_id.starts_with("opening:")
    }
}

/// **A strategy fills answer**, read.
pub fn strategy_fills_of(answer: &Value) -> Vec<StrategyFill> {
    answer["rows"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
        .iter()
        .filter_map(|r| {
            Some(StrategyFill {
                order_id: text(r, "order_id")?.to_string(),
                ticker: text(r, "ticker").unwrap_or_default().to_string(),
                side: text(r, "side").unwrap_or_default().to_string(),
                size: dec(r, "size").unwrap_or_default(),
                price: dec(r, "price"),
                fee: dec(r, "fee").unwrap_or_default(),
                at_micros: r["at_micros"].as_i64().unwrap_or_default(),
            })
        })
        .collect()
}

/// One change of a label, as galata-markets keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelChange {
    /// The strategy after it; `None` for a clear.
    pub strategy: Option<String>,
    pub from: String,
    /// The client that made it.
    pub by: String,
    pub at_micros: i64,
}

/// What a move or a rename moved, and what it did not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Moved {
    pub moved: Vec<String>,
    /// Each with why.
    pub not_moved: Vec<(String, String)>,
}

/// One real account galata-markets serves the desk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealAccount {
    pub account: crate::store::GalataAccount,
    /// What the venue calls it, where it does.
    pub name: Option<String>,
}

impl RealAccount {
    /// Its name and `venue/alias`, or `venue/alias`.
    pub fn label(&self) -> String {
        match &self.name {
            Some(name) => format!("{name} ({})", self.account.label()),
            None => self.account.label(),
        }
    }
}

/// Text as one path segment or query value: every byte outside
/// `[A-Za-z0-9._-]` percent-encoded.
fn encoded(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// A path segment that is a token, as galata-markets requires of a
/// strategy's name: nothing to escape.
fn segment(name: &str) -> Result<&str, PaperError> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(name)
    } else {
        Err(PaperError::Refused(format!(
            "{name:?} is not a strategy's name"
        )))
    }
}

// ---- the client ------------------------------------------------------------

/// A client of galata-markets' paper routes and paper accounts.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    url: MarketsUrl,
    token: String,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client")
            .field("url", &self.url)
            .field("token", &"<hidden>")
            .finish()
    }
}

impl Client {
    pub fn new(url: MarketsUrl, token: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            // Placing an order on an instrument nobody watched waits up to
            // 15 s for its first quote.
            .timeout(Duration::from_secs(25))
            .redirect(redirect::Policy::none())
            .user_agent(concat!("galata-desk/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client builds with static settings");
        Self {
            http,
            url,
            token: token.into().trim().to_string(),
        }
    }

    /// A paper account's risk as galata-risk measured it, read from the same
    /// galata-markets with the same token (`add-strategy-risk`).
    pub async fn risk(&self, alias: &str) -> Result<crate::risk::BookRisk, crate::risk::RiskError> {
        crate::risk::Client::new(self.url.clone(), self.token.clone())
            .paper(alias)
            .await
    }

    async fn call(
        &self,
        method: reqwest::Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, PaperError> {
        let mut request = self
            .http
            .request(method, format!("{}{path}", self.url.as_str()))
            .header(AUTHORIZATION, format!("Bearer {}", self.token));
        if let Some(body) = body {
            request = request.json(&body);
        }
        // The library's error names the URL; it is dropped here.
        let response = request.send().await.map_err(|_| PaperError::Unreachable)?;
        let status = response.status();
        let answer: Value = response.json().await.unwrap_or(Value::Null);
        let said = || {
            answer["error"]
                .as_str()
                .or_else(|| answer.as_str())
                .unwrap_or("")
                .trim()
                .to_string()
        };
        match status {
            s if s.is_success() => Ok(answer),
            // A move or rename that moved some and not others answers which:
            // that is its result, read as one.
            StatusCode::CONFLICT if answer["not_moved"].is_array() => Ok(answer),
            StatusCode::UNAUTHORIZED => Err(PaperError::TokenRefused),
            StatusCode::FORBIDDEN => Err(PaperError::NotGranted),
            StatusCode::NOT_FOUND if said().starts_with("no account") => {
                Err(PaperError::NoAccount(path.to_string()))
            }
            StatusCode::SERVICE_UNAVAILABLE => Err(PaperError::NotPlaced(said())),
            StatusCode::UNPROCESSABLE_ENTITY
            | StatusCode::CONFLICT
            | StatusCode::NOT_FOUND
            | StatusCode::BAD_REQUEST => Err(PaperError::Refused(said())),
            s => Err(PaperError::Unexpected { status: s.as_u16() }),
        }
    }

    /// The paper accounts this desk may read.
    pub async fn accounts(&self) -> Result<Vec<PaperAccount>, PaperError> {
        let answer = self
            .call(reqwest::Method::GET, "/v1/accounts", None)
            .await?;
        Ok(answer["accounts"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter(|a| a["paper"] == true)
            .filter_map(|a| {
                Some(PaperAccount {
                    alias: a["alias"].as_str()?.to_string(),
                    epoch: a["epoch"].as_u64().unwrap_or(1) as u32,
                })
            })
            .collect())
    }

    /// The account's state now, raw.
    pub async fn now(&self, alias: &str) -> Result<Value, PaperError> {
        self.call(
            reqwest::Method::GET,
            &format!("/v1/accounts/{PAPER}/{alias}/now"),
            None,
        )
        .await
    }

    /// The account's fills over the last thirty days of its newest epoch, raw.
    pub async fn fills(&self, alias: &str) -> Result<Value, PaperError> {
        let now = now_ms();
        let (from, to) = (
            (now.saturating_sub(FILLS_WINDOW_MS)) * 1000,
            (now + 86_400_000) * 1000,
        );
        self.call(
            reqwest::Method::GET,
            &format!("/v1/accounts/{PAPER}/{alias}/fills?from={from}&to={to}"),
            None,
        )
        .await
    }

    /// The account's strategies, in its newest epoch.
    pub async fn strategies(&self, alias: &str) -> Result<Strategies, PaperError> {
        let answer = self
            .call(
                reqwest::Method::GET,
                &format!("/v1/strategies/{PAPER}/{alias}"),
                None,
            )
            .await?;
        Ok(strategies_of(&answer))
    }

    /// One strategy's instruments.
    pub async fn strategy(&self, alias: &str, strategy: &str) -> Result<Instruments, PaperError> {
        let answer = self
            .call(
                reqwest::Method::GET,
                &format!("/v1/strategies/{PAPER}/{alias}/{}", segment(strategy)?),
                None,
            )
            .await?;
        Ok(instruments_of(&answer))
    }

    /// One strategy's fills in one instrument, newest first.
    pub async fn strategy_fills(
        &self,
        alias: &str,
        strategy: &str,
        ticker: &str,
        ids: &PaperIds,
    ) -> Result<Fills, PaperError> {
        let ticker: String = ticker
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => {
                    (b as char).to_string()
                }
                _ => format!("%{b:02X}"),
            })
            .collect();
        let answer = self
            .call(
                reqwest::Method::GET,
                &format!(
                    "/v1/strategies/{PAPER}/{alias}/{}/fills?ticker={ticker}",
                    segment(strategy)?
                ),
                None,
            )
            .await?;
        Ok(fills_of(&answer, ids))
    }

    // ---- any account's strategies (`attribute-real-accounts`) ----------------

    /// The real accounts galata-markets serves this desk, for the link.
    pub async fn real_accounts(&self) -> Result<Vec<RealAccount>, PaperError> {
        let answer = self
            .call(reqwest::Method::GET, "/v1/accounts", None)
            .await?;
        Ok(answer["accounts"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter(|a| a["paper"] != true && a["venue"] != PAPER)
            .filter_map(|a| {
                Some(RealAccount {
                    account: crate::store::GalataAccount {
                        venue: a["venue"].as_str()?.to_string(),
                        alias: a["alias"].as_str()?.to_string(),
                    },
                    name: a["name"].as_str().map(str::to_string),
                })
            })
            .collect())
    }

    fn base(account: &crate::store::GalataAccount) -> Result<String, PaperError> {
        Ok(format!(
            "/v1/strategies/{}/{}",
            segment(&account.venue)?,
            segment(&account.alias)?
        ))
    }

    /// An account's strategies over a period.
    pub async fn strategies_in(
        &self,
        account: &crate::store::GalataAccount,
        period: StrategyPeriod,
    ) -> Result<Strategies, PaperError> {
        let path = format!("{}?period={}", Self::base(account)?, period.query());
        Ok(strategies_of(
            &self.call(reqwest::Method::GET, &path, None).await?,
        ))
    }

    /// One strategy's instruments over a period.
    pub async fn strategy_in(
        &self,
        account: &crate::store::GalataAccount,
        strategy: &str,
        period: StrategyPeriod,
    ) -> Result<Instruments, PaperError> {
        let path = format!(
            "{}/{}?period={}",
            Self::base(account)?,
            segment(strategy)?,
            period.query()
        );
        Ok(instruments_of(
            &self.call(reqwest::Method::GET, &path, None).await?,
        ))
    }

    /// One strategy's fills in one instrument, newest first, by their orders'
    /// own ids.
    pub async fn fills_in(
        &self,
        account: &crate::store::GalataAccount,
        strategy: &str,
        ticker: &str,
    ) -> Result<Vec<StrategyFill>, PaperError> {
        let path = format!(
            "{}/{}/fills?ticker={}",
            Self::base(account)?,
            segment(strategy)?,
            encoded(ticker)
        );
        Ok(strategy_fills_of(
            &self.call(reqwest::Method::GET, &path, None).await?,
        ))
    }

    /// Every fill of a strategy, in every instrument: what a rename of it
    /// would move.
    pub async fn all_fills_in(
        &self,
        account: &crate::store::GalataAccount,
        strategy: &str,
    ) -> Result<Vec<StrategyFill>, PaperError> {
        let path = format!("{}/{}/fills", Self::base(account)?, segment(strategy)?);
        Ok(strategy_fills_of(
            &self.call(reqwest::Method::GET, &path, None).await?,
        ))
    }

    fn moved(answer: &Value) -> Moved {
        Moved {
            moved: answer["moved"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .filter_map(|m| m.as_str().map(str::to_string))
                .collect(),
            not_moved: answer["not_moved"]
                .as_array()
                .map(Vec::as_slice)
                .unwrap_or(&[])
                .iter()
                .filter_map(|m| {
                    Some((
                        m["order_id"].as_str()?.to_string(),
                        m["why"].as_str().unwrap_or_default().to_string(),
                    ))
                })
                .collect(),
        }
    }

    /// Move orders, with all their fills, to a strategy: every order checked
    /// before any is moved.
    pub async fn move_orders(
        &self,
        account: &crate::store::GalataAccount,
        order_ids: &[String],
        strategy: &str,
    ) -> Result<Moved, PaperError> {
        let body = json!({"order_ids": order_ids, "strategy": segment(strategy)?});
        let path = format!("{}/move", Self::base(account)?);
        Ok(Self::moved(
            &self.call(reqwest::Method::POST, &path, Some(body)).await?,
        ))
    }

    /// Move an opening holding, whole, to a strategy.
    pub async fn move_opening(
        &self,
        account: &crate::store::GalataAccount,
        ticker: &str,
        strategy: &str,
    ) -> Result<(), PaperError> {
        let path = format!("{}/openings/{}", Self::base(account)?, encoded(ticker));
        let body = json!({"strategy": segment(strategy)?});
        self.call(reqwest::Method::PUT, &path, Some(body)).await?;
        Ok(())
    }

    /// Return an opening holding to `opening`.
    pub async fn clear_opening(
        &self,
        account: &crate::store::GalataAccount,
        ticker: &str,
    ) -> Result<(), PaperError> {
        let path = format!("{}/openings/{}", Self::base(account)?, encoded(ticker));
        self.call(reqwest::Method::DELETE, &path, None).await?;
        Ok(())
    }

    /// Rename a strategy: everything under `from` moves to `to`.
    pub async fn rename(
        &self,
        account: &crate::store::GalataAccount,
        from: &str,
        to: &str,
    ) -> Result<Moved, PaperError> {
        let body = json!({"from": segment(from)?, "to": segment(to)?});
        let path = format!("{}/rename", Self::base(account)?);
        Ok(Self::moved(
            &self.call(reqwest::Method::POST, &path, Some(body)).await?,
        ))
    }

    /// Store an order's strategy by the client id it is about to be sent
    /// with.
    pub async fn set_client_id(
        &self,
        account: &crate::store::GalataAccount,
        client_id: &str,
        strategy: &str,
    ) -> Result<(), PaperError> {
        let path = format!("{}/client-ids/{}", Self::base(account)?, encoded(client_id));
        let body = json!({"strategy": segment(strategy)?});
        self.call(reqwest::Method::PUT, &path, Some(body)).await?;
        Ok(())
    }

    /// An order's strategy history, oldest first; an opening holding's for
    /// `opening:<ticker>`.
    pub async fn label_history(
        &self,
        account: &crate::store::GalataAccount,
        order_id: &str,
    ) -> Result<Vec<LabelChange>, PaperError> {
        let path = match order_id.strip_prefix("opening:") {
            Some(ticker) => format!(
                "{}/openings/{}/history",
                Self::base(account)?,
                encoded(ticker)
            ),
            None => format!(
                "{}/orders/{}/history",
                Self::base(account)?,
                segment(order_id)?
            ),
        };
        let answer = self.call(reqwest::Method::GET, &path, None).await?;
        Ok(answer["changes"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter_map(|c| {
                Some(LabelChange {
                    strategy: c["strategy"].as_str().map(str::to_string),
                    from: c["from"].as_str()?.to_string(),
                    by: c["by"].as_str().unwrap_or_default().to_string(),
                    at_micros: c["at"].as_i64().unwrap_or_default(),
                })
            })
            .collect())
    }

    /// Place an order.
    pub async fn place(&self, alias: &str, order: &PaperOrder) -> Result<Placed, PaperError> {
        let answer = self
            .call(
                reqwest::Method::POST,
                &format!("/v1/paper/accounts/{alias}/orders"),
                Some(order.body()),
            )
            .await?;
        Ok(Placed {
            order_id: answer["order_id"].as_str().unwrap_or_default().to_string(),
            strategy: answer["strategy"].as_str().unwrap_or_default().to_string(),
            duplicate: answer["duplicate"] == true,
        })
    }

    /// An order's state.
    pub async fn order(&self, alias: &str, order_id: &str) -> Result<PaperOrderState, PaperError> {
        let a = self
            .call(
                reqwest::Method::GET,
                &format!("/v1/paper/accounts/{alias}/orders/{order_id}"),
                None,
            )
            .await?;
        Ok(PaperOrderState {
            status: a["status"].as_str().unwrap_or_default().to_string(),
            reason: a["reason"].as_str().map(str::to_string),
            filled: dec(&a, "filled").unwrap_or_default(),
            average_price: dec(&a, "average_price"),
            remaining: dec(&a, "remaining"),
            strategy: a["strategy"].as_str().map(str::to_string),
        })
    }

    /// Cancel one order.
    pub async fn cancel(&self, alias: &str, order_id: &str) -> Result<(), PaperError> {
        self.call(
            reqwest::Method::DELETE,
            &format!("/v1/paper/accounts/{alias}/orders/{order_id}"),
            None,
        )
        .await
        .map(|_| ())
    }

    /// Cancel every open order of the account.
    pub async fn cancel_all(&self, alias: &str) -> Result<(), PaperError> {
        self.call(
            reqwest::Method::DELETE,
            &format!("/v1/paper/accounts/{alias}/orders"),
            None,
        )
        .await
        .map(|_| ())
    }

    /// Change a resting limit's price, size, or both.
    pub async fn amend(
        &self,
        alias: &str,
        order_id: &str,
        price: Option<Decimal>,
        size: Option<Decimal>,
    ) -> Result<(), PaperError> {
        let mut body = json!({});
        if let Some(p) = price {
            body["price"] = json!(p.normalize().to_string());
        }
        if let Some(s) = size {
            body["size"] = json!(s.normalize().to_string());
        }
        self.call(
            reqwest::Method::PATCH,
            &format!("/v1/paper/accounts/{alias}/orders/{order_id}"),
            Some(body),
        )
        .await
        .map(|_| ())
    }
}

// ---- the trader --------------------------------------------------------------

/// How long a placed order's outcome is waited for before the ticket is told
/// it is not known yet.
pub const OUTCOME_WAIT: Duration = Duration::from_secs(5);

/// **The order ticket's other path** (`paper-desk`): an order from the
/// ticket, placed on a paper account through galata-markets, and answered in
/// the gate's own terms so the ticket shows it as it shows a real one. It
/// reads no key and signs nothing.
pub struct PaperTrader {
    client: Client,
    alias: String,
    ids: PaperIds,
    /// The venue the ticket's markets are on.
    venue: String,
    /// Each asset number the ticket was given, and the market it names.
    markets: Mutex<BTreeMap<u32, (String, String)>>,
    /// The strategy the ticket's next order carries; `None` is the venue's.
    strategy: Mutex<Option<String>>,
}

impl PaperTrader {
    pub fn new(client: Client, alias: String, ids: PaperIds) -> Self {
        Self {
            client,
            alias,
            ids,
            venue: "hyperliquid".into(),
            markets: Mutex::new(BTreeMap::new()),
            strategy: Mutex::new(None),
        }
    }

    /// The account, as the screen names it.
    pub fn label(&self) -> String {
        format!("{PAPER}/{}", self.alias)
    }

    /// Remember which market an asset number stands for: the ticket looked it
    /// up, and its order names it by number.
    pub fn remember(&self, asset: crate::trade::assets::Asset, dex: &str, coin: &str) {
        if let Ok(mut m) = self.markets.lock() {
            m.insert(asset.number, (dex.to_string(), coin.to_string()));
        }
    }

    /// Set the strategy the next order carries; empty is the venue's.
    pub fn set_strategy(&self, strategy: Option<String>) {
        if let Ok(mut s) = self.strategy.lock() {
            *s = strategy
                .filter(|s| !s.trim().is_empty())
                .map(|s| s.trim().to_string());
        }
    }

    /// The strategy the next order carries, as the ticket shows it.
    pub fn strategy_shown(&self) -> String {
        self.strategy
            .lock()
            .ok()
            .and_then(|s| s.clone())
            .unwrap_or_else(|| self.venue.clone())
    }

    /// The paper order a ticket order is.
    pub fn order_of(&self, order: &crate::trade::NewOrder) -> Result<PaperOrder, String> {
        if order.take_profit.is_some() || order.stop_loss.is_some() {
            return Err("a paper order takes no take-profit or stop-loss".into());
        }
        let (dex, coin) = self
            .markets
            .lock()
            .ok()
            .and_then(|m| m.get(&order.asset.number).cloned())
            .ok_or("the market is not known; open the ticket on it again")?;
        let ticker = coin
            .split_once(':')
            .map_or(coin.as_str(), |(_, name)| name)
            .to_string();
        Ok(PaperOrder {
            client_order_id: next_order_id(),
            venue: self.venue.clone(),
            ticker,
            dex: (!dex.is_empty()).then_some(dex),
            side: if order.buy { Side::Buy } else { Side::Sell },
            size: order.size,
            limit_price: match order.pricing {
                crate::trade::Pricing::Market { .. } => None,
                crate::trade::Pricing::Limit { price } => Some(price),
            },
            reduce_only: order.reduce_only,
            strategy: self.strategy.lock().ok().and_then(|s| s.clone()),
        })
    }

    /// Place a ticket order and say what became of it.
    pub async fn place(&self, order: &crate::trade::NewOrder) -> crate::trade::Answer {
        use crate::trade::Answer;
        let paper = match self.order_of(order) {
            Ok(paper) => paper,
            Err(why) => return Answer::Refused(why),
        };
        match self.client.place(&self.alias, &paper).await {
            Ok(placed) => self.outcome(&placed.order_id, OUTCOME_WAIT).await,
            Err(PaperError::Unreachable) => Answer::Unknown(
                "galata-markets did not answer; the order may have been placed".into(),
            ),
            Err(e) => Answer::Refused(e.to_string()),
        }
    }

    /// What became of an order, waited for up to `wait`.
    pub async fn outcome(&self, order_id: &str, wait: Duration) -> crate::trade::Answer {
        use crate::trade::{Answer, Outcome, Traded};
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            if let Ok(state) = self.client.order(&self.alias, order_id).await {
                let traded = (state.filled > Decimal::ZERO).then_some(Traded {
                    size: Some(state.filled),
                    avg_price: state.average_price,
                });
                let why = || state.reason.clone().unwrap_or_else(|| state.status.clone());
                match state.status.as_str() {
                    "filled" => {
                        return Answer::Each(vec![Outcome::Done {
                            filled: traded,
                            resting: false,
                        }]);
                    }
                    "open" => {
                        return Answer::Each(vec![Outcome::Done {
                            filled: traded,
                            resting: true,
                        }]);
                    }
                    "cancelled" | "expired" if traded.is_some() => {
                        return Answer::Each(vec![Outcome::Done {
                            filled: traded,
                            resting: false,
                        }]);
                    }
                    "cancelled" | "expired" | "rejected" => {
                        return Answer::Each(vec![Outcome::Refused(why())]);
                    }
                    _ => {}
                }
            }
            if tokio::time::Instant::now() >= deadline {
                return Answer::Unknown(
                    "placed on the paper account; its outcome is not known yet".into(),
                );
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// Cancel orders by their rows' numbers.
    pub async fn cancel(&self, oids: &[u64]) -> crate::trade::Answer {
        use crate::trade::{Answer, Outcome};
        let mut each = Vec::with_capacity(oids.len());
        for oid in oids {
            each.push(
                match self.client.cancel(&self.alias, &self.ids.id(*oid)).await {
                    Ok(()) => Outcome::DONE,
                    Err(PaperError::Unreachable) => {
                        return Answer::Unknown("galata-markets did not answer".into());
                    }
                    Err(e) => Outcome::Refused(e.to_string()),
                },
            );
        }
        Answer::Each(each)
    }

    /// Change a resting order's price and size.
    pub async fn amend(&self, oid: u64, price: Decimal, size: Decimal) -> crate::trade::Answer {
        use crate::trade::{Answer, Outcome};
        match self
            .client
            .amend(&self.alias, &self.ids.id(oid), Some(price), Some(size))
            .await
        {
            Ok(()) => Answer::Each(vec![Outcome::Done {
                filled: None,
                resting: true,
            }]),
            Err(PaperError::Unreachable) => Answer::Unknown("galata-markets did not answer".into()),
            Err(e) => Answer::Each(vec![Outcome::Refused(e.to_string())]),
        }
    }

    /// What the account can trade in a market: its equity at the mark, one
    /// times over, on either side. **A floor, not the engine's margin**: the
    /// engine judges an order against its simulated margin, and refuses one
    /// past it with the reason.
    pub fn can_trade(equity: Decimal, mark: Decimal) -> crate::venue::ActiveAsset {
        let size = if mark > Decimal::ZERO {
            (equity / mark).max(Decimal::ZERO)
        } else {
            Decimal::ZERO
        };
        crate::venue::ActiveAsset {
            leverage: crate::venue::Leverage {
                mode: MarginMode::Cross,
                value: 1,
            },
            max_trade_szs: [size, size],
            available_to_trade: [equity.max(Decimal::ZERO), equity.max(Decimal::ZERO)],
            mark_px: mark,
        }
    }
}

// ---- the feed ----------------------------------------------------------------

/// A running reader of one paper account, in the connected account's
/// [`Snapshot`] shape. Dropping it stops the reading.
pub struct PaperFeed {
    snapshots: watch::Receiver<Snapshot>,
    ids: PaperIds,
    refresh: Arc<tokio::sync::Notify>,
    task: JoinHandle<()>,
}

impl PaperFeed {
    /// Read the account every [`EVERY`], its fills every [`FILLS_EVERY`], the
    /// first time at once.
    pub fn start(client: Client, alias: String) -> Self {
        Self::start_every(client, alias, EVERY, FILLS_EVERY)
    }

    /// The same, at other intervals (for tests).
    pub fn start_every(
        client: Client,
        alias: String,
        every: Duration,
        fills_every: Duration,
    ) -> Self {
        let (tx, snapshots) = watch::channel(Snapshot::default());
        let ids = PaperIds::default();
        let refresh = Arc::new(tokio::sync::Notify::new());
        let (task_ids, task_refresh) = (ids.clone(), refresh.clone());
        let task = tokio::spawn(async move {
            let mut last_fills: Option<tokio::time::Instant> = None;
            loop {
                let mut next = tx.borrow().clone();
                match client.now(&alias).await {
                    Ok(now) => {
                        let (holdings, orders) = holdings_of(&now, &task_ids);
                        let at = Some(SystemTime::now());
                        next.holdings = Section {
                            data: Some(holdings),
                            fetched_at: at,
                            error: None,
                        };
                        next.orders = Section {
                            data: Some(orders),
                            fetched_at: at,
                            error: None,
                        };
                    }
                    Err(e) => {
                        let e = venue_error(&e);
                        next.holdings.error = Some(e.clone());
                        next.orders.error = Some(e);
                    }
                }
                // Its strategies, read as often as the account
                // (`strategy-desk-view`): galata-markets folds them once per
                // change, and answers from its cache otherwise.
                match client.strategies(&alias).await {
                    Ok(strategies) => {
                        next.strategies = Section {
                            data: Some(strategies),
                            fetched_at: Some(SystemTime::now()),
                            error: None,
                        };
                    }
                    Err(e) => next.strategies.error = Some(venue_error(&e)),
                }
                if last_fills.is_none_or(|t| t.elapsed() >= fills_every) {
                    last_fills = Some(tokio::time::Instant::now());
                    match client.fills(&alias).await {
                        Ok(history) => {
                            next.fills = Section {
                                data: Some(fills_of(&history, &task_ids)),
                                fetched_at: Some(SystemTime::now()),
                                error: None,
                            };
                        }
                        Err(e) => next.fills.error = Some(venue_error(&e)),
                    }
                }
                if tx.send(next).is_err() {
                    break;
                }
                tokio::select! {
                    () = tokio::time::sleep(every) => {}
                    () = task_refresh.notified() => last_fills = None,
                }
            }
        });
        Self {
            snapshots,
            ids,
            refresh,
            task,
        }
    }

    /// A receiver that always holds the latest snapshot.
    pub fn snapshots(&self) -> watch::Receiver<Snapshot> {
        self.snapshots.clone()
    }

    /// The order ids behind the rows' numbers.
    pub fn ids(&self) -> PaperIds {
        self.ids.clone()
    }

    /// Read the account again now: after an order action, rather than at the
    /// next interval.
    pub fn refresh(&self) {
        self.refresh.notify_one();
    }
}

impl Drop for PaperFeed {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A paper failure in the section's own error type, as the panels show one.
fn venue_error(e: &PaperError) -> VenueError {
    match e {
        PaperError::Unreachable => VenueError::Unreachable("galata-markets did not answer".into()),
        other => VenueError::Unreachable(other.to_string()),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        Decimal::from_str(s).unwrap()
    }

    /// A `/now` answer as galata-markets gives one, with synthetic figures.
    fn now() -> Value {
        json!({
            "venue": "paper", "alias": "alpha",
            "kinds": {
                "positions": {"rows": [{
                    "dex": null, "ticker": "BTC", "size": "0.5", "entry_price": "1000",
                    "mark": "1010", "position_value": "505", "unrealised_pnl": "5",
                    "margin_used": "12.625", "funding_since_open": "-0.2", "max_leverage": 40
                }]},
                "balances": {"rows": [
                    {"asset": "USDC", "total": "9000", "hold": "100"},
                    {"asset": "ETH", "total": "2", "hold": "0", "entry_notional": "6000"}
                ]},
                "margin": {"rows": [{"account_value": "9505", "margin_used": "12.625",
                    "below_maintenance": false, "margin_model": "paper-simple-v1"}]},
                "orders": {"rows": [
                    {"ticker": "BTC", "side": "bid", "order_id": "1764400000000000001",
                     "order_type": "limit", "size": "1", "remaining": "0.4",
                     "limit_price": "990", "reduce_only": false, "time_in_force": "gtc",
                     "placed_micros": 1764400000000000i64, "strategy": "hyperliquid"},
                    {"ticker": "BTC", "side": "ask", "order_id": "api-order-7",
                     "order_type": "limit", "size": "0.1", "remaining": "0.1",
                     "limit_price": "1100", "time_in_force": "gtc"}
                ]}
            },
            "absent": []
        })
    }

    #[test]
    fn a_paper_account_reads_as_the_panels_rows() {
        let ids = PaperIds::default();
        let (holdings, orders) = holdings_of(&now(), &ids);
        let p = &holdings.positions[0];
        assert_eq!(
            (p.market.as_str(), p.size, p.entry),
            ("BTC", d("0.5"), d("1000"))
        );
        assert_eq!(p.mark, Some(d("1010")));
        assert_eq!(p.pnl, d("5"));
        assert_eq!(p.leverage, 40);
        assert_eq!(
            p.funding,
            d("0.2"),
            "received is positive in the desk's rows"
        );
        assert!(
            p.asset.is_none(),
            "no venue action can reach a paper position"
        );
        assert_eq!(holdings.perps_equity, d("9505"));
        assert_eq!(holdings.balances[0].available, d("8900"));
        assert_eq!(holdings.balances[1].wallet, Wallet::Spot);
        assert_eq!(
            orders[0].oid, 1_764_400_000_000_000_001,
            "the desk's own id reads back"
        );
        assert_eq!(orders[0].side, Side::Buy);
        assert!(orders[0].amendable);
        assert_eq!(
            ids.id(orders[1].oid),
            "api-order-7",
            "another id is named again"
        );
    }

    #[test]
    fn a_stale_mark_reads_as_none() {
        let mut answer = now();
        answer["kinds"]["positions"]["rows"][0]["mark"] = Value::Null;
        answer["kinds"]["positions"]["rows"][0]["unrealised_pnl"] = Value::Null;
        let (holdings, _) = holdings_of(&answer, &PaperIds::default());
        assert_eq!(holdings.positions[0].mark, None);
    }

    #[test]
    fn fills_read_with_their_order() {
        let ids = PaperIds::default();
        let history = json!({"rows": [{
            "ticker": "BTC", "side": "bid", "price": "1001", "size": "0.05",
            "at_micros": 1764400000000000i64, "closed_pnl": "0", "fee": "0.02",
            "trade_id": "o-1-1", "order_id": "o-1", "direction": "Open Long",
            "crossed": true, "fill_model": "touch"
        }]});
        let fills = fills_of(&history, &ids);
        let f = &fills.rows[0];
        assert_eq!(
            (f.price, f.size, f.side),
            (d("1001"), d("0.05"), FillSide::Bought)
        );
        assert_eq!(f.time_ms, 1_764_400_000_000);
        assert!(f.taker);
        assert_eq!(ids.id(f.oid), "o-1");
    }

    #[test]
    fn an_order_is_sent_with_text_amounts_and_its_strategy() {
        let order = PaperOrder {
            client_order_id: "1".into(),
            venue: "hyperliquid".into(),
            ticker: "BTC".into(),
            dex: None,
            side: Side::Sell,
            size: d("0.50"),
            limit_price: Some(d("1000.0")),
            reduce_only: true,
            strategy: None,
        };
        let body = order.body();
        assert_eq!(body["size"], "0.5");
        assert_eq!(body["limit_price"], "1000");
        assert_eq!(body["side"], "sell");
        assert_eq!(body["type"], "limit");
        assert!(body.get("strategy").is_none());
        assert_eq!(
            order.strategy_shown(),
            "hyperliquid",
            "empty is the venue's name"
        );
    }

    #[test]
    fn order_ids_are_numbers_and_unique() {
        let (a, b) = (next_order_id(), next_order_id());
        assert_ne!(a, b);
        assert!(a.parse::<u64>().is_ok());
    }

    fn trader() -> PaperTrader {
        PaperTrader::new(
            Client::new(MarketsUrl::parse("http://127.0.0.1:9").unwrap(), "t"),
            "alpha".into(),
            PaperIds::default(),
        )
    }

    fn ticket(pricing: crate::trade::Pricing) -> crate::trade::NewOrder {
        crate::trade::NewOrder {
            asset: crate::trade::assets::Asset {
                number: 110_003,
                sz_decimals: 2,
                spot: false,
            },
            buy: true,
            size: d("1.5"),
            pricing,
            reduce_only: false,
            take_profit: None,
            stop_loss: None,
            client_id: crate::trade::ClientId::fresh(),
        }
    }

    #[test]
    fn a_ticket_order_becomes_a_paper_order_on_its_market() {
        let t = trader();
        let market = ticket(crate::trade::Pricing::Market { worst: d("105") });
        assert!(
            t.order_of(&market).is_err(),
            "a market the ticket never named is refused"
        );
        t.remember(market.asset, "xyz", "xyz:NVDA");
        let paper = t.order_of(&market).unwrap();
        assert_eq!(
            (paper.ticker.as_str(), paper.dex.as_deref()),
            ("NVDA", Some("xyz"))
        );
        assert_eq!(
            paper.limit_price, None,
            "a market order is the engine's to price"
        );
        assert!(paper.client_order_id.parse::<u64>().is_ok());
        let limit = t
            .order_of(&ticket(crate::trade::Pricing::Limit { price: d("100") }))
            .unwrap();
        assert_eq!(limit.limit_price, Some(d("100")));
        assert_eq!(t.strategy_shown(), "hyperliquid");
        t.set_strategy(Some("basis-carry".into()));
        assert_eq!(
            t.order_of(&market).unwrap().strategy.as_deref(),
            Some("basis-carry")
        );
        t.set_strategy(Some("  ".into()));
        assert_eq!(t.strategy_shown(), "hyperliquid", "empty is the venue's");
        let mut tpsl = market;
        tpsl.take_profit = Some(d("200"));
        assert!(t.order_of(&tpsl).unwrap_err().contains("take-profit"));
    }

    #[test]
    fn what_can_be_traded_is_the_equity_once_over() {
        let a = PaperTrader::can_trade(d("1000"), d("50"));
        assert_eq!(a.max_size(true), d("20"));
        assert_eq!(a.available(false), d("1000"));
    }
}
