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
    let (url, seen, _) = markets_raw(answer).await;
    (url, seen)
}

/// [`markets`], keeping each request whole as well: its headers and body.
async fn markets_raw(
    answer: impl Fn(&str, &str) -> (u16, String) + Send + Sync + 'static,
) -> (MarketsUrl, Arc<Mutex<Vec<String>>>, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = MarketsUrl::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let raw = Arc::new(Mutex::new(Vec::new()));
    let (kept, whole) = (seen.clone(), raw.clone());
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let (answer, kept, whole) = (answer.clone(), kept.clone(), whole.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                let text = String::from_utf8_lossy(&buf[..n]).to_string();
                let mut first = text.lines().next().unwrap_or("").split(' ');
                let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
                kept.lock().unwrap().push(format!("{method} {path}"));
                whole.lock().unwrap().push(text.clone());
                let (status, body) = answer(method, path);
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
            });
        }
    });
    (url, seen, raw)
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
        client_id: galata_desk_core::trade::ClientId::fresh(),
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

/// galata-markets' strategies answer, as `tests/strategies_live.rs` there
/// records it (`add-strategy-attribution`).
const STRATEGIES: &str = r#"{"alias":"alpha","computed_at":1795981706120555,"epoch":1,"position":14,"strategies":[{"exposure":{"BTC":{"net":"50.025","options":"0","perp":"50.025","spot":"0"}},"fees":"0","funding":"0","realised":"0","stale":false,"strategy":"trend","total":"-0.025","unrealised":"-0.025","unvalued":[]},{"exposure":{},"fees":"0.1","funding":"-2","realised":"5","stale":true,"strategy":"carry","total":null,"unrealised":null,"unvalued":[]}],"venue":"paper"}"#;

#[tokio::test]
async fn a_paper_accounts_strategies_are_read_down_to_their_fills() {
    let (url, seen) = markets(|_, path| match path {
        "/v1/strategies/paper/alpha" => (200, STRATEGIES.into()),
        "/v1/strategies/paper/alpha/trend" => (
            200,
            r#"{"strategy":"trend","computed_at":7,"instruments":[{"ticker":"BTC","leg":"perp","size":"0.05","entry":"1001","mark":"1000.5","realised":"0","unrealised":"-0.025","fees":"0","funding":"0","total":"-0.025","stale":false,"unvalued":[],"exposure":{"BTC":{"spot":"0","perp":"50.025","options":"0","net":"50.025"}}}]}"#.into(),
        ),
        "/v1/strategies/paper/alpha/trend/fills?ticker=BTC" => (
            200,
            r#"{"rows":[{"ticker":"BTC","order_id":"101","side":"bid","size":"0.05","price":"1001","fee":"0","at_micros":1795981714701547,"trade_id":"101-1","direction":"Open Long"}]}"#.into(),
        ),
        _ => (404, r#"{"error":"no route"}"#.into()),
    })
    .await;
    let client = Client::new(url, "token");
    let strategies = client.strategies("alpha").await.unwrap();
    assert_eq!(
        (strategies.epoch, strategies.computed_at),
        (1, 1795981706120555)
    );
    let trend = &strategies.rows[0];
    assert_eq!(
        (trend.name.as_str(), trend.total, trend.net_exposure),
        ("trend", Some(d("-0.025")), d("50.025"))
    );
    let carry = &strategies.rows[1];
    assert_eq!(
        (carry.total, carry.unrealised, carry.stale),
        (None, None, true),
        "stale stays stale"
    );

    let instruments = client.strategy("alpha", "trend").await.unwrap();
    let btc = &instruments.rows[0];
    assert_eq!(
        (btc.ticker.as_str(), btc.leg.as_str(), btc.size, btc.perp),
        ("BTC", "perp", d("0.05"), d("50.025"))
    );
    let fills = client
        .strategy_fills("alpha", "trend", "BTC", &PaperIds::default())
        .await
        .unwrap();
    assert_eq!((fills.rows.len(), fills.rows[0].oid), (1, 101));

    // A name that is not a token never reaches galata-markets.
    assert!(client.strategy("alpha", "../accounts").await.is_err());
    assert!(!seen.lock().unwrap().iter().any(|r| r.contains("..")));
}

#[tokio::test]
async fn the_paper_feed_reads_the_strategies_with_the_account() {
    let (url, _) = markets(|_, path| match path {
        "/v1/strategies/paper/alpha" => (200, STRATEGIES.into()),
        p if p.starts_with("/v1/accounts/paper/alpha/now") => (200, r#"{"kinds":{}}"#.into()),
        p if p.starts_with("/v1/accounts/paper/alpha/fills") => (200, r#"{"rows":[]}"#.into()),
        _ => (404, "{}".into()),
    })
    .await;
    let feed = galata_desk_core::paper::PaperFeed::start_every(
        Client::new(url, "token"),
        "alpha".into(),
        std::time::Duration::from_millis(50),
        std::time::Duration::from_secs(60),
    );
    let mut snapshots = feed.snapshots();
    let read = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Some(s) = snapshots.borrow_and_update().strategies.data.clone() {
                return s;
            }
            snapshots.changed().await.unwrap();
        }
    })
    .await
    .expect("the strategies are read with the account");
    assert_eq!(read.rows.len(), 2);
}

