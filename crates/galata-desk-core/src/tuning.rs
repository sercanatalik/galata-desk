//! **An algo's limits and params** (`add-algo-params`), as the Limits and
//! Params tabs show and change them.
//!
//! The control room knows no param by name: everything here is drawn from
//! the declaration the algo's runner reported, and every rule is the one
//! galata-markets applies, so that an edit says what will happen before it
//! is sent:
//!
//! ```text
//!   the edit                        enabled          disabled
//!   ------------------------------  ---------------  -------------------
//!   lowers risk, param live         applies now      at its next enable
//!   lowers risk, param at start     at next start    at its next enable
//!   raises risk, or no direction    needs disabled   at its next enable
//!   outside the declared range      not allowed      not allowed
//! ```
//!
//! A limit is riskier when higher; a figure removed counts as raised.

use std::collections::{BTreeMap, BTreeSet};

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::markets::{Algo, Holding};

/// One instrument an algo may trade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScopeEntry {
    pub venue: String,
    pub ticker: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dex: Option<String>,
    /// Its asset class, where the operator stated one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
}

/// A class's own figures, in US dollars as decimal text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClassFigures {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_usd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument_usd: Option<String>,
}

/// An algo's limits, as its record states them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order_usd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instrument_usd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gross_usd: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub classes: BTreeMap<String, ClassFigures>,
}

/// One declared param, as its runner reported it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ParamSpec {
    pub name: String,
    /// `usd`, `decimal`, `percent`, `int`, `bool` or `choice`.
    pub kind: String,
    pub default: Value,
    #[serde(default)]
    pub min: Option<String>,
    #[serde(default)]
    pub max: Option<String>,
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub help: String,
    /// `algo`, `class` or `instrument`.
    #[serde(default = "per_algo")]
    pub per: String,
    /// `live` or `at_start`.
    #[serde(default = "live")]
    pub applies: String,
    /// `higher`, `lower` or `neither`.
    #[serde(default = "neither")]
    pub riskier: String,
}

fn per_algo() -> String {
    "algo".into()
}
fn live() -> String {
    "live".into()
}
fn neither() -> String {
    "neither".into()
}

/// A stored value the declaration does not take.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Unfit {
    pub name: String,
    #[serde(default)]
    pub key: Option<String>,
    pub reason: String,
}

/// An algo's params as galata-markets serves them beside its status.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ParamsStatus {
    /// `yes`, `predates` (a runner built before params) or `never`.
    pub reported: String,
    #[serde(default)]
    pub declared: Option<Vec<ParamSpec>>,
    #[serde(default)]
    pub in_use: Option<Map<String, Value>>,
    #[serde(default)]
    pub unfit: Vec<Unfit>,
}

fn dec(text: &str) -> Option<Decimal> {
    text.trim().replace(',', "").parse::<Decimal>().ok()
}

/// A value as a param reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Read {
    Num(Decimal),
    Bool(bool),
    Choice(String),
}

impl ParamSpec {
    /// Whether it is set per class or per instrument.
    pub fn by_key(&self) -> bool {
        self.per != "algo"
    }

    /// The allowed values, in words: `50 – 400`, `entry, level, off`.
    pub fn allowed(&self) -> String {
        match self.kind.as_str() {
            "bool" => "on or off".into(),
            "choice" => self.choices.join(", "),
            _ => match (&self.min, &self.max) {
                (Some(min), Some(max)) => format!("{min} – {max}"),
                (Some(min), None) => format!("{min} or more"),
                (None, Some(max)) => format!("up to {max}"),
                (None, None) => "any".into(),
            },
        }
    }

