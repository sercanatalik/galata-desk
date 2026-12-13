//! **What the footer states of each service** (`desk-shell`, design D3–D6).
//!
//! The open environment reads its galata-markets' health judgement
//! (`/v1/health`) and its watcher's own health answer through the forwarding
//! route. Each is turned here into a standing the footer draws as a word and
//! a shape. A state that cannot be read is unknown, never well.

use serde_json::Value;

use crate::watcher::{Health, WatcherError};

/// One service's standing, as the footer says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    Ok,
    /// Something is wrong; the service is doing its work.
    Warning,
    /// It is not doing its work.
    Down,
    /// It could not be read.
    Unknown,
}

impl Standing {
    pub fn word(&self) -> &'static str {
        match self {
            Standing::Ok => "ok",
            Standing::Warning => "warning",
            Standing::Down => "down",
            Standing::Unknown => "unknown",
        }
    }

    /// Whether it needs attention: anything but well.
    pub fn attention(&self) -> bool {
        *self != Standing::Ok
    }

    fn of_word(word: Option<&str>) -> Standing {
        match word {
            Some("well") => Standing::Ok,
            Some("warning") => Standing::Warning,
            Some("down") => Standing::Down,
            _ => Standing::Unknown,
        }
    }
}

/// galata-exec, as the deployment's judgement states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exec {
    /// Not read yet, or the judgement could not be read.
    Unknown,
    /// The deployment runs no galata-exec: no `exec:<venue>` entry.
    None,
    /// Each venue's galata-exec, by venue, in the judgement's order.
    Venues(Vec<(String, Standing)>),
}

/// galata-exec's entries in a `/v1/health` judgement.
pub fn exec_of(judgement: &Value) -> Exec {
    let Some(services) = judgement["services"].as_array() else {
        return Exec::Unknown;
    };
    let venues: Vec<(String, Standing)> = services
        .iter()
        .filter_map(|s| {
            let venue = s["service"].as_str()?.strip_prefix("exec:")?;
            Some((venue.to_string(), Standing::of_word(s["state"].as_str())))
        })
        .collect();
    if venues.is_empty() {
        Exec::None
    } else {
        Exec::Venues(venues)
    }
}

/// The watcher, as its health answer states it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Watcher {
    Unknown,
    Ok,
    /// Its last check failed, with what it said.
    Failing(String),
    /// galata-markets answered for it that it does not answer.
    NotAnswering,
}

impl Watcher {
    pub fn standing(&self) -> Standing {
        match self {
            Watcher::Ok => Standing::Ok,
            Watcher::Failing(_) => Standing::Warning,
            Watcher::NotAnswering => Standing::Down,
            Watcher::Unknown => Standing::Unknown,
        }
    }

    pub fn word(&self) -> &'static str {
        match self {
            Watcher::Ok => "ok",
            Watcher::Failing(_) => "failing",
            Watcher::NotAnswering => "not answering",
            Watcher::Unknown => "unknown",
        }
    }
}

/// A check older than this is no longer the watcher's word that it is well.
pub const WATCHER_STALE_MS: u64 = 10 * 60 * 1000;

/// The watcher's standing from its health answer at `now_ms`.
pub fn watcher_of(answer: &Result<Health, WatcherError>, now_ms: u64) -> Watcher {
    match answer {
        Ok(health) => {
            let ok = health.last_ok_ms.unwrap_or(0);
            match (&health.last_error, health.last_error_ms) {
                (Some(error), Some(at)) if at >= ok => Watcher::Failing(error.clone()),
                _ if ok > 0 && now_ms.saturating_sub(ok) <= WATCHER_STALE_MS => Watcher::Ok,
                _ if ok > 0 => Watcher::Failing("its last check is old".into()),
                _ => Watcher::Unknown,
            }
        }
        // galata-markets answers for a watcher that does not answer with a
        // 502 of the forwarding route.
        Err(WatcherError::Unexpected { status: 502 }) => Watcher::NotAnswering,
        // galata-markets itself not reached, or not admitting: unknown.
        Err(_) => Watcher::Unknown,
    }
}

/// galata-markets' age, as the footer writes it: seconds below a minute,
/// minutes above.
pub fn age(secs: u64) -> String {
    if secs < 60 {
        format!("{secs} s ago")
    } else {
        format!("{} min ago", secs / 60)
    }
}

/// The age past which galata-markets' age is drawn in the attention colour
/// (decided on the owner's delegation, 2026-12-13).
pub const MARKETS_AMBER_SECS: u64 = 30;

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn galata_exec_is_read_by_venue_from_the_judgement() {
        let judged = json!({"state": "down", "services": [
            {"service": "capture:hyperliquid", "state": "well"},
            {"service": "exec:hyperliquid", "state": "well"},
            {"service": "exec:derive-xyz", "state": "down"},
        ]});
        assert_eq!(
            exec_of(&judged),
            Exec::Venues(vec![
                ("hyperliquid".into(), Standing::Ok),
                ("derive-xyz".into(), Standing::Down),
            ])
        );
        let none = json!({"state": "well", "services": [{"service": "record", "state": "well"}]});
        assert_eq!(exec_of(&none), Exec::None);
        assert_eq!(exec_of(&json!({"oops": 1})), Exec::Unknown);
        // A state it does not know is unknown, never well.
        let odd = json!({"services": [{"service": "exec:x", "state": "sideways"}]});
        assert_eq!(
            exec_of(&odd),
            Exec::Venues(vec![("x".into(), Standing::Unknown)])
        );
    }

    fn health(ok: Option<u64>, error: Option<(&str, u64)>) -> Health {
        Health {
            last_ok_ms: ok,
            last_error: error.map(|(e, _)| e.to_string()),
            last_error_ms: error.map(|(_, at)| at),
            config_version: None,
            limits: None,
        }
    }

    #[test]
    fn the_watcher_is_ok_failing_not_answering_or_unknown() {
        let now = 1_000_000_000;
        assert_eq!(
            watcher_of(&Ok(health(Some(now - 5_000), None)), now),
            Watcher::Ok
        );
        assert_eq!(
            watcher_of(
                &Ok(health(Some(now - 60_000), Some(("no prices", now - 1_000)))),
                now
            ),
            Watcher::Failing("no prices".into())
        );
        // An older failure since recovered from is well.
        assert_eq!(
            watcher_of(
                &Ok(health(Some(now - 1_000), Some(("no prices", now - 60_000)))),
                now
            ),
            Watcher::Ok
        );
        assert_eq!(
            watcher_of(&Err(WatcherError::Unexpected { status: 502 }), now),
            Watcher::NotAnswering
        );
        assert_eq!(
            watcher_of(&Err(WatcherError::Unreachable), now),
            Watcher::Unknown
        );
        assert_eq!(
            watcher_of(&Err(WatcherError::NotAdmitted), now),
            Watcher::Unknown
        );
        assert_eq!(watcher_of(&Ok(health(None, None)), now), Watcher::Unknown);
    }

    #[test]
    fn the_age_is_in_seconds_then_minutes() {
        assert_eq!(age(2), "2 s ago");
        assert_eq!(age(125), "2 min ago");
    }
}
