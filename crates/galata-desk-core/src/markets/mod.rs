//! **galata-markets, the one service the desk reads and acts through.**
//!
//! Every figure the desk shows comes from galata-markets and every control
//! is one request to it. The desk keeps no state of its own about an account
//! or an algo.
//!
//! **The desk holds no secret.** It reaches galata-markets at the address the
//! environment's device serves to the tailnet, and is admitted there by the
//! login Tailscale states for this Mac. No request carries a token, and no
//! error carries a URL.
//!
//! **A write is sent once.** One that gets no answer is reported as
//! [`MarketsError::Unanswered`], which means it may or may not have gone
//! through; nothing here sends it again.

pub mod data;
pub mod exec;
pub mod hand;
pub mod live;

use std::collections::BTreeMap;
use std::time::Duration;

use reqwest::{Method, StatusCode, redirect};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The port a device serves its environment's galata-markets on, to the
/// tailnet and over HTTPS. The one address the desk holds.
pub const ADMITTED_PORT: u16 = 8445;

/// Where one environment's galata-markets answers.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Address(String);

impl Address {
    /// The address a device serves, by the name Tailscale gives the device.
    /// `None` for a name that is not a host name: nothing typed or read is
    /// ever spliced into a URL as it came.
    pub fn of_device(name: &str) -> Option<Self> {
        let name = name.trim_end_matches('.');
        let label = |l: &str| {
            !l.is_empty()
                && !l.starts_with('-')
                && !l.ends_with('-')
                && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        (name.len() <= 253 && name.split('.').all(label))
            .then(|| Self(format!("https://{name}:{ADMITTED_PORT}")))
    }

    /// A stand-in on this Mac, for tests: plain HTTP, loopback only.
    pub fn on_this_mac(port: u16) -> Self {
        Self(format!("http://127.0.0.1:{port}"))
    }

    /// The full URL of one of the API's routes, such as `/v1/algos`.
    pub fn route(&self, path: &str) -> String {
        format!("{}{path}", self.0)
    }

    /// The device's name, as the address holds it.
    pub fn device(&self) -> &str {
        let rest = self.0.split_once("://").map_or("", |(_, rest)| rest);
        rest.rsplit_once(':').map_or(rest, |(host, _)| host)
    }
}

/// How often the Algos section reads while it is shown.
pub const EVERY: Duration = Duration::from_secs(3);

/// Why galata-markets could not be read, or a write was not made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MarketsError {
    /// A read got no answer.
    #[error("galata-markets did not answer.")]
    Unreachable,
    /// A write got no answer: it may or may not have gone through.
    #[error("galata-markets did not answer. The change may or may not have gone through.")]
    Unanswered,
    /// It did not take this Mac's Tailscale login as one it admits.
    #[error("galata-markets did not admit this Mac's Tailscale login.")]
    NotAdmitted,
    #[error("galata-markets does not grant the desk that.")]
    NotGranted,
    /// galata-markets refused, and said why.
    #[error("{0}")]
    Refused(String),
    #[error("galata-markets has nothing by that name.")]
    NotFound,
    /// What was asked for is older than it still holds; in its own words.
    #[error("{0}")]
    Gone(String),
    /// More requests than it takes in a minute.
    #[error("{}", .0.as_deref().unwrap_or("galata-markets takes no more requests this minute."))]
    RateLimited(Option<String>),
    /// It cannot do that now; in its own words where it gave any.
    #[error("{}", .0.as_deref().unwrap_or("galata-markets cannot do that now."))]
    Unavailable(Option<String>),
    #[error("galata-markets answered unexpectedly ({status}).")]
    Unexpected { status: u16 },
}

/// A runner's last order, by its client id and its answer.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LastOrder {
    #[serde(default)]
    pub client_order_id: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
}

/// A runner's last failure.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LastFailure {
    #[serde(default)]
    pub at_micros: Option<i64>,
    #[serde(default)]
    pub what: Option<String>,
}

/// One start of an algo's service.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Start {
    pub at_micros: i64,
    #[serde(default)]
    pub outcome: Option<String>,
}

