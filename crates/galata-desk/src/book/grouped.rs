//! **The book by account, and its cards** (`redesign-desk-portfolio`).
//!
//! Positions are grouped by account, each group headed by its account,
//! REAL, its venue and its role, with its net and gross; rows are counted
//! in USD equivalent (a perpetual at delta 1, an option at size × delta ×
//! its underlying's mark); each group ends with a Net row and the book with
//! a Whole book line. The four cards lead the section: value, PnL over 24
//! hours, margin with the nearest liquidation, protective orders resting.
//! A figure that cannot be worked out reads unknown, never zero.

use galata_desk_core::book::Book as Accounts;
use galata_desk_core::book_history::History;
use galata_desk_core::model::{AccountRef, OrderRow, Period, PositionRow};
use galata_desk_core::rust_decimal::Decimal;

/// `+ $6,050`, `− $4,050`, `$0`: whole dollars, signed.
pub fn usd_signed(value: Decimal) -> String {
    let body = whole(value.abs());
    if value.round() > Decimal::ZERO {
        format!("+ ${body}")
    } else if value.round() < Decimal::ZERO {
        format!("\u{2212} ${body}")
    } else {
        "$0".into()
    }
}

/// `$14,150`: whole dollars.
pub fn usd_whole(value: Decimal) -> String {
    format!("${}", whole(value.abs()))
}

fn whole(value: Decimal) -> String {
    let digits = value.round().normalize().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `+ 50.00`, `− 5.00`, `0.00`: a PnL figure.
pub fn pnl(value: Decimal) -> String {
    let body = galata_desk_core::format::usd(value.abs())
        .trim_start_matches('$')
        .to_string();
    if value.round_dp(2) > Decimal::ZERO {
        format!("+ {body}")
    } else if value.round_dp(2) < Decimal::ZERO {
        format!("\u{2212} {body}")
    } else {
        body
    }
}

/// One account's group.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub account: AccountRef,
    /// `master`, `sub_account`, or `None` where not stated.
    pub role: Option<String>,
    /// Its positions, largest USD equivalent first.
    pub rows: Vec<PositionRow>,
    pub net: Decimal,
    pub gross: Decimal,
    pub pnl: Decimal,
    /// Rows whose USD equivalent is unknown, left out of net and gross.
    pub left_out: usize,
    pub options: bool,
}

impl Group {
    /// The group's header, in words: `hyperliquid/acct · REAL · hyperliquid
    /// · master · net + $6,050 · gross $14,150`.
    pub fn header(&self) -> String {
        let mut words = format!(
            "{} \u{00B7} REAL \u{00B7} {}",
            self.account.label(),
            self.account.venue
        );
        match self.role.as_deref() {
            Some("master") => words.push_str(" \u{00B7} master"),
            Some("sub_account") => words.push_str(" \u{00B7} sub-account"),
            _ => {}
        }
        if self.options {
            words.push_str(" \u{00B7} options counted at delta");
        }
        words.push_str(&format!(
            " \u{00B7} net {} \u{00B7} gross {}",
            usd_signed(self.net),
            usd_whole(self.gross)
        ));
        if self.left_out > 0 {
            words.push_str(&match self.left_out {
                1 => " \u{00B7} leaves out 1 option".to_string(),
                n => format!(" \u{00B7} leaves out {n} options"),
            });
        }
        words
    }
}

/// Every account holding a position, largest gross first.
pub fn groups(positions: &[PositionRow], book: Option<&Accounts>) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for p in positions.iter().filter(|p| !p.size.is_zero()) {
        let Some(account) = &p.account else { continue };
        let at = match groups.iter().position(|g| &g.account == account) {
            Some(at) => at,
            None => {
                let role = book.and_then(|b| {
                    b.accounts
                        .iter()
                        .find(|a| &a.account == account)
                        .and_then(|a| a.role.clone())
                });
                groups.push(Group {
                    account: account.clone(),
                    role,
                    rows: Vec::new(),
                    net: Decimal::ZERO,
                    gross: Decimal::ZERO,
                    pnl: Decimal::ZERO,
                    left_out: 0,
                    options: false,
                });
                groups.len() - 1
            }
        };
        let g = &mut groups[at];
        g.pnl += p.pnl;
        g.options |= p.option.is_some();
        match p.usd_equivalent() {
            Some(usd) => {
                g.net += usd;
                g.gross += usd.abs();
            }
            None => g.left_out += 1,
        }
        g.rows.push(p.clone());
    }
    for g in &mut groups {
        g.rows
            .sort_by_key(|p| std::cmp::Reverse(p.usd_equivalent().map(|u| u.abs())));
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.gross));
    groups
}

