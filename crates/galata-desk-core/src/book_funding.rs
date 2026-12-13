//! What the book's open positions pay and earn in funding, and what its
//! accounts paid and received over a period (`desk-data-source`).
//!
//! Everything is from the account's side: a plus is funding received. A
//! venue's rate keeps its own sign: positive means longs pay shorts. A rate
//! is known only for an instrument the environment's galata-markets
//! follows; a position in any other market says its rate is unknown, and is
//! left out of the totals by name, never counted as paying nothing.

use std::collections::{BTreeMap, HashMap};
use std::str::FromStr;

use rust_decimal::Decimal;
use serde_json::Value;

use crate::funding::history::{HOUR_MS, History, Resolution, hour_of};
use crate::markets::{Client, MarketsError};
use crate::model::{AccountRef, PositionRow};
use crate::records::Payment;

/// Hourly funding rates, as fractions, by venue and the venue's name for
/// the market (`BTC`, `dex:NAME`).
pub type Rates = HashMap<(String, String), Decimal>;

/// One open position's funding.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub account: Option<AccountRef>,
    /// The market, under its dex where it has one.
    pub market: String,
    /// Signed: negative is short.
    pub size: Decimal,
    pub value: Decimal,
    /// The market's hourly rate now; `None` where it is not known.
    pub rate: Option<Decimal>,
    /// What the position receives per hour at that rate; negative is paid.
    pub per_hour: Option<Decimal>,
    /// Funding since the position opened; positive was received.
    pub since_open: Decimal,
}

impl Row {
    pub fn per_day(&self) -> Option<Decimal> {
        self.per_hour.map(|h| h * Decimal::from(24))
    }

    /// The rate over a year, as a fraction.
    pub fn yearly_rate(&self) -> Option<Decimal> {
        self.rate.map(|r| r * Decimal::from(24 * 365))
    }
}

fn market_of(p: &PositionRow) -> String {
    if p.dex.is_empty() {
        p.market.clone()
    } else {
        format!("{}:{}", p.dex, p.market)
    }
}

/// One row per position, the largest hourly flow first whichever way it
/// runs; positions whose rate is not known last, in the order given.
pub fn rows(positions: &[PositionRow], rates: &Rates) -> Vec<Row> {
    let mut rows: Vec<Row> = positions
        .iter()
        .map(|p| {
            let market = market_of(p);
            let rate = p
                .account
                .as_ref()
                .and_then(|a| rates.get(&(a.venue.clone(), market.clone())))
                .copied();
            // A long pays a positive rate; a short receives it.
            let side = if p.is_long() {
                -Decimal::ONE
            } else {
                Decimal::ONE
            };
            Row {
                account: p.account.clone(),
                market,
                size: p.size,
                value: p.value,
                rate,
                per_hour: rate.map(|r| side * p.value.abs() * r),
                since_open: p.funding,
            }
        })
        .collect();
    // Stable: equal flows, and the rows without one, keep the order given.
    rows.sort_by(|a, b| match (a.per_hour, b.per_hour) {
        (Some(x), Some(y)) => y.abs().cmp(&x.abs()),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    rows
}

/// The book's funding in one line.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Summary {
    /// Net received per hour over the positions with a known rate; `None`
    /// where no position has one.
    pub per_hour: Option<Decimal>,
    /// Funding since the open positions opened.
    pub since_open: Decimal,
    /// Positions that receive, and that pay, at current rates. A position
    /// at a zero rate is in neither.
    pub earning: usize,
    pub paying: usize,
    /// The positions left out of `per_hour`: no rate is known for them.
    pub without_rate: Vec<String>,
    pub positions: usize,
}

pub fn summary(rows: &[Row]) -> Summary {
    let mut s = Summary {
        positions: rows.len(),
        ..Summary::default()
    };
    for row in rows {
        s.since_open += row.since_open;
        match row.per_hour {
            Some(flow) => {
                s.per_hour = Some(s.per_hour.unwrap_or_default() + flow);
                if flow > Decimal::ZERO {
                    s.earning += 1;
                } else if flow < Decimal::ZERO {
                    s.paying += 1;
                }
            }
            None => s.without_rate.push(match &row.account {
                Some(account) => format!("{} {}", account.label(), row.market),
                None => row.market.clone(),
            }),
        }
    }
    s
}

/// What one account paid and received in one market over a period.
#[derive(Debug, Clone, PartialEq)]
pub struct MarketPayments {
    pub account: AccountRef,
    pub market: String,
    pub payments: usize,
    pub paid: Decimal,
    pub received: Decimal,
    pub net: Decimal,
}

/// The payments by account and market, the largest net flow first
/// whichever way it runs.
pub fn by_market(payments: &[Payment]) -> Vec<MarketPayments> {
    let mut held: BTreeMap<(AccountRef, String), MarketPayments> = BTreeMap::new();
    for p in payments {
        let row = held
            .entry((p.account.clone(), p.market.clone()))
            .or_insert_with(|| MarketPayments {
                account: p.account.clone(),
                market: p.market.clone(),
                payments: 0,
                paid: Decimal::ZERO,
                received: Decimal::ZERO,
                net: Decimal::ZERO,
            });
        row.payments += 1;
        row.net += p.usdc;
        if p.usdc.is_sign_negative() {
            row.paid += -p.usdc;
        } else {
            row.received += p.usdc;
        }
    }
    let mut rows: Vec<MarketPayments> = held.into_values().collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.net.abs()));
    rows
}

