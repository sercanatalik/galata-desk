//! **The owner's Derive option positions**, read-only, from galata-markets
//! (`markets-workspace`): every Derive subaccount the desk is granted, summed
//! by instrument, with the subaccounts' orders and recent fills.
//!
//! ```text
//!   GET /v1/accounts                          the subaccounts held
//!   GET /v1/accounts/derive-xyz/{alias}/now   position_state, orders
//!   GET /v1/accounts/derive-xyz/{alias}/fills the last 31 days
//! ```
//!
//! **Derive states a position's greeks per contract** (galata-datawatch
//! `design/measured.md`, 2026-11-28 and 2026-11-29): a position's delta,
//! gamma, vega and theta are its amount times the stated figure.
//!
//! Nothing here trades: there is no order, cancel or close for an option.

use std::collections::BTreeMap;

use rust_decimal::Decimal;
use serde_json::Value;

use super::OPTIONS_VENUE;
use super::shared::{Client, SharedError};

/// How far back fills are read: the widest window the fills route answers.
pub const FILLS_WINDOW_MS: u64 = 31 * 86_400_000;

/// How many recent fills the panel lists.
pub const RECENT_TRADES: usize = 5;

/// One subaccount's holding of one instrument, as the venue states it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Held {
    pub alias: String,
    /// Signed contracts.
    pub amount: Decimal,
    pub average_price: Option<Decimal>,
    pub mark_price: Option<Decimal>,
    pub mark_value: Option<Decimal>,
    pub unrealised_pnl: Option<Decimal>,
    /// Per contract, as the venue states it.
    pub delta: Option<Decimal>,
    pub gamma: Option<Decimal>,
    pub vega: Option<Decimal>,
    pub theta: Option<Decimal>,
    pub initial_margin: Option<Decimal>,
    pub maintenance_margin: Option<Decimal>,
}

/// One fill of an instrument in a subaccount.
#[derive(Debug, Clone, PartialEq)]
pub struct Trade {
    pub alias: String,
    pub bought: bool,
    pub size: Decimal,
    pub price: Decimal,
    /// What it realised where it closed part of a position; `None` for an
    /// opening fill, whose venue figure is zero.
    pub realised: Option<Decimal>,
    pub at_ms: u64,
}

/// One resting order of an instrument in a subaccount.
#[derive(Debug, Clone, PartialEq)]
pub struct Order {
    pub alias: String,
    pub buy: bool,
    pub size: Option<Decimal>,
    pub remaining: Option<Decimal>,
    pub price: Option<Decimal>,
    pub order_type: String,
}

/// Every Derive subaccount's holdings, orders and fills as last read.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DeriveBook {
    /// The subaccounts read, in the order galata-markets lists them.
    pub aliases: Vec<String>,
    /// By instrument.
    pub held: BTreeMap<String, Vec<Held>>,
    pub orders: BTreeMap<String, Vec<Order>>,
    /// By instrument, newest first. `None` until fills have been read.
    pub fills: Option<BTreeMap<String, Vec<Trade>>>,
}

/// The whole position in one instrument, summed over the subaccounts.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Total {
    pub amount: Decimal,
    /// Weighted by each subaccount's contracts.
    pub average_entry: Option<Decimal>,
    pub mark: Option<Decimal>,
    pub mark_value: Option<Decimal>,
    pub unrealised_pnl: Option<Decimal>,
    /// The whole position's: amount times the per-contract figure, summed.
    pub delta: Option<Decimal>,
    pub gamma: Option<Decimal>,
    pub vega: Option<Decimal>,
    pub theta: Option<Decimal>,
    pub initial_margin: Option<Decimal>,
    pub maintenance_margin: Option<Decimal>,
}

/// What the position panel shows of one instrument.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OptionPosition {
    /// The subaccounts read.
    pub aliases: Vec<String>,
    /// Each subaccount holding it.
    pub held: Vec<Held>,
    /// `None` when no subaccount holds it.
    pub total: Option<Total>,
    /// Its fills in the window, newest first. `None` until read.
    pub trades: Option<Vec<Trade>>,
    /// What its fills in the window realised.
    pub realised: Option<Decimal>,
    pub orders: Vec<Order>,
}

