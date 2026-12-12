//! From galata-controlroom, with its assertions as they were; what changed
//! is that the desk sends no token (`merge-controlroom-into-desk`, task 4.1).
//!
//! The client against a stand-in galata-markets that answers as the real one
//! documents: recorded shapes, synthetic figures, the placeholder names `a1`,
//! `s1` and `p1`.

use std::sync::{Arc, Mutex};

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use galata_desk_core::algos::state::{State as AlgoState, state_of};
use galata_desk_core::markets::Address;
use galata_desk_core::markets::{Client, MarketsError, Switch};
use serde_json::{Value, json};

#[derive(Clone, Default)]
struct Seen {
    writes: Arc<Mutex<Vec<String>>>,
}

/// The desk is admitted by its login, which the stand-in takes as given: a
/// request that carries a token is refused, since the desk holds none.
fn authorised(headers: &HeaderMap) -> bool {
    headers.get("authorization").is_none()
}

fn refuse(status: StatusCode, why: &str) -> (StatusCode, Json<Value>) {
    (status, Json(json!({ "error": why })))
}

async fn algos(headers: HeaderMap) -> (StatusCode, Json<Value>) {
    if !authorised(&headers) {
        return refuse(StatusCode::UNAUTHORIZED, "unknown token");
    }
    (
        StatusCode::OK,
        Json(json!({"algos": [
            {"name": "a1", "strategy": "s1", "venue": "paper", "alias": "p1",
             "account": "paper/p1", "number": 1, "limits": null, "scope": [],
             "enabled": true, "paused": false, "changed_by": "controlboard", "changed_at": 5,
             "status": {"freshness": "fresh", "follows": "yes", "written_at_micros": 9,
                        "run": "r1", "phase": "running", "enabled": true, "paused": false,
                        "last_market_micros": 8,
                        "last_order": {"client_order_id": "a1-r1-1", "status": "accepted"},
                        "last_failure": null,
                        "starts": [{"at_micros": 1, "outcome": "started"}]}},
            // A runner built before pauses: its status states none.
            {"name": "a2", "strategy": "s2", "venue": "paper", "alias": "p2",
             "enabled": true, "changed_by": "operator", "changed_at": 4,
             "status": {"freshness": "fresh", "follows": "yes", "written_at_micros": 9,
                        "run": "r7", "phase": "running", "enabled": true, "paused": null,
                        "last_market_micros": null, "last_order": null,
                        "last_failure": null, "starts": []}},
            // Never started.
            {"name": "a3", "strategy": "s3", "venue": "hyperliquid", "alias": "acct",
             "enabled": true, "paused": false, "changed_by": "operator", "changed_at": 3,
             "status": {"freshness": "never", "follows": "unknown", "starts": []}},
            // A galata-markets from before status: a record alone.
            {"name": "a4", "strategy": "s4", "venue": "paper", "alias": "p4",
             "enabled": false, "changed_by": "operator", "changed_at": 2}
        ]})),
    )
}

