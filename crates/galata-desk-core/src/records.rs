//! What the book's accounts did, as History lists it (`desk-data-source`):
//! trades, order updates, funding payments and transfers of every real
//! account of the open environment, read from its galata-markets by kind.
//! Nothing is asked of a venue.
//!
//! galata-markets answers at most 31 days of one kind per request, so a
//! longer period is read window by window. An account or kind that could
//! not be read is named and the rest is still shown: a missing part is
//! never an empty one.

use rust_decimal::Decimal;
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::markets::{Client, MarketsError};
use crate::model::AccountRef;

const DAY: i64 = 86_400_000_000;

/// The most galata-markets answers of one kind in one request.
pub const WINDOW: i64 = 31 * DAY;

/// How far back History looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Period {
    Day,
    /// History opens on the last 7 days (`redesign-desk-history`).
    #[default]
    Week,
    Month,
    Quarter,
}

impl Period {
    pub const ALL: [Period; 4] = [Period::Day, Period::Week, Period::Month, Period::Quarter];

    pub fn label(self) -> &'static str {
        match self {
            Period::Day => "24H",
            Period::Week => "7D",
            Period::Month => "30D",
            Period::Quarter => "90D",
        }
    }

    pub fn span_micros(self) -> i64 {
        match self {
            Period::Day => DAY,
            Period::Week => 7 * DAY,
            Period::Month => 30 * DAY,
            Period::Quarter => 90 * DAY,
        }
    }
}

/// One of History's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Tab {
    #[default]
    Trades,
    Orders,
    Funding,
    Transfers,
}

impl Tab {
    pub const ALL: [Tab; 4] = [Tab::Trades, Tab::Orders, Tab::Funding, Tab::Transfers];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Trades => "Fills",
            Tab::Orders => "Orders",
            Tab::Funding => "Funding payments",
            Tab::Transfers => "Transfers",
        }
    }

    /// The account history kind galata-markets serves it as.
    pub fn kind(self) -> &'static str {
        match self {
            Tab::Trades => "fills",
            Tab::Orders => "order_updates",
            Tab::Funding => "funding_payments",
            Tab::Transfers => "ledger_updates",
        }
    }
}

/// One fill.
#[derive(Debug, Clone, PartialEq)]
pub struct Trade {
    pub account: AccountRef,
    pub at_micros: i64,
    pub market: String,
    /// Whether it bought; `None` where the side is not one this desk knows.
    pub buy: Option<bool>,
    /// The venue's own words (`Open Long`), where it gave any.
    pub direction: Option<String>,
    pub price: Decimal,
    pub size: Decimal,
    pub value: Decimal,
    pub fee: Option<Decimal>,
    /// The token the fee was charged in, where the venue named one.
    pub fee_token: Option<String>,
    pub closed_pnl: Option<Decimal>,
    /// Whether it took liquidity, where the venue says.
    pub taker: Option<bool>,
    pub order_id: String,
    pub trade_id: String,
    /// Who placed its order, as galata-markets states it.
    pub placed_by: crate::placed::PlacedBy,
    /// A protective order's fill.
    pub protective: bool,
}

/// One change of an order's status.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderUpdate {
    pub account: AccountRef,
    pub at_micros: i64,
    pub market: String,
    pub buy: Option<bool>,
    /// The order's type, in the venue's words.
    pub kind: String,
    pub size: Option<Decimal>,
    pub remaining: Option<Decimal>,
    pub price: Option<Decimal>,
    pub trigger_price: Option<Decimal>,
    pub reduce_only: bool,
    /// The status, in the venue's words; empty where it stated none.
    pub status: String,
    pub order_id: String,
    /// Who placed it, as galata-markets states it.
    pub placed_by: crate::placed::PlacedBy,
    pub protective: bool,
}

/// Funding one position paid or received in one settlement.
#[derive(Debug, Clone, PartialEq)]
pub struct Payment {
    pub account: AccountRef,
    pub at_micros: i64,
    pub market: String,
    /// As the venue signs it: negative when the position paid.
    pub usdc: Decimal,
    pub size: Option<Decimal>,
    pub rate: Option<Decimal>,
}