/// The whole book: net, gross and PnL of every group.
pub fn whole_book(groups: &[Group]) -> (Decimal, Decimal, Decimal) {
    groups.iter().fold(
        (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO),
        |(n, g, p), x| (n + x.net, g + x.gross, p + x.pnl),
    )
}

/// The four cards, in words, each `None` where unknown with why.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cards {
    /// `$100,000.00`, and `5 sub-accounts, 2 venues`.
    pub value: (String, String),
    /// `+ $85.00`, and `+ 0.09%`; or unknown, and which account.
    pub pnl: (String, String),
    /// `20.0%`, and `nearest liquidation 30% away (BTC)`.
    pub margin: (String, String),
    /// `3 resting`, and `2 stops, 1 take-profit`.
    pub protective: (String, String),
    /// Whether the PnL is a gain: drawn in the gain colour.
    pub gain: Option<bool>,
}

fn plural(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

pub fn cards(
    book: &Accounts,
    history: Option<&History>,
    positions: &[PositionRow],
    orders: &[OrderRow],
) -> Cards {
    let mut cards = Cards::default();
    // Value: the real accounts and their venues.
    let mut venues: Vec<&str> = book
        .accounts
        .iter()
        .map(|a| a.account.venue.as_str())
        .collect();
    venues.sort();
    venues.dedup();
    cards.value = (
        book.equity()
            .map_or("unknown".into(), galata_desk_core::format::usd),
        format!(
            "{}, {}",
            plural(book.accounts.len(), "sub-account", "sub-accounts"),
            plural(venues.len(), "venue", "venues")
        ),
    );
    // PnL over 24 hours, from the PnL history; unknown names who.
    cards.pnl = match history {
        None => ("unknown".into(), "the PnL history is being read".into()),
        Some(history) => {
            let unread = history.unread();
            let pnl = history.pnl(Period::Day);
            let value = history.value(Period::Day);
            let mut without: Vec<String> = unread.iter().map(|s| s.to_string()).collect();
            without.extend(pnl.without.iter().cloned());
            without.sort();
            without.dedup();
            match (pnl.points.first(), pnl.points.last(), value.points.first()) {
                _ if !without.is_empty() => (
                    "unknown".into(),
                    format!("no PnL history of {}", without.join(", ")),
                ),
                (Some(first), Some(last), Some(day_ago)) if pnl.points.len() > 1 => {
                    let change = last.value - first.value;
                    cards.gain = Some(change >= Decimal::ZERO);
                    let share = if day_ago.value.is_zero() {
                        "of no value".to_string()
                    } else {
                        let pct = (change / day_ago.value * Decimal::from(100)).round_dp(2);
                        let sign = if pct >= Decimal::ZERO {
                            "+"
                        } else {
                            "\u{2212}"
                        };
                        format!("{sign} {:.2}%", pct.abs())
                    };
                    let body = galata_desk_core::format::usd(change.abs());
                    let sign = if change >= Decimal::ZERO {
                        "+"
                    } else {
                        "\u{2212}"
                    };
                    (format!("{sign} {body}"), share)
                }
                _ => (
                    "unknown".into(),
                    "no PnL history in the last 24 hours".into(),
                ),
            }
        }
    };
    // Margin used as a share, and the nearest liquidation.
    let used = match (book.margin_used(), book.equity()) {
        (Some(used), Some(value)) if !value.is_zero() => {
            format!("{:.1}%", (used / value * Decimal::from(100)).round_dp(1))
        }
        _ => "unknown".into(),
    };
    let nearest = positions
        .iter()
        .filter_map(|p| {
            let (mark, liq) = (p.mark?, p.liquidation?);
            (!mark.is_zero()).then(|| ((mark - liq).abs() / mark, p.market.clone()))
        })
        .min_by_key(|(d, _)| *d);
    cards.margin = (
        used,
        match nearest {
            Some((d, market)) => format!(
                "nearest liquidation {}% away ({market})",
                (d * Decimal::from(100)).round()
            ),
            None => "no liquidation price stated".into(),
        },
    );
    // Protective orders: triggers that only reduce, by kind.
    let protective: Vec<&OrderRow> = orders
        .iter()
        .filter(|o| o.reduce_only && (o.trigger.is_some() || o.trigger_px.is_some()))
        .collect();
    let tps = protective
        .iter()
        .filter(|o| o.kind.to_ascii_lowercase().contains("take profit"))
        .count();
    let stops = protective.len() - tps;
    cards.protective = (
        format!("{} resting", protective.len()),
        format!(
            "{}, {}",
            plural(stops, "stop", "stops"),
            plural(tps, "take-profit", "take-profits")
        ),
    );
    cards
}
