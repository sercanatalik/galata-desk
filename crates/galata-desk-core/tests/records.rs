//! History against the stand-in galata-markets (`desk-data-source`): every
//! real account's trades, order updates, funding payments and transfers by
//! kind, a long period asked window by window, a part that could not be
//! read named, and the CSV. Names and figures are invented.

use galata_desk_core::markets::MarketsError;
use galata_desk_core::model::AccountRef;
use galata_desk_core::records::{self, Tab};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::standin::StandIn;
use serde_json::json;

fn accounts() -> Vec<AccountRef> {
    vec![
        AccountRef::new("hyperliquid", "acct"),
        AccountRef::new("hyperliquid", "acct_s2"),
    ]
}

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

#[tokio::test]
async fn every_accounts_records_are_read_by_kind_and_listed_newest_first() {
    let lab = StandIn::start("lab").await;
    let read = records::read(&lab.client(), &accounts(), &Tab::ALL, 0, 100).await;
    assert!(read.unread.is_empty());
    assert!(!read.holds_no_real_account());

    // A fill of each account, each under its own account.
    assert_eq!(read.trades.len(), 2);
    let trade = &read.trades[0];
    assert_eq!(trade.market, "BTC");
    assert_eq!(trade.buy, Some(true));
    assert_eq!(trade.value, dec("4950"));
    assert_eq!(trade.fee, Some(dec("0.4")));
    let whose: Vec<String> = read.trades.iter().map(|t| t.account.label()).collect();
    assert!(whose.contains(&"hyperliquid/acct".to_string()));
    assert!(whose.contains(&"hyperliquid/acct_s2".to_string()));
    let totals = records::trade_totals(&read.trades);
    assert_eq!(totals.volume, dec("9900"));
    assert_eq!(totals.fees, dec("0.8"));
    assert_eq!(totals.other_fees, 0);

    // Each change of an order's status is a row, the newest first.
    let statuses: Vec<&str> = read.orders.iter().map(|o| o.status.as_str()).collect();
    assert_eq!(statuses, ["filled", "open"]);
    assert_eq!(read.orders[0].remaining, Some(Decimal::ZERO));

    // Funding as the venue signs it: negative is paid.
    assert_eq!(read.payments.len(), 2);
    let funding = records::funding_totals(&read.payments);
    assert_eq!(funding.paid, dec("0.24"));
    assert_eq!(funding.received, Decimal::ZERO);
    assert_eq!(funding.net, dec("-0.24"));

    // A transfer whose effect on margin is not known says so: it is not zero.
    let kinds: Vec<&str> = read.transfers.iter().map(|t| t.kind.as_str()).collect();
    assert_eq!(kinds, ["send", "deposit"]);
    let (send, deposit) = (&read.transfers[0], &read.transfers[1]);
    assert_eq!(send.effect, None);
    assert_eq!(send.incoming, None);
    assert_eq!(send.token, "TKNA");
    assert_eq!(send.counterparty.as_deref(), Some("fp-1"));
    assert_eq!(deposit.effect, Some(dec("1000")));
    assert_eq!(deposit.incoming, Some(true));
    assert_eq!(deposit.token, "USDC");

    // Nothing but account history was asked, and nothing was written.
    assert!(lab.writes().is_empty());
    assert!(
        lab.asked()
            .iter()
            .all(|a| a.path.starts_with("/v1/accounts/"))
    );
}

#[tokio::test]
async fn a_long_period_is_asked_one_window_at_a_time_and_nothing_is_listed_twice() {
    let lab = StandIn::start("lab").await;
    let one = [AccountRef::new("hyperliquid", "acct")];
    let read = records::read_stepped(&lab.client(), &one, &[Tab::Orders], 0, 100, 40).await;
    let windows: Vec<String> = lab
        .asked()
        .iter()
        .filter_map(|a| a.path.split_once('?').map(|(_, q)| q.to_string()))
        .collect();
    assert_eq!(windows, ["from=0&to=40", "from=40&to=80", "from=80&to=100"]);
    // One update in the second window and one in the third.
    assert_eq!(read.orders.len(), 2);
    assert!(read.trades.is_empty(), "only the list asked for is read");
}

#[tokio::test]
async fn a_list_that_could_not_be_read_is_named_and_the_rest_is_still_shown() {
    let lab = StandIn::start("lab").await;
    lab.answers(
        "GET",
        "/v1/accounts/hyperliquid/acct_s2/fills",
        422,
        json!({"error": "the window holds more than 200000 rows"}),
    );
    let read = records::read(&lab.client(), &accounts(), &[Tab::Trades], 0, 100).await;
    assert_eq!(read.trades.len(), 1);
    assert_eq!(read.unread.len(), 1);
    assert_eq!(read.unread[0].account.alias, "acct_s2");
    assert_eq!(read.unread[0].tab, Tab::Trades);
    assert!(matches!(read.unread[0].problem, MarketsError::Refused(_)));

    // A later read of that list replaces it and what was said of it.
    let mut held = read;
    let lab = StandIn::start("lab").await;
    let again = records::read(&lab.client(), &accounts(), &[Tab::Trades], 0, 100).await;
    held.take(again, &[Tab::Trades]);
    assert!(held.unread.is_empty());
    assert_eq!(held.trades.len(), 2);
}

#[tokio::test]
async fn with_no_real_account_there_is_no_history_rather_than_an_empty_one() {
    let lab = StandIn::start("lab").await;
    let read = records::read(&lab.client(), &[], &Tab::ALL, 0, 100).await;
    assert!(read.holds_no_real_account());
    assert!(lab.asked().is_empty());
}

#[tokio::test]
async fn each_list_exports_as_csv_with_its_account_and_unknowns_left_empty() {
    let lab = StandIn::start("lab").await;
    let one = [AccountRef::new("hyperliquid", "acct")];
    let read = records::read(&lab.client(), &one, &Tab::ALL, 0, 100).await;

    let trades = records::csv(&read, Tab::Trades);
    let mut lines = trades.lines();
    assert_eq!(
        lines.next().unwrap(),
        "time_utc,venue,account,market,side,direction,price,size,value,fee,fee_token,\
         closed_pnl,liquidity,order_id,trade_id"
    );
    assert_eq!(
        lines.next().unwrap(),
        "1970-01-01T00:00:00.00008Z,hyperliquid,acct,BTC,buy,,99000,0.05,4950,0.4,,0,,501,t1"
    );
    assert_eq!(lines.next(), None);

    let funding = records::csv(&read, Tab::Funding);
    assert_eq!(
        funding.lines().nth(1).unwrap(),
        "1970-01-01T00:00:00.000085Z,hyperliquid,acct,BTC,-0.12,0.05,0.0000125"
    );

    // The effect that is not known, and the direction not stated, are empty.
    let transfers = records::csv(&read, Tab::Transfers);
    assert_eq!(
        transfers.lines().nth(1).unwrap(),
        "1970-01-01T00:00:00.00006Z,hyperliquid,acct,send,TKNA,5,,,fp-1,0.01"
    );
    assert_eq!(
        transfers.lines().nth(2).unwrap(),
        "1970-01-01T00:00:00.00003Z,hyperliquid,acct,deposit,USDC,1000,in,1000,,"
    );

    let orders = records::csv(&read, Tab::Orders);
    assert_eq!(
        orders.lines().nth(1).unwrap(),
        "1970-01-01T00:00:00.00008Z,hyperliquid,acct,BTC,buy,limit,0.05,0,99000,,false,filled,501"
    );
}
