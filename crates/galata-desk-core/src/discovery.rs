//! **Finding the environments on the tailnet** (`desk-connection`).
//!
//! The desk asks this Mac and each online device of the same user whether
//! it answers as galata-markets, at the one address a device serves it on.
//! Each that does is an environment, shown under the name the service
//! itself states. Nothing is inferred from a device's name or address, and
//! a device owned by anyone else is never asked.
//!
//! The list is read again while the choosing screen is shown. A device that
//! answered before and does not now stays listed as not answering, and
//! cannot be chosen.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::markets::{Address, Client, MarketsError};
use crate::tailscale::{Device, Tailnet};

/// How long one device gets to answer.
pub const WAIT: Duration = Duration::from_secs(2);
/// How often the list is read again while the choosing screen is shown.
pub const EVERY: Duration = Duration::from_secs(5);

/// How an environment stands, as of the last read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// It answers and admits this login.
    Open {
        /// `well`, `warning` or `down`, as its services report; `None`
        /// where that could not be read.
        state: Option<String>,
    },
    /// It answers, and does not admit this login.
    Refused,
    /// It answered before, and does not now.
    NotAnswering,
}

/// One environment: a galata-markets on one of the user's devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Environment {
    /// The device it runs on, by its short name.
    pub device: String,
    pub address: Address,
    /// The name the service states; `None` where it states none.
    pub name: Option<String>,
    /// Whether it says its orders reach real accounts; `None` where it does
    /// not say: unknown, never "no".
    pub trades_real_accounts: Option<bool>,
    pub standing: Standing,
}

impl Environment {
    /// How it is named on screen: its own name, or `unnamed` with its
    /// device.
    pub fn label(&self) -> String {
        match &self.name {
            Some(name) => name.clone(),
            None => format!("unnamed ({})", self.device),
        }
    }

    /// Whether it can be chosen.
    pub fn can_open(&self) -> bool {
        matches!(self.standing, Standing::Open { .. })
    }

    /// Whether choosing it must be the user's own act each time: it trades
    /// real accounts, or does not say.
    pub fn needs_the_users_choice(&self) -> bool {
        self.trades_real_accounts != Some(false)
    }
}

/// Why no environment can be opened, where none can.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoneBecause {
    /// No device answered as galata-markets.
    NothingAnswered,
    /// One answered and refused this login: the environment's label.
    Refused(String),
    /// Every one listed has stopped answering.
    NotAnswering,
}

impl NoneBecause {
    pub fn words(&self) -> String {
        match self {
            NoneBecause::NothingAnswered => {
                "No device of yours on the tailnet answered as galata-markets.".into()
            }
            NoneBecause::Refused(name) => {
                format!("{name} does not admit this Mac's Tailscale login.")
            }
            NoneBecause::NotAnswering => "No environment is answering.".into(),
        }
    }
}

/// One cause the choosing screen lists when nothing can be opened, in the
/// order it lists them (`desk-connection`, design D2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// Tailscale is not installed, or could not be read.
    NotInstalled,
    Stopped,
    SignedOut,
    /// No device answered as galata-markets.
    NothingAnswered,
    /// A galata-markets answered and refused this login.
    Refused,
}

impl Cause {
    pub const ALL: [Cause; 5] = [
        Cause::NotInstalled,
        Cause::Stopped,
        Cause::SignedOut,
        Cause::NothingAnswered,
        Cause::Refused,
    ];

    /// The cause in its own words.
    pub fn words(self) -> &'static str {
        match self {
            Cause::NotInstalled => "Tailscale is not installed on this Mac, or cannot be read.",
            Cause::Stopped => "Tailscale is stopped on this Mac.",
            Cause::SignedOut => "Tailscale is signed out on this Mac.",
            Cause::NothingAnswered => "No device of yours answered as galata-markets.",
            Cause::Refused => "A galata-markets answered and does not admit this login.",
        }
    }

    /// What the user can do about it.
    pub fn remedy(self) -> &'static str {
        match self {
            Cause::NotInstalled => "Install Tailscale, or open it once.",
            Cause::Stopped => "Start Tailscale.",
            Cause::SignedOut => "Sign in to Tailscale.",
            Cause::NothingAnswered => {
                "Check that galata-markets runs on one of your devices, and that the device is online."
            }
            Cause::Refused => "Ask the owner of that environment to admit this login.",
        }
    }
}

/// The cause that applies, where none of the list can be opened; `None`
/// where one can.
pub fn applying(tailscale: &crate::tailscale::Tailscale, list: &[Environment]) -> Option<Cause> {
    use crate::tailscale::Tailscale;
    match tailscale {
        Tailscale::Missing | Tailscale::Unreadable => Some(Cause::NotInstalled),
        Tailscale::Stopped => Some(Cause::Stopped),
        Tailscale::SignedOut => Some(Cause::SignedOut),
        Tailscale::Running(_) => match none_because(list)? {
            NoneBecause::Refused(_) => Some(Cause::Refused),
            NoneBecause::NothingAnswered | NoneBecause::NotAnswering => {
                Some(Cause::NothingAnswered)
            }
        },
    }
}

/// How many devices answered as galata-markets at the last read: those
/// open and those that refused this login.
pub fn answered(list: &[Environment]) -> usize {
    list.iter()
        .filter(|e| !matches!(e.standing, Standing::NotAnswering))
        .count()
}

/// Where a device's galata-markets would answer, if anywhere.
type AddressOf = Box<dyn Fn(&Device) -> Option<Address> + Send + Sync>;

