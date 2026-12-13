//! **A stand-in galata-markets, for tests** (`merge-controlroom-into-desk`,
//! design D8). One stand-in is one environment: it answers every route
//! family the desk reads and acts through, in galata-markets' own shapes,
//! with invented names and figures (`acct`, `acct_s2`, `p1`, `a1`, `s1`).
//!
//! It keeps what it was asked, holds the orders placed on it, and counts
//! the live streams open on it, so a test can assert what a section sent
//! and that a switch of environment closed every stream.
//!
//! Built only with the `stand-in` feature: nothing here ships in the app.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::stream;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tokio::task::JoinHandle;

use crate::markets::{Address, Client};

/// One request the stand-in was sent.
#[derive(Debug, Clone, PartialEq)]
pub struct Asked {
    pub method: String,
    /// The path, with its query.
    pub path: String,
    pub body: Option<Value>,
}

impl Asked {
    /// Whether it asked for a change.
    pub fn is_write(&self) -> bool {
        self.method != "GET"
    }
}

/// One order held by the stand-in.
#[derive(Debug, Clone)]
struct Held {
    venue: String,
    alias: String,
    id: String,
    body: Value,
    status: String,
}

struct World {
    environment: Option<String>,
    trades_real_accounts: bool,
    /// Canned answers, by `METHOD path` without the query.
    canned: BTreeMap<String, (u16, Value)>,
    asked: Vec<Asked>,
    orders: Vec<Held>,
    halted: bool,
    /// Whether this Mac's login is admitted.
    admits: bool,
    /// The deployment's state, as its services report it.
    state: String,
    /// The paths of the streams open now.
    open: Vec<String>,
    closed: usize,
    /// The services its health judgement lists (`desk-shell`).
    services: Vec<Value>,
    /// The watcher's health answer through the forwarding route: `None`
    /// answers that the watcher does not answer.
    watcher_health: Option<Value>,
    /// Whether it serves `/v1/grants`, as a galata-markets from before the
    /// read does not.
    serves_grants: bool,
    /// Whether it lists a Derive account holding options.
    options: bool,
}

struct Shared {
    world: Mutex<World>,
    events: broadcast::Sender<(String, String)>,
}

/// A running stand-in. Dropping it stops it: nothing answers at its address.
pub struct StandIn {
    address: Address,
    shared: Arc<Shared>,
    server: JoinHandle<()>,
}

impl Drop for StandIn {
    fn drop(&mut self) {
        self.server.abort();
    }
}

impl StandIn {
    /// An environment named `environment` that trades no real account.
    pub async fn start(environment: &str) -> Self {
        Self::build(Some(environment), false).await
    }

    /// An environment that says its orders reach real accounts.
    pub async fn trading_real_accounts(environment: &str) -> Self {
        Self::build(Some(environment), true).await
    }

    /// A galata-markets that answers its health route and names no
    /// environment.
    pub async fn unnamed() -> Self {
        Self::build(None, false).await
    }

    async fn build(environment: Option<&str>, trades_real_accounts: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
        let port = listener.local_addr().expect("its address").port();
        let (events, _) = broadcast::channel(256);
        let shared = Arc::new(Shared {
            world: Mutex::new(World {
                environment: environment.map(str::to_string),
                trades_real_accounts,
                canned: BTreeMap::new(),
                asked: Vec::new(),
                orders: Vec::new(),
                halted: false,
                admits: true,
                state: "well".into(),
                open: Vec::new(),
                closed: 0,
                services: Vec::new(),
                watcher_health: Some(json!({"last_ok_ms": now_ms()})),
                serves_grants: true,
                options: false,
            }),
            events,
        });
        let app = Router::new().fallback(answer).with_state(shared.clone());
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Self {
            address: Address::on_this_mac(port),
            shared,
            server,
        }
    }

    pub fn address(&self) -> Address {
        self.address.clone()
    }

    /// The desk's client, at this environment.
    pub fn client(&self) -> Client {
        Client::new(self.address())
    }

    /// Answer `method path` (no query) with `status` and `body` from now on,
    /// in place of what the stand-in would say.
    pub fn answers(&self, method: &str, path: &str, status: u16, body: Value) {
        self.world()
            .canned
            .insert(format!("{method} {path}"), (status, body));
    }

    /// Refuse this Mac's login from now on: every route but the health
    /// routes answers that it is not admitted.
    pub fn refuses_the_login(&self) {
        self.world().admits = false;
    }

    /// List a Derive account holding a long call (delta 0.45) and a long
    /// put (delta −0.30), each with its underlying's mark.
    pub fn holds_options(&self) {
        self.world().options = true;
    }

    /// Answer as a galata-markets from before the grants read.
    pub fn serves_no_grants(&self) {
        self.world().serves_grants = false;
    }

    /// The services the health judgement lists: each `(service, state)`,
    /// such as `("exec:hyperliquid", "down")`.
    pub fn judges(&self, services: &[(&str, &str)]) {
        self.world().services = services
            .iter()
            .map(|(service, state)| json!({"service": service, "state": state}))
            .collect();
    }

