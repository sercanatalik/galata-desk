//! **The algos, as the Algos section reads them** (from galata-controlroom):
//! how each one stands, from its record and its runner's status together
//! ([`state`]), and the reading of galata-markets off the window's thread
//! ([`feed`]). What may be tuned is in [`crate::tuning`].

pub mod feed;
pub mod format;
pub mod lines;
pub mod state;