/// The payments by market as CSV: full precision, signed, one line each.
pub fn csv(rows: &[MarketPayments]) -> String {
    let mut out = String::from("venue,account,market,payments,paid,received,net\n");
    for r in rows {
        let num = |d: Decimal| d.normalize().to_string();
        out.push_str(&format!(
            "{},{},{},{},{},{},{}\n",
            r.account.venue,
            r.account.alias,
            r.market,
            r.payments,
            num(r.paid),
            num(r.received),
            num(r.net)
        ));
    }
    out
}

/// The longest window the tape is asked for at once: within the 31 days
/// galata-markets answers for.
const TAPE_PART_MICROS: i64 = 30 * 24 * 3_600_000_000;

/// The tape's funding rows as times, in milliseconds, and rates, oldest
/// first. A row is placed by its venue time, or by when it was received
/// where the venue stated none, as galata-markets places it; one with
/// neither, or with no rate, is left out.
pub fn tape_rates(rows: &[Value]) -> Vec<(u64, Decimal)> {
    let mut rates: Vec<(u64, Decimal)> = rows
        .iter()
        .filter_map(|row| {
            let at = row["at_micros"]
                .as_i64()
                .or_else(|| row["recv_micros"].as_i64())?;
            let at = u64::try_from(at).ok()? / 1_000;
            let rate = match &row["rate"] {
                Value::String(s) => Decimal::from_str(s).ok()?,
                Value::Number(n) => Decimal::from_str(&n.to_string()).ok()?,
                _ => return None,
            };
            Some((at, rate))
        })
        .collect();
    // Stable: rows of one moment keep the order the tape gave them.
    rates.sort_by_key(|(at, _)| *at);
    rates
}

/// A market's funding rate over time, as the tape holds it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RateHistory {
    /// One rate per hour: the newest the tape states within the hour. An
    /// hour the tape holds nothing for has none.
    pub history: History,
    /// The hour the window read ends at: the hour of the read.
    pub latest_ms: u64,
}

impl RateHistory {
    /// How many whole hours the tape's newest rate is behind the read;
    /// `None` with no rate at all.
    pub fn hours_behind(&self) -> Option<u64> {
        let last = self.history.last_ms()?;
        Some(self.latest_ms.saturating_sub(last) / HOUR_MS)
    }
}