/// How an algo's runner stands, as galata-markets serves it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Status {
    /// `fresh`, `stale` or `never`.
    pub freshness: String,
    /// `yes`, `no` or `unknown`.
    pub follows: String,
    #[serde(default)]
    pub written_at_micros: Option<i64>,
    #[serde(default)]
    pub run: Option<String>,
    #[serde(default)]
    pub phase: Option<String>,
    #[serde(default)]
    pub enabled: Option<bool>,
    /// `None` from a runner built before pauses.
    #[serde(default)]
    pub paused: Option<bool>,
    #[serde(default)]
    pub last_market_micros: Option<i64>,
    #[serde(default)]
    pub last_order: Option<LastOrder>,
    #[serde(default)]
    pub last_failure: Option<LastFailure>,
    #[serde(default)]
    pub starts: Vec<Start>,
    /// Its params (`add-algo-params`); `None` from a galata-markets that
    /// serves none yet.
    #[serde(default)]
    pub params: Option<crate::tuning::ParamsStatus>,
    /// The algo's own check of each order it tracks (`algo-status`); `None`
    /// from a runner, or a galata-markets, from before checks: unknown,
    /// never "no orders". An empty list: it tracks none.
    #[serde(default)]
    pub checks: Option<Vec<Check>>,
}

/// What a halt answered.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Halted {
    pub halted: bool,
}

/// The algo's own check of one order it tracks, as its runner reports it.
/// It holds no size or price.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Check {
    pub client_order_id: String,
    /// The venue client id it was sent under, where the record gives the
    /// algo's number: what a resting order is joined by.
    #[serde(default)]
    pub cloid: Option<String>,
    /// `resting`, `unacked`, `cancel_unconfirmed` or `crossed_unfilled`;
    /// `None` where it is not stated.
    #[serde(default)]
    pub check: Option<String>,
    #[serde(default)]
    pub since_micros: Option<i64>,
}

impl Check {
    /// Whether the order is stuck: anything but resting.
    pub fn stuck(&self) -> bool {
        self.check.as_deref().is_some_and(|c| c != "resting")
    }

    /// The check in words.
    pub fn words(&self) -> &'static str {
        match self.check.as_deref() {
            Some("resting") => "resting",
            Some("unacked") => "not acknowledged",
            Some("cancel_unconfirmed") => "cancel sent, not confirmed",
            Some("crossed_unfilled") => "crossed, not filled",
            Some(_) => "a check this desk does not know",
            None => "no check stated",
        }
    }
}

/// One algo: its record, and its runner's status beside it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Algo {
    pub name: String,
    /// Its number in the registry, which its orders' client ids carry;
    /// `None` where the record states none.
    #[serde(default)]
    pub number: Option<u16>,
    pub strategy: String,
    pub venue: String,
    pub alias: String,
    pub enabled: bool,
    #[serde(default)]
    pub paused: bool,
    #[serde(default)]
    pub changed_by: String,
    #[serde(default)]
    pub changed_at: i64,
    /// The instruments it may trade, each with its asset class where stated.
    #[serde(default)]
    pub scope: Vec<crate::tuning::ScopeEntry>,
    /// Its limits; `None` where the record states none.
    #[serde(default)]
    pub limits: Option<crate::tuning::Limits>,
    /// The values set for its params, by name.
    #[serde(default)]
    pub params: serde_json::Map<String, Value>,
    /// `None` from a galata-markets that serves no status yet.
    #[serde(default)]
    pub status: Option<Status>,
}

impl Algo {
    /// `<venue>/<alias>`.
    pub fn account(&self) -> String {
        format!("{}/{}", self.venue, self.alias)
    }

    /// Whether it trades a paper account.
    pub fn on_paper(&self) -> bool {
        self.venue == "paper"
    }
}

#[derive(Deserialize)]
struct AlgoList {
    algos: Vec<Algo>,
}

/// A strategy's PnL over one period. Amounts are decimal text, as served;
/// `None` is a figure galata-markets could not state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Figures {
    #[serde(default)]
    pub realised: Option<String>,
    #[serde(default)]
    pub unrealised: Option<String>,
    #[serde(default)]
    pub fees: Option<String>,
    #[serde(default)]
    pub funding: Option<String>,
    #[serde(default)]
    pub total: Option<String>,
    /// A mark older than a minute: no unrealised PnL or total is stated.
    #[serde(default)]
    pub stale: bool,
}

/// A strategy's figures for one period of its account.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeriodFigures {
    /// The paper epoch; `None` for a real account.
    pub epoch: Option<u32>,
    /// Whether `total` counts unrealised PnL: only over the whole epoch.
    pub total_includes_unrealised: bool,
    /// `None` where the strategy has traded nothing in the epoch.
    pub figures: Option<Figures>,
}

#[derive(Deserialize)]
struct StrategyRow {
    strategy: String,
    #[serde(flatten)]
    figures: Figures,
}

#[derive(Deserialize)]
struct StrategyList {
    #[serde(default)]
    epoch: Option<u32>,
    #[serde(default)]
    total_includes_unrealised: bool,
    #[serde(default)]
    strategies: Vec<StrategyRow>,
}

