//! The desk's one galata-markets client against the stand-in
//! (`merge-controlroom-into-desk`, tasks 2.1 and 2.2): one test per route
//! family, each read through the client, in galata-markets' own shapes with
//! invented names and figures.

use std::time::Duration;

use galata_desk_core::market::MarketId;
use galata_desk_core::market::shared::{Add, Added};
use galata_desk_core::markets::exec::NewOrder;
use galata_desk_core::markets::{Address, Client, MarketsError, Switch};
use galata_desk_core::standin::StandIn;
use serde_json::json;

const WAIT: Duration = Duration::from_secs(2);

#[tokio::test]
async fn an_environment_says_what_it_is_and_the_desk_sends_no_token() {
    let lab = StandIn::start("lab").await;
    let health = lab.client().health(WAIT).await.unwrap();
    assert_eq!(health.environment.as_deref(), Some("lab"));
    assert_eq!(health.trades_real_accounts, Some(false));

    let real = StandIn::trading_real_accounts("main").await;
    let health = real.client().health(WAIT).await.unwrap();
    assert_eq!(health.environment.as_deref(), Some("main"));
    assert_eq!(health.trades_real_accounts, Some(true));

    // A galata-markets that states no name says only what it is.
    let other = StandIn::unnamed().await;
    let health = other.client().health(WAIT).await.unwrap();
    assert_eq!(health.service.as_deref(), Some("galata-markets"));
    assert_eq!(
        (health.environment, health.trades_real_accounts),
        (None, None)
    );

    // Nothing at the address: no answer, within the wait.
    let gone = {
        let stopped = StandIn::start("gone").await;
        stopped.address()
    };
    assert_eq!(
        Client::new(gone).health(WAIT).await,
        Err(MarketsError::Unreachable)
    );
}

#[test]
fn an_address_is_a_devices_name_at_the_one_port_and_nothing_else() {
    let address = Address::of_device("mac-one.example-net.ts.net.").unwrap();
    assert_eq!(
        address.route("/health"),
        "https://mac-one.example-net.ts.net:8445/health"
    );
    assert_eq!(address.device(), "mac-one.example-net.ts.net");
    for not_a_name in [
        "",
        "a b",
        "host/path",
        "host:9",
        "user@host",
        "-x.net",
        "a..b",
        "h?q",
    ] {
        assert_eq!(Address::of_device(not_a_name), None, "{not_a_name:?}");
    }
}

#[tokio::test]
async fn the_accounts_their_state_now_and_their_history_are_read() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();

    let accounts = client.accounts().await.unwrap();
    let labels: Vec<String> = accounts.iter().map(|a| a.label()).collect();
    assert_eq!(
        labels,
        ["hyperliquid/acct", "hyperliquid/acct_s2", "paper/p1"]
    );
    assert!(accounts[2].paper && !accounts[0].paper);
    // A kind held of no time yet is unknown, not zero.
    assert_eq!(accounts[1].kinds["fills"], None);

    let now = client.account_now("hyperliquid", "acct").await.unwrap();
    assert_eq!(now.rows("positions").unwrap()[0]["ticker"], "BTC");
    assert_eq!(now.rows("margin").unwrap()[0]["account_value"], "10000");
    assert_eq!(now.rows("orders").unwrap().len(), 2);
    // Read and empty is not the same as not held.
    let other = client.account_now("hyperliquid", "acct_s2").await.unwrap();
    assert_eq!(other.rows("orders"), Some(&[][..]));
    assert_eq!(now.rows("portfolio_margin"), None);
    assert_eq!(now.absent, ["portfolio_margin"]);

    let fills = client
        .account_history("hyperliquid", "acct", "fills", 0, 100)
        .await
        .unwrap();
    assert_eq!(fills.rows.len(), 1);
    assert_eq!(fills.rows[0]["trade_id"], "t1");
    assert_eq!((fills.bound_micros, fills.position), (Some(90), Some(9)));
    let funding = client
        .account_history("hyperliquid", "acct", "funding_payments", 0, 100)
        .await
        .unwrap();
    assert_eq!(funding.rows[0]["usdc"], "-0.12");

    // The paper accounts, for the Algos section.
    let paper = client.paper_accounts().await.unwrap();
    assert_eq!(paper.len(), 1);
    assert_eq!((paper[0].alias.as_str(), paper[0].epoch), ("p1", 3));

    let asked: Vec<String> = lab.asked().into_iter().map(|a| a.path).collect();
    assert!(asked.contains(&"/v1/accounts/hyperliquid/acct/fills?from=0&to=100".to_string()));
    assert!(lab.writes().is_empty());
}

