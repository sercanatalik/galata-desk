//! The one way an action leaves the app.
//!
//! Every action passes the same checks, in the same order, before the key is
//! read: no development override, mainnet trading switched on, a key saved,
//! and that key approved for the connected account. The view asks
//! [`Trader::availability`] to decide what to draw, and the action asks it
//! again: a disabled button is a courtesy, this is the guarantee.
//!
//! The key is read from the keychain for one action and dropped. It is never
//! kept here, and no error or `Debug` output carries it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rust_decimal::Decimal;

use super::assets::Asset;
use super::exchange::{self, Answer};
use super::rules::{self, Checked};
use super::sign::{self, Action, CancelOne, Grouping, Modify, OrderKind, OrderWire, Tpsl, Trigger};
use crate::api_key::ApiKey;
use crate::connect::Address;
use crate::network::Network;
use crate::secrets::{Secrets, api_key_name};
use crate::venue::{ActiveAsset, Info, Side, Transport, VenueError};

/// Why no action can be taken now.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Unavailable {
    /// A development endpoint override is in force: the app is read-only.
    #[error("a development endpoint override is in force, so the app is read-only")]
    Overridden,
    #[error("trading on mainnet is switched off")]
    MainnetOff,
    #[error("no API key is saved for {}", .0.label())]
    NoKey(Network),
    /// The venue does not list the key's wallet as an API wallet of the
    /// connected account.
    #[error("the saved key cannot act for this account")]
    KeyNotApproved,
    /// The venue could not be asked about the key. Not remembered: the next
    /// action asks again.
    #[error("the key could not be checked: {0}")]
    KeyCheckFailed(String),
    /// The accounts shown are galata-markets', and this view sends no order
    /// for them.
    #[error("orders for these accounts are not sent from here")]
    ReadOnly,
    /// The keychain refused, or holds something that is not a key.
    #[error("the saved key could not be read: {0}")]
    Keychain(String),
}

/// What the gate needs to know about where the app stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Standing {
    pub network: Network,
    /// A development endpoint override is in force.
    pub overridden: bool,
    /// The user has switched on trading on mainnet.
    pub mainnet_allowed: bool,
    /// The connected account.
    pub account: Address,
}

/// **An order's client id**, Hyperliquid's `cloid`: sixteen random bytes,
/// sent as `0x` and 32 hex digits, so the order can be found by it whatever
/// the venue answers (`attribute-real-accounts`, `order-actions`). A new one
/// for every order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ClientId([u8; 16]);

impl ClientId {
    /// A new id, from the operating system's randomness.
    pub fn fresh() -> Self {
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes).expect("the operating system provides randomness");
        Self(bytes)
    }

    /// An id of these bytes: a test's, to compare orders by.
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(bytes)
    }

    /// As the venue takes it: `0x` and 32 lower-case hex digits.
    pub fn hex(&self) -> String {
        let mut out = String::from("0x");
        for b in self.0 {
            out.push_str(&format!("{b:02x}"));
        }
        out
    }
}

/// An order to act on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    /// The market's asset number.
    pub asset: u32,
    pub oid: u64,
}

/// What an amended order keeps from the order it replaces.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub side: Side,
    pub reduce_only: bool,
    /// Time in force, as the venue spells it.
    pub tif: String,
}

/// A position to close, as the view knows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Holding {
    pub asset: Asset,
    /// Signed: negative is short.
    pub size: Decimal,
}

impl Holding {
    /// The order that takes `size` off this position at `price`. Always
    /// reduce-only, and always on the other side: a long is closed by
    /// selling, a short by buying. Nothing here can add to a position or
    /// turn it around.
    fn closing(&self, price: Decimal, size: Decimal, tif: &str) -> OrderWire {
        OrderWire {
            a: self.asset.number,
            b: self.size < Decimal::ZERO,
            p: rules::wire(price),
            s: rules::wire(size),
            r: true,
            t: OrderKind::limit(tif),
            c: Some(ClientId::fresh().hex()),
        }
    }
}

