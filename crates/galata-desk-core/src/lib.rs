//! Everything galata-desk does that needs no window: reading an account from
//! the venue, the portfolio's arithmetic, and the wallet connection bridge.
//!
//! This crate links no UI toolkit, so all of it is tested with `cargo test`.

pub mod algos;
pub mod api_key;
pub mod book;
pub mod book_funding;
pub mod book_history;
pub mod connect;
pub mod discovery;
pub mod drawdown;
pub mod feed;
pub mod format;
pub mod funding;
pub mod history;
pub mod leftovers;
pub mod market;
pub mod markets;
pub mod model;
pub mod network;
pub mod paper;
pub mod records;
pub mod risk;
pub mod secrets;
pub mod squawk;
#[cfg(feature = "stand-in")]
pub mod standin;
pub mod store;
pub mod tailscale;
pub mod trade;
pub mod tuning;
pub mod venue;
pub mod voice;
pub mod watcher;
pub use rust_decimal;
