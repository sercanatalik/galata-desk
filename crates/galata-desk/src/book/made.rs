//! **Who made the PnL, and how each real algo did**
//! (`redesign-desk-portfolio`, design D5, D6).
//!
//! "Who made it" counts the closed PnL less fees of the book's fills over
//! the last 24 hours, by who placed each order, as galata-markets states it;
//! "unknown" shows only where there is any. "Algo performance" lists every
//! algo on a real account with its own figures, summed in the desk; a
//! figure unknown for one algo makes the total say it leaves it out.

use std::rc::Rc;

use galata_desk_core::algos::lines::{self, Line};
use galata_desk_core::placed::Made;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, SharedString, TestSupportExt, div, px};

use super::Book;
use super::grouped::pnl;
use crate::theme::{MONO, Palette};
use crate::ui;

/// What opens the Algos section.
pub type OpenAlgos = Rc<dyn Fn(&mut App)>;

/// What Book knows of who made the PnL and of the algos.
#[derive(Default)]
pub(super) struct Figures {
    /// The last 24 hours' fills, split by maker; `Err` where they could not
    /// be read.
    pub(super) made: Option<Result<Made, String>>,
    /// Every algo's line, real and paper; `None` until read.
    pub(super) lines: Option<Vec<Line>>,
    pub(super) open_algos: Option<OpenAlgos>,
}

/// "Who made it", line by line.
pub fn made_lines(made: &Option<Result<Made, String>>) -> Vec<String> {
    match made {
        None => vec!["Reading the last 24 hours' fills\u{2026}".into()],
        Some(Err(why)) => vec![format!("The fills could not be read: {why}")],
        Some(Ok(made)) => {
            let mut lines = vec![
                format!("By hand (desk) {}", pnl(made.by_hand)),
                format!("Algos, real {}", pnl(made.algos)),
                format!("Placed outside Galata {}", pnl(made.outside)),
            ];
            if let Some((n, sum)) = made.unknown {
                lines.push(format!(
                    "Unknown {} ({n} fill{} whose maker is not stated)",
                    pnl(sum),
                    if n == 1 { "" } else { "s" }
                ));
            }
            lines.push("Counts closed PnL less fees of fills: unrealised PnL has no maker.".into());
            lines
        }
    }
}

const COLUMNS: [&str; 4] = ["24 hours", "1 week", "1 month", "All"];

/// "Algo performance", line by line: one per real algo, then the total,
/// then the note on paper algos.
pub fn algo_lines(lines: &Option<Vec<Line>>) -> Vec<String> {
    let Some(all) = lines else {
        return vec!["Reading the algos\u{2026}".into()];
    };
    let real: Vec<&Line> = all.iter().filter(|l| !l.paper).collect();
    let figure =
        |f: Option<galata_desk_core::rust_decimal::Decimal>| f.map_or("unknown".to_string(), pnl);
    let mut out: Vec<String> = real
        .iter()
        .map(|l| {
            format!(
                "{} {} {} {} {} {}",
                l.name,
                l.state.label(),
                l.account,
                l.pnl.map(figure).join(" "),
                l.trades.map_or("unknown".to_string(), |t| t.to_string()),
                l.holding_usd
                    .map_or("unknown".to_string(), super::grouped::usd_whole),
            )
        })
        .collect();
    if real.is_empty() {
        out.push("No algo trades a real account in this environment.".into());
    } else {
        let totals = lines::totals(&real);
        let mut total = format!("Total {} accounts", real.len());
        for (ix, t) in totals.pnl.iter().enumerate() {
            total.push(' ');
            total.push_str(&pnl(t.sum));
            if !t.left_out.is_empty() {
                total.push_str(&format!(
                    " ({} leaves out {})",
                    COLUMNS[ix],
                    t.left_out.join(", ")
                ));
            }
        }
        out.push(total);
    }
    out.push("Paper algos are not shown here. They and their paper accounts are in Algos.".into());
    out
}

