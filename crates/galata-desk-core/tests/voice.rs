//! The voice client and its timed feed against a stand-in voice service
//! that answers as the real one documents. Texts are invented.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use galata_desk_core::markets::{self, Address};
use galata_desk_core::squawk::Topic;
use galata_desk_core::voice::{Client, Feed, VoiceError, read};
use serde_json::{Value, json};

#[derive(Clone, Default)]
struct Service {
    /// The highest entry number the service holds.
    newest: Arc<AtomicU64>,
    /// Answer nothing but 503.
    down: Arc<AtomicBool>,
    /// Every `after` the feed was asked with.
    asked: Arc<Mutex<Vec<u64>>>,
    movers: Arc<AtomicU64>,
}

/// The stand-in is galata-markets' forwarding route: the desk reaches it by
/// its login, and a request that carries a token is refused, since the desk
/// holds none.
fn authorised(headers: &HeaderMap) -> bool {
    headers.get("authorization").is_none()
}

/// The voice service of the environment at `address`.
fn voice(address: Address) -> Client {
    Client::new(markets::Client::new(address))
}

fn entry(seq: u64) -> Value {
    let topic = ["risk", "markets", "book", "ops", "algos"][(seq % 5) as usize];
    let mut e = json!({"seq": seq, "id": format!("m-{seq}"), "topic": topic, "kind": "example", "time_ms": 1_800_000_000_000u64 + seq,
        "taken_ms": 1_800_000_000_000u64 + seq, "text": format!("text {seq}"), "script": format!("script {seq}"),
        "wording": {"by": "phrases"}, "speak": !seq.is_multiple_of(7)});
    if !seq.is_multiple_of(7) {
        e["clip"] = json!({"url": format!("/clips/{seq}"), "ms": 4000, "bytes": 16000});
    }
    e
}

async fn feed(
    State(s): State<Service>,
    headers: HeaderMap,
    Query(q): Query<std::collections::HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    if s.down.load(Ordering::SeqCst) {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(Value::Null));
    }
    if !authorised(&headers) {
        return (StatusCode::UNAUTHORIZED, Json(Value::Null));
    }
    let after: u64 = q.get("after").and_then(|a| a.parse().ok()).unwrap_or(0);
    s.asked.lock().unwrap().push(after);
    let newest = s.newest.load(Ordering::SeqCst);
    // Pages of three, to show that a reader follows `more`.
    let entries: Vec<Value> = (after + 1..=newest).take(3).map(entry).collect();
    let more = after + 3 < newest;
    (
        StatusCode::OK,
        Json(json!({"entries": entries, "last": newest, "more": more})),
    )
}

async fn health(State(s): State<Service>) -> (StatusCode, Json<Value>) {
    if s.down.load(Ordering::SeqCst) {
        return (StatusCode::SERVICE_UNAVAILABLE, Json(Value::Null));
    }
    (
        StatusCode::OK,
        Json(
            json!({"taking_in": true, "last_intake_ms": 5, "voice_model": {"state": "ready", "voice": "bf_emma"},
            "language_model": {"state": "not_ready", "model": "local/example"},
            "today": {"fallbacks": 2, "unrecognised": 1, "failed_renders": 0}}),
        ),
    )
}

async fn clip(headers: HeaderMap, Path(seq): Path<u64>) -> (StatusCode, Vec<u8>) {
    if !authorised(&headers) {
        return (StatusCode::UNAUTHORIZED, Vec::new());
    }
    if seq == 1 {
        (StatusCode::NOT_FOUND, Vec::new())
    } else {
        (StatusCode::OK, vec![7u8; 64])
    }
}

async fn settings(State(s): State<Service>, headers: HeaderMap) -> (StatusCode, Json<Value>) {
    if !authorised(&headers) {
        return (StatusCode::UNAUTHORIZED, Json(Value::Null));
    }
    (
        StatusCode::OK,
        Json(json!({"movers": s.movers.load(Ordering::SeqCst)})),
    )
}

async fn put_settings(
    State(s): State<Service>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> (StatusCode, Json<Value>) {
    if !authorised(&headers) {
        return (StatusCode::UNAUTHORIZED, Json(Value::Null));
    }
    match body["movers"].as_u64() {
        Some(m @ (3 | 5)) => {
            s.movers.store(m, Ordering::SeqCst);
            (StatusCode::OK, Json(json!({"movers": m})))
        }
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "movers is 3 or 5"})),
        ),
    }
}

