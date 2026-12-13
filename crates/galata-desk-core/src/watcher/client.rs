//! Requests to the watcher's API.
//!
//! **Asked through the open environment's galata-markets**, which admits this
//! Mac by its Tailscale login and holds the watcher's token: the desk sends
//! none. Redirects are not followed. No error carries a URL:
//! [`WatcherError`]'s text is written here from its cases, never from the
//! HTTP library's error.

use reqwest::StatusCode;
use reqwest::header::{ETAG, IF_MATCH};

use super::types::{Accounts, AlertRow, Alerts, Health, Problems, WatcherConfig};

/// Why a request to the watcher did not give what was asked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WatcherError {
    /// Nothing answered, or not in time.
    #[error("The watcher could not be reached at this address.")]
    Unreachable,
    /// 401 from galata-markets, which the watcher is reached through: it
    /// did not take this Mac's Tailscale login.
    #[error("galata-markets did not admit this Mac's Tailscale login.")]
    NotAdmitted,
    /// 404 on `/config`: the watcher has never been configured.
    #[error("The watcher has no configuration yet.")]
    NoConfig,
    /// 412: the configuration changed since it was read.
    #[error(
        "The configuration changed elsewhere (now version {version}), so this edit was not saved."
    )]
    Changed { version: u64 },
    /// 422: the watcher named what is wrong.
    #[error("The watcher refused the configuration: {}", problems.join("; "))]
    Refused { problems: Vec<String> },
    /// `GET /accounts` could not list galata-markets' accounts: the watcher
    /// says why (no `markets_url`, galata-markets refused or
    /// unreachable).
    #[error("The watcher could not list its accounts: {reason}")]
    NoAccounts { reason: String },
    /// Any other answer.
    #[error("The watcher answered {status}.")]
    Unexpected { status: u16 },
}

/// The environment's watcher, reached through its galata-markets: that
/// forwards to the watcher it is configured with and holds the watcher's
/// token. No address and no token of the watcher's is held here.
#[derive(Clone, Debug)]
pub struct Client {
    markets: crate::markets::Client,
}

/// Where galata-markets forwards to the environment's watcher.
const FORWARDED: &str = "/v1/watcher";

impl Client {
    /// The watcher of the environment `markets` is the galata-markets of.
    pub fn through(markets: crate::markets::Client) -> Self {
        Self { markets }
    }

    /// The environment's galata-markets this client reaches the watcher
    /// through.
    pub fn markets(&self) -> &crate::markets::Client {
        &self.markets
    }

    /// A request to one of the watcher's routes, not yet sent.
    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.markets.request(method, &format!("{FORWARDED}{path}"))
    }

    /// What a status that is no answer means: a 401 comes from
    /// galata-markets, which did not admit this Mac's login.
    fn refusal(&self, status: StatusCode) -> WatcherError {
        match status {
            StatusCode::UNAUTHORIZED => WatcherError::NotAdmitted,
            s => WatcherError::Unexpected { status: s.as_u16() },
        }
    }

    fn get(&self, path: &str) -> reqwest::RequestBuilder {
        self.request(reqwest::Method::GET, path)
    }

    pub async fn health(&self) -> Result<Health, WatcherError> {
        let r = send(self.get("/health")).await?;
        match r.status() {
            StatusCode::OK => json(r).await,
            s => Err(self.refusal(s)),
        }
    }

    /// The configuration with its version.
    pub async fn config(&self) -> Result<WatcherConfig, WatcherError> {
        let r = send(self.get("/config")).await?;
        match r.status() {
            StatusCode::OK => {
                let version = etag(&r);
                let mut config: WatcherConfig = json(r).await?;
                if let Some(v) = version {
                    config.version = v;
                }
                Ok(config)
            }
            StatusCode::NOT_FOUND => Err(WatcherError::NoConfig),
            s => Err(self.refusal(s)),
        }
    }

    /// Alerts detected after `since_ms`, newest first.
    /// `GET /accounts`: the accounts galata-markets serves the watcher, by
    /// venue and alias, each with whether it is watched.
    pub async fn accounts(&self) -> Result<Accounts, WatcherError> {
        let r = send(self.get("/accounts")).await?;
        match r.status() {
            StatusCode::OK => json(r).await,
            StatusCode::NOT_FOUND => Err(WatcherError::NoConfig),
            s @ (StatusCode::CONFLICT
            | StatusCode::BAD_GATEWAY
            | StatusCode::SERVICE_UNAVAILABLE) => {
                #[derive(serde::Deserialize)]
                struct Said {
                    error: String,
                }
                match json::<Said>(r).await {
                    Ok(said) => Err(WatcherError::NoAccounts { reason: said.error }),
                    Err(_) => Err(WatcherError::Unexpected { status: s.as_u16() }),
                }
            }
            s => Err(self.refusal(s)),
        }
    }

    pub async fn alerts(&self, since_ms: u64) -> Result<Vec<AlertRow>, WatcherError> {
        let r = send(self.get(&format!("/alerts?since={since_ms}"))).await?;
        match r.status() {
            StatusCode::OK => json::<Alerts>(r).await.map(|a| a.alerts),
            s => Err(self.refusal(s)),
        }
    }

    /// Replace the configuration, if it is still at `config.version`.
    /// Returns the configuration as the watcher saved it.
    pub async fn put_config(&self, config: &WatcherConfig) -> Result<WatcherConfig, WatcherError> {
        let request = self
            .request(reqwest::Method::PUT, "/config")
            .header(IF_MATCH, format!("\"{}\"", config.version))
            .json(config);
        let r = send(request).await?;
        match r.status() {
            StatusCode::OK => {
                let version = etag(&r);
                let mut saved: WatcherConfig = json(r).await?;
                if let Some(v) = version {
                    saved.version = v;
                }
                Ok(saved)
            }
            StatusCode::PRECONDITION_FAILED => Err(WatcherError::Changed {
                version: etag(&r).unwrap_or_default(),
            }),
            StatusCode::UNPROCESSABLE_ENTITY => {
                let problems = json::<Problems>(r)
                    .await
                    .map(|p| p.problems)
                    .unwrap_or_default();
                Err(WatcherError::Refused { problems })
            }
            s => Err(self.refusal(s)),
        }
    }
}

async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response, WatcherError> {
    // The library's error names the URL; it is dropped here, not shown.
    request.send().await.map_err(|_| WatcherError::Unreachable)
}

async fn json<T: serde::de::DeserializeOwned>(r: reqwest::Response) -> Result<T, WatcherError> {
    let status = r.status().as_u16();
    r.json()
        .await
        .map_err(|_| WatcherError::Unexpected { status })
}

/// The version an `ETag: "7"` names.
fn etag(r: &reqwest::Response) -> Option<u64> {
    let raw = r.headers().get(ETAG)?.to_str().ok()?.trim();
    raw.strip_prefix("W/")
        .unwrap_or(raw)
        .trim_matches('"')
        .parse()
        .ok()
}