/// Read the window `resolution` shows, ending now, from the funding tape of
/// the environment's galata-markets, asked in parts it answers for. A part
/// that could not be read fails the whole read: a chart never stands on a
/// window with a hole it does not know of.
pub async fn rate_history(
    client: &Client,
    venue: &str,
    ticker: &str,
    resolution: Resolution,
    now_micros: i64,
) -> Result<RateHistory, MarketsError> {
    let latest_ms = hour_of(u64::try_from(now_micros).unwrap_or_default() / 1_000);
    let from_ms = latest_ms.saturating_sub((resolution.window_hours() - 1) * HOUR_MS);
    // The end is exclusive, and a row stamped this moment is part of it.
    let to = now_micros.saturating_add(1);
    let mut from = from_ms as i64 * 1_000;
    let mut rows = Vec::new();
    // The tape names a market on a dex by the market alone (`CL`, not
    // `xyz:CL`), and answers the dex's name with no rows and no error.
    let ticker = ticker.rsplit_once(':').map_or(ticker, |(_, market)| market);
    while from < to {
        let part_to = from.saturating_add(TAPE_PART_MICROS).min(to);
        // One row an hour, the newest in it: the tape is every update the
        // venue sends, about 160,000 rows a market a day.
        let read = client
            .funding_tape(venue, ticker, from, part_to, HOUR_MS as i64 * 1_000)
            .await?;
        rows.extend(tape_rates(&read.rows));
        from = part_to;
    }
    rows.sort_by_key(|(at, _)| *at);
    let mut history = History::default();
    // Oldest first, so the newest row of an hour is the one that stays. A
    // first row later than the hour asked from says the tape begins there.
    history.merge_page(from_ms, rows);
    Ok(RateHistory { history, latest_ms })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dec(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn position(venue: &str, alias: &str, market: &str, size: &str, value: &str) -> PositionRow {
        PositionRow {
            account: Some(AccountRef::new(venue, alias)),
            market: market.into(),
            size: dec(size),
            value: dec(value),
            funding: dec("1.5"),
            dex: String::new(),
            leverage: 1,
            mode: crate::model::MarginMode::Cross,
            entry: Decimal::ONE,
            mark: None,
            pnl: Decimal::ZERO,
            roe: Decimal::ZERO,
            liquidation: None,
            margin: Decimal::ZERO,
            asset: None,
            option: None,
        }
    }

    fn payment(alias: &str, market: &str, usdc: &str) -> Payment {
        Payment {
            account: AccountRef::new("venue-a", alias),
            at_micros: 1,
            market: market.into(),
            usdc: dec(usdc),
            size: None,
            rate: None,
        }
    }

    #[test]
    fn a_long_pays_a_positive_rate_and_a_short_receives_it() {
        let rates: Rates = [(("venue-a".into(), "TKNA".into()), dec("0.0001"))].into();
        let rows = rows(
            &[
                position("venue-a", "one", "TKNA", "2", "1000"),
                position("venue-a", "two", "TKNA", "-4", "2000"),
            ],
            &rates,
        );
        // The larger flow first.
        assert_eq!(rows[0].per_hour, Some(dec("0.2")));
        assert_eq!(rows[1].per_hour, Some(dec("-0.1")));
        assert_eq!(rows[1].per_day(), Some(dec("-2.4")));
        assert_eq!(rows[1].yearly_rate(), Some(dec("0.876")));
        let s = summary(&rows);
        assert_eq!(s.per_hour, Some(dec("0.1")));
        assert_eq!((s.earning, s.paying), (1, 1));
        assert_eq!(s.since_open, dec("3"));
        assert!(s.without_rate.is_empty());
    }

    #[test]
    fn a_rate_is_one_venues_and_a_position_without_one_is_named_not_counted_as_zero() {
        // The same name on another venue is another market.
        let rates: Rates = [(("venue-b".into(), "TKNA".into()), dec("0.0001"))].into();
        let rows = rows(&[position("venue-a", "one", "TKNA", "2", "1000")], &rates);
        assert_eq!(rows[0].rate, None);
        assert_eq!(rows[0].per_hour, None);
        let s = summary(&rows);
        assert_eq!(s.per_hour, None, "not a zero flow");
        assert_eq!(s.without_rate, ["venue-a/one TKNA"]);
        assert_eq!(s.since_open, dec("1.5"));
    }

    #[test]
    fn the_newest_rate_of_an_hour_is_the_hours_and_an_untimed_row_is_placed_by_receipt() {
        use serde_json::json;
        let hour = 3_600_000_000_i64;
        let rates = tape_rates(&[
            json!({"at_micros": 2 * hour + 5, "rate": "0.00003"}),
            json!({"at_micros": hour, "rate": "0.00001"}),
            json!({"at_micros": null, "rate": "0.5"}),
            json!({"at_micros": null, "recv_micros": hour + 10, "rate": "0.00002"}),
            json!({"at_micros": 3 * hour, "rate": null}),
        ]);
        assert_eq!(rates.len(), 3, "no time at all, or no rate: left out");
        let mut history = History::default();
        history.merge_page(HOUR_MS, rates);
        let shown = history.window(Resolution::Hour);
        let said: Vec<(u64, Decimal)> = shown.buckets.iter().map(|b| (b.end_ms, b.rate)).collect();
        assert_eq!(
            said,
            [(HOUR_MS, dec("0.00002")), (2 * HOUR_MS, dec("0.00003"))]
        );
        assert_eq!(history.missing_hours(&shown), 0);
    }

    #[test]
    fn payments_are_summed_by_account_and_market_and_export_signed() {
        let rows = by_market(&[
            payment("one", "TKNA", "-0.5"),
            payment("one", "TKNA", "0.2"),
            payment("two", "TKNA", "0.1"),
            payment("one", "TKNB", "-1"),
        ]);
        let said: Vec<(String, &str, usize, Decimal)> = rows
            .iter()
            .map(|r| {
                (
                    r.account.alias.clone(),
                    r.market.as_str(),
                    r.payments,
                    r.net,
                )
            })
            .collect();
        assert_eq!(
            said,
            [
                ("one".to_string(), "TKNB", 1, dec("-1")),
                ("one".to_string(), "TKNA", 2, dec("-0.3")),
                ("two".to_string(), "TKNA", 1, dec("0.1")),
            ]
        );
        assert_eq!(rows[1].paid, dec("0.5"));
        assert_eq!(rows[1].received, dec("0.2"));
        assert_eq!(
            csv(&rows).lines().nth(2).unwrap(),
            "venue-a,one,TKNA,2,0.5,0.2,-0.3"
        );
    }
}