/// A deposit, withdrawal, transfer or other ledger update.
#[derive(Debug, Clone, PartialEq)]
pub struct Transfer {
    pub account: AccountRef,
    pub at_micros: i64,
    /// The venue's type, verbatim.
    pub kind: String,
    /// The token moved; USDC where the venue named none.
    pub token: String,
    pub amount: Option<Decimal>,
    /// Whether it came in; `None` where the venue's answer does not say.
    pub incoming: Option<bool>,
    /// What it did to perp margin; `None` where that is not known.
    pub effect: Option<Decimal>,
    /// The other side: one of the book's accounts by alias, or anyone
    /// else's fingerprint. Never an address.
    pub counterparty: Option<String>,
    pub fee: Option<Decimal>,
}

/// A list of one account that could not be read.
#[derive(Debug, Clone, PartialEq)]
pub struct Unread {
    pub account: AccountRef,
    pub tab: Tab,
    pub problem: MarketsError,
}

/// Every account's records over a window, newest first.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Records {
    pub trades: Vec<Trade>,
    pub orders: Vec<OrderUpdate>,
    pub payments: Vec<Payment>,
    pub transfers: Vec<Transfer>,
    pub unread: Vec<Unread>,
    /// The accounts asked: none means the environment holds no real one.
    pub accounts: usize,
    /// Each account listed, with when its ledger last read its events.
    pub listed: Vec<(AccountRef, Option<i64>)>,
    pub from_micros: i64,
    pub read_micros: i64,
}