    /// The watcher's health answer, or `None` for a watcher that does not
    /// answer.
    pub fn watcher_says(&self, health: Option<Value>) {
        self.world().watcher_health = health;
    }

    /// Say the deployment is `well`, `warning` or `down`.
    pub fn says_it_is(&self, state: &str) {
        self.world().state = state.to_string();
    }

    /// Halt, or resume, the shared account: its orders are refused.
    pub fn halt(&self, halted: bool) {
        self.world().halted = halted;
    }

    /// Everything asked so far, in order.
    pub fn asked(&self) -> Vec<Asked> {
        self.world().asked.clone()
    }

    /// The changes asked so far, in order.
    pub fn writes(&self) -> Vec<Asked> {
        self.asked().into_iter().filter(Asked::is_write).collect()
    }

    /// The paths of the live streams open now.
    pub fn open_streams(&self) -> Vec<String> {
        self.world().open.clone()
    }

    /// How many live streams were opened and have since closed.
    pub fn closed_streams(&self) -> usize {
        self.world().closed
    }

    /// Send one event on every open stream whose path starts with `stream`
    /// (`/v1/accounts/live`, `/v1/live`, `/v1/risk/live`,
    /// `/v1/watchlist/live`).
    pub fn send(&self, stream: &str, id: Option<u64>, event: Option<&str>, data: Value) {
        let mut text = String::new();
        if let Some(id) = id {
            text.push_str(&format!("id: {id}\n"));
        }
        if let Some(event) = event {
            text.push_str(&format!("event: {event}\n"));
        }
        text.push_str(&format!("data: {data}\n\n"));
        let _ = self.shared.events.send((stream.to_string(), text));
    }

    /// The status of the order placed under `id`, as the stand-in holds it.
    pub fn order_status(&self, id: &str) -> Option<String> {
        self.world()
            .orders
            .iter()
            .find(|o| o.id == id)
            .map(|o| o.status.clone())
    }

    /// Set an order's status, as the venue's word would: `filled`,
    /// `cancelled`, `rejected`.
    pub fn set_order_status(&self, id: &str, status: &str) {
        if let Some(order) = self.world().orders.iter_mut().find(|o| o.id == id) {
            order.status = status.to_string();
        }
    }

    fn world(&self) -> std::sync::MutexGuard<'_, World> {
        self.shared.world.lock().expect("the stand-in's state")
    }
}

/// Removes its stream from the open ones when the connection is dropped.
struct Open {
    shared: Arc<Shared>,
    path: String,
}

impl Drop for Open {
    fn drop(&mut self) {
        let mut world = self.shared.world.lock().expect("the stand-in's state");
        if let Some(at) = world.open.iter().position(|p| *p == self.path) {
            world.open.remove(at);
        }
        world.closed += 1;
    }
}

fn said(status: u16, body: Value) -> Response {
    (
        StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
        axum::Json(body),
    )
        .into_response()
}

fn refuse(status: u16, why: &str) -> Response {
    said(status, json!({ "error": why }))
}

