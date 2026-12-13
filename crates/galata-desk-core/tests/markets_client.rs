//! An option's candles and the owner's Derive positions from a stand-in
//! galata-markets, over real HTTP (`market-periods`, `markets-workspace`), in
//! galata-markets' own shapes. The aliases and figures are invented.

use std::sync::{Arc, Mutex};

use galata_desk_core::market::shared::{Client, Sampled, SharedError};
use galata_desk_core::market::{Interval, MarketId};
use galata_desk_core::rust_decimal::Decimal;
use std::str::FromStr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// The shared client as the desk builds it: through the environment's
/// galata-markets at `port` on this Mac, with no token of its own.
fn shared(port: u16) -> Client {
    let markets = galata_desk_core::markets::Client::new(
        galata_desk_core::markets::Address::on_this_mac(port),
    );
    Client::through(&markets)
}

/// A stand-in galata-markets: each request's method and path answered by
/// `answer`, and every path kept.
async fn markets(
    answer: impl Fn(&str) -> (u16, String) + Send + Sync + 'static,
) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = listener.local_addr().unwrap().port();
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
                let path = text
                    .lines()
                    .next()
                    .unwrap_or("")
                    .split(' ')
                    .nth(1)
                    .unwrap_or("")
                    .to_string();
                kept.lock().unwrap().push(path.clone());
                let (status, body) = answer(&path);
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

const PUT: &str = "BTC-20261225-60000-P";
/// 2026-11-25 00:00 UTC, in milliseconds.
const T0: u64 = 1_795_564_800_000;
const HOUR: u64 = 3_600_000;

/// Two 2h bars as galata-markets serves them: sampled, so no volume.
fn bars(first: &str, second: &str) -> String {
    format!(
        r#"{{"venue":"derive-xyz","ticker":"{PUT}","period":"2h","series":"mark","bound":null,"unsourced":[],"bars":[
            {{"venue":"derive-xyz","ticker":"{PUT}","start_micros":{},"period":"2h","source_interval":"1m","open":"{first}","high":"120.5","low":"98","close":"110","volume":null,"trade_count":null,"sources":120,"sources_expected":120,"complete":true,"gap":false,"is_final":true}},
            {{"venue":"derive-xyz","ticker":"{PUT}","start_micros":{},"period":"2h","source_interval":"1m","open":"110","high":"112","low":"101.25","close":"{second}","volume":null,"trade_count":null,"sources":31,"sources_expected":120,"complete":false,"gap":false,"is_final":false}}
        ]}}"#,
        T0 * 1_000,
        (T0 + 2 * HOUR) * 1_000,
    )
}

#[tokio::test]
async fn an_options_mark_candles_are_asked_for_by_series_and_decoded_exactly() {
    let (url, seen) = markets(|_| (200, bars("100", "104.75"))).await;
    let client = shared(url);
    let put = MarketId::option(PUT);
    let candles = client
        .candles(&put, Sampled::Mark, Interval::H2, T0, T0 + 4 * HOUR)
        .await
        .unwrap();
    assert_eq!(candles.len(), 2);
    assert_eq!(candles[0].open_ms, T0);
    assert_eq!(
        (
            candles[0].open,
            candles[0].high,
            candles[0].low,
            candles[0].close
        ),
        (d("100"), d("120.5"), d("98"), d("110"))
    );
    assert_eq!(candles[1].open_ms, T0 + 2 * HOUR);
    assert_eq!(
        candles[1].close,
        d("104.75"),
        "the forming bar, as it stands"
    );
    assert_eq!(
        seen.lock().unwrap()[0],
        format!(
            "/v1/candles?venue=derive-xyz&ticker={PUT}&period=2h&series=mark&from={}&to={}&format=json",
            T0 * 1_000,
            (T0 + 4 * HOUR) * 1_000
        ),
        "venue time in micros, the venue's own name, the series named"
    );
}

