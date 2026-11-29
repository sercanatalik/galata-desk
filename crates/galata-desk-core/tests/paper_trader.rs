//! The paper trader against a stand-in galata-markets, over real HTTP
//! (`paper-desk`, task 6.5): what galata-markets answers becomes what the
//! ticket and the Orders panel show, in the gate's own terms. The answers are
//! galata-markets' own shapes and words; the figures are invented.

use std::sync::{Arc, Mutex};

use galata_desk_core::paper::{Client, PaperIds, PaperTrader};
use galata_desk_core::risk::MarketsUrl;
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::trade::assets::Asset;
use galata_desk_core::trade::{Answer, NewOrder, Outcome, Pricing};
use std::str::FromStr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// A stand-in galata-markets: each request's method and path, answered by
/// `answer`, and every request kept.
async fn markets(
    answer: impl Fn(&str, &str) -> (u16, String) + Send + Sync + 'static,
) -> (MarketsUrl, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = MarketsUrl::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (answer, kept) = (answer.clone(), kept.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let mut first = text.lines().next().unwrap_or("").split(' ');
                let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
                kept.lock().unwrap().push(format!("{method} {path}"));
                let (status, body) = answer(method, path);
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    (url, seen)
}

fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

const BTC: Asset = Asset {
    number: 0,
    sz_decimals: 5,
    spot: false,
};

fn order(size: &str) -> NewOrder {
    NewOrder {
        asset: BTC,
        buy: true,
        size: d(size),
        pricing: Pricing::Market { worst: d("66000") },
        reduce_only: false,
        take_profit: None,
        stop_loss: None,
    }
}

#[tokio::test]
async fn an_order_rejected_for_margin_is_refused_with_the_engines_reason() {
    let (url, seen) = markets(|method, path| match (method, path) {
        ("POST", "/v1/paper/accounts/alpha/orders") => (
            202,
            r#"{"order_id":"1","strategy":"hyperliquid","status":"submitted","duplicate":false}"#.into(),
        ),
        ("GET", p) if p.starts_with("/v1/paper/accounts/alpha/orders/") => (
            200,
            r#"{"status":"rejected","reason":"insufficient_margin: 11250 of initial margin exceeds 10000 of equity","filled":"0","average_price":null}"#.into(),
        ),
        _ => (404, r#"{"error":"no"}"#.into()),
    })
    .await;
    let trader = PaperTrader::new(
        Client::new(url, "token"),
        "alpha".into(),
        PaperIds::default(),
    );
    trader.remember(BTC, "", "BTC");
    let answer = trader.place(&order("5")).await;
    match answer {
        Answer::Each(outcomes) => match &outcomes[..] {
            [Outcome::Refused(why)] => assert!(why.starts_with("insufficient_margin"), "{why}"),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    let seen = seen.lock().unwrap().clone();
    assert_eq!(
        seen[0], "POST /v1/paper/accounts/alpha/orders",
        "placed on the paper account"
    );
    assert!(
        !seen.iter().any(|r| r.contains("/exchange")),
        "and nothing to a venue: {seen:?}"
    );
}

#[tokio::test]
async fn a_filled_order_answers_with_its_size_and_average_price() {
    let (url, _) = markets(|method, path| match (method, path) {
        ("POST", _) => (
            202,
            r#"{"order_id":"2","strategy":"basis-carry","status":"submitted"}"#.into(),
        ),
        ("GET", _) => (
            200,
            r#"{"status":"filled","filled":"0.05","average_price":"65000.5"}"#.into(),
        ),
        _ => (404, "{}".into()),
    })
    .await;
    let trader = PaperTrader::new(
        Client::new(url, "token"),
        "alpha".into(),
        PaperIds::default(),
    );
    trader.remember(BTC, "", "BTC");
    trader.set_strategy(Some("basis-carry".into()));
    match trader.place(&order("0.05")).await {
        Answer::Each(outcomes) => match &outcomes[..] {
            [
                Outcome::Done {
                    filled: Some(traded),
                    resting: false,
                },
            ] => {
                assert_eq!(traded.size, Some(d("0.05")));
                assert_eq!(traded.avg_price, Some(d("65000.5")));
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn cancelling_a_paper_order_goes_to_galata_markets_by_its_id() {
    let (url, seen) = markets(|method, path| match (method, path) {
        ("DELETE", "/v1/paper/accounts/alpha/orders/api-order-7") => {
            (202, r#"{"status":"submitted"}"#.into())
        }
        ("DELETE", "/v1/paper/accounts/alpha/orders/1764400000000000001") => (
            409,
            r#"{"error":"order 1764400000000000001 is filled"}"#.into(),
        ),
        _ => (404, "{}".into()),
    })
    .await;
    let ids = PaperIds::default();
    let shown = ids.number("api-order-7");
    let trader = PaperTrader::new(Client::new(url, "token"), "alpha".into(), ids);
    // The row's number names the order's own id again.
    assert_eq!(
        trader.cancel(&[shown]).await,
        Answer::Each(vec![Outcome::DONE])
    );
    match trader.cancel(&[1_764_400_000_000_000_001]).await {
        Answer::Each(outcomes) => match &outcomes[..] {
            [Outcome::Refused(why)] => assert!(why.contains("is filled"), "{why}"),
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    let seen = seen.lock().unwrap().clone();
    assert!(
        seen.contains(&"DELETE /v1/paper/accounts/alpha/orders/api-order-7".to_string()),
        "{seen:?}"
    );
}

#[tokio::test]
async fn galata_markets_away_is_an_unknown_outcome_not_a_refusal() {
    // Nothing listens: the order may or may not have been placed.
    let url = MarketsUrl::parse("http://127.0.0.1:9").unwrap();
    let trader = PaperTrader::new(
        Client::new(url, "token"),
        "alpha".into(),
        PaperIds::default(),
    );
    trader.remember(BTC, "", "BTC");
    assert!(matches!(
        trader.place(&order("1")).await,
        Answer::Unknown(_)
    ));
}