fn dec(row: &Value, field: &str) -> Option<Decimal> {
    match &row[field] {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

fn text(row: &Value, field: &str) -> Option<String> {
    row[field]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn buys(row: &Value) -> Option<bool> {
    match row["side"].as_str() {
        Some("bid") => Some(true),
        Some("ask") => Some(false),
        _ => None,
    }
}

/// The market a row names: its ticker, under its dex where it has one.
fn market(row: &Value) -> String {
    let ticker = row["ticker"].as_str().unwrap_or_default();
    match row["dex"].as_str().filter(|d| !d.is_empty()) {
        Some(dex) => format!("{dex}:{ticker}"),
        None => ticker.to_string(),
    }
}

fn at(row: &Value) -> i64 {
    row["at_micros"]
        .as_i64()
        .or_else(|| row["recv_micros"].as_i64())
        .unwrap_or_default()
}

fn trade(account: &AccountRef, row: &Value) -> Option<Trade> {
    let (price, size) = (dec(row, "price")?, dec(row, "size")?);
    Some(Trade {
        account: account.clone(),
        at_micros: at(row),
        market: market(row),
        buy: buys(row),
        direction: text(row, "direction"),
        price,
        size,
        value: price * size,
        fee: dec(row, "fee"),
        fee_token: text(row, "fee_token"),
        closed_pnl: dec(row, "closed_pnl"),
        taker: row["crossed"].as_bool(),
        order_id: text(row, "order_id").unwrap_or_default(),
        trade_id: text(row, "trade_id").unwrap_or_default(),
        placed_by: crate::placed::PlacedBy::of(row),
        protective: crate::placed::protective(row),
    })
}

fn order(account: &AccountRef, row: &Value) -> Option<OrderUpdate> {
    Some(OrderUpdate {
        account: account.clone(),
        at_micros: at(row),
        market: market(row),
        buy: buys(row),
        kind: text(row, "order_type").unwrap_or_default(),
        size: dec(row, "size"),
        remaining: dec(row, "remaining"),
        price: dec(row, "limit_price"),
        trigger_price: dec(row, "trigger_price"),
        reduce_only: row["reduce_only"].as_bool().unwrap_or(false),
        status: text(row, "status").unwrap_or_default(),
        order_id: text(row, "order_id")?,
        placed_by: crate::placed::PlacedBy::of(row),
        protective: crate::placed::protective(row),
    })
}

fn payment(account: &AccountRef, row: &Value) -> Option<Payment> {
    Some(Payment {
        account: account.clone(),
        at_micros: at(row),
        market: market(row),
        usdc: dec(row, "usdc")?,
        size: dec(row, "size"),
        rate: dec(row, "rate"),
    })
}

fn transfer(account: &AccountRef, row: &Value) -> Option<Transfer> {
    Some(Transfer {
        account: account.clone(),
        at_micros: at(row),
        kind: text(row, "update_kind")?,
        token: text(row, "token").unwrap_or_else(|| "USDC".into()),
        amount: dec(row, "amount"),
        incoming: match row["direction"].as_str() {
            Some("in") => Some(true),
            Some("out") => Some(false),
            _ => None,
        },
        // An effect that is not known is not a zero effect.
        effect: if row["effect_known"].as_bool() == Some(true) {
            dec(row, "effect_usdc")
        } else {
            None
        },
        counterparty: text(row, "counterparty"),
        fee: dec(row, "fee"),
    })
}

/// One list of one account over `[from, to)`, asked `step` at a time.
async fn rows_of(
    client: &Client,
    account: &AccountRef,
    tab: Tab,
    (from, to): (i64, i64),
    step: i64,
) -> Result<Vec<Value>, MarketsError> {
    let mut rows = Vec::new();
    let mut start = from;
    while start < to {
        let end = (start + step).min(to);
        let read = client
            .account_history(&account.venue, &account.alias, tab.kind(), start, end)
            .await?;
        rows.extend(read.rows);
        start = end;
    }
    Ok(rows)
}

/// `tabs` of every account over `[from_micros, now_micros)`.
pub async fn read(
    client: &Client,
    accounts: &[AccountRef],
    tabs: &[Tab],
    from_micros: i64,
    now_micros: i64,
) -> Records {
    read_stepped(client, accounts, tabs, from_micros, now_micros, WINDOW).await
}

/// [`read`], asking `step` microseconds at a time.
pub async fn read_stepped(
    client: &Client,
    accounts: &[AccountRef],
    tabs: &[Tab],
    from_micros: i64,
    now_micros: i64,
    step: i64,
) -> Records {
    let mut records = Records {
        accounts: accounts.len(),
        from_micros,
        read_micros: now_micros,
        ..Records::default()
    };
    for account in accounts {
        for &tab in tabs {
            let rows = match rows_of(client, account, tab, (from_micros, now_micros), step).await {
                Ok(rows) => rows,
                Err(problem) => {
                    records.unread.push(Unread {
                        account: account.clone(),
                        tab,
                        problem,
                    });
                    continue;
                }
            };
            let rows = rows.iter();
            match tab {
                Tab::Trades => records
                    .trades
                    .extend(rows.filter_map(|r| trade(account, r))),
                Tab::Orders => records
                    .orders
                    .extend(rows.filter_map(|r| order(account, r))),
                Tab::Funding => records
                    .payments
                    .extend(rows.filter_map(|r| payment(account, r))),
                Tab::Transfers => records
                    .transfers
                    .extend(rows.filter_map(|r| transfer(account, r))),
            }
        }
    }
    // Newest first, the accounts mixed.
    records
        .trades
        .sort_by_key(|r| std::cmp::Reverse(r.at_micros));
    records
        .orders
        .sort_by_key(|r| std::cmp::Reverse(r.at_micros));
    records
        .payments
        .sort_by_key(|r| std::cmp::Reverse(r.at_micros));
    records
        .transfers
        .sort_by_key(|r| std::cmp::Reverse(r.at_micros));
    records
}

impl Records {
    /// Whether the environment holds no real account: there is no history
    /// to show, which is not a history with nothing in it.
    pub fn holds_no_real_account(&self) -> bool {
        self.accounts == 0
    }

    /// Replace `tabs`' lists with `newer`'s, which was read for them.
    pub fn take(&mut self, newer: Records, tabs: &[Tab]) {
        self.unread.retain(|u| !tabs.contains(&u.tab));
        self.unread.extend(newer.unread);
        for tab in tabs {
            match tab {
                Tab::Trades => self.trades = newer.trades.clone(),
                Tab::Orders => self.orders = newer.orders.clone(),
                Tab::Funding => self.payments = newer.payments.clone(),
                Tab::Transfers => self.transfers = newer.transfers.clone(),
            }
        }
        self.accounts = newer.accounts;
        self.from_micros = newer.from_micros;
        self.read_micros = newer.read_micros;
    }

    pub fn rows(&self, tab: Tab) -> usize {
        match tab {
            Tab::Trades => self.trades.len(),
            Tab::Orders => self.orders.len(),
            Tab::Funding => self.payments.len(),
            Tab::Transfers => self.transfers.len(),
        }
    }
}

/// What the listed trades come to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TradeTotals {
    pub volume: Decimal,
    /// Fees charged in USDC.
    pub fees: Decimal,
    /// Trades whose fee was charged in another token, left out of `fees`.
    pub other_fees: usize,
    pub closed_pnl: Decimal,
}

impl Records {
    /// What one account did: every list narrowed to it.
    pub fn only(&self, account: &AccountRef) -> Records {
        Records {
            trades: self
                .trades
                .iter()
                .filter(|t| &t.account == account)
                .cloned()
                .collect(),
            orders: self
                .orders
                .iter()
                .filter(|o| &o.account == account)
                .cloned()
                .collect(),
            payments: self
                .payments
                .iter()
                .filter(|p| &p.account == account)
                .cloned()
                .collect(),
            transfers: self
                .transfers
                .iter()
                .filter(|t| &t.account == account)
                .cloned()
                .collect(),
            unread: self
                .unread
                .iter()
                .filter(|u| &u.account == account)
                .cloned()
                .collect(),
            accounts: 1,
            listed: self
                .listed
                .iter()
                .filter(|(a, _)| a == account)
                .cloned()
                .collect(),
            from_micros: self.from_micros,
            read_micros: self.read_micros,
        }
    }
}

pub fn trade_totals(trades: &[Trade]) -> TradeTotals {
    let mut totals = TradeTotals::default();
    for t in trades {
        totals.volume += t.value;
        totals.closed_pnl += t.closed_pnl.unwrap_or_default();
        match (t.fee, t.fee_token.as_deref()) {
            (Some(fee), None | Some("USDC")) => totals.fees += fee,
            (Some(_), Some(_)) => totals.other_fees += 1,
            (None, _) => {}
        }
    }
    totals
}

/// What the listed funding payments come to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FundingTotals {
    pub paid: Decimal,
    pub received: Decimal,
    pub net: Decimal,
}

pub fn funding_totals(payments: &[Payment]) -> FundingTotals {
    let mut totals = FundingTotals::default();
    for p in payments {
        if p.usdc.is_sign_negative() {
            totals.paid += -p.usdc;
        } else {
            totals.received += p.usdc;
        }
        totals.net += p.usdc;
    }
    totals
}

/// A time as ISO 8601 in UTC: `2026-11-19T15:14:38Z`.
pub fn utc(at_micros: i64) -> String {
    OffsetDateTime::from_unix_timestamp_nanos(at_micros as i128 * 1_000)
        .ok()
        .and_then(|t| t.format(&Rfc3339).ok())
        .unwrap_or_default()
}

/// One field, quoted when it holds a comma, a quote or a line break.
fn field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_string()
    }
}

