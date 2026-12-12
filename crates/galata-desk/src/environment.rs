//! **The open environment**: one galata-markets, chosen by the user.
//!
//! It owns the client every section reads and acts through, so dropping it
//! leaves nothing reading the environment it was (`desk-connection`,
//! design D3). It says what it is on every screen: its own name, whether it
//! trades real accounts, and whether it is still answering.

use galata_desk_core::discovery;
use galata_desk_core::markets::Client;
use gpui_kit::{Context, Task};

use crate::Core;

/// How often the open environment is asked whether it still answers.
const EVERY: std::time::Duration = std::time::Duration::from_secs(5);
/// How long it gets to answer.
const WAIT: std::time::Duration = std::time::Duration::from_secs(3);

pub struct Environment {
    /// What it said of itself when it was chosen.
    found: discovery::Environment,
    #[allow(dead_code)]
    client: Client,
    /// Whether it answered when last asked. While it does not, no figure of
    /// its is current.
    answering: bool,
    /// Order actions sent and not yet answered.
    actions: usize,
    _watching: Task<()>,
}

// The sections reach for the client and the action count as each moves to
// galata-markets; until then only the window and its tests use them.
#[allow(dead_code)]
impl Environment {
    pub fn new(found: discovery::Environment, cx: &mut Context<Self>) -> Self {
        let client = Client::new(found.address.clone());
        Self {
            _watching: Self::keep_asking(client.clone(), cx),
            found,
            client,
            answering: true,
            actions: 0,
        }
    }

    /// Ask its health every few seconds for as long as it is open. A test
    /// says whether it answers itself, through [`Environment::set_answering`].
    fn keep_asking(client: Client, cx: &mut Context<Self>) -> Task<()> {
        if cfg!(test) || cfg!(feature = "shot") {
            return Task::ready(());
        }
        let runtime = Core::get(cx).runtime.clone();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(EVERY).await;
                let client = client.clone();
                let asked = runtime.spawn(async move { client.health(WAIT).await.is_ok() });
                let Ok(answering) = asked.await else {
                    break;
                };
                if this
                    .update(cx, |this, cx| this.set_answering(answering, cx))
                    .is_err()
                {
                    break;
                }
            }
        })
    }

    /// The client every section of this environment reads through.
    pub fn client(&self) -> Client {
        self.client.clone()
    }

    /// Its name, as it states it; `unnamed` with its device where it
    /// states none.
    pub fn name(&self) -> String {
        self.found.label()
    }

    /// Whether it needs attention on every screen: it trades real accounts,
    /// or does not say.
    pub fn trades_real_accounts(&self) -> bool {
        self.found.needs_the_users_choice()
    }

    pub fn answering(&self) -> bool {
        self.answering
    }

    pub fn set_answering(&mut self, answering: bool, cx: &mut Context<Self>) {
        if self.answering != answering {
            self.answering = answering;
            cx.notify();
        }
    }

    /// What every screen and every confirmation says of it.
    pub fn says(&self) -> String {
        let trades = match self.found.trades_real_accounts {
            Some(true) => ", trades real accounts",
            Some(false) => "",
            None => ", does not say whether it trades real accounts",
        };
        let answering = if self.answering {
            ""
        } else {
            ", not answering"
        };
        format!("{}{trades}{answering}", self.name())
    }

    /// An order action was sent and its answer is awaited.
    pub fn begin_action(&mut self, cx: &mut Context<Self>) {
        self.actions += 1;
        cx.notify();
    }

    /// An order action was answered, or given up.
    pub fn end_action(&mut self, cx: &mut Context<Self>) {
        self.actions = self.actions.saturating_sub(1);
        cx.notify();
    }

    pub fn action_in_progress(&self) -> bool {
        self.actions > 0
    }
}

/// An environment as a confirmation names it: its name, and whether what
/// is confirmed touches real accounts.
pub fn words(name: &str, real: Option<bool>) -> String {
    match real {
        Some(true) => format!("{name}, which trades real accounts"),
        Some(false) => format!("{name}, which trades no real account"),
        None => format!("{name}, which does not say whether it trades real accounts"),
    }
}
