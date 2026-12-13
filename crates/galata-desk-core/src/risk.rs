//! **The book's risk, as galata-markets serves it** (`add-risk-controls`).
//!
//! galata-risk measures the whole book across every venue and galata-markets
//! serves its newest measurement at `/v1/risk`. The desk computes no risk
//! figure and reads no venue for one: it reads that answer every
//! [`EVERY`] and shows it.
//!
//! **The token goes only in the `Authorization` header, only to the saved
//! address.** No error carries the token or a URL.

use std::collections::BTreeMap;
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use reqwest::header::AUTHORIZATION;
use reqwest::{StatusCode, redirect};
use serde::Deserialize;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use crate::watcher::WatcherUrl;

/// How often galata-markets is asked. galata-risk measures when a position
/// changes or every five minutes, and reads positions every 30 seconds.
pub const EVERY: Duration = Duration::from_secs(30);

/// The Keychain name galata-markets' token for the desk is kept under.
pub const MARKETS_TOKEN_NAME: &str = "markets-controlboard-token";

/// Where galata-markets answers. The same rule as the watcher's address: the
/// token crosses plain HTTP only on this Mac, a private network or Tailscale.
pub type MarketsUrl = WatcherUrl;

/// Why the book's risk could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RiskError {
    #[error("galata-markets did not answer.")]
    Unreachable,
    #[error("galata-markets refused the token.")]
    TokenRefused,
    /// The open environment did not take this Mac's Tailscale login.
    #[error("galata-markets did not admit this Mac's Tailscale login.")]
    NotAdmitted,
    #[error("galata-markets does not grant this token risk data.")]
    NotGranted,
    #[error("The book has not been measured yet.")]
    NotMeasured,
    #[error("galata-markets cannot read the risk stream now.")]
    Unavailable,
    #[error("galata-markets answered unexpectedly ({status}).")]
    Unexpected { status: u16 },
}

/// One risk factor of the book: every position on one underlying, netted
/// across venues.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Factor {
    pub factor: String,
    /// Net exposure in US dollars: positive long, negative short.
    pub exposure_usd: f64,
    /// Its component of the VaR, when the book was measured.
    #[serde(default, rename = "component_var_usd")]
    pub component_usd: Option<f64>,
    /// Its share of the VaR, percent.
    #[serde(default)]
    pub share_pct: Option<f64>,
}

/// A position or factor the book could not be measured without.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Unmeasured {
    pub what: String,
    pub why: String,
}

/// One limit's state.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LimitState {
    /// `not_set`, `within`, `breached` or `unmeasured`.
    pub state: String,
    #[serde(default)]
    pub figure: Option<f64>,
    #[serde(default)]
    pub limit: Option<f64>,
}

/// One factor's exposure by leg (schema 2): spot balances and collateral,
/// perpetuals, and options' delta, in USD.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Basis {
    pub factor: String,
    pub spot_usd: f64,
    pub perp_usd: f64,
    pub options_usd: f64,
    pub net_usd: f64,
    #[serde(default)]
    pub legs: Vec<BasisLeg>,
}

/// One holding beneath a factor's breakdown.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BasisLeg {
    pub venue: String,
    pub account: String,
    pub instrument: String,
    /// `spot`, `perp` or `option`.
    pub leg: String,
    /// Signed units of the factor.
    pub units: f64,
    pub usd: f64,
}

/// One underlying's options (schema 2).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UnderlyingOptions {
    pub factor: String,
    #[serde(default)]
    pub gamma_loss_99_usd: Option<f64>,
    #[serde(default)]
    pub vega_loss_usd: Option<f64>,
}

/// The options' figures beside the VaR (schema 2).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OptionFigures {
    #[serde(default)]
    pub gamma_loss_99_usd: Option<f64>,
    #[serde(default)]
    pub vega_loss_usd: Option<f64>,
    pub vega_shock_points: f64,
    #[serde(default)]
    pub underlyings: Vec<UnderlyingOptions>,
    #[serde(default)]
    pub unmeasured: Vec<Unmeasured>,
}

/// A stablecoin held (schema 2).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Stablecoin {
    pub venue: String,
    pub account: String,
    pub asset: String,
    pub amount: f64,
}