impl Holding {
    /// A position-wide take-profit or stop-loss at `at`, closing the whole
    /// position at market when triggered. Size `0` is how the venue takes a
    /// position-wide one: it then covers the position whatever its size. The
    /// order's own price bounds the market fill, 10% past the trigger.
    fn trigger(&self, at: Decimal, tpsl: Tpsl) -> OrderWire {
        let buy = self.size < Decimal::ZERO;
        let worst = rules::slippage(at, buy, &self.asset, rules::TRIGGER_SLIPPAGE_PCT);
        OrderWire {
            a: self.asset.number,
            b: buy,
            p: rules::wire(worst),
            s: "0".into(),
            r: true,
            t: OrderKind::Trigger(Trigger {
                is_market: true,
                trigger_px: rules::wire(at),
                tpsl,
            }),
            c: Some(ClientId::fresh().hex()),
        }
    }
}

/// What to do with one of a position's take-profit and stop-loss.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    /// Leave it as it is, set or not.
    Keep,
    /// Set it at this price: move it if it is set, place it if not.
    At(Decimal),
    /// Remove it.
    Remove,
}

/// A position's take-profit and stop-loss as the venue lists them now, by
/// order id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TpslNow {
    pub tp: Option<u64>,
    pub sl: Option<u64>,
}

/// One request of a TP/SL change, and what came of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TpslStep {
    pub kind: TpslRequest,
    /// The levels the request was about, in the order of its outcomes.
    pub levels: Vec<Tpsl>,
    pub answer: Result<Answer, Unavailable>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TpslRequest {
    Move,
    Place,
    Remove,
}

/// An order from the order ticket: the one kind of order that may open or
/// add to a position. Every other method builds reduce-only orders only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewOrder {
    pub asset: Asset,
    pub buy: bool,
    /// In the coin, already on the market's size step.
    pub size: Decimal,
    pub pricing: Pricing,
    /// Only shrink the current position.
    pub reduce_only: bool,
    /// A take-profit and a stop-loss for the size this order opens, sent
    /// with it in the same request.
    pub take_profit: Option<Decimal>,
    pub stop_loss: Option<Decimal>,
    /// The entry's client id, chosen before it is sent so its strategy can be
    /// stored under it first. Its take-profit and stop-loss get their own.
    pub client_id: ClientId,
}

impl NewOrder {
    /// A market trigger on the other side of this order, for its size: the
    /// order's own take-profit or stop-loss.
    fn trigger(&self, at: Decimal, tpsl: Tpsl) -> OrderWire {
        let worst = rules::slippage(at, !self.buy, &self.asset, rules::TRIGGER_SLIPPAGE_PCT);
        OrderWire {
            a: self.asset.number,
            b: !self.buy,
            p: rules::wire(worst),
            s: rules::wire(self.size),
            r: true,
            t: OrderKind::Trigger(Trigger {
                is_market: true,
                trigger_px: rules::wire(at),
                tpsl,
            }),
            c: Some(ClientId::fresh().hex()),
        }
    }

    /// The action that places it: the entry, then its take-profit and its
    /// stop-loss when it has them.
    fn action(&self) -> Action {
        let (price, tif) = match self.pricing {
            Pricing::Market { worst } => (worst, "Ioc"),
            Pricing::Limit { price } => (price, "Gtc"),
        };
        let mut orders = vec![OrderWire {
            a: self.asset.number,
            b: self.buy,
            p: rules::wire(price),
            s: rules::wire(self.size),
            r: self.reduce_only,
            t: OrderKind::limit(tif),
            c: Some(self.client_id.hex()),
        }];
        if let Some(at) = self.take_profit {
            orders.push(self.trigger(at, Tpsl::Tp));
        }
        if let Some(at) = self.stop_loss {
            orders.push(self.trigger(at, Tpsl::Sl));
        }
        let grouping = if orders.len() > 1 {
            Grouping::NormalTpsl
        } else {
            Grouping::Na
        };
        Action::Order { orders, grouping }
    }
}