impl DeriveBook {
    /// The position in `instrument`, summed over the subaccounts.
    pub fn position(&self, instrument: &str) -> OptionPosition {
        let held: Vec<Held> = self
            .held
            .get(instrument)
            .map(|h| h.iter().filter(|h| !h.amount.is_zero()).cloned().collect())
            .unwrap_or_default();
        let trades = self
            .fills
            .as_ref()
            .map(|f| f.get(instrument).cloned().unwrap_or_default());
        let realised = trades
            .as_ref()
            .map(|t| t.iter().filter_map(|t| t.realised).sum());
        OptionPosition {
            aliases: self.aliases.clone(),
            total: total_of(&held),
            held,
            trades,
            realised,
            orders: self.orders.get(instrument).cloned().unwrap_or_default(),
        }
    }
}

fn total_of(held: &[Held]) -> Option<Total> {
    if held.is_empty() {
        return None;
    }
    let sum = |f: &dyn Fn(&Held) -> Option<Decimal>| -> Option<Decimal> {
        held.iter().map(f).sum::<Option<Decimal>>()
    };
    let position = |f: fn(&Held) -> Option<Decimal>| sum(&|h: &Held| Some(h.amount * f(h)?));
    let contracts: Decimal = held.iter().map(|h| h.amount.abs()).sum();
    let average_entry = sum(&|h: &Held| Some(h.amount.abs() * h.average_price?))
        .filter(|_| !contracts.is_zero())
        .map(|weighted| weighted / contracts);
    Some(Total {
        amount: held.iter().map(|h| h.amount).sum(),
        average_entry,
        mark: held.iter().find_map(|h| h.mark_price),
        mark_value: sum(&|h: &Held| h.mark_value),
        unrealised_pnl: sum(&|h: &Held| h.unrealised_pnl),
        delta: position(|h| h.delta),
        gamma: position(|h| h.gamma),
        vega: position(|h| h.vega),
        theta: position(|h| h.theta),
        initial_margin: sum(&|h: &Held| h.initial_margin),
        maintenance_margin: sum(&|h: &Held| h.maintenance_margin),
    })
}

fn dec(row: &Value, field: &str) -> Option<Decimal> {
    match &row[field] {
        Value::String(s) => s.parse().ok(),
        Value::Number(n) => n.to_string().parse().ok(),
        _ => None,
    }
}

fn text<'a>(row: &'a Value, field: &str) -> Option<&'a str> {
    row[field].as_str()
}

