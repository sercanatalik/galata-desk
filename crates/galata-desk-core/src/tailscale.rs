//! **Who the user is, from the Tailscale running on this Mac.**
//!
//! The desk asks for no token, key or address and stores none
//! (`desk-connection`). It runs Tailscale's own command for its status and
//! reads from the answer only: whether it is running, the signed-in login,
//! and each device with its owner, its name and whether it is online.
//!
//! The command is the one inside the Tailscale app, or one on the path: it
//! is the only method that works for both macOS builds of Tailscale. It is
//! run off the UI thread and given a short time to answer.

use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::Deserialize;

/// Where the Tailscale app keeps its command.
const IN_THE_APP: &str = "/Applications/Tailscale.app/Contents/MacOS/Tailscale";
/// The command's name on the path, for the other build.
const ON_THE_PATH: &str = "tailscale";
/// How long the command gets to answer.
pub const WAIT: Duration = Duration::from_secs(4);

/// One device of the tailnet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Its full name on the tailnet, with no trailing dot.
    pub name: String,
    /// Its short name, for the screen.
    pub short: String,
    pub online: bool,
}

/// A signed-in Tailscale: the login, and the user's own devices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tailnet {
    /// The login this Mac is signed in as.
    pub login: String,
    pub this_mac: Device,
    /// The other devices owned by the same user. A device owned by anyone
    /// else, or by a tag, is left out: the desk never asks one.
    pub mine: Vec<Device>,
}

impl Tailnet {
    /// This Mac, then the user's other devices that are online.
    pub fn to_ask(&self) -> Vec<&Device> {
        std::iter::once(&self.this_mac)
            .chain(self.mine.iter().filter(|d| d.online))
            .collect()
    }
}

/// What Tailscale on this Mac says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tailscale {
    /// No command was found: not installed.
    Missing,
    /// The command ran and its answer could not be read, or it did not
    /// answer in time.
    Unreadable,
    Stopped,
    SignedOut,
    Running(Tailnet),
}

impl Tailscale {
    /// Why no environment can be listed, in the desk's words; `None` while
    /// it is running and signed in.
    pub fn cause(&self) -> Option<&'static str> {
        match self {
            Tailscale::Missing => Some("Tailscale is not installed on this Mac."),
            Tailscale::Unreadable => Some("Tailscale on this Mac could not be read."),
            Tailscale::Stopped => Some("Tailscale is stopped on this Mac."),
            Tailscale::SignedOut => Some("Tailscale is signed out on this Mac."),
            Tailscale::Running(_) => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Node {
    #[serde(default, rename = "DNSName")]
    dns_name: String,
    #[serde(default)]
    host_name: String,
    #[serde(default, rename = "UserID")]
    user_id: i64,
    #[serde(default)]
    online: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct User {
    #[serde(default)]
    login_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Status {
    #[serde(default)]
    backend_state: String,
    #[serde(default, rename = "Self")]
    this: Option<Node>,
    #[serde(default)]
    peer: Option<std::collections::BTreeMap<String, Node>>,
    #[serde(default)]
    user: Option<std::collections::BTreeMap<String, User>>,
}

fn device(node: &Node) -> Option<Device> {
    let name = node.dns_name.trim_end_matches('.');
    if name.is_empty() {
        return None;
    }
    Some(Device {
        name: name.to_string(),
        short: if node.host_name.is_empty() {
            name.split('.').next().unwrap_or(name).to_string()
        } else {
            node.host_name.clone()
        },
        online: node.online,
    })
}

/// What the command's `status --json` answer says.
pub fn parse(answer: &str) -> Tailscale {
    let Ok(status) = serde_json::from_str::<Status>(answer) else {
        return Tailscale::Unreadable;
    };
    match status.backend_state.as_str() {
        "Running" => {}
        "Stopped" => return Tailscale::Stopped,
        "NeedsLogin" | "NeedsMachineAuth" => return Tailscale::SignedOut,
        // Starting, or a state this desk does not know: not read as running.
        _ => return Tailscale::Unreadable,
    }
    let Some(this) = status.this else {
        return Tailscale::Unreadable;
    };
    let login = status
        .user
        .as_ref()
        .and_then(|users| users.get(&this.user_id.to_string()))
        .map(|user| user.login_name.clone())
        .filter(|login| !login.is_empty());
    let (Some(login), Some(this_mac)) = (login, device(&this)) else {
        return Tailscale::Unreadable;
    };
    let mut mine: Vec<Device> = status
        .peer
        .unwrap_or_default()
        .values()
        .filter(|node| node.user_id == this.user_id)
        .filter_map(device)
        .collect();
    mine.sort_by(|a, b| a.name.cmp(&b.name));
    Tailscale::Running(Tailnet {
        login,
        // This Mac answers itself whatever the map says of it.
        this_mac: Device {
            online: true,
            ..this_mac
        },
        mine,
    })
}

/// What one command said, or that it could not be run.
enum Ran {
    NotFound,
    Failed,
    Said(String),
}

fn run(command: &str, wait: Duration) -> Ran {
    let child = Command::new(command)
        .args(["status", "--json"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ran::NotFound,
        Err(_) => return Ran::Failed,
    };
    // Read on a thread of its own: a long answer fills the pipe before the
    // command exits.
    let mut out = child.stdout.take().expect("a piped stdout");
    let reader = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.read_to_string(&mut text);
        text
    });
    let deadline = Instant::now() + wait;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Ran::Failed;
            }
        }
    }
    // A stopped Tailscale answers in JSON and exits with a failure: the
    // answer is read whatever the exit says.
    match reader.join() {
        Ok(text) if !text.trim().is_empty() => Ran::Said(text),
        _ => Ran::Failed,
    }
}