#[tokio::test]
async fn an_options_volatility_is_asked_for_as_the_iv_series() {
    let (url, seen) = markets(|_| (200, bars("0.55", "0.5125"))).await;
    let client = shared(url);
    let candles = client
        .candles(
            &MarketId::option(PUT),
            Sampled::Iv,
            Interval::H2,
            T0,
            T0 + 4 * HOUR,
        )
        .await
        .unwrap();
    assert_eq!(candles[1].close, d("0.5125"));
    assert!(seen.lock().unwrap()[0].contains("&series=iv&"));
}

#[tokio::test]
async fn three_day_candles_are_folded_from_daily_ones() {
    const DAY: u64 = 24 * HOUR;
    // 2026-11-27 is a multiple of three days from the epoch.
    let base = T0 + 2 * DAY;
    assert_eq!(base % (3 * DAY), 0);
    let daily = |k: u64, open: &str, high: &str, low: &str, close: &str| {
        format!(
            r#"{{"start_micros":{},"open":"{open}","high":"{high}","low":"{low}","close":"{close}","volume":null}}"#,
            (base + k * DAY) * 1_000
        )
    };
    let body = format!(
        r#"{{"bars":[{},{},{},{}]}}"#,
        daily(0, "100", "105", "95", "101"),
        daily(1, "101", "130", "99", "120"),
        daily(2, "120", "121", "90", "92"),
        daily(3, "92", "93", "91", "92.5"),
    );
    let (url, seen) = markets(move |_| (200, body.clone())).await;
    let client = shared(url);
    let candles = client
        .candles(
            &MarketId::option(PUT),
            Sampled::Mark,
            Interval::D3,
            base,
            base + 6 * DAY,
        )
        .await
        .unwrap();
    assert!(seen.lock().unwrap()[0].contains("&period=1d&"));
    assert_eq!(candles.len(), 2);
    assert_eq!(
        (
            candles[0].open,
            candles[0].high,
            candles[0].low,
            candles[0].close
        ),
        (d("100"), d("130"), d("90"), d("92"))
    );
    assert_eq!(candles[1].open_ms, base + 3 * DAY);
}

#[tokio::test]
async fn a_refused_or_unreachable_answer_is_an_error_not_an_empty_chart() {
    let (url, _) = markets(|_| {
        (
            400,
            r#"{"error":"\"mark\" is not a series offered here; ask for one of mark, iv"}"#.into(),
        )
    })
    .await;
    let client = shared(url);
    let refused = client
        .candles(
            &MarketId::option(PUT),
            Sampled::Mark,
            Interval::H2,
            T0,
            T0 + HOUR,
        )
        .await;
    assert!(
        matches!(refused, Err(SharedError::Unexpected { status: 400 })),
        "{refused:?}"
    );

    let gone = shared(9)
        .candles(
            &MarketId::option(PUT),
            Sampled::Mark,
            Interval::H2,
            T0,
            T0 + HOUR,
        )
        .await;
    assert!(matches!(gone, Err(SharedError::Unreachable)), "{gone:?}");
}

// ---- The Derive positions ----------------------------------------------------

const PUT_NOW: &str = r#"{"venue":"derive-xyz","alias":"ALIAS","stream_reached":true,"absent":[],"kinds":{
    "position_state":{"source":"stream","read_micros":1,"rows":[{"ticker":"ETH-20301227-1600-P","instrument_type":"option",
        "amount":"AMOUNT","average_price":"ENTRY","mark_price":"114.1","mark_value":"VALUE","unrealised_pnl":"UPNL",
        "delta":"-0.379","gamma":"0.00084","vega":"2.72","theta":"-0.82","initial_margin":"1104","maintenance_margin":"756"}]},
    "orders":{"source":"stream","read_micros":1,"rows":[]}}}"#;

fn put_now(alias: &str, amount: &str, entry: &str, value: &str, upnl: &str) -> String {
    PUT_NOW
        .replace("ALIAS", alias)
        .replace("AMOUNT", amount)
        .replace("ENTRY", entry)
        .replace("VALUE", value)
        .replace("UPNL", upnl)
}