async fn answer(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let method = request.method().clone();
    let full = request.uri().path_and_query().map_or_else(
        || request.uri().path().to_string(),
        |p| p.as_str().to_string(),
    );
    let path = request.uri().path().to_string();
    let query: BTreeMap<String, String> = request
        .uri()
        .query()
        .unwrap_or("")
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    let bytes = axum::body::to_bytes(request.into_body(), 1 << 20)
        .await
        .unwrap_or_default();
    let body: Option<Value> = serde_json::from_slice(&bytes).ok();

    {
        let mut world = shared.world.lock().expect("the stand-in's state");
        world.asked.push(Asked {
            method: method.to_string(),
            path: full.clone(),
            body: body.clone(),
        });
        if let Some((status, body)) = world.canned.get(&format!("{method} {path}")) {
            return said(*status, body.clone());
        }
    }

    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    if method == Method::GET && path.ends_with("/live") {
        return live(shared, &path, full);
    }
    let mut world = shared.world.lock().expect("the stand-in's state");
    match (method.as_str(), parts.as_slice()) {
        ("GET", ["health"]) => match &world.environment {
            Some(name) => said(
                200,
                json!({"service": "galata-markets", "environment": name,
                       "trades_real_accounts": world.trades_real_accounts}),
            ),
            // A galata-markets that states no environment.
            None => said(200, json!({"service": "galata-markets"})),
        },
        ("GET", ["v1", "health"]) => said(
            200,
            json!({"at_micros": 1, "state": world.state, "services": world.services}),
        ),
        ("GET", ["v1", "watcher", "health"]) if world.admits => match &world.watcher_health {
            Some(health) => said(200, health.clone()),
            None => refuse(502, "watcher not answering"),
        },
        _ if !world.admits => refuse(401, "this login is not admitted"),
        ("GET", ["v1", "grants"]) if world.serves_grants => said(
            200,
            json!({
                "client": "desk",
                "reads": {"markets": true, "accounts": true, "risk": true, "paper": true},
                "writes": {"watchlist": true, "strategies": true, "paper": true},
                "algos": {"switch": true},
                "execution": {"halt": true, "resume": false},
                "real_orders": if world.trades_real_accounts {
                    json!([{"venue": "hyperliquid", "alias": "acct"}])
                } else {
                    json!([])
                },
            }),
        ),
        ("GET", ["v1", "accounts"]) => {
            let mut listed = accounts();
            if world.options {
                listed["accounts"].as_array_mut().unwrap().push(json!({
                    "venue": "derive-xyz", "alias": "opts", "name": null, "paper": false,
                    "role": "sub_account", "kinds": {"margin": 100, "positions": 100}}));
            }
            said(200, listed)
        }
        ("GET", ["v1", "accounts", "derive-xyz", "opts", "now"]) => said(200, options_now()),
        ("GET", ["v1", "accounts", venue, alias, "now"]) => said(200, now(venue, alias)),
        ("GET", ["v1", "accounts", venue, alias, kind]) => {
            said(200, history(venue, alias, kind, &query))
        }
        ("GET", ["v1", "prices"]) => said(200, prices(&query)),
        ("GET", ["v1", "candles"]) => said(200, candles(&query)),
        ("GET", ["v1", "instruments"]) => said(200, instruments(&query)),
        ("GET", ["v1", "tape", "funding"]) => match tape_funding(&query) {
            Ok(answer) => said(200, answer),
            Err(why) => refuse(422, &why),
        },
        ("GET", ["v1", "venues"]) => said(
            200,
            json!({"venues": [{"venue": "hyperliquid", "dexes": ["main"],
                               "health": {"current": true}}]}),
        ),
        ("GET", ["v1", "watchlist"]) => said(200, json!({"entries": [watched("BTC", true)]})),
        ("POST", ["v1", "watchlist"]) => {
            let ticker = body
                .as_ref()
                .and_then(|b| b["ticker"].as_str())
                .unwrap_or("");
            match ticker {
                "" => refuse(422, "name a ticker"),
                "BTC" => said(
                    200,
                    json!({"entry": watched("BTC", true), "already_watched": true}),
                ),
                "DELISTED" => refuse(422, "DELISTED is not listed on hyperliquid"),
                other => said(201, json!({"entry": watched(other, false)})),
            }
        }
        ("DELETE", ["v1", "watchlist", _, _, name]) => match *name {
            "BTC" => refuse(409, "BTC is pinned by the deployment"),
            name => said(200, json!({"removed": name == "ETH"})),
        },
        ("GET", ["v1", "watchlist", "candidates", _]) => said(
            200,
            json!({"perpetuals": [{"dex": null, "ticker": "BTC", "active": true, "watched": true},
                                  {"dex": null, "ticker": "ETH", "active": true, "watched": false}],
                   "underlyings": []}),
        ),
        ("GET", ["v1", "risk"]) => said(
            200,
            json!({"position": 42, "measurement": {"schema": 1, "measured_at": 1,
                "var_99_usd": 10.0, "gross_usd": 450.0, "net_usd": 120.0,
                "limits": {"max_var_99_usd": {"state": "within", "figure": 10.0, "limit": 20.0}},
                "books": {"groups": [
                    {"name": "Main", "configured": ["hyperliquid/acct"], "accounts": ["hyperliquid/acct"],
                     "gross_usd": 300.0, "net_usd": 80.0, "var_alone_usd": 6.0, "share_pct": 60.0,
                     "vega": 0.0},
                    {"name": "Options", "configured": ["derive-xyz/*"], "accounts": [],
                     "gross_usd": 150.0, "net_usd": 40.0, "var_alone_usd": null, "share_pct": null}
                ], "unmeasured": []}}}),
        ),
        ("GET", ["v1", "risk", "paper", alias]) => match *alias {
            "p1" => said(
                200,
                json!({"position": 7, "measurement": {"schema": 1, "measured_at": 1,
                                                       "var_99_usd": 1.0}}),
            ),
            _ => refuse(404, "nothing measured"),
        },
        ("GET", ["v1", "strategies", venue, alias]) => said(200, strategies(venue, alias, &query)),
        ("GET", ["v1", "strategies", _, _, strategy]) => match *strategy {
            "s1" => said(
                200,
                json!({"strategy": "s1", "instruments": [
                    {"ticker": "BTC", "leg": "perp", "size": "0.05", "entry": "1001",
                     "mark": "1000.5", "unrealised": "-0.025"}]}),
            ),
            _ => refuse(404, "no strategy"),
        },
        ("GET", ["v1", "strategies", _, _, _, "fills"]) => said(
            200,
            json!({"strategy": "s1", "rows": [
                {"at_micros": 30, "ticker": "BTC", "side": "ask", "size": "0.05",
                 "price": "1010", "fee": "0.02", "closed_pnl": "0.45", "order_id": "a1-r1-2"},
                {"at_micros": 1, "ticker": "BTC", "side": "bid", "size": "1",
                 "order_id": "opening:BTC"}]}),
        ),
        ("GET", ["v1", "algos"]) => said(200, algos()),
        ("GET", ["v1", "algos", name, "activity"]) => match *name {
            "a1" => said(
                200,
                json!({"name": "a1", "epoch": 3, "periods": {
                    "24h": {"from_micros": 10, "fills": 2, "orders_placed": 3,
                            "orders_refused": 1, "counters": {"stops": 1}}}}),
            ),
            _ => refuse(404, "nothing"),
        },
        ("GET", ["v1", "algos", _, "changes"]) => said(
            200,
            json!({"changes": [{"action": "enable", "by": "desk", "at": 2,
                                "login": "owner@example.com"},
                               {"action": "create", "by": "operator", "at": 1}]}),
        ),
        ("POST", ["v1", "algos", name, verb]) => match (*name, *verb) {
            ("a1", "enable" | "resume") => said(200, json!({"changed": true})),
            ("a1", "disable" | "pause") => said(
                200,
                json!({"changed": true, "cancelled": 2, "unacknowledged": []}),
            ),
            _ => refuse(404, "no algo by that name"),
        },
        ("POST", ["v1", "paper", "accounts", alias, "reset"]) => match *alias {
            "p1" => said(200, json!({"epoch": 4})),
            _ => refuse(404, "no paper account by that name"),
        },
        ("GET", ["v1", "exec", "accounts"]) => said(200, exec_accounts(world.halted)),
        ("POST", ["v1", "exec", "hyperliquid", "acct", "halt"]) => {
            world.halted = true;
            said(200, json!({"halted": true, "by": "desk", "at": 1}))
        }
        (_, ["v1", "exec", venue, alias, "orders", rest @ ..]) => {
            orders(&mut world, &method, venue, alias, rest, &query, body)
        }
        _ => refuse(404, "the stand-in serves no such route"),
    }
}