/// Reads Tailscale's state by its own command. **Blocks for up to `wait`
/// per command: call it off the UI thread.**
pub fn read(wait: Duration) -> Tailscale {
    read_from(&[IN_THE_APP, ON_THE_PATH], wait)
}

fn read_from(commands: &[&str], wait: Duration) -> Tailscale {
    let mut found = false;
    for command in commands {
        match run(command, wait) {
            Ran::NotFound => {}
            Ran::Failed => found = true,
            Ran::Said(answer) => return parse(&answer),
        }
    }
    if found {
        Tailscale::Unreadable
    } else {
        Tailscale::Missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RUNNING: &str = include_str!("../tests/fixtures/tailscale/running.json");
    const STOPPED: &str = include_str!("../tests/fixtures/tailscale/stopped.json");
    const SIGNED_OUT: &str = include_str!("../tests/fixtures/tailscale/signed_out.json");

    #[test]
    fn a_running_tailscale_gives_the_login_and_the_users_own_devices() {
        let Tailscale::Running(tailnet) = parse(RUNNING) else {
            panic!("not running");
        };
        assert_eq!(tailnet.login, "user@example.com");
        assert_eq!(tailnet.this_mac.name, "mac-one.example-net.ts.net");
        assert_eq!(tailnet.this_mac.short, "mac-one");
        // The user's own, by name; a colleague's and a tagged device are not there.
        let names: Vec<&str> = tailnet.mine.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(
            names,
            ["mac-two.example-net.ts.net", "phone.example-net.ts.net"]
        );
        // Only this Mac and what is online are asked.
        let asked: Vec<&str> = tailnet.to_ask().iter().map(|d| d.short.as_str()).collect();
        assert_eq!(asked, ["mac-one", "mac-two"]);
        assert_eq!(parse(RUNNING).cause(), None);
    }

    #[test]
    fn stopped_signed_out_and_unreadable_are_told_apart() {
        assert_eq!(parse(STOPPED), Tailscale::Stopped);
        assert_eq!(parse(SIGNED_OUT), Tailscale::SignedOut);
        assert_eq!(
            parse("failed to connect to local Tailscale service"),
            Tailscale::Unreadable
        );
        assert_eq!(
            parse(r#"{"BackendState": "Starting"}"#),
            Tailscale::Unreadable
        );
        // Running with no login stated is not read as signed in.
        assert_eq!(
            parse(r#"{"BackendState": "Running", "Self": {"DNSName": "a.b.", "UserID": 1}}"#),
            Tailscale::Unreadable
        );
        let causes: Vec<&str> = [
            Tailscale::Missing,
            Tailscale::Unreadable,
            Tailscale::Stopped,
            Tailscale::SignedOut,
        ]
        .iter()
        .map(|t| t.cause().unwrap())
        .collect();
        // Each in its own words.
        let mut distinct = causes.clone();
        distinct.sort();
        distinct.dedup();
        assert_eq!(distinct.len(), causes.len());
        assert!(causes[2].contains("stopped") && causes[3].contains("signed out"));
    }

    #[test]
    fn a_command_that_is_missing_is_told_from_one_that_does_not_answer() {
        let wait = Duration::from_millis(300);
        assert_eq!(
            read_from(&["/nonexistent/galata-desk-no-such-command"], wait),
            Tailscale::Missing
        );
        // `sleep` takes `status --json` as no time at all and says nothing;
        // `yes` never stops and says nothing a status is.
        assert_eq!(read_from(&["/bin/sleep"], wait), Tailscale::Unreadable);
        assert_eq!(
            read_from(
                &["/nonexistent/galata-desk-no-such-command", "/bin/sleep"],
                wait
            ),
            Tailscale::Unreadable
        );
        // A command that says something: its answer is what is parsed.
        assert_eq!(read_from(&["/bin/echo"], wait), Tailscale::Unreadable);
    }
}