/// Delta, gamma per 1% move, vega per volatility point and theta per day, in
/// USD (schema 3); each absent where an option states no such greek.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
pub struct UsdGreeks {
    #[serde(default)]
    pub delta: Option<f64>,
    #[serde(default)]
    pub gamma_1pct: Option<f64>,
    #[serde(default)]
    pub vega_point: Option<f64>,
    #[serde(default)]
    pub theta_day: Option<f64>,
}

/// One underlying's spot and gamma ladders (schema 3): each array aligned to
/// [`OptionRisk::shocks`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Ladder {
    pub spot: Vec<f64>,
    pub options_delta_usd: Vec<f64>,
    pub net_delta_usd: Vec<f64>,
    pub pnl_usd: Vec<f64>,
    pub gamma_1pct_usd: Vec<f64>,
    /// The venue's delta $ of the options revalued, beside the revalued one at 0.
    #[serde(default)]
    pub options_delta_usd_at_zero_venue: Option<f64>,
}

/// One of an underlying's nearest expiries (schema 3).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Expiry {
    pub expiry_micros: i64,
    pub left_seconds: i64,
    pub contracts: f64,
    #[serde(default)]
    pub delta_usd: Option<f64>,
    #[serde(default)]
    pub gamma_1pct_usd: Option<f64>,
    #[serde(default)]
    pub vega_point_usd: Option<f64>,
    #[serde(default)]
    pub theta_day_usd: Option<f64>,
}

/// One underlying's options, measured non-linearly (schema 3).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UnderlyingRisk {
    pub factor: String,
    #[serde(default)]
    pub mark: Option<f64>,
    #[serde(default)]
    pub greeks_usd: UsdGreeks,
    /// `None` when [`UnderlyingRisk::unmeasured`] says why.
    #[serde(default)]
    pub ladder: Option<Ladder>,
    #[serde(default)]
    pub expiries: Option<Vec<Expiry>>,
    #[serde(default)]
    pub unmeasured: Vec<Unmeasured>,
}

/// An option held past its expiry, awaiting settlement (schema 3).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Settling {
    pub name: String,
    pub amount: f64,
}

/// The options' non-linear figures (schema 3, `option-risk`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct OptionRisk {
    /// The ladders' relative spot shocks: −0.1 is down 10%.
    pub shocks: Vec<f64>,
    #[serde(default)]
    pub underlyings: Vec<UnderlyingRisk>,
    #[serde(default)]
    pub totals_usd: UsdGreeks,
    #[serde(default)]
    pub awaiting_settlement: Vec<Settling>,
}

/// One strategy's risk in a measurement (`add-strategy-risk`): its exposure
/// by factor, its VaR as if it were the whole book, and its share of the
/// book's, negative for a hedge. The shares sum to the book's VaR.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct StrategyRisk {
    pub strategy: String,
    #[serde(default)]
    pub exposure_usd: BTreeMap<String, f64>,
    pub var_alone_usd: f64,
    pub var_share_usd: f64,
    pub share_pct: f64,
}

/// One measurement of the book, as galata-risk published it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Measurement {
    /// 1, 2 or 3; 2 carries the breakdown, the options and the stablecoins,
    /// 3 the options' non-linear figures.
    #[serde(default = "schema_1")]
    pub schema: u32,
    /// When it was measured, microseconds since the epoch.
    pub measured_at: i64,
    /// The 1-day VaR at 99%, absent for an unmeasured book.
    #[serde(default)]
    pub var_99_usd: Option<f64>,
    #[serde(default)]
    pub gross_usd: Option<f64>,
    #[serde(default)]
    pub factors: Vec<Factor>,
    #[serde(default)]
    pub unmeasured: Vec<Unmeasured>,
    #[serde(default)]
    pub limits: BTreeMap<String, LimitState>,
    /// How a proxy was used, as the measurement states it.
    #[serde(default)]
    pub proxy: Option<String>,
    /// Each factor's exposure by leg; empty under schema 1.
    #[serde(default)]
    pub breakdown: Vec<Basis>,
    /// The options' figures; `None` under schema 1.
    #[serde(default)]
    pub options: Option<OptionFigures>,
    #[serde(default)]
    pub stablecoins: Vec<Stablecoin>,
    /// The options' non-linear figures; `None` under schemas 1 and 2.
    #[serde(default)]
    pub option_risk: Option<OptionRisk>,
    /// Each strategy's risk (`add-strategy-risk`); empty when absent, or
    /// while a strategy cannot be measured.
    #[serde(default)]
    pub strategies: Vec<StrategyRisk>,
    /// What no strategy accounts for, where anything is.
    #[serde(default)]
    pub unattributed: Option<StrategyRisk>,
    /// Σ VaR alone less the book's VaR.
    #[serde(default)]
    pub diversification_usd: Option<f64>,
    /// Why no strategy's figures are stated.
    #[serde(default)]
    pub strategies_unmeasured: Vec<Unmeasured>,
    /// `paper/<alias>` for a paper account's measurement; `None` for the book.
    #[serde(default)]
    pub account: Option<String>,
}