fn num(d: Option<Decimal>) -> String {
    d.map(|d| d.normalize().to_string()).unwrap_or_default()
}

fn side(buy: Option<bool>) -> String {
    match buy {
        Some(true) => "buy".into(),
        Some(false) => "sell".into(),
        None => String::new(),
    }
}

fn written(header: &[&str], lines: impl IntoIterator<Item = Vec<String>>) -> String {
    let mut out = header.join(",");
    out.push('\n');
    for line in lines {
        out.push_str(&line.iter().map(|f| field(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

/// `tab`'s rows as CSV: one header line, one line per row, full precision,
/// signed amounts, times in UTC, an unknown figure left empty.
pub fn csv(records: &Records, tab: Tab) -> String {
    let who = |a: &AccountRef| vec![a.venue.clone(), a.alias.clone()];
    match tab {
        Tab::Trades => written(
            &[
                "time_utc",
                "venue",
                "account",
                "market",
                "side",
                "direction",
                "price",
                "size",
                "value",
                "fee",
                "fee_token",
                "closed_pnl",
                "liquidity",
                "order_id",
                "trade_id",
            ],
            records.trades.iter().map(|t| {
                let mut line = vec![utc(t.at_micros)];
                line.extend(who(&t.account));
                line.extend([
                    t.market.clone(),
                    side(t.buy),
                    t.direction.clone().unwrap_or_default(),
                    num(Some(t.price)),
                    num(Some(t.size)),
                    num(Some(t.value)),
                    num(t.fee),
                    t.fee_token.clone().unwrap_or_default(),
                    num(t.closed_pnl),
                    match t.taker {
                        Some(true) => "taker".into(),
                        Some(false) => "maker".into(),
                        None => String::new(),
                    },
                    t.order_id.clone(),
                    t.trade_id.clone(),
                ]);
                line
            }),
        ),
        Tab::Orders => written(
            &[
                "time_utc",
                "venue",
                "account",
                "market",
                "side",
                "type",
                "size",
                "remaining",
                "price",
                "trigger_price",
                "reduce_only",
                "status",
                "order_id",
            ],
            records.orders.iter().map(|o| {
                let mut line = vec![utc(o.at_micros)];
                line.extend(who(&o.account));
                line.extend([
                    o.market.clone(),
                    side(o.buy),
                    o.kind.clone(),
                    num(o.size),
                    num(o.remaining),
                    num(o.price),
                    num(o.trigger_price),
                    o.reduce_only.to_string(),
                    o.status.clone(),
                    o.order_id.clone(),
                ]);
                line
            }),
        ),
        Tab::Funding => written(
            &[
                "time_utc",
                "venue",
                "account",
                "market",
                "usdc",
                "position_size",
                "rate",
            ],
            records.payments.iter().map(|p| {
                let mut line = vec![utc(p.at_micros)];
                line.extend(who(&p.account));
                line.extend([
                    p.market.clone(),
                    num(Some(p.usdc)),
                    num(p.size),
                    num(p.rate),
                ]);
                line
            }),
        ),
        Tab::Transfers => written(
            &[
                "time_utc",
                "venue",
                "account",
                "type",
                "token",
                "amount",
                "direction",
                "margin_effect_usdc",
                "counterparty",
                "fee",
            ],
            records.transfers.iter().map(|t| {
                let mut line = vec![utc(t.at_micros)];
                line.extend(who(&t.account));
                line.extend([
                    t.kind.clone(),
                    t.token.clone(),
                    num(t.amount),
                    match t.incoming {
                        Some(true) => "in".into(),
                        Some(false) => "out".into(),
                        None => String::new(),
                    },
                    num(t.effect),
                    t.counterparty.clone().unwrap_or_default(),
                    num(t.fee),
                ]);
                line
            }),
        ),
    }
}

/// `tabs` of every real account the environment holds, over
/// `[from_micros, now_micros)`. A paper account is not part of the book and
/// is never read here.
pub async fn read_book(
    client: &Client,
    tabs: &[Tab],
    from_micros: i64,
    now_micros: i64,
) -> Result<Records, MarketsError> {
    let listed: Vec<(AccountRef, Option<i64>)> = client
        .accounts()
        .await?
        .iter()
        .filter(|a| !a.paper)
        .map(|a| (AccountRef::new(&a.venue, &a.alias), a.events_read_micros))
        .collect();
    let real: Vec<AccountRef> = listed.iter().map(|(a, _)| a.clone()).collect();
    let mut records = read(client, &real, tabs, from_micros, now_micros).await;
    records.listed = listed;
    Ok(records)
}