/// One instrument a strategy holds or has traded, as of now.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Holding {
    pub ticker: String,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub entry: Option<String>,
    #[serde(default)]
    pub mark: Option<String>,
    #[serde(default)]
    pub unrealised: Option<String>,
}

#[derive(Deserialize)]
struct Holdings {
    #[serde(default)]
    instruments: Vec<Holding>,
}

/// One fill attributed to a strategy.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Fill {
    #[serde(default)]
    pub at_micros: Option<i64>,
    #[serde(default)]
    pub ticker: Option<String>,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub price: Option<String>,
    #[serde(default)]
    pub fee: Option<String>,
    #[serde(default)]
    pub closed_pnl: Option<String>,
    #[serde(default)]
    pub order_id: Option<String>,
}

#[derive(Deserialize)]
struct Fills {
    #[serde(default)]
    rows: Vec<Fill>,
}

/// One period's counts. A logged count is `None` where galata-markets holds
/// no complete record of the period: unknown, never zero.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Counts {
    #[serde(default)]
    pub from_micros: Option<i64>,
    #[serde(default)]
    pub fills: Option<u64>,
    #[serde(default)]
    pub orders_placed: Option<u64>,
    #[serde(default)]
    pub orders_refused: Option<u64>,
    /// Whatever the algo declares, by the name it gave.
    #[serde(default)]
    pub counters: BTreeMap<String, Option<u64>>,
    /// When counting began, where the period starts before it.
    #[serde(default)]
    pub counted_from_micros: Option<i64>,
}

/// An algo's counts, by period: `24h`, `7d`, `30d` and `epoch`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Activity {
    #[serde(default)]
    pub epoch: Option<u32>,
    #[serde(default)]
    pub periods: BTreeMap<String, Counts>,
}

/// One kept change of an algo's record.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Change {
    pub action: String,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub at: i64,
    /// On a disable or a pause: how many orders it cancelled.
    #[serde(default)]
    pub cancelled: Option<u64>,
    /// The admitted login that made a change through the desk; `None` for
    /// any other client, or a galata-markets from before logins.
    #[serde(default)]
    pub login: Option<String>,
}

#[derive(Deserialize)]
struct Changes {
    #[serde(default)]
    changes: Vec<Change>,
}

/// What a switch answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Switched {
    /// `false` where the algo already stood that way.
    #[serde(default = "yes")]
    pub changed: bool,
    /// Orders cancelled by a disable or a pause.
    #[serde(default)]
    pub cancelled: Option<u64>,
    /// Cancels the broker did not store: orders that may still rest.
    #[serde(default)]
    pub unacknowledged: Vec<String>,
}

fn yes() -> bool {
    true
}

/// What a change of params answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct ParamsChanged {
    /// `false` where they already stood so.
    #[serde(default = "yes")]
    pub changed: bool,
    /// The values set after it.
    #[serde(default)]
    pub params: serde_json::Map<String, Value>,
}

/// What a change of limits answered.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct LimitsChanged {
    /// `false` where they already stood so.
    #[serde(default = "yes")]
    pub changed: bool,
    /// Resting orders the lower limits now refuse, cancelled.
    #[serde(default)]
    pub cancelled: Option<u64>,
    /// Cancels the broker did not store: orders that may still rest.
    #[serde(default)]
    pub unacknowledged: Vec<String>,
}

/// What a reset answered.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Reset {
    /// The epoch the account is now in.
    pub epoch: u32,
}

/// A switch of an algo's record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Switch {
    Enable,
    Disable,
    Pause,
    Resume,
}

impl Switch {
    /// The route's last segment.
    pub fn verb(self) -> &'static str {
        match self {
            Switch::Enable => "enable",
            Switch::Disable => "disable",
            Switch::Pause => "pause",
            Switch::Resume => "resume",
        }
    }
}

/// The periods the section shows, as galata-markets names them, with the
/// name its activity gives each.
pub const PERIODS: [(&str, &str, &str); 4] = [
    ("24h", "24h", "24 hours"),
    ("7d", "7d", "1 week"),
    ("30d", "30d", "1 month"),
    ("all", "epoch", "All time"),
];

/// What an environment says of itself, on its health route. An answer that
/// names no environment is not one the desk opens.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Health {
    /// `galata-markets`, where it says what service it is.
    #[serde(default)]
    pub service: Option<String>,
    /// The environment's name, as its deployment configures it.
    #[serde(default)]
    pub environment: Option<String>,
    /// Whether orders placed there reach real accounts. `None` where it
    /// does not say: unknown, never "no".
    #[serde(default)]
    pub trades_real_accounts: Option<bool>,
}

