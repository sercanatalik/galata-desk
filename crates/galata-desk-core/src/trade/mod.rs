//! An order by hand, as the desk checks it before galata-markets does.
//! Nothing here signs or reaches a venue: an order is sent to the open
//! environment's galata-markets, and galata-exec signs it.
//!
//! - [`assets`] is a market's size step, as an order is checked against it.
//! - [`rules`] checks a typed price and size against the market's rules.
//! - [`client_id`] is the id each order is sent under.

pub mod assets;
pub mod client_id;
pub mod rules;

pub use client_id::ClientId;
pub use rules::Pricing;
