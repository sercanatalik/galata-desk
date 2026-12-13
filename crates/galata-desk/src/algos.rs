//! **The Algos section**: every algo in a column on the left, the one chosen
//! in detail on the right.
//!
//! ```text
//!   +-- algos ---------+-- a1 ---------------------- [pause] [power] [reset] --+
//!   | (o) a1  Running  |  Running . s1 . paper/p1 . run r1 . market 3 s ago    |
//!   | (!) a2  Not rep. |  +--24 hours--+ +--1 week--+ +--1 month--+ +--All--+  |
//!   | ( ) a3  Disabled |  |   +$12.40  | |  +$80.10 | |  -$20.00  | | +$310 |  |
//!   |                  |  +------------+ +----------+ +-----------+ +-------+  |
//!   |                  |  Holding now | Activity by period | Past trades | ... |
//!   +------------------+-------------------------------------------------------+
//! ```
//!
//! **Everything shown is galata-markets'**: the section reads it every three
//! seconds and keeps no state of its own about an algo. A read that fails
//! leaves the last figures on screen, said to be old.
//!
//! **Every control asks first and is sent once.** The dialog says what will
//! happen in plain words; the strip under the controls says what did. A write
//! that gets no answer is said to be unknown, and is never sent again.
//!
//! **A switch is not done until the runner follows it.** galata-markets
//! answers when the record is changed; the section then waits for the
//! runner's own status to agree, and says when it does.

use std::cell::RefCell;
use std::rc::Rc;

use chrono::{DateTime, Local};
#[cfg(not(test))]
use galata_desk_core::algos::feed::Feed;
use galata_desk_core::algos::feed::{Chosen, Detail, Snapshot, now_ms};
use galata_desk_core::algos::format as f;
use galata_desk_core::algos::state::{self, State};
use galata_desk_core::markets::{
    Algo, Client, Counts, Fill, LimitsChanged, MarketsError, PERIODS, ParamsChanged, PeriodFigures,
    Reset, Switch, Switched,
};
use galata_desk_core::tuning;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::InputState;
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, Entity, FocusHandle, KeyDownEvent, Task, TestSupportExt, Window, deferred,
    div, px,
};

#[cfg(not(test))]
use crate::Core;
use crate::dialog;
use crate::theme::{MONO, Palette};
use crate::ui;

mod cards;
mod detail;
mod tabs;
pub use tabs::Tab;

/// How many trades are shown before "Older trades" is asked for.
pub const TRADES_AT_ONCE: usize = 25;

/// How many changes are listed.
const CHANGES_SHOWN: usize = 12;

/// One request that changes something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Write {
    Switch {
        name: String,
        switch: Switch,
    },
    Reset {
        name: String,
        alias: String,
        cash: String,
    },
    /// Its limits replaced whole (`add-algo-params`).
    Limits {
        name: String,
        limits: tuning::Limits,
    },
    /// Its params set and cleared.
    Params {
        name: String,
        batch: tuning::ParamsBatch,
    },
    /// A real algo's execution account halted; the desk holds no resume.
    Halt {
        name: String,
        venue: String,
        alias: String,
    },
}

impl Write {
    fn name(&self) -> &str {
        match self {
            Write::Switch { name, .. }
            | Write::Reset { name, .. }
            | Write::Limits { name, .. }
            | Write::Params { name, .. }
            | Write::Halt { name, .. } => name,
        }
    }
}

/// What a write answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wrote {
    Switched(Switched),
    Reset(Reset),
    Limited(LimitsChanged),
    Tuned(ParamsChanged),
    Halted(galata_desk_core::markets::Halted),
}

/// Sends a write, once. The app's sends it to galata-markets; a test's
/// answers as the test says.
pub type Writer = Rc<dyn Fn(&Write, &mut Context<Algos>) -> Task<Result<Wrote, MarketsError>>>;

/// What is being asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Dialog {
    Switch {
        name: String,
        switch: Switch,
    },
    Reset {
        name: String,
    },
    /// Halt a real algo's execution account.
    Halt {
        name: String,
    },
    /// Limits or params changed: what may go now, and what needs the algo
    /// disabled, offered next.
    Tune {
        name: String,
        now: Option<Write>,
        later: Option<Write>,
        lines: Vec<String>,
    },
    /// A change that adds risk: disable, change, enable again where chosen.
    Raise {
        name: String,
        write: Write,
        lines: Vec<String>,
        enable_after: bool,
    },
}

impl Dialog {
    fn name(&self) -> &String {
        match self {
            Dialog::Switch { name, .. }
            | Dialog::Reset { name }
            | Dialog::Halt { name }
            | Dialog::Tune { name, .. }
            | Dialog::Raise { name, .. } => name,
        }
    }
}

/// What the last write did.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Report {
    text: String,
    problem: bool,
}

/// A switch galata-markets has answered, until the runner follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Awaiting {
    name: String,
    switch: Switch,
    confirmed: bool,
}

/// One of the three controls, as drawn.
struct Control {
    id: &'static str,
    name: &'static str,
    icon: gpui_kit::component::Icon,
    /// Why it cannot be used now; `None` where it can.
    unavailable: Option<String>,
    opens: Dialog,
}

/// What the section last drew, for tests.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Drawn {
    /// `not-connected`, `loading`, `not-admitted`, `unreachable`, `empty`
    /// or `shown`.
    pub state: &'static str,
    /// The notice across the top, if any.
    pub notice: String,
    /// Each algo in the list, as `name: State`.
    pub list: Vec<String>,
    /// Each warning in the list, as `name: warning`.
    pub warnings: Vec<String>,
    /// The algo shown in detail.
    pub chosen: String,
    /// Its header line.
    pub header: String,
    /// What its runner last said.
    pub runner: String,
    /// Each control, as `Name: available` or `Name: unavailable (why)`.
    pub controls: Vec<String>,
    /// Each PnL tile, as `label: total | realised, fees, funding`.
    pub tiles: Vec<String>,
    /// What it holds now, one line per instrument.
    pub holdings: Vec<String>,
    /// The activity grid, one line per count: `Name: 24h, 1w, 1m, all`.
    pub activity: Vec<String>,
    /// The trades shown, newest first.
    pub trades: Vec<String>,
    /// Whether older trades are offered.
    pub older: bool,
    /// The epoch line.
    pub epoch: String,
    /// The changes listed, newest first.
    pub changes: Vec<String>,
    /// The real algos' card, line by line (`redesign-desk-algos`).
    pub real_card: Vec<String>,
    /// The paper algos' card, line by line; empty with no paper algo.
    pub paper_card: Vec<String>,
    /// The list's heading: how many, and how many need attention.
    pub list_heading: String,
    /// What the last write did.
    pub report: String,
    pub report_problem: bool,
    /// Whether the runner has followed the last switch.
    pub awaiting: String,
    /// The open dialog's title.
    pub dialog: String,
    /// What the open dialog says is wrong with its values.
    pub dialog_problem: String,
    /// The environment the open dialog names.
    pub dialog_environment: String,
    /// The detail's tab.
    pub tab: String,
    /// The Limits tab, one line per row.
    pub limits: Vec<String>,
    /// The Limits table, one row per line, its columns split by ` | `:
    /// scope, per order, per instrument, holding, used, set by.
    pub limit_table: Vec<String>,
    /// The Params table's Set by and "A change applies" columns, as
    /// `key: set by | applies`.
    pub params_columns: Vec<String>,
    /// The Params tab, one line per value.
    pub params: Vec<String>,
    /// `shown`, `never`, `predates` or `none`.
    pub params_state: String,
    /// Each edited field's effect, as `key: effect`.
    pub edits: Vec<String>,
    /// Whether an edit holds a value that is not allowed.
    pub review_blocked: bool,
    /// REAL or PAPER, and the "Trades" line (`redesign-desk-algos`).
    pub tag: String,
    pub trades_line: String,
    /// Each algo's shape in the list, as `name: shape`.
    pub shapes: Vec<String>,
    /// The attention banner, if any.
    pub banner: String,
    /// The four checks, as `Name: word | line[ | wrong]`.
    pub health: Vec<String>,
    /// "Made and done": its period, then the PnL and each count for it.
    pub made_period: String,
    pub made: Vec<String>,
    /// The Now tab's resting orders, with each one's check.
    pub orders: Vec<String>,
    /// The stored values its declaration does not take.
    pub unfit: Vec<String>,
}

pub struct Algos {
    snapshot: Snapshot,
    /// The environment's galata-markets; `None` in a screenshot run.
    client: Option<Client>,
    /// There is a galata-markets to read.
    connected: bool,
    chosen: Option<String>,
    /// An earlier epoch of the chosen algo's account; `None` for the current.
    epoch: Option<u32>,
    /// Which of [`PERIODS`] the trades are of.
    trades_period: usize,
    trades_shown: usize,
    dialog: Option<Dialog>,
    /// The open environment, as a confirmation names it.
    environment: Option<String>,
    /// The write sent and not yet answered.
    pending: Option<Write>,
    report: Option<Report>,
    awaiting: Option<Awaiting>,
    /// The detail's tab.
    tab: Tab,
    /// Which of [`PERIODS`] "Made and done" is of.
    made_period: usize,
    /// An edit of limits or params in progress.
    editing: Option<tabs::Editing>,
    /// The dialog to open once the write being sent is answered: the raise
    /// that follows a change's safer part.
    next: Option<Dialog>,
    /// The Reset dialog's starting cash.
    cash: Entity<InputState>,
    focus: FocusHandle,
    writer: Option<Writer>,
    clock: Rc<dyn Fn() -> u64>,
    drawn: RefCell<Drawn>,
    /// Every algo's own figures, read with Portfolio's algo performance.
    lines: Option<Vec<galata_desk_core::algos::lines::Line>>,
    #[cfg(not(test))]
    feed: Option<Feed>,
    _watch: Task<()>,
    _write: Task<()>,
}

/// A count as the grid states it: unknown is said, never drawn as zero.
fn stated(count: Option<u64>) -> String {
    count.map(f::count).unwrap_or_else(|| "unknown".into())
}

/// A time of day and date, in this Mac's zone.
fn clock(at_micros: i64) -> String {
    DateTime::from_timestamp_micros(at_micros)
        .map(|t| t.with_timezone(&Local).format("%d %b %H:%M:%S").to_string())
        .unwrap_or_else(|| "unknown".into())
}