#[tokio::test]
async fn prices_candles_and_instruments_are_read() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();

    let tickers = ["BTC".to_string(), "ETH".to_string(), "NOPE".to_string()];
    let prices = client.prices("hyperliquid", &tickers, None).await.unwrap();
    assert_eq!(prices.prices["BTC"].mid.as_ref().unwrap().value, "100000");
    assert_eq!(prices.prices["ETH"].price.as_ref().unwrap().value, "4000");
    // Not captured: said so, never priced at zero.
    assert_eq!(prices.absent, ["NOPE"]);
    // No tickers asks nothing.
    let before = lab.asked().len();
    assert!(
        client
            .prices("hyperliquid", &[], None)
            .await
            .unwrap()
            .prices
            .is_empty()
    );
    assert_eq!(lab.asked().len(), before);

    let candles = client
        .candles("hyperliquid", "BTC", "1m", 0, 120_000_000)
        .await
        .unwrap();
    assert_eq!(candles.bars.len(), 2);
    assert_eq!(candles.bars[0].open, "100000");
    assert!(candles.bars[0].is_final && !candles.bars[1].is_final);
    assert!(
        lab.asked().last().unwrap().path.ends_with("&format=json"),
        "candles are asked as JSON"
    );

    let instruments = client.instruments("hyperliquid").await.unwrap();
    assert_eq!(instruments.len(), 2);
    assert_eq!(instruments[1].ticker, "ETH");
    assert_eq!(
        instruments[1].reference.as_ref().unwrap()["tick_size"],
        "0.1"
    );
    assert!(client.venues().await.unwrap()["venues"].is_array());
}

#[tokio::test]
async fn the_shared_watchlist_is_read_and_changed() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();

    let listed = client.watchlist().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].pinned);
    let perpetuals = client.perpetuals().await.unwrap();
    assert_eq!(perpetuals.len(), 2);
    assert!(perpetuals[0].watched && !perpetuals[1].watched);

    let add = |ticker: &str| Add::Perpetual {
        dex: None,
        ticker: ticker.into(),
    };
    assert!(matches!(client.watch(&add("ETH")).await, Ok(Added::New(row)) if row.ticker == "ETH"));
    assert!(matches!(
        client.watch(&add("BTC")).await,
        Ok(Added::AlreadyWatched(_))
    ));
    // A refusal is galata-markets' own words.
    assert_eq!(
        client.watch(&add("DELISTED")).await,
        Err(MarketsError::Refused(
            "DELISTED is not listed on hyperliquid".into()
        ))
    );
    let eth = MarketId::new("ETH");
    assert_eq!(client.unwatch(&eth).await, Ok(true));
    assert_eq!(
        client.unwatch(&MarketId::new("BTC")).await,
        Err(MarketsError::Refused(
            "BTC is pinned by the deployment".into()
        ))
    );
    let writes: Vec<String> = lab
        .writes()
        .into_iter()
        .map(|w| format!("{} {}", w.method, w.path))
        .collect();
    assert_eq!(
        writes,
        [
            "POST /v1/watchlist",
            "POST /v1/watchlist",
            "POST /v1/watchlist",
            "DELETE /v1/watchlist/hyperliquid/main/ETH",
            "DELETE /v1/watchlist/hyperliquid/main/BTC",
        ]
    );
}

#[tokio::test]
async fn the_books_risk_and_a_paper_accounts_are_read() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();
    assert_eq!(client.risk().await.unwrap().position, 42);
    assert_eq!(client.paper_risk("p1").await.unwrap().position, 7);
    // An account not measured, or not held.
    assert_eq!(client.paper_risk("p9").await, Err(MarketsError::NotFound));
}

#[tokio::test]
async fn the_risk_section_reads_the_books_risk_through_the_environment_and_no_paper_account() {
    use galata_desk_core::risk::{RiskError, RiskFeed};
    let lab = StandIn::start("lab").await;
    let feed = RiskFeed::start_every(lab.client(), Duration::from_millis(20));
    let mut snapshots = feed.snapshots();
    let snapshot = tokio::time::timeout(WAIT, async {
        loop {
            snapshots.changed().await.unwrap();
            let now = snapshots.borrow_and_update().clone();
            if now.asked {
                return now;
            }
        }
    })
    .await
    .expect("a read within the wait");
    assert_eq!(snapshot.book.map(|b| b.position), Some(42));
    assert_eq!(snapshot.problem, None);
    drop(feed);
    // The book's measurement alone: never a paper account's.
    let asked: Vec<String> = lab.asked().into_iter().map(|a| a.path).collect();
    assert!(!asked.is_empty());
    assert!(asked.iter().all(|path| path == "/v1/risk"), "{asked:?}");

    // A login the environment does not admit is said as that.
    lab.refuses_the_login();
    let source = galata_desk_core::risk::Source::from(lab.client());
    assert_eq!(source.book().await.unwrap_err(), RiskError::NotAdmitted);
}

