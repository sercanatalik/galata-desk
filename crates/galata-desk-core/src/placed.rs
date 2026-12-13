//! **Who placed an order or a fill**, as galata-markets states it
//! (`account-data-access`, "An account's fills and orders say who placed
//! them"), and the book's PnL split by it (`portfolio-overview`, "Who made
//! the PnL").
//!
//! galata-markets decodes the order's client id: a granted client by name,
//! an algo by name (its number where the registry names none), placed
//! outside Galata, or unknown where it holds no order for the fill. A row
//! from a galata-markets that states none is unknown too.

use rust_decimal::Decimal;
use serde_json::Value;

/// Who placed it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PlacedBy {
    /// A granted client: `desk`, `mcp`.
    Client(String),
    /// An algo, by name, or by its number where the registry names none.
    Algo(String),
    /// Placed at the venue, outside Galata.
    Outside,
    /// Not stated.
    Unknown,
}

impl PlacedBy {
    /// From a row's `placed_by`: either the word alone (`outside`,
    /// `unknown`) or `{"kind": …, "name": …}`, the kind also read from `by`
    /// and the name from `number` (decided while applying, 2026-12-13: the
    /// desk reads both shapes until galata-markets' is settled).
    pub fn of(row: &Value) -> PlacedBy {
        let field = &row["placed_by"];
        let (kind, name) = match field {
            Value::String(word) => (Some(word.as_str()), None),
            Value::Object(_) => (
                field["kind"].as_str().or_else(|| field["by"].as_str()),
                field["name"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| field["number"].as_u64().map(|n| n.to_string())),
            ),
            _ => (None, None),
        };
        match (kind, name) {
            (Some("client"), Some(name)) => PlacedBy::Client(name),
            (Some("algo"), Some(name)) => PlacedBy::Algo(name),
            (Some("outside"), _) => PlacedBy::Outside,
            _ => PlacedBy::Unknown,
        }
    }

    /// As History's "Placed by" says it.
    pub fn words(&self) -> String {
        match self {
            PlacedBy::Client(name) if name == "desk" => "By hand (desk)".into(),
            PlacedBy::Client(name) => format!("By hand ({name})"),
            PlacedBy::Algo(name) => name.clone(),
            PlacedBy::Outside => "Placed outside Galata".into(),
            PlacedBy::Unknown => "unknown".into(),
        }
    }

    /// Whether it was a person's order: the desk's or another granted
    /// client's (`mcp` counts with the desk's, decided on the owner's
    /// delegation, 2026-12-13).
    pub fn by_hand(&self) -> bool {
        matches!(self, PlacedBy::Client(_))
    }
}

/// Whether a row is a protective order's, or one of its fills.
pub fn protective(row: &Value) -> bool {
    row["protective"].as_bool().unwrap_or(false)
}

/// The book's PnL over a window, split by who placed the orders that made
/// it: each part the closed PnL less the fees of its fills.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Made {
    pub by_hand: Decimal,
    pub algos: Decimal,
    pub outside: Decimal,
    /// Fills whose maker is not stated: how many, and what they made.
    pub unknown: Option<(usize, Decimal)>,
}

impl Made {
    /// Add up `fills`: each its maker, its closed PnL and its fee.
    pub fn of<'a>(
        fills: impl Iterator<Item = (&'a PlacedBy, Option<Decimal>, Option<Decimal>)>,
    ) -> Made {
        let mut made = Made::default();
        for (by, closed, fee) in fills {
            let figure = closed.unwrap_or_default() - fee.unwrap_or_default();
            match by {
                PlacedBy::Client(_) => made.by_hand += figure,
                PlacedBy::Algo(_) => made.algos += figure,
                PlacedBy::Outside => made.outside += figure,
                PlacedBy::Unknown => {
                    let (n, sum) = made.unknown.get_or_insert((0, Decimal::ZERO));
                    *n += 1;
                    *sum += figure;
                }
            }
        }
        made
    }

    /// The parts together.
    pub fn total(&self) -> Decimal {
        self.by_hand + self.algos + self.outside + self.unknown.map_or(Decimal::ZERO, |(_, s)| s)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn placed_by_is_read_in_either_shape_and_unknown_where_not_stated() {
        let of = |v: Value| PlacedBy::of(&json!({ "placed_by": v }));
        assert_eq!(
            of(json!({"kind": "client", "name": "desk"})),
            PlacedBy::Client("desk".into())
        );
        assert_eq!(
            of(json!({"by": "algo", "number": 7})),
            PlacedBy::Algo("7".into())
        );
        assert_eq!(of(json!("outside")), PlacedBy::Outside);
        assert_eq!(of(json!("unknown")), PlacedBy::Unknown);
        assert_eq!(PlacedBy::of(&json!({})), PlacedBy::Unknown);
        assert_eq!(PlacedBy::Client("desk".into()).words(), "By hand (desk)");
        assert!(PlacedBy::Client("mcp".into()).by_hand());
    }

    #[test]
    fn the_pnl_is_split_by_maker_and_unknown_only_where_there_is_any() {
        let d = |n: i64| Some(Decimal::from(n));
        let desk = PlacedBy::Client("desk".into());
        let algo = PlacedBy::Algo("algo-1".into());
        let fills = [(&desk, d(71), d(1)), (&algo, d(16), d(1))];
        let made = Made::of(fills.into_iter());
        assert_eq!(
            (made.by_hand, made.algos, made.outside),
            (Decimal::from(70), Decimal::from(15), Decimal::ZERO)
        );
        assert_eq!(made.unknown, None);
        let unknown = PlacedBy::Unknown;
        let made = Made::of([(&unknown, d(5), None), (&unknown, d(3), None)].into_iter());
        assert_eq!(made.unknown, Some((2, Decimal::from(8))));
    }
}