/// A decimal amount as served, in dollars; unknown where none is stated.
fn money(text: Option<&String>, signed: bool) -> String {
    text.map(|t| f::usd(t, signed))
        .unwrap_or_else(|| "unknown".into())
}

/// What a switch is called, and what the algo is after it.
fn words(switch: Switch) -> (&'static str, &'static str) {
    match switch {
        Switch::Enable => ("Enable", "enabled"),
        Switch::Disable => ("Disable", "disabled"),
        Switch::Pause => ("Pause", "paused"),
        Switch::Resume => ("Resume", "resumed"),
    }
}

/// **What a write did, in plain words**, and whether the operator should
/// look at it.
fn report_of(write: &Write, answer: &Result<Wrote, MarketsError>) -> Report {
    let name = write.name();
    let plain = |text: String| Report {
        text,
        problem: false,
    };
    let problem = |text: String| Report {
        text,
        problem: true,
    };
    match (write, answer) {
        (Write::Switch { switch, .. }, Ok(Wrote::Switched(s))) => {
            let (_, after) = words(*switch);
            if !s.changed {
                return plain(format!("{name} was already {after}; nothing changed."));
            }
            let orders = |n: u64| if n == 1 { "order" } else { "orders" };
            let cancelled = match (switch, s.cancelled) {
                (Switch::Disable, Some(n)) => format!(" {n} resting {} cancelled.", orders(n)),
                (Switch::Pause, Some(n)) => {
                    format!(" {n} resting {} that would add cancelled.", orders(n))
                }
                _ => String::new(),
            };
            if s.unacknowledged.is_empty() {
                plain(format!("{name} is {after}.{cancelled}"))
            } else {
                let n = s.unacknowledged.len();
                problem(format!(
                    "{name} is {after}.{cancelled} {n} {} not acknowledged, so {} may still rest: {}.",
                    if n == 1 { "cancel was" } else { "cancels were" },
                    if n == 1 { "that order" } else { "those orders" },
                    s.unacknowledged.join(", ")
                ))
            }
        }
        (Write::Reset { alias, .. }, Ok(Wrote::Reset(r))) => plain(format!(
            "paper/{alias} is reset: epoch {} has begun. Its earlier epochs stay readable.",
            r.epoch
        )),
        (Write::Limits { .. }, Ok(Wrote::Limited(l))) => {
            if !l.changed {
                return plain(format!(
                    "{name}'s limits already stood so; nothing changed."
                ));
            }
            let cancelled = match l.cancelled {
                Some(n) if n > 0 => format!(
                    " {n} resting {} the lower figures refuse cancelled.",
                    if n == 1 { "order" } else { "orders" }
                ),
                _ => String::new(),
            };
            if l.unacknowledged.is_empty() {
                plain(format!("{name}'s limits are changed.{cancelled}"))
            } else {
                problem(format!(
                    "{name}'s limits are changed.{cancelled} Some cancels were not \
                     acknowledged, so those orders may still rest: {}.",
                    l.unacknowledged.join(", ")
                ))
            }
        }
        (Write::Params { .. }, Ok(Wrote::Tuned(p))) => plain(if p.changed {
            format!("{name}'s params are changed. Its runner follows within seconds.")
        } else {
            format!("{name}'s params already stood so; nothing changed.")
        }),
        (Write::Halt { venue, alias, .. }, Ok(Wrote::Halted(_))) => plain(format!(
            "{venue}/{alias} is halted: galata-exec cancels every open order on it and places \
             none. Resuming it is the operator's."
        )),
        (_, Ok(_)) => plain(format!("{name}: done.")),
        (_, Err(MarketsError::Unanswered)) => problem(format!(
            "galata-markets did not answer. The change may or may not have gone through, and \
             nothing was sent again: check {name} before trying once more."
        )),
        (_, Err(MarketsError::Refused(why))) => {
            problem(format!("Not done. galata-markets refused: {why}."))
        }
        (_, Err(e)) => problem(format!("Not done. {e}")),
    }
}

impl Algos {
    pub fn new(client: Option<Client>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cash = cx.new(|cx| InputState::new(window, cx).placeholder("100000"));
        let mut this = Self {
            snapshot: Snapshot::default(),
            client,
            connected: false,
            chosen: None,
            epoch: None,
            trades_period: PERIODS.len() - 1,
            trades_shown: TRADES_AT_ONCE,
            dialog: None,
            environment: None,
            pending: None,
            report: None,
            awaiting: None,
            tab: Tab::Now,
            made_period: 0,
            editing: None,
            next: None,
            cash,
            focus: cx.focus_handle(),
            writer: None,
            clock: Rc::new(now_ms),
            drawn: RefCell::new(Drawn::default()),
            lines: None,
            #[cfg(not(test))]
            feed: None,
            _watch: Task::ready(()),
            _write: Task::ready(()),
        };
        this.reconnect(cx);
        #[cfg(feature = "shot")]
        this.stage_for_shot(window, cx);
        this
    }