fn schema_1() -> u32 {
    1
}

impl Measurement {
    /// The book was measured: a VaR and nothing left out.
    pub fn measured(&self) -> bool {
        self.var_99_usd.is_some() && self.unmeasured.is_empty()
    }
}

/// `/v1/risk`'s answer.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BookRisk {
    /// Its position on the risk stream.
    pub position: u64,
    pub measurement: Measurement,
}

/// A client of galata-markets' risk routes.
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
            .timeout(Duration::from_secs(10))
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

    /// `GET /v1/risk`: the newest measurement.
    pub async fn book(&self) -> Result<BookRisk, RiskError> {
        self.read("/v1/risk").await
    }

    /// `GET /v1/risk/paper/{alias}`: a paper account's newest measurement
    /// (`add-strategy-risk`). An account not measured, or not held, is
    /// [`RiskError::NotMeasured`].
    pub async fn paper(&self, alias: &str) -> Result<BookRisk, RiskError> {
        self.read(&format!("/v1/risk/paper/{alias}")).await
    }

    async fn read(&self, path: &str) -> Result<BookRisk, RiskError> {
        let r = self
            .http
            .get(format!("{}{path}", self.url.as_str()))
            .header(AUTHORIZATION, format!("Bearer {}", self.token))
            .send()
            .await
            // The library's error names the URL; it is dropped here.
            .map_err(|_| RiskError::Unreachable)?;
        let status = r.status();
        match status {
            StatusCode::OK => r.json().await.map_err(|_| RiskError::Unexpected {
                status: status.as_u16(),
            }),
            StatusCode::UNAUTHORIZED => Err(RiskError::TokenRefused),
            StatusCode::FORBIDDEN => Err(RiskError::NotGranted),
            StatusCode::NOT_FOUND => Err(RiskError::NotMeasured),
            StatusCode::SERVICE_UNAVAILABLE => Err(RiskError::Unavailable),
            s => Err(RiskError::Unexpected { status: s.as_u16() }),
        }
    }
}

/// Where the book's risk is read from: galata-markets with a token, or the
/// open environment's galata-markets, which admits this Mac by its
/// Tailscale login and holds no token.
#[derive(Clone)]
pub enum Source {
    Token(Client),
    Environment(crate::markets::Client),
}

impl From<Client> for Source {
    fn from(client: Client) -> Self {
        Source::Token(client)
    }
}

impl From<crate::markets::Client> for Source {
    fn from(client: crate::markets::Client) -> Self {
        Source::Environment(client)
    }
}

impl Source {
    /// The newest measurement of the book.
    pub async fn book(&self) -> Result<BookRisk, RiskError> {
        use crate::markets::MarketsError as E;
        match self {
            Source::Token(client) => client.book().await,
            Source::Environment(client) => client.risk().await.map_err(|e| match e {
                E::Unreachable | E::Unanswered => RiskError::Unreachable,
                E::NotAdmitted => RiskError::NotAdmitted,
                E::NotGranted => RiskError::NotGranted,
                E::NotFound => RiskError::NotMeasured,
                E::Unexpected { status } => RiskError::Unexpected { status },
                _ => RiskError::Unavailable,
            }),
        }
    }
}