/// A live stream: open until the reader drops it.
fn live(shared: Arc<Shared>, path: &str, full: String) -> Response {
    let events = shared.events.subscribe();
    shared
        .world
        .lock()
        .expect("the stand-in's state")
        .open
        .push(full.clone());
    let open = Open { shared, path: full };
    let prefix = path.to_string();
    let body = stream::unfold(
        (events, open, prefix, true),
        |(mut events, open, prefix, first)| async move {
            if first {
                // A comment, so the answer's headers and first bytes go out.
                let hello = Bytes::from_static(b": open\n\n");
                return Some((
                    Ok::<_, std::io::Error>(hello),
                    (events, open, prefix, false),
                ));
            }
            loop {
                match events.recv().await {
                    Ok((stream, text)) if prefix.starts_with(&stream) => {
                        return Some((Ok(Bytes::from(text)), (events, open, prefix, false)));
                    }
                    Ok(_) | Err(broadcast::error::RecvError::Lagged(_)) => {}
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        },
    );
    Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(body))
        .expect("a stream answer")
}

fn accounts() -> Value {
    json!({"stream_reached": true, "accounts": [
        {"venue": "hyperliquid", "alias": "acct", "name": null, "paper": false,
         "role": "master",
         "kinds": {"margin": 100, "positions": 100, "orders": 100, "fills": 90}},
        {"venue": "hyperliquid", "alias": "acct_s2", "name": null, "paper": false,
         "role": "sub_account",
         "kinds": {"margin": 100, "positions": 100, "orders": null, "fills": null}},
        {"venue": "paper", "alias": "p1", "name": null, "paper": true, "epoch": 3,
         "kinds": {"positions": 100}}]})
}

/// A Derive account's state: two option positions.
fn options_now() -> Value {
    let set = |rows: Vec<Value>| json!({"read_micros": 100, "source": "rest", "rows": rows});
    json!({"venue": "derive-xyz", "alias": "opts", "kinds": {
        "margin": set(vec![row("derive-xyz", "opts", None, 100, json!({
            "account_value": "5000", "margin_used": "100"}))]),
        "positions": set(vec![
            row("derive-xyz", "opts", Some("ETH-C"), 100, json!({
                "instrument_type": "option", "size": "2", "entry_price": "150",
                "mark": "160", "position_value": "320", "unrealised_pnl": "20",
                "delta": "0.45", "underlying_mark": "4050"})),
            row("derive-xyz", "opts", Some("BTC-P"), 100, json!({
                "instrument_type": "option", "size": "0.1", "entry_price": "950",
                "mark": "900", "position_value": "90", "unrealised_pnl": "-5",
                "delta": "-0.30", "underlying_mark": "101000"})),
        ]),
    }})
}

fn row(venue: &str, alias: &str, ticker: Option<&str>, at: i64, own: Value) -> Value {
    let mut row = json!({"venue": venue, "account": alias, "dex": null, "ticker": ticker,
                         "at_micros": at, "recv_micros": at + 1});
    for (k, v) in own.as_object().expect("a row's own columns") {
        row[k] = v.clone();
    }
    row
}

fn now(venue: &str, alias: &str) -> Value {
    let set = |rows: Vec<Value>| {
        json!({"read_micros": 100, "source": "stream",
                                         "position": 9, "rows": rows})
    };
    json!({"venue": venue, "alias": alias, "stream_reached": true,
    "absent": ["portfolio_margin"],
    "kinds": {
        "margin": set(vec![row(venue, alias, None, 100, json!({
            "account_value": "10000", "margin_used": "500",
            "maintenance_margin_used": "250", "withdrawable": "9500",
            "total_notional": "5000", "mode": "cross"}))]),
        "positions": set(vec![row(venue, alias, Some("BTC"), 100, json!({
            "size": "0.05", "entry_price": "99000", "mark": null,
            "position_value": "5000", "unrealised_pnl": "50",
            "liquidation_price": "60000", "leverage": "10"}))]),
        // The first account rests a limit order and a stop on its position.
        "orders": set(if alias == "acct" {
            vec![
                row(venue, alias, Some("BTC"), 100, json!({
                    "market": "BTC", "side": "bid", "order_id": "7001", "client_id": null,
                    "order_type": "Limit", "is_trigger": false, "size": "0.02",
                    "remaining": "0.02", "limit_price": "95000", "trigger_price": null,
                    "trigger_condition": null, "reduce_only": false,
                    "time_in_force": "Gtc", "status": "open", "placed_micros": 90})),
                row(venue, alias, Some("BTC"), 100, json!({
                    "market": "BTC", "side": "ask", "order_id": "7002", "client_id": null,
                    "order_type": "Stop Market", "is_trigger": true, "position_tpsl": true,
                    "size": "0.05", "remaining": "0.05", "limit_price": "89000",
                    "trigger_price": "90000", "trigger_condition": "Price below 90000",
                    "reduce_only": true, "time_in_force": null, "status": "open",
                    "placed_micros": 95})),
            ]
        } else {
            vec![]
        }),
        "balances": set(vec![row(venue, alias, None, 100, json!({
            "asset": "USDC", "total": "10000", "hold": "500"}))]),
    }})
}

fn history(venue: &str, alias: &str, kind: &str, query: &BTreeMap<String, String>) -> Value {
    let rows = match kind {
        "fills" => vec![row(
            venue,
            alias,
            Some("BTC"),
            80,
            json!({
                "side": "bid", "size": "0.05", "price": "99000", "fee": "0.4",
                "closed_pnl": "0", "order_id": "501", "trade_id": "t1",
                "placed_by": {"by": "client", "name": "desk", "number": 1}, "protective": false}),
        )],
        "funding_payments" => vec![row(
            venue,
            alias,
            Some("BTC"),
            85,
            json!({"usdc": "-0.12", "size": "0.05", "rate": "0.0000125", "samples": null}),
        )],
        // The second account has no order updates and no ledger updates.
        "order_updates" if alias == "acct" => vec![
            row(
                venue,
                alias,
                Some("BTC"),
                70,
                json!({
                    "side": "bid", "order_id": "501", "order_type": "limit", "size": "0.05",
                    "remaining": "0.05", "limit_price": "99000", "trigger_price": null,
                    "reduce_only": false, "status": "open"}),
            ),
            row(
                venue,
                alias,
                Some("BTC"),
                80,
                json!({
                    "side": "bid", "order_id": "501", "order_type": "limit", "size": "0.05",
                    "remaining": "0", "limit_price": "99000", "trigger_price": null,
                    "reduce_only": false, "status": "filled"}),
            ),
        ],
        "ledger_updates" if alias == "acct" => vec![
            row(
                venue,
                alias,
                None,
                30,
                json!({
                    "update_kind": "deposit", "effect_known": true, "effect_usdc": "1000",
                    "counterparty_kind": null, "counterparty": null, "token": null,
                    "amount": "1000", "fee": null, "direction": "in"}),
            ),
            // One whose effect on margin is not known.
            row(
                venue,
                alias,
                None,
                60,
                json!({
                    "update_kind": "send", "effect_known": false, "effect_usdc": null,
                    "counterparty_kind": "fingerprint", "counterparty": "fp-1",
                    "token": "TKNA", "amount": "5", "fee": "0.01", "direction": null}),
            ),
        ],
        // Value and PnL since the account's start, and one point of a
        // window that restarts, stating the same moment.
        "pnl_history" => {
            let point = |window: &str, at: i64, value: &str, pnl: &str| {
                row(
                    venue,
                    alias,
                    None,
                    at,
                    json!({
                    "window": window, "account_value": value, "pnl": pnl,
                    "initial_margin": null, "maintenance_margin": null}),
                )
            };
            if alias == "acct" {
                vec![
                    point("allTime", 10, "9000", "100"),
                    point("allTime", 50, "9500", "600"),
                    point("day", 50, "9500", "500"),
                    point("allTime", 90, "10000", "1100"),
                ]
            } else {
                vec![
                    point("allTime", 20, "9800", "-200"),
                    point("allTime", 90, "10000", "0"),
                ]
            }
        }
        _ => vec![],
    };
    // Only the rows inside the window asked for, as galata-markets answers.
    let bound = |name: &str| query.get(name).and_then(|v| v.parse::<i64>().ok());
    let rows: Vec<Value> = rows
        .into_iter()
        .filter(|r| {
            let at = r["at_micros"].as_i64().unwrap_or_default();
            bound("from").is_none_or(|from| at >= from) && bound("to").is_none_or(|to| at < to)
        })
        .collect();
    json!({"venue": venue, "alias": alias, "kind": kind, "from": 0, "to": 100,
           "bound_micros": 90, "position": 9, "rows": rows})
}

fn prices(query: &BTreeMap<String, String>) -> Value {
    let (mut prices, mut absent) = (serde_json::Map::new(), Vec::new());
    for ticker in query.get("tickers").map_or("", String::as_str).split(',') {
        let value = match ticker {
            "BTC" => "100000",
            "ETH" => "4000",
            "" => continue,
            other => {
                absent.push(other.to_string());
                continue;
            }
        };
        let timed = json!({"value": value, "at_micros": 99});
        prices.insert(
            ticker.to_string(),
            json!({"price": timed, "mid": timed, "mark": timed,
                   "book": {"bid": value, "bid_size": "1", "ask": value, "ask_size": "1",
                            "at_micros": 99},
                   "index": null, "open_interest": "1000"}),
        );
    }
    json!({"venue": query.get("venue"), "since": null, "prices": prices, "absent": absent})
}

fn candles(query: &BTreeMap<String, String>) -> Value {
    let from: i64 = query.get("from").and_then(|f| f.parse().ok()).unwrap_or(0);
    let bar = |start: i64, open: &str, close: &str, last: bool| {
        json!({"venue": query.get("venue"), "ticker": query.get("ticker"),
               "start_micros": start, "period": query.get("period"),
               "open": open, "high": "101000", "low": "99000", "close": close,
               "volume": "12.5", "complete": !last, "gap": false, "is_final": !last})
    };
    json!({"venue": query.get("venue"), "ticker": query.get("ticker"),
           "period": query.get("period"), "bound": 9, "unsourced": [],
           "bars": [bar(from, "100000", "100500", false),
                    bar(from + 60_000_000, "100500", "100250", true)]})
}

/// Where the stand-in's funding tape begins: 2026-11-25 00:00 UTC. It
/// holds BTC's funding from then on, and none for any other instrument, as
/// galata-markets' tape holds it: many updates an hour, with no venue time,
/// only when each was received, a minute apart. Each update of an hour
/// states that hour's [`funding_tape_rate`].
pub const FUNDING_TAPE_STARTS_MICROS: i64 = 1_795_564_800_000_000;

/// The rate the stand-in's funding tape states for BTC at an hour, counted
/// from where the tape begins: every sixth hour shorts pay.
pub fn funding_tape_rate(hour: i64) -> &'static str {
    if hour % 6 == 5 { "-0.00002" } else { "0.00001" }
}

