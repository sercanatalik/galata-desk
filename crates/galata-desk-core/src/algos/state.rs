//! **How one algo stands**, from its record and its runner's status together.
//!
//! galata-markets serves three things about an algo: what its record says
//! (enabled, paused), what its runner last reported (a phase), and whether
//! that report is fresh. The section shows one state for all three, so that
//! a record saying "enabled" over a runner that has stopped never reads as
//! running.
//!
//! ```text
//!   record      status                         state
//!   ---------   ----------------------------   ------------------
//!   disabled    anything                       Disabled
//!   enabled     no status served               Unknown
//!   enabled     never reported, or stale       NotReporting   (attention)
//!   enabled     fresh, phase failed            Failed         (attention)
//!   enabled     fresh, last switch unfollowed  Starting / Pausing ...
//!   enabled     fresh, paused                  Paused
//!   enabled     fresh, running                 Running
//!   enabled     fresh, any other phase         Starting
//! ```

use crate::markets::Algo;

/// One algo's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum State {
    /// Enabled, its runner fresh and running.
    Running,
    /// Enabled, its runner fresh and not yet running, or not yet following
    /// the record.
    Starting,
    /// Enabled and paused: it may only reduce its position.
    Paused,
    /// Its record says disabled.
    Disabled,
    /// Enabled, and its runner has not reported, or not lately.
    NotReporting,
    /// Enabled, and its runner says it failed.
    Failed,
    /// Enabled, on a galata-markets that serves no status.
    Unknown,
}

impl State {
    /// One word or two, as the section says it.
    pub fn label(self) -> &'static str {
        match self {
            State::Running => "Running",
            State::Starting => "Starting",
            State::Paused => "Paused",
            State::Disabled => "Disabled",
            State::NotReporting => "Not reporting",
            State::Failed => "Failed",
            State::Unknown => "Unknown",
        }
    }

    /// Whether the operator should look at it: something is wrong that the
    /// record alone does not say.
    pub fn needs_attention(self) -> bool {
        matches!(self, State::NotReporting | State::Failed)
    }
}

/// The state of one algo.
pub fn state_of(algo: &Algo) -> State {
    if !algo.enabled {
        return State::Disabled;
    }
    let Some(status) = &algo.status else {
        return State::Unknown;
    };
    if status.freshness != "fresh" {
        return State::NotReporting;
    }
    if status.phase.as_deref() == Some("failed") {
        return State::Failed;
    }
    if algo.paused {
        return State::Paused;
    }
    if status.follows == "no" {
        return State::Starting;
    }
    match status.phase.as_deref() {
        Some("running") => State::Running,
        _ => State::Starting,
    }
}

/// Whether the runner has yet to follow the record's last switch: shown
/// beside the state, whatever it is.
pub fn awaiting_runner(algo: &Algo) -> bool {
    algo.status
        .as_ref()
        .is_some_and(|s| s.freshness == "fresh" && s.follows == "no")
}

/// Whether the runner is too old to say it follows a pause: built before
/// pauses existed. The pause still holds, since galata-markets enforces it.
pub fn needs_newer_runner(algo: &Algo) -> bool {
    algo.status
        .as_ref()
        .is_some_and(|s| s.freshness == "fresh" && s.paused.is_none())
}

/// The algo the section opens on: the first that needs attention, else the
/// first.
pub fn first_to_show(algos: &[Algo]) -> Option<&Algo> {
    algos
        .iter()
        .find(|a| state_of(a).needs_attention())
        .or_else(|| algos.first())
}