/// What an admitted login is granted, as galata-markets states it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Grants {
    #[serde(default)]
    pub client: String,
    #[serde(default)]
    pub reads: GrantedReads,
    #[serde(default)]
    pub algos: GrantedAlgos,
    #[serde(default)]
    pub execution: GrantedExecution,
    /// The shared accounts this login may place real orders on.
    #[serde(default)]
    pub real_orders: Vec<GrantedAccount>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct GrantedReads {
    #[serde(default)]
    pub markets: bool,
    #[serde(default)]
    pub accounts: bool,
    #[serde(default)]
    pub risk: bool,
    #[serde(default)]
    pub paper: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct GrantedAlgos {
    #[serde(default)]
    pub switch: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct GrantedExecution {
    #[serde(default)]
    pub halt: bool,
    #[serde(default)]
    pub resume: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GrantedAccount {
    pub venue: String,
    pub alias: String,
}

/// The limits an order of this login's is refused by, as decimal text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct OrderLimits {
    #[serde(default)]
    pub order_usd: Option<String>,
    #[serde(default)]
    pub instrument_usd: Option<String>,
    #[serde(default)]
    pub price_band_pct: Option<String>,
    #[serde(default)]
    pub orders_per_minute: Option<u32>,
    /// The limits not stated; while one is missing nothing is placed.
    #[serde(default)]
    pub missing: Vec<String>,
}

/// An addition to an answer, `None` where it is in a form this desk cannot
/// read, so that it never costs the answer that carries it.
fn if_readable<'de, D, T>(from: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let value = serde_json::Value::deserialize(from)?;
    Ok(serde_json::from_value(value).ok())
}

/// Supported enforcement for each order family.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ExecutionCapabilities {
    pub version: u32,
    pub limit: String,
    pub protection: String,
    pub twap: String,
    pub managed: String,
    pub outage: String,
}

/// One execution account of the environment.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ExecAccount {
    /// Present only for a named grant on a server reporting capabilities, in
    /// a form this desk can read.
    #[serde(default, deserialize_with = "if_readable")]
    pub capabilities: Option<ExecutionCapabilities>,
    pub venue: String,
    pub alias: String,
    /// `shared`, or `algo`: only its algos place there.
    pub kind: String,
    /// Whether the environment names it for the desk.
    #[serde(default)]
    pub named: bool,
    /// `None` where galata-exec's report cannot be read: unknown, never
    /// "not halted".
    #[serde(default)]
    pub halted: Option<bool>,
    /// Only where `named`.
    #[serde(default)]
    pub limits: Option<OrderLimits>,
    /// galata-exec's guard on the account's venue; `None` where no guard
    /// reports on it, or a galata-markets from before guards.
    #[serde(default)]
    pub guard: Option<Guard>,
}

/// What the guard on an execution account's venue last did.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Guard {
    /// When it last checked, in ms; `None` where not stated.
    #[serde(default)]
    pub checked_ms: Option<u64>,
    /// When it last cancelled because galata-exec had stopped, and how
    /// many orders; `None` where it never has.
    #[serde(default)]
    pub last_cancelled: Option<GuardCancel>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct GuardCancel {
    pub at_ms: u64,
    pub orders: u64,
}

impl ExecAccount {
    /// Whether an order by hand can be sent there now, or why not.
    pub fn takes_hand_orders(&self) -> Result<(), &'static str> {
        if self.kind != "shared" {
            return Err("Only its algos trade this account.");
        }
        if !self.named {
            return Err("The environment does not name this account for the desk.");
        }
        match self.halted {
            Some(false) => {}
            Some(true) => return Err("The account is halted."),
            None => return Err("Whether the account is halted cannot be read."),
        }
        match &self.limits {
            Some(limits) if limits.missing.is_empty() => Ok(()),
            _ => Err("The environment states no limits for the desk on this account."),
        }
    }
}

/// One account as the order ticket lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TicketAccount {
    pub alias: String,
    /// Why it cannot be chosen; `None` where it takes this login's orders
    /// by hand.
    pub reason: Option<&'static str>,
}