/// `/v1/tape/funding` as JSON, with galata-markets' own refusals.
fn tape_funding(query: &BTreeMap<String, String>) -> Result<Value, String> {
    const HOUR: i64 = 3_600_000_000;
    if query.get("format").map(String::as_str) != Some("json") {
        return Err("the stand-in serves the tape as JSON only".into());
    }
    let number = |name: &str| {
        query
            .get(name)
            .and_then(|n| n.parse::<i64>().ok())
            .ok_or_else(|| format!("name {name}, in microseconds"))
    };
    let (from, to) = (number("from")?, number("to")?);
    if to <= from {
        return Err(format!(
            "the window [{from}, {to}) runs backwards or is empty"
        ));
    }
    if to - from > 31 * 24 * HOUR {
        return Err(
            "the window is longer than the 31-day limit for funding; ask again in parts".into(),
        );
    }
    const UPDATES: i64 = 60;
    const MINUTE: i64 = 60_000_000;
    let every = match query.get("every") {
        None => None,
        Some(every) => match every.parse::<i64>() {
            Ok(every) if every > 0 => Some(every),
            _ => {
                return Err(format!(
                    "every={every} is not a span; give a positive count of microseconds"
                ));
            }
        },
    };
    let (venue, ticker) = (query.get("venue"), query.get("ticker"));
    let mut rows: Vec<(i64, Value)> = Vec::new();
    // As galata-markets names them: a market on a dex by its own name
    // (`CL`), never under the dex (`xyz:CL`), which answers no rows.
    if matches!(ticker.map(String::as_str), Some("BTC" | "CL")) {
        let first =
            (from.max(FUNDING_TAPE_STARTS_MICROS) - FUNDING_TAPE_STARTS_MICROS).div_euclid(HOUR);
        for hour in first.. {
            let at = FUNDING_TAPE_STARTS_MICROS + hour * HOUR;
            if at >= to {
                break;
            }
            for update in 0..UPDATES {
                let received = at + update * MINUTE;
                if received < from || received >= to {
                    continue;
                }
                let rate = funding_tape_rate(hour);
                rows.push((
                    received,
                    json!({
                    "venue": venue, "ticker": ticker, "at_micros": null,
                    "recv_micros": received, "rate": rate, "next_micros": null,
                    "premium": "0.0001"}),
                ));
            }
        }
    }
    // galata-markets' reduction: the newest row of each span.
    if let Some(every) = every {
        let mut newest: BTreeMap<i64, Value> = BTreeMap::new();
        for (received, row) in rows {
            newest.insert(received.div_euclid(every), row);
        }
        rows = newest.into_iter().collect();
    }
    let rows: Vec<Value> = rows.into_iter().map(|(_, row)| row).collect();
    Ok(
        json!({"kind": "funding", "venue": venue, "ticker": ticker, "from": from, "to": to,
              "bound": 9, "rows": rows}),
    )
}

