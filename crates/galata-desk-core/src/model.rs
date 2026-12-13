//! The book as the screen shows it: rows built from what galata-markets
//! serves.
//!
//! Everything here is arithmetic on values already fetched: no I/O.

use rust_decimal::Decimal;

use crate::trade::assets::Asset;
use crate::trade::rules::Tpsl;

/// How a position is margined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MarginMode {
    Cross,
    Isolated,
}

/// An order's side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub enum Side {
    /// Bid.
    #[serde(rename = "B")]
    Buy,
    /// Ask.
    #[serde(rename = "A")]
    Sell,
}

/// One of the accounts galata-markets serves, by its venue and alias.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountRef {
    pub venue: String,
    pub alias: String,
}

impl AccountRef {
    pub fn new(venue: impl Into<String>, alias: impl Into<String>) -> Self {
        Self {
            venue: venue.into(),
            alias: alias.into(),
        }
    }

    /// `venue/alias`, as every screen names an account.
    pub fn label(&self) -> String {
        format!("{}/{}", self.venue, self.alias)
    }
}

/// One open perpetual position.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionRow {
    /// The account it is held in, where the rows of several are shown
    /// together; `None` where one account is all there is.
    pub account: Option<AccountRef>,
    /// The asset, without any dex prefix: `NVDA`.
    pub market: String,
    /// The builder dex it trades on; empty for the main dex.
    pub dex: String,
    pub leverage: u32,
    pub mode: MarginMode,
    /// Signed: negative is short.
    pub size: Decimal,
    pub value: Decimal,
    pub entry: Decimal,
    /// Position value over size; `None` for a zero size.
    pub mark: Option<Decimal>,
    pub pnl: Decimal,
    /// A fraction.
    pub roe: Decimal,
    pub liquidation: Option<Decimal>,
    pub margin: Decimal,
    /// Funding since the position opened: positive was received.
    pub funding: Decimal,
    /// The market as an action names it. `None` until the venue's list of
    /// the dex's markets is known; the position cannot be acted on then.
    pub asset: Option<Asset>,
    /// For an option: its delta and its underlying's mark, each `None`
    /// where not stated. `None` for a perpetual, whose delta is 1.
    pub option: Option<OptionDelta>,
}

/// What an option position is counted at (`redesign-desk-portfolio` D3).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct OptionDelta {
    /// Delta per unit of the position, signed: a put's is negative.
    pub delta: Option<Decimal>,
    /// The underlying's mark.
    pub underlying_mark: Option<Decimal>,
}

impl PositionRow {
    /// Its delta: 1 for a perpetual, the option's where stated.
    pub fn delta(&self) -> Option<Decimal> {
        match &self.option {
            None => Some(Decimal::ONE),
            Some(o) => o.delta,
        }
    }

    /// Its USD equivalent, signed: size × mark for a perpetual, size ×
    /// delta × the underlying's mark for an option. `None` where a figure
    /// it needs is not stated.
    pub fn usd_equivalent(&self) -> Option<Decimal> {
        match &self.option {
            None => self
                .mark
                .map(|mark| self.size * mark)
                .or(Some(self.signed_value())),
            Some(o) => Some(self.size * o.delta? * o.underlying_mark?),
        }
    }

    pub fn is_long(&self) -> bool {
        self.size >= Decimal::ZERO
    }

    /// The position's value with the side as its sign: negative for a short.
    /// The venue reports `value` unsigned.
    pub fn signed_value(&self) -> Decimal {
        if self.is_long() {
            self.value.abs()
        } else {
            -self.value.abs()
        }
    }
}

/// Which account a balance sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wallet {
    Perps,
    Spot,
}

/// One balance.
#[derive(Debug, Clone, PartialEq)]
pub struct BalanceRow {
    /// The account it belongs to, where several are shown together.
    pub account: Option<AccountRef>,
    pub asset: String,
    pub wallet: Wallet,
    pub total: Decimal,
    /// Held by resting orders (spot) or as margin (perps).
    pub on_hold: Decimal,
    /// What could be moved out now.
    pub available: Decimal,
    /// `None` when the venue gives no price for the asset.
    pub usd: Option<Decimal>,
}