async fn strategies(
    Path((venue, alias)): Path<(String, String)>,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> Json<Value> {
    let period = q.get("period").cloned().unwrap_or_else(|| "all".into());
    Json(json!({
        "venue": venue, "alias": alias,
        "epoch": q.get("epoch").and_then(|e| e.parse::<u32>().ok()).unwrap_or(3),
        "period": period, "total_includes_unrealised": period == "all",
        "strategies": [
            {"strategy": "other", "realised": "9", "unrealised": "9", "fees": "9",
             "funding": "9", "total": "9", "stale": false},
            {"strategy": "s1", "realised": "12.5", "unrealised": if period == "all" { json!("-0.25") } else { json!(null) },
             "fees": "0.4", "funding": "-0.1", "total": "11.75", "stale": false}
        ]
    }))
}

async fn fills() -> Json<Value> {
    Json(json!({"strategy": "s1", "rows": [
        {"at_micros": 30, "ticker": "BTC", "side": "ask", "size": "0.05", "price": "1010",
         "fee": "0.02", "closed_pnl": "0.45", "order_id": "a1-r1-2"},
        {"at_micros": 20, "ticker": "BTC", "side": "bid", "size": "0.05", "price": "1001",
         "fee": "0.02", "order_id": "a1-r1-1"},
        {"at_micros": 1, "ticker": "BTC", "side": "bid", "size": "1", "order_id": "opening:BTC"}
    ]}))
}

async fn holdings(
    Path((_, _, strategy)): Path<(String, String, String)>,
) -> (StatusCode, Json<Value>) {
    if strategy != "s1" {
        return refuse(StatusCode::NOT_FOUND, "no strategy");
    }
    (
        StatusCode::OK,
        Json(json!({"strategy": "s1", "instruments": [
            {"ticker": "BTC", "leg": "perp", "size": "0.05", "entry": "1001", "mark": "1000.5",
             "unrealised": "-0.025"}]})),
    )
}

async fn activity(Path(name): Path<String>) -> (StatusCode, Json<Value>) {
    if name != "a1" {
        return refuse(StatusCode::NOT_FOUND, "nothing");
    }
    let known = json!({"from_micros": 10, "fills": 2, "orders_placed": 3, "orders_refused": 1,
                       "counters": {"stops": 1}});
    let unknown = json!({"from_micros": 1, "fills": 2, "orders_placed": null,
                         "orders_refused": null, "counters": {"stops": null},
                         "counted_from_micros": 10});
    (
        StatusCode::OK,
        Json(
            json!({"name": "a1", "account": "paper/p1", "strategy": "s1", "epoch": 3,
                    "as_of_micros": 99,
                    "periods": {"24h": known, "7d": known, "30d": unknown, "epoch": unknown}}),
        ),
    )
}

async fn changes() -> Json<Value> {
    Json(json!({"name": "a1", "changes": [
        {"name": "a1", "action": "create", "by": "operator", "at": 1, "before": null, "after": {}},
        {"name": "a1", "action": "enable", "by": "controlboard", "at": 2},
        {"name": "a1", "action": "pause", "by": "controlboard", "at": 3, "cancelled": 2,
         "unacknowledged": []}
    ]}))
}

async fn switch(
    State(seen): State<Seen>,
    Path((name, verb)): Path<(String, String)>,
) -> (StatusCode, Json<Value>) {
    seen.writes.lock().unwrap().push(format!("{name}/{verb}"));
    match (name.as_str(), verb.as_str()) {
        ("a1", "disable") => (
            StatusCode::OK,
            Json(json!({"name": "a1", "enabled": false, "cancelled": 2,
                        "unacknowledged": ["a1-r1-9"]})),
        ),
        ("a1", "pause") => (
            StatusCode::OK,
            Json(
                json!({"name": "a1", "paused": true, "changed": true, "cancelled": 1,
                        "unacknowledged": []}),
            ),
        ),
        ("a1", "resume") => (
            StatusCode::OK,
            Json(json!({"name": "a1", "paused": false, "changed": false,
                        "note": "a1 is already not paused; nothing changed"})),
        ),
        ("a3", "enable") => refuse(
            StatusCode::CONFLICT,
            "a3 trades a real account and states no order_usd limit",
        ),
        _ => refuse(StatusCode::NOT_FOUND, "nothing"),
    }
}

async fn reset(Path(alias): Path<String>, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    if alias == "p1" {
        return refuse(
            StatusCode::CONFLICT,
            "algo a1 trades paper/p1 and is enabled: disable it first, then reset",
        );
    }
    (
        StatusCode::ACCEPTED,
        Json(
            json!({"venue": "paper", "alias": alias, "cash": body["cash"], "epoch": 4,
                    "status": "submitted"}),
        ),
    )
}

async fn stand_in() -> (Client, Seen, Address) {
    let seen = Seen::default();
    let app = Router::new()
        .route("/v1/algos", get(algos))
        .route("/v1/algos/{name}/activity", get(activity))
        .route("/v1/algos/{name}/changes", get(changes))
        .route("/v1/algos/{name}/{verb}", post(switch))
        .route("/v1/strategies/{venue}/{alias}", get(strategies))
        .route("/v1/strategies/{venue}/{alias}/{strategy}", get(holdings))
        .route(
            "/v1/strategies/{venue}/{alias}/{strategy}/fills",
            get(fills),
        )
        .route("/v1/paper/accounts/{alias}/reset", post(reset))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = Address::on_this_mac(listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (Client::new(address.clone()), seen, address)
}

#[tokio::test]
async fn the_algos_are_read_with_their_status_whatever_the_runner_or_service_is() {
    let (client, _, _) = stand_in().await;
    let algos = client.algos().await.unwrap();
    assert_eq!(algos.len(), 4);
    let a1 = &algos[0];
    assert_eq!(a1.account(), "paper/p1");
    assert_eq!(state_of(a1), AlgoState::Running);
    let status = a1.status.as_ref().unwrap();
    assert_eq!(
        status.last_order.as_ref().unwrap().status.as_deref(),
        Some("accepted")
    );
    assert_eq!(status.starts[0].outcome.as_deref(), Some("started"));
    // A status without the new runner's fields, and a record with no status.
    assert_eq!(algos[1].status.as_ref().unwrap().paused, None);
    assert!(!algos[1].paused, "a record without `paused` reads unpaused");
    assert_eq!(state_of(&algos[1]), AlgoState::Running);
    assert_eq!(state_of(&algos[2]), AlgoState::NotReporting);
    assert!(algos[3].status.is_none());
    assert_eq!(state_of(&algos[3]), AlgoState::Disabled);
}

#[tokio::test]
async fn an_algos_figures_fills_holdings_activity_and_changes_are_read() {
    let (client, _, _) = stand_in().await;
    let algos = client.algos().await.unwrap();
    let a1 = &algos[0];

    let all = client.figures(a1, "all", None).await.unwrap();
    assert_eq!(all.epoch, Some(3));
    assert!(all.total_includes_unrealised);
    let figures = all.figures.unwrap();
    assert_eq!(
        figures.total.as_deref(),
        Some("11.75"),
        "its own strategy's row"
    );
    assert_eq!(figures.unrealised.as_deref(), Some("-0.25"));
    let day = client.figures(a1, "24h", None).await.unwrap();
    assert!(!day.total_includes_unrealised);
    assert_eq!(day.figures.unwrap().unrealised, None);
    assert_eq!(
        client.figures(a1, "all", Some(2)).await.unwrap().epoch,
        Some(2)
    );
    // A strategy that has traded nothing has no figures, and holds nothing.
    assert_eq!(
        client
            .figures(&algos[1], "all", None)
            .await
            .unwrap()
            .figures,
        None
    );
    assert!(client.holdings(&algos[1]).await.unwrap().is_empty());

    let fills = client.fills(a1, None).await.unwrap();
    assert_eq!(fills.len(), 2, "an opening holding is no trade");
    assert_eq!(fills[0].at_micros, Some(30), "newest first");
    assert_eq!(fills[0].closed_pnl.as_deref(), Some("0.45"));
    assert_eq!(client.holdings(a1).await.unwrap()[0].ticker, "BTC");

    let activity = client.activity("a1", None).await.unwrap().unwrap();
    assert_eq!(activity.epoch, Some(3));
    let day = &activity.periods["24h"];
    assert_eq!(
        (day.fills, day.orders_placed, day.orders_refused),
        (Some(2), Some(3), Some(1))
    );
    assert_eq!(day.counters["stops"], Some(1));
    let month = &activity.periods["30d"];
    assert_eq!(month.orders_placed, None, "unknown, never zero");
    assert_eq!(month.counters["stops"], None);
    assert_eq!(month.counted_from_micros, Some(10));
    assert_eq!(month.fills, Some(2));
    // A galata-markets that keeps no activity yet.
    assert_eq!(client.activity("a2", None).await.unwrap(), None);

    let changes = client.changes("a1").await.unwrap();
    assert_eq!(changes[0].action, "pause", "newest first");
    assert_eq!(changes[0].cancelled, Some(2));
    assert_eq!(changes[2].action, "create");
}

#[tokio::test]
async fn a_switch_is_sent_once_and_its_answer_or_refusal_is_read() {
    let (client, seen, _) = stand_in().await;
    let disabled = client.switch("a1", Switch::Disable).await.unwrap();
    assert_eq!(disabled.cancelled, Some(2));
    assert_eq!(disabled.unacknowledged, vec!["a1-r1-9"]);
    assert!(disabled.changed);
    let paused = client.switch("a1", Switch::Pause).await.unwrap();
    assert_eq!((paused.changed, paused.cancelled), (true, Some(1)));
    assert!(!client.switch("a1", Switch::Resume).await.unwrap().changed);
    // A refusal is the reason galata-markets gave.
    assert_eq!(
        client.switch("a3", Switch::Enable).await,
        Err(MarketsError::Refused(
            "a3 trades a real account and states no order_usd limit".into()
        ))
    );
    assert_eq!(
        *seen.writes.lock().unwrap(),
        ["a1/disable", "a1/pause", "a1/resume", "a3/enable"],
        "each sent once"
    );

    assert_eq!(client.reset("p2", "100000").await.unwrap().epoch, 4);
    match client.reset("p1", "100000").await {
        Err(MarketsError::Refused(why)) => assert!(why.contains("disable it first"), "{why}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_refused_login_and_no_answer_are_told_apart_and_carry_no_address() {
    let (_, seen, _) = stand_in().await;
    // A galata-markets that does not admit this login.
    let refusing = Router::new().fallback(|| async { refuse(StatusCode::UNAUTHORIZED, "unknown") });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let wrong = Client::new(Address::on_this_mac(listener.local_addr().unwrap().port()));
    tokio::spawn(async move { axum::serve(listener, refusing).await.unwrap() });
    assert_eq!(wrong.algos().await, Err(MarketsError::NotAdmitted));

    // Nothing listens here.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let gone = Address::on_this_mac(listener.local_addr().unwrap().port());
    drop(listener);
    let client = Client::new(gone);
    let read = client.algos().await.unwrap_err();
    assert_eq!(read, MarketsError::Unreachable);
    // A write that is not answered may or may not have gone through.
    let write = client.switch("a1", Switch::Disable).await.unwrap_err();
    assert_eq!(write, MarketsError::Unanswered);
    assert!(write.to_string().contains("may or may not"));
    for error in [read.to_string(), write.to_string()] {
        assert!(!error.contains("127.0.0.1"), "{error}");
    }
    assert!(seen.writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_read_that_fails_keeps_the_last_figures_and_says_why() {
    use galata_desk_core::algos::feed::{Chosen, Snapshot, read};
    let (client, _, _) = stand_in().await;
    let chosen = Chosen {
        name: Some("a1".into()),
        epoch: None,
    };
    let first = read(&client, &chosen, &Snapshot::default()).await;
    assert!(first.asked && first.problem.is_none());
    assert_eq!(first.algos.len(), 4);
    let detail = first.detail.as_ref().unwrap();
    assert_eq!(detail.figures.len(), 4);
    assert_eq!(detail.fills.len(), 2);
    assert!(first.reached_ms.is_some());

    // galata-markets stops answering: what was read stays, with the reason.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let gone = Address::on_this_mac(listener.local_addr().unwrap().port());
    drop(listener);
    let away = Client::new(gone);
    let stale = read(&away, &chosen, &first).await;
    assert_eq!(stale.problem, Some(MarketsError::Unreachable));
    assert_eq!(stale.algos, first.algos);
    assert_eq!(stale.detail, first.detail);
    assert_eq!(stale.reached_ms, first.reached_ms, "not reached again");

    // It answers again: the problem clears.
    let back = read(&client, &chosen, &stale).await;
    assert!(back.problem.is_none());

    // An earlier epoch is read whole, with no rolling period.
    let earlier = Chosen {
        name: Some("a1".into()),
        epoch: Some(2),
    };
    let then = read(&client, &earlier, &back).await;
    let detail = then.detail.unwrap();
    assert_eq!(detail.asked_epoch, Some(2));
    assert_eq!(detail.figures[3].epoch, Some(2));
    assert_eq!(detail.figures[0].figures, None);
}

/// `add-algo-params`: an algo's scope classes, limits and params as served,
/// and the two writes that change them.
#[derive(Clone, Default)]
struct Tuned {
    bodies: Arc<Mutex<Vec<(String, Value)>>>,
}

async fn tuned_algos() -> Json<Value> {
    Json(json!({"algos": [
        {"name": "a1", "strategy": "s1", "venue": "paper", "alias": "p1",
         "enabled": true, "paused": false, "changed_by": "controlboard", "changed_at": 5,
         "scope": [{"venue": "hyperliquid", "ticker": "BTC", "class": "crypto"},
                   {"venue": "hyperliquid", "ticker": "xyz:GOLD", "dex": "xyz",
                    "class": "commodities"}],
         "limits": {"order_usd": "100", "instrument_usd": "500", "gross_usd": "2000",
                    "classes": {"commodities": {"instrument_usd": "300"}}},
         "params": {"budget": {"commodities": "120"}},
         "status": {"freshness": "fresh", "follows": "yes", "phase": "running",
                    "enabled": true, "paused": false, "starts": [],
                    "params": {
                        "reported": "yes",
                        "declared": [
                            {"name": "budget", "kind": "usd", "default": "200", "min": "50",
                             "max": "400", "unit": "$", "group": "Sizing", "help": "h",
                             "per": "class", "applies": "live", "riskier": "higher"},
                            {"name": "widen", "kind": "decimal", "default": "0",
                             "applies": "at_start", "riskier": "neither"}
                        ],
                        "in_use": {"budget": {"commodities": "120", "crypto": "200"},
                                   "widen": "0"},
                        "unfit": [{"name": "levels", "reason": "no longer declared"}]
                    }}},
        // A runner built before params.
        {"name": "a2", "strategy": "s2", "venue": "paper", "alias": "p2",
         "enabled": true, "changed_by": "operator", "changed_at": 4,
         "status": {"freshness": "fresh", "follows": "yes", "phase": "running", "starts": [],
                    "params": {"reported": "predates", "declared": null, "in_use": null,
                               "unfit": []}}},
        // Never started.
        {"name": "a3", "strategy": "s3", "venue": "paper", "alias": "p3",
         "enabled": false, "changed_by": "operator", "changed_at": 3,
         "status": {"freshness": "never", "follows": "unknown", "starts": [],
                    "params": {"reported": "never", "declared": null, "in_use": null,
                               "unfit": []}}}
    ]}))
}

async fn tuned_write(
    State(seen): State<Tuned>,
    Path((name, what)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    seen.bodies
        .lock()
        .unwrap()
        .push((format!("{name}/{what}"), body.clone()));
    match (name.as_str(), what.as_str()) {
        ("a1", "params") => (
            StatusCode::OK,
            Json(json!({"name": "a1", "changed": true,
                        "params": {"budget": {"commodities": "100"}}})),
        ),
        ("a1", "limits") => (
            StatusCode::OK,
            Json(
                json!({"name": "a1", "changed": true, "limits": body, "cancelled": 1,
                        "unacknowledged": []}),
            ),
        ),
        _ => refuse(
            StatusCode::CONFLICT,
            "a3 has never reported its params: start its runner",
        ),
    }
}

#[tokio::test]
async fn an_algos_classes_limits_and_params_are_read_and_changed_once() {
    use axum::routing::put;
    use galata_desk_core::tuning::Limits;
    let seen = Tuned::default();
    let app = Router::new()
        .route("/v1/algos", get(tuned_algos))
        .route("/v1/algos/{name}/{what}", put(tuned_write))
        .with_state(seen.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = Address::on_this_mac(listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let client = Client::new(address);

    let algos = client.algos().await.unwrap();
    let a1 = &algos[0];
    assert_eq!(a1.scope[1].class.as_deref(), Some("commodities"));
    let limits = a1.limits.as_ref().unwrap();
    assert_eq!(
        limits.classes["commodities"].instrument_usd.as_deref(),
        Some("300")
    );
    assert_eq!(a1.params["budget"]["commodities"], "120");
    let params = a1.status.as_ref().unwrap().params.as_ref().unwrap();
    assert_eq!(params.reported, "yes");
    let declared = params.declared.as_ref().unwrap();
    assert_eq!(declared[0].per, "class");
    assert_eq!(declared[1].per, "algo", "absent reads as set for the algo");
    assert_eq!(params.unfit[0].name, "levels");
    let reported = |i: usize| {
        algos[i]
            .status
            .as_ref()
            .unwrap()
            .params
            .as_ref()
            .unwrap()
            .reported
            .clone()
    };
    assert_eq!(reported(1), "predates");
    assert_eq!(reported(2), "never");
    assert!(algos[2].scope.is_empty() && algos[2].limits.is_none());

    let mut set = serde_json::Map::new();
    set.insert("budget".into(), json!({"commodities": "100"}));
    let changed = client
        .set_params("a1", &set, &[("widen".into(), None)])
        .await
        .unwrap();
    assert!(changed.changed);
    assert_eq!(changed.params["budget"]["commodities"], "100");
    let lowered = Limits {
        instrument_usd: Some("400".into()),
        ..limits.clone()
    };
    let answer = client.set_limits("a1", &lowered).await.unwrap();
    assert_eq!(answer.cancelled, Some(1));
    match client.set_params("a3", &set, &[]).await {
        Err(MarketsError::Refused(why)) => assert!(why.contains("never reported"), "{why}"),
        other => panic!("{other:?}"),
    }
    let bodies = seen.bodies.lock().unwrap().clone();
    assert_eq!(bodies.len(), 3, "each sent once");
    assert_eq!(
        bodies[0],
        (
            "a1/params".to_string(),
            json!({"set": {"budget": {"commodities": "100"}}, "clear": [{"name": "widen"}]})
        )
    );
    assert_eq!(bodies[1].0, "a1/limits");
    assert_eq!(bodies[1].1["instrument_usd"], "400");
    assert_eq!(
        bodies[1].1["classes"]["commodities"]["instrument_usd"],
        "300"
    );
}
