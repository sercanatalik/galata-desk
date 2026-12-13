//! The Risk section: the whole book's risk across every venue, as
//! galata-markets serves galata-risk's newest measurement (`add-risk-controls`).
//!
//! The desk computes no risk figure and reads no venue for one. It shows
//! the 1-day VaR at 99%, the gross exposure, each factor's exposure and share
//! of the VaR, each limit's state and when the book was measured; or, for a
//! book that could not be measured, every reason galata-markets gives.
//!
//! A schema 2 measurement (`extend-book-risk`) adds each factor's basis
//! breakdown (spot, perpetual, options' delta and net, with each holding
//! beneath), the options' gamma and vega losses beside the VaR, and the
//! stablecoins held. A schema 1 measurement states those as not measured.
//!
//! Each strategy's risk (`add-strategy-risk`): its VaR alone, its share of
//! the book's VaR (a hedge's negative, and said so), what no strategy
//! accounts for, and the diversification; or why none is stated.
//!
//! With an environment open the section reads that environment's
//! galata-markets, which admits this Mac by its Tailscale login: no address
//! or token is kept for it ([`Risk::of_environment`]). Without one, the
//! wallet's section reads the galata-markets whose address is saved in
//! Settings and whose token is in the keychain; [`Risk::reconnect`] starts
//! again after Settings change it. Either reads every 30 seconds.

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
    /// The basis breakdown, one line per factor: spot, perp, options, net.
    pub basis: Vec<String>,
    /// The holdings beneath each factor: factor, venue/account instrument,
    /// leg, USD.
    pub legs: Vec<String>,
    /// The options per underlying: gamma loss and vega loss.
    pub options: Vec<String>,
    /// The stablecoins held, as `venue/account asset amount`.
    pub stablecoins: Vec<String>,
    /// Why the breakdown and option figures are absent, for a schema 1
    /// measurement; empty otherwise.
    pub not_measured: String,
    /// Each underlying's USD greeks (schema 3): `factor delta gamma/1% vega/vol
    /// theta/day`.
    pub greeks: Vec<String>,
    /// Each underlying's ladder, one line per shock: `factor shock spot net
    /// options pnl gamma`.
    pub ladder: Vec<String>,
    /// Each underlying's nearest expiries: `factor date left contracts delta`.
    pub expiries: Vec<String>,
    /// Why an underlying's ladders are absent, as `factor what: why`.
    pub option_reasons: Vec<String>,
    /// Options awaiting settlement, as `name amount`.
    pub settling: Vec<String>,
    /// Why the options' non-linear figures are absent, for a schema 1 or 2
    /// measurement; empty otherwise.
    pub option_risk_not_measured: String,
    /// Each strategy: `name alone share share%`, `unattributed` last.
    pub strategies: Vec<String>,
    /// The diversification, as stated.
    pub diversification: String,
    /// Why no strategy's figures are stated, as `what: why`.
    pub strategy_reasons: Vec<String>,
}