fn instruments(query: &BTreeMap<String, String>) -> Value {
    let venue = query.get("venue").map_or("hyperliquid", String::as_str);
    let one = |ticker: &str, tick: &str| {
        json!({"venue": venue, "ticker": ticker, "datasets": ["candles", "quotes"],
               "reference": {"tick_size": tick, "lot_size": "0.001", "min_size": "0.001",
                             "contract_type": "perp", "base": ticker, "quote": "USDC",
                             "hours": "24/7", "active": true, "price_figures": 5,
                             "min_notional": "10", "max_leverage": 40}})
    };
    // BTC is stated as crypto; ETH states no class (`redesign-desk-markets`).
    let mut btc = one("BTC", "1");
    btc["reference"]["asset_class"] = "crypto".into();
    btc["reference"]["asset_class_source"] = "venue".into();
    json!([btc, one("ETH", "0.1")])
}

fn watched(ticker: &str, pinned: bool) -> Value {
    json!({"key": format!("hyperliquid.main.{ticker}"), "venue": "hyperliquid", "dex": null,
           "ticker": ticker, "venue_name": ticker, "kind": "perpetual", "pinned": pinned})
}

fn strategies(venue: &str, alias: &str, query: &BTreeMap<String, String>) -> Value {
    let period = query.get("period").map_or("all", String::as_str);
    json!({"venue": venue, "alias": alias, "period": period,
           "epoch": if venue == "paper" { json!(3) } else { json!(null) },
           "total_includes_unrealised": period == "all",
           "strategies": [
               {"strategy": "s1", "realised": "12.5", "unrealised": "-0.25", "fees": "0.4",
                "funding": "-0.1", "total": "11.75", "stale": false}]})
}

