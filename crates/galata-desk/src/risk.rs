//! The Risk section: the whole book's risk across every venue, as
//! galata-markets serves galata-risk's newest measurement (`add-risk-controls`).
//!
//! The desk computes no risk figure and reads no venue for one. It shows
//! the 1-day VaR at 99%, the gross exposure, each factor's exposure and share
//! of the VaR, each limit's state and when the book was measured; or, for a
//! book that could not be measured, every reason galata-markets gives.
//!
//! galata-markets' address is saved in Settings and its token in the
//! keychain. The section reads it every 30 seconds while an account is
//! connected; [`Risk::reconnect`] starts again after Settings change it.

use std::cell::RefCell;

use galata_desk_core::market::feed::{Clock, system_clock};
#[cfg(not(test))]
use galata_desk_core::risk::{Client, RiskFeed};
use galata_desk_core::risk::{MARKETS_TOKEN_NAME, Measurement, RiskError, RiskSnapshot};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, Task, TestSupportExt, Window, div, px};

use crate::Core;
use crate::theme::Palette;
use crate::ui;

/// A measurement older than this is said to be stale: galata-risk measures
/// at least every five minutes.
pub const STALE_MS: u64 = 15 * 60 * 1000;

/// What the section last drew, for tests.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawn {
    /// `not-connected`, `loading`, `unreachable`, `not-measured`,
    /// `measured` or `unmeasured`.
    pub state: &'static str,
    /// The cards along the top, as `name: value`.
    pub cards: Vec<String>,
    /// The factors table, one line per factor: factor, exposure, share.
    pub factors: Vec<String>,
    /// Each limit, as `name: state`.
    pub limits: Vec<String>,
    /// Each reason the book was not measured, as `what: why`.
    pub reasons: Vec<String>,
    /// When the book was measured, as the section states it.
    pub measured: String,
    /// The problem with the latest read, if any.
    pub problem: String,
}

pub struct Risk {
    snapshot: RiskSnapshot,
    /// An address and a token are saved.
    connected: bool,
    clock: Clock,
    drawn: RefCell<Drawn>,
    #[cfg(not(test))]
    _feed: Option<RiskFeed>,
    _watch: Task<()>,
}