// ---- attribute-real-accounts ------------------------------------------------------

fn main_account() -> galata_desk_core::store::GalataAccount {
    galata_desk_core::store::GalataAccount {
        venue: "hyperliquid".into(),
        alias: "acct".into(),
    }
}

/// galata-markets' answer for a real account over 7D, as its live test reads
/// one: synthetic figures.
const REAL: &str = r#"{"venue":"hyperliquid","alias":"acct","epoch":null,
  "history_from":1793000000000000,"period":"7d","total_includes_unrealised":false,
  "computed_at":1795000000000000,"position":12,"openings_unknown":["HYPE/USDC"],
  "unresolved_pairs":["@200"],"strategies":[
  {"strategy":"trend","realised":"2000","unrealised":"150","fees":"0","funding":"0",
   "total":"2000","stale":false,"unvalued":[],"exposure":{}},
  {"strategy":"opening","realised":null,"unrealised":null,"fees":"0","funding":"0",
   "total":null,"stale":false,"unvalued":[],"exposure":{}}]}"#;

#[tokio::test]
async fn a_real_accounts_strategies_are_read_moved_and_renamed() {
    let (url, seen) = markets(|method, path| match (method, path) {
        ("GET", "/v1/strategies/hyperliquid/acct?period=7d") => (200, REAL.into()),
        ("GET", "/v1/strategies/hyperliquid/acct/opening?period=all") => (
            200,
            r#"{"strategy":"opening","computed_at":1,"instruments":[{"ticker":"xyz:TSLA",
              "leg":"perp","size":"2","entry":null,"entry_unknown":true,"opening":"2",
              "realised":null,"fees":"0","funding":"0","stale":false,"exposure":{},"unvalued":[]}]}"#
                .into(),
        ),
        ("GET", "/v1/strategies/hyperliquid/acct/opening/fills?ticker=xyz%3ATSLA") => (
            200,
            r#"{"rows":[{"order_id":"opening:xyz:TSLA","ticker":"xyz:TSLA","side":"bid",
              "size":"2","price":null,"fee":"0","at_micros":1}]}"#
                .into(),
        ),
        ("POST", "/v1/strategies/hyperliquid/acct/move") => {
            (200, r#"{"strategy":"trend","moved":["501","502"],"not_moved":[]}"#.into())
        }
        ("PUT", "/v1/strategies/hyperliquid/acct/openings/xyz%3ATSLA") => {
            (200, r#"{"ticker":"xyz:TSLA","strategy":"equities","from":"opening"}"#.into())
        }
        ("POST", "/v1/strategies/hyperliquid/acct/rename") => (
            409,
            r#"{"strategy":"trend","moved":["501"],"not_moved":[{"order_id":"502","why":"changed"}]}"#
                .into(),
        ),
        ("GET", "/v1/strategies/hyperliquid/acct/orders/501/history") => (
            200,
            r#"{"order_id":"501","changes":[{"strategy":"trend","from":"hyperliquid","by":"controlboard","at":5}]}"#
                .into(),
        ),
        _ => (404, r#"{"error":"no such route"}"#.into()),
    })
    .await;
    let client = Client::new(url, "token");
    let account = main_account();
    let week = client
        .strategies_in(&account, galata_desk_core::paper::StrategyPeriod::Week)
        .await
        .unwrap();
    assert_eq!(
        (
            week.epoch,
            week.history_from,
            week.total_includes_unrealised
        ),
        (0, Some(1_793_000_000_000_000), false)
    );
    assert_eq!(week.openings_unknown, ["HYPE/USDC"]);
    assert_eq!(week.rows[0].realised, Some(d("2000")));
    assert_eq!(week.rows[1].realised, None, "unknown, not zero");
    let opening = client
        .strategy_in(
            &account,
            "opening",
            galata_desk_core::paper::StrategyPeriod::All,
        )
        .await
        .unwrap();
    assert!(opening.rows[0].entry_unknown);
    assert_eq!(opening.rows[0].opening, Some(d("2")));
    let fills = client
        .fills_in(&account, "opening", "xyz:TSLA")
        .await
        .unwrap();
    assert!(fills[0].is_opening() && fills[0].price.is_none());
    let moved = client
        .move_orders(&account, &["501".into(), "502".into()], "trend")
        .await
        .unwrap();
    assert_eq!(moved.moved, ["501", "502"]);
    client
        .move_opening(&account, "xyz:TSLA", "equities")
        .await
        .unwrap();
    // A rename that moved only some says which.
    let renamed = client
        .rename(&account, "hyperliquid", "trend")
        .await
        .unwrap();
    assert_eq!(renamed.moved, ["501"]);
    assert_eq!(
        renamed.not_moved,
        [("502".to_string(), "changed".to_string())]
    );
    let history = client.label_history(&account, "501").await.unwrap();
    assert_eq!(
        (history[0].from.as_str(), history[0].by.as_str()),
        ("hyperliquid", "controlboard")
    );
    assert!(
        seen.lock()
            .unwrap()
            .contains(&"PUT /v1/strategies/hyperliquid/acct/openings/xyz%3ATSLA".to_string())
    );
}