async fn start() -> (Service, Address) {
    let service = Service::default();
    service.movers.store(3, Ordering::SeqCst);
    let app = Router::new()
        .route("/v1/voice/feed", get(feed))
        .route("/v1/voice/health", get(health))
        .route("/v1/voice/clips/{seq}", get(clip))
        .route("/v1/voice/settings", get(settings).put(put_settings))
        .with_state(service.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = Address::on_this_mac(listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (service, address)
}

#[tokio::test]
async fn the_feed_is_read_after_a_marker_through_every_page() {
    let (service, address) = start().await;
    service.newest.store(8, Ordering::SeqCst);
    let client = voice(address);
    let entries = client.feed(2).await.unwrap();
    assert_eq!(
        entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![3, 4, 5, 6, 7, 8]
    );
    assert_eq!(*service.asked.lock().unwrap(), vec![2, 5]);
    assert_eq!(
        (
            entries[0].topic,
            entries[0].text.as_str(),
            entries[0].script.as_str()
        ),
        (Topic::Ops, "text 3", "script 3")
    );
    assert_eq!(entries[0].clip.as_ref().map(|c| c.ms), Some(4000));
    // Entry 7 was not spoken and has no clip.
    assert_eq!((entries[4].speak, entries[4].clip.is_none()), (false, true));
    assert!(client.feed(8).await.unwrap().is_empty());
}

#[tokio::test]
async fn connected_refused_and_unreachable_are_told_apart() {
    let (service, address) = start().await;
    service.newest.store(1, Ordering::SeqCst);
    // Connected: entries and the service's state.
    let reading = read(&voice(address.clone()), 0).await;
    assert_eq!((reading.entries.len(), &reading.problem), (1, &None));
    let health = reading.health.unwrap();
    assert_eq!(
        (
            health.voice_model.state.as_str(),
            health.language_model.state.as_str()
        ),
        ("ready", "not_ready")
    );
    assert_eq!((health.today.fallbacks, health.today.unrecognised), (2, 1));
    // Refused: galata-markets does not admit this login.
    let refusing = Router::new().fallback(|| async { StatusCode::UNAUTHORIZED });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let not_admitted = Address::on_this_mac(listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, refusing).await.unwrap() });
    let reading = read(&voice(not_admitted), 0).await;
    assert_eq!(
        (reading.entries.len(), reading.problem),
        (0, Some(VoiceError::NotAdmitted))
    );
    // Unreachable: nothing listens there.
    let nowhere = Address::on_this_mac(9);
    let reading = read(&voice(nowhere), 0).await;
    assert_eq!(reading.problem, Some(VoiceError::Unreachable));
    assert_eq!(
        VoiceError::Unreachable.to_string(),
        "The voice service cannot be reached."
    );
    assert_eq!(
        VoiceError::NotAdmitted.to_string(),
        "galata-markets did not admit this Mac's Tailscale login."
    );
}

#[tokio::test]
async fn a_clip_is_fetched_and_one_that_is_gone_is_said_to_be() {
    let (_service, address) = start().await;
    let client = voice(address);
    assert_eq!(client.clip(2).await.unwrap(), vec![7u8; 64]);
    assert_eq!(client.clip(1).await, Err(VoiceError::Gone));
    assert_eq!(VoiceError::Gone.to_string(), "That clip is no longer kept.");
}

#[tokio::test]
async fn the_number_of_movers_is_read_and_set() {
    let (service, address) = start().await;
    let client = voice(address);
    assert_eq!(client.movers().await.unwrap(), 3);
    assert_eq!(client.set_movers(5).await.unwrap(), 5);
    assert_eq!(service.movers.load(Ordering::SeqCst), 5);
    assert_eq!(
        client.set_movers(4).await,
        Err(VoiceError::Refused("movers is 3 or 5".into()))
    );
}

#[tokio::test]
async fn the_timed_feed_delivers_each_entry_once_and_resumes_after_an_outage() {
    let (service, address) = start().await;
    service.newest.store(302, Ordering::SeqCst);
    let mut feed = Feed::start_every(voice(address), 300, Duration::from_millis(20));
    // From the entry after the last one handled.
    let first = feed.next().await.unwrap();
    assert_eq!(
        first.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![301, 302]
    );
    assert_eq!(service.asked.lock().unwrap()[0], 300);
    // Nothing new: an empty reading, still connected.
    let quiet = feed.next().await.unwrap();
    assert_eq!((quiet.entries.len(), &quiet.problem), (0, &None));
    // The service stops answering, and the feed says so and keeps trying.
    service.down.store(true, Ordering::SeqCst);
    let lost = loop {
        let reading = feed.next().await.unwrap();
        if reading.problem.is_some() {
            break reading;
        }
    };
    assert!(matches!(
        lost.problem,
        Some(VoiceError::Unexpected { status: 503 })
    ));
    // Back, with one new entry: it resumes from where it left off.
    service.newest.store(303, Ordering::SeqCst);
    service.down.store(false, Ordering::SeqCst);
    let back = loop {
        let reading = feed.next().await.unwrap();
        if reading.problem.is_none() {
            break reading;
        }
    };
    assert_eq!(
        back.entries.iter().map(|e| e.seq).collect::<Vec<_>>(),
        vec![303]
    );
    assert!(
        service
            .asked
            .lock()
            .unwrap()
            .iter()
            .all(|after| *after >= 300),
        "never from the beginning"
    );
    drop(feed);
}

#[tokio::test]
async fn what_galata_markets_says_of_forwarding_is_passed_on() {
    // The environment names no voice service, in galata-markets' words;
    // and one it forwards to that does not answer.
    for (status, body, expected) in [
        (
            StatusCode::SERVICE_UNAVAILABLE,
            json!({"error": "this environment names no voice service"}),
            VoiceError::Refused("this environment names no voice service".into()),
        ),
        (StatusCode::BAD_GATEWAY, json!({}), VoiceError::Unreachable),
    ] {
        let app = Router::new().fallback(move || {
            let body = body.clone();
            async move { (status, Json(body)) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = Address::on_this_mac(listener.local_addr().unwrap().port());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        assert_eq!(read(&voice(address), 0).await.problem, Some(expected));
    }
}