    fn read(&self, value: &Value) -> Result<Read, String> {
        let read = match self.kind.as_str() {
            "usd" | "decimal" | "percent" => Read::Num(
                value
                    .as_str()
                    .and_then(dec)
                    .ok_or_else(|| format!("{} takes a number", self.name))?,
            ),
            "int" => Read::Num(Decimal::from(
                value
                    .as_i64()
                    .ok_or_else(|| format!("{} takes a whole number", self.name))?,
            )),
            "bool" => Read::Bool(
                value
                    .as_bool()
                    .ok_or_else(|| format!("{} is on or off", self.name))?,
            ),
            _ => {
                let text = value.as_str().unwrap_or_default();
                if !self.choices.iter().any(|c| c == text) {
                    return Err(format!("{} is one of {}", self.name, self.allowed()));
                }
                Read::Choice(text.into())
            }
        };
        if let Read::Num(n) = &read {
            let below = self.min.as_deref().and_then(dec).is_some_and(|m| *n < m);
            let above = self.max.as_deref().and_then(dec).is_some_and(|m| *n > m);
            if below || above {
                return Err(format!(
                    "Outside the allowed {}. {} declares that range.",
                    self.allowed(),
                    self.name
                ));
            }
        }
        Ok(read)
    }

    /// **A value from what the operator typed**, by the param's kind, or why
    /// it is not one.
    pub fn parse(&self, text: &str) -> Result<Value, String> {
        let text = text.trim();
        let value = match self.kind.as_str() {
            "usd" | "decimal" | "percent" => {
                let n = dec(text).ok_or_else(|| "Enter a number.".to_string())?;
                Value::String(n.normalize().to_string())
            }
            "int" => Value::from(
                text.parse::<i64>()
                    .map_err(|_| "Enter a whole number.".to_string())?,
            ),
            "bool" => match text {
                "on" | "true" => Value::Bool(true),
                "off" | "false" => Value::Bool(false),
                _ => return Err("On or off.".into()),
            },
            _ => Value::String(text.into()),
        };
        self.read(&value)?;
        Ok(value)
    }

    /// A value as the tab shows it: `$228`, `0.5%`, `on`.
    pub fn show(&self, value: &Value) -> String {
        match (self.kind.as_str(), value) {
            ("bool", Value::Bool(b)) => if *b { "on" } else { "off" }.into(),
            ("usd", Value::String(s)) => format!("${s}"),
            ("percent", Value::String(s)) => format!("{s}%"),
            (_, Value::String(s)) => s.clone(),
            (_, other) => other.to_string(),
        }
    }

    /// The value in force under `key` (or the algo's): the stored one where
    /// it fits, else the default.
    pub fn in_force(&self, stored: &Map<String, Value>, key: Option<&str>) -> Value {
        let value = stored.get(&self.name).and_then(|v| match key {
            Some(k) if self.by_key() => v.get(k),
            None if !self.by_key() => Some(v),
            _ => None,
        });
        value
            .filter(|v| self.read(v).is_ok())
            .cloned()
            .unwrap_or_else(|| self.default.clone())
    }

    /// Whether the value under `key` is set on the record, not the default.
    pub fn is_set(&self, stored: &Map<String, Value>, key: Option<&str>) -> bool {
        match (stored.get(&self.name), key) {
            (Some(v), Some(k)) if self.by_key() => v.get(k).is_some(),
            (Some(_), None) => !self.by_key(),
            _ => false,
        }
    }

    /// Whether moving from `old` to `new` adds risk, as the param declares.
    fn riskier_move(&self, old: &Value, new: &Value) -> bool {
        if old == new {
            return false;
        }
        match (self.read(old), self.read(new)) {
            (Ok(Read::Num(o)), Ok(Read::Num(n))) => match self.riskier.as_str() {
                "higher" => n > o,
                "lower" => n < o,
                _ => true,
            },
            _ => true,
        }
    }
}

// ---- what an edit will do ---------------------------------------------------

/// **What one edit will do**, before it is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Nothing changes.
    Unchanged,
    /// Lowers risk: applies now, the runner following within seconds.
    Now,
    /// Lowers risk, and the param is read at the algo's next start.
    NextStart,
    /// The algo is disabled: taken now, used from its next enable.
    NextEnable,
    /// Adds risk, or has no safer direction: needs the algo disabled.
    NeedsDisabled,
    /// Not a value the declaration takes.
    NotAllowed(String),
}