const ACCOUNTS: &str = r#"{"stream_reached":true,"accounts":[
    {"venue":"hyperliquid","alias":"acct","name":null,"paper":false,"kinds":{}},
    {"venue":"derive-xyz","alias":"alpha_s1","name":null,"paper":false,"kinds":{}},
    {"venue":"derive-xyz","alias":"beta_s3","name":null,"paper":false,"kinds":{}},
    {"venue":"derive-xyz","alias":"gamma_s2","name":null,"paper":false,"kinds":{}}]}"#;

#[tokio::test]
async fn the_derive_subaccounts_are_read_and_summed_by_instrument() {
    let (url, seen) = markets(|path| {
        let p = path.split('?').next().unwrap_or("");
        match p {
            "/v1/accounts" => (200, ACCOUNTS.into()),
            "/v1/accounts/derive-xyz/alpha_s1/now" => {
                (200, put_now("alpha_s1", "-3", "158", "-342.3", "131.7"))
            }
            "/v1/accounts/derive-xyz/beta_s3/now" => {
                (200, put_now("beta_s3", "-2", "154.25", "-228.2", "80.3"))
            }
            // Holds nothing yet.
            "/v1/accounts/derive-xyz/gamma_s2/now" => (404, r#"{"error":"not held"}"#.into()),
            "/v1/accounts/derive-xyz/alpha_s1/fills" => (
                200,
                r#"{"rows":[{"ticker":"ETH-20301227-1600-P","side":"bid","size":"1","price":"121","closed_pnl":"37","at_micros":5000000}]}"#.into(),
            ),
            "/v1/accounts/derive-xyz/beta_s3/fills" => (
                200,
                r#"{"rows":[{"ticker":"ETH-20301227-1600-P","side":"ask","size":"2","price":"154.25","closed_pnl":"0","at_micros":9000000}]}"#.into(),
            ),
            _ => (404, r#"{"error":"no route"}"#.into()),
        }
    })
    .await;
    let book = shared(url).derive_book(Some(T0)).await.unwrap();
    assert_eq!(
        book.aliases,
        ["alpha_s1", "beta_s3", "gamma_s2"],
        "Derive's only"
    );
    let p = book.position("ETH-20301227-1600-P");
    let total = p.total.unwrap();
    assert_eq!(total.amount, d("-5"));
    assert_eq!(total.average_entry, Some(d("156.5")));
    assert_eq!(total.unrealised_pnl, Some(d("212.0")));
    let trades = p.trades.unwrap();
    assert_eq!(
        trades.iter().map(|t| t.alias.as_str()).collect::<Vec<_>>(),
        ["beta_s3", "alpha_s1"],
        "merged newest first"
    );
    assert_eq!(p.realised, Some(d("37")));
    let seen = seen.lock().unwrap();
    assert!(
        seen.iter()
            .any(|p| p.starts_with("/v1/accounts/derive-xyz/alpha_s1/fills?from=")),
        "{seen:?}"
    );
    assert!(
        !seen.iter().any(|p| p.contains("hyperliquid")),
        "no other venue read"
    );
}

#[tokio::test]
async fn a_login_without_account_access_is_told_apart_from_an_empty_book() {
    let (url, _) = markets(|_| (403, r#"{"error":"not granted"}"#.into())).await;
    let refused = shared(url).derive_book(None).await;
    assert!(
        matches!(refused, Err(SharedError::NotGranted)),
        "{refused:?}"
    );
}

#[tokio::test]
async fn fills_that_cannot_be_read_leave_the_trades_unknown_not_the_position() {
    let (url, _) = markets(|path| {
        let p = path.split('?').next().unwrap_or("");
        match p {
            "/v1/accounts" => (200, ACCOUNTS.into()),
            p if p.ends_with("/now") => (200, put_now("alpha_s1", "-3", "158", "-342.3", "131.7")),
            // galata-markets reads history through the bus, which is away.
            _ => (503, r#"{"error":"the bus is not reachable"}"#.into()),
        }
    })
    .await;
    let book = shared(url).derive_book(Some(T0)).await.unwrap();
    let p = book.position("ETH-20301227-1600-P");
    assert!(p.total.is_some());
    assert_eq!(p.trades, None, "unknown, not empty");
}