#[tokio::test]
async fn strategies_and_algos_are_read_and_an_algo_is_switched_once() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();

    let algos = client.algos().await.unwrap();
    assert_eq!(algos.len(), 2);
    let a1 = &algos[0];
    assert_eq!((a1.account().as_str(), a1.on_paper()), ("paper/p1", true));
    assert_eq!(a1.status.as_ref().unwrap().freshness, "fresh");

    let figures = client.figures(a1, "all", None).await.unwrap();
    assert_eq!(figures.epoch, Some(3));
    assert_eq!(figures.figures.unwrap().total.as_deref(), Some("11.75"));
    assert_eq!(client.holdings(a1).await.unwrap()[0].ticker, "BTC");
    // The opening holding is no fill.
    assert_eq!(client.fills(a1, None).await.unwrap().len(), 1);
    assert!(client.activity("a1", None).await.unwrap().is_some());
    assert_eq!(client.activity("a9", None).await, Ok(None));
    // Oldest first.
    assert_eq!(client.changes("a1").await.unwrap()[0].action, "create");

    let paused = client.switch("a1", Switch::Pause).await.unwrap();
    assert_eq!((paused.changed, paused.cancelled), (true, Some(2)));
    assert_eq!(
        client.switch("a9", Switch::Enable).await,
        Err(MarketsError::NotFound)
    );
    assert_eq!(client.reset("p1", "10000").await.unwrap().epoch, 4);
    let writes: Vec<String> = lab.writes().into_iter().map(|w| w.path).collect();
    assert_eq!(
        writes,
        [
            "/v1/algos/a1/pause",
            "/v1/algos/a9/enable",
            "/v1/paper/accounts/p1/reset"
        ],
        "each write sent once"
    );
}

fn limit(id: &str, side: &str, size: &str, price: &str) -> NewOrder {
    NewOrder {
        client_order_id: id.into(),
        ticker: "BTC".into(),
        side: Some(side.into()),
        size: Some(size.into()),
        price: Some(price.into()),
        ..NewOrder::default()
    }
}

