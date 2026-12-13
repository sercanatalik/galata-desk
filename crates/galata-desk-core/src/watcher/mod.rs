//! galata-watcher, as the desk sees it through the environment: its
//! configuration and alert history, and a feed that keeps them current.
//!
//! The desk only reads and edits. Every alert is decided and sent by the
//! watcher itself. Nothing here touches the venue.

mod client;
mod feed;
mod types;

pub use self::client::{Client, WatcherError};
pub use self::feed::{ALERTS_KEPT, ConfigState, EVERY, Problem, WatcherFeed, WatcherSnapshot};

pub use self::types::{
    Accounts, AlertRow, Direction, Health, Level, LevelState, LimitsRead, ListedAccount, Network,
    WatchedAccount, WatcherConfig,
};
