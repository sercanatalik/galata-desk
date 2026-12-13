//! **Every algo's figures side by side, and their totals**
//! (`redesign-desk-portfolio` "Algo performance", `redesign-desk-algos` the
//! real and paper cards).
//!
//! Each algo's own figures are read for each period, as its detail reads
//! them; the totals are summed here, in the desk (decided on the owner's
//! delegation, 2026-12-13). A figure that cannot be read is unknown: it is
//! never added as zero, and a total names each algo it leaves out.

use std::str::FromStr;

use rust_decimal::Decimal;

use super::state::{State, state_of};
use crate::markets::{Algo, Client, PERIODS};

/// One algo's line.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub name: String,
    pub state: State,
    /// `venue/alias`.
    pub account: String,
    pub paper: bool,
    /// The paper epoch its figures are of; `None` on a real account.
    pub epoch: Option<u32>,
    /// PnL over each of [`PERIODS`]: 24 hours, 1 week, 1 month, all time.
    /// `None` is unknown; a strategy that has traded nothing is zero.
    pub pnl: [Option<Decimal>; 4],
    /// Fills over its whole epoch, where its counts are kept.
    pub trades: Option<u64>,
    /// What it holds now, in USD: the sum of size × mark of its holdings.
    pub holding_usd: Option<Decimal>,
}

/// A column's total: the sum of what is known, and who it leaves out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Total {
    pub sum: Decimal,
    pub left_out: Vec<String>,
}

impl Total {
    fn of<'a>(lines: impl Iterator<Item = (&'a str, Option<Decimal>)>) -> Total {
        let mut total = Total::default();
        for (name, figure) in lines {
            match figure {
                Some(value) => total.sum += value,
                None => total.left_out.push(name.to_string()),
            }
        }
        total
    }
}

/// The totals of some lines, column by column.
#[derive(Debug, Clone, PartialEq)]
pub struct Totals {
    pub pnl: [Total; 4],
    pub trades: Total,
    pub holding_usd: Total,
}

pub fn totals(lines: &[&Line]) -> Totals {
    let pnl =
        std::array::from_fn(|ix| Total::of(lines.iter().map(|l| (l.name.as_str(), l.pnl[ix]))));
    Totals {
        pnl,
        trades: Total::of(
            lines
                .iter()
                .map(|l| (l.name.as_str(), l.trades.map(Decimal::from))),
        ),
        holding_usd: Total::of(lines.iter().map(|l| (l.name.as_str(), l.holding_usd))),
    }
}

/// Each line's share of the whole, in percent, by its all-time PnL: what
/// "Of all" says. `None` where the total is zero or unknown for it.
pub fn share_of_all(line: &Line, total: &Total) -> Option<Decimal> {
    let mine = line.pnl[3]?;
    if total.sum.is_zero() {
        return None;
    }
    Some((mine / total.sum * Decimal::from(100)).round_dp(0))
}

fn number(text: &Option<String>) -> Option<Decimal> {
    Decimal::from_str(text.as_deref()?).ok()
}

/// Read every algo's line. An algo whose figures cannot be read still has
/// its line, with each figure unknown.
pub async fn read(client: &Client, algos: &[Algo]) -> Vec<Line> {
    let mut lines = Vec::new();
    for algo in algos {
        let mut pnl = [None; 4];
        let mut epoch = None;
        for (ix, (period, _, _)) in PERIODS.iter().enumerate() {
            if let Ok(figures) = client.figures(algo, period, None).await {
                epoch = figures.epoch;
                pnl[ix] = match figures.figures {
                    // A strategy that has traded nothing has made nothing.
                    None => Some(Decimal::ZERO),
                    Some(f) => number(&f.total),
                };
            }
        }
        let trades = match client.activity(&algo.name, None).await {
            Ok(Some(activity)) => activity
                .periods
                .get("epoch")
                .or_else(|| activity.periods.get("all"))
                .and_then(|counts| counts.fills),
            _ => None,
        };
        let holding_usd = match client.holdings(algo).await {
            Ok(holdings) => holdings
                .iter()
                .map(|h| Some((number(&h.size)? * number(&h.mark)?).abs()))
                .sum::<Option<Decimal>>(),
            Err(_) => None,
        };
        lines.push(Line {
            name: algo.name.clone(),
            state: state_of(algo),
            account: algo.account(),
            paper: algo.on_paper(),
            epoch,
            pnl,
            trades,
            holding_usd,
        });
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(name: &str, pnl: [Option<i64>; 4]) -> Line {
        Line {
            name: name.into(),
            state: State::Running,
            account: "venue/acct".into(),
            paper: false,
            epoch: None,
            pnl: pnl.map(|p| p.map(Decimal::from)),
            trades: Some(10),
            holding_usd: Some(Decimal::from(100)),
        }
    }

    #[test]
    fn totals_add_what_is_known_and_name_what_they_leave_out() {
        let a = line("algo-1", [Some(20), Some(100), Some(-50), Some(300)]);
        let b = line("algo-2", [Some(-5), None, Some(40), Some(40)]);
        let t = totals(&[&a, &b]);
        assert_eq!(t.pnl[0].sum, Decimal::from(15));
        assert!(t.pnl[0].left_out.is_empty());
        assert_eq!(t.pnl[1].sum, Decimal::from(100));
        assert_eq!(t.pnl[1].left_out, ["algo-2"]);
        assert_eq!(t.trades.sum, Decimal::from(20));
        assert_eq!(share_of_all(&a, &t.pnl[3]), Some(Decimal::from(88)));
        assert_eq!(share_of_all(&b, &t.pnl[3]), Some(Decimal::from(12)));
    }
}