    /// Read the environment's galata-markets from the beginning: a new
    /// reader, and nothing kept of what was read before.
    pub fn reconnect(&mut self, cx: &mut Context<Self>) {
        let client = self.client.clone();
        self.snapshot = Snapshot::default();
        self.connected = client.is_some();
        self.chosen = None;
        self.epoch = None;
        self.dialog = None;
        self.pending = None;
        self.awaiting = None;
        self.editing = None;
        self.next = None;
        // The headless tests give the view its snapshots and its writer.
        #[cfg(not(test))]
        {
            self.feed = None;
            self.writer = None;
            self._watch = Task::ready(());
            if let Some(client) = client {
                let runtime = Core::get(cx).runtime.clone();
                let feed = {
                    let _io = runtime.enter();
                    Feed::start(client.clone())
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
                self.feed = Some(feed);
                self.writer = Some(Self::sender(client, runtime));
            }
        }
        #[cfg(test)]
        let _ = client;
        cx.notify();
    }

    /// The writer that sends to galata-markets, on the I/O runtime.
    #[cfg_attr(test, allow(dead_code))]
    fn sender(client: Client, runtime: std::sync::Arc<tokio::runtime::Runtime>) -> Writer {
        Rc::new(move |write, cx| {
            let (tx, rx) = tokio::sync::oneshot::channel();
            let (client, write) = (client.clone(), write.clone());
            runtime.spawn(async move {
                let answer = match &write {
                    Write::Switch { name, switch } => {
                        client.switch(name, *switch).await.map(Wrote::Switched)
                    }
                    Write::Reset { alias, cash, .. } => {
                        client.reset(alias, cash).await.map(Wrote::Reset)
                    }
                    Write::Limits { name, limits } => {
                        client.set_limits(name, limits).await.map(Wrote::Limited)
                    }
                    Write::Params { name, batch } => client
                        .set_params(name, &batch.set, &batch.clear)
                        .await
                        .map(Wrote::Tuned),
                    Write::Halt { venue, alias, .. } => {
                        client.halt(venue, alias).await.map(Wrote::Halted)
                    }
                };
                let _ = tx.send(answer);
            });
            cx.background_spawn(async move { rx.await.unwrap_or(Err(MarketsError::Unanswered)) })
        })
    }

    /// Every algo's own figures, as Portfolio read them.
    pub fn set_lines(
        &mut self,
        lines: Option<Vec<galata_desk_core::algos::lines::Line>>,
        cx: &mut Context<Self>,
    ) {
        if self.lines != lines {
            self.lines = lines;
            cx.notify();
        }
    }

    pub fn set_snapshot(&mut self, snapshot: Snapshot, cx: &mut Context<Self>) {
        self.snapshot = snapshot;
        // Open on the first algo that needs attention; keep a choice that
        // still exists.
        let still_there = self
            .chosen
            .as_ref()
            .is_some_and(|name| self.snapshot.algos.iter().any(|a| &a.name == name));
        if !still_there {
            self.chosen = state::first_to_show(&self.snapshot.algos).map(|a| a.name.clone());
            self.epoch = None;
            self.tell_feed();
        }
        // The runner has followed the last switch once its fresh status
        // agrees with the record.
        if let Some(awaiting) = &mut self.awaiting
            && !awaiting.confirmed
            && let Some(algo) = self.snapshot.algos.iter().find(|a| a.name == awaiting.name)
            && match awaiting.switch {
                Switch::Enable => algo.enabled,
                Switch::Disable => !algo.enabled,
                Switch::Pause => algo.paused,
                Switch::Resume => !algo.paused,
            }
            && algo
                .status
                .as_ref()
                .is_some_and(|s| s.freshness == "fresh" && s.follows == "yes")
        {
            awaiting.confirmed = true;
        }
        cx.notify();
    }

    fn tell_feed(&self) {
        #[cfg(not(test))]
        if let Some(feed) = &self.feed {
            feed.choose(Chosen {
                name: self.chosen.clone(),
                epoch: self.epoch,
            });
        }
        #[cfg(test)]
        let _ = Chosen::default;
    }

    /// Show this algo in detail.
    pub fn choose(&mut self, name: &str, cx: &mut Context<Self>) {
        if self.chosen.as_deref() == Some(name) {
            return;
        }
        self.chosen = Some(name.to_string());
        self.epoch = None;
        self.editing = None;
        self.trades_shown = TRADES_AT_ONCE;
        self.tell_feed();
        cx.notify();
    }

    fn algo(&self) -> Option<&Algo> {
        let name = self.chosen.as_ref()?;
        self.snapshot.algos.iter().find(|a| &a.name == name)
    }

    /// The chosen algo's detail, where it is this algo's and this epoch's.
    fn detail(&self) -> Option<&Detail> {
        let name = self.chosen.as_ref()?;
        self.snapshot
            .detail
            .as_ref()
            .filter(|d| &d.name == name && d.asked_epoch == self.epoch)
    }

    /// The epoch the chosen algo's account is in now.
    fn current_epoch(&self) -> Option<u32> {
        let name = self.chosen.as_ref()?;
        let detail = self.snapshot.detail.as_ref().filter(|d| &d.name == name)?;
        if detail.asked_epoch.is_some() {
            // Read while an earlier epoch is shown: the newest known is kept.
            return None;
        }
        detail
            .activity
            .as_ref()
            .and_then(|a| a.epoch)
            .or_else(|| detail.figures.last().and_then(|f| f.epoch))
    }

    fn show_epoch(&mut self, epoch: Option<u32>, cx: &mut Context<Self>) {
        self.epoch = epoch;
        self.trades_shown = TRADES_AT_ONCE;
        self.tell_feed();
        cx.notify();
    }

    // ---- the title bar and the footer ------------------------------------------

    /// galata-markets' state, for the title bar.
    pub fn status(&self) -> AnyElement {
        let (mark, text) = if !self.connected {
            (State::Disabled, "galata-markets not connected")
        } else if self.snapshot.problem.is_some() {
            (State::NotReporting, "galata-markets not answering")
        } else if self.snapshot.reached_ms.is_some() {
            (State::Running, "galata-markets")
        } else {
            (State::Starting, "galata-markets")
        };
        h_flex()
            .id("markets-status")
            .gap(px(6.))
            .mr_2()
            .text_size(px(12.))
            .text_color(Palette::muted())
            .child(ui::state_mark(mark))
            .child(text)
            .test_support()
            .into_any_element()
    }

    // ---- the controls ----------------------------------------------------------

    fn controls(&self, algo: &Algo) -> Vec<Control> {
        let name = algo.name.clone();
        let busy = self
            .pending
            .is_some()
            .then(|| "Waiting for galata-markets to answer the last change.".to_string());
        let pause = if algo.paused {
            Control {
                id: "control-resume",
                name: "Resume",
                icon: ui::resume_icon(),
                unavailable: busy.clone(),
                opens: Dialog::Switch {
                    name: name.clone(),
                    switch: Switch::Resume,
                },
            }
        } else {
            Control {
                id: "control-pause",
                name: "Pause",
                icon: ui::pause_icon(),
                unavailable: busy.clone().or_else(|| {
                    (!algo.enabled).then(|| "Only an enabled algo is paused.".to_string())
                }),
                opens: Dialog::Switch {
                    name: name.clone(),
                    switch: Switch::Pause,
                },
            }
        };
        let power = Control {
            id: if algo.enabled {
                "control-disable"
            } else {
                "control-enable"
            },
            name: if algo.enabled { "Disable" } else { "Enable" },
            icon: ui::power_icon(),
            unavailable: busy.clone(),
            opens: Dialog::Switch {
                name: name.clone(),
                switch: if algo.enabled {
                    Switch::Disable
                } else {
                    Switch::Enable
                },
            },
        };
        // A paper algo's account is reset; a real algo's account is halted
        // (`redesign-desk-algos`), and never resumed from the desk.
        let last = if algo.on_paper() {
            Control {
                id: "control-reset",
                name: "Reset paper account",
                icon: ui::reset_icon(),
                unavailable: busy.or_else(|| {
                    algo.enabled.then(|| {
                        format!(
                            "Disable {name} first: an account is not reset under a running algo."
                        )
                    })
                }),
                opens: Dialog::Reset { name },
            }
        } else {
            let account = self
                .detail()
                .filter(|d| d.name == algo.name)
                .and_then(|d| d.account.as_ref());
            Control {
                id: "control-halt",
                name: "Halt account",
                icon: ui::pause_icon(),
                unavailable: busy.or_else(|| match account {
                    None => Some(
                        "Its execution account cannot be read from galata-exec's report."
                            .to_string(),
                    ),
                    Some(a) if a.halted == Some(true) => {
                        Some("The account is halted. Resuming it is the operator's.".to_string())
                    }
                    Some(_) => None,
                }),
                opens: Dialog::Halt { name },
            }
        };
        vec![pause, power, last]
    }

    fn open(&mut self, dialog: Dialog, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(dialog, Dialog::Reset { .. }) {
            self.cash
                .update(cx, |input, cx| input.set_value(String::new(), window, cx));
        }
        self.dialog = Some(dialog);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Keep things as they are: close the dialog, send nothing.
    pub fn close_dialog(&mut self, cx: &mut Context<Self>) {
        self.dialog = None;
        cx.notify();
    }

    /// The Reset dialog's starting cash, where it is a positive amount.
    fn cash_typed(&self, cx: &gpui_kit::App) -> Result<String, &'static str> {
        let text = self.cash.read(cx).value().trim().replace(',', "");
        let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
        let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
        let amount = !whole.is_empty() && digits(whole) && digits(fraction);
        if !amount {
            return Err("Enter the starting cash in US dollars as a number, for example 100000.");
        }
        if f::sign(&text) == 0 {
            return Err("The starting cash is more than zero.");
        }
        Ok(text)
    }

    /// Go ahead with what the dialog says: one request, sent once.
    /// The open environment, for a confirmation to name.
    pub fn set_environment(&mut self, words: String) {
        self.environment = Some(words);
    }

    pub(crate) fn environment_words(&self) -> String {
        self.environment.clone().unwrap_or_else(|| "unknown".into())
    }

    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.dialog.clone() else {
            return;
        };
        if self.pending.is_some() {
            return;
        }
        let mut steps = Vec::new();
        let write = match dialog {
            Dialog::Switch { name, switch } => Write::Switch { name, switch },
            Dialog::Tune {
                name,
                now,
                later,
                lines,
            } => {
                let enabled = self.algo().is_some_and(|a| a.enabled);
                self.next = later.clone().map(|write| Dialog::Raise {
                    name: name.clone(),
                    write,
                    lines: lines
                        .iter()
                        .filter(|l| l.contains("needs the algo disabled"))
                        .cloned()
                        .collect(),
                    enable_after: enabled,
                });
                match now {
                    Some(now) => now,
                    None => return,
                }
            }
            Dialog::Raise {
                name,
                write,
                enable_after,
                ..
            } => {
                let enabled = self.algo().is_some_and(|a| a.enabled);
                if enabled {
                    steps.push(Write::Switch {
                        name: name.clone(),
                        switch: Switch::Disable,
                    });
                }
                steps.push(write);
                if enable_after {
                    steps.push(Write::Switch {
                        name,
                        switch: Switch::Enable,
                    });
                }
                steps.remove(0)
            }
            Dialog::Reset { name } => {
                let Some(alias) = self
                    .snapshot
                    .algos
                    .iter()
                    .find(|a| a.name == name)
                    .map(|a| a.alias.clone())
                else {
                    return;
                };
                let Ok(cash) = self.cash_typed(cx) else {
                    return;
                };
                Write::Reset { name, alias, cash }
            }
            Dialog::Halt { name } => {
                let Some(algo) = self.snapshot.algos.iter().find(|a| a.name == name) else {
                    return;
                };
                Write::Halt {
                    venue: algo.venue.clone(),
                    alias: algo.alias.clone(),
                    name,
                }
            }
        };
        self.dialog = None;
        self.report = None;
        self.awaiting = None;
        let Some(writer) = self.writer.clone() else {
            self.report = Some(Report {
                text: "Not sent: galata-markets is not connected.".into(),
                problem: true,
            });
            cx.notify();
            return;
        };
        self.pending = Some(write.clone());
        let answering = writer(&write, cx);
        self._write = cx.spawn(async move |this, cx| {
            let mut answer = answering.await;
            let mut write = write;
            // The rest of a sequence, each only once the one before went.
            for step in steps {
                if answer.is_err() {
                    break;
                }
                let _ = this.update(cx, |this: &mut Self, cx| {
                    let said = report_of(&write, &answer).text;
                    this.report = Some(Report {
                        text: match this.report.take() {
                            Some(earlier) => format!("{} {said}", earlier.text),
                            None => said,
                        },
                        problem: false,
                    });
                    cx.notify();
                });
                let Ok(Some(next)) = this.update(cx, |this: &mut Self, cx| {
                    this.pending = Some(step.clone());
                    this.writer.clone().map(|w| w(&step, cx))
                }) else {
                    break;
                };
                write = step;
                answer = next.await;
            }
            let _ = this.update(cx, |this: &mut Self, cx| this.answered(write, answer, cx));
        });
        cx.notify();
    }

    fn answered(
        &mut self,
        write: Write,
        answer: Result<Wrote, MarketsError>,
        cx: &mut Context<Self>,
    ) {
        self.pending = None;
        // The steps of a sequence already done, then this one.
        let earlier = self.report.take().map(|r| r.text);
        let mut report = report_of(&write, &answer);
        if let Some(earlier) = earlier {
            report.text = format!("{earlier} {}", report.text);
        }
        self.report = Some(report);
        if matches!(write, Write::Limits { .. } | Write::Params { .. }) && answer.is_ok() {
            self.editing = None;
        }
        // The raise that follows a change's safer part.
        if let Some(next) = self.next.take()
            && answer.is_ok()
        {
            self.dialog = Some(next);
        }
        if let (Write::Switch { name, switch }, Ok(Wrote::Switched(s))) = (&write, &answer)
            && s.changed
        {
            self.awaiting = Some(Awaiting {
                name: name.clone(),
                switch: *switch,
                confirmed: false,
            });
        }
        if matches!(write, Write::Reset { .. }) && answer.is_ok() {
            self.epoch = None;
            self.tell_feed();
        }
        // The account check reads halted at once; the next read states it.
        if let (Write::Halt { .. }, Ok(Wrote::Halted(h))) = (&write, &answer)
            && let Some(account) = self
                .snapshot
                .detail
                .as_mut()
                .and_then(|d| d.account.as_mut())
        {
            account.halted = Some(h.halted);
        }
        // Read at once, whatever it answered.
        #[cfg(not(test))]
        if let Some(feed) = &self.feed {
            feed.poke();
        }
        cx.notify();
    }

    /// What the section says while the runner has yet to follow a switch,
    /// and once it has.
    fn awaiting_line(&self) -> Option<(String, bool)> {
        let awaiting = self.awaiting.as_ref()?;
        if self.chosen.as_deref() != Some(awaiting.name.as_str()) {
            return None;
        }
        let (_, after) = words(awaiting.switch);
        if awaiting.confirmed {
            return Some((format!("Its runner confirmed: it reads {after}."), false));
        }
        let algo = self
            .snapshot
            .algos
            .iter()
            .find(|a| a.name == awaiting.name)?;
        let reporting = algo.status.as_ref().is_some_and(|s| s.freshness == "fresh");
        Some(if reporting {
            (
                format!("galata-markets has it {after}. Waiting for its runner to follow\u{2026}"),
                true,
            )
        } else {
            (
                format!(
                    "galata-markets has it {after}. No runner is reporting, so none confirms it."
                ),
                true,
            )
        })
    }

    // ---- drawing ---------------------------------------------------------------

