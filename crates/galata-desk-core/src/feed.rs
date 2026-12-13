//! What the book's views show, as last read from galata-markets, section by
//! section: each with when it was read and why its latest read failed.

use std::time::SystemTime;

use crate::funding::FundingRates;
use crate::model::{Holdings, OrderRow};

/// One part of the screen: what was last fetched, when, and whether the most
/// recent attempt failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Section<T> {
    pub data: Option<T>,
    /// When `data` was fetched.
    pub fetched_at: Option<SystemTime>,
    /// Why the most recent attempt failed, in galata-markets' words; `None`
    /// after a success.
    pub error: Option<String>,
}

impl<T> Default for Section<T> {
    fn default() -> Self {
        Self {
            data: None,
            fetched_at: None,
            error: None,
        }
    }
}

impl<T> Section<T> {
    /// Nothing has arrived and nothing has failed: show placeholders.
    pub fn is_loading(&self) -> bool {
        self.data.is_none() && self.error.is_none()
    }

    /// Data is shown, but the latest attempt to renew it failed.
    pub fn is_stale(&self) -> bool {
        self.data.is_some() && self.error.is_some()
    }
}

/// Everything the book's views show, as last known.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Snapshot {
    pub holdings: Section<Holdings>,
    pub orders: Section<Vec<OrderRow>>,
    /// The current funding rate of every market on the dexes the book has
    /// positions on, and on the dexes of the markets it watches.
    pub rates: Section<FundingRates>,
    /// The book's fills across all markets.
    pub fills: Section<crate::market::fills::Fills>,
    /// A paper account's strategies (`add-strategy-attribution`).
    pub strategies: Section<crate::paper::Strategies>,
    /// The accounts the rows are of (`desk-data-source`); `None` for one
    /// paper account's.
    pub book: Option<crate::book::Book>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_section_is_loading_until_read_and_stale_after_a_failed_read() {
        let mut section: Section<u32> = Section::default();
        assert!(section.is_loading());
        section.data = Some(1);
        assert!(!section.is_loading() && !section.is_stale());
        section.error = Some("galata-markets did not answer.".into());
        assert!(section.is_stale());
    }
}