/// One resting order.
#[derive(Debug, Clone, PartialEq)]
pub struct OrderRow {
    /// The account it belongs to, where several are shown together.
    pub account: Option<AccountRef>,
    /// Milliseconds since the epoch.
    pub placed_ms: u64,
    pub market: String,
    /// Builder dex, empty for the main dex and for spot.
    pub dex: String,
    pub kind: String,
    pub side: Side,
    pub remaining: Decimal,
    pub original: Decimal,
    pub price: Decimal,
    pub reduce_only: bool,
    /// The trigger condition, for trigger orders.
    pub trigger: Option<String>,
    pub oid: u64,
    /// The client id the venue holds for it, where it has one: by it an
    /// order is known for the desk's own, an algo's, or neither's.
    pub client_id: Option<String>,
    /// Time in force as the venue spells it. Absent for trigger orders.
    pub tif: Option<String>,
    /// A plain resting limit order: its price and size can be amended.
    pub amendable: bool,
    /// The market as an action names it. `None` until the venue's list of
    /// markets is known, or when the market is no longer in it; the order
    /// cannot be acted on then.
    pub asset: Option<Asset>,
    /// The trigger price, for trigger orders.
    pub trigger_px: Option<Decimal>,
    /// Set when the order is a position's take-profit or stop-loss, which
    /// covers the whole position. A trigger order with a fixed size is not
    /// one, and has `None`.
    pub tpsl: Option<Tpsl>,
}

/// Where the account's collateral is held, which decides how its parts add up.
///
/// Hyperliquid has account modes in which perpetuals are margined from the
/// spot balance. There the perpetuals account value is a share of the spot
/// balance, not money beside it, and adding the two counts it twice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Collateral {
    /// `default`, `disabled`: perpetuals and spot are separate pots.
    Separate,
    /// `unifiedAccount`, `portfolioMargin`: one pot, held in spot.
    InSpot,
    /// The venue did not say, or said something this build does not know.
    /// Never assumed to be one of the others.
    #[default]
    Unknown,
}

impl Collateral {
    /// The mode for the venue's own word.
    pub fn from_venue(mode: &str) -> Self {
        match mode {
            "default" | "disabled" => Collateral::Separate,
            "unifiedAccount" | "portfolioMargin" => Collateral::InSpot,
            _ => Collateral::Unknown,
        }
    }
}

/// What the account is worth, by where it sits.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Equity {
    /// The perpetuals account value. With [`Collateral::InSpot`] this is the
    /// share of the spot balance that perpetuals account for.
    pub perps: Decimal,
    pub spot: Decimal,
    pub vault: Decimal,
    /// Staked and unstaked HYPE in the staking account.
    pub staking_hype: Decimal,
    pub collateral: Collateral,
    /// The latest account value in the venue's own history, up to a minute old.
    pub venue_total: Option<Decimal>,
}

impl Equity {
    /// What the whole account is worth. Staking is reported in HYPE beside it.
    ///
    /// - Separate pots: perpetuals, spot and vaults.
    /// - Collateral in spot: spot and vaults; perpetuals are already in spot.
    /// - Unknown mode: the venue's own latest figure, because either sum
    ///   could be wrong; the three-way sum only if the venue gave none.
    pub fn total(&self) -> Decimal {
        match self.collateral {
            Collateral::Separate => self.perps + self.spot + self.vault,
            Collateral::InSpot => self.spot + self.vault,
            Collateral::Unknown => self
                .venue_total
                .unwrap_or(self.perps + self.spot + self.vault),
        }
    }
}

/// Positions, balances and orders: the part that moves with the market.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Holdings {
    pub positions: Vec<PositionRow>,
    pub balances: Vec<BalanceRow>,
    pub perps_equity: Decimal,
    pub spot_equity: Decimal,
    pub collateral: Collateral,
}

/// Newest first; ties broken by order id so the order is stable.
pub fn sort_orders(rows: &mut [OrderRow]) {
    rows.sort_by(|a, b| {
        b.placed_ms
            .cmp(&a.placed_ms)
            .then_with(|| b.oid.cmp(&a.oid))
    });
}

/// What the breakdown and chart cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Scope {
    /// Perpetuals, spot and vaults.
    #[default]
    All,
    Perps,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Period {
    Day,
    Week,
    Month,
    #[default]
    AllTime,
}

impl Period {
    pub const ALL: [Period; 4] = [Period::Day, Period::Week, Period::Month, Period::AllTime];

    pub fn label(self) -> &'static str {
        match self {
            Period::Day => "24H",
            Period::Week => "7D",
            Period::Month => "30D",
            Period::AllTime => "All-time",
        }
    }
}

impl Scope {
    pub const ALL: [Scope; 2] = [Scope::All, Scope::Perps];

    pub fn label(self) -> &'static str {
        match self {
            Scope::All => "Perps + Spot + Vaults",
            Scope::Perps => "Perps",
        }
    }
}

/// Which history the chart draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Series {
    AccountValue,
    #[default]
    Pnl,
}