/// The environments found so far, and how to ask a device.
pub struct Discovery {
    /// Where a device's galata-markets would answer. The app's is
    /// [`Address::of_device`]; a test names its stand-ins.
    address_of: AddressOf,
    wait: Duration,
    /// Every environment that has answered, by its address.
    known: BTreeMap<String, Environment>,
}

impl Default for Discovery {
    fn default() -> Self {
        Self::new()
    }
}

impl Discovery {
    pub fn new() -> Self {
        Self::asking(|device| Address::of_device(&device.name), WAIT)
    }

    /// A discovery that finds a device's galata-markets by `address_of`.
    pub fn asking(
        address_of: impl Fn(&Device) -> Option<Address> + Send + Sync + 'static,
        wait: Duration,
    ) -> Self {
        Self {
            address_of: Box::new(address_of),
            wait,
            known: BTreeMap::new(),
        }
    }

    /// Asks this Mac and each online device of the user's, all at once, and
    /// gives the list: what trades no real account first, then by name.
    pub async fn read(&mut self, tailnet: &Tailnet) -> Vec<Environment> {
        let asked: Vec<(String, Address)> = tailnet
            .to_ask()
            .into_iter()
            .filter_map(|device| Some((device.short.clone(), (self.address_of)(device)?)))
            .collect();
        let wait = self.wait;
        let answers: Vec<_> = asked
            .into_iter()
            .map(|(device, address)| {
                tokio::spawn(async move {
                    let found = ask(&device, &address, wait).await;
                    (address, found)
                })
            })
            .collect();
        let mut answered = Vec::new();
        for answer in answers {
            if let Ok((address, Some(found))) = answer.await {
                answered.push(address.route(""));
                self.known.insert(address.route(""), found);
            }
        }
        // What answered before and did not now: kept, and not to be chosen.
        for (address, environment) in &mut self.known {
            if !answered.contains(address) {
                environment.standing = Standing::NotAnswering;
            }
        }
        let mut list: Vec<Environment> = self.known.values().cloned().collect();
        list.sort_by_key(|e| (e.needs_the_users_choice(), e.label(), e.device.clone()));
        list
    }
}

/// Why none of `list` can be opened; `None` where one can.
pub fn none_because(list: &[Environment]) -> Option<NoneBecause> {
    if list.iter().any(Environment::can_open) {
        return None;
    }
    if let Some(refused) = list.iter().find(|e| e.standing == Standing::Refused) {
        return Some(NoneBecause::Refused(refused.label()));
    }
    Some(if list.is_empty() {
        NoneBecause::NothingAnswered
    } else {
        NoneBecause::NotAnswering
    })
}

/// One device asked: an environment where it answers as galata-markets.
async fn ask(device: &str, address: &Address, wait: Duration) -> Option<Environment> {
    let client = Client::new(address.clone());
    let health = client.health(wait).await.ok()?;
    // Only what says it is galata-markets, or names an environment as only
    // galata-markets does. Anything else on that port is not one.
    if health.service.as_deref() != Some("galata-markets") && health.environment.is_none() {
        return None;
    }
    // The health routes take no login; a read that does says whether this
    // one is admitted.
    let (admitted, state) = tokio::join!(
        tokio::time::timeout(wait, client.venues()),
        tokio::time::timeout(wait, client.deployment_state()),
    );
    let standing = match admitted {
        Ok(Err(MarketsError::NotAdmitted | MarketsError::NotGranted)) => Standing::Refused,
        _ => Standing::Open {
            state: state.ok().and_then(Result::ok),
        },
    };
    Some(Environment {
        device: device.to_string(),
        address: address.clone(),
        name: health.environment,
        trades_real_accounts: health.trades_real_accounts,
        standing,
    })
}

#[cfg(test)]
mod causes {
    use super::*;
    use crate::markets::Address;
    use crate::tailscale::{Tailnet, Tailscale};

    fn env(standing: Standing) -> Environment {
        Environment {
            device: "mac-one".into(),
            address: Address::on_this_mac(1),
            name: Some("lab".into()),
            trades_real_accounts: Some(false),
            standing,
        }
    }

    fn running() -> Tailscale {
        let device = crate::tailscale::Device {
            name: "mac-one.example.ts.net".into(),
            short: "mac-one".into(),
            online: true,
        };
        Tailscale::Running(Tailnet {
            login: "someone@example.com".into(),
            this_mac: device,
            mine: Vec::new(),
        })
    }

    #[test]
    fn three_answered_and_each_cause_applies_where_it_should() {
        let open = env(Standing::Open { state: None });
        let three = vec![open.clone(), open.clone(), env(Standing::Refused)];
        assert_eq!(answered(&three), 3);
        assert_eq!(applying(&running(), &three), None);
        assert_eq!(applying(&Tailscale::Stopped, &[]), Some(Cause::Stopped));
        assert_eq!(applying(&Tailscale::SignedOut, &[]), Some(Cause::SignedOut));
        assert_eq!(
            applying(&Tailscale::Missing, &[]),
            Some(Cause::NotInstalled)
        );
        assert_eq!(
            applying(&running(), &[env(Standing::Refused)]),
            Some(Cause::Refused)
        );
        assert_eq!(applying(&running(), &[]), Some(Cause::NothingAnswered));
        assert_eq!(answered(&[env(Standing::NotAnswering)]), 0);
        // Every cause has its words and a remedy.
        assert!(
            Cause::ALL
                .iter()
                .all(|c| !c.words().is_empty() && !c.remedy().is_empty())
        );
    }
}