    fn list(&self, drawn: &mut Drawn, cx: &mut Context<Self>) -> AnyElement {
        // Real algos first, then paper (`redesign-desk-algos`); a row keeps
        // its place in the record's list as its id.
        let mut ordered: Vec<(usize, &Algo)> = self.snapshot.algos.iter().enumerate().collect();
        ordered.sort_by_key(|(_, a)| a.on_paper());
        let first_paper = ordered.iter().position(|(_, a)| a.on_paper());
        let states: Vec<State> = self.snapshot.algos.iter().map(state::state_of).collect();
        drawn.list_heading = cards::attention_line(&states);
        let group_heading = |id: &'static str, text: &'static str| {
            div()
                .id(id)
                .px_3()
                .pt_2()
                .text_size(px(11.))
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(Palette::muted())
                .child(text)
                .test_support()
                .into_any_element()
        };
        let mut items: Vec<AnyElement> = Vec::new();
        if ordered.first().is_some_and(|(_, a)| !a.on_paper()) {
            items.push(group_heading("algo-group-real", "REAL"));
        }
        let rows: Vec<AnyElement> = ordered
            .iter()
            .enumerate()
            .map(|(pos, &(ix, algo))| {
                let heading =
                    (Some(pos) == first_paper).then(|| group_heading("algo-group-paper", "PAPER"));
                let state = state::state_of(algo);
                let chosen = self.chosen.as_deref() == Some(algo.name.as_str());
                drawn.list.push(format!("{}: {}", algo.name, state.label()));
                drawn
                    .shapes
                    .push(format!("{}: {}", algo.name, detail::shape(state)));
                let warning = match state {
                    State::NotReporting => Some("Enabled, and its runner is not reporting."),
                    State::Failed => Some("Its runner says it failed."),
                    _ => None,
                };
                if let Some(warning) = warning {
                    drawn.warnings.push(format!("{}: {warning}", algo.name));
                }
                let name = algo.name.clone();
                let row = v_flex()
                    .id(("algo-row", ix))
                    .px_3()
                    .py(px(9.))
                    .gap(px(3.))
                    .cursor_pointer()
                    .border_l_2()
                    .border_color(if chosen {
                        Palette::text()
                    } else {
                        gpui_kit::transparent_black()
                    })
                    .when(chosen, |d| d.bg(Palette::raise()))
                    .when(!chosen, |d| {
                        d.hover(|d| d.bg(Palette::raise().opacity(0.5)))
                    })
                    .when(ix > 0, |d| d.border_t_1().border_color(Palette::rule()))
                    .on_click(cx.listener(move |this, _, _, cx| this.choose(&name, cx)))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(detail::mark(state))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .child(algo.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(ui::state_colour(state))
                                    .child(state.label()),
                            ),
                    )
                    .child(
                        div()
                            .pl(px(20.))
                            .font_family(MONO)
                            .text_size(px(11.5))
                            .text_color(Palette::faint())
                            .child(algo.account()),
                    )
                    .children(warning.map(|w| {
                        div()
                            .pl(px(20.))
                            .text_size(px(12.))
                            .text_color(Palette::amber_text())
                            .child(w)
                    }))
                    .test_support();
                v_flex().children(heading).child(row).into_any_element()
            })
            .collect();
        items.extend(rows);
        ui::panel()
            .id("algo-list")
            .w(px(290.))
            .flex_shrink_0()
            .h_full()
            .child(
                h_flex()
                    .px_3()
                    .py(px(10.))
                    .border_b_1()
                    .border_color(Palette::line())
                    .child(ui::heading("ALGOS"))
                    .child(div().flex_1())
                    .child(
                        div()
                            .id("algo-list-heading")
                            .aria_label(drawn.list_heading.clone())
                            .child(ui::label(drawn.list_heading.clone()))
                            .test_support(),
                    ),
            )
            .child(
                v_flex()
                    .id("algo-rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(items),
            )
            .test_support()
            .into_any_element()
    }