impl Book {
    /// What the last 24 hours' fills made, by maker (tests set it).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_made(&mut self, made: Result<Made, String>, cx: &mut Context<Self>) {
        self.figures.made = Some(made);
        cx.notify();
    }

    /// Every algo's line (tests set it).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn set_algo_lines(&mut self, lines: Vec<Line>, cx: &mut Context<Self>) {
        self.figures.lines = Some(lines);
        cx.notify();
    }

    /// What opens Algos, from "Open Algos".
    pub fn set_open_algos(&mut self, open: OpenAlgos) {
        self.figures.open_algos = Some(open);
    }

    /// What protects the book, for the Risk section: positions with a
    /// stop resting, protective orders, execution accounts halted. Each is
    /// `None` until what it is counted from has been read.
    pub fn protection(&self) -> crate::risk_overview::Protection {
        let positions = self.snapshot.holdings.data.as_ref().map(|h| {
            h.positions
                .iter()
                .filter(|p| !p.size.is_zero())
                .collect::<Vec<_>>()
        });
        let orders = self.snapshot.orders.data.as_ref();
        let protective: Option<Vec<_>> = orders.map(|all| {
            all.iter()
                .filter(|o| o.reduce_only && (o.trigger.is_some() || o.trigger_px.is_some()))
                .collect()
        });
        let with_stop = |p: &galata_desk_core::model::PositionRow| {
            protective.as_ref().is_some_and(|all| {
                all.iter().any(|o| {
                    o.account == p.account
                        && o.market == p.market
                        && o.dex == p.dex
                        && !o.kind.to_ascii_lowercase().contains("take profit")
                })
            })
        };
        crate::risk_overview::Protection {
            positions: positions
                .as_ref()
                .filter(|_| protective.is_some())
                .map(|all| (all.len(), all.iter().filter(|p| with_stop(p)).count())),
            protective: protective.as_ref().map(Vec::len),
            halted: self
                .acts
                .accounts
                .as_ref()
                .map(|all| all.iter().filter(|a| a.halted == Some(true)).count()),
        }
    }

    /// Every algo's line as last read, for the Algos section's cards.
    pub fn algo_lines(&self) -> Option<Vec<Line>> {
        self.figures.lines.clone()
    }

    pub fn who_made_it(&self) -> Vec<String> {
        made_lines(&self.figures.made)
    }

    pub fn algo_performance(&self) -> Vec<String> {
        algo_lines(&self.figures.lines)
    }

    /// Read the last 24 hours' fills and every algo's figures, now and
    /// every five minutes. The headless tests hand them in.
    #[cfg(not(test))]
    pub(super) fn read_figures(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let runtime = crate::Core::get(cx).runtime.clone();
        self.figures_task = cx.spawn(async move |this, cx| {
            loop {
                let accounts: Vec<_> = this
                    .update(cx, |this: &mut Self, _| {
                        this.accounts()
                            .map(|b| b.accounts.iter().map(|a| a.account.clone()).collect())
                            .unwrap_or_default()
                    })
                    .unwrap_or_default();
                let client = client.clone();
                let read = runtime.spawn(async move {
                    let now = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(0, |d| d.as_micros() as i64);
                    let made = if accounts.is_empty() {
                        None
                    } else {
                        let read = galata_desk_core::records::read(
                            &client,
                            &accounts,
                            &[galata_desk_core::records::Tab::Trades],
                            now - 86_400_000_000,
                            now,
                        )
                        .await;
                        Some(Ok(Made::of(
                            read.trades
                                .iter()
                                .map(|t| (&t.placed_by, t.closed_pnl, t.fee)),
                        )))
                    };
                    let lines = match client.algos().await {
                        Ok(algos) => Some(lines::read(&client, &algos).await),
                        Err(_) => None,
                    };
                    (made, lines)
                });
                let Ok((made, lines)) = read.await else { break };
                let kept = this.update(cx, |this: &mut Self, cx| {
                    if made.is_some() {
                        this.figures.made = made;
                    }
                    if lines.is_some() {
                        this.figures.lines = lines;
                    }
                    cx.notify();
                });
                if kept.is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(300))
                    .await;
            }
        });
    }

    /// The two panels, as drawn on their tabs.
    pub(super) fn made_panel(&self) -> AnyElement {
        let lines = self.who_made_it();
        v_flex()
            .id("book-who-made-it")
            .p_4()
            .gap_2()
            .aria_label(lines.join(". "))
            .child(ui::heading("WHO MADE IT, 24 HOURS"))
            .children(lines.into_iter().map(|line| {
                div()
                    .font_family(MONO)
                    .text_size(px(13.))
                    .child(SharedString::from(line))
            }))
            .test_support()
            .into_any_element()
    }

    pub(super) fn algos_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let lines = self.algo_performance();
        v_flex()
            .id("book-algo-performance")
            .p_4()
            .gap_2()
            .aria_label(lines.join(". "))
            .child(
                h_flex()
                    .child(ui::heading("ALGO PERFORMANCE"))
                    .child(div().flex_1())
                    .child(
                        Button::new("book-open-algos")
                            .small()
                            .ghost()
                            .label("Open Algos")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(open) = this.figures.open_algos.clone() {
                                    open(cx);
                                }
                            })),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .text_size(px(11.))
                    .text_color(Palette::muted())
                    .child("Algo · State · Account · 24 hours · 1 week · 1 month · All · Trades · Holding now"),
            )
            .children(lines.into_iter().map(|line| {
                div()
                    .font_family(MONO)
                    .text_size(px(13.))
                    .child(SharedString::from(line))
            }))
            .test_support()
            .into_any_element()
    }
}