impl Effect {
    /// As the field says it.
    pub fn words(&self) -> String {
        match self {
            Effect::Unchanged => String::new(),
            Effect::Now => "less risk · applies now".into(),
            Effect::NextStart => "less risk · saved now, used from the next start".into(),
            Effect::NextEnable => "taken now, used from its next enable".into(),
            Effect::NeedsDisabled => "riskier · needs the algo disabled".into(),
            Effect::NotAllowed(why) => why.clone(),
        }
    }

    /// Whether it may be sent while the algo is enabled.
    pub fn sent_now(&self) -> bool {
        matches!(self, Effect::Now | Effect::NextStart | Effect::NextEnable)
    }
}

/// **The effect of moving a param under `key` to `new`** (`None` clears it
/// back to its default).
pub fn param_effect(
    spec: &ParamSpec,
    stored: &Map<String, Value>,
    key: Option<&str>,
    new: Option<&Value>,
    enabled: bool,
) -> Effect {
    let old = spec.in_force(stored, key);
    let new = match new {
        Some(v) => match spec.read(v) {
            Ok(_) => v.clone(),
            Err(why) => return Effect::NotAllowed(why),
        },
        None => spec.default.clone(),
    };
    let set_before = spec.is_set(stored, key);
    if old == new && (set_before || stored.get(&spec.name).is_none() || new == spec.default) {
        // Same value in force. Clearing a value equal to the default is no
        // move either.
        if !(set_before && new != old) {
            return Effect::Unchanged;
        }
    }
    if !enabled {
        return Effect::NextEnable;
    }
    if spec.riskier_move(&old, &new) {
        Effect::NeedsDisabled
    } else if spec.applies == "at_start" {
        Effect::NextStart
    } else {
        Effect::Now
    }
}

/// **The effect of moving one limit** from `old` to `new`, each `None` where
/// no figure is stated: higher, or removed, needs the algo disabled.
pub fn limit_effect(old: Option<&str>, new: Option<&str>, enabled: bool) -> Effect {
    let (old, new) = (old.and_then(dec), new.and_then(dec));
    if old == new {
        return Effect::Unchanged;
    }
    if !enabled {
        return Effect::NextEnable;
    }
    match (old, new) {
        (Some(o), Some(n)) if n < o => Effect::Now,
        (None, Some(_)) => Effect::Now,
        _ => Effect::NeedsDisabled,
    }
}

// ---- the Limits tab ---------------------------------------------------------

/// One instrument under its class, with what it holds against its cap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentRow {
    pub ticker: String,
    /// What its position is worth at the mark; `None` where not known.
    pub held: Option<Decimal>,
    pub cap: Option<Decimal>,
    /// Held at 85% of its cap or more.
    pub attention: bool,
}

/// One class of the scope, or the instruments with none.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassRow {
    /// `None` for the instruments whose entry states no class.
    pub class: Option<String>,
    /// The per-order figure in force, and whether it is the class's own.
    pub order_usd: (Option<String>, bool),
    pub instrument_usd: (Option<String>, bool),
    pub instruments: Vec<InstrumentRow>,
}

/// What the Limits tab shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitsView {
    pub limits: Limits,
    /// What all positions together are worth at the mark.
    pub gross_held: Option<Decimal>,
    pub classes: Vec<ClassRow>,
}

/// The share of its cap at which a holding needs attention.
pub const ATTENTION_SHARE: (i64, u32) = (85, 2);

fn worth(holding: &Holding) -> Option<Decimal> {
    let size = dec(holding.size.as_deref()?)?;
    let mark = dec(holding.mark.as_deref()?)?;
    Some((size * mark).abs())
}

fn holding_of<'a>(holdings: &'a [Holding], ticker: &str) -> Option<&'a Holding> {
    let bare = |t: &str| t.rsplit(':').next().unwrap_or(t).to_string();
    holdings
        .iter()
        .find(|h| h.ticker == ticker)
        .or_else(|| holdings.iter().find(|h| bare(&h.ticker) == bare(ticker)))
}