    fn header(&self, algo: &Algo, drawn: &mut Drawn, cx: &mut Context<Self>) -> AnyElement {
        let state = state::state_of(algo);
        let now = (self.clock)();
        drawn.header = format!(
            "{} \u{b7} {} \u{b7} {} \u{b7} {}",
            algo.name,
            state.label(),
            algo.strategy,
            algo.account()
        );
        let runner = match &algo.status {
            None => "This galata-markets serves no runner status.".to_string(),
            Some(s) if s.freshness == "never" => "Its runner has never reported.".to_string(),
            Some(s) => {
                let mut parts = Vec::new();
                if s.freshness == "stale" {
                    parts.push(match s.written_at_micros {
                        Some(at) => format!("last reported {}", f::ago(at, now)),
                        None => "not reporting".to_string(),
                    });
                }
                if let Some(run) = &s.run {
                    parts.push(format!("run {run}"));
                }
                if let Some(phase) = &s.phase {
                    parts.push(format!("phase {phase}"));
                }
                match s.last_market_micros {
                    Some(at) => parts.push(format!("market data {}", f::ago(at, now))),
                    None => parts.push("no market data yet".to_string()),
                }
                if let Some(order) = &s.last_order {
                    parts.push(format!(
                        "last order {} {}",
                        order.client_order_id.as_deref().unwrap_or("?"),
                        order.status.as_deref().unwrap_or("unanswered")
                    ));
                }
                if let Some(start) = s.starts.last() {
                    parts.push(format!("started {}", f::ago(start.at_micros, now)));
                }
                parts.join(" \u{b7} ")
            }
        };
        drawn.runner = runner.clone();
        drawn.tag = detail::tag(algo).to_string();
        let epoch = self.detail().filter(|d| d.name == algo.name).and_then(|d| {
            d.figures
                .last()
                .and_then(|f| f.epoch)
                .or(d.activity.as_ref().and_then(|a| a.epoch))
        });
        let trades_line = detail::trades_line(algo, epoch);
        drawn.trades_line = trades_line.clone();
        let failure = algo
            .status
            .as_ref()
            .and_then(|s| s.last_failure.as_ref())
            .map(|failure| {
                format!(
                    "Last failure{}: {}",
                    failure
                        .at_micros
                        .map(|at| format!(" {}", f::ago(at, now)))
                        .unwrap_or_default(),
                    failure.what.as_deref().unwrap_or("not stated")
                )
            });
        if let Some(failure) = &failure {
            drawn.runner.push_str(&format!(" | {failure}"));
        }
        let older = state::needs_newer_runner(algo).then_some(
            "Its runner was built before pauses: it cannot say it follows one. A pause still \
             holds, since galata-markets enforces it.",
        );
        if let Some(older) = older {
            drawn.runner.push_str(&format!(" | {older}"));
        }

        let controls = self.controls(algo);
        let mut reasons = Vec::new();
        let buttons = controls.into_iter().map(|control| {
            let available = control.unavailable.is_none();
            drawn.controls.push(match &control.unavailable {
                None => format!("{}: available", control.name),
                Some(why) => format!("{}: unavailable ({why})", control.name),
            });
            if let Some(why) = &control.unavailable
                && !reasons.contains(why)
            {
                reasons.push(why.clone());
            }
            let opens = control.opens.clone();
            // The icon with its name beside it: the name is the label a
            // screen reader says, and the tooltip says why it is off.
            Button::new(control.id)
                .outline()
                .small()
                .icon(control.icon)
                .label(control.name)
                .tooltip(
                    control
                        .unavailable
                        .clone()
                        .unwrap_or_else(|| control.name.to_string()),
                )
                .disabled(!available)
                .on_click(
                    cx.listener(move |this, _, window, cx| this.open(opens.clone(), window, cx)),
                )
        });
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(5.))
                            .child(
                                h_flex()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_size(px(21.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .child(algo.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .id("algo-tag")
                                            .px(px(6.))
                                            .rounded(px(4.))
                                            .border_1()
                                            .border_color(Palette::rule())
                                            .text_size(px(11.))
                                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                            .child(detail::tag(algo))
                                            .test_support(),
                                    )
                                    .child(detail::badge(state))
                                    .when(algo.paused && state != State::Paused, |d| {
                                        d.child(detail::badge(State::Paused))
                                    }),
                            )
                            .child(
                                div()
                                    .id("trades-line")
                                    .font_family(MONO)
                                    .text_size(px(12.5))
                                    .text_color(Palette::muted())
                                    .child(trades_line)
                                    .test_support(),
                            )
                            .child(
                                div()
                                    .id("runner-line")
                                    .text_size(px(12.5))
                                    .text_color(Palette::muted())
                                    .child(runner)
                                    .test_support(),
                            ),
                    )
                    .child(
                        h_flex()
                            .id("controls")
                            .gap_2()
                            .children(buttons)
                            .test_support(),
                    ),
            )
            .children(failure.map(|text| {
                div()
                    .text_size(px(12.5))
                    .text_color(Palette::rose())
                    .child(text)
            }))
            .children(older.map(ui::label))
            // Why a control is off, in words, for whoever does not hover.
            .children(reasons.into_iter().map(|why| {
                div()
                    .text_size(px(12.))
                    .text_color(Palette::faint())
                    .child(why)
            }))
            .into_any_element()
    }

    fn tiles(&self, algo: &Algo, drawn: &mut Drawn) -> AnyElement {
        let detail = self.detail();
        let old = self.snapshot.problem.is_some();
        let tiles = PERIODS.iter().enumerate().map(|(ix, (period, _, label))| {
            let whole = *period == "all";
            let under = if !whole {
                None
            } else if algo.on_paper() {
                detail
                    .and_then(|d| d.figures.get(ix))
                    .and_then(|f| f.epoch)
                    .map(|e| format!("epoch {e}"))
            } else {
                Some("whole history".to_string())
            };
            let figures: Option<&PeriodFigures> = detail.and_then(|d| d.figures.get(ix));
            let named = match &under {
                Some(under) => format!("{label} ({under})"),
                None => label.to_string(),
            };
            let row = |name: &'static str, value: String| {
                h_flex()
                    .justify_between()
                    .text_size(px(12.))
                    .child(div().text_color(Palette::muted()).child(name))
                    .child(div().font_family(MONO).child(value))
            };
            let body: AnyElement = match figures {
                None => {
                    drawn.tiles.push(format!("{named}: loading"));
                    ui::placeholder(px(120.), px(26.)).into_any_element()
                }
                // An earlier epoch is shown whole; a rolling period is of now.
                Some(_) if self.epoch.is_some() && !whole => {
                    drawn.tiles.push(format!("{named}: current epoch only"));
                    ui::label("Of the current epoch only.").into_any_element()
                }
                Some(PeriodFigures { figures: None, .. }) => {
                    drawn.tiles.push(format!("{named}: no trades"));
                    ui::label("No trades.").into_any_element()
                }
                Some(PeriodFigures {
                    figures: Some(fig),
                    total_includes_unrealised,
                    ..
                }) => {
                    let total = money(fig.total.as_ref(), true);
                    let tone = match &fig.total {
                        Some(t) if !old => ui::tone_of(f::sign(t)),
                        _ => Palette::muted(),
                    };
                    let mut line = format!(
                        "{named}: {total} | realised {}, fees {}, funding {}",
                        money(fig.realised.as_ref(), true),
                        money(fig.fees.as_ref(), false),
                        money(fig.funding.as_ref(), true),
                    );
                    if *total_includes_unrealised {
                        line.push_str(&format!(
                            ", unrealised {}",
                            money(fig.unrealised.as_ref(), true)
                        ));
                    }
                    if fig.stale {
                        line.push_str(" (stale mark)");
                    }
                    drawn.tiles.push(line);
                    v_flex()
                        .gap(px(6.))
                        .child(ui::figure(total, px(23.)).text_color(tone))
                        .child(
                            v_flex()
                                .gap(px(2.))
                                .child(row("Realised", money(fig.realised.as_ref(), true)))
                                .child(row("Fees", money(fig.fees.as_ref(), false)))
                                .child(row("Funding", money(fig.funding.as_ref(), true)))
                                .when(*total_includes_unrealised, |d| {
                                    d.child(row("Unrealised", money(fig.unrealised.as_ref(), true)))
                                }),
                        )
                        .when(fig.stale, |d| {
                            d.child(ui::label("A mark is stale: no total is stated."))
                        })
                        .into_any_element()
                }
            };
            ui::panel()
                .id(("pnl-tile", ix))
                .flex_1()
                .min_w(px(170.))
                .px_4()
                .py_3()
                .gap_2()
                .child(
                    h_flex()
                        .justify_between()
                        .child(ui::heading(match ix {
                            0 => "24 HOURS",
                            1 => "1 WEEK",
                            2 => "1 MONTH",
                            _ => "ALL TIME",
                        }))
                        .children(under.map(|u| {
                            div()
                                .font_family(MONO)
                                .text_size(px(11.))
                                .text_color(Palette::faint())
                                .child(u)
                        })),
                )
                .child(body)
                .test_support()
        });
        // Each period is read; the one "Made and done" is of is drawn.
        let tile = tiles.collect::<Vec<_>>().into_iter().nth(self.made_period);
        h_flex()
            .id("pnl-tiles")
            .gap_3()
            .flex_1()
            .items_stretch()
            .children(tile)
            .test_support()
            .into_any_element()
    }

    /// "Made and done": the PnL and the counts under one period switch
    /// (`redesign-desk-algos`), the epoch for a paper algo, the whole
    /// history for a real one.
    fn made_and_done(&self, algo: &Algo, drawn: &mut Drawn, cx: &mut Context<Self>) -> AnyElement {
        let tiles = self.tiles(algo, drawn);
        let activity = self.activity(drawn);
        let last = if algo.on_paper() { "Epoch" } else { "All time" };
        let labels = ["24 hours", "7 days", "30 days", last];
        drawn.made_period = labels[self.made_period].to_string();
        if let Some(tile) = drawn.tiles.get(self.made_period) {
            drawn.made.push(tile.clone());
        }
        let chosen = self.made_period;
        let columns = self
            .detail()
            .and_then(|d| d.activity.as_ref())
            .map(|a| {
                (0..PERIODS.len())
                    .filter(|ix| a.periods.contains_key(PERIODS[*ix].1))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        let at = columns.iter().position(|ix| *ix == chosen).or_else(|| {
            // An earlier epoch has its one period alone.
            (columns.len() == 1).then_some(0)
        });
        for line in &drawn.activity {
            match (line.split_once(": "), at) {
                (Some((name, values)), Some(at)) => {
                    let value = values.split(", ").nth(at).unwrap_or("unknown");
                    drawn.made.push(format!("{name}: {value}"));
                }
                _ => drawn.made.push(line.clone()),
            }
        }
        ui::panel()
            .id("made-and-done")
            .px_4()
            .py_3()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .child(ui::heading("MADE AND DONE"))
                    .child(
                        TabBar::new("made-period")
                            .segmented()
                            .xsmall()
                            .selected_index(self.made_period)
                            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                                this.made_period = *ix;
                                cx.notify();
                            }))
                            .children(labels),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .child(div().w(px(260.)).flex_shrink_0().child(tiles))
                    .child(div().flex_1().min_w_0().child(activity)),
            )
            .test_support()
            .into_any_element()
    }

    fn activity(&self, drawn: &mut Drawn) -> AnyElement {
        let detail = self.detail();
        let body: AnyElement = match detail.map(|d| &d.activity) {
            None => ui::placeholder(px(260.), px(14.)).into_any_element(),
            Some(None) => {
                drawn.activity.push("not kept".into());
                ui::label("This galata-markets keeps no activity counts yet.").into_any_element()
            }
            Some(Some(activity)) => {
                let empty = Counts::default();
                let of = |ix: usize| activity.periods.get(PERIODS[ix].1).unwrap_or(&empty);
                // An earlier epoch has its one period alone.
                let shown: Vec<usize> = (0..PERIODS.len())
                    .filter(|ix| activity.periods.contains_key(PERIODS[*ix].1))
                    .collect();
                let mut rows: Vec<(String, Vec<String>)> = vec![
                    (
                        "Fills".into(),
                        shown.iter().map(|ix| stated(of(*ix).fills)).collect(),
                    ),
                    (
                        "Orders placed".into(),
                        shown
                            .iter()
                            .map(|ix| stated(of(*ix).orders_placed))
                            .collect(),
                    ),
                    (
                        "Orders refused".into(),
                        shown
                            .iter()
                            .map(|ix| stated(of(*ix).orders_refused))
                            .collect(),
                    ),
                ];
                // Whatever the algo counts, under the names it gave.
                let names: std::collections::BTreeSet<&String> = shown
                    .iter()
                    .flat_map(|ix| of(*ix).counters.keys())
                    .collect();
                let none_declared = names.is_empty();
                for name in names {
                    rows.push((
                        f::counter_label(name),
                        shown
                            .iter()
                            .map(|ix| stated(of(*ix).counters.get(name).copied().flatten()))
                            .collect(),
                    ));
                }
                for (name, values) in &rows {
                    drawn
                        .activity
                        .push(format!("{name}: {}", values.join(", ")));
                }
                let since = shown
                    .iter()
                    .filter_map(|ix| of(*ix).counted_from_micros)
                    .max();
                // Only the period "Made and done" is of; an earlier epoch's
                // one period alone.
                let keep: Vec<usize> = match shown.iter().position(|ix| *ix == self.made_period) {
                    Some(at) => vec![at],
                    None => (0..shown.len()).collect(),
                };
                let shown: Vec<usize> = keep.iter().map(|at| shown[*at]).collect();
                let rows: Vec<(String, Vec<String>)> = rows
                    .into_iter()
                    .map(|(name, values)| {
                        (name, keep.iter().map(|at| values[*at].clone()).collect())
                    })
                    .collect();
                let width = 110.;
                v_flex()
                    .child(
                        h_flex()
                            .pb(px(5.))
                            .child(div().w(px(170.)).flex_shrink_0())
                            .children(shown.iter().map(|ix| {
                                div()
                                    .w(px(width))
                                    .flex_shrink_0()
                                    .text_size(px(11.5))
                                    .text_color(Palette::faint())
                                    .child(PERIODS[*ix].2.to_uppercase())
                            })),
                    )
                    .children(rows.into_iter().map(|(name, values)| {
                        h_flex()
                            .py(px(5.))
                            .border_t_1()
                            .border_color(Palette::rule())
                            .child(
                                div()
                                    .w(px(170.))
                                    .flex_shrink_0()
                                    .text_size(px(12.5))
                                    .text_color(Palette::muted())
                                    .child(name),
                            )
                            .children(values.into_iter().map(|value| {
                                let unknown = value == "unknown";
                                div()
                                    .w(px(width))
                                    .flex_shrink_0()
                                    .font_family(MONO)
                                    .text_size(px(12.5))
                                    .when(unknown, |d| d.text_color(Palette::faint()))
                                    .child(value)
                            }))
                    }))
                    .when(none_declared, |d| {
                        drawn.activity.push("no counters declared".into());
                        d.child(
                            div()
                                .pt_2()
                                .child(ui::label("This algo declares no counters of its own.")),
                        )
                    })
                    .children(since.map(|at| {
                        div().pt_2().child(ui::label(format!(
                            "Unknown: orders and counters are counted from {}, not before.",
                            clock(at)
                        )))
                    }))
                    .into_any_element()
            }
        };
        div()
            .id("activity")
            .child(body)
            .test_support()
            .into_any_element()
    }

    /// The trades of the period chosen, newest first.
    fn trades_of<'a>(&self, detail: &'a Detail) -> Vec<&'a Fill> {
        let length_micros: Option<i64> = match PERIODS[self.trades_period].0 {
            "24h" => Some(86_400_000_000),
            "7d" => Some(7 * 86_400_000_000),
            "30d" => Some(30 * 86_400_000_000),
            _ => None,
        };
        let from = length_micros
            .filter(|_| self.epoch.is_none())
            .map(|l| (self.clock)() as i64 * 1_000 - l);
        detail
            .fills
            .iter()
            .filter(|fill| match (from, fill.at_micros) {
                (Some(from), Some(at)) => at >= from,
                (Some(_), None) => false,
                (None, _) => true,
            })
            .collect()
    }

    fn trades(&self, algo: &Algo, drawn: &mut Drawn, cx: &mut Context<Self>) -> AnyElement {
        let detail = self.detail();
        let periods = TabBar::new("trades-period")
            .segmented()
            .small()
            .selected_index(self.trades_period)
            .on_click(cx.listener(|this, ix: &usize, _, cx| {
                this.trades_period = (*ix).min(PERIODS.len() - 1);
                this.trades_shown = TRADES_AT_ONCE;
                cx.notify();
            }))
            .children(PERIODS.iter().map(|p| p.2).collect::<Vec<_>>());

        // A paper account's earlier epochs, one step at a time.
        let current = self.current_epoch();
        let shown = self.epoch.or(current);
        let epochs = algo.on_paper().then(|| {
            let line = match (self.epoch, shown) {
                (Some(e), _) => format!("Epoch {e}, an earlier one"),
                (None, Some(e)) => format!("Epoch {e}, the current one"),
                (None, None) => "The current epoch".to_string(),
            };
            drawn.epoch = line.clone();
            let earlier = shown.filter(|e| *e > 1).map(|e| e - 1);
            h_flex()
                .gap_2()
                .child(ui::label(line))
                .child(
                    Button::new("epoch-earlier")
                        .ghost()
                        .small()
                        .label("Earlier epoch")
                        .disabled(earlier.is_none())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(e) = earlier {
                                this.show_epoch(Some(e), cx);
                            }
                        })),
                )
                .when(self.epoch.is_some(), |d| {
                    d.child(
                        Button::new("epoch-current")
                            .ghost()
                            .small()
                            .label("Back to the current epoch")
                            .on_click(cx.listener(|this, _, _, cx| this.show_epoch(None, cx))),
                    )
                })
        });

        let cell = |text: String, width: f32| {
            div()
                .w(px(width))
                .flex_shrink_0()
                .font_family(MONO)
                .text_size(px(12.5))
                .child(text)
        };
        let head = |text: &'static str, width: f32| {
            div()
                .w(px(width))
                .flex_shrink_0()
                .text_size(px(11.5))
                .text_color(Palette::faint())
                .child(text)
        };
        let body: AnyElement = match detail {
            None => ui::placeholder(px(320.), px(14.)).into_any_element(),
            Some(detail) => {
                let all = self.trades_of(detail);
                let more = all.len() > self.trades_shown;
                drawn.older = more;
                if all.is_empty() {
                    ui::label("No trades in this period.").into_any_element()
                } else {
                    v_flex()
                        .child(
                            h_flex()
                                .pb(px(5.))
                                .child(head("TIME", 150.))
                                .child(head("INSTRUMENT", 130.))
                                .child(head("SIDE", 60.))
                                .child(head("SIZE", 110.))
                                .child(head("PRICE", 110.))
                                .child(head("FEE", 90.))
                                .child(head("REALISED", 110.))
                                .child(head("ORDER", 150.)),
                        )
                        .children(all.into_iter().take(self.trades_shown).map(|fill| {
                            let buy = fill.side.as_deref() == Some("bid");
                            let side = if buy { "Buy" } else { "Sell" };
                            let time = fill.at_micros.map(clock).unwrap_or_else(|| "?".into());
                            let or = |v: &Option<String>| v.clone().unwrap_or_else(|| "-".into());
                            let realised = fill
                                .closed_pnl
                                .as_ref()
                                .map(|p| f::usd(p, true))
                                .unwrap_or_else(|| "-".into());
                            drawn.trades.push(format!(
                                "{} {side} {} @ {} order {}",
                                or(&fill.ticker),
                                or(&fill.size),
                                or(&fill.price),
                                or(&fill.order_id)
                            ));
                            h_flex()
                                .py(px(5.))
                                .border_t_1()
                                .border_color(Palette::rule())
                                .child(cell(time, 150.).text_color(Palette::muted()))
                                .child(cell(or(&fill.ticker), 130.))
                                .child(cell(side.into(), 60.).text_color(if buy {
                                    Palette::gain()
                                } else {
                                    Palette::loss()
                                }))
                                .child(cell(or(&fill.size), 110.))
                                .child(cell(or(&fill.price), 110.))
                                .child(cell(or(&fill.fee), 90.).text_color(Palette::muted()))
                                .child(
                                    cell(realised, 110.).text_color(
                                        fill.closed_pnl
                                            .as_ref()
                                            .map(|p| ui::tone_of(f::sign(p)))
                                            .unwrap_or(Palette::faint()),
                                    ),
                                )
                                .child(cell(or(&fill.order_id), 150.).text_color(Palette::muted()))
                        }))
                        .when(more, |d| {
                            d.child(
                                div().pt_2().child(
                                    Button::new("older-trades")
                                        .outline()
                                        .small()
                                        .label("Older trades")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.trades_shown += TRADES_AT_ONCE;
                                            cx.notify();
                                        })),
                                ),
                            )
                        })
                        .into_any_element()
                }
            }
        };
        ui::panel()
            .id("trades")
            .px_4()
            .py_3()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .flex_wrap()
                    .child(ui::heading("PAST TRADES"))
                    .child(periods)
                    .child(div().flex_1())
                    .children(epochs),
            )
            .child(body)
            .test_support()
            .into_any_element()
    }

    fn changes(&self, drawn: &mut Drawn) -> AnyElement {
        let now = (self.clock)();
        let body: AnyElement = match self.detail() {
            None => ui::placeholder(px(240.), px(14.)).into_any_element(),
            Some(detail) if detail.changes.is_empty() => {
                ui::label("No change is kept.").into_any_element()
            }
            Some(detail) => v_flex()
                .children(detail.changes.iter().take(CHANGES_SHOWN).enumerate().map(
                    |(ix, change)| {
                        let what = match change.action.as_str() {
                            "create" => "Created",
                            "change" => "Record changed",
                            "delete" => "Deleted",
                            "enable" => "Enabled",
                            "disable" => "Disabled",
                            "pause" => "Paused",
                            "resume" => "Resumed",
                            "params" => "Params changed",
                            "limits" => "Limits changed",
                            other => other,
                        }
                        .to_string();
                        let cancelled = change.cancelled.filter(|n| *n > 0).map(|n| {
                            format!("{n} {} cancelled", if n == 1 { "order" } else { "orders" })
                        });
                        // Who: the client, and for a change made through the
                        // desk the login that made it.
                        let who = match &change.login {
                            Some(login) => format!("{} ({login})", change.by),
                            None => change.by.clone(),
                        };
                        drawn.changes.push(format!(
                            "{what} by {}{}",
                            who,
                            cancelled
                                .as_ref()
                                .map(|c| format!(", {c}"))
                                .unwrap_or_default()
                        ));
                        h_flex()
                            .gap_3()
                            .py(px(5.))
                            .when(ix > 0, |d| d.border_t_1().border_color(Palette::rule()))
                            .text_size(px(12.5))
                            .child(div().w(px(130.)).flex_shrink_0().child(what))
                            .child(
                                div()
                                    .w(px(260.))
                                    .flex_shrink_0()
                                    .font_family(MONO)
                                    .text_color(Palette::muted())
                                    .child(who.clone()),
                            )
                            .child(
                                div()
                                    .w(px(100.))
                                    .flex_shrink_0()
                                    .font_family(MONO)
                                    .text_color(Palette::muted())
                                    .child(f::ago(change.at, now)),
                            )
                            .children(
                                cancelled.map(|c| div().text_color(Palette::muted()).child(c)),
                            )
                    },
                ))
                .into_any_element(),
        };
        ui::panel()
            .id("changes")
            .px_4()
            .py_3()
            .gap_2()
            .child(ui::heading("CHANGES"))
            .child(body)
            .test_support()
            .into_any_element()
    }

    fn dialog_layer(&self, drawn: &mut Drawn, cx: &mut Context<Self>) -> Option<AnyElement> {
        let dialog = self.dialog.as_ref()?;
        let name = dialog.name();
        let algo = self.snapshot.algos.iter().find(|a| &a.name == name)?;
        let about = vec![
            ("Account", dialog::mono(algo.account())),
            ("Strategy", dialog::mono(algo.strategy.clone())),
            ("Environment", dialog::mono(self.environment_words())),
        ];
        drawn.dialog_environment = self.environment_words();
        let (id, title, body, go, ready): (&'static str, String, AnyElement, String, bool) =
            match dialog {
                Dialog::Switch { switch, .. } => {
                    let (verb, _) = words(*switch);
                    let says = match switch {
                        Switch::Disable => {
                            "Its resting orders are cancelled. Its positions are kept: nothing \
                             is closed. Its runner keeps running, and is handed nothing."
                        }
                        Switch::Enable => {
                            "It may place orders on this account, under this strategy, from the \
                             moment its runner follows."
                        }
                        Switch::Pause => {
                            "It may not open or add to a position. Its resting orders that would \
                             are cancelled; orders that only reduce a position stay. Nothing is \
                             closed."
                        }
                        Switch::Resume => {
                            "It may open and add to positions again. Resuming places nothing."
                        }
                    };
                    (
                        match switch {
                            Switch::Disable => "confirm-disable",
                            Switch::Enable => "confirm-enable",
                            Switch::Pause => "confirm-pause",
                            Switch::Resume => "confirm-resume",
                        },
                        format!("{verb} {name}?"),
                        v_flex()
                            .gap_3()
                            .child(dialog::facts(about))
                            .child(dialog::note(says))
                            .into_any_element(),
                        format!("{verb} {name}"),
                        true,
                    )
                }
                Dialog::Reset { .. } => {
                    let cash = self.cash_typed(cx);
                    let now = self.current_epoch();
                    let epochs = match now {
                        Some(e) => format!("{e} \u{2192} {}", e + 1),
                        None => "a new one".to_string(),
                    };
                    let mut about = about;
                    about.push(("Epoch", dialog::mono(epochs)));
                    let problem = cash.as_ref().err().copied();
                    // Nothing is said about an empty field until it is typed in.
                    let typed = !self.cash.read(cx).value().trim().is_empty();
                    if let (Some(problem), true) = (problem, typed) {
                        drawn.dialog_problem = problem.to_string();
                    }
                    (
                        "confirm-reset",
                        format!("Reset {}?", algo.account()),
                        v_flex()
                            .gap_3()
                            .child(dialog::facts(about))
                            .child(dialog::field("Starting cash, in US dollars", &self.cash))
                            .children(
                                problem
                                    .filter(|_| typed)
                                    .map(|p| dialog::message_line("reset-problem", p, true)),
                            )
                            .child(dialog::note(
                                "The account starts a new epoch flat, with this cash: its \
                                 positions and open orders are cleared, and this cannot be \
                                 undone. Its PnL and counts start again from zero; the earlier \
                                 epochs' trades and PnL stay readable.",
                            ))
                            .into_any_element(),
                        "Reset paper account".to_string(),
                        cash.is_ok(),
                    )
                }
                Dialog::Halt { .. } => {
                    let account = algo.account();
                    (
                        "confirm-halt",
                        format!("Halt {account}?"),
                        v_flex()
                            .gap_3()
                            .child(dialog::note(format!(
                                "This stops every order on {account}, not only {name}'s."
                            )))
                            .child(dialog::facts(vec![
                                ("Execution account", dialog::mono(account.clone())),
                                ("Its algo", dialog::mono(name.clone())),
                                ("Environment", dialog::mono(self.environment_words())),
                            ]))
                            .child(dialog::note(
                                "galata-exec cancels every open order on the account and places \
                                 none until it is resumed. Resuming is the operator's: the desk \
                                 offers no resume.",
                            ))
                            .into_any_element(),
                        format!("Halt {account}"),
                        true,
                    )
                }
                Dialog::Tune { .. } => {
                    let (id, title, body, go) = self.tune_body(dialog, algo);
                    (id, title, body, go, true)
                }
                Dialog::Raise { enable_after, .. } => {
                    let (id, title, body, go) = self.tune_body(dialog, algo);
                    let body = v_flex()
                        .gap_2()
                        .child(body)
                        .child(self.enable_after_toggle(*enable_after, cx))
                        .into_any_element();
                    (id, title, body, go, true)
                }
            };
        drawn.dialog = title.clone();
        let buttons = dialog::buttons(
            dialog::keep_button("Keep as it is")
                .on_click(cx.listener(|this, _, _, cx| this.close_dialog(cx))),
            dialog::go_button(go, ready).on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
        );
        Some(
            dialog::frame(id, &self.focus, title, body, buttons)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_dialog(cx);
                    }
                }))
                .into_any_element(),
        )
    }

    /// The whole section, where galata-markets cannot be shown at all.
    fn instead(&self, drawn: &mut Drawn) -> Option<AnyElement> {
        let said = |id: &'static str, title: &'static str, text: String| {
            div()
                .size_full()
                .p_5()
                .child(
                    ui::panel()
                        .id(id)
                        .p_5()
                        .gap_2()
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(ui::label(text))
                        .test_support(),
                )
                .into_any_element()
        };
        if !self.connected {
            drawn.state = "not-connected";
            return Some(said(
                "algos-not-connected",
                "galata-markets is not connected",
                "The algos come from the environment's galata-markets, and none is open.".into(),
            ));
        }
        // Something was read: it is shown, with the problem said above it.
        if !self.snapshot.algos.is_empty() || self.snapshot.reached_ms.is_some() {
            return None;
        }
        match &self.snapshot.problem {
            None if !self.snapshot.asked => {
                drawn.state = "loading";
                Some(said(
                    "algos-loading",
                    "Reading galata-markets\u{2026}",
                    "Asking for the algos.".into(),
                ))
            }
            Some(MarketsError::NotAdmitted) => {
                drawn.state = "not-admitted";
                drawn.notice = MarketsError::NotAdmitted.to_string();
                Some(said(
                    "algos-not-admitted",
                    "galata-markets did not admit this login",
                    "This Mac's Tailscale login is not one this environment admits. Nothing \
                     is kept on this Mac to change: the login is admitted at galata-markets."
                        .into(),
                ))
            }
            Some(problem) => {
                drawn.state = "unreachable";
                drawn.notice = problem.to_string();
                Some(said(
                    "algos-unreachable",
                    "galata-markets is not answering",
                    format!(
                        "{problem} galata-markets may be stopped, or this Mac may have left \
                         the tailnet. The app keeps trying every few seconds."
                    ),
                ))
            }
            None => None,
        }
    }
}