pub struct Risk {
    snapshot: RiskSnapshot,
    /// An address and a token are saved, or an environment is open.
    connected: bool,
    /// It reads the open environment's galata-markets, and nothing in
    /// Settings changes that.
    environment: bool,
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
            environment: false,
            clock: system_clock(),
            drawn: RefCell::new(Drawn::default()),
            #[cfg(not(test))]
            _feed: None,
            _watch: Task::ready(()),
        };
        this.reconnect(cx);
        this
    }

    /// The open environment's Risk, read through `client`: `None` in a
    /// screenshot run, which is handed what it shows.
    pub fn of_environment(
        client: Option<galata_desk_core::markets::Client>,
        cx: &mut Context<Self>,
    ) -> Self {
        #[cfg_attr(test, allow(unused_mut))]
        let mut this = Self {
            snapshot: RiskSnapshot::default(),
            connected: true,
            environment: true,
            clock: system_clock(),
            drawn: RefCell::new(Drawn::default()),
            #[cfg(not(test))]
            _feed: None,
            _watch: Task::ready(()),
        };
        // The headless tests give the view its snapshots directly.
        #[cfg(not(test))]
        if let Some(client) = client {
            let feed = {
                let _io = Core::get(cx).runtime.enter();
                RiskFeed::start(client)
            };
            this.watch(&feed, cx);
            this._feed = Some(feed);
        }
        #[cfg(test)]
        let _ = (client, cx);
        this
    }

    /// Show each snapshot `feed` reads, for as long as the view lives.
    #[cfg(not(test))]
    fn watch(&mut self, feed: &RiskFeed, cx: &mut Context<Self>) {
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
    }

    /// Read galata-markets as Settings now say: a new reader when an address
    /// and token are saved, none otherwise. An environment's Risk is left
    /// as it is.
    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        if self.environment {
            return;
        }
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
                self.watch(&feed, cx);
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
        if let Some(o) = m.options.as_ref().filter(|o| !o.underlyings.is_empty()) {
            let or_dash = |v: Option<f64>| v.map(usd).unwrap_or_else(|| "\u{2014}".into());
            cards = cards.child(card(
                "Gamma loss 99%".into(),
                or_dash(o.gamma_loss_99_usd),
                "Options' gamma, a 1-day move at 99%; beside the VaR".into(),
                drawn,
            ));
            cards = cards.child(card(
                format!("Vega loss +{} vol", o.vega_shock_points),
                or_dash(o.vega_loss_usd),
                "Options' vega at the stated shock; beside the VaR".into(),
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
        page = strategies_table(m, page, drawn);
        page = self.basis_and_options(m, page, drawn);
        page = self.option_risk(m, page, drawn);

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

impl Risk {
    /// The basis breakdown, the options per underlying and the stablecoins
    /// (schema 2), or that they are not measured (schema 1).
    fn basis_and_options(
        &self,
        m: &Measurement,
        mut page: gpui_kit::Div,
        drawn: &mut Drawn,
    ) -> gpui_kit::Div {
        if m.schema < 2 {
            drawn.not_measured =
                "The breakdown by spot, perpetual and options, and the options' gamma and vega, are not measured by this galata-risk.".into();
            return page.child(
                ui::label(drawn.not_measured.clone())
                    .id("risk-basis-not-measured")
                    .test_support(),
            );
        }
        let mut basis = v_flex()
            .px_5()
            .py_4()
            .gap(px(2.))
            .child(heading("Spot, perpetual and options"))
            .child(
                h_flex()
                    .child(ui::label("Factor").w(px(140.)))
                    .child(ui::label("Spot").w(px(120.)))
                    .child(ui::label("Perpetual").w(px(120.)))
                    .child(ui::label("Options").w(px(120.)))
                    .child(ui::label("Net")),
            );
        let mut rows = m.breakdown.clone();
        rows.sort_by(|a, b| {
            b.net_usd
                .abs()
                .partial_cmp(&a.net_usd.abs())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        for b in &rows {
            drawn.basis.push(format!(
                "{} spot {} perp {} options {} net {}",
                b.factor,
                usd_signed(b.spot_usd),
                usd_signed(b.perp_usd),
                usd_signed(b.options_usd),
                usd_signed(b.net_usd)
            ));
            let cell = |v: f64, w: f32| {
                ui::figure(usd_signed(v), px(13.))
                    .w(px(w))
                    .text_color(ui::tone_of(sign(v)))
            };
            basis = basis.child(
                h_flex()
                    .h(px(28.))
                    .child(ui::figure(b.factor.clone(), px(13.)).w(px(140.)))
                    .child(cell(b.spot_usd, 120.))
                    .child(cell(b.perp_usd, 120.))
                    .child(cell(b.options_usd, 120.))
                    .child(cell(b.net_usd, 120.)),
            );
            for l in &b.legs {
                let name = format!("{}/{} {}", l.venue, l.account, l.instrument);
                drawn.legs.push(format!(
                    "{} {name} {} {}",
                    b.factor,
                    l.leg,
                    usd_signed(l.usd)
                ));
                basis = basis.child(
                    h_flex()
                        .h(px(22.))
                        .pl(px(16.))
                        .child(ui::label(name).w(px(364.)))
                        .child(ui::label(l.leg.clone()).w(px(80.)))
                        .child(ui::figure(usd_signed(l.usd), px(12.))),
                );
            }
        }
        page = page.child(ui::panel().id("risk-basis").test_support().child(basis));

        if let Some(o) = m.options.as_ref().filter(|o| !o.underlyings.is_empty()) {
            let or_dash = |v: Option<f64>| v.map(usd).unwrap_or_else(|| "\u{2014}".into());
            let mut options = v_flex()
                .px_5()
                .py_4()
                .gap(px(2.))
                .child(heading("Options, beside the VaR"))
                .child(
                    h_flex()
                        .child(ui::label("Underlying").w(px(140.)))
                        .child(ui::label("Gamma loss 99%").w(px(160.)))
                        .child(ui::label(format!("Vega loss +{} vol", o.vega_shock_points))),
                );
            for u in &o.underlyings {
                drawn.options.push(format!(
                    "{} gamma {} vega {}",
                    u.factor,
                    or_dash(u.gamma_loss_99_usd),
                    or_dash(u.vega_loss_usd)
                ));
                options = options.child(
                    h_flex()
                        .h(px(28.))
                        .child(ui::figure(u.factor.clone(), px(13.)).w(px(140.)))
                        .child(ui::figure(or_dash(u.gamma_loss_99_usd), px(13.)).w(px(160.)))
                        .child(ui::figure(or_dash(u.vega_loss_usd), px(13.))),
                );
            }
            drawn.options.push(format!(
                "Total gamma {} vega {}",
                or_dash(o.gamma_loss_99_usd),
                or_dash(o.vega_loss_usd)
            ));
            options = options.child(
                h_flex()
                    .h(px(28.))
                    .child(ui::label("Total").w(px(140.)))
                    .child(ui::figure(or_dash(o.gamma_loss_99_usd), px(13.)).w(px(160.)))
                    .child(ui::figure(or_dash(o.vega_loss_usd), px(13.))),
            );
            for u in &o.unmeasured {
                options = options.child(ui::label(format!("{}: {}", u.what, u.why)));
            }
            page = page.child(ui::panel().id("risk-options").test_support().child(options));
        }

        if !m.stablecoins.is_empty() {
            let mut stable = v_flex()
                .px_5()
                .py_4()
                .gap(px(2.))
                .child(heading("Stablecoins, no price risk"));
            for c in &m.stablecoins {
                let line = format!("{}/{} {}", c.venue, c.account, c.asset);
                drawn
                    .stablecoins
                    .push(format!("{line} {}", group(c.amount.round().abs() as u64)));
                stable = stable.child(ui::row(
                    line,
                    ui::figure(group(c.amount.round().abs() as u64), px(13.)),
                ));
            }
            page = page.child(
                ui::panel()
                    .id("risk-stablecoins")
                    .test_support()
                    .child(stable),
            );
        }
        page
    }
}

impl Risk {
    /// Each underlying's USD greeks, spot ladder, gamma ladder and nearest
    /// expiries (schema 3, `option-risk`), or why they are absent.
    fn option_risk(
        &self,
        m: &Measurement,
        mut page: gpui_kit::Div,
        drawn: &mut Drawn,
    ) -> gpui_kit::Div {
        let holds_options = m
            .options
            .as_ref()
            .is_some_and(|o| !o.underlyings.is_empty());
        let Some(r) = &m.option_risk else {
            if m.schema >= 2 && holds_options {
                drawn.option_risk_not_measured =
                    "The options' greeks in USD, their spot and gamma ladders and their nearest expiries are not measured by this galata-risk.".into();
                page = page.child(
                    ui::label(drawn.option_risk_not_measured.clone())
                        .id("risk-option-risk-not-measured")
                        .test_support(),
                );
            }
            return page;
        };
        let or_dash = |v: Option<f64>| v.map(usd_signed).unwrap_or_else(|| "\u{2014}".into());
        for u in &r.underlyings {
            let g = &u.greeks_usd;
            drawn.greeks.push(format!(
                "{} delta {} gamma/1% {} vega/vol {} theta/day {}",
                u.factor,
                or_dash(g.delta),
                or_dash(g.gamma_1pct),
                or_dash(g.vega_point),
                or_dash(g.theta_day)
            ));
            let greek = |name: &'static str, v: Option<f64>| {
                v_flex()
                    .w(px(150.))
                    .child(ui::label(name).text_size(px(12.)))
                    .child(
                        ui::figure(or_dash(v), px(15.))
                            .text_color(ui::tone_of(v.map(sign).unwrap_or(0))),
                    )
            };
            let mut panel = v_flex()
                .px_5()
                .py_4()
                .gap(px(10.))
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_size(px(12.5))
                        .child(format!("{} options", u.factor)),
                )
                .child(
                    h_flex()
                        .gap_3()
                        .flex_wrap()
                        .child(greek("Delta $", g.delta))
                        .child(greek("Gamma $ per 1%", g.gamma_1pct))
                        .child(greek("Vega $ per vol", g.vega_point))
                        .child(greek("Theta $ per day", g.theta_day)),
                );
            match (&u.ladder, &u.expiries) {
                (Some(l), Some(expiries)) => {
                    panel = panel.child(ladder_table(&u.factor, &r.shocks, l, drawn));
                    panel = panel.child(expiries_table(&u.factor, expiries, drawn));
                }
                _ => {
                    let mut why = v_flex()
                        .gap(px(4.))
                        .child(ui::label("Its ladders and expiries are not measured:"));
                    for x in &u.unmeasured {
                        drawn
                            .option_reasons
                            .push(format!("{} {}: {}", u.factor, x.what, x.why));
                        why = why.child(
                            h_flex()
                                .gap_2()
                                .child(ui::figure(x.what.clone(), px(13.)))
                                .child(ui::label(x.why.clone())),
                        );
                    }
                    panel = panel.child(why);
                }
            }
            page = page.child(
                ui::panel()
                    .id(gpui_kit::SharedString::from(format!(
                        "risk-option-risk-{}",
                        u.factor
                    )))
                    .test_support()
                    .child(panel),
            );
        }
        if !r.awaiting_settlement.is_empty() {
            let mut settling = v_flex()
                .px_5()
                .py_4()
                .gap(px(2.))
                .child(heading("Awaiting settlement, past expiry"));
            for x in &r.awaiting_settlement {
                drawn.settling.push(format!("{} {}", x.name, x.amount));
                settling = settling.child(ui::row(
                    x.name.clone(),
                    ui::figure(format!("{}", x.amount), px(13.)),
                ));
            }
            page = page.child(
                ui::panel()
                    .id("risk-settling")
                    .test_support()
                    .child(settling),
            );
        }
        page
    }
}

/// A shock as a column heading: `-20%`, `0`, `+5%`.
/// **The book's strategies** (`add-strategy-risk`), as galata-risk states
/// them; nothing when the measurement carries none.
fn strategies_table(m: &Measurement, page: gpui_kit::Div, drawn: &mut Drawn) -> gpui_kit::Div {
    if m.strategies.is_empty() && m.unattributed.is_none() && m.strategies_unmeasured.is_empty() {
        return page;
    }
    let mut table = v_flex()
        .px_5()
        .py_4()
        .gap(px(2.))
        .child(heading("Strategies"))
        .child(
            h_flex()
                .child(ui::label("Strategy").w(px(160.)))
                .child(ui::label("VaR alone").w(px(140.)))
                .child(ui::label("VaR share").w(px(180.)))
                .child(ui::label("Share of VaR")),
        );
    for u in &m.strategies_unmeasured {
        drawn
            .strategy_reasons
            .push(format!("{}: {}", u.what, u.why));
        table = table.child(
            h_flex()
                .gap_2()
                .child(ui::figure(u.what.clone(), px(13.)))
                .child(ui::label(u.why.clone())),
        );
    }
    let mut rows: Vec<_> = m.strategies.iter().collect();
    rows.sort_by(|a, b| {
        b.var_share_usd
            .partial_cmp(&a.var_share_usd)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    rows.extend(m.unattributed.iter());
    for r in rows {
        let hedge = r.var_share_usd < 0.0;
        let share = if hedge {
            format!("{} hedges", usd_signed(r.var_share_usd))
        } else {
            usd(r.var_share_usd)
        };
        let pct = format!("{:.1}%", r.share_pct);
        drawn.strategies.push(format!(
            "{} {} {} {}",
            r.strategy,
            usd(r.var_alone_usd),
            share,
            pct
        ));
        let name = if r.strategy == "unattributed" {
            "unattributed (no strategy)".to_string()
        } else {
            r.strategy.clone()
        };
        table = table.child(
            h_flex()
                .h(px(28.))
                .child(ui::figure(name, px(13.)).w(px(160.)))
                .child(ui::figure(usd(r.var_alone_usd), px(13.)).w(px(140.)))
                .child(ui::figure(share, px(13.)).w(px(180.)).text_color(if hedge {
                    Palette::gain()
                } else {
                    Palette::text()
                }))
                .child(ui::figure(pct, px(13.))),
        );
    }
    if let Some(d) = m.diversification_usd {
        drawn.diversification = format!("Diversification {}", usd(d));
        table = table.child(ui::row(
            "Diversification".to_string(),
            ui::figure(usd(d), px(13.)),
        ));
    }
    page.child(
        ui::panel()
            .id("risk-strategies")
            .test_support()
            .child(table),
    )
}

fn shock_label(s: f64) -> String {
    let pct = s * 100.0;
    if pct == 0.0 {
        "0".into()
    } else if pct.fract() == 0.0 {
        format!("{pct:+.0}%")
    } else {
        format!("{pct:+.1}%")
    }
}

/// The spot and gamma ladders, one column per shock (sticky strike).
fn ladder_table(
    factor: &str,
    shocks: &[f64],
    l: &galata_desk_core::risk::Ladder,
    drawn: &mut Drawn,
) -> AnyElement {
    const W: f32 = 92.;
    let mut header = h_flex().child(ui::label("Spot move").w(px(150.)));
    for s in shocks {
        header = header.child(ui::label(shock_label(*s)).w(px(W)));
    }
    for (k, s) in shocks.iter().enumerate() {
        drawn.ladder.push(format!(
            "{factor} {} spot {} net {} options {} pnl {} gamma {}",
            shock_label(*s),
            usd(l.spot[k]),
            usd_signed(l.net_delta_usd[k]),
            usd_signed(l.options_delta_usd[k]),
            usd_signed(l.pnl_usd[k]),
            usd_signed(l.gamma_1pct_usd[k])
        ));
    }
    let row = |name: &'static str, values: &[f64], signed: bool, muted: bool| {
        let mut r = h_flex().h(px(24.)).child(ui::label(name).w(px(150.)));
        for v in values {
            let text = if signed { usd_signed(*v) } else { usd(*v) };
            let mut cell = ui::figure(text, px(if muted { 12. } else { 13. })).w(px(W));
            cell = if muted {
                cell.text_color(Palette::muted())
            } else if signed {
                cell.text_color(ui::tone_of(sign(*v)))
            } else {
                cell
            };
            r = r.child(cell);
        }
        r
    };
    v_flex()
        .gap(px(2.))
        .child(
            ui::label("Across spot, sticky strike: each option's volatility held")
                .text_size(px(12.)),
        )
        .child(
            div()
                .id(gpui_kit::SharedString::from(format!(
                    "risk-ladder-{factor}"
                )))
                .test_support()
                .overflow_x_scroll()
                .child(
                    v_flex()
                        .child(header)
                        .child(row("Spot", &l.spot, false, false))
                        .child(row("Net delta $", &l.net_delta_usd, true, false))
                        .child(row("  options only", &l.options_delta_usd, true, true))
                        .child(row("P&L $", &l.pnl_usd, true, false))
                        .child(row("Gamma $ per 1%", &l.gamma_1pct_usd, true, false)),
                ),
        )
        .into_any_element()
}

/// The nearest expiries, each with what it carries.
fn expiries_table(
    factor: &str,
    expiries: &[galata_desk_core::risk::Expiry],
    drawn: &mut Drawn,
) -> AnyElement {
    let or_dash = |v: Option<f64>| v.map(usd_signed).unwrap_or_else(|| "\u{2014}".into());
    let mut t = v_flex().gap(px(2.)).child(
        h_flex()
            .child(ui::label("Expiry").w(px(150.)))
            .child(ui::label("Left").w(px(80.)))
            .child(ui::label("Contracts").w(px(90.)))
            .child(ui::label("Delta $").w(px(110.)))
            .child(ui::label("Gamma $/1%").w(px(110.)))
            .child(ui::label("Vega $/vol").w(px(110.)))
            .child(ui::label("Theta $/day")),
    );
    for e in expiries {
        let date = chrono::DateTime::from_timestamp_micros(e.expiry_micros)
            .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
            .unwrap_or_default();
        let left = left(e.left_seconds);
        drawn.expiries.push(format!(
            "{factor} {date} {left} {} {}",
            e.contracts,
            or_dash(e.delta_usd)
        ));
        t = t.child(
            h_flex()
                .h(px(24.))
                .child(ui::figure(date, px(13.)).w(px(150.)))
                .child(ui::figure(left, px(13.)).w(px(80.)))
                .child(ui::figure(format!("{}", e.contracts), px(13.)).w(px(90.)))
                .child(ui::figure(or_dash(e.delta_usd), px(13.)).w(px(110.)))
                .child(ui::figure(or_dash(e.gamma_1pct_usd), px(13.)).w(px(110.)))
                .child(ui::figure(or_dash(e.vega_point_usd), px(13.)).w(px(110.)))
                .child(ui::figure(or_dash(e.theta_day_usd), px(13.))),
        );
    }
    t.into_any_element()
}

/// Time left: `4d 18h`, `5h 12m`, `12m`.
fn left(seconds: i64) -> String {
    let m = seconds.max(0) / 60;
    let (d, h, m) = (m / 1440, (m % 1440) / 60, m % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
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
        assert_eq!(shock_label(-0.2), "-20%");
        assert_eq!(shock_label(0.0), "0");
        assert_eq!(shock_label(0.05), "+5%");
        assert_eq!(left(4 * 86_400 + 18 * 3600 + 59), "4d 18h");
        assert_eq!(left(5 * 3600 + 12 * 60), "5h 12m");
        assert_eq!(left(-3), "0m");
    }
}
