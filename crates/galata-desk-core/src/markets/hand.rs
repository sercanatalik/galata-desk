//! **An order by hand, from sending to its outcome** (`order-actions`).
//!
//! The order is sent under an id of the desk's own. Where no answer comes
//! it is sent once more under the same id, which places one order whatever
//! became of the first request. The outcome is then read by that id: what
//! galata-markets answers to the request is only that it stored the order.

use std::time::Duration;

use rust_decimal::Decimal;

use super::data::Instrument;
use super::exec::{NewOrder, Outcome};
use super::{Client, MarketsError, OrderLimits};
use crate::trade::assets::Asset;

/// An order and the account it is placed on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandOrder {
    pub venue: String,
    pub alias: String,
    pub order: NewOrder,
}

/// Who refused an order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refuser {
    /// galata-markets, before storing it: this login's limits, a halt.
    Markets,
    /// The environment's execution service.
    Exec,
    Venue,
}

impl Refuser {
    /// As a sentence begins with it.
    pub fn words(self) -> &'static str {
        match self {
            Refuser::Markets => "galata-markets",
            Refuser::Exec => "The execution service",
            Refuser::Venue => "The venue",
        }
    }
}

/// What became of an order, as galata-markets states it for the order's id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placed {
    /// Filled whole. Either figure is `None` where it is not stated.
    Filled {
        size: Option<Decimal>,
        average: Option<Decimal>,
    },
    /// Filled in part; the rest rests, or was cancelled.
    Partly {
        size: Decimal,
        average: Option<Decimal>,
        rests: bool,
    },
    /// Resting on the book, nothing filled.
    Resting,
    /// Stored for the execution service, which has not answered yet.
    Sent,
    /// Cancelled with nothing filled: a market order that met no price
    /// within its worst.
    Cancelled {
        by: Option<String>,
        reason: Option<String>,
    },
    Refused {
        by: Refuser,
        reason: String,
    },
    /// No answer that can be read. The order may have been placed.
    Unknown(String),
}

/// An order's outcome, and whether its id had been used before.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answered {
    pub placed: Placed,
    /// The id was already used: nothing was placed again.
    pub repeat: bool,
}

/// How long to wait before each read of the outcome.
pub const WAITS: [Duration; 4] = [
    Duration::from_millis(300),
    Duration::from_millis(700),
    Duration::from_millis(1_500),
    Duration::from_millis(2_500),
];

fn lost(e: &MarketsError) -> bool {
    matches!(e, MarketsError::Unanswered | MarketsError::Unreachable)
}

/// Place `order` and read what became of it, waiting `waits` in turn for
/// the execution service's word.
pub async fn place(client: &Client, order: &HandOrder, waits: &[Duration]) -> Answered {
    let send = || client.place(&order.venue, &order.alias, &order.order);
    let stored = match send().await {
        // No answer: the same id again places one order.
        Err(e) if lost(&e) => send().await,
        answer => answer,
    };
    let stored = match stored {
        Ok(stored) => stored,
        Err(e) if lost(&e) => {
            return Answered {
                placed: Placed::Unknown(e.to_string().trim_end_matches('.').to_string()),
                repeat: false,
            };
        }
        Err(e) => {
            return Answered {
                placed: Placed::Refused {
                    by: Refuser::Markets,
                    reason: e.to_string(),
                },
                repeat: false,
            };
        }
    };
    let id = &order.order.client_order_id;
    let mut placed = Placed::Sent;
    for wait in waits {
        tokio::time::sleep(*wait).await;
        if let Ok(outcome) = client.order(&order.venue, &order.alias, id).await {
            placed = read(&outcome);
            if placed != Placed::Sent {
                break;
            }
        }
    }
    Answered {
        placed,
        repeat: stored.repeat,
    }
}

fn number(text: &Option<String>) -> Option<Decimal> {
    text.as_deref()?.parse().ok()
}

/// What an outcome read by id says became of the order.
pub fn read(outcome: &Outcome) -> Placed {
    let filled = number(&outcome.filled).filter(|f| !f.is_zero());
    let average = number(&outcome.average_price);
    let reason = || {
        outcome
            .reason
            .clone()
            .unwrap_or_else(|| "no reason was given".into())
    };
    match (outcome.status.as_str(), filled) {
        ("filled", size) => Placed::Filled { size, average },
        ("open" | "waiting", Some(size)) => Placed::Partly {
            size,
            average,
            rests: true,
        },
        ("open" | "waiting", None) => Placed::Resting,
        ("cancelled", Some(size)) => Placed::Partly {
            size,
            average,
            rests: false,
        },
        ("cancelled", None) => Placed::Cancelled {
            by: outcome.cancelled_by.clone(),
            reason: outcome.cancel_reason.clone(),
        },
        ("rejected", _) => Placed::Refused {
            by: Refuser::Venue,
            reason: reason(),
        },
        ("refused", _) => Placed::Refused {
            by: match outcome.refused_by.as_deref() {
                Some("venue") => Refuser::Venue,
                _ => Refuser::Exec,
            },
            reason: reason(),
        },
        ("submitted", _) => Placed::Sent,
        (other, _) => Placed::Unknown(format!("galata-markets states its status as {other}")),
    }
}