/// How a close is priced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pricing {
    /// Fill at once at this price or better, or not at all.
    Market { worst: Decimal },
    /// Rest on the book at this price.
    Limit { price: Decimal },
}

pub struct Trader<T> {
    info: Info<T>,
    exchange: T,
    secrets: Arc<dyn Secrets>,
    standing: Standing,
    /// Whether a key's wallet may act for the account, by wallet address.
    /// Only answers the venue gave are kept.
    approved: Mutex<HashMap<String, bool>>,
    last_nonce: AtomicU64,
}

impl<T: Transport + Clone> Trader<T> {
    /// `info` asks the venue questions; `exchange` carries actions.
    pub fn new(info: T, exchange: T, secrets: Arc<dyn Secrets>, standing: Standing) -> Self {
        Self {
            info: Info::new(info),
            exchange,
            secrets,
            standing,
            approved: Mutex::default(),
            last_nonce: AtomicU64::new(0),
        }
    }

    pub fn standing(&self) -> &Standing {
        &self.standing
    }

    /// The saved key for the network in use.
    fn key(&self) -> Result<ApiKey, Unavailable> {
        let network = self.standing.network;
        let stored = self
            .secrets
            .get(api_key_name(network))
            .map_err(|e| Unavailable::Keychain(e.to_string()))?
            .ok_or(Unavailable::NoKey(network))?;
        ApiKey::parse(&stored).map_err(|_| Unavailable::Keychain("it is not a key".into()))
    }

    /// The wallet the saved key belongs to, to show who would sign. Reads
    /// the keychain; `None` when there is no readable key.
    pub fn wallet(&self) -> Option<Address> {
        self.key().ok().map(|key| key.address())
    }

    /// Whether an action could be taken now, without asking the venue.
    /// Reads the keychain.
    pub fn availability(&self) -> Result<(), Unavailable> {
        if self.standing.overridden {
            return Err(Unavailable::Overridden);
        }
        if self.standing.network == Network::Mainnet && !self.standing.mainnet_allowed {
            return Err(Unavailable::MainnetOff);
        }
        let key = self.key()?;
        match self.approved.lock().unwrap().get(key.address().as_str()) {
            Some(false) => Err(Unavailable::KeyNotApproved),
            _ => Ok(()),
        }
    }

    /// The key, once every check has passed, the venue's included.
    async fn cleared(&self) -> Result<ApiKey, Unavailable> {
        self.availability()?;
        let key = self.key()?;
        let wallet = key.address();
        let known = self.approved.lock().unwrap().get(wallet.as_str()).copied();
        let approved = match known {
            Some(approved) => approved,
            None => {
                let role = self
                    .info
                    .user_role(wallet.as_str())
                    .await
                    .map_err(|e| Unavailable::KeyCheckFailed(e.to_string()))?;
                let acts_for = role.data.and_then(|d| d.user).unwrap_or_default();
                let approved = role.role == "agent"
                    && acts_for.eq_ignore_ascii_case(self.standing.account.as_str());
                self.approved
                    .lock()
                    .unwrap()
                    .insert(wallet.as_str().to_string(), approved);
                approved
            }
        };
        if approved {
            Ok(key)
        } else {
            Err(Unavailable::KeyNotApproved)
        }
    }

