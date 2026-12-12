//! **The voice service**, as the app reads it: the feed of spoken entries,
//! each one's clip, the service's own state, and the one setting Squawk
//! owns there (how many movers a market update names).
//!
//! It is a service of its own. The desk reaches it through the environment's
//! galata-markets, which forwards to the voice service it is configured
//! with and holds that service's token: the desk holds no address and no
//! token for it (`merge-controlroom-into-desk`, design D4). Nothing about an
//! algo or an account is ever sent there.

use std::time::Duration;

use reqwest::{Method, StatusCode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::markets;
use crate::squawk::Topic;

/// How often the feed is read.
pub const EVERY: Duration = Duration::from_secs(2);

/// Why the voice service could not be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VoiceError {
    #[error("The voice service cannot be reached.")]
    Unreachable,
    /// galata-markets did not take this Mac's Tailscale login.
    #[error("galata-markets did not admit this Mac's Tailscale login.")]
    NotAdmitted,
    /// The service no longer holds what was asked for: a clip past its week.
    #[error("That clip is no longer kept.")]
    Gone,
    #[error("{0}")]
    Refused(String),
    #[error("The voice service answered unexpectedly ({status}).")]
    Unexpected { status: u16 },
}

/// An entry's clip, as the feed describes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Clip {
    /// Its length in milliseconds.
    pub ms: u64,
}

/// One message as the voice service made it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Entry {
    /// Its number in the feed: the marker.
    pub seq: u64,
    pub topic: Topic,
    /// The kind of message, as the watcher names it: `stop_loss`.
    pub kind: String,
    /// When the message's event happened, in milliseconds.
    pub time_ms: u64,
    /// The message as written.
    pub text: String,
    /// The message as spoken.
    pub script: String,
    /// `false` for a summary that repeats the last one.
    pub speak: bool,
    #[serde(default)]
    pub clip: Option<Clip>,
}

/// One model's state, as `/health` words it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Model {
    pub state: String,
}

/// Today's counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub struct Today {
    /// Summaries worded from stored phrases because the model's script was
    /// late, refused or not to be had.
    #[serde(default)]
    pub fallbacks: u64,
    /// Messages the rules could not read out.
    #[serde(default)]
    pub unrecognised: u64,
    #[serde(default)]
    pub failed_renders: u64,
}

/// The voice service's own state.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Health {
    #[serde(default)]
    pub voice_model: Model,
    #[serde(default)]
    pub language_model: Model,
    #[serde(default)]
    pub today: Today,
}

#[derive(Deserialize)]
struct FeedPage {
    entries: Vec<Entry>,
    #[serde(default)]
    more: bool,
}

/// The voice service at one address, with one token.
/// Where galata-markets forwards to the environment's voice service.
const FORWARDED: &str = "/v1/voice";

/// The voice service of one environment, through its galata-markets.
#[derive(Clone, Debug)]
pub struct Client {
    markets: markets::Client,
}

