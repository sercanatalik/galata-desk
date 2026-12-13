//! **The whole book**: every real account the open environment's
//! galata-markets serves, read together (`desk-data-source`).
//!
//! The reader gives the Portfolio section the same [`Snapshot`] the venue
//! feed gave it for one wallet, with each row naming its account and the
//! equity summed. A paper account is never part of it: its rows are not
//! read and its figures are in no total.
//!
//! Each account's state is read whole, then read again whenever the account
//! live stream says something of it changed, and at an interval besides, so
//! a stream that went quiet does not leave the figures standing.

use std::collections::BTreeMap;
use std::str::FromStr;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use reqwest::Method;
use rust_decimal::Decimal;
use serde_json::Value;
use tokio::sync::{Notify, watch};
use tokio::task::JoinHandle;

use crate::feed::{Section, Snapshot};
use crate::markets::data::Account;
use crate::markets::{Client, MarketsError};
use crate::model::{AccountRef, Collateral, Holdings, OrderRow};
use crate::paper::{PaperIds, holdings_of};

/// How often every account is read whether or not the stream spoke.
pub const EVERY: Duration = Duration::from_secs(15);
/// How long after the stream ends, or cannot be opened, it is tried again.
const AGAIN: Duration = Duration::from_secs(3);

/// One real account of the book, as last read.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountState {
    pub account: AccountRef,
    /// The venue's own name for it, where it has one.
    pub name: Option<String>,
    /// `master` or `sub_account`, where galata-markets states it.
    pub role: Option<String>,
    /// Its account value; `None` until it has been read, or where
    /// galata-markets holds no margin state of it.
    pub equity: Option<Decimal>,
    /// Its margin in use, what it could withdraw and its total notional,
    /// each `None` where its margin state does not state it.
    pub margin_used: Option<Decimal>,
    pub withdrawable: Option<Decimal>,
    pub notional: Option<Decimal>,
    /// The kinds galata-markets holds nowhere for it: unknown, never empty.
    pub absent: Vec<String>,
    /// Why its newest read failed; its rows are then as last read.
    pub problem: Option<MarketsError>,
    /// When galata-markets last read the oldest of its state kinds from
    /// the venue: how old its figures are. `None` where it states no time.
    pub read_micros: Option<i64>,
}

/// How old an account's state may be before its figures are shown as stale
/// (`desk-data-source`, "A figure states its age when it is old").
pub const STATE_ALLOWANCE_MICROS: i64 = 5 * 60 * 1_000_000;

impl AccountState {
    /// The age of its figures in seconds at `now_micros`, once they are
    /// older than the allowance.
    pub fn stale_secs(&self, now_micros: i64) -> Option<u64> {
        let age = now_micros - self.read_micros?;
        (age > STATE_ALLOWANCE_MICROS).then_some((age / 1_000_000) as u64)
    }
}

/// The accounts the book is made of.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Book {
    /// The real accounts, in the order galata-markets lists them.
    pub accounts: Vec<AccountState>,
    /// How many paper accounts the environment holds beside them. They are
    /// not shown here.
    pub paper: usize,
}

impl Book {
    /// The environment holds no real account: there is no book to show,
    /// which is not a flat book.
    pub fn holds_no_real_account(&self) -> bool {
        self.accounts.is_empty()
    }

    /// The book's value: the sum over the accounts read. `None` until one
    /// has been.
    pub fn equity(&self) -> Option<Decimal> {
        let read: Vec<Decimal> = self.accounts.iter().filter_map(|a| a.equity).collect();
        (!read.is_empty()).then(|| read.into_iter().sum())
    }

    /// The margin in use across the accounts that state it.
    pub fn margin_used(&self) -> Option<Decimal> {
        let read: Vec<Decimal> = self.accounts.iter().filter_map(|a| a.margin_used).collect();
        (!read.is_empty()).then(|| read.into_iter().sum())
    }

    /// The accounts whose value is not in [`Book::equity`], by label.
    pub fn unread(&self) -> Vec<String> {
        self.accounts
            .iter()
            .filter(|a| a.equity.is_none())
            .map(|a| a.account.label())
            .collect()
    }
}