fn algos() -> Value {
    json!({"algos": [
        {"name": "a1", "strategy": "s1", "venue": "paper", "alias": "p1", "enabled": true,
         "paused": false, "changed_by": "desk", "changed_at": 5, "scope": [], "limits": null,
         "status": {"freshness": "fresh", "follows": "yes", "written_at_micros": 9,
                    "run": "r1", "phase": "running", "enabled": true, "paused": false,
                    "starts": [{"at_micros": 1, "outcome": "started"}],
                    "checks": [{"client_order_id": "a1-r1-4", "cloid": "0x0001",
                                "check": "cancel_unconfirmed", "since_micros": 7}]}},
        {"name": "a2", "strategy": "s2", "venue": "hyperliquid", "alias": "acct_s2",
         "enabled": false, "changed_by": "operator", "changed_at": 4,
         "status": {"freshness": "never", "follows": "unknown", "starts": []}}]})
}

fn exec_accounts(halted: bool) -> Value {
    json!({"client": "desk", "accounts": [
        {"venue": "hyperliquid", "alias": "acct", "kind": "shared", "named": true,
         "halted": halted,
         "guard": {"checked_ms": 9_000, "last_cancelled": {"at_ms": 8_000, "orders": 2}},
         "limits": {"order_usd": "1000", "instrument_usd": "5000", "price_band_pct": "5",
                    "orders_per_minute": 60, "missing": []}},
        {"venue": "hyperliquid", "alias": "acct_s2", "kind": "algo", "named": false,
         "halted": false}]})
}

fn protective(order: &Held) -> bool {
    matches!(
        order.body["type"].as_str(),
        Some("take_profit" | "stop_loss")
    )
}

fn resting(order: &Held) -> bool {
    matches!(order.status.as_str(), "open" | "waiting")
}