fn rows<'a>(answer: &'a Value, kind: &str) -> &'a [Value] {
    answer["kinds"][kind]["rows"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// One subaccount's `now` answer: its holdings and orders, by instrument.
pub fn take_now(book: &mut DeriveBook, alias: &str, answer: &Value) {
    for row in rows(answer, "position_state") {
        let Some(instrument) = text(row, "ticker") else {
            continue;
        };
        book.held
            .entry(instrument.to_string())
            .or_default()
            .push(Held {
                alias: alias.to_string(),
                amount: dec(row, "amount").unwrap_or_default(),
                average_price: dec(row, "average_price"),
                mark_price: dec(row, "mark_price"),
                mark_value: dec(row, "mark_value"),
                unrealised_pnl: dec(row, "unrealised_pnl"),
                delta: dec(row, "delta"),
                gamma: dec(row, "gamma"),
                vega: dec(row, "vega"),
                theta: dec(row, "theta"),
                initial_margin: dec(row, "initial_margin"),
                maintenance_margin: dec(row, "maintenance_margin"),
            });
    }
    for row in rows(answer, "orders") {
        let Some(instrument) = text(row, "ticker") else {
            continue;
        };
        book.orders
            .entry(instrument.to_string())
            .or_default()
            .push(Order {
                alias: alias.to_string(),
                buy: !matches!(text(row, "side"), Some("ask" | "sell")),
                size: dec(row, "size"),
                remaining: dec(row, "remaining"),
                price: dec(row, "limit_price"),
                order_type: text(row, "order_type").unwrap_or("limit").to_string(),
            });
    }
}

/// One subaccount's fills answer, added to `fills` by instrument.
pub fn take_fills(fills: &mut BTreeMap<String, Vec<Trade>>, alias: &str, answer: &Value) {
    for row in answer["rows"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        let (Some(instrument), Some(size), Some(price)) =
            (text(row, "ticker"), dec(row, "size"), dec(row, "price"))
        else {
            continue;
        };
        fills
            .entry(instrument.to_string())
            .or_default()
            .push(Trade {
                alias: alias.to_string(),
                bought: !matches!(text(row, "side"), Some("ask" | "sell")),
                size,
                price,
                realised: dec(row, "closed_pnl").filter(|r| !r.is_zero()),
                at_ms: row["at_micros"]
                    .as_i64()
                    .or_else(|| row["recv_micros"].as_i64())
                    .map_or(0, |m| (m / 1000) as u64),
            });
    }
}

/// An instrument's fills in every subaccount, grouped into the chart's
/// candles: what was bought and sold in each.
pub fn chart_fills(
    trades: &[Trade],
    candles: &[super::candles::Candle],
    interval_ms: u64,
) -> Vec<super::fills::CandleFills> {
    use super::fills::{FillSide, Placed, group_by};
    group_by(
        trades.iter().map(|t| Placed {
            side: if t.bought {
                FillSide::Bought
            } else {
                FillSide::Sold
            },
            size: t.size,
            price: t.price,
            realised: t.realised.unwrap_or_default(),
            time_ms: t.at_ms,
        }),
        candles,
        interval_ms,
    )
}

/// Order every instrument's fills newest first.
pub fn sort_fills(fills: &mut BTreeMap<String, Vec<Trade>>) {
    for trades in fills.values_mut() {
        trades.sort_by_key(|t| std::cmp::Reverse(t.at_ms));
    }
}

/// How often fills are read while the book is shown.
pub const FILLS_EVERY_MS: u64 = 30_000;

/// **When to read the fills again**: every thirty seconds, and at the next
/// read after any holding's amount changed, since a fill changes it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FillsSchedule {
    read_at: Option<u64>,
    due: bool,
    amounts: Vec<(String, String, Decimal)>,
}

impl FillsSchedule {
    /// Whether the read at `now_ms` should ask for fills.
    pub fn want(&self, now_ms: u64) -> bool {
        self.due
            || self
                .read_at
                .is_none_or(|at| now_ms.saturating_sub(at) >= FILLS_EVERY_MS)
    }

    /// Take a read at `now_ms`: whether it asked for fills and got them, and
    /// the book it read.
    pub fn took(&mut self, now_ms: u64, got_fills: bool, book: &DeriveBook) {
        let amounts: Vec<(String, String, Decimal)> = book
            .held
            .iter()
            .flat_map(|(i, h)| {
                h.iter()
                    .map(move |h| (i.clone(), h.alias.clone(), h.amount))
            })
            .collect();
        let changed = !self.amounts.is_empty() && amounts != self.amounts;
        self.amounts = amounts;
        if got_fills {
            self.read_at = Some(now_ms);
            self.due = false;
        } else if changed {
            self.due = true;
        }
    }
}

impl Client {
    /// The Derive subaccounts the desk is granted.
    pub async fn derive_aliases(&self) -> Result<Vec<String>, SharedError> {
        let body = self.answer(self.http.get(self.at("/v1/accounts"))).await?;
        Ok(body["accounts"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[])
            .iter()
            .filter(|a| a["venue"].as_str() == Some(OPTIONS_VENUE))
            .filter_map(|a| a["alias"].as_str().map(str::to_string))
            .collect())
    }