    /// The time in milliseconds, and never a number used before: the venue
    /// refuses a nonce it has seen.
    fn nonce(&self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let mut next = now;
        let _ = self
            .last_nonce
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |last| {
                next = now.max(last + 1);
                Some(next)
            });
        next
    }

    async fn act(&self, action: Action) -> Result<Answer, Unavailable> {
        let key = self.cleared().await?;
        let nonce = self.nonce();
        let signature = sign::sign(&key, &action, nonce, self.standing.network);
        // The key has done its work.
        drop(key);
        Ok(exchange::send(&self.exchange, &action, nonce, &signature).await)
    }

    /// The mid price of `coin` (without a dex prefix) on `dex`, to price a
    /// market close. A public question: no guard applies.
    pub async fn mid(&self, dex: &str, coin: &str) -> Result<Option<Decimal>, VenueError> {
        self.info.mid(dex, coin).await
    }

    /// The connected account's leverage and tradeable size in `coin` (the
    /// venue's name: `HYPE`, `xyz:NVDA`). A public question: no guard
    /// applies.
    pub async fn active_asset(&self, coin: &str) -> Result<ActiveAsset, VenueError> {
        self.info
            .active_asset(self.standing.account.as_str(), coin)
            .await
    }

    /// The market `coin` on `dex` as an action names it: its asset number
    /// and size step, from the venue's list of dexes and that dex's markets
    /// (the same path open orders and positions take). `None` when the
    /// venue does not list it.
    pub async fn market(&self, dex: &str, coin: &str) -> Result<Option<Asset>, VenueError> {
        let dexes = self.info.perp_dexs().await?;
        let meta = self.info.perp_meta(dex).await?;
        Ok(super::assets::perp(&dexes, dex, &meta, coin))
    }

    /// Take `size` off a position, at market or at a limit.
    pub async fn close(
        &self,
        position: &Holding,
        size: Decimal,
        pricing: Pricing,
    ) -> Result<Answer, Unavailable> {
        let order = match pricing {
            Pricing::Market { worst } => position.closing(worst, size, "Ioc"),
            Pricing::Limit { price } => position.closing(price, size, "Gtc"),
        };
        self.act(Action::Order {
            orders: vec![order],
            grouping: Grouping::Na,
        })
        .await
    }

    /// Close each position whole, at market, in one request. The answer has
    /// one outcome per position, in the same order.
    pub async fn close_all(&self, positions: &[(Holding, Decimal)]) -> Result<Answer, Unavailable> {
        self.act(Action::Order {
            orders: positions
                .iter()
                .map(|(p, worst)| p.closing(*worst, p.size.abs(), "Ioc"))
                .collect(),
            grouping: Grouping::Na,
        })
        .await
    }

    /// Place an order from the order ticket. The only method that may open
    /// or add to a position: everything else here is reduce-only.
    pub async fn place(&self, order: &NewOrder) -> Result<Answer, Unavailable> {
        self.act(order.action()).await
    }

    /// Set, move or remove a position's take-profit and stop-loss.
    ///
    /// Up to three requests, in this order: move the levels that exist,
    /// place the ones that do not, remove the ones cleared. A level that
    /// exists is never cancelled to be placed again, so the position is
    /// never left without it while it moves. Each request is reported; a
    /// later one is sent even when an earlier one was refused, since each
    /// concerns other levels. Nothing is sent when nothing changes.
    pub async fn set_tpsl(
        &self,
        position: &Holding,
        now: TpslNow,
        tp: Level,
        sl: Level,
    ) -> Vec<TpslStep> {
        let levels = [(Tpsl::Tp, now.tp, tp), (Tpsl::Sl, now.sl, sl)];
        let mut moves = Vec::new();
        let mut places = Vec::new();
        let mut removes = Vec::new();
        for (kind, oid, level) in levels {
            match (level, oid) {
                (Level::At(price), Some(oid)) => moves.push((kind, oid, price)),
                (Level::At(price), None) => places.push((kind, price)),
                (Level::Remove, Some(oid)) => removes.push((kind, oid)),
                (Level::Remove, None) | (Level::Keep, _) => {}
            }
        }
        let mut steps = Vec::new();
        if !moves.is_empty() {
            let action = Action::BatchModify {
                modifies: moves
                    .iter()
                    .map(|(kind, oid, price)| Modify {
                        oid: *oid,
                        // Moved in place, by its id: its client id is the
                        // venue's to keep.
                        order: OrderWire {
                            c: None,
                            ..position.trigger(*price, *kind)
                        },
                    })
                    .collect(),
            };
            steps.push(TpslStep {
                kind: TpslRequest::Move,
                levels: moves.iter().map(|m| m.0).collect(),
                answer: self.act(action).await,
            });
        }
        if !places.is_empty() {
            let action = Action::Order {
                orders: places
                    .iter()
                    .map(|(kind, price)| position.trigger(*price, *kind))
                    .collect(),
                grouping: Grouping::PositionTpsl,
            };
            steps.push(TpslStep {
                kind: TpslRequest::Place,
                levels: places.iter().map(|p| p.0).collect(),
                answer: self.act(action).await,
            });
        }
        if !removes.is_empty() {
            let action = Action::Cancel {
                cancels: removes
                    .iter()
                    .map(|(_, oid)| CancelOne {
                        a: position.asset.number,
                        o: *oid,
                    })
                    .collect(),
            };
            steps.push(TpslStep {
                kind: TpslRequest::Remove,
                levels: removes.iter().map(|r| r.0).collect(),
                answer: self.act(action).await,
            });
        }
        steps
    }

    /// Cancel these orders, in one request. The answer has one outcome per
    /// order, in the same order.
    pub async fn cancel(&self, orders: &[Target]) -> Result<Answer, Unavailable> {
        self.act(Action::Cancel {
            cancels: orders
                .iter()
                .map(|t| CancelOne {
                    a: t.asset,
                    o: t.oid,
                })
                .collect(),
        })
        .await
    }

    /// Replace an order with one at a checked price and size, keeping its
    /// side, reduce-only setting and time in force.
    pub async fn amend(
        &self,
        order: Target,
        to: &Checked,
        kept: &Kept,
    ) -> Result<Answer, Unavailable> {
        self.act(Action::BatchModify {
            modifies: vec![Modify {
                oid: order.oid,
                order: OrderWire {
                    a: order.asset,
                    b: kept.side == Side::Buy,
                    p: to.price_text.clone(),
                    s: to.size_text.clone(),
                    r: kept.reduce_only,
                    t: OrderKind::limit(kept.tif.clone()),
                    // An amend names the order by its id; its client id is
                    // the venue's to keep.
                    c: None,
                },
            }],
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    fn order(client_id: ClientId) -> NewOrder {
        NewOrder {
            asset: Asset {
                number: 4,
                sz_decimals: 2,
                spot: false,
            },
            buy: true,
            size: Decimal::from_str("1.5").unwrap(),
            pricing: Pricing::Limit {
                price: Decimal::from_str("66.5").unwrap(),
            },
            reduce_only: false,
            take_profit: Some(Decimal::from_str("70").unwrap()),
            stop_loss: Some(Decimal::from_str("60").unwrap()),
            client_id,
        }
    }

    fn cloids(action: &Action) -> Vec<String> {
        match action {
            Action::Order { orders, .. } => orders.iter().filter_map(|o| o.c.clone()).collect(),
            _ => Vec::new(),
        }
    }

    #[test]
    fn every_order_carries_its_own_client_id_in_the_venues_form() {
        let (one, two) = (ClientId::fresh(), ClientId::fresh());
        assert_ne!(one, two);
        let first = cloids(&order(one).action());
        let second = cloids(&order(two).action());
        // The entry carries the id it was given; its TP and SL their own.
        assert_eq!(first[0], one.hex());
        assert_eq!(second[0], two.hex());
        let mut all: Vec<&String> = first.iter().chain(&second).collect();
        assert_eq!(all.len(), 6);
        for c in &all {
            assert!(
                c.len() == 34
                    && c.starts_with("0x")
                    && c[2..].chars().all(|h| h.is_ascii_hexdigit()),
                "{c}"
            );
        }
        all.sort();
        all.dedup();
        assert_eq!(all.len(), 6, "no two alike");
        assert_eq!(
            ClientId::from_bytes([0xab; 16]).hex(),
            "0xabababababababababababababababab"
        );
    }
}
