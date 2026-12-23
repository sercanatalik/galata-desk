//! **Orders by hand, through galata-markets' execution routes.**
//!
//! The desk signs nothing and holds no key. An order is one request naming
//! the account by venue and alias; galata-markets checks it against this
//! login's limits and galata-exec signs it. Every order carries an id the
//! desk chose, and an id places once: sending the same request again after
//! a lost answer places nothing more.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{Client, MarketsError};

/// An order to place. Decimals are exact text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct NewOrder {
    /// The desk's own id for it: letters, digits, `-`, `_`, at most 64.
    pub client_order_id: String,
    pub ticker: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dex: Option<String>,
    /// `buy` or `sell`. Left out on a take-profit or stop-loss on a
    /// position: the closing side is used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<String>,
    /// `gtc`, `ioc` (fill at once or not at all) or `alo` (post only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time_in_force: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub reduce_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    /// `take_profit` or `stop_loss` on a position held; a limit order
    /// where left out.
    #[serde(rename = "type", skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger_price: Option<String>,
    /// Trigger prices a limit order carries, in force once it fills.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub take_profit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_loss: Option<String>,
}

/// What a placement, an amendment or a cancel answered: stored for
/// galata-exec, which is not yet the venue's word. Read the outcome by id.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Stored {
    #[serde(default)]
    pub cloid: Option<String>,
    /// `true` where the id was already used: nothing was placed again.
    #[serde(default)]
    pub repeat: bool,
    /// On a repeat: the first order's status.
    #[serde(default)]
    pub status: Option<String>,
}

/// What a cancel of every order answered.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CancelledAll {
    /// The take-profits and stop-losses left resting.
    #[serde(default)]
    pub protective_left: u64,
    #[serde(default)]
    pub protective_included: bool,
}

/// A versioned observation, separate from the legacy status.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ExecutionReport {
    pub version: u32,
    pub owner: String,
    pub lifecycle: String,
    pub mode: String,
    pub outage: String,
}

/// What became of an order.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Outcome {
    /// Absent on legacy servers, and where it is in a form this desk cannot
    /// read: the order's status is still read.
    #[serde(default, deserialize_with = "super::if_readable")]
    pub execution: Option<ExecutionReport>,
    pub client_order_id: String,
    #[serde(default)]
    pub cloid: Option<String>,
    /// `submitted`, `open`, `waiting` (a resting take-profit or stop-loss),
    /// `filled`, `cancelled`, `rejected`, `refused`, or the venue's own
    /// word.
    pub status: String,
    /// `limit`, `take_profit` or `stop_loss`.
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub order_id: Option<String>,
    #[serde(default)]
    pub coin: Option<String>,
    #[serde(default)]
    pub side: Option<String>,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub price: Option<String>,
    #[serde(default)]
    pub trigger_price: Option<String>,
    #[serde(default)]
    pub remaining: Option<String>,
    #[serde(default)]
    pub reduce_only: bool,
    #[serde(default)]
    pub filled: Option<String>,
    #[serde(default)]
    pub average_price: Option<String>,
    /// Who cancelled it: `venue`, or whoever galata-exec cancelled it for.
    #[serde(default)]
    pub cancelled_by: Option<String>,
    #[serde(default)]
    pub cancel_reason: Option<String>,
    /// `exec` or `venue`.
    #[serde(default)]
    pub refused_by: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub last_refusal: Option<Value>,
    #[serde(default)]
    pub updated_ms: Option<u64>,
}

/// One open order of the desk's own.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OpenOrder {
    #[serde(default)]
    pub client_order_id: Option<String>,
    pub cloid: String,
    #[serde(default)]
    pub order_id: Option<String>,
    pub coin: String,
    pub side: String,
    #[serde(default)]
    pub remaining: Option<String>,
    #[serde(default)]
    pub price: Option<String>,
    #[serde(default, rename = "type")]
    pub kind: Option<String>,
    #[serde(default)]
    pub trigger_price: Option<String>,
}

impl OpenOrder {
    /// Whether it is a take-profit or a stop-loss.
    pub fn protective(&self) -> bool {
        matches!(self.kind.as_deref(), Some("take_profit" | "stop_loss"))
    }
}

/// The desk's own open orders on one account.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OpenOrders {
    /// The time of the ledger's complete set they are read from.
    #[serde(default)]
    pub as_of_ms: Option<u64>,
    #[serde(default)]
    pub orders: Vec<OpenOrder>,
}