/// Why Reset PnL is unavailable, or `None` where it may be used: a paper
/// account, and the algo disabled.
pub fn reset_unavailable(algo: &Algo) -> Option<&'static str> {
    if !algo.on_paper() {
        Some("A real account has no epochs to reset.")
    } else if algo.enabled {
        Some("Disable the algo first: an account is not reset under a running algo.")
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::markets::Status;

    fn status(freshness: &str, follows: &str, phase: Option<&str>, paused: Option<bool>) -> Status {
        Status {
            checks: None,
            freshness: freshness.into(),
            follows: follows.into(),
            written_at_micros: Some(1),
            run: Some("r1".into()),
            phase: phase.map(str::to_string),
            enabled: Some(true),
            paused,
            last_market_micros: None,
            last_order: None,
            last_failure: None,
            starts: Vec::new(),
            params: None,
        }
    }

    fn algo(name: &str, enabled: bool, paused: bool, status: Option<Status>) -> Algo {
        Algo {
            number: None,
            name: name.into(),
            strategy: "s1".into(),
            venue: "paper".into(),
            alias: "p1".into(),
            enabled,
            paused,
            changed_by: "controlboard".into(),
            changed_at: 1,
            scope: Vec::new(),
            limits: None,
            params: Default::default(),
            status,
        }
    }

    #[test]
    fn an_algos_state_joins_its_record_and_its_runner() {
        let fresh = |follows, phase, paused| Some(status("fresh", follows, phase, paused));
        let cases = [
            // Disabled wins over whatever the runner says.
            (
                algo(
                    "a",
                    false,
                    false,
                    fresh("yes", Some("disabled"), Some(false)),
                ),
                State::Disabled,
            ),
            (
                algo(
                    "a",
                    false,
                    false,
                    Some(status("stale", "unknown", None, None)),
                ),
                State::Disabled,
            ),
            (algo("a", false, false, None), State::Disabled),
            // Enabled, and the runner agrees.
            (
                algo("a", true, false, fresh("yes", Some("running"), Some(false))),
                State::Running,
            ),
            (
                algo("a", true, true, fresh("yes", Some("running"), Some(true))),
                State::Paused,
            ),
            // Enabled a moment ago: the runner still says disabled.
            (
                algo("a", true, false, fresh("no", Some("disabled"), Some(false))),
                State::Starting,
            ),
            (
                algo(
                    "a",
                    true,
                    false,
                    fresh("yes", Some("starting"), Some(false)),
                ),
                State::Starting,
            ),
            // Paused a moment ago: paused already, since galata-markets enforces it.
            (
                algo("a", true, true, fresh("no", Some("running"), Some(false))),
                State::Paused,
            ),
            // Enabled, and nothing from the runner.
            (
                algo(
                    "a",
                    true,
                    false,
                    Some(status("stale", "unknown", Some("running"), Some(false))),
                ),
                State::NotReporting,
            ),
            (
                algo(
                    "a",
                    true,
                    false,
                    Some(status("never", "unknown", None, None)),
                ),
                State::NotReporting,
            ),
            (
                algo("a", true, false, fresh("yes", Some("failed"), Some(false))),
                State::Failed,
            ),
            // A galata-markets that serves no status.
            (algo("a", true, false, None), State::Unknown),
        ];
        for (algo, want) in cases {
            assert_eq!(state_of(&algo), want, "{algo:?}");
        }
        assert!(State::NotReporting.needs_attention());
        assert!(State::Failed.needs_attention());
        for calm in [
            State::Running,
            State::Starting,
            State::Paused,
            State::Disabled,
            State::Unknown,
        ] {
            assert!(!calm.needs_attention(), "{calm:?}");
        }
    }

    #[test]
    fn the_section_opens_on_the_first_algo_that_needs_attention() {
        let running = || Some(status("fresh", "yes", Some("running"), Some(false)));
        let stale = Some(status("stale", "unknown", Some("running"), Some(false)));
        let calm = [
            algo("a1", true, false, running()),
            algo("a2", false, false, None),
        ];
        assert_eq!(first_to_show(&calm).unwrap().name, "a1");
        let troubled = [
            algo("a1", true, false, running()),
            algo("a2", true, false, stale),
            algo(
                "a3",
                true,
                false,
                Some(status("fresh", "yes", Some("failed"), Some(false))),
            ),
        ];
        assert_eq!(first_to_show(&troubled).unwrap().name, "a2");
        assert!(first_to_show(&[]).is_none());
    }

    #[test]
    fn a_switch_not_yet_followed_and_an_older_runner_are_said() {
        let a = algo(
            "a",
            false,
            false,
            Some(status("fresh", "no", Some("running"), Some(false))),
        );
        assert!(awaiting_runner(&a));
        let a = algo(
            "a",
            false,
            false,
            Some(status("stale", "unknown", None, None)),
        );
        assert!(
            !awaiting_runner(&a),
            "a runner that is not there follows nothing"
        );
        let old = algo(
            "a",
            true,
            false,
            Some(status("fresh", "yes", Some("running"), None)),
        );
        assert!(needs_newer_runner(&old));
        assert_eq!(state_of(&old), State::Running);
    }

    #[test]
    fn reset_is_for_a_disabled_algo_on_a_paper_account() {
        assert!(reset_unavailable(&algo("a", false, false, None)).is_none());
        assert!(
            reset_unavailable(&algo("a", true, false, None))
                .unwrap()
                .contains("Disable")
        );
        let mut real = algo("a", false, false, None);
        real.venue = "hyperliquid".into();
        assert!(reset_unavailable(&real).unwrap().contains("real account"));
    }
}