fn outcome(order: &Held) -> Value {
    let kind = order.body["type"].as_str().unwrap_or("limit");
    json!({"client": "desk", "client_order_id": order.id,
           "cloid": format!("0x{:0>32}", order.id.len()), "status": order.status,
           "type": kind, "order_id": "501", "coin": order.body["ticker"],
           // As the window states it; a trigger closes the long the stand-in holds.
           "side": match order.body["side"].as_str() {
               Some("buy" | "bid") => "bid",
               _ => "ask",
           },
           "size": order.body["size"],
           "price": if kind == "limit" { order.body["price"].clone() }
                    else { order.body["trigger_price"].clone() },
           "trigger_price": order.body["trigger_price"],
           "remaining": order.body["size"],
           "reduce_only": order.body["reduce_only"].as_bool().unwrap_or(kind != "limit"),
           "filled": "0", "average_price": null, "cancelled_by": null,
           "cancel_reason": null, "refused_by": null, "reason": null,
           "last_refusal": null, "updated_ms": 14})
}

/// The execution routes of one account: `rest` is what follows `orders`.
fn orders(
    world: &mut World,
    method: &Method,
    venue: &str,
    alias: &str,
    rest: &[&str],
    query: &BTreeMap<String, String>,
    body: Option<Value>,
) -> Response {
    if alias != "acct" {
        return refuse(403, "the desk is not named on that account");
    }
    let here = |o: &Held| o.venue == venue && o.alias == alias;
    match (method.as_str(), rest) {
        ("POST", []) => {
            let Some(body) = body else {
                return refuse(422, "an order is JSON");
            };
            let Some(id) = body["client_order_id"].as_str().map(str::to_string) else {
                return refuse(422, "an order names its `client_order_id`");
            };
            if let Some(first) = world.orders.iter().find(|o| here(o) && o.id == id) {
                return said(
                    202,
                    json!({"cloid": id, "stored": true, "repeat": true, "status": first.status}),
                );
            }
            if world.halted {
                return refuse(409, "halted: hyperliquid/acct is halted");
            }
            let trigger = matches!(body["type"].as_str(), Some("take_profit" | "stop_loss"));
            world.orders.push(Held {
                venue: venue.to_string(),
                alias: alias.to_string(),
                id: id.clone(),
                status: if trigger { "waiting" } else { "open" }.to_string(),
                body,
            });
            said(202, json!({"cloid": id, "stored": true, "repeat": false}))
        }
        ("GET", []) => {
            let listed: Vec<Value> = world
                .orders
                .iter()
                .filter(|o| here(o) && resting(o))
                .map(|o| {
                    let all = outcome(o);
                    json!({"client": "desk", "client_order_id": o.id, "cloid": all["cloid"],
                           "order_id": all["order_id"], "coin": all["coin"],
                           "side": all["side"], "remaining": all["remaining"],
                           "price": all["price"], "type": all["type"],
                           "trigger_price": all["trigger_price"]})
                })
                .collect();
            said(
                200,
                json!({"venue": venue, "alias": alias, "as_of_ms": 20, "orders": listed}),
            )
        }
        ("DELETE", []) => {
            let include = query.get("protective").is_some_and(|p| p == "true");
            let mut left = 0;
            for order in world.orders.iter_mut().filter(|o| here(o) && resting(o)) {
                if protective(order) && !include {
                    left += 1;
                } else {
                    order.status = "cancelled".into();
                }
            }
            said(
                202,
                json!({"cloid": null, "stored": true, "repeat": false,
                       "protective_included": include, "protective_left": left}),
            )
        }
        (verb, [id]) => {
            let halted = world.halted;
            let Some(order) = world.orders.iter_mut().find(|o| here(o) && o.id == *id) else {
                return refuse(404, "no order of the desk's by that id");
            };
            match verb {
                "GET" => said(200, outcome(order)),
                "DELETE" => {
                    if !resting(order) {
                        return refuse(409, &format!("the order is {}", order.status));
                    }
                    order.status = "cancelled".into();
                    said(202, json!({"cloid": id, "stored": true, "repeat": false}))
                }
                "PATCH" => {
                    if halted {
                        return refuse(409, "halted: hyperliquid/acct is halted");
                    }
                    if !resting(order) {
                        return refuse(409, &format!("the order is {}", order.status));
                    }
                    let change = body.unwrap_or_default();
                    let price = if protective(order) {
                        "trigger_price"
                    } else {
                        "price"
                    };
                    if let Some(new) = change["price"].as_str() {
                        order.body[price] = json!(new);
                    }
                    if let Some(new) = change["size"].as_str() {
                        if protective(order) {
                            return refuse(422, "it covers the whole position: no `size`");
                        }
                        order.body["size"] = json!(new);
                    }
                    said(202, json!({"cloid": id, "stored": true, "repeat": false}))
                }
                _ => refuse(405, "not a method of an order"),
            }
        }
        _ => refuse(404, "the stand-in serves no such route"),
    }
}

/// This machine's clock, in milliseconds.
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