impl Render for Algos {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut drawn = Drawn::default();
        if let Some(instead) = self.instead(&mut drawn) {
            *self.drawn.borrow_mut() = drawn;
            return instead;
        }
        let now = (self.clock)();
        // What was read stays on screen, said to be old.
        let notice = self.snapshot.problem.as_ref().map(|problem| {
            let since = match self.snapshot.reached_ms {
                Some(ms) => format!(
                    "Showing what was read {}; trying again every few seconds.",
                    f::ago(ms as i64 * 1_000, now)
                ),
                None => "Trying again every few seconds.".to_string(),
            };
            format!("{problem} {since}")
        });
        drawn.notice = notice.clone().unwrap_or_default();

        if self.snapshot.algos.is_empty() {
            drawn.state = "empty";
            *self.drawn.borrow_mut() = drawn;
            return v_flex()
                .size_full()
                .p_5()
                .gap_3()
                .children(notice.map(ui::notice))
                .child(
                    ui::panel()
                        .id("algos-empty")
                        .p_5()
                        .child(ui::label(
                            "galata-markets holds no algo record. The operator creates one \
                             with PUT /v1/algos/{name}.",
                        ))
                        .test_support(),
                )
                .into_any_element();
        }
        drawn.state = "shown";
        if let Some(lines) = &self.lines {
            drawn.real_card = cards::real_card(lines);
            drawn.paper_card = cards::paper_card(lines);
        }
        let list = self.list(&mut drawn, cx);
        let detail: AnyElement = match self.algo().cloned() {
            None => ui::label("Choose an algo.").into_any_element(),
            Some(algo) => {
                drawn.chosen = algo.name.clone();
                let header = self.header(&algo, &mut drawn, cx);
                let awaiting = self.awaiting_line();
                drawn.awaiting = awaiting.clone().map(|(t, _)| t).unwrap_or_default();
                let report = self.report.clone();
                drawn.report = report.clone().map(|r| r.text).unwrap_or_default();
                drawn.report_problem = report.as_ref().is_some_and(|r| r.problem);
                let pending = self.pending.is_some();
                // The banner and the four checks, under the header (D7).
                let state_now = state::state_of(&algo);
                let banner = detail::banner(&algo, state_now, now);
                drawn.banner = banner.clone().unwrap_or_default();
                let chosen_detail = self.detail().filter(|d| d.name == algo.name);
                let checks = detail::health(&algo, chosen_detail, now);
                drawn.health = checks.iter().map(detail::Health::text).collect();
                let made = self.made_and_done(&algo, &mut drawn, cx);
                v_flex()
                    .gap_3()
                    .children(banner.map(detail::banner_element))
                    .child(header)
                    .child(detail::strip(&checks))
                    .when(pending, |d| {
                        d.child(
                            div()
                                .id("write-pending")
                                .text_size(px(12.5))
                                .text_color(Palette::muted())
                                .child("Sent to galata-markets; waiting for its answer\u{2026}")
                                .test_support(),
                        )
                    })
                    .children(report.map(|r| {
                        dialog::result_strip(
                            r.text,
                            r.problem,
                            Button::new("dismiss-report")
                                .ghost()
                                .small()
                                .label("Dismiss")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.report = None;
                                    this.awaiting = None;
                                    cx.notify();
                                })),
                        )
                    }))
                    .children(awaiting.map(|(text, waiting)| {
                        h_flex()
                            .id("awaiting-runner")
                            .gap_2()
                            .text_size(px(12.5))
                            .text_color(if waiting {
                                Palette::amber_text()
                            } else {
                                Palette::mint()
                            })
                            .child(ui::state_mark(if waiting {
                                State::Starting
                            } else {
                                State::Running
                            }))
                            .child(text)
                            .test_support()
                    }))
                    .child(made)
                    .child(self.tab_bar(&mut drawn, cx))
                    .map(|d| match self.tab {
                        Tab::Now => {
                            let (mut holdings, mut orders) = (Vec::new(), Vec::new());
                            let body = detail::now_tab(
                                &algo,
                                chosen_detail,
                                now,
                                &mut holdings,
                                &mut orders,
                            );
                            drawn.holdings = holdings;
                            drawn.orders = orders;
                            d.child(body)
                        }
                        Tab::Trades => d.child(self.trades(&algo, &mut drawn, cx)),
                        Tab::Limits => d.child(self.limits_tab(&algo, &mut drawn, cx)),
                        Tab::Params => d.child(self.params_tab(&algo, &mut drawn, cx)),
                        Tab::Changes => d.child(self.changes(&mut drawn)),
                    })
                    .into_any_element()
            }
        };
        let dialog = self.dialog_layer(&mut drawn, cx);
        *self.drawn.borrow_mut() = drawn;
        div()
            .relative()
            .size_full()
            .child(
                v_flex()
                    .size_full()
                    .p_4()
                    .gap_3()
                    .children(notice.map(|n| ui::notice(n).id("algos-notice").test_support()))
                    .children(cards::draw(self.lines.as_deref()))
                    .child(
                        h_flex()
                            .flex_1()
                            .min_h_0()
                            .gap_3()
                            .items_start()
                            .child(list)
                            .child(
                                div()
                                    .id("algo-detail")
                                    .flex_1()
                                    .min_w_0()
                                    .h_full()
                                    .overflow_y_scroll()
                                    .child(detail)
                                    .test_support(),
                            ),
                    ),
            )
            .children(dialog.map(|d| deferred(d).with_priority(3)))
            .into_any_element()
    }
}