/// The accounts the order ticket lists on `venue`, in the environment's
/// order, and the one it starts from: the one remembered where that still
/// takes orders by hand, otherwise the first that does. `None` where none
/// does: the ticket then cannot send (`order-actions`, "The ticket chooses
/// the sub-account to trade from").
pub fn ticket_accounts(
    all: &[ExecAccount],
    venue: &str,
    remembered: Option<&str>,
) -> (Vec<TicketAccount>, Option<String>) {
    let listed: Vec<TicketAccount> = all
        .iter()
        .filter(|account| account.venue == venue)
        .map(|account| TicketAccount {
            alias: account.alias.clone(),
            reason: account.takes_hand_orders().err(),
        })
        .collect();
    let choosable = |alias: &str| {
        listed
            .iter()
            .any(|account| account.alias == alias && account.reason.is_none())
    };
    let start = remembered
        .filter(|alias| choosable(alias))
        .map(str::to_string)
        .or_else(|| {
            listed
                .iter()
                .find(|account| account.reason.is_none())
                .map(|account| account.alias.clone())
        });
    (listed, start)
}

#[cfg(test)]
mod ticket_account_tests {
    use super::*;

    #[test]
    fn unreadable_capabilities_do_not_hide_the_account() {
        let read: ExecAccount = serde_json::from_value(serde_json::json!({
            "venue": "hyperliquid", "alias": "main", "kind": "shared",
            "capabilities": {"version": 2, "orders": ["limit"]},
        }))
        .unwrap();
        assert_eq!(read.alias, "main");
        assert_eq!(read.capabilities, None);
    }

    fn account(venue: &str, alias: &str, kind: &str, halted: Option<bool>) -> ExecAccount {
        let shared = kind == "shared";
        ExecAccount {
            capabilities: None,
            guard: None,
            venue: venue.into(),
            alias: alias.into(),
            kind: kind.into(),
            named: shared,
            halted,
            limits: shared.then(OrderLimits::default),
        }
    }

    #[test]
    fn a_venues_accounts_are_listed_and_only_those_taking_hand_orders_can_be_chosen() {
        let all = [
            account("venue-a", "acct", "shared", Some(false)),
            account("venue-a", "acct_s2", "shared", Some(false)),
            account("venue-a", "acct_s3", "algo", Some(false)),
            account("venue-b", "other", "shared", Some(false)),
        ];
        let (listed, start) = ticket_accounts(&all, "venue-a", None);
        assert_eq!(
            listed
                .iter()
                .map(|a| (a.alias.as_str(), a.reason))
                .collect::<Vec<_>>(),
            [
                ("acct", None),
                ("acct_s2", None),
                ("acct_s3", Some("Only its algos trade this account.")),
            ]
        );
        assert_eq!(start.as_deref(), Some("acct"), "the first that can");

        // The one remembered, while it still takes orders by hand.
        let (_, start) = ticket_accounts(&all, "venue-a", Some("acct_s2"));
        assert_eq!(start.as_deref(), Some("acct_s2"));
        let (_, start) = ticket_accounts(&all, "venue-a", Some("acct_s3"));
        assert_eq!(
            start.as_deref(),
            Some("acct"),
            "an algo's is never started from"
        );
        let (_, start) = ticket_accounts(&all, "venue-a", Some("gone"));
        assert_eq!(start.as_deref(), Some("acct"));
    }

    #[test]
    fn a_venue_where_no_account_takes_hand_orders_has_nothing_to_start_from() {
        let all = [
            account("venue-a", "acct", "shared", Some(true)),
            account("venue-a", "acct_s2", "shared", None),
            account("venue-a", "acct_s3", "algo", Some(false)),
        ];
        let (listed, start) = ticket_accounts(&all, "venue-a", Some("acct"));
        assert_eq!(start, None);
        assert_eq!(
            listed.iter().map(|a| a.reason).collect::<Vec<_>>(),
            [
                Some("The account is halted."),
                Some("Whether the account is halted cannot be read."),
                Some("Only its algos trade this account."),
            ]
        );
        // And a venue with no account at all.
        assert_eq!(ticket_accounts(&all, "venue-c", None), (Vec::new(), None));
    }
}

#[derive(Deserialize)]
struct ExecAccounts {
    #[serde(default)]
    accounts: Vec<ExecAccount>,
}

/// galata-markets at one environment's address.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    /// For the live streams: no limit on how long an answer takes, only on
    /// how long it may say nothing.
    streams: reqwest::Client,
    url: Address,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client").field("url", &self.url).finish()
    }
}