#[tokio::test]
async fn the_desk_reads_where_it_may_trade_and_places_amends_and_cancels_by_id() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();
    let (v, a) = ("hyperliquid", "acct");

    let accounts = client.exec_accounts().await.unwrap();
    assert_eq!(accounts[0].takes_hand_orders(), Ok(()));
    assert_eq!(
        accounts[0].limits.as_ref().unwrap().order_usd.as_deref(),
        Some("1000")
    );
    assert_eq!(
        accounts[1].takes_hand_orders(),
        Err("Only its algos trade this account.")
    );

    // A limit order, and a stop on the position: only what it states is sent.
    let placed = client
        .place(v, a, &limit("d-1", "buy", "0.01", "99000"))
        .await
        .unwrap();
    assert!(!placed.repeat);
    assert_eq!(
        lab.writes()[0].body,
        Some(
            json!({"client_order_id": "d-1", "ticker": "BTC", "side": "buy",
                    "size": "0.01", "price": "99000"})
        )
    );
    let stop = NewOrder {
        client_order_id: "d-2".into(),
        ticker: "BTC".into(),
        kind: Some("stop_loss".into()),
        trigger_price: Some("90000".into()),
        ..NewOrder::default()
    };
    client.place(v, a, &stop).await.unwrap();
    assert_eq!(
        lab.writes()[1].body,
        Some(
            json!({"client_order_id": "d-2", "ticker": "BTC", "type": "stop_loss",
                    "trigger_price": "90000"})
        )
    );
    // The same id again places nothing more.
    let again = client
        .place(v, a, &limit("d-1", "buy", "0.01", "99000"))
        .await
        .unwrap();
    assert!(again.repeat);
    assert_eq!(again.status.as_deref(), Some("open"));

    // Outcomes by id; the stop waits.
    assert_eq!(client.order(v, a, "d-1").await.unwrap().status, "open");
    let waiting = client.order(v, a, "d-2").await.unwrap();
    assert_eq!(waiting.status, "waiting");
    assert_eq!(waiting.kind.as_deref(), Some("stop_loss"));
    assert_eq!(waiting.trigger_price.as_deref(), Some("90000"));
    assert_eq!(client.order(v, a, "d-9").await, Err(MarketsError::NotFound));
    let open = client.open_orders(v, a).await.unwrap();
    assert_eq!(open.orders.len(), 2);
    assert!(!open.orders[0].protective() && open.orders[1].protective());

    // The stop's level changes in place: one amendment, no cancel.
    let before = lab.writes().len();
    client
        .amend(v, a, "d-2", Some("91000"), None)
        .await
        .unwrap();
    let sent = &lab.writes()[before..];
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, "PATCH");
    assert_eq!(sent[0].body, Some(json!({"price": "91000"})));
    assert_eq!(
        client
            .order(v, a, "d-2")
            .await
            .unwrap()
            .trigger_price
            .as_deref(),
        Some("91000")
    );

    // Cancel all leaves the stop unless asked.
    let all = client.cancel_all(v, a, false).await.unwrap();
    assert_eq!((all.protective_left, all.protective_included), (1, false));
    assert_eq!(lab.order_status("d-1").as_deref(), Some("cancelled"));
    assert_eq!(lab.order_status("d-2").as_deref(), Some("waiting"));
    let all = client.cancel_all(v, a, true).await.unwrap();
    assert_eq!((all.protective_left, all.protective_included), (0, true));
    assert_eq!(lab.order_status("d-2").as_deref(), Some("cancelled"));
    // An order no longer open is refused naming its status.
    assert_eq!(
        client.cancel(v, a, "d-1").await,
        Err(MarketsError::Refused("the order is cancelled".into()))
    );

    // Halted: a new order is refused in galata-markets' words; the account says so.
    lab.halt(true);
    assert_eq!(
        client
            .place(v, a, &limit("d-3", "buy", "0.01", "99000"))
            .await,
        Err(MarketsError::Refused(
            "halted: hyperliquid/acct is halted".into()
        ))
    );
    assert_eq!(
        client.exec_accounts().await.unwrap()[0].takes_hand_orders(),
        Err("The account is halted.")
    );
}

#[tokio::test]
async fn what_went_wrong_is_told_apart_and_no_error_carries_an_address() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();
    let cases = [
        (401, json!({"error": "unknown"}), MarketsError::NotAdmitted),
        (403, json!({}), MarketsError::NotGranted),
        (
            403,
            json!({"error": "not yours"}),
            MarketsError::Refused("not yours".into()),
        ),
        (
            410,
            json!({"error": "the oldest held is 7"}),
            MarketsError::Gone("the oldest held is 7".into()),
        ),
        (
            429,
            json!({"error": "rate_limited"}),
            MarketsError::RateLimited(Some("rate_limited".into())),
        ),
        (
            503,
            json!({"error": "the bus is down"}),
            MarketsError::Unavailable(Some("the bus is down".into())),
        ),
        (503, json!({}), MarketsError::Unavailable(None)),
        (500, json!({}), MarketsError::Unexpected { status: 500 }),
    ];
    for (status, body, expected) in cases {
        lab.answers("GET", "/v1/algos", status, body);
        assert_eq!(client.algos().await, Err(expected), "{status}");
    }
    // A write that gets no answer may have gone through; a read simply failed.
    let address = lab.address();
    drop(lab);
    let client = Client::new(address.clone());
    let read = client.algos().await.unwrap_err();
    let write = client.switch("a1", Switch::Disable).await.unwrap_err();
    assert_eq!(read, MarketsError::Unreachable);
    assert_eq!(write, MarketsError::Unanswered);
    for error in [read, write] {
        assert!(!error.to_string().contains("127.0.0.1"), "{error}");
    }
    assert!(!format!("{:?}", MarketsError::Unreachable).contains("http"));
}