    /// **Every Derive subaccount's holdings and orders now**, and, with
    /// `fills_to_ms`, their fills over the window before it. A subaccount
    /// galata-markets holds nothing of yet is read as holding nothing.
    pub async fn derive_book(&self, fills_to_ms: Option<u64>) -> Result<DeriveBook, SharedError> {
        let aliases = self.derive_aliases().await?;
        let mut book = DeriveBook {
            aliases: aliases.clone(),
            ..DeriveBook::default()
        };
        for alias in &aliases {
            let path = format!("/v1/accounts/{OPTIONS_VENUE}/{alias}/now");
            match self.answer(self.http.get(self.at(&path))).await {
                Ok(answer) => take_now(&mut book, alias, &answer),
                // Held nothing yet: its `now` is refused as not held.
                Err(SharedError::Unexpected { status: 404 }) => {}
                Err(other) => return Err(other),
            }
        }
        if let Some(to) = fills_to_ms {
            let from = to.saturating_sub(FILLS_WINDOW_MS);
            // Fills that cannot be read leave the trades unknown, never the
            // position: galata-markets reads history through the bus.
            let mut fills = Some(BTreeMap::new());
            for alias in &aliases {
                let path = format!(
                    "/v1/accounts/{OPTIONS_VENUE}/{alias}/fills?from={}&to={}",
                    from * 1_000,
                    to * 1_000
                );
                match self.answer(self.http.get(self.at(&path))).await {
                    Ok(answer) => {
                        if let Some(fills) = fills.as_mut() {
                            take_fills(fills, alias, &answer);
                        }
                    }
                    Err(SharedError::Unexpected { status: 404 }) => {}
                    Err(_) => fills = None,
                }
            }
            if let Some(fills) = fills.as_mut() {
                sort_fills(fills);
            }
            book.fills = fills;
        }
        Ok(book)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    /// A subaccount short `amount` of a put at `entry`, marked at 114.10.
    fn short_put(amount: &str, entry: &str, upnl: &str) -> Value {
        json!({"kinds": {"position_state": {"source": "projection", "rows": [{
            "ticker": "ETH-20301227-1600-P", "instrument_type": "option",
            "amount": amount, "average_price": entry, "mark_price": "114.1",
            "mark_value": (d(amount) * d("114.1")).to_string(), "unrealised_pnl": upnl,
            "delta": "-0.379", "gamma": "0.00084", "vega": "2.72", "theta": "-0.82",
            "initial_margin": "1104", "maintenance_margin": "756"
        }]}, "orders": {"rows": []}}})
    }

    #[test]
    fn two_subaccounts_are_summed_with_a_weighted_entry() {
        let mut book = DeriveBook {
            aliases: vec!["alpha_s1".into(), "beta_s3".into()],
            ..DeriveBook::default()
        };
        take_now(&mut book, "alpha_s1", &short_put("-3", "158", "131.7"));
        take_now(&mut book, "beta_s3", &short_put("-2", "154.25", "80.3"));
        let p = book.position("ETH-20301227-1600-P");
        let t = p.total.unwrap();
        assert_eq!(t.amount, d("-5"));
        assert_eq!(t.average_entry, Some(d("156.5")), "(3×158 + 2×154.25) / 5");
        assert_eq!(t.unrealised_pnl, Some(d("212.0")));
        assert_eq!(t.mark_value, Some(d("-570.5")));
        assert_eq!(t.initial_margin, Some(d("2208")));
        assert_eq!(p.held.len(), 2);
    }

    #[test]
    fn greeks_are_stated_per_contract_and_scaled_by_the_amount() {
        // The venue's delta is one put's, whatever the amount (measured.md,
        // 2026-11-28): short 5 at −0.379 is a position delta of +1.895.
        let mut book = DeriveBook::default();
        take_now(&mut book, "alpha_s1", &short_put("-5", "156.5", "212"));
        let t = book.position("ETH-20301227-1600-P").total.unwrap();
        assert_eq!(t.delta, Some(d("1.895")));
        assert_eq!(t.gamma, Some(d("-0.0042")));
        assert_eq!(t.vega, Some(d("-13.6")));
        assert_eq!(t.theta, Some(d("4.1")));
    }

    #[test]
    fn an_instrument_no_subaccount_holds_is_flat_with_its_fills_and_orders() {
        let mut book = DeriveBook {
            aliases: vec!["alpha_s1".into()],
            ..DeriveBook::default()
        };
        take_now(
            &mut book,
            "alpha_s1",
            &json!({"kinds": {"orders": {"rows": [{
                "ticker": "ETH-20301227-1600-P", "side": "bid", "order_type": "limit",
                "size": "2", "remaining": "2", "limit_price": "95"
            }]}}}),
        );
        let mut fills = BTreeMap::new();
        take_fills(
            &mut fills,
            "alpha_s1",
            &json!({"rows": [
                {"ticker": "ETH-20301227-1600-P", "side": "ask", "size": "3", "price": "129.2",
                 "closed_pnl": "0", "at_micros": 1_000_000_000i64},
                {"ticker": "ETH-20301227-1600-P", "side": "bid", "size": "3", "price": "101.2",
                 "closed_pnl": "84", "at_micros": 2_000_000_000i64}
            ]}),
        );
        sort_fills(&mut fills);
        book.fills = Some(fills);
        let p = book.position("ETH-20301227-1600-P");
        assert!(p.total.is_none(), "flat");
        assert_eq!(p.aliases, ["alpha_s1"], "the subaccounts checked");
        assert_eq!(p.realised, Some(d("84")));
        let trades = p.trades.unwrap();
        assert!(trades[0].bought, "newest first: the closing buy");
        assert_eq!(trades[0].realised, Some(d("84")));
        assert_eq!(trades[1].realised, None, "an opening fill realised nothing");
        assert_eq!(p.orders[0].price, Some(d("95")));
        assert!(p.orders[0].buy);
    }

    #[test]
    fn fills_are_read_every_thirty_seconds_and_at_once_after_an_amount_changes() {
        let mut held = DeriveBook::default();
        take_now(&mut held, "alpha_s1", &short_put("-3", "158", "131.7"));
        let mut s = FillsSchedule::default();
        assert!(s.want(0), "the first read asks");
        s.took(0, true, &held);
        assert!(!s.want(2_000), "two seconds on: not again");
        s.took(2_000, false, &held);
        assert!(!s.want(4_000), "nothing changed");
        // A fill: the subaccount's amount moved.
        let mut moved = DeriveBook::default();
        take_now(&mut moved, "alpha_s1", &short_put("-4", "158", "131.7"));
        s.took(4_000, false, &moved);
        assert!(s.want(6_000), "read the fills at once");
        s.took(6_000, true, &moved);
        assert!(!s.want(8_000));
        assert!(s.want(36_000), "thirty seconds after the last");
    }

    #[test]
    fn fills_from_several_subaccounts_merge_newest_first() {
        let mut fills = BTreeMap::new();
        let fill = |at: i64| json!({"ticker": "X", "side": "ask", "size": "1", "price": "1", "at_micros": at});
        take_fills(
            &mut fills,
            "a",
            &json!({"rows": [fill(1_000), fill(5_000)]}),
        );
        take_fills(&mut fills, "b", &json!({"rows": [fill(3_000)]}));
        sort_fills(&mut fills);
        let order: Vec<(&str, u64)> = fills["X"]
            .iter()
            .map(|t| (t.alias.as_str(), t.at_ms))
            .collect();
        assert_eq!(order, [("a", 5), ("b", 3), ("a", 1)]);
    }

    #[test]
    fn every_subaccounts_fills_land_on_their_candles() {
        use super::super::candles::Candle;
        const H: u64 = 3_600_000;
        let candle = |open_ms| Candle {
            open_ms,
            open: d("1"),
            high: d("1"),
            low: d("1"),
            close: d("1"),
        };
        let candles = [candle(0), candle(H), candle(2 * H)];
        let trade = |alias: &str, bought, size, price, at_ms| Trade {
            alias: alias.into(),
            bought,
            size: d(size),
            price: d(price),
            realised: None,
            at_ms,
        };
        let trades = [
            trade("a", false, "3", "140", H + 10),
            trade("b", false, "4", "110", H + 20),
            trade("a", true, "2", "100", 3 * H),
        ];
        let grouped = chart_fills(&trades, &candles, H);
        assert!(grouped[0].is_empty());
        let sold = grouped[1].sold.as_ref().unwrap();
        assert_eq!((sold.size, sold.count), (d("7"), 2));
        assert_eq!(sold.average.round_dp(2), d("122.86"));
        assert!(grouped[1].bought.is_none());
        // The forming candle takes everything from its open on.
        assert_eq!(grouped[2].bought.as_ref().unwrap().size, d("2"));
    }
}