impl Risk {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            snapshot: RiskSnapshot::default(),
            connected: false,
            clock: system_clock(),
            drawn: RefCell::new(Drawn::default()),
            #[cfg(not(test))]
            _feed: None,
            _watch: Task::ready(()),
        };
        this.reconnect(cx);
        this
    }

    /// Read galata-markets as Settings now say: a new reader when an address
    /// and token are saved, none otherwise.
    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        let core = Core::get(cx);
        let token = core.secrets.get(MARKETS_TOKEN_NAME).ok().flatten();
        let url = core.markets_url.clone();
        self.snapshot = RiskSnapshot::default();
        self.connected = url.is_some() && token.is_some();
        // The headless tests give the view its snapshots directly.
        #[cfg(not(test))]
        {
            self._feed = None;
            self._watch = Task::ready(());
            if let (Some(url), Some(token)) = (url, token) {
                let feed = {
                    let _io = core.runtime.enter();
                    RiskFeed::start(Client::new(url, token))
                };
                let mut snapshots = feed.snapshots();
                self._watch = cx.spawn(async move |this, cx| {
                    while snapshots.changed().await.is_ok() {
                        let snapshot = snapshots.borrow_and_update().clone();
                        if this
                            .update(cx, |this: &mut Self, cx| this.set_snapshot(snapshot, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                });
                self._feed = Some(feed);
            }
        }
        #[cfg(test)]
        let _ = (url, token);
        cx.notify();
    }

    pub fn set_snapshot(&mut self, snapshot: RiskSnapshot, cx: &mut Context<Self>) {
        self.snapshot = snapshot;
        cx.notify();
    }

    fn measured_line(&self, m: &Measurement) -> String {
        let now = (self.clock)();
        let at_ms = (m.measured_at / 1000).max(0) as u64;
        let age = now.saturating_sub(at_ms);
        let minutes = age / 60_000;
        let ago = match minutes {
            0 => "less than a minute ago".to_string(),
            1 => "1 minute ago".to_string(),
            n if n < 120 => format!("{n} minutes ago"),
            n => format!("{} hours ago", n / 60),
        };
        if age > STALE_MS {
            format!("Measured {ago}: galata-risk may have stopped.")
        } else {
            format!("Measured {ago}.")
        }
    }

    fn body(&self, drawn: &mut Drawn) -> AnyElement {
        if !self.connected {
            drawn.state = "not-connected";
            return ui::panel()
                .id("risk-not-connected")
                .test_support()
                .p_5()
                .gap_2()
                .child(ui::label(
                    "The book's risk comes from galata-markets. Connect it in Settings, under galata-markets, with its address and the desk's token.",
                ))
                .into_any_element();
        }
        if let Some(problem) = &self.snapshot.problem {
            drawn.problem = problem.to_string();
        }
        let Some(book) = &self.snapshot.book else {
            return match &self.snapshot.problem {
                None => {
                    drawn.state = "loading";
                    h_flex()
                        .id("risk-loading")
                        .test_support()
                        .gap_3()
                        .child(ui::placeholder(px(220.), px(64.)))
                        .child(ui::placeholder(px(220.), px(64.)))
                        .child(ui::label("Asking galata-markets\u{2026}"))
                        .into_any_element()
                }
                Some(RiskError::NotMeasured) => {
                    drawn.state = "not-measured";
                    ui::panel()
                        .id("risk-not-measured")
                        .test_support()
                        .p_5()
                        .child(ui::label(
                            "galata-markets has no measurement of the book yet: galata-risk has not published one.",
                        ))
                        .into_any_element()
                }
                Some(problem) => {
                    drawn.state = "unreachable";
                    ui::notice(format!("The book's risk cannot be read. {problem}"))
                        .id("risk-problem")
                        .test_support()
                        .into_any_element()
                }
            };
        };
        let m = &book.measurement;
        drawn.measured = self.measured_line(m);
        let mut page = v_flex().gap(px(16.));
        if let Some(problem) = &self.snapshot.problem {
            page = page.child(
                ui::notice(format!("Showing the last measurement read. {problem}"))
                    .id("risk-stale")
                    .test_support(),
            );
        }

        let var = m.var_99_usd;
        let mut cards = h_flex().gap_3().flex_wrap();
        let var_text = var.map(usd).unwrap_or_else(|| "\u{2014}".into());
        cards = cards.child(card(
            "1-day VaR 99%".into(),
            var_text,
            "EWMA \u{3bb} 0.94 over daily returns".into(),
            drawn,
        ));
        cards = cards.child(card(
            "Gross exposure".into(),
            m.gross_usd.map(usd).unwrap_or_else(|| "\u{2014}".into()),
            "Every position across every venue".into(),
            drawn,
        ));
        if let Some(top) = m
            .factors
            .iter()
            .filter(|f| f.share_pct.is_some())
            .max_by(|a, b| a.share_pct.partial_cmp(&b.share_pct).unwrap())
        {
            cards = cards.child(card(
                "Largest factor".into(),
                format!("{} {:.0}%", top.factor, top.share_pct.unwrap_or(0.0)),
                "Its share of the VaR".into(),
                drawn,
            ));
        }
        page = page.child(cards).child(
            ui::label(drawn.measured.clone())
                .id("risk-measured")
                .test_support(),
        );

        if m.measured() {
            drawn.state = "measured";
        } else {
            drawn.state = "unmeasured";
            let mut reasons = v_flex().gap(px(4.));
            for u in &m.unmeasured {
                drawn.reasons.push(format!("{}: {}", u.what, u.why));
                reasons = reasons.child(
                    h_flex()
                        .gap_2()
                        .child(ui::figure(u.what.clone(), px(13.)))
                        .child(ui::label(u.why.clone())),
                );
            }
            page = page.child(
                ui::panel()
                    .id("risk-unmeasured")
                    .test_support()
                    .px_5()
                    .py_4()
                    .gap_2()
                    .child(heading("The book cannot be measured"))
                    .child(reasons),
            );
        }

        let mut factors = v_flex().px_5().py_4().gap(px(2.)).child(heading("Factors"));
        factors = factors.child(
            h_flex()
                .child(ui::label("Factor").w(px(140.)))
                .child(ui::label("Exposure").w(px(140.)))
                .child(ui::label("Component VaR").w(px(140.)))
                .child(ui::label("Share of VaR")),
        );
        let mut sorted = m.factors.clone();
        sorted.sort_by(|a, b| {
            b.exposure_usd
                .abs()
                .partial_cmp(&a.exposure_usd.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for f in &sorted {
            let share = f
                .share_pct
                .map(|s| format!("{s:.1}%"))
                .unwrap_or_else(|| "\u{2014}".into());
            let component = f
                .component_usd
                .map(usd)
                .unwrap_or_else(|| "\u{2014}".into());
            drawn.factors.push(format!(
                "{} {} {}",
                f.factor,
                usd_signed(f.exposure_usd),
                share
            ));
            factors = factors.child(
                h_flex()
                    .h(px(28.))
                    .child(ui::figure(f.factor.clone(), px(13.)).w(px(140.)))
                    .child(
                        ui::figure(usd_signed(f.exposure_usd), px(13.))
                            .w(px(140.))
                            .text_color(ui::tone_of(sign(f.exposure_usd))),
                    )
                    .child(ui::figure(component, px(13.)).w(px(140.)))
                    .child(ui::figure(share, px(13.))),
            );
        }
        page = page.child(ui::panel().id("risk-factors").test_support().child(factors));

        let mut limits = v_flex().px_5().py_4().gap(px(2.)).child(heading("Limits"));
        for (name, state) in &m.limits {
            let word = match state.state.as_str() {
                "not_set" => "not set".to_string(),
                "within" => format!(
                    "within: {} of {}",
                    state.figure.map(usd).unwrap_or_default(),
                    state.limit.map(usd).unwrap_or_default()
                ),
                "breached" => format!(
                    "breached: {} over {}",
                    state.figure.map(usd).unwrap_or_default(),
                    state.limit.map(usd).unwrap_or_default()
                ),
                "unmeasured" => "unmeasured".to_string(),
                other => other.to_string(),
            };
            drawn.limits.push(format!("{}: {word}", limit_name(name)));
            let tone = if state.state == "breached" {
                Palette::loss()
            } else {
                Palette::text()
            };
            limits = limits.child(ui::row(
                limit_name(name),
                ui::figure(word, px(13.)).text_color(tone),
            ));
        }
        if m.limits.is_empty() {
            limits = limits.child(ui::label("galata-risk evaluates no limit."));
        }
        page = page.child(ui::panel().id("risk-limits").test_support().child(limits));
        if let Some(proxy) = &m.proxy {
            page = page.child(ui::label(format!("{proxy}.")).text_size(px(12.)));
        }
        page.into_any_element()
    }
}

impl Render for Risk {
    fn render(&mut self, _: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let mut drawn = Drawn::default();
        let body = self.body(&mut drawn);
        *self.drawn.borrow_mut() = drawn;
        div()
            .id("risk")
            .test_support()
            .size_full()
            .overflow_y_scroll()
            .child(
                h_flex().w_full().justify_center().child(
                    v_flex()
                        .w_full()
                        .max_w(px(1440.))
                        .gap(px(16.))
                        .p_5()
                        .child(
                            div()
                                .text_size(px(15.))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child("The book across every venue"),
                        )
                        .child(body),
                ),
            )
    }
}

// ---- Formatting -------------------------------------------------------------

fn limit_name(name: &str) -> String {
    match name {
        "var_99" => "1-day VaR 99%".into(),
        "gross" => "Gross exposure".into(),
        "factor_share" => "Largest factor's share".into(),
        other => other.into(),
    }
}

fn heading(text: &'static str) -> gpui_kit::Div {
    div()
        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
        .text_size(px(12.5))
        .pb_1()
        .child(text)
}

fn sign(v: f64) -> i32 {
    if v.round() > 0.0 {
        1
    } else if v.round() < 0.0 {
        -1
    } else {
        0
    }
}

fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Whole dollars: `$4,213`, `-$950`.
pub(crate) fn usd(v: f64) -> String {
    let r = v.round();
    let sign = if r < 0.0 { "-" } else { "" };
    format!("{sign}${}", group(r.abs() as u64))
}

/// Whole dollars with a sign: `+$2,400`, `-$21,000`, `$0`.
pub(crate) fn usd_signed(v: f64) -> String {
    if v.round() > 0.0 {
        format!("+{}", usd(v))
    } else {
        usd(v)
    }
}

/// A card along the top.
fn card(name: String, value: String, note: String, drawn: &mut Drawn) -> AnyElement {
    drawn.cards.push(format!("{name}: {value}"));
    ui::panel()
        .w(px(240.))
        .px_4()
        .py_3()
        .gap(px(4.))
        .child(ui::label(name))
        .child(ui::figure(value, px(22.)))
        .child(ui::label(note).text_size(px(12.)))
        .into_any_element()
}

#[cfg(test)]
impl Risk {
    pub fn drawn(&self) -> Drawn {
        self.drawn.borrow().clone()
    }

    pub fn set_clock(&mut self, clock: Clock) {
        self.clock = clock;
    }

    pub fn connected(&self) -> bool {
        self.connected
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting() {
        assert_eq!(usd(4213.4), "$4,213");
        assert_eq!(usd(-950.0), "-$950");
        assert_eq!(usd_signed(2400.0), "+$2,400");
        assert_eq!(usd_signed(-21000.0), "-$21,000");
        assert_eq!(usd_signed(0.2), "$0");
        assert_eq!(limit_name("var_99"), "1-day VaR 99%");
    }
}