/// The market `ticker` as an order's size and price are checked against
/// it: its size step, from the reference data galata-markets holds.
/// `None` where it lists no such instrument or states no size step.
pub fn asset(instruments: &[Instrument], ticker: &str) -> Option<Asset> {
    let reference = instruments
        .iter()
        .find(|i| i.ticker == ticker)?
        .reference
        .as_ref()?;
    let lot: Decimal = reference["lot_size"].as_str()?.parse().ok()?;
    Some(Asset {
        // An order through galata-markets names its ticker, never a number.
        number: 0,
        sz_decimals: lot.normalize().scale(),
        spot: reference["contract_type"] == "spot",
    })
}

/// The mid of `ticker`, or its mark where galata-markets states no mid.
pub async fn mid(client: &Client, venue: &str, ticker: &str) -> Result<Option<Decimal>, String> {
    let prices = client
        .prices(venue, &[ticker.to_string()], None)
        .await
        .map_err(|e| e.to_string())?;
    Ok(prices.prices.get(ticker).and_then(|p| {
        [&p.mid, &p.price, &p.mark]
            .into_iter()
            .flatten()
            .find_map(|timed| timed.value.parse().ok())
    }))
}

/// An order as this login's limits are held against it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    pub buy: bool,
    /// The order's worth at the price it is held to.
    pub value: Decimal,
    /// What the account would hold in the instrument with the order
    /// filled, signed, in the coin.
    pub holding_after: Decimal,
    /// The price it is held to: the limit, or a market order's worst.
    pub price: Decimal,
    /// The mid, where it is known.
    pub mid: Option<Decimal>,
    /// For a market order: how far through the mid it may fill, in percent.
    pub market_pct: Option<Decimal>,
}

