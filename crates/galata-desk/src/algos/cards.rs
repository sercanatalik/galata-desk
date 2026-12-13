//! **The real algos together, and the paper algos apart**
//! (`redesign-desk-algos`, `desk-algos`).
//!
//! The real card sums each real algo's own figures in the desk (design D1):
//! 24 hours, 7 days, 30 days and all time, what they hold now, and each
//! algo's share of the whole; an unknown figure is never added as zero and
//! the total names the algo it leaves out. The paper card is by epoch and is
//! never added to the real total.

use galata_desk_core::algos::lines::{self, Line};
use galata_desk_core::rust_decimal::Decimal;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, SharedString, TestSupportExt, div, px};

use crate::theme::{MONO, Palette};
use crate::ui;

/// `+ 20.00`, `− 5.00`, `0.00`, or `unknown`.
fn figure(value: Option<Decimal>) -> String {
    let Some(value) = value else {
        return "unknown".into();
    };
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

/// The real algos' card, line by line: the totals first, then one line per
/// algo with its share of all, then the total row.
pub fn real_card(all: &[Line]) -> Vec<String> {
    let real: Vec<&Line> = all.iter().filter(|l| !l.paper).collect();
    if real.is_empty() {
        return vec!["No algo trades a real account in this environment.".into()];
    }
    let totals = lines::totals(&real);
    let holding = &totals.holding_usd;
    let mut out = vec![format!(
        "{} algos \u{00B7} holding ${} now",
        real.len(),
        holding.sum.round()
    )];
    let head = ["24 hours", "7 days", "30 days", "All"];
    out.push(
        totals
            .pnl
            .iter()
            .zip(head)
            .map(|(t, label)| {
                let mut s = format!("{label} {}", figure(Some(t.sum)));
                if !t.left_out.is_empty() {
                    s.push_str(&format!(" (leaves out {})", t.left_out.join(", ")));
                }
                s
            })
            .collect::<Vec<_>>()
            .join(" \u{00B7} "),
    );
    for line in &real {
        let share = lines::share_of_all(line, &totals.pnl[3])
            .map_or("unknown".to_string(), |s| format!("{s}%"));
        out.push(format!(
            "{} {} {} {} {}",
            super::detail::shape(line.state),
            line.name,
            line.state.label(),
            line.pnl.map(figure).join(" "),
            share
        ));
    }
    out.push(format!(
        "Total {} 100%",
        totals
            .pnl
            .iter()
            .map(|t| figure(Some(t.sum)))
            .collect::<Vec<_>>()
            .join(" ")
    ));
    out
}

/// The paper algos' card: 7 days and the epoch, by algo, then the total and
/// what an epoch is. Never added to the real total.
pub fn paper_card(all: &[Line]) -> Vec<String> {
    let paper: Vec<&Line> = all.iter().filter(|l| l.paper).collect();
    if paper.is_empty() {
        return Vec::new();
    }
    let totals = lines::totals(&paper);
    let mut out = vec!["Paper algos \u{00B7} PAPER \u{00B7} never added to the real total".into()];
    for line in &paper {
        out.push(format!(
            "{} {} {} 7 days {} epoch {}",
            super::detail::shape(line.state),
            line.name,
            line.state.label(),
            figure(line.pnl[1]),
            figure(line.pnl[3])
        ));
    }
    out.push(format!(
        "Total 7 days {} epoch {}",
        figure(Some(totals.pnl[1].sum)),
        figure(Some(totals.pnl[3].sum))
    ));
    out.push("An epoch runs from a paper account's last reset.".into());
    out
}

/// The two cards, drawn side by side above the list.
pub fn draw(all: Option<&[Line]>) -> Option<AnyElement> {
    let all = all?;
    let card = |id: &'static str, lines: Vec<String>| {
        ui::panel()
            .id(id)
            .flex_1()
            .px_4()
            .py_3()
            .gap_1()
            .aria_label(lines.join(". "))
            .children(lines.into_iter().enumerate().map(|(ix, line)| {
                let row = div()
                    .text_size(px(if ix == 0 { 13. } else { 12. }))
                    .text_color(if ix == 0 {
                        Palette::text()
                    } else {
                        Palette::muted()
                    })
                    .child(SharedString::from(line));
                if ix == 0 { row } else { row.font_family(MONO) }
            }))
            .test_support()
    };
    let paper = paper_card(all);
    Some(
        h_flex()
            .gap_3()
            .items_start()
            .child(card("algos-real-card", real_card(all)))
            .children((!paper.is_empty()).then(|| card("algos-paper-card", paper)))
            .into_any_element(),
    )
}

/// The list's heading: how many algos, and how many need attention.
pub fn attention_line(states: &[galata_desk_core::algos::state::State]) -> String {
    use galata_desk_core::algos::state::State;
    let n = states
        .iter()
        .filter(|s| matches!(s, State::NotReporting | State::Failed))
        .count();
    match n {
        0 => format!("{} algos", states.len()),
        1 => format!("{} algos \u{00B7} 1 needs attention", states.len()),
        n => format!("{} algos \u{00B7} {n} need attention", states.len()),
    }
}
