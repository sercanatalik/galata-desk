//! **The book over time**: its value and its PnL, from the account PnL
//! history the open environment's galata-markets serves (kind
//! `pnl_history`), summed over the real accounts.
//!
//! The ledger answers for at most 31 days at a time, so that is how far
//! back this reads; the periods offered are within it. Each account's
//! points are read once and the period is cut from them here.
//!
//! * **Value** is each account's stated value at the point.
//! * **PnL** is read only from a window whose PnL runs from the account's
//!   start, so that points written by different reads share one base; the
//!   chart shows the change in it since the period's first point. A window
//!   that restarts with every read (a day, a week) cannot be joined across
//!   reads, and is not used for it. An account that states no such window
//!   has no PnL series, and is named.
//!
//! The book's series has a point only where every account that has history
//! has one at or before it: a sum that left an account out would read as a
//! loss of that account's value.

use std::collections::BTreeSet;
use std::str::FromStr;

use rust_decimal::Decimal;
use serde_json::Value;

use crate::markets::{Client, MarketsError};
use crate::model::{AccountRef, Period};

const DAY: i64 = 86_400_000_000;
/// The longest window the ledger answers for.
pub const REACH: i64 = 31 * DAY;
/// The window whose PnL runs from the account's start.
const LIFETIME: &str = "allTime";

/// The periods the chart offers: those the ledger can be asked for whole.
pub const PERIODS: [Period; 3] = [Period::Day, Period::Week, Period::Month];

fn span(period: Period) -> i64 {
    match period {
        Period::Day => DAY,
        Period::Week => 7 * DAY,
        // As far as the ledger answers for.
        Period::Month | Period::AllTime => 30 * DAY,
    }
}

/// A figure and when it was true, in microseconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub at_micros: i64,
    pub value: Decimal,
}

/// One account's history, oldest first.
#[derive(Debug, Clone, PartialEq)]
pub struct AccountSeries {
    pub account: AccountRef,
    pub value: Vec<Point>,
    /// Its PnL since its start, where it states one.
    pub pnl: Vec<Point>,
    /// Why it could not be read.
    pub problem: Option<MarketsError>,
}

/// What a period of the book shows.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Series {
    pub points: Vec<Point>,
    /// The accounts not in it, by label: they state nothing for it.
    pub without: Vec<String>,
}

/// The history of every real account, as read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    pub accounts: Vec<AccountSeries>,
    /// When it was read: the periods end here.
    pub read_micros: i64,
}

fn dec(row: &Value, field: &str) -> Option<Decimal> {
    match &row[field] {
        Value::String(s) => Decimal::from_str(s).ok(),
        Value::Number(n) => Decimal::from_str(&n.to_string()).ok(),
        _ => None,
    }
}

/// One series' points from rows, oldest first, one per time.
fn points(rows: &[Value], field: &str, only_window: Option<&str>) -> Vec<Point> {
    let mut points: Vec<Point> = rows
        .iter()
        .filter(|row| only_window.is_none_or(|w| row["window"].as_str() == Some(w)))
        .filter_map(|row| {
            Some(Point {
                at_micros: row["at_micros"].as_i64()?,
                value: dec(row, field)?,
            })
        })
        .collect();
    points.sort_by_key(|p| p.at_micros);
    // Several windows state the same moment; it is one point.
    points.dedup_by_key(|p| p.at_micros);
    points
}

/// Read every account's history as far back as the ledger answers.
pub async fn read(client: &Client, accounts: &[AccountRef], now_micros: i64) -> History {
    let mut history = History {
        accounts: Vec::new(),
        read_micros: now_micros,
    };
    for account in accounts {
        let read = client
            .account_history(
                &account.venue,
                &account.alias,
                "pnl_history",
                now_micros - REACH,
                now_micros,
            )
            .await;
        history.accounts.push(match read {
            Ok(read) => AccountSeries {
                account: account.clone(),
                value: points(&read.rows, "account_value", None),
                pnl: points(&read.rows, "pnl", Some(LIFETIME)),
                problem: None,
            },
            Err(e) => AccountSeries {
                account: account.clone(),
                value: Vec::new(),
                pnl: Vec::new(),
                problem: Some(e),
            },
        });
    }
    history
}

/// The sum of `parts` at every time any of them has a point, from the first
/// time each of them has one.
fn together(parts: &[Vec<Point>]) -> Vec<Point> {
    let times: BTreeSet<i64> = parts.iter().flatten().map(|p| p.at_micros).collect();
    let mut sum = Vec::new();
    for at in times {
        // Each part's newest figure at or before the time.
        let newest: Option<Vec<Decimal>> = parts
            .iter()
            .map(|part| {
                let upto = part.partition_point(|p| p.at_micros <= at);
                upto.checked_sub(1).map(|ix| part[ix].value)
            })
            .collect();
        if let Some(figures) = newest {
            sum.push(Point {
                at_micros: at,
                value: figures.into_iter().sum(),
            });
        }
    }
    sum
}

impl History {
    /// The oldest point the ledger gave, of any account: how far back its
    /// history reads, within the 31 days it can be asked for.
    pub fn reaches_micros(&self) -> Option<i64> {
        self.accounts
            .iter()
            .filter_map(|a| a.value.first().map(|p| p.at_micros))
            .min()
    }

    /// The accounts whose history could not be read, by label.
    pub fn unread(&self) -> Vec<String> {
        self.accounts
            .iter()
            .filter(|a| a.problem.is_some())
            .map(|a| a.account.label())
            .collect()
    }

    fn cut(
        &self,
        period: Period,
        of: impl Fn(&AccountSeries) -> &Vec<Point>,
    ) -> Vec<(String, Vec<Point>)> {
        let from = self.read_micros - span(period);
        self.accounts
            .iter()
            .map(|a| {
                let within = of(a)
                    .iter()
                    .filter(|p| p.at_micros >= from && p.at_micros <= self.read_micros)
                    .copied()
                    .collect();
                (a.account.label(), within)
            })
            .collect()
    }

    fn series(cut: Vec<(String, Vec<Point>)>) -> Series {
        let (with, without): (Vec<_>, Vec<_>) = cut.into_iter().partition(|(_, p)| !p.is_empty());
        let parts: Vec<Vec<Point>> = with.into_iter().map(|(_, p)| p).collect();
        Series {
            points: together(&parts),
            without: without.into_iter().map(|(label, _)| label).collect(),
        }
    }

    /// The book's value over the period.
    pub fn value(&self, period: Period) -> Series {
        Self::series(self.cut(period, |a| &a.value))
    }

    /// The book's PnL over the period: the change since its first point.
    pub fn pnl(&self, period: Period) -> Series {
        let mut cut = self.cut(period, |a| &a.pnl);
        for (_, points) in &mut cut {
            if let Some(base) = points.first().map(|p| p.value) {
                for point in points.iter_mut() {
                    point.value -= base;
                }
            }
        }
        Self::series(cut)
    }
}
