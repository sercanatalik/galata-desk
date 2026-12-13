//! **Risk at a glance** (`redesign-desk-risk`): VaR and gross against
//! their limits, the book's net delta, the book by sub-book, and what
//! protects it. Each figure is what galata-markets serves; a figure it does
//! not state reads "not measured" or "unknown", never zero.

use galata_desk_core::risk::{Books, Measurement};

/// One risk limit: its name, state, figure and limit.
pub type LimitRow = (String, String, Option<f64>, Option<f64>);

/// "Close to limit" from 85% of it (decided on the owner's delegation,
/// 2026-12-13: one threshold for the whole desk).
pub const CLOSE_PCT: f64 = 85.0;

fn usd(v: f64) -> String {
    let whole = format!("{:.0}", v.abs());
    let mut out = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    format!("${out}")
}

/// One figure against its limit: `$600 of $1,000 · 60% used · within`.
fn against(figure: Option<f64>, limit: Option<(&str, Option<f64>, Option<f64>)>) -> String {
    let Some(value) = figure else {
        return "not measured".into();
    };
    match limit {
        Some((state, _, Some(cap))) if state != "not_set" && cap > 0.0 => {
            let pct = value / cap * 100.0;
            let word = match state {
                "breached" => "breached",
                _ if pct >= CLOSE_PCT => "close to limit",
                _ => "within limit",
            };
            format!(
                "{} of {} \u{00B7} {:.0}% used \u{00B7} {word}",
                usd(value),
                usd(cap),
                pct
            )
        }
        _ => format!("{} \u{00B7} no limit set", usd(value)),
    }
}

/// The three cards: VaR, gross, net delta.
pub fn cards(m: &Measurement) -> Vec<String> {
    // The measurement names a limit by its short key; a configuration's
    // name is read too.
    let limit = |keys: [&str; 2]| {
        keys.iter()
            .find_map(|k| m.limits.get(*k))
            .map(|l| (l.state.as_str(), l.figure, l.limit))
    };
    let var = format!(
        "VaR 99%, 1 day: {}",
        against(m.var_99_usd, limit(["var_99", "max_var_99_usd"]))
    );
    let gross = format!(
        "Gross exposure: {}",
        against(m.gross_usd, limit(["gross", "max_gross_usd"]))
    );
    let net = match (m.net_usd, m.gross_usd) {
        (Some(net), gross) => {
            let side = if net >= 0.0 { "long" } else { "short" };
            let sign = if net >= 0.0 { "+" } else { "\u{2212}" };
            let share = gross
                .filter(|g| *g > 0.0)
                .map(|g| format!(" \u{00B7} {:.0}% of gross", net.abs() / g * 100.0))
                .unwrap_or_default();
            format!("Net delta: {sign} {} \u{00B7} {side}{share}", usd(net))
        }
        (None, _) => "Net delta: not measured".into(),
    };
    vec![var, gross, net]
}

/// The sub-book table, line by line, then the whole book and the note.
pub fn sub_books(m: &Measurement) -> Vec<String> {
    let Some(Books { groups, unmeasured }) = &m.books else {
        return vec!["No sub-book is configured: the book is measured whole.".into()];
    };
    let opt = |v: Option<f64>| v.map_or("not measured".to_string(), usd);
    let mut out: Vec<String> = groups
        .iter()
        .map(|g| {
            let accounts = if g.accounts.is_empty() {
                g.configured.join(", ")
            } else {
                g.accounts.join(", ")
            };
            format!(
                "{} \u{00B7} {accounts} \u{00B7} gross {} \u{00B7} net {} \u{00B7} VaR {} \u{00B7} vega {}",
                g.name,
                usd(g.gross_usd),
                usd(g.net_usd),
                opt(g.var_alone_usd),
                g.vega.map_or("not measured".to_string(), |v| format!("{v:.0}")),
            )
        })
        .collect();
    out.push(format!(
        "Whole book \u{00B7} gross {} \u{00B7} net {} \u{00B7} VaR {}",
        opt(m.gross_usd),
        opt(m.net_usd),
        opt(m.var_99_usd)
    ));
    for u in unmeasured {
        out.push(format!("{}: {}", u.what, u.why));
    }
    out.push("Sub-book VaR does not add up to the book's: positions offset each other.".into());
    out
}

/// What protects the book, from its positions, open orders and execution
/// accounts, as the Portfolio section read them.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Protection {
    /// Positions held, and how many have a stop resting.
    pub positions: Option<(usize, usize)>,
    pub protective: Option<usize>,
    pub halted: Option<usize>,
}

pub fn protection(p: Option<&Protection>) -> Vec<String> {
    let unknown = || "unknown".to_string();
    let p = p.cloned().unwrap_or_default();
    vec![
        format!(
            "Positions with a stop: {}",
            p.positions
                .map_or_else(unknown, |(all, with)| format!("{with} of {all}"))
        ),
        format!(
            "Protective orders resting: {}",
            p.protective.map_or_else(unknown, |n| n.to_string())
        ),
        format!(
            "Execution accounts halted: {}",
            p.halted.map_or_else(unknown, |n| n.to_string())
        ),
        "Stops and take-profits keep resting through a galata-exec restart and a halt.".into(),
    ]
}