/// **The Limits tab's rows**: each class of the scope (then the instruments
/// with none), its figures in force, and each instrument's holding against
/// its cap.
pub fn limits_view(algo: &Algo, holdings: &[Holding]) -> LimitsView {
    let limits = algo.limits.clone().unwrap_or_default();
    let mut classes: Vec<Option<String>> = algo
        .scope
        .iter()
        .map(|e| e.class.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    // The unclassed last.
    classes.sort_by_key(|c| c.is_none());
    let share = Decimal::new(ATTENTION_SHARE.0, ATTENTION_SHARE.1);
    let rows = classes
        .into_iter()
        .map(|class| {
            let own = class.as_ref().and_then(|c| limits.classes.get(c));
            let pick = |own: Option<&Option<String>>, default: &Option<String>| match own {
                Some(Some(v)) => (Some(v.clone()), true),
                _ => (default.clone(), false),
            };
            let order_usd = pick(own.map(|o| &o.order_usd), &limits.order_usd);
            let instrument_usd = pick(own.map(|o| &o.instrument_usd), &limits.instrument_usd);
            let cap = instrument_usd.0.as_deref().and_then(dec);
            let instruments = algo
                .scope
                .iter()
                .filter(|e| e.class == class)
                .map(|e| {
                    // No holding is flat; one without a size or mark is unknown.
                    let held = holding_of(holdings, &e.ticker).map_or(Some(Decimal::ZERO), worth);
                    InstrumentRow {
                        ticker: e.ticker.clone(),
                        held,
                        cap,
                        attention: matches!((held, cap), (Some(h), Some(c)) if c > Decimal::ZERO && h >= c * share),
                    }
                })
                .collect();
            ClassRow {
                class,
                order_usd,
                instrument_usd,
                instruments,
            }
        })
        .collect();
    let gross_held = algo
        .scope
        .iter()
        .map(|e| holding_of(holdings, &e.ticker).map_or(Some(Decimal::ZERO), worth))
        .sum::<Option<Decimal>>();
    LimitsView {
        limits,
        gross_held,
        classes: rows,
    }
}

// ---- drafts -----------------------------------------------------------------

/// **One field of a limits edit**: a class, or `None` for the algo's
/// defaults, and the limit's name.
pub type LimitField = (Option<String>, &'static str);

/// The limit names a field may hold.
pub const LIMIT_NAMES: [&str; 3] = ["order_usd", "instrument_usd", "gross_usd"];

fn figure<'a>(limits: &'a Limits, field: &LimitField) -> Option<&'a str> {
    match (&field.0, field.1) {
        (None, "order_usd") => limits.order_usd.as_deref(),
        (None, "instrument_usd") => limits.instrument_usd.as_deref(),
        (None, _) => limits.gross_usd.as_deref(),
        (Some(c), "order_usd") => limits.classes.get(c)?.order_usd.as_deref(),
        (Some(c), _) => limits.classes.get(c)?.instrument_usd.as_deref(),
    }
}

fn set_figure(limits: &mut Limits, field: &LimitField, value: Option<String>) {
    match (&field.0, field.1) {
        (None, "order_usd") => limits.order_usd = value,
        (None, "instrument_usd") => limits.instrument_usd = value,
        (None, _) => limits.gross_usd = value,
        (Some(c), name) => {
            let figures = limits.classes.entry(c.clone()).or_default();
            if name == "order_usd" {
                figures.order_usd = value;
            } else {
                figures.instrument_usd = value;
            }
            if figures.order_usd.is_none() && figures.instrument_usd.is_none() {
                limits.classes.remove(c);
            }
        }
    }
}

/// The figure in force for each class of `scope` (and the unclassed) and for
/// gross, by `(class, name)`.
fn in_force(
    limits: &Limits,
    scope: &[ScopeEntry],
) -> BTreeMap<(Option<String>, &'static str), Option<Decimal>> {
    let mut out = BTreeMap::new();
    out.insert(
        (None, "gross_usd"),
        limits.gross_usd.as_deref().and_then(dec),
    );
    let classes: BTreeSet<Option<String>> = scope.iter().map(|e| e.class.clone()).collect();
    for class in classes {
        for name in ["order_usd", "instrument_usd"] {
            let field = (class.clone(), name);
            let own = class.as_ref().and_then(|_| figure(limits, &field));
            let default = figure(limits, &(None, name));
            out.insert(field, own.or(default).and_then(dec));
        }
    }
    out
}