impl Client {
    pub fn new(url: Address) -> Self {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .redirect(redirect::Policy::none())
            .user_agent(concat!("galata-desk/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client builds with static settings");
        let streams = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .read_timeout(live::QUIET)
            .redirect(redirect::Policy::none())
            .user_agent(concat!("galata-desk/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("the HTTP client builds with static settings");
        Self { http, streams, url }
    }

    /// The environment's address.
    pub fn address(&self) -> &Address {
        &self.url
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, MarketsError> {
        let write = method != Method::GET;
        let mut request = self.http.request(method, self.url.route(path));
        if let Some(body) = body {
            request = request.json(&body);
        }
        // The library's error names the URL; it is dropped here.
        let answer = request.send().await.map_err(|_| {
            if write {
                MarketsError::Unanswered
            } else {
                MarketsError::Unreachable
            }
        })?;
        let status = answer.status();
        if status.is_success() {
            return answer.json().await.map_err(|_| MarketsError::Unexpected {
                status: status.as_u16(),
            });
        }
        let said = answer
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string));
        Err(refusal(status, said))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, MarketsError> {
        self.ask(Method::GET, path, None).await
    }

    /// A request to one of galata-markets' routes, not yet sent: for the
    /// clients of what galata-markets forwards to another service.
    /// The HTTP client the desk's requests are sent with.
    pub(crate) fn http(&self) -> reqwest::Client {
        self.http.clone()
    }

    /// The full URL of a route of this environment.
    pub(crate) fn route(&self, path: &str) -> String {
        self.url.route(path)
    }

    pub(crate) fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(method, self.url.route(path))
    }

    /// One request sent and its answer handed back whatever its status,
    /// for what galata-markets forwards to another service. Sent once.
    pub(crate) async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<reqwest::Response, MarketsError> {
        let mut request = self.http.request(method, self.url.route(path));
        if let Some(body) = body {
            request = request.json(&body);
        }
        // The library's error names the URL; it is dropped here.
        request.send().await.map_err(|_| MarketsError::Unreachable)
    }

    /// One request answered as JSON, for the requests the sections' own
    /// modules make through this client.
    pub(crate) async fn json(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value, MarketsError> {
        self.ask(method, path, body).await
    }

    /// `GET /health`: what the environment says of itself. With a short
    /// wait of its own, since discovery asks devices that may not answer.
    pub async fn health(&self, wait: Duration) -> Result<Health, MarketsError> {
        tokio::time::timeout(wait, self.get("/health"))
            .await
            .unwrap_or(Err(MarketsError::Unreachable))
    }

    /// `GET /v1/health`: the deployment's state as its services report it,
    /// `well`, `warning` or `down`.
    pub async fn deployment_state(&self) -> Result<String, MarketsError> {
        let answer: Value = self.get("/v1/health").await?;
        answer["state"]
            .as_str()
            .map(str::to_string)
            .ok_or(MarketsError::Unexpected { status: 200 })
    }

    /// `GET /v1/accounts/{venue}/{alias}/now`: an account's state now, as
    /// served.
    pub async fn account_now_value(&self, venue: &str, alias: &str) -> Result<Value, MarketsError> {
        self.get(&format!("/v1/accounts/{venue}/{alias}/now")).await
    }

    /// `GET /v1/grants`: what this login is granted in this environment
    /// (`tailnet-admission`). `Ok(None)` where this galata-markets does not
    /// serve the read: an older one, which has not stated its grants.
    pub async fn grants(&self) -> Result<Option<Grants>, MarketsError> {
        match self.get::<Grants>("/v1/grants").await {
            Ok(grants) => Ok(Some(grants)),
            Err(MarketsError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `GET /v1/health`: the deployment's whole judgement, each service by
    /// name with its state (`desk-shell`).
    pub async fn deployment(&self) -> Result<Value, MarketsError> {
        self.get("/v1/health").await
    }

    /// `GET /v1/exec/accounts`: every execution account, and within what
    /// this login may trade on those named for it.
    pub async fn exec_accounts(&self) -> Result<Vec<ExecAccount>, MarketsError> {
        Ok(self
            .get::<ExecAccounts>("/v1/exec/accounts")
            .await?
            .accounts)
    }

    /// `GET /v1/risk`: the book's newest measurement. A book not measured
    /// yet is [`MarketsError::NotFound`].
    pub async fn risk(&self) -> Result<crate::risk::BookRisk, MarketsError> {
        self.get("/v1/risk").await
    }

    /// `GET /v1/risk/paper/{alias}`: a paper account's newest measurement.
    pub async fn paper_risk(&self, alias: &str) -> Result<crate::risk::BookRisk, MarketsError> {
        self.get(&format!("/v1/risk/paper/{alias}")).await
    }

    /// The paper accounts of the environment, for the Algos section: a
    /// paper algo's account and its reset.
    pub async fn paper_accounts(&self) -> Result<Vec<crate::paper::PaperAccount>, MarketsError> {
        let answer: Value = self.get("/v1/accounts").await?;
        Ok(answer["accounts"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter(|a| a["paper"] == true)
            .filter_map(|a| {
                Some(crate::paper::PaperAccount {
                    alias: a["alias"].as_str()?.to_string(),
                    epoch: a["epoch"].as_u64().unwrap_or(1) as u32,
                })
            })
            .collect())
    }

    /// `GET /v1/algos`: every algo, each with its status.
    pub async fn algos(&self) -> Result<Vec<Algo>, MarketsError> {
        Ok(self.get::<AlgoList>("/v1/algos").await?.algos)
    }

    /// An algo's strategy's figures over one period (`24h`, `7d`, `30d`,
    /// `all`) of its account's current epoch, or of an earlier epoch named.
    /// A strategy that has traded nothing has no figures.
    pub async fn figures(
        &self,
        algo: &Algo,
        period: &str,
        epoch: Option<u32>,
    ) -> Result<PeriodFigures, MarketsError> {
        let mut path = format!(
            "/v1/strategies/{}/{}?period={period}",
            algo.venue, algo.alias
        );
        if let Some(epoch) = epoch {
            path.push_str(&format!("&epoch={epoch}"));
        }
        let list: StrategyList = self.get(&path).await?;
        Ok(PeriodFigures {
            epoch: list.epoch,
            total_includes_unrealised: list.total_includes_unrealised,
            figures: list
                .strategies
                .into_iter()
                .find(|row| row.strategy == algo.strategy)
                .map(|row| row.figures),
        })
    }

    /// The names of an account's strategies, as galata-markets lists them.
    pub async fn strategy_names(
        &self,
        venue: &str,
        alias: &str,
    ) -> Result<Vec<String>, MarketsError> {
        let list: StrategyList = self
            .get(&format!("/v1/strategies/{venue}/{alias}?period=all"))
            .await?;
        Ok(list
            .strategies
            .into_iter()
            .map(|row| row.strategy)
            .collect())
    }

    /// What the algo's strategy holds now; nothing where it has not traded.
    pub async fn holdings(&self, algo: &Algo) -> Result<Vec<Holding>, MarketsError> {
        let path = format!(
            "/v1/strategies/{}/{}/{}",
            algo.venue, algo.alias, algo.strategy
        );
        match self.get::<Holdings>(&path).await {
            Ok(h) => Ok(h.instruments),
            Err(MarketsError::NotFound) => Ok(Vec::new()),
            Err(e) => Err(e),
        }
    }

    /// The fills attributed to the algo's strategy, newest first, in its
    /// account's current epoch or an earlier one named; an opening holding
    /// is left out.
    pub async fn fills(&self, algo: &Algo, epoch: Option<u32>) -> Result<Vec<Fill>, MarketsError> {
        let mut path = format!(
            "/v1/strategies/{}/{}/{}/fills",
            algo.venue, algo.alias, algo.strategy
        );
        if let Some(epoch) = epoch {
            path.push_str(&format!("?epoch={epoch}"));
        }
        let fills: Fills = self.get(&path).await?;
        Ok(fills
            .rows
            .into_iter()
            .filter(|f| {
                !f.order_id
                    .as_deref()
                    .is_some_and(|id| id.starts_with("opening:"))
            })
            .collect())
    }

    /// `GET /v1/algos/{name}/activity`: its counts by period. `None` from a
    /// galata-markets that keeps none yet.
    pub async fn activity(
        &self,
        name: &str,
        epoch: Option<u32>,
    ) -> Result<Option<Activity>, MarketsError> {
        let mut path = format!("/v1/algos/{name}/activity");
        if let Some(epoch) = epoch {
            path.push_str(&format!("?epoch={epoch}"));
        }
        match self.get::<Activity>(&path).await {
            Ok(a) => Ok(Some(a)),
            Err(MarketsError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// `GET /v1/algos/{name}/changes`: every kept change, newest first.
    pub async fn changes(&self, name: &str) -> Result<Vec<Change>, MarketsError> {
        let mut changes = self
            .get::<Changes>(&format!("/v1/algos/{name}/changes"))
            .await?
            .changes;
        changes.reverse();
        Ok(changes)
    }

    /// One switch of an algo's record, sent once.
    pub async fn switch(&self, name: &str, switch: Switch) -> Result<Switched, MarketsError> {
        self.ask(
            Method::POST,
            &format!("/v1/algos/{name}/{}", switch.verb()),
            None,
        )
        .await
    }

    /// `PUT /v1/algos/{name}/params`: values set, merged by key for a param
    /// set per class or instrument, and values cleared, each `(name, key)`.
    /// Sent once.
    pub async fn set_params(
        &self,
        name: &str,
        set: &serde_json::Map<String, Value>,
        clear: &[(String, Option<String>)],
    ) -> Result<ParamsChanged, MarketsError> {
        let clear: Vec<Value> = clear
            .iter()
            .map(|(name, key)| match key {
                Some(key) => json!({ "name": name, "key": key }),
                None => json!({ "name": name }),
            })
            .collect();
        self.ask(
            Method::PUT,
            &format!("/v1/algos/{name}/params"),
            Some(json!({ "set": set, "clear": clear })),
        )
        .await
    }

    /// `PUT /v1/algos/{name}/limits`: the record's limits replaced whole.
    /// Sent once.
    pub async fn set_limits(
        &self,
        name: &str,
        limits: &crate::tuning::Limits,
    ) -> Result<LimitsChanged, MarketsError> {
        let body = serde_json::to_value(limits).expect("limits serialise");
        self.ask(Method::PUT, &format!("/v1/algos/{name}/limits"), Some(body))
            .await
    }

    /// Halt an execution account: galata-exec cancels every open order on
    /// it and places none until the operator resumes it. Sent once; the
    /// desk holds no resume.
    pub async fn halt(&self, venue: &str, alias: &str) -> Result<Halted, MarketsError> {
        self.ask(
            Method::POST,
            &format!("/v1/exec/{venue}/{alias}/halt"),
            Some(json!({})),
        )
        .await
    }

    /// Reset a paper account to `cash`, starting a new epoch: sent once.
    pub async fn reset(&self, alias: &str, cash: &str) -> Result<Reset, MarketsError> {
        self.ask(
            Method::POST,
            &format!("/v1/paper/accounts/{alias}/reset"),
            Some(json!({ "cash": cash })),
        )
        .await
    }
}

/// What a refusal's status and words come to.
fn refusal(status: StatusCode, said: Option<String>) -> MarketsError {
    match status {
        StatusCode::UNAUTHORIZED => MarketsError::NotAdmitted,
        // A refusal with a reason is the reason: "algo a1 is disabled".
        StatusCode::FORBIDDEN
        | StatusCode::CONFLICT
        | StatusCode::UNPROCESSABLE_ENTITY
        | StatusCode::BAD_REQUEST => match said {
            Some(why) => MarketsError::Refused(why),
            None if status == StatusCode::FORBIDDEN => MarketsError::NotGranted,
            None => MarketsError::Unexpected {
                status: status.as_u16(),
            },
        },
        StatusCode::NOT_FOUND => MarketsError::NotFound,
        StatusCode::GONE => MarketsError::Gone(
            said.unwrap_or_else(|| "galata-markets no longer holds that.".into()),
        ),
        StatusCode::TOO_MANY_REQUESTS => MarketsError::RateLimited(said),
        StatusCode::SERVICE_UNAVAILABLE => MarketsError::Unavailable(said),
        other => MarketsError::Unexpected {
            status: other.as_u16(),
        },
    }
}

#[cfg(test)]
mod services_lane_fields {
    use super::*;

    #[test]
    fn each_new_field_reads_as_absent_when_not_served() {
        let status: Status =
            serde_json::from_value(serde_json::json!({"freshness": "fresh", "follows": "yes"}))
                .unwrap();
        assert_eq!(status.checks, None);
        let tracks_none: Status = serde_json::from_value(
            serde_json::json!({"freshness": "fresh", "follows": "yes", "checks": []}),
        )
        .unwrap();
        assert_eq!(tracks_none.checks, Some(Vec::new()));
        let check: Check = serde_json::from_value(serde_json::json!({
            "client_order_id": "a1-r1-4", "cloid": null, "check": null, "since_micros": null
        }))
        .unwrap();
        assert_eq!(check.words(), "no check stated");
        assert!(!check.stuck());

        let change: Change =
            serde_json::from_value(serde_json::json!({"action": "pause", "by": "operator"}))
                .unwrap();
        assert_eq!(change.login, None);

        let account: ExecAccount = serde_json::from_value(serde_json::json!({
            "venue": "v", "alias": "acct", "kind": "shared", "guard": null
        }))
        .unwrap();
        assert_eq!(account.guard, None);
        let never: ExecAccount = serde_json::from_value(serde_json::json!({
            "venue": "v", "alias": "acct", "kind": "shared",
            "guard": {"checked_ms": 5, "last_cancelled": null}
        }))
        .unwrap();
        assert_eq!(never.guard.unwrap().last_cancelled, None);
    }
}