fn dec(row: &Value, field: &str) -> Option<Decimal> {
    match &row[field] {
        Value::String(s) => Decimal::from_str(s).ok(),
        Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

fn rows<'a>(now: &'a Value, kind: &str) -> &'a [Value] {
    now["kinds"][kind]["rows"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Whether a position row is an option's: as galata-markets states its
/// instrument's type, or by the option fields it carries.
fn is_option(row: &Value) -> bool {
    row["instrument_type"].as_str() == Some("option")
        || row["contract_type"].as_str() == Some("option")
        || row["option_type"].is_string()
}

/// One account's holdings and open orders from its `/now` answer, each row
/// naming the account.
pub fn account_rows(
    account: &AccountRef,
    now: &Value,
    ids: &PaperIds,
) -> (Holdings, Vec<OrderRow>, Margin) {
    let (mut holdings, mut orders) = holdings_of(now, ids);
    // A real account states what a paper one does not.
    for (position, row) in holdings.positions.iter_mut().zip(rows(now, "positions")) {
        position.account = Some(account.clone());
        position.liquidation = dec(row, "liquidation_price");
        if let Some(leverage) = dec(row, "leverage") {
            position.leverage = u32::try_from(leverage.round().mantissa()).unwrap_or(0);
        }
        if row["mode"].as_str() == Some("isolated") {
            position.mode = crate::model::MarginMode::Isolated;
        }
        // An option is counted at delta (`redesign-desk-portfolio` D3): its
        // per-unit delta and its underlying's mark, each where stated.
        if is_option(row) {
            position.option = Some(crate::model::OptionDelta {
                delta: dec(row, "delta"),
                underlying_mark: dec(row, "underlying_mark").or_else(|| dec(row, "index_price")),
            });
        }
    }
    for balance in &mut holdings.balances {
        balance.account = Some(account.clone());
    }
    for (order, row) in orders.iter_mut().zip(rows(now, "orders")) {
        order.account = Some(account.clone());
        order.client_id = row["client_id"]
            .as_str()
            .filter(|id| !id.is_empty())
            .map(str::to_string);
        // The type in the venue's own words: `Limit`, `Take Profit Market`.
        if let Some(kind) = row["order_type"].as_str().filter(|k| !k.is_empty()) {
            let mut letters = kind.chars();
            order.kind = match letters.next() {
                Some(first) => first.to_uppercase().chain(letters).collect(),
                None => String::new(),
            };
        }
        order.trigger_px = dec(row, "trigger_price");
        let waits = row["is_trigger"].as_bool().unwrap_or(false) || order.trigger_px.is_some();
        if waits {
            order.trigger = row["trigger_condition"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(str::to_string)
                .or_else(|| order.trigger_px.map(|px| format!("Trigger at {px}")));
            // A trigger order has no time in force of its own.
            order.tif = None;
        }
        // Acting on an order is the order ticket's, through galata-markets.
        order.amendable = false;
    }
    // No margin row is an unknown value, not a value of zero.
    let margin = rows(now, "margin").first();
    let stated = |field: &str| margin.and_then(|row| dec(row, field));
    (
        holdings,
        orders,
        Margin {
            equity: stated("account_value"),
            used: stated("margin_used"),
            withdrawable: stated("withdrawable"),
            notional: stated("total_notional"),
        },
    )
}

/// What an account's margin state says, each figure where it is stated.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Margin {
    pub equity: Option<Decimal>,
    pub used: Option<Decimal>,
    pub withdrawable: Option<Decimal>,
    pub notional: Option<Decimal>,
}

/// The rows of every account read, as one.
fn together(
    read: &BTreeMap<AccountRef, (Holdings, Vec<OrderRow>)>,
    book: &Book,
) -> (Holdings, Vec<OrderRow>) {
    let mut holdings = Holdings {
        positions: Vec::new(),
        balances: Vec::new(),
        perps_equity: Decimal::ZERO,
        spot_equity: Decimal::ZERO,
        collateral: Collateral::Separate,
    };
    let mut orders = Vec::new();
    // In the order galata-markets lists the accounts.
    for state in &book.accounts {
        let Some((h, o)) = read.get(&state.account) else {
            continue;
        };
        holdings.positions.extend(h.positions.iter().cloned());
        holdings.balances.extend(h.balances.iter().cloned());
        holdings.perps_equity += h.perps_equity;
        holdings.spot_equity += h.spot_equity;
        orders.extend(o.iter().cloned());
    }
    (holdings, orders)
}

fn venue_error(e: &MarketsError) -> String {
    e.to_string()
}

/// One read of the whole book into `next`, keeping what an account that
/// could not be read last gave.
async fn read(
    client: &Client,
    ids: &PaperIds,
    kept: &mut BTreeMap<AccountRef, (Holdings, Vec<OrderRow>)>,
    next: &mut Snapshot,
) -> Vec<Account> {
    let listed = match client.accounts().await {
        Ok(listed) => listed,
        Err(e) => {
            let e = venue_error(&e);
            next.holdings.error = Some(e.clone());
            next.orders.error = Some(e);
            return Vec::new();
        }
    };
    let was = next.book.take().unwrap_or_default();
    let real: Vec<Account> = listed.iter().filter(|a| !a.paper).cloned().collect();
    let mut book = Book {
        accounts: Vec::new(),
        paper: listed.len() - real.len(),
    };
    kept.retain(|account, _| {
        real.iter()
            .any(|a| a.venue == account.venue && a.alias == account.alias)
    });
    let mut failed = None;
    for account in &real {
        let at = AccountRef::new(&account.venue, &account.alias);
        let before = was.accounts.iter().find(|a| a.account == at);
        let path = format!("/v1/accounts/{}/{}/now", account.venue, account.alias);
        let state = match client.json(Method::GET, &path, None).await {
            Ok(now) => {
                let (holdings, orders, margin) = account_rows(&at, &now, ids);
                kept.insert(at.clone(), (holdings, orders));
                AccountState {
                    account: at,
                    name: account.name.clone(),
                    role: account.role.clone(),
                    equity: margin.equity,
                    margin_used: margin.used,
                    withdrawable: margin.withdrawable,
                    notional: margin.notional,
                    absent: now["absent"]
                        .as_array()
                        .map(|kinds| {
                            kinds
                                .iter()
                                .filter_map(|k| k.as_str().map(str::to_string))
                                .collect()
                        })
                        .unwrap_or_default(),
                    problem: None,
                    // The oldest of the kinds it holds: a figure is as old
                    // as the read it came from.
                    read_micros: now["kinds"].as_object().and_then(|kinds| {
                        kinds
                            .values()
                            .filter_map(|set| set["read_micros"].as_i64())
                            .min()
                    }),
                }
            }
            Err(e) => {
                failed = Some(venue_error(&e));
                AccountState {
                    account: at,
                    name: account.name.clone(),
                    role: account.role.clone(),
                    // As last read: old, and said to be.
                    equity: before.and_then(|a| a.equity),
                    margin_used: before.and_then(|a| a.margin_used),
                    withdrawable: before.and_then(|a| a.withdrawable),
                    notional: before.and_then(|a| a.notional),
                    absent: before.map(|a| a.absent.clone()).unwrap_or_default(),
                    problem: Some(e),
                    read_micros: before.and_then(|a| a.read_micros),
                }
            }
        };
        book.accounts.push(state);
    }
    let (holdings, orders) = together(kept, &book);
    let at = Some(SystemTime::now());
    // An account that could not be read leaves the sections marked: what
    // they show of it is as last read.
    next.holdings = Section {
        data: Some(holdings),
        fetched_at: if failed.is_none() {
            at
        } else {
            next.holdings.fetched_at
        },
        error: failed.clone(),
    };
    next.orders = Section {
        data: Some(orders),
        fetched_at: if failed.is_none() {
            at
        } else {
            next.orders.fetched_at
        },
        error: failed,
    };
    next.book = Some(book);
    real
}

/// The live stream's task, stopped when it is let go: the reader's own task
/// is stopped from outside, and takes its stream with it.
struct Stream(JoinHandle<()>);

impl Drop for Stream {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// A running reader of the whole book. Dropping it stops the reading and
/// closes the live stream.
pub struct BookFeed {
    snapshots: watch::Receiver<Snapshot>,
    ids: PaperIds,
    refresh: Arc<Notify>,
    task: JoinHandle<()>,
}

impl BookFeed {
    /// Read the book now, on every change the live stream tells of, and
    /// every [`EVERY`], on the current Tokio runtime.
    pub fn start(client: Client) -> Self {
        Self::start_every(client, EVERY)
    }

    /// The same, at another interval (for tests).
    pub fn start_every(client: Client, every: Duration) -> Self {
        let (tx, snapshots) = watch::channel(Snapshot::default());
        let ids = PaperIds::default();
        let refresh = Arc::new(Notify::new());
        let (task_ids, wake) = (ids.clone(), refresh.clone());
        let task = tokio::spawn(async move {
            let mut kept = BTreeMap::new();
            // The live stream of the accounts read, and which they were.
            let mut live: Option<(Vec<(String, String)>, Stream)> = None;
            loop {
                let mut next = tx.borrow().clone();
                let real = read(&client, &task_ids, &mut kept, &mut next).await;
                let accounts: Vec<(String, String)> = real
                    .iter()
                    .map(|a| (a.venue.clone(), a.alias.clone()))
                    .collect();
                // One stream for the accounts as they are now listed.
                if live
                    .as_ref()
                    .is_none_or(|(of, task)| *of != accounts || task.0.is_finished())
                {
                    live = None;
                    if !accounts.is_empty() {
                        let (client, wake, of) = (client.clone(), wake.clone(), accounts.clone());
                        let task = tokio::spawn(async move {
                            let Ok(mut stream) = client.account_live(&of, &[], None).await else {
                                tokio::time::sleep(AGAIN).await;
                                return;
                            };
                            // Whatever it says, the account is read again
                            // whole: the stream says that, not what.
                            while let Ok(Some(_)) = stream.next().await {
                                wake.notify_one();
                            }
                            tokio::time::sleep(AGAIN).await;
                        });
                        live = Some((accounts, Stream(task)));
                    }
                }
                if tx.send(next).is_err() {
                    break;
                }
                tokio::select! {
                    _ = tokio::time::sleep(every) => {}
                    _ = wake.notified() => {}
                }
            }
        });
        Self {
            snapshots,
            ids,
            refresh,
            task,
        }
    }

    pub fn snapshots(&self) -> watch::Receiver<Snapshot> {
        self.snapshots.clone()
    }

    /// The numbers the rows carry for galata-markets' order ids.
    pub fn ids(&self) -> PaperIds {
        self.ids.clone()
    }

    /// Read again now.
    pub fn refresh(&self) {
        self.refresh.notify_one();
    }
}

impl Drop for BookFeed {
    fn drop(&mut self) {
        self.task.abort();
    }
}