/// Whether `after` raises any figure in force over `before`.
fn raises(before: &Limits, after: &Limits, scope: &[ScopeEntry]) -> bool {
    let (b, a) = (in_force(before, scope), in_force(after, scope));
    b.iter()
        .any(|(k, was)| match (was, a.get(k).copied().flatten()) {
            (Some(was), Some(now)) => now > *was,
            (Some(_), None) => true,
            _ => false,
        })
}

/// **A limits edit as typed**: each changed field's text, empty meaning "no
/// figure" (for a class: follow the default).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LimitsDraft {
    pub typed: BTreeMap<LimitField, String>,
}

/// One field of a draft, judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Judged<F> {
    pub field: F,
    pub was: Option<String>,
    pub now: Option<String>,
    pub effect: Effect,
}

/// **What a limits draft would send**: the limits that may go now, the
/// limits that need the algo disabled (the whole edit), and each field
/// judged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LimitsPlan {
    pub judged: Vec<Judged<LimitField>>,
    pub now: Option<Limits>,
    pub later: Option<Limits>,
}

impl LimitsPlan {
    /// Whether anything typed is not allowed.
    pub fn blocked(&self) -> bool {
        self.judged
            .iter()
            .any(|j| matches!(j.effect, Effect::NotAllowed(_)))
    }
}

impl LimitsDraft {
    /// **Judge the draft** against the record as it stands.
    pub fn plan(&self, algo: &Algo) -> LimitsPlan {
        let before = algo.limits.clone().unwrap_or_default();
        let mut after = before.clone();
        let mut judged = Vec::new();
        for (field, text) in &self.typed {
            let text = text.trim();
            let value = if text.is_empty() {
                None
            } else {
                match dec(text) {
                    Some(n) if n > Decimal::ZERO => Some(n.normalize().to_string()),
                    _ => {
                        judged.push(Judged {
                            field: field.clone(),
                            was: figure(&before, field).map(str::to_string),
                            now: Some(text.into()),
                            effect: Effect::NotAllowed(
                                "Enter a positive amount of US dollars, or leave it empty.".into(),
                            ),
                        });
                        continue;
                    }
                }
            };
            if value.is_none() && field.0.is_none() && !algo.on_paper() {
                judged.push(Judged {
                    field: field.clone(),
                    was: figure(&before, field).map(str::to_string),
                    now: None,
                    effect: Effect::NotAllowed(
                        "A real account's algo keeps all three defaults.".into(),
                    ),
                });
                continue;
            }
            set_figure(&mut after, field, value.clone());
        }
        // Each field's own effect: the edit with that field alone.
        for field in self.typed.keys() {
            if judged.iter().any(|j| &j.field == field) {
                continue;
            }
            let was = figure(&before, field).map(str::to_string);
            let now = figure(&after, field).map(str::to_string);
            let mut alone = before.clone();
            set_figure(&mut alone, field, now.clone());
            let effect = if alone == before {
                Effect::Unchanged
            } else if !algo.enabled {
                Effect::NextEnable
            } else if raises(&before, &alone, &algo.scope) {
                Effect::NeedsDisabled
            } else {
                Effect::Now
            };
            judged.push(Judged {
                field: field.clone(),
                was,
                now,
                effect,
            });
        }
        judged.sort_by(|a, b| a.field.cmp(&b.field));
        let mut now = before.clone();
        for j in &judged {
            if j.effect.sent_now() {
                set_figure(&mut now, &j.field, j.now.clone());
            }
        }
        let needs_disabled = judged.iter().any(|j| j.effect == Effect::NeedsDisabled);
        LimitsPlan {
            now: (now != before).then_some(now),
            later: needs_disabled.then_some(after),
            judged,
        }
    }
}