#[tokio::test]
async fn a_refused_a_forbidden_and_an_unanswered_change_are_told_apart() {
    let (url, _) = markets(|_, path| {
        if path.contains("/client-ids/") {
            (
                422,
                r#"{"error":"\"abc\" is not Hyperliquid's client id form"}"#.into(),
            )
        } else {
            (
                403,
                r#"{"error":"this client is not granted strategy writes"}"#.into(),
            )
        }
    })
    .await;
    let client = Client::new(url, "token");
    let account = main_account();
    let refused = client.set_client_id(&account, "abc", "trend").await;
    assert_eq!(
        refused,
        Err(galata_desk_core::paper::PaperError::Refused(
            "\"abc\" is not Hyperliquid's client id form".into()
        ))
    );
    let forbidden = client.move_opening(&account, "BTC", "trend").await;
    assert_eq!(
        forbidden,
        Err(galata_desk_core::paper::PaperError::NotGranted)
    );
    // Nothing listens: no answer, not a refusal.
    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        drop(listener);
        Client::new(MarketsUrl::parse(&format!("http://{at}")).unwrap(), "token")
    };
    assert_eq!(
        gone.move_opening(&account, "BTC", "trend").await,
        Err(galata_desk_core::paper::PaperError::Unreachable)
    );
    // A name that is not a token is refused before anything is sent.
    assert!(matches!(
        client.rename(&account, "hyperliquid", "basis carry").await,
        Err(galata_desk_core::paper::PaperError::Refused(_))
    ));
}

#[tokio::test]
async fn linking_and_storing_a_strategy_never_send_the_wallets_address() {
    let wallet = "0xdfc24b077bc1425ad1dea75bcb6f8158e10df303";
    let (url, _, raw) = markets_raw(|_, path| {
        if path == "/v1/accounts" {
            (
                200,
                r#"{"accounts":[{"venue":"hyperliquid","alias":"acct","name":null},
                  {"venue":"derive-xyz","alias":"acct_s1","name":"Options"},
                  {"venue":"paper","alias":"alpha","paper":true}]}"#
                    .into(),
            )
        } else {
            (
                200,
                r#"{"client_id":"x","strategy":"trend","from":"hyperliquid"}"#.into(),
            )
        }
    })
    .await;
    let client = Client::new(url, "token");
    let accounts = client.real_accounts().await.unwrap();
    assert_eq!(
        accounts.iter().map(|a| a.label()).collect::<Vec<_>>(),
        ["hyperliquid/acct", "Options (derive-xyz/acct_s1)"]
    );
    let cid = galata_desk_core::trade::ClientId::fresh().hex();
    client
        .set_client_id(&accounts[0].account, &cid, "trend")
        .await
        .unwrap();
    let raw = raw.lock().unwrap();
    assert_eq!(raw.len(), 2);
    for request in raw.iter() {
        assert!(!request.to_lowercase().contains(&wallet[2..]), "{request}");
    }
    assert!(raw[1].contains(&format!("/client-ids/{cid}")));
}
