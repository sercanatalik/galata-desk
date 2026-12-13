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