/// The book's risk as last read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RiskSnapshot {
    /// The newest answer read, kept when a later read fails.
    pub book: Option<BookRisk>,
    /// Why the latest read failed. `None` when it succeeded, and before the
    /// first read.
    pub problem: Option<RiskError>,
    /// When galata-markets last answered, milliseconds since the epoch.
    pub reached_ms: Option<u64>,
    /// A read has finished, well or not.
    pub asked: bool,
}

/// A running reader of the book's risk. Dropping it stops the reading.
pub struct RiskFeed {
    snapshots: watch::Receiver<RiskSnapshot>,
    task: JoinHandle<()>,
}

impl RiskFeed {
    /// Read `/v1/risk` every [`EVERY`] on the current Tokio runtime, the
    /// first time at once.
    pub fn start(source: impl Into<Source>) -> Self {
        Self::start_every(source, EVERY)
    }

    /// The same, at another interval (for tests).
    pub fn start_every(source: impl Into<Source>, every: Duration) -> Self {
        let client = source.into();
        let (tx, snapshots) = watch::channel(RiskSnapshot::default());
        let task = tokio::spawn(async move {
            let mut ticks = tokio::time::interval(every);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let answer = client.book().await;
                let mut next = tx.borrow().clone();
                next.asked = true;
                match answer {
                    Ok(book) => {
                        next.book = Some(book);
                        next.problem = None;
                        next.reached_ms = Some(now_ms());
                    }
                    // A book never measured is an answer too.
                    Err(RiskError::NotMeasured) => {
                        next.book = None;
                        next.problem = Some(RiskError::NotMeasured);
                        next.reached_ms = Some(now_ms());
                    }
                    Err(e) => next.problem = Some(e),
                }
                if tx.send(next).is_err() {
                    break;
                }
            }
        });
        Self { snapshots, task }
    }

    /// A receiver that always holds the latest snapshot.
    pub fn snapshots(&self) -> watch::Receiver<RiskSnapshot> {
        self.snapshots.clone()
    }
}