/// **One field of a params edit**: a param, and its class or instrument
/// where it is set by one.
pub type ParamField = (String, Option<String>);

/// **A params edit as typed**: each changed field's value, `None` clearing
/// it back to its default.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParamsDraft {
    pub typed: BTreeMap<ParamField, Option<String>>,
}

/// What one params request sends.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParamsBatch {
    pub set: Map<String, Value>,
    pub clear: Vec<(String, Option<String>)>,
}

impl ParamsBatch {
    pub fn is_empty(&self) -> bool {
        self.set.is_empty() && self.clear.is_empty()
    }

    fn add(&mut self, spec: &ParamSpec, field: &ParamField, value: Option<Value>) {
        match (value, &field.1) {
            (Some(v), None) => {
                self.set.insert(field.0.clone(), v);
            }
            (Some(v), Some(key)) => {
                let entry = self
                    .set
                    .entry(spec.name.clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                entry
                    .as_object_mut()
                    .expect("an object")
                    .insert(key.clone(), v);
            }
            (None, key) => self.clear.push((field.0.clone(), key.clone())),
        }
    }
}

/// What a params draft would send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParamsPlan {
    pub judged: Vec<Judged<ParamField>>,
    pub now: ParamsBatch,
    pub later: ParamsBatch,
}

impl ParamsPlan {
    pub fn blocked(&self) -> bool {
        self.judged
            .iter()
            .any(|j| matches!(j.effect, Effect::NotAllowed(_)))
    }
}