fn orders(venue: &str, alias: &str) -> String {
    format!("/v1/exec/{venue}/{alias}/orders")
}

impl Client {
    /// Place an order. Sent once here; the same request may be sent again
    /// under its id, which places one order.
    pub async fn place(
        &self,
        venue: &str,
        alias: &str,
        order: &NewOrder,
    ) -> Result<Stored, MarketsError> {
        let body = serde_json::to_value(order).expect("an order serialises");
        self.ask(reqwest::Method::POST, &orders(venue, alias), Some(body))
            .await
    }

    /// Change an order's price, size or both; a take-profit's or
    /// stop-loss's trigger price as `price`, in place.
    pub async fn amend(
        &self,
        venue: &str,
        alias: &str,
        client_order_id: &str,
        price: Option<&str>,
        size: Option<&str>,
    ) -> Result<Stored, MarketsError> {
        let mut body = serde_json::Map::new();
        if let Some(price) = price {
            body.insert("price".into(), price.into());
        }
        if let Some(size) = size {
            body.insert("size".into(), size.into());
        }
        self.ask(
            reqwest::Method::PATCH,
            &format!("{}/{client_order_id}", orders(venue, alias)),
            Some(Value::Object(body)),
        )
        .await
    }

    /// Cancel one order of the desk's own.
    pub async fn cancel(
        &self,
        venue: &str,
        alias: &str,
        client_order_id: &str,
    ) -> Result<Stored, MarketsError> {
        self.ask(
            reqwest::Method::DELETE,
            &format!("{}/{client_order_id}", orders(venue, alias)),
            None,
        )
        .await
    }

    /// Cancel every order of the desk's own on the account. Take-profits
    /// and stop-losses are left unless `protective` asks for them too.
    pub async fn cancel_all(
        &self,
        venue: &str,
        alias: &str,
        protective: bool,
    ) -> Result<CancelledAll, MarketsError> {
        let mut path = orders(venue, alias);
        if protective {
            path.push_str("?protective=true");
        }
        self.ask(reqwest::Method::DELETE, &path, None).await
    }

    /// What became of an order, by its id.
    pub async fn order(
        &self,
        venue: &str,
        alias: &str,
        client_order_id: &str,
    ) -> Result<Outcome, MarketsError> {
        self.get(&format!("{}/{client_order_id}", orders(venue, alias)))
            .await
    }

    /// The desk's own open orders on the account.
    pub async fn open_orders(&self, venue: &str, alias: &str) -> Result<OpenOrders, MarketsError> {
        self.get(&orders(venue, alias)).await
    }
}

#[test]
fn execution_report_is_optional_and_preserves_uncertainty() {
    let mut body = serde_json::json!({"client_order_id":"a","status":"unknown"});
    assert!(
        serde_json::from_value::<Outcome>(body.clone())
            .unwrap()
            .execution
            .is_none()
    );
    body["execution"] = serde_json::json!({"version":1,"owner":"desk","mode":"native","lifecycle":"unknown","outage":"reconcile_before_retry"});
    let r = serde_json::from_value::<Outcome>(body)
        .unwrap()
        .execution
        .unwrap();
    assert_eq!(
        (r.owner.as_str(), r.mode.as_str(), r.lifecycle.as_str()),
        ("desk", "native", "unknown")
    );
}

#[test]
fn an_unreadable_report_does_not_hide_the_order() {
    for execution in [
        serde_json::json!({"version": 2, "state": "filled"}),
        serde_json::json!("native"),
        Value::Null,
    ] {
        let out: Outcome = serde_json::from_value(serde_json::json!({
            "client_order_id": "a", "status": "filled", "execution": execution,
        }))
        .unwrap();
        assert_eq!(out.status, "filled");
        assert_eq!(out.execution, None);
    }
}

#[test]
fn shared_order_reports_preserve_legacy_status_and_guarantees() {
    let cases: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../../tests/order-reports.json")).unwrap();
    for case in cases {
        let out: Outcome = serde_json::from_value(case.clone()).unwrap();
        assert_eq!(out.status, case["status"]);
        assert_eq!(out.execution.is_some(), case.get("execution").is_some());
        if let Some(report) = out.execution {
            let expected = &case["execution"];
            assert_eq!(report.version, 1);
            assert_eq!(report.owner, expected["owner"]);
            assert_eq!(report.lifecycle, expected["lifecycle"]);
            assert_eq!(report.mode, expected["mode"]);
            assert_eq!(report.outage, expected["outage"]);
        }
    }
}