impl Drop for RiskFeed {
    fn drop(&mut self) {
        self.task.abort();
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

    #[test]
    fn a_measured_book_reads_as_galata_risk_publishes_it() {
        let text = r#"{"position": 42, "measurement": {"schema": 1, "measured_at": 1795900000000000,
            "code": "galata-risk@0.1.0", "var_99_usd": 1250.4, "returns": 399, "gross_usd": 48210.75,
            "factors": [{"factor": "BTC", "exposure_usd": 30000.0, "component_var_usd": 905.3, "share_pct": 72.4},
                        {"factor": "ETH", "exposure_usd": -18210.75, "component_var_usd": 345.1, "share_pct": 27.6}],
            "unmeasured": [], "limits": {"var_99": {"state": "not_set"},
            "gross": {"state": "within", "figure": 48210.75, "limit": 100000.0}}, "proxy": "a proxy"}}"#;
        let book: BookRisk = serde_json::from_str(text).unwrap();
        assert_eq!(book.position, 42);
        let m = &book.measurement;
        assert!(m.measured());
        assert_eq!(m.factors[0].component_usd, Some(905.3));
        assert_eq!(m.limits["var_99"].state, "not_set");
        assert_eq!(m.limits["gross"].limit, Some(100000.0));
    }

    #[test]
    fn an_unmeasured_book_names_what_and_why_and_has_no_var() {
        let text = r#"{"position": 7, "measurement": {"measured_at": 1, "var_99_usd": null,
            "gross_usd": 1000.0, "factors": [{"factor": "NVDA", "exposure_usd": 1000.0}],
            "unmeasured": [{"what": "NVDA", "why": "no daily history"}], "limits": {}}}"#;
        let book: BookRisk = serde_json::from_str(text).unwrap();
        assert!(!book.measurement.measured());
        assert_eq!(book.measurement.factors[0].share_pct, None);
        assert_eq!(book.measurement.unmeasured[0].why, "no daily history");
    }

    #[test]
    fn a_schema_2_measurement_reads_its_breakdown_options_and_stablecoins() {
        let text = r#"{"position": 9, "measurement": {"schema": 2, "measured_at": 1, "var_99_usd": 10.0,
            "gross_usd": 6000.0, "factors": [{"factor": "HYPE", "exposure_usd": 6000.0}], "unmeasured": [],
            "breakdown": [{"factor": "HYPE", "spot_usd": 4000.0, "perp_usd": 2000.0, "options_usd": 0.0, "net_usd": 6000.0,
                "legs": [{"venue": "hyperliquid", "account": "a", "instrument": "HYPE", "leg": "spot", "units": 100.0, "usd": 4000.0}]}],
            "options": {"gamma_loss_99_usd": 195.0, "vega_loss_usd": 300.0, "vega_shock_points": 5.0,
                "underlyings": [{"factor": "ETH", "gamma": -0.02, "vega": -60.0, "gamma_loss_99_usd": 195.0, "vega_loss_usd": 300.0}],
                "unmeasured": []},
            "stablecoins": [{"venue": "derive-xyz", "account": "s", "asset": "USDC", "amount": 5000.0}],
            "limits": {}}}"#;
        let m = serde_json::from_str::<BookRisk>(text).unwrap().measurement;
        assert_eq!(m.schema, 2);
        assert_eq!(m.breakdown[0].spot_usd, 4000.0);
        assert_eq!(m.breakdown[0].legs[0].leg, "spot");
        let o = m.options.unwrap();
        assert_eq!(o.vega_shock_points, 5.0);
        assert_eq!(o.underlyings[0].gamma_loss_99_usd, Some(195.0));
        assert_eq!(m.stablecoins[0].asset, "USDC");
    }

    #[test]
    fn a_schema_1_measurement_reads_with_none_of_them() {
        let text = r#"{"position": 1, "measurement": {"measured_at": 1, "var_99_usd": 1.0}}"#;
        let m = serde_json::from_str::<BookRisk>(text).unwrap().measurement;
        assert_eq!(m.schema, 1);
        assert!(m.breakdown.is_empty() && m.options.is_none() && m.stablecoins.is_empty());
        assert!(m.option_risk.is_none());
    }

    #[test]
    fn a_schema_2_measurement_has_no_option_risk() {
        let text = r#"{"position": 9, "measurement": {"schema": 2, "measured_at": 1, "var_99_usd": 10.0,
            "options": {"vega_shock_points": 5.0}}}"#;
        let m = serde_json::from_str::<BookRisk>(text).unwrap().measurement;
        assert!(m.options.is_some());
        assert!(m.option_risk.is_none());
    }

    #[test]
    fn a_schema_3_measurement_reads_each_underlyings_option_risk() {
        let text = r#"{"position": 11, "measurement": {"schema": 3, "measured_at": 1, "var_99_usd": 10.0,
            "option_risk": {"shocks": [-0.1, 0.0, 0.1],
              "underlyings": [
                {"factor": "ETH", "mark": 2000.0,
                 "greeks_usd": {"delta": -1600.0, "gamma_1pct": -800.0, "vega_point": -60.0, "theta_day": 85.0},
                 "ladder": {"spot": [1800.0, 2000.0, 2200.0], "options_delta_usd": [14040.0, -663.0, -16839.0],
                            "net_delta_usd": [23040.0, 9337.0, -5839.0], "pnl_usd": [-1828.0, 0.0, 108.0],
                            "gamma_1pct_usd": [-815.0, -1919.0, -1042.0], "options_delta_usd_at_zero_venue": -663.0},
                 "expiries": [{"expiry_micros": 99, "left_seconds": 604800, "contracts": -20.0,
                               "delta_usd": -663.0, "gamma_1pct_usd": -1919.0, "vega_point_usd": -22.0, "theta_day_usd": 78.0}],
                 "unmeasured": []},
                {"factor": "BTC", "greeks_usd": {"delta": 24000.0, "gamma_1pct": null, "vega_point": -90.0, "theta_day": 40.0},
                 "ladder": null, "expiries": null,
                 "unmeasured": [{"what": "derive-xyz/a BTC-20261225-60000-P", "why": "capture serves no pricing for it"}]}],
              "totals_usd": {"delta": 22400.0, "gamma_1pct": null, "vega_point": -150.0, "theta_day": 125.0},
              "awaiting_settlement": [{"name": "derive-xyz/a ETH-20261129-1800-P", "amount": 3.0}],
              "discounts": {"99": 1.0}}}}"#;
        let m = serde_json::from_str::<BookRisk>(text).unwrap().measurement;
        assert_eq!(m.schema, 3);
        let r = m.option_risk.unwrap();
        assert_eq!(r.shocks.len(), 3);
        let eth = &r.underlyings[0];
        assert_eq!(eth.greeks_usd.gamma_1pct, Some(-800.0));
        let l = eth.ladder.as_ref().unwrap();
        assert_eq!(l.net_delta_usd[2], -5839.0);
        assert_eq!(l.options_delta_usd_at_zero_venue, Some(-663.0));
        assert_eq!(eth.expiries.as_ref().unwrap()[0].contracts, -20.0);
        let btc = &r.underlyings[1];
        assert!(btc.ladder.is_none() && btc.expiries.is_none());
        assert_eq!(btc.greeks_usd.gamma_1pct, None);
        assert_eq!(btc.unmeasured[0].why, "capture serves no pricing for it");
        assert_eq!(r.totals_usd.theta_day, Some(125.0));
        assert_eq!(r.awaiting_settlement[0].amount, 3.0);
    }

    #[test]
    fn the_client_never_shows_its_token() {
        let url = MarketsUrl::parse("http://127.0.0.1:8780").unwrap();
        let text = format!("{:?}", Client::new(url, "secret-token"));
        assert!(!text.contains("secret-token"), "{text}");
    }

    // ---- add-strategy-risk ----------------------------------------------------

    /// A measurement galata-risk published (its golden recording; synthetic).
    fn recorded() -> serde_json::Value {
        serde_json::from_str(include_str!(
            "../tests/fixtures/risk_measurement_strategies.json"
        ))
        .unwrap()
    }

    #[test]
    fn a_measurement_reads_its_strategies() {
        let mut m = recorded();
        m["strategies"] = serde_json::json!([
            {"strategy": "trend", "exposure_usd": {"BTC": 60000.0}, "var_alone_usd": 1500.0,
             "var_share_usd": 1500.0, "share_pct": 150.0},
            {"strategy": "carry", "exposure_usd": {"BTC": -20000.0}, "var_alone_usd": 500.0,
             "var_share_usd": -500.0, "share_pct": -50.0}]);
        m["diversification_usd"] = serde_json::json!(1000.0);
        let m: Measurement = serde_json::from_value(m).unwrap();
        assert_eq!(m.strategies.len(), 2);
        assert_eq!(m.strategies[1].var_share_usd, -500.0);
        assert_eq!(m.diversification_usd, Some(1000.0));
        assert_eq!(m.account, None);
    }

    #[test]
    fn a_recorded_measurement_reads_with_and_without_the_section() {
        let with = recorded();
        let m: Measurement = serde_json::from_value(with.clone()).unwrap();
        let rest = m
            .unattributed
            .clone()
            .expect("the recording's unattributed row");
        assert_eq!(rest.strategy, "unattributed");
        assert!(m.strategies.is_empty() && m.strategies_unmeasured.is_empty());
        assert_eq!(
            m.diversification_usd,
            Some(0.0),
            "one row: nothing to diversify"
        );
        let mut without = with;
        for key in [
            "strategies",
            "unattributed",
            "diversification_usd",
            "strategies_unmeasured",
        ] {
            without.as_object_mut().unwrap().remove(key);
        }
        let older: Measurement = serde_json::from_value(without).unwrap();
        assert!(older.strategies.is_empty() && older.unattributed.is_none());
        assert_eq!((older.var_99_usd, older.factors), (m.var_99_usd, m.factors));
    }

    #[test]
    fn a_paper_accounts_measurement_names_its_account() {
        let text = r#"{"position": 3, "measurement": {"schema": 3, "measured_at": 1,
            "account": "paper/algo-mm", "var_99_usd": 300.0, "limits": {},
            "strategies": [{"strategy": "mm", "exposure_usd": {"ETH": 6000.0},
                "var_alone_usd": 300.0, "var_share_usd": 300.0, "share_pct": 100.0}]}}"#;
        let m = serde_json::from_str::<BookRisk>(text).unwrap().measurement;
        assert_eq!(m.account.as_deref(), Some("paper/algo-mm"));
        assert_eq!(m.strategies[0].var_alone_usd, 300.0);
    }
}