impl ParamsDraft {
    /// **Judge the draft** against the record and the declaration.
    pub fn plan(&self, algo: &Algo, declared: &[ParamSpec]) -> ParamsPlan {
        let mut judged = Vec::new();
        let mut now = ParamsBatch::default();
        let mut later = ParamsBatch::default();
        for (field, typed) in &self.typed {
            let Some(spec) = declared.iter().find(|p| p.name == field.0) else {
                // A stored value no longer declared: only clearing is offered.
                if typed.is_none() {
                    now.clear.push(field.clone());
                    judged.push(Judged {
                        field: field.clone(),
                        was: None,
                        now: None,
                        effect: Effect::Now,
                    });
                }
                continue;
            };
            let was = Some(spec.show(&spec.in_force(&algo.params, field.1.as_deref())));
            let parsed = match typed {
                Some(text) => match spec.parse(text) {
                    Ok(v) => Some(v),
                    Err(why) => {
                        judged.push(Judged {
                            field: field.clone(),
                            was,
                            now: Some(text.clone()),
                            effect: Effect::NotAllowed(why),
                        });
                        continue;
                    }
                },
                None => None,
            };
            let effect = param_effect(
                spec,
                &algo.params,
                field.1.as_deref(),
                parsed.as_ref(),
                algo.enabled,
            );
            let shown = Some(spec.show(parsed.as_ref().unwrap_or(&spec.default)));
            match &effect {
                e if e.sent_now() => now.add(spec, field, parsed),
                Effect::NeedsDisabled => later.add(spec, field, parsed),
                _ => {}
            }
            judged.push(Judged {
                field: field.clone(),
                was,
                now: shown,
                effect,
            });
        }
        ParamsPlan { judged, now, later }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn algo(enabled: bool, paper: bool) -> Algo {
        serde_json::from_value(json!({
            "name": "a1", "strategy": "s1", "venue": if paper { "paper" } else { "hyperliquid" },
            "alias": "x1", "enabled": enabled,
            "scope": [
                {"venue": "hyperliquid", "ticker": "BTC", "class": "crypto"},
                {"venue": "hyperliquid", "ticker": "xyz:GOLD", "class": "commodities"},
                {"venue": "hyperliquid", "ticker": "xyz:SKHX", "class": "equities"},
                {"venue": "hyperliquid", "ticker": "ETH"}
            ],
            "limits": {"order_usd": "100", "instrument_usd": "500", "gross_usd": "2000",
                       "classes": {"commodities": {"order_usd": "60", "instrument_usd": "300"}}},
            "params": {"budget": {"equities": "180"}, "widen": "0.2"}
        }))
        .unwrap()
    }

    fn declared() -> Vec<ParamSpec> {
        serde_json::from_value(json!([
            {"name": "budget", "kind": "usd", "default": "228", "min": "50", "max": "400",
             "per": "class", "riskier": "higher", "group": "Sizing"},
            {"name": "stop_levels", "kind": "int", "default": 3, "min": "2", "max": "6",
             "riskier": "higher", "group": "Grid"},
            {"name": "step_min", "kind": "percent", "default": "0.5", "min": "0.1", "max": "2",
             "riskier": "lower", "group": "Grid"},
            {"name": "widen", "kind": "decimal", "default": "0", "min": "0", "max": "1",
             "applies": "at_start", "group": "Grid"},
            {"name": "stop_mode", "kind": "choice", "default": "entry",
             "choices": ["entry", "level", "off"], "applies": "at_start"}
        ]))
        .unwrap()
    }

    fn spec(name: &str) -> ParamSpec {
        declared().into_iter().find(|p| p.name == name).unwrap()
    }

    #[test]
    fn the_limits_tab_shows_each_class_its_figures_and_each_holding_against_its_cap() {
        let holdings: Vec<Holding> = serde_json::from_value(json!([
            {"ticker": "BTC", "size": "0.004", "mark": "50000"},
            {"ticker": "xyz:SKHX", "size": "-9", "mark": "50"}
        ]))
        .unwrap();
        let view = limits_view(&algo(true, false), &holdings);
        let names: Vec<_> = view.classes.iter().map(|c| c.class.clone()).collect();
        assert_eq!(
            names,
            [
                Some("commodities".into()),
                Some("crypto".into()),
                Some("equities".into()),
                None
            ]
        );
        let commodities = &view.classes[0];
        assert_eq!(commodities.instrument_usd, (Some("300".into()), true));
        let crypto = &view.classes[1];
        assert_eq!(crypto.order_usd, (Some("100".into()), false), "the default");
        assert_eq!(crypto.instruments[0].held, Some(Decimal::from(200)));
        let skhx = &view.classes[2].instruments[0];
        assert_eq!(
            skhx.held,
            Some(Decimal::from(450)),
            "a short counts by its worth"
        );
        assert!(skhx.attention, "450 of 500 is past 85%");
        assert!(!crypto.instruments[0].attention);
        assert_eq!(
            view.classes[3].instruments[0].held,
            Some(Decimal::ZERO),
            "flat"
        );
        assert_eq!(view.gross_held, Some(Decimal::from(650)));
    }

    #[test]
    fn a_param_edit_says_what_it_will_do() {
        let (on, off) = (algo(true, true), algo(false, true));
        let stop = spec("stop_levels");
        let n = |v: i64| json!(v);
        assert_eq!(
            param_effect(&stop, &on.params, None, Some(&n(2)), true),
            Effect::Now
        );
        assert_eq!(
            param_effect(&stop, &on.params, None, Some(&n(4)), true),
            Effect::NeedsDisabled
        );
        assert_eq!(
            param_effect(&stop, &on.params, None, Some(&n(3)), true),
            Effect::Unchanged
        );
        assert_eq!(
            param_effect(&stop, &off.params, None, Some(&n(4)), false),
            Effect::NextEnable
        );
        let widen = spec("widen");
        assert_eq!(
            param_effect(&widen, &on.params, None, Some(&json!("0.3")), true),
            Effect::NeedsDisabled,
            "no direction is safer"
        );
        let step = spec("step_min");
        assert!(matches!(
            param_effect(&step, &on.params, None, Some(&json!("0.05")), true),
            Effect::NotAllowed(why) if why.contains("0.1 – 2")
        ));
        // Clearing equities' 180 moves it back to 228: riskier.
        let budget = spec("budget");
        assert_eq!(
            param_effect(&budget, &on.params, Some("equities"), None, true),
            Effect::NeedsDisabled
        );
        assert_eq!(
            param_effect(
                &budget,
                &on.params,
                Some("equities"),
                Some(&json!("150")),
                true
            ),
            Effect::Now
        );
    }

    #[test]
    fn a_params_draft_splits_into_what_goes_now_and_what_waits_for_a_disable() {
        let on = algo(true, true);
        let mut draft = ParamsDraft::default();
        draft
            .typed
            .insert(("stop_levels".into(), None), Some("2".into()));
        draft.typed.insert(
            ("budget".into(), Some("equities".into())),
            Some("240".into()),
        );
        draft
            .typed
            .insert(("step_min".into(), None), Some("0.05".into()));
        let plan = draft.plan(&on, &declared());
        assert!(plan.blocked());
        assert_eq!(plan.now.set.get("stop_levels"), Some(&json!(2)));
        assert_eq!(plan.later.set["budget"]["equities"], "240");
        assert!(plan.now.set.get("budget").is_none());
        let words: Vec<String> = plan.judged.iter().map(|j| j.effect.words()).collect();
        assert!(
            words.iter().any(|w| w.contains("needs the algo disabled")),
            "{words:?}"
        );
        assert!(words.iter().any(|w| w.contains("applies now")), "{words:?}");
    }

    #[test]
    fn a_limits_draft_lowers_now_and_raises_only_disabled() {
        let on = algo(true, false);
        let mut draft = LimitsDraft::default();
        draft
            .typed
            .insert((Some("equities".into()), "instrument_usd"), "400".into());
        draft
            .typed
            .insert((Some("crypto".into()), "order_usd"), "150".into());
        let plan = draft.plan(&on);
        assert!(!plan.blocked());
        let now = plan.now.unwrap();
        assert_eq!(
            now.classes["equities"].instrument_usd.as_deref(),
            Some("400")
        );
        assert!(!now.classes.contains_key("crypto"), "the raise waits");
        let later = plan.later.unwrap();
        assert_eq!(later.classes["crypto"].order_usd.as_deref(), Some("150"));
        // Removing commodities' own figure moves it back up to the default.
        let mut back = LimitsDraft::default();
        back.typed.insert(
            (Some("commodities".into()), "instrument_usd"),
            String::new(),
        );
        assert_eq!(back.plan(&on).judged[0].effect, Effect::NeedsDisabled);
        // A real account keeps its three defaults.
        let mut none = LimitsDraft::default();
        none.typed.insert((None, "gross_usd"), String::new());
        assert!(none.plan(&on).blocked());
        // Disabled, everything is taken for the next enable.
        let mut raise = LimitsDraft::default();
        raise.typed.insert((None, "gross_usd"), "3000".into());
        let plan = raise.plan(&algo(false, false));
        assert_eq!(plan.judged[0].effect, Effect::NextEnable);
        assert!(plan.later.is_none());
        assert_eq!(plan.now.unwrap().gross_usd.as_deref(), Some("3000"));
    }

    #[test]
    fn a_limit_effect_counts_a_removed_figure_as_raised() {
        assert_eq!(limit_effect(Some("500"), Some("400"), true), Effect::Now);
        assert_eq!(
            limit_effect(Some("500"), Some("600"), true),
            Effect::NeedsDisabled
        );
        assert_eq!(limit_effect(Some("500"), None, true), Effect::NeedsDisabled);
        assert_eq!(limit_effect(None, Some("500"), true), Effect::Now);
        assert_eq!(
            limit_effect(Some("500"), Some("500.0"), true),
            Effect::Unchanged
        );
    }

    #[test]
    fn a_value_is_parsed_by_its_kind_and_shown_with_its_unit() {
        assert_eq!(
            spec("budget").parse("1,500"),
            Err("Outside the allowed 50 – 400. budget declares that range.".into())
        );
        assert_eq!(spec("budget").parse("150.00"), Ok(json!("150")));
        assert!(spec("stop_levels").parse("2.5").is_err());
        assert!(spec("stop_mode").parse("sideways").is_err());
        assert_eq!(spec("budget").show(&json!("228")), "$228");
        assert_eq!(spec("step_min").show(&json!("0.5")), "0.5%");
    }
}