/// The limit of this login's that the order breaks, in words that name it;
/// `None` where it breaks none. A limit galata-markets states no figure
/// for is not checked here: galata-markets places nothing while one is
/// missing, and such an account cannot be chosen.
pub fn broken(limits: &OrderLimits, order: &Held) -> Option<String> {
    use crate::format as f;
    let figure = |text: &Option<String>| text.as_deref()?.parse::<Decimal>().ok();
    if let Some(limit) = figure(&limits.order_usd)
        && order.value > limit
    {
        return Some(format!(
            "The order is worth {}, more than this login\u{2019}s order limit of {}.",
            f::usd(order.value.round_dp(2)),
            f::usd(limit)
        ));
    }
    if let Some(limit) = figure(&limits.instrument_usd) {
        let held = (order.holding_after * order.price).abs();
        if held > limit {
            return Some(format!(
                "With this order the holding would be worth {}, more than this login\u{2019}s limit of {} in one instrument.",
                f::usd(held.round_dp(2)),
                f::usd(limit)
            ));
        }
    }
    if let Some(band) = figure(&limits.price_band_pct) {
        if let Some(pct) = order.market_pct {
            if pct > band {
                return Some(format!(
                    "A market order may fill up to {}% through the mid, more than this login\u{2019}s price band of {}%.",
                    pct.normalize(),
                    band.normalize()
                ));
            }
        } else if let Some(mid) = order.mid.filter(|mid| !mid.is_zero()) {
            // Through the mid: a buy above it, a sell below it.
            let through = if order.buy {
                order.price - mid
            } else {
                mid - order.price
            } / mid
                * Decimal::ONE_HUNDRED;
            if through > band {
                return Some(format!(
                    "The price is {}% through the mid of {}, more than this login\u{2019}s price band of {}%.",
                    through.round_dp(1).normalize(),
                    mid.normalize(),
                    band.normalize()
                ));
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(status: &str, filled: &str) -> Outcome {
        serde_json::from_value(serde_json::json!({
            "client_order_id": "a", "status": status, "filled": filled,
            "average_price": "66.81", "reason": "too far from the mid",
            "refused_by": "exec", "cancelled_by": "venue",
        }))
        .unwrap()
    }

    #[test]
    fn an_outcome_is_read_by_its_status_and_what_filled() {
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        assert_eq!(
            read(&outcome("filled", "1.5")),
            Placed::Filled {
                size: Some(d("1.5")),
                average: Some(d("66.81"))
            }
        );
        assert_eq!(read(&outcome("open", "0")), Placed::Resting);
        assert_eq!(read(&outcome("waiting", "0")), Placed::Resting);
        assert_eq!(
            read(&outcome("open", "0.5")),
            Placed::Partly {
                size: d("0.5"),
                average: Some(d("66.81")),
                rests: true
            }
        );
        assert_eq!(
            read(&outcome("cancelled", "0.5")),
            Placed::Partly {
                size: d("0.5"),
                average: Some(d("66.81")),
                rests: false
            }
        );
        assert_eq!(
            read(&outcome("cancelled", "0")),
            Placed::Cancelled {
                by: Some("venue".into()),
                reason: None
            }
        );
        assert_eq!(
            read(&outcome("refused", "0")),
            Placed::Refused {
                by: Refuser::Exec,
                reason: "too far from the mid".into()
            }
        );
        assert_eq!(
            read(&outcome("rejected", "0")),
            Placed::Refused {
                by: Refuser::Venue,
                reason: "too far from the mid".into()
            }
        );
        assert_eq!(read(&outcome("submitted", "0")), Placed::Sent);
        assert!(matches!(read(&outcome("odd", "0")), Placed::Unknown(_)));
    }

    #[test]
    fn an_order_that_breaks_a_limit_is_named_with_the_limit() {
        let d = |s: &str| s.parse::<Decimal>().unwrap();
        let limits = OrderLimits {
            order_usd: Some("1000".into()),
            instrument_usd: Some("5000".into()),
            price_band_pct: Some("5".into()),
            ..OrderLimits::default()
        };
        let order = |value: &str, after: &str, price: &str| Held {
            buy: true,
            value: d(value),
            holding_after: d(after),
            price: d(price),
            mid: Some(d("100")),
            market_pct: None,
        };
        assert_eq!(broken(&limits, &order("1000", "10", "100")), None);
        assert_eq!(
            broken(&limits, &order("1000.5", "10", "100")).as_deref(),
            Some(
                "The order is worth $1,000.50, more than this login\u{2019}s order limit of $1,000.00."
            )
        );
        // Small itself, but on top of what is held.
        assert_eq!(
            broken(&limits, &order("500", "55", "100")).as_deref(),
            Some(
                "With this order the holding would be worth $5,500.00, more than this login\u{2019}s limit of $5,000.00 in one instrument."
            )
        );
        // A short holding counts by its size.
        assert!(broken(&limits, &order("500", "-55", "100")).is_some());
        // A buy 6% above the mid; a sell that far above it is not through.
        assert_eq!(
            broken(&limits, &order("530", "5", "106")).as_deref(),
            Some(
                "The price is 6% through the mid of 100, more than this login\u{2019}s price band of 5%."
            )
        );
        let mut sell = order("530", "5", "106");
        sell.buy = false;
        assert_eq!(broken(&limits, &sell), None);
        sell.price = d("94");
        assert!(broken(&limits, &sell).is_some());
        // A market order within the band, and with a narrower band.
        let mut market = order("500", "5", "105");
        market.market_pct = Some(d("5"));
        assert_eq!(broken(&limits, &market), None);
        let narrow = OrderLimits {
            price_band_pct: Some("3".into()),
            ..limits.clone()
        };
        assert_eq!(
            broken(&narrow, &market).as_deref(),
            Some(
                "A market order may fill up to 5% through the mid, more than this login\u{2019}s price band of 3%."
            )
        );
        // No mid known: the band is galata-markets' to hold.
        let mut blind = order("530", "5", "106");
        blind.mid = None;
        assert_eq!(broken(&limits, &blind), None);
    }

    #[test]
    fn a_markets_size_step_is_its_lot_size() {
        let listed: Vec<Instrument> = serde_json::from_value(serde_json::json!([
            {"venue": "v", "ticker": "BTC", "reference": {"lot_size": "0.00100"}},
            {"venue": "v", "ticker": "DOGE", "reference": {"lot_size": "1"}},
            {"venue": "v", "ticker": "NEW", "reference": null},
        ]))
        .unwrap();
        assert_eq!(asset(&listed, "BTC").map(|a| a.sz_decimals), Some(3));
        assert_eq!(asset(&listed, "DOGE").map(|a| a.sz_decimals), Some(0));
        assert_eq!(asset(&listed, "NEW"), None);
        assert_eq!(asset(&listed, "GONE"), None);
    }
}
