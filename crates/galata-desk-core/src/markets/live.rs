//! **galata-markets' live streams**, as server-sent events.
//!
//! Each event's id is its position in the stream it came from. A reader
//! that opens again names the last id it read and resumes after it: nothing
//! missed, nothing repeated. A position galata-markets no longer holds is
//! [`MarketsError::Gone`]: the rest is read from history.
//!
//! A stream belongs to the environment that opened it. Dropping a [`Live`]
//! closes its connection.

use std::time::Duration;

use reqwest::header::ACCEPT;
use serde_json::Value;

use super::{Client, MarketsError, refusal};

/// How long a stream may say nothing before it is taken as ended.
pub const QUIET: Duration = Duration::from_secs(60);

/// One event of a stream.
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    /// Its position in the stream; `None` on an event that carries none.
    pub id: Option<u64>,
    /// `message` where the stream names none: `snapshot`, `add`, `bar`,
    /// `fill`, `declaration`.
    pub event: String,
    /// Its data: JSON as sent, or the text where it is not JSON.
    pub data: Value,
}

/// An open stream.
#[derive(Debug)]
pub struct Live {
    answer: reqwest::Response,
    unread: Vec<u8>,
    last: Option<u64>,
}

impl Live {
    /// The next event; `None` once galata-markets ended the stream, as it
    /// does to a reader that fell behind. Open again after [`Live::last`].
    pub async fn next(&mut self) -> Result<Option<Event>, MarketsError> {
        loop {
            while let Some(block) = self.take_block() {
                if let Some(event) = parse(&block) {
                    if event.id.is_some() {
                        self.last = event.id;
                    }
                    return Ok(Some(event));
                }
            }
            match self.answer.chunk().await {
                Ok(Some(bytes)) => self.unread.extend_from_slice(&bytes),
                Ok(None) => return Ok(None),
                // The library's error names the URL; it is dropped here.
                Err(_) => return Err(MarketsError::Unreachable),
            }
        }
    }

    /// The position of the last event read: where to resume.
    pub fn last(&self) -> Option<u64> {
        self.last
    }

    /// One whole event's lines, where the unread bytes hold one.
    fn take_block(&mut self) -> Option<String> {
        let end = |sep: &[u8]| {
            self.unread
                .windows(sep.len())
                .position(|w| w == sep)
                .map(|at| (at, sep.len()))
        };
        let (at, len) = match (end(b"\n\n"), end(b"\r\n\r\n")) {
            (Some(a), Some(b)) => {
                if a.0 <= b.0 {
                    a
                } else {
                    b
                }
            }
            (a, b) => a.or(b)?,
        };
        let block = String::from_utf8_lossy(&self.unread[..at]).into_owned();
        self.unread.drain(..at + len);
        Some(block)
    }
}

/// One block of lines as an event; `None` for a comment alone.
fn parse(block: &str) -> Option<Event> {
    let (mut id, mut event, mut data) = (None, None, Vec::new());
    for line in block.lines() {
        let Some((field, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "id" => id = value.parse().ok(),
            "event" => event = Some(value.to_string()),
            "data" => data.push(value),
            // A comment (an empty field name) and anything unknown.
            _ => {}
        }
    }
    if data.is_empty() && event.is_none() && id.is_none() {
        return None;
    }
    let text = data.join("\n");
    Some(Event {
        id,
        event: event.unwrap_or_else(|| "message".into()),
        data: serde_json::from_str(&text).unwrap_or(Value::String(text)),
    })
}

impl Client {
    /// Opens the stream at `path`, after the position `after` where one is
    /// named.
    pub(crate) async fn open(&self, path: &str, after: Option<u64>) -> Result<Live, MarketsError> {
        let mut request = self
            .streams
            .get(self.url.route(path))
            .header(ACCEPT, "text/event-stream");
        if let Some(after) = after {
            request = request.header("Last-Event-ID", after.to_string());
        }
        let answer = request
            .send()
            .await
            .map_err(|_| MarketsError::Unreachable)?;
        let status = answer.status();
        if !status.is_success() {
            let said = answer
                .json::<Value>()
                .await
                .ok()
                .and_then(|v| v["error"].as_str().map(str::to_string));
            return Err(refusal(status, said));
        }
        Ok(Live {
            answer,
            unread: Vec::new(),
            last: after,
        })
    }

    /// `GET /v1/accounts/live`: the accounts' state, orders and fills as the
    /// ledger reads them. Each account is `(venue, alias)`; no `kinds` is
    /// every kind.
    pub async fn account_live(
        &self,
        accounts: &[(String, String)],
        kinds: &[&str],
        after: Option<u64>,
    ) -> Result<Live, MarketsError> {
        let accounts: Vec<String> = accounts.iter().map(|(v, a)| format!("{v}/{a}")).collect();
        let mut path = format!("/v1/accounts/live?accounts={}", accounts.join(","));
        if !kinds.is_empty() {
            path.push_str(&format!("&kinds={}", kinds.join(",")));
        }
        self.open(&path, after).await
    }

    /// `GET /v1/live`: one venue's market events for up to 50 tickers; with
    /// a `period`, candles as forming bars.
    pub async fn market_live(
        &self,
        venue: &str,
        tickers: &[String],
        kinds: &[&str],
        period: Option<&str>,
        after: Option<u64>,
    ) -> Result<Live, MarketsError> {
        let mut path = format!("/v1/live?venue={venue}&tickers={}", tickers.join(","));
        if !kinds.is_empty() {
            path.push_str(&format!("&kinds={}", kinds.join(",")));
        }
        if let Some(period) = period {
            path.push_str(&format!("&period={period}"));
        }
        self.open(&path, after).await
    }

    /// `GET /v1/risk/live`: the book's every measurement and limit change.
    pub async fn risk_live(&self, after: Option<u64>) -> Result<Live, MarketsError> {
        self.open("/v1/risk/live", after).await
    }

    /// `GET /v1/watchlist/live`: the list as `snapshot`, then each `add`
    /// and `remove`.
    pub async fn watchlist_live(&self) -> Result<Live, MarketsError> {
        self.open("/v1/watchlist/live", None).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_event_is_its_id_its_name_and_its_data() {
        let e = parse("id: 42\nevent: bar\ndata: {\"open\":\"1\"}").unwrap();
        assert_eq!(e.id, Some(42));
        assert_eq!(e.event, "bar");
        assert_eq!(e.data, json!({"open": "1"}));
        // No name is `message`; data over several lines is joined.
        let e = parse("data: [1,\ndata: 2]").unwrap();
        assert_eq!((e.id, e.event.as_str()), (None, "message"));
        assert_eq!(e.data, json!([1, 2]));
        // Text that is not JSON is kept as text; no space after the colon.
        assert_eq!(parse("data:behind").unwrap().data, json!("behind"));
    }

    #[test]
    fn a_comment_alone_is_no_event() {
        assert_eq!(parse(": keep-alive"), None);
        assert_eq!(parse(""), None);
    }
}