#[cfg(any(test, feature = "shot"))]
impl Algos {
    /// Answer writes as the test says, and read no galata-markets.
    pub fn stand_in(&mut self, writer: Writer, clock: Rc<dyn Fn() -> u64>) {
        self.connected = true;
        self.writer = Some(writer);
        self.clock = clock;
    }
}

#[cfg(test)]
impl Algos {
    pub fn drawn(&self) -> Drawn {
        self.drawn.borrow().clone()
    }

    pub fn connected(&self) -> bool {
        self.connected
    }

    pub fn set_cash(&self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.cash.update(cx, |input, cx| {
            input.set_value(text.to_string(), window, cx)
        });
    }

    pub fn set_made_period(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.made_period = ix.min(PERIODS.len() - 1);
        cx.notify();
    }

    pub fn shown_epoch(&self) -> Option<u32> {
        self.epoch
    }

    pub fn pending(&self) -> Option<&Write> {
        self.pending.as_ref()
    }
}

/// **A synthetic galata-markets, for a screenshot**: six algos in every
/// state, under the placeholder names, with invented figures.
#[cfg(feature = "shot")]
mod demo {
    use galata_desk_core::algos::feed::{Detail, Snapshot};
    use galata_desk_core::markets::{Algo, PeriodFigures};
    use serde_json::{Value, json};

    const S: i64 = 1_000_000;

    fn status(now: i64, freshness: &str, follows: &str, phase: &str, paused: Value) -> Value {
        json!({"freshness": freshness, "follows": follows,
               "written_at_micros": if freshness == "stale" { now - 240 * S } else { now - 4 * S },
               "run": "k3f9qa", "phase": phase, "enabled": true, "paused": paused,
               "last_market_micros": now - 3 * S,
               "last_order": {"client_order_id": "a1-k3f9qa-212", "status": "accepted"},
               "last_failure": null,
               "starts": [{"at_micros": now - 26 * 3600 * S, "outcome": "started"}]})
    }