#[tokio::test]
async fn a_live_stream_is_read_resumed_after_its_last_event_and_closed_when_dropped() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();
    let accounts = [("hyperliquid".to_string(), "acct".to_string())];

    let mut account = client
        .account_live(&accounts, &["fills"], None)
        .await
        .unwrap();
    let mut market = client
        .market_live(
            "hyperliquid",
            &["BTC".to_string()],
            &["quotes"],
            None,
            Some(40),
        )
        .await
        .unwrap();
    assert_eq!(
        lab.open_streams(),
        [
            "/v1/accounts/live?accounts=hyperliquid/acct&kinds=fills",
            "/v1/live?venue=hyperliquid&tickers=BTC&kinds=quotes"
        ]
    );
    // It resumes after the position named.
    assert_eq!(market.last(), Some(40));

    // Each stream gets its own events, in order, with their positions.
    lab.send(
        "/v1/accounts/live",
        Some(11),
        None,
        json!({"kind": "fills", "trade_id": "t2"}),
    );
    lab.send("/v1/live", Some(41), Some("bar"), json!({"open": "1"}));
    lab.send(
        "/v1/accounts/live",
        Some(12),
        None,
        json!({"kind": "fills", "trade_id": "t3"}),
    );
    let first = tokio::time::timeout(WAIT, account.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!((first.id, first.event.as_str()), (Some(11), "message"));
    assert_eq!(first.data["trade_id"], "t2");
    let second = tokio::time::timeout(WAIT, account.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(second.id, Some(12));
    assert_eq!(account.last(), Some(12));
    let bar = tokio::time::timeout(WAIT, market.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!((bar.id, bar.event.as_str()), (Some(41), "bar"));

    // Dropping a stream closes it at galata-markets.
    drop(account);
    drop(market);
    for _ in 0..100 {
        if lab.open_streams().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        // A stream's close is seen when the stand-in next writes to it.
        lab.send("/v1/", None, None, json!(null));
    }
    assert!(lab.open_streams().is_empty(), "{:?}", lab.open_streams());
    assert_eq!(lab.closed_streams(), 2);

    // A position no longer held is refused, in galata-markets' words.
    lab.answers(
        "GET",
        "/v1/risk/live",
        410,
        json!({"error": "the oldest held is 7"}),
    );
    assert_eq!(
        client.risk_live(Some(1)).await.unwrap_err(),
        MarketsError::Gone("the oldest held is 7".into())
    );
}

#[tokio::test]
async fn the_footer_reads_galata_exec_by_venue_and_the_watcher_through_galata_markets() {
    use galata_desk_core::services::{Exec, Standing, Watcher, exec_of, watcher_of};
    let lab = StandIn::start("lab").await;
    lab.judges(&[
        ("capture:hyperliquid", "well"),
        ("exec:hyperliquid", "down"),
    ]);
    let judged = lab.client().deployment().await.unwrap();
    assert_eq!(
        exec_of(&judged),
        Exec::Venues(vec![("hyperliquid".into(), Standing::Down)])
    );
    lab.judges(&[]);
    assert_eq!(
        exec_of(&lab.client().deployment().await.unwrap()),
        Exec::None
    );

    let watcher = galata_desk_core::watcher::Client::through(lab.client());
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    assert_eq!(watcher_of(&watcher.health().await, now), Watcher::Ok);
    lab.watcher_says(None);
    assert_eq!(
        watcher_of(&watcher.health().await, now),
        Watcher::NotAnswering
    );
}

#[tokio::test]
async fn the_grants_are_read_and_an_older_galata_markets_states_none() {
    let real = StandIn::trading_real_accounts("main").await;
    let grants = real.client().grants().await.unwrap().expect("stated");
    assert_eq!(grants.client, "desk");
    assert!(grants.reads.accounts && grants.reads.risk && grants.algos.switch);
    assert!(grants.execution.halt && !grants.execution.resume);
    assert_eq!(grants.real_orders.len(), 1);

    let paper = StandIn::start("lab").await;
    assert!(
        paper
            .client()
            .grants()
            .await
            .unwrap()
            .unwrap()
            .real_orders
            .is_empty()
    );

    let older = StandIn::start("old").await;
    older.serves_no_grants();
    assert_eq!(older.client().grants().await, Ok(None));
}

#[tokio::test]
async fn roles_makers_and_options_are_read_through_the_client() {
    use galata_desk_core::placed::PlacedBy;
    let lab = StandIn::trading_real_accounts("main").await;
    lab.holds_options();
    let client = lab.client();
    let listed = client.accounts().await.unwrap();
    let role = |alias: &str| {
        listed
            .iter()
            .find(|a| a.alias == alias)
            .and_then(|a| a.role.clone())
    };
    assert_eq!(role("acct").as_deref(), Some("master"));
    assert_eq!(role("acct_s2").as_deref(), Some("sub_account"));
    assert_eq!(role("opts").as_deref(), Some("sub_account"));
    // A fill says who placed it.
    let account = galata_desk_core::model::AccountRef::new("hyperliquid", "acct");
    let read = galata_desk_core::records::read(
        &client,
        &[account],
        &[galata_desk_core::records::Tab::Trades],
        0,
        1_000,
    )
    .await;
    assert_eq!(read.trades[0].placed_by, PlacedBy::Client("desk".into()));
    assert!(!read.trades[0].protective);
    // An option position is counted at delta.
    let now = client
        .account_now_value("derive-xyz", "opts")
        .await
        .unwrap();
    let at = galata_desk_core::model::AccountRef::new("derive-xyz", "opts");
    let (holdings, _, _) = galata_desk_core::book::account_rows(
        &at,
        &now,
        &galata_desk_core::paper::PaperIds::default(),
    );
    let call = &holdings.positions[0];
    assert_eq!(call.usd_equivalent(), Some("3645".parse().unwrap()));
    let put = &holdings.positions[1];
    assert_eq!(put.usd_equivalent(), Some("-3030".parse().unwrap()));
}

#[tokio::test]
async fn an_instruments_class_is_read_and_one_not_stated_is_other() {
    use galata_desk_core::market::feed::AssetClass;
    let lab = StandIn::start("lab").await;
    let listed = lab.client().instruments("hyperliquid").await.unwrap();
    let class = |ticker: &str| {
        AssetClass::of(
            listed
                .iter()
                .find(|i| i.ticker == ticker)
                .unwrap()
                .reference
                .as_ref(),
        )
    };
    assert_eq!(class("BTC"), AssetClass::Crypto);
    assert_eq!(class("ETH"), AssetClass::Other);
}

#[tokio::test]
async fn the_books_net_and_its_sub_books_are_read_through_the_client() {
    let lab = StandIn::start("lab").await;
    let m = lab.client().risk().await.unwrap().measurement;
    assert_eq!(m.net_usd, Some(120.0));
    let books = m.books.expect("sub-books");
    assert_eq!(books.groups[0].name, "Main");
    assert_eq!(books.groups[0].vega, Some(0.0));
    // A sub-book whose vega is not stated reads as not measured.
    assert_eq!(books.groups[1].vega, None);
    assert_eq!(m.limits["max_var_99_usd"].limit, Some(20.0));
}

#[tokio::test]
async fn the_watchers_read_of_the_limits_is_read_and_absent_is_unknown() {
    let lab = StandIn::start("lab").await;
    let watcher = galata_desk_core::watcher::Client::through(lab.client());
    assert_eq!(watcher.health().await.unwrap().limits, None);
    lab.watcher_says(Some(json!({"last_ok_ms": 1,
        "limits": {"read": true, "last_read_ms": 900000, "last_error": null}})));
    let limits = watcher.health().await.unwrap().limits.expect("stated");
    assert_eq!(limits.last_read_ms, Some(900_000));
    assert!(limits.reading(901_000, 60_000));
}

#[tokio::test]
async fn checks_a_change_s_login_and_an_account_s_guard_are_read_through_the_client() {
    // redesign-desk-algos, tasks 3.1 and 3.2: the services lane's shapes.
    let lab = StandIn::start("lab").await;
    let client = lab.client();
    let algos = client.algos().await.unwrap();
    let checks = algos[0].status.as_ref().unwrap().checks.clone().unwrap();
    assert_eq!(checks[0].client_order_id, "a1-r1-4");
    assert_eq!(checks[0].cloid.as_deref(), Some("0x0001"));
    assert_eq!(checks[0].words(), "cancel sent, not confirmed");
    assert!(checks[0].stuck());
    // A runner from before checks: unknown, not none.
    assert_eq!(algos[1].status.as_ref().unwrap().checks, None);

    let changes = client.changes("a1").await.unwrap();
    let by_desk = changes.iter().find(|c| c.by == "desk").unwrap();
    assert_eq!(by_desk.login.as_deref(), Some("owner@example.com"));
    let by_operator = changes.iter().find(|c| c.by == "operator").unwrap();
    assert_eq!(by_operator.login, None);

    let accounts = client.exec_accounts().await.unwrap();
    let guard = accounts[0].guard.clone().unwrap();
    assert_eq!(guard.checked_ms, Some(9_000));
    assert_eq!(
        guard.last_cancelled,
        Some(galata_desk_core::markets::GuardCancel {
            at_ms: 8_000,
            orders: 2
        })
    );
    // No guard reports on it: unknown.
    assert_eq!(accounts[1].guard, None);
}