impl Client {
    pub fn new(markets: markets::Client) -> Self {
        Self { markets }
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<reqwest::Response, VoiceError> {
        let answer = self
            .markets
            .send(method, &format!("{FORWARDED}{path}"), body)
            .await
            .map_err(|_| VoiceError::Unreachable)?;
        let status = answer.status();
        if status.is_success() {
            return Ok(answer);
        }
        let said = answer
            .json::<Value>()
            .await
            .ok()
            .and_then(|v| v["error"].as_str().map(str::to_string));
        Err(match (status, said) {
            (StatusCode::UNAUTHORIZED, _) => VoiceError::NotAdmitted,
            (StatusCode::NOT_FOUND, _) => VoiceError::Gone,
            // galata-markets' own words: the environment names no voice
            // service, or the service refused galata-markets.
            (_, Some(why)) => VoiceError::Refused(why),
            // Forwarded to a service that did not answer.
            (StatusCode::BAD_GATEWAY, None) => VoiceError::Unreachable,
            (other, None) => VoiceError::Unexpected {
                status: other.as_u16(),
            },
        })
    }

    async fn ask<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<T, VoiceError> {
        let answer = self.send(method, path, body).await?;
        let status = answer.status().as_u16();
        answer
            .json()
            .await
            .map_err(|_| VoiceError::Unexpected { status })
    }

    /// `GET /health`.
    pub async fn health(&self) -> Result<Health, VoiceError> {
        self.ask(Method::GET, "/health", None).await
    }

    /// Every entry numbered above `after`, oldest first.
    pub async fn feed(&self, after: u64) -> Result<Vec<Entry>, VoiceError> {
        let mut entries: Vec<Entry> = Vec::new();
        let mut marker = after;
        loop {
            let page: FeedPage = self
                .ask(Method::GET, &format!("/feed?after={marker}"), None)
                .await?;
            let Some(last) = page.entries.last() else {
                break;
            };
            marker = last.seq;
            entries.extend(page.entries);
            if !page.more {
                break;
            }
        }
        Ok(entries)
    }

    /// An entry's clip: AAC in an MPEG-4 file. [`VoiceError::Gone`] when the
    /// service no longer holds it.
    pub async fn clip(&self, seq: u64) -> Result<Vec<u8>, VoiceError> {
        let answer = self
            .send(Method::GET, &format!("/clips/{seq}"), None)
            .await?;
        answer
            .bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|_| VoiceError::Unreachable)
    }

    /// How many movers a market update names: three or five.
    pub async fn movers(&self) -> Result<u8, VoiceError> {
        let settings: Value = self.ask(Method::GET, "/settings", None).await?;
        Ok(settings["movers"].as_u64().unwrap_or(3) as u8)
    }

    /// Choose three or five. The only thing the app ever writes there.
    pub async fn set_movers(&self, movers: u8) -> Result<u8, VoiceError> {
        let settings: Value = self
            .ask(Method::PUT, "/settings", Some(json!({"movers": movers})))
            .await?;
        Ok(settings["movers"].as_u64().unwrap_or(3) as u8)
    }
}

/// One reading of the voice service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// The entries after the last one read, oldest first; empty where the
    /// read failed.
    pub entries: Vec<Entry>,
    /// The service's state; `None` where it could not be read.
    pub health: Option<Health>,
    /// Why the read failed; `None` where it worked.
    pub problem: Option<VoiceError>,
}

/// One read: the entries after `after`, and the service's state.
pub async fn read(client: &Client, after: u64) -> Reading {
    let entries = match client.feed(after).await {
        Ok(entries) => entries,
        Err(problem) => {
            return Reading {
                entries: Vec::new(),
                health: None,
                problem: Some(problem),
            };
        }
    };
    Reading {
        entries,
        health: client.health().await.ok(),
        problem: None,
    }
}

/// A running reader of the feed. Dropping it stops the reading.
///
/// It asks for what follows the last entry it was given or has read, so each
/// entry is delivered once. A read that fails is reported and tried again at
/// the next turn.
pub struct Feed {
    readings: mpsc::UnboundedReceiver<Reading>,
    task: JoinHandle<()>,
}

impl Feed {
    /// Read every [`EVERY`] on the current Tokio runtime, from the entry
    /// after `after`, the first time at once.
    pub fn start(client: Client, after: u64) -> Self {
        Self::start_every(client, after, EVERY)
    }

    /// The same, at another interval (for tests).
    pub fn start_every(client: Client, after: u64, every: Duration) -> Self {
        let (tx, readings) = mpsc::unbounded_channel();
        let task = tokio::spawn(async move {
            let mut marker = after;
            let mut ticks = tokio::time::interval(every);
            ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                ticks.tick().await;
                let reading = read(&client, marker).await;
                if let Some(last) = reading.entries.last() {
                    marker = last.seq;
                }
                if tx.send(reading).is_err() {
                    break;
                }
            }
        });
        Self { readings, task }
    }

    /// The readings made since this was last asked, oldest first.
    pub fn take(&mut self) -> Vec<Reading> {
        let mut taken = Vec::new();
        while let Ok(reading) = self.readings.try_recv() {
            taken.push(reading);
        }
        taken
    }

    /// The next reading, waiting for it.
    pub async fn next(&mut self) -> Option<Reading> {
        self.readings.recv().await
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.task.abort();
    }
}