    fn algo(name: &str, n: u8, enabled: bool, paused: bool, status: Value) -> Value {
        json!({"name": name, "strategy": format!("s{n}"), "venue": "paper",
               "alias": format!("p{n}"), "enabled": enabled, "paused": paused,
               "changed_by": "desk", "changed_at": 1, "status": status})
    }

    pub fn snapshot(now_ms: u64) -> Snapshot {
        let now = now_ms as i64 * 1_000;
        let mut failed = status(now, "fresh", "yes", "failed", json!(false));
        failed["last_failure"] = json!({"at_micros": now - 9 * 60 * S, "what": "on_market panicked: index out of bounds"});
        // Its classes, limits and params (`add-algo-params`), invented.
        let mut first = algo(
            "a1",
            1,
            true,
            false,
            status(now, "fresh", "yes", "running", json!(false)),
        );
        first["scope"] = json!([
            {"venue": "hyperliquid", "ticker": "BTC", "class": "crypto"},
            {"venue": "hyperliquid", "ticker": "ETH", "class": "crypto"},
            {"venue": "hyperliquid", "ticker": "xyz:GOLD", "class": "commodities"}
        ]);
        first["limits"] = json!({"order_usd": "100", "instrument_usd": "400",
                                 "gross_usd": "2000",
                                 "classes": {"commodities": {"instrument_usd": "300"}}});
        first["params"] = json!({"budget": {"commodities": "150"}, "widen": "0.2"});
        first["status"]["params"] = json!({
            "reported": "yes",
            "declared": [
                {"name": "budget", "kind": "usd", "default": "200", "min": "50", "max": "400",
                 "unit": "$", "group": "Sizing", "per": "class", "riskier": "higher",
                 "help": "Daily volatility budget of one instrument's cap"},
                {"name": "levels_to_cap", "kind": "int", "default": 5, "min": "2", "max": "10",
                 "group": "Sizing", "riskier": "lower", "help": "Orders from flat to the cap"},
                {"name": "stop_levels", "kind": "int", "default": 3, "min": "2", "max": "6",
                 "group": "Grid", "riskier": "higher",
                 "help": "Steps against the entry before the stop"},
                {"name": "widen", "kind": "decimal", "default": "0", "min": "0", "max": "1",
                 "group": "Grid", "applies": "at_start",
                 "help": "Each adding order rests further out by this"},
                {"name": "stop_mode", "kind": "choice", "default": "entry",
                 "choices": ["entry", "level", "off"], "group": "Grid", "applies": "at_start",
                 "help": "How the stop is judged"}
            ],
            "in_use": {"budget": {"commodities": "150", "crypto": "200"}, "levels_to_cap": 5,
                       "stop_levels": 3, "widen": "0.2", "stop_mode": "entry"},
            "unfit": []
        });
        let algos: Vec<Algo> = serde_json::from_value(json!([
            first,
            algo(
                "a2",
                2,
                true,
                false,
                status(now, "stale", "unknown", "running", json!(false))
            ),
            algo(
                "a3",
                3,
                true,
                true,
                status(now, "fresh", "yes", "running", json!(true))
            ),
            algo("a4", 4, true, false, failed),
            algo(
                "a5",
                5,
                false,
                false,
                status(now, "fresh", "yes", "disabled", json!(false))
            ),
            algo(
                "a6",
                6,
                false,
                false,
                json!({"freshness": "never", "follows": "unknown", "starts": []})
            ),
            algo(
                "a7",
                7,
                true,
                false,
                status(now, "fresh", "yes", "starting", json!(false))
            ),
        ]))
        .expect("the demo algos");
        let figures = |total: &str, realised: &str, whole: bool| PeriodFigures {
            epoch: Some(3),
            total_includes_unrealised: whole,
            figures: serde_json::from_value(json!({
                "realised": realised, "unrealised": if whole { json!("-4.2") } else { json!(null) },
                "fees": "1.85", "funding": "-0.4", "total": total, "stale": false}))
            .ok(),
        };
        let known = |fills: u64, placed: u64, refused: u64, stops: u64, trims: u64| {
            json!({"from_micros": now - 86_400 * S, "fills": fills, "orders_placed": placed,
                   "orders_refused": refused,
                   "counters": {"stops": stops, "trims": trims, "stuck_cancels": 0}})
        };
        let unknown = json!({"from_micros": now - 40 * 86_400 * S, "fills": 204,
            "orders_placed": null, "orders_refused": null,
            "counters": {"stops": null, "trims": null, "stuck_cancels": null},
            "counted_from_micros": now - 9 * 86_400 * S});
        let fills: Vec<Value> = (0..40)
            .map(|i| {
                let buy = i % 2 == 1;
                json!({"at_micros": now - (i as i64 * 47 + 3) * 60 * S, "ticker": "BTC",
                       "side": if buy { "bid" } else { "ask" }, "size": "0.05",
                       "price": format!("{}", 1000 + (i * 7) % 23), "fee": "0.02",
                       "closed_pnl": if buy { json!(null) } else { json!(format!("{}", (i % 5) as f64 * 0.35 - 0.4)) },
                       "order_id": format!("a1-k3f9qa-{}", 212 - i)})
            })
            .collect();
        let detail = Detail { account: None, orders: None,
            name: "a1".into(),
            asked_epoch: None,
            figures: vec![
                figures("12.4", "14.65", false),
                figures("80.1", "83.9", false),
                figures("-20", "-11.3", false),
                figures("310.05", "320.5", true),
            ],
            holdings: serde_json::from_value(json!([
                {"ticker": "BTC", "size": "0.05", "entry": "1001", "mark": "1003.5", "unrealised": "0.125"},
                {"ticker": "ETH", "size": "-1.2", "entry": "310.4", "mark": "314", "unrealised": "-4.32"}]))
            .expect("the demo holdings"),
            fills: serde_json::from_value(Value::Array(fills)).expect("the demo fills"),
            activity: serde_json::from_value(json!({"epoch": 3, "periods": {
                "24h": known(18, 41, 2, 1, 3), "7d": known(96, 240, 9, 4, 11),
                "30d": unknown, "epoch": unknown}}))
            .ok(),
            changes: serde_json::from_value(json!([
                {"action": "resume", "by": "desk", "at": now - 50 * 60 * S},
                {"action": "pause", "by": "desk", "at": now - 70 * 60 * S, "cancelled": 2},
                {"action": "enable", "by": "desk", "at": now - 26 * 3600 * S},
                {"action": "disable", "by": "operator", "at": now - 27 * 3600 * S, "cancelled": 1},
                {"action": "create", "by": "operator", "at": now - 40 * 86_400 * S}]))
            .expect("the demo changes"),
        };
        Snapshot {
            asked: true,
            algos,
            detail: Some(detail),
            problem: None,
            reached_ms: Some(now_ms),
        }
    }
}

#[cfg(feature = "shot")]
impl Algos {
    /// `GALATA_DESK_SHOT_STATE`, comma-separated: `demo` shows the
    /// synthetic algos; with it, `algo=<name>` chooses one, `dialog=pause|
    /// disable|enable|resume|reset` opens a confirmation, `report=done|
    /// unacked|unknown|refused` shows an outcome, and `old=1` a read that
    /// failed. A screenshot run's writes go nowhere.
    fn stage_for_shot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = std::env::var("GALATA_DESK_SHOT_STATE").unwrap_or_default();
        let has = |key: &str| state.split(',').any(|kv| kv == key);
        let value = |key: &str| {
            state
                .split(',')
                .find_map(|kv| kv.strip_prefix(&format!("{key}=")).map(str::to_string))
        };
        if !has("demo") {
            return;
        }
        let writer: Writer = Rc::new(|_, _| Task::ready(Err(MarketsError::Unanswered)));
        self.stand_in(writer, Rc::new(now_ms));
        let mut snapshot = demo::snapshot(now_ms());
        if has("old=1") {
            snapshot.problem = Some(MarketsError::Unreachable);
            snapshot.reached_ms = snapshot.reached_ms.map(|ms| ms - 42_000);
        }
        let name = value("algo").unwrap_or_else(|| "a1".into());
        self.chosen = Some(name.clone());
        if name != "a1"
            && let Some(detail) = &mut snapshot.detail
        {
            detail.name = name.clone();
        }
        self.set_snapshot(snapshot, cx);
        let switch = |switch| Dialog::Switch {
            name: name.clone(),
            switch,
        };
        // The Limits or Params tab, editing where asked (`add-algo-params`).
        match value("tab").as_deref() {
            Some("limits") => self.tab = Tab::Limits,
            Some("params") => self.tab = Tab::Params,
            _ => {}
        }
        if has("edit=1") && matches!(self.tab, Tab::Limits | Tab::Params) {
            self.start_editing(self.tab, window, cx);
            let typed: &[(&str, &str)] = if self.tab == Tab::Limits {
                &[
                    ("limit-default-instrument_usd", "350"),
                    ("limit-crypto-order_usd", "150"),
                ]
            } else {
                &[
                    ("param-stop_levels-algo", "2"),
                    ("param-budget-crypto", "300"),
                    ("param-levels_to_cap-algo", "1"),
                ]
            };
            for (key, text) in typed {
                self.type_field(key, text, window, cx);
            }
        }
        match value("dialog").as_deref() {
            Some("pause") => self.open(switch(Switch::Pause), window, cx),
            Some("resume") => self.open(switch(Switch::Resume), window, cx),
            Some("disable") => self.open(switch(Switch::Disable), window, cx),
            Some("enable") => self.open(switch(Switch::Enable), window, cx),
            Some("reset") => self.open(Dialog::Reset { name: name.clone() }, window, cx),
            _ => {}
        }
        let wrote = |cancelled, unacknowledged: Vec<String>| {
            Ok(Wrote::Switched(Switched {
                changed: true,
                cancelled: Some(cancelled),
                unacknowledged,
            }))
        };
        let write = Write::Switch {
            name: name.clone(),
            switch: Switch::Pause,
        };
        let answer = match value("report").as_deref() {
            Some("done") => Some(wrote(2, Vec::new())),
            Some("unacked") => Some(wrote(2, vec!["a1-k3f9qa-209".into()])),
            Some("unknown") => Some(Err(MarketsError::Unanswered)),
            Some("refused") => Some(Err(MarketsError::Refused(
                "a1 is disabled: only an enabled algo is paused or resumed".into(),
            ))),
            _ => None,
        };
        if let Some(answer) = answer {
            self.answered(write, answer, cx);
        }
    }
}
