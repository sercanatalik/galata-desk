//! What the app keeps between launches: the environment chosen last, the
//! watchlist and workspace, and its settings. Never a key, a token or an
//! address. The files the desk kept for a wallet are known by name only so
//! the first start can remove them (`leftovers`).

use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::market::MarketId;
use crate::market::watchlist::Watchlist;
use crate::squawk::{Kept, Topic};

/// The connected wallet's address, as the desk that connected one kept it.
const ACCOUNT_FILE: &str = "account.json";
/// Which galata account that wallet was linked to.
const LINK_FILE: &str = "galata-link.json";
const WATCHLIST_FILE: &str = "watchlist.json";
const SETTINGS_FILE: &str = "settings.json";
const ENVIRONMENT_FILE: &str = "environment.json";
const TICKET_ACCOUNTS_FILE: &str = "ticket-accounts.json";
const WORKSPACE_FILE: &str = "workspace.json";
/// When this machine's watchlist was copied to the shared one: once, ever.
const SHARED_FILE: &str = "shared-watchlist.json";

/// The version of `workspace.json` this build writes and reads.
pub const WORKSPACE_VERSION: u32 = 1;

/// A market as saved: by dex and ticker, as the watchlist file has it, and
/// its venue where it is not Hyperliquid — an option's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedMarket {
    pub dex: String,
    pub ticker: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub venue: Option<String>,
}

impl From<&MarketId> for SavedMarket {
    fn from(market: &MarketId) -> Self {
        Self {
            dex: market.dex().to_string(),
            ticker: market.ticker().to_string(),
            venue: market.is_option().then(|| market.venue().to_string()),
        }
    }
}

impl From<&SavedMarket> for MarketId {
    fn from(saved: &SavedMarket) -> Self {
        match saved.venue.as_deref() {
            Some(crate::market::OPTIONS_VENUE) => MarketId::option(&saved.ticker),
            _ => MarketId::from_parts(&saved.dex, &saved.ticker),
        }
    }
}

/// When this machine's watchlist was copied to the shared one.
#[derive(Serialize, Deserialize)]
struct SharedRecord {
    copied_at_ms: u64,
}

/// The Markets workspace on disk: the layout in use, and the layouts the
/// user saved by name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub version: u32,
    pub current: WorkspaceLayout,
    #[serde(default)]
    pub saved: Vec<NamedLayout>,
}

/// One layout: the dock's own saved state, which this crate keeps as it was
/// given, and each link channel's market.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceLayout {
    pub dock: serde_json::Value,
    #[serde(default)]
    pub channels: [Option<SavedMarket>; 3],
    #[serde(default)]
    pub locked: bool,
}

/// A layout the user saved under a name.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NamedLayout {
    pub name: String,
    pub dock: serde_json::Value,
    #[serde(default)]
    pub channels: [Option<SavedMarket>; 3],
}

/// What reading `workspace.json` came to.
#[derive(Debug, Clone, PartialEq)]
pub enum WorkspaceFile {
    /// There is none: the workspace has never been saved.
    Missing,
    /// There is one, but it cannot be read, or another version wrote it.
    Unreadable,
    Read(Box<WorkspaceRecord>),
}

/// **A galata account**, as galata-markets names it: a venue and an alias.
/// It names no address, and galata-markets is never told one.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GalataAccount {
    pub venue: String,
    pub alias: String,
}

impl GalataAccount {
    /// `venue/alias`, as the desk shows it.
    pub fn label(&self) -> String {
        format!("{}/{}", self.venue, self.alias)
    }
}

/// The watchlist on disk: tickers and dex names, in order, and nothing else.
#[derive(Serialize, Deserialize)]
struct WatchlistRecord {
    v: u32,
    markets: Vec<WatchedMarket>,
    /// The market the panel shows. Absent in files written before there was a
    /// panel, which read as "the first market".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selected: Option<WatchedMarket>,
}

#[derive(Serialize, Deserialize)]
struct WatchedMarket {
    dex: String,
    ticker: String,
    /// An option's venue; absent for a Hyperliquid perpetual, as every file
    /// before options had it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    venue: Option<String>,
}

impl WatchedMarket {
    fn of(m: &MarketId) -> WatchedMarket {
        WatchedMarket {
            dex: m.dex().to_string(),
            ticker: m.ticker().to_string(),
            venue: m.is_option().then(|| m.venue().to_string()),
        }
    }

    fn market(&self) -> MarketId {
        match self.venue.as_deref() {
            Some(crate::market::OPTIONS_VENUE) => MarketId::option(&self.ticker),
            _ => MarketId::from_parts(&self.dex, &self.ticker),
        }
    }
}

/// What the user has chosen in settings. No secret is ever part of it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Settings {
    /// The order ticket's Quick buttons.
    pub quick_sizes: QuickSizes,
    /// Where Squawk left off: its switches, its volume and the last entry
    /// it handled.
    pub squawk: Kept,
    /// The last entry Squawk handled in each environment, by the name the
    /// environment states. Each voice service numbers its own entries, so
    /// one environment's number says nothing of another's.
    pub squawk_last: std::collections::BTreeMap<String, u64>,
    /// The topics switched off in each environment (`redesign-desk-watcher`
    /// D4); an environment not listed starts from [`Settings::squawk`]'s.
    pub squawk_off: std::collections::BTreeMap<String, Vec<Topic>>,
    /// What the desk kept before it read everything through an environment
    /// has been removed, and said so once ([`crate::leftovers`]).
    pub leftovers_cleaned: bool,
}

/// The order ticket's quick sizes: one to four whole US dollar amounts, each
/// at least the venue's $10 minimum, no two alike, smallest first. Only
/// [`QuickSizes::check`] and [`QuickSizes::from_amounts`] make one, so a list
/// that breaks a rule never reaches the ticket or the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickSizes(Vec<u64>);

/// Why a quick size field is not usable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickSizeRule {
    /// Not a whole number of dollars.
    NotWhole,
    /// Under the venue's $10 minimum.
    BelowMinimum,
    /// The same amount as another field. Every field holding it says so.
    Duplicate,
}

impl QuickSizeRule {
    /// What the field says under it.
    pub fn message(self) -> &'static str {
        match self {
            Self::NotWhole => "Whole dollars only.",
            Self::BelowMinimum => "At least $10.",
            Self::Duplicate => "Already listed.",
        }
    }
}

impl QuickSizes {
    /// The venue's smallest order value, in dollars.
    pub const MINIMUM: u64 = 10;
    /// The most quick sizes the ticket shows.
    pub const MOST: usize = 4;
    /// The amounts a first launch starts with.
    pub const DEFAULT: [u64; 3] = [5_000, 10_000, 25_000];

    /// Check the Settings fields, in their order. On success, the list sorted
    /// ascending; otherwise one result per field, in the fields' order, with
    /// the rule each field breaks. A list of no fields or more than
    /// [`Self::MOST`] fails with no field to blame.
    pub fn check(texts: &[&str]) -> Result<Self, Vec<Option<QuickSizeRule>>> {
        let parsed: Vec<Option<u64>> = texts.iter().map(|t| whole_dollars(t)).collect();
        let results: Vec<Result<u64, QuickSizeRule>> = parsed
            .iter()
            .map(|amount| {
                let amount = amount.ok_or(QuickSizeRule::NotWhole)?;
                if amount < Self::MINIMUM {
                    return Err(QuickSizeRule::BelowMinimum);
                }
                if parsed.iter().filter(|a| **a == Some(amount)).count() > 1 {
                    return Err(QuickSizeRule::Duplicate);
                }
                Ok(amount)
            })
            .collect();
        let count_ok = (1..=Self::MOST).contains(&texts.len());
        if count_ok && results.iter().all(Result::is_ok) {
            let mut amounts: Vec<u64> = results.into_iter().flatten().collect();
            amounts.sort_unstable();
            Ok(Self(amounts))
        } else {
            Err(results.into_iter().map(Result::err).collect())
        }
    }

    /// A list from stored amounts, when it keeps every rule.
    pub fn from_amounts(amounts: &[u64]) -> Option<Self> {
        let texts: Vec<String> = amounts.iter().map(u64::to_string).collect();
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        Self::check(&texts).ok()
    }

    /// The amounts in whole dollars, smallest first.
    pub fn amounts(&self) -> &[u64] {
        &self.0
    }

    /// A button's label for `amount`: `$500`, `$5k`, `$2.5k`, and in full
    /// (`$1,250`) when thousands would round it.
    pub fn label(amount: u64) -> String {
        if amount < 1_000 {
            format!("${amount}")
        } else if amount.is_multiple_of(1_000) {
            format!("${}k", amount / 1_000)
        } else if amount.is_multiple_of(100) {
            format!("${}.{}k", amount / 1_000, (amount % 1_000) / 100)
        } else {
            let digits = amount.to_string();
            let mut out = String::new();
            for (i, c) in digits.chars().enumerate() {
                if i > 0 && (digits.len() - i).is_multiple_of(3) {
                    out.push(',');
                }
                out.push(c);
            }
            format!("${out}")
        }
    }
}

impl Default for QuickSizes {
    fn default() -> Self {
        Self(Self::DEFAULT.to_vec())
    }
}

/// A field's text as whole dollars: digits, with an optional leading `$`
/// and thousands commas.
fn whole_dollars(text: &str) -> Option<u64> {
    let text = text.trim();
    let text = text.strip_prefix('$').unwrap_or(text).replace(',', "");
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

#[derive(Serialize, Deserialize)]
/// The settings file. A file the desk wrote while it connected a wallet
/// also holds that wallet's network, mainnet switch and addresses: they are
/// not read (`leftovers` removes them once).
struct SettingsRecord {
    v: u32,
    /// Absent in files written before quick sizes existed: the default. A
    /// value that is not a list of whole amounts is dropped on its own, so it
    /// never costs the rest.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "amounts_or_none"
    )]
    quick_sizes: Option<Vec<u64>>,
    /// Absent until Squawk is changed from how it starts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    squawk: Option<SquawkRecord>,
    /// Absent until the leftovers are cleaned.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    leftovers_cleaned: bool,
}

/// Squawk's part of the file: switches, volume and a number.
#[derive(Serialize, Deserialize)]
struct SquawkRecord {
    /// The topics switched off, by name.
    #[serde(default)]
    off: Vec<String>,
    #[serde(default = "full_volume")]
    volume: u8,
    #[serde(default)]
    last_entry: u64,
    /// The last entry handled, by environment.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    last: std::collections::BTreeMap<String, u64>,
    /// The topics switched off, by environment, by name.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    off_by: std::collections::BTreeMap<String, Vec<String>>,
}

fn topics_named(names: &[String]) -> Vec<Topic> {
    Topic::ALL
        .into_iter()
        .filter(|t| names.iter().any(|name| name == t.name()))
        .collect()
}

fn full_volume() -> u8 {
    100
}

fn amounts_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<u64>>, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(value).ok())
}

/// The app's directory on disk.
#[derive(Debug, Clone)]
pub struct Store {
    dir: PathBuf,
}

impl Store {
    /// `~/Library/Application Support/galata-desk` on macOS.
    pub fn default_location() -> Option<Self> {
        dirs::data_dir().map(|dir| Self::at(dir.join("galata-desk")))
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Forget the account, and its link to a galata account. Forgetting what
    /// was never remembered is not an error.
    pub fn forget(&self) -> std::io::Result<()> {
        self.unlink()?;
        match std::fs::remove_file(self.dir.join(ACCOUNT_FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// Whether a wallet's account or its link to a galata account is
    /// remembered here, readable or not.
    pub fn holds_a_wallet(&self) -> bool {
        self.dir.join(ACCOUNT_FILE).exists() || self.dir.join(LINK_FILE).exists()
    }

    /// The names of the wallet's fields an old settings file holds:
    /// `network`, `mainnet_trading`, `watcher_url`, `markets_url`.
    pub fn wallet_settings_held(&self) -> Vec<&'static str> {
        let Some(record) = std::fs::read_to_string(self.dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        else {
            return Vec::new();
        };
        ["network", "mainnet_trading", "watcher_url", "markets_url"]
            .into_iter()
            .filter(|key| record.get(*key).is_some())
            .collect()
    }

    /// Remove the link. Removing none is not an error.
    pub fn unlink(&self) -> std::io::Result<()> {
        match std::fs::remove_file(self.dir.join(LINK_FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }

    /// The remembered watchlist. `None` when none was ever saved or the file
    /// cannot be read: the caller starts from the default. An empty list is a
    /// remembered choice, and comes back as an empty list.
    pub fn watchlist(&self) -> Option<Watchlist> {
        let text = std::fs::read_to_string(self.dir.join(WATCHLIST_FILE)).ok()?;
        let record: WatchlistRecord = serde_json::from_str(&text).ok()?;
        let id = WatchedMarket::market;
        (record.v == 1).then(|| {
            Watchlist::with_selection(
                record.markets.iter().map(id),
                record.selected.as_ref().map(id),
            )
        })
    }

    /// The saved workspace, if there is one this build can read.
    pub fn workspace(&self) -> WorkspaceFile {
        let text = match std::fs::read_to_string(self.dir.join(WORKSPACE_FILE)) {
            Ok(text) => text,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return WorkspaceFile::Missing,
            Err(_) => return WorkspaceFile::Unreadable,
        };
        match serde_json::from_str::<WorkspaceRecord>(&text) {
            Ok(record) if record.version == WORKSPACE_VERSION => {
                WorkspaceFile::Read(Box::new(record))
            }
            _ => WorkspaceFile::Unreadable,
        }
    }

    /// Remember the workspace, replacing the file whole.
    pub fn save_workspace(&self, record: &WorkspaceRecord) -> std::io::Result<()> {
        let text = serde_json::to_string_pretty(record).expect("the record serialises");
        self.write_whole(WORKSPACE_FILE, &text)
    }

    /// Whether this machine's watchlist was copied to the shared one
    /// (`market-watchlist`): once, ever.
    pub fn shared_copied(&self) -> bool {
        std::fs::read_to_string(self.dir.join(SHARED_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<SharedRecord>(&text).ok())
            .is_some()
    }

    /// Remember that it was, at `at_ms`.
    pub fn mark_shared_copied(&self, at_ms: u64) -> std::io::Result<()> {
        let text = serde_json::to_string(&SharedRecord {
            copied_at_ms: at_ms,
        })
        .expect("the record serialises");
        self.write_whole(SHARED_FILE, &text)
    }

    /// Remember the watchlist and its order. With the shared watchlist this
    /// is the last one received, shown while galata-markets cannot be
    /// reached, and the selection.
    pub fn save_watchlist(&self, watchlist: &Watchlist) -> std::io::Result<()> {
        let watched = WatchedMarket::of;
        let record = WatchlistRecord {
            v: 1,
            markets: watchlist.markets().iter().map(watched).collect(),
            selected: watchlist.selected().map(watched),
        };
        let text = serde_json::to_string_pretty(&record).expect("the record serialises");
        self.write_whole(WATCHLIST_FILE, &text)
    }

    /// The app's settings. A missing or unreadable file gives the defaults:
    /// the main network.
    pub fn settings(&self) -> Settings {
        std::fs::read_to_string(self.dir.join(SETTINGS_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<SettingsRecord>(&text).ok())
            .filter(|record| record.v == 1)
            .map(|record| Settings {
                // A missing list, or one that breaks a rule, is the default.
                quick_sizes: record
                    .quick_sizes
                    .as_deref()
                    .and_then(QuickSizes::from_amounts)
                    .unwrap_or_default(),
                squawk_last: record
                    .squawk
                    .as_ref()
                    .map(|kept| kept.last.clone())
                    .unwrap_or_default(),
                squawk_off: record
                    .squawk
                    .as_ref()
                    .map(|kept| {
                        kept.off_by
                            .iter()
                            .map(|(env, names)| (env.clone(), topics_named(names)))
                            .collect()
                    })
                    .unwrap_or_default(),
                squawk: record.squawk.map_or_else(Kept::default, |kept| Kept {
                    off: Topic::ALL
                        .into_iter()
                        .filter(|t| kept.off.iter().any(|name| name == t.name()))
                        .collect(),
                    volume: kept.volume.min(100),
                    last_entry: kept.last_entry,
                }),
                leftovers_cleaned: record.leftovers_cleaned,
            })
            .unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &Settings) -> std::io::Result<()> {
        let record = SettingsRecord {
            v: 1,
            quick_sizes: Some(settings.quick_sizes.amounts().to_vec()),
            squawk: (settings.squawk != Kept::default()
                || !settings.squawk_last.is_empty()
                || !settings.squawk_off.is_empty())
            .then(|| SquawkRecord {
                off_by: settings
                    .squawk_off
                    .iter()
                    .map(|(env, off)| {
                        (
                            env.clone(),
                            off.iter().map(|t| t.name().to_string()).collect(),
                        )
                    })
                    .collect(),
                last: settings.squawk_last.clone(),
                off: settings
                    .squawk
                    .off
                    .iter()
                    .map(|t| t.name().to_string())
                    .collect(),
                volume: settings.squawk.volume,
                last_entry: settings.squawk.last_entry,
            }),
            leftovers_cleaned: settings.leftovers_cleaned,
        };
        let text = serde_json::to_string_pretty(&record).expect("the record serialises");
        self.write_whole(SETTINGS_FILE, &text)
    }

    /// The environment chosen last, by the name it states of itself. Never
    /// an address: where it answers is found again on the tailnet each time.
    pub fn last_environment(&self) -> Option<String> {
        let text = std::fs::read_to_string(self.dir.join(ENVIRONMENT_FILE)).ok()?;
        let record: serde_json::Value = serde_json::from_str(&text).ok()?;
        record["name"]
            .as_str()
            .filter(|name| !name.is_empty())
            .map(str::to_string)
    }

    /// Remember the environment chosen, to offer it first at the next start.
    pub fn remember_environment(&self, name: &str) -> std::io::Result<()> {
        let record = serde_json::json!({ "v": 1, "name": name });
        let text = serde_json::to_string_pretty(&record).expect("the record serialises");
        self.write_whole(ENVIRONMENT_FILE, &text)
    }

    /// The account the order ticket last traded `venue` from, by its alias.
    pub fn ticket_account(&self, venue: &str) -> Option<String> {
        self.ticket_accounts()
            .get(venue)
            .and_then(|alias| alias.as_str())
            .filter(|alias| !alias.is_empty())
            .map(str::to_string)
    }

    /// Remember the account the ticket trades `venue` from; the other
    /// venues' are kept.
    pub fn remember_ticket_account(&self, venue: &str, alias: &str) -> std::io::Result<()> {
        let mut by_venue = self.ticket_accounts();
        by_venue.insert(venue.to_string(), alias.into());
        let record = serde_json::json!({ "v": 1, "by_venue": by_venue });
        let text = serde_json::to_string_pretty(&record).expect("the record serialises");
        self.write_whole(TICKET_ACCOUNTS_FILE, &text)
    }

    fn ticket_accounts(&self) -> serde_json::Map<String, serde_json::Value> {
        std::fs::read_to_string(self.dir.join(TICKET_ACCOUNTS_FILE))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|record| record["by_venue"].as_object().cloned())
            .unwrap_or_default()
    }

    /// Write a file under another name and rename it into place, readable by
    /// its owner only, so a reader never sees half of it.
    fn write_whole(&self, name: &str, text: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        let tmp = self.dir.join(format!("{name}.tmp"));
        {
            let mut options = std::fs::OpenOptions::new();
            options.write(true).create(true).truncate(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options.open(&tmp)?;
            file.write_all(text.as_bytes())?;
            file.sync_all()?;
        }
        std::fs::rename(&tmp, self.dir.join(name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_environment_last_chosen_is_remembered_by_its_name_alone() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        assert_eq!(store.last_environment(), None);
        store.remember_environment("development").unwrap();
        assert_eq!(store.last_environment().as_deref(), Some("development"));
        store.remember_environment("production").unwrap();
        assert_eq!(
            Store::at(dir.path()).last_environment().as_deref(),
            Some("production")
        );
        // The file holds the name and nothing that says where it answers.
        let text = std::fs::read_to_string(dir.path().join(ENVIRONMENT_FILE)).unwrap();
        for part in ["http", "ts.net", "8445", "127.0.0.1"] {
            assert!(!text.contains(part), "{text}");
        }
        // A file that is not one is no choice.
        std::fs::write(dir.path().join(ENVIRONMENT_FILE), "not json").unwrap();
        assert_eq!(store.last_environment(), None);
    }

    #[test]
    fn the_tickets_account_is_remembered_for_each_venue_apart() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        assert_eq!(store.ticket_account("venue-a"), None);
        store.remember_ticket_account("venue-a", "acct_s2").unwrap();
        store.remember_ticket_account("venue-b", "acct").unwrap();
        let again = Store::at(dir.path());
        assert_eq!(again.ticket_account("venue-a").as_deref(), Some("acct_s2"));
        assert_eq!(again.ticket_account("venue-b").as_deref(), Some("acct"));
        store.remember_ticket_account("venue-a", "acct").unwrap();
        assert_eq!(again.ticket_account("venue-a").as_deref(), Some("acct"));
        assert_eq!(again.ticket_account("venue-b").as_deref(), Some("acct"));
        std::fs::write(dir.path().join(TICKET_ACCOUNTS_FILE), "not json").unwrap();
        assert_eq!(store.ticket_account("venue-a"), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_record_is_readable_by_its_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        store.save_settings(&Settings::default()).unwrap();
        let mode = std::fs::metadata(dir.path().join(SETTINGS_FILE))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        // No temporary file is left behind.
        assert!(!dir.path().join(format!("{SETTINGS_FILE}.tmp")).exists());
    }

    #[test]
    fn what_a_wallet_left_is_found_and_forgotten() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        assert!(!store.holds_a_wallet());
        std::fs::write(dir.path().join(ACCOUNT_FILE), "{}").unwrap();
        std::fs::write(dir.path().join(LINK_FILE), "{}").unwrap();
        assert!(store.holds_a_wallet());
        store.forget().unwrap();
        assert!(!store.holds_a_wallet());
        // Forgetting what is not there is not an error.
        store.forget().unwrap();
    }

    fn watchlist(coins: &[&str]) -> Watchlist {
        Watchlist::from_markets(coins.iter().map(|c| MarketId::new(*c)))
    }

    fn workspace() -> WorkspaceRecord {
        let nvda = SavedMarket::from(&MarketId::new("xyz:NVDA"));
        WorkspaceRecord {
            version: WORKSPACE_VERSION,
            current: WorkspaceLayout {
                dock: serde_json::json!({"version": 1, "center": {"panel_name": "StackPanel"}}),
                channels: [Some(nvda.clone()), None, None],
                locked: true,
            },
            saved: vec![NamedLayout {
                name: "Macro watch".into(),
                dock: serde_json::json!({"version": 1}),
                channels: [None, Some(nvda), None],
            }],
        }
    }

    #[test]
    fn a_workspace_comes_back_as_it_was_saved() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        store.save_workspace(&workspace()).unwrap();
        assert_eq!(
            store.workspace(),
            WorkspaceFile::Read(Box::new(workspace()))
        );
        // Markets are written by dex and ticker.
        let text = std::fs::read_to_string(dir.path().join(WORKSPACE_FILE)).unwrap();
        assert!(text.contains(r#""dex": "xyz""#) && text.contains(r#""ticker": "NVDA""#));
    }

    #[test]
    fn with_no_workspace_file_there_is_none() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(Store::at(dir.path()).workspace(), WorkspaceFile::Missing);
    }

    #[test]
    fn a_broken_or_foreign_workspace_file_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        std::fs::write(dir.path().join(WORKSPACE_FILE), "{ not json").unwrap();
        assert_eq!(store.workspace(), WorkspaceFile::Unreadable);
        let mut later = serde_json::to_value(workspace()).unwrap();
        later["version"] = serde_json::json!(WORKSPACE_VERSION + 1);
        std::fs::write(dir.path().join(WORKSPACE_FILE), later.to_string()).unwrap();
        assert_eq!(store.workspace(), WorkspaceFile::Unreadable);
    }

    #[test]
    fn a_watchlist_is_remembered_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        assert_eq!(store.watchlist(), None);
        let list = watchlist(&["ETH", "xyz:NVDA", "BTC"]);
        store.save_watchlist(&list).unwrap();
        assert_eq!(store.watchlist(), Some(list));
    }

    #[test]
    fn an_emptied_watchlist_is_remembered_as_empty() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        store.save_watchlist(&Watchlist::default()).unwrap();
        // Empty, not absent: the default must not come back.
        assert_eq!(store.watchlist(), Some(Watchlist::default()));
    }

    #[test]
    fn an_option_is_remembered_as_one_and_the_copy_is_remembered_once() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let put = MarketId::option("BTC-20261225-60000-P");
        let list = Watchlist::from_markets([MarketId::new("BTC"), put.clone()]);
        store.save_watchlist(&list).unwrap();
        assert_eq!(store.watchlist().unwrap().markets(), list.markets());
        assert!(!store.shared_copied());
        store.mark_shared_copied(5).unwrap();
        assert!(store.shared_copied());
        let saved = SavedMarket::from(&put);
        assert_eq!(MarketId::from(&saved), put);
    }

    #[test]
    fn the_watchlist_file_holds_tickers_and_dex_names_only() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        store.save_watchlist(&watchlist(&["xyz:NVDA"])).unwrap();
        let text = std::fs::read_to_string(dir.path().join(WATCHLIST_FILE)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            value,
            serde_json::json!({
                "v": 1,
                "markets": [{ "dex": "xyz", "ticker": "NVDA" }],
                "selected": { "dex": "xyz", "ticker": "NVDA" },
            })
        );
    }

    #[test]
    fn unreadable_settings_fall_back_to_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        for bad in ["", "not json", r#"{"v":2,"quick_sizes":[2000]}"#] {
            std::fs::write(dir.path().join(SETTINGS_FILE), bad).unwrap();
            assert_eq!(store.settings(), Settings::default(), "{bad:?}");
        }
    }

    #[test]
    fn a_file_the_wallet_desk_wrote_reads_without_its_wallet_fields() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"{"v":1,"network":"testnet","mainnet_trading":true,"quick_sizes":[2000],
                "watcher_url":"http://127.0.0.1:8790","markets_url":"http://100.64.0.7:8780"}"#,
        )
        .unwrap();
        assert_eq!(store.settings().quick_sizes.amounts(), [2_000]);
        assert_eq!(
            store.wallet_settings_held(),
            ["network", "mainnet_trading", "watcher_url", "markets_url"]
        );
        store.save_settings(&store.settings()).unwrap();
        assert!(store.wallet_settings_held().is_empty());
    }

    #[test]
    fn the_selection_is_remembered_with_the_watchlist() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let mut list = watchlist(&["ETH", "xyz:NVDA", "xyz:SILVER"]);
        list.select(&MarketId::new("xyz:SILVER"));
        store.save_watchlist(&list).unwrap();
        let read = store.watchlist().unwrap();
        assert_eq!(read.selected(), Some(&MarketId::new("xyz:SILVER")));
        assert_eq!(read, list);
    }

    #[test]
    fn a_watchlist_stored_before_selections_existed_selects_its_first_market() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        std::fs::write(
            dir.path().join(WATCHLIST_FILE),
            r#"{"v":1,"markets":[{"dex":"","ticker":"ETH"},{"dex":"xyz","ticker":"NVDA"}]}"#,
        )
        .unwrap();
        let read = store.watchlist().unwrap();
        assert_eq!(read.markets().len(), 2);
        assert_eq!(read.selected(), Some(&MarketId::new("ETH")));
    }

    #[test]
    fn a_stored_selection_that_is_not_watched_gives_way_to_the_first_market() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        std::fs::write(
            dir.path().join(WATCHLIST_FILE),
            r#"{"v":1,"markets":[{"dex":"","ticker":"ETH"}],"selected":{"dex":"","ticker":"DOGE"}}"#,
        )
        .unwrap();
        assert_eq!(
            store.watchlist().unwrap().selected(),
            Some(&MarketId::new("ETH"))
        );
    }

    #[test]
    fn an_empty_watchlist_stores_no_selection() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        store.save_watchlist(&Watchlist::default()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(WATCHLIST_FILE)).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value, serde_json::json!({ "v": 1, "markets": [] }));
    }

    #[test]
    fn an_unreadable_watchlist_is_no_watchlist() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        for bad in [
            "",
            "not json",
            r#"{"v":2,"markets":[]}"#,
            r#"{"markets":[]}"#,
        ] {
            std::fs::write(dir.path().join(WATCHLIST_FILE), bad).unwrap();
            assert_eq!(store.watchlist(), None, "{bad:?}");
        }
    }

    fn checked(texts: &[&str]) -> Result<Vec<u64>, Vec<Option<QuickSizeRule>>> {
        QuickSizes::check(texts).map(|list| list.amounts().to_vec())
    }

    #[test]
    fn quick_sizes_start_at_five_ten_and_twenty_five_thousand() {
        assert_eq!(QuickSizes::default().amounts(), [5_000, 10_000, 25_000]);
    }

    #[test]
    fn a_quick_size_list_is_checked_field_by_field() {
        use QuickSizeRule::*;
        // Valid lists come back sorted ascending.
        assert_eq!(
            checked(&["25000", "1000", "5000"]),
            Ok(vec![1_000, 5_000, 25_000])
        );
        assert_eq!(checked(&[" $10,000 "]), Ok(vec![10_000]));
        assert_eq!(checked(&["10"]), Ok(vec![10]));
        // One result per field, in the fields' order.
        assert_eq!(
            checked(&["5000", "2500.5", "10000"]),
            Err(vec![None, Some(NotWhole), None])
        );
        assert_eq!(checked(&["5", "5000"]), Err(vec![Some(BelowMinimum), None]));
        assert_eq!(checked(&["9"]), Err(vec![Some(BelowMinimum)]));
        assert_eq!(
            checked(&["5000", "10000", "25000", "10000"]),
            Err(vec![None, Some(Duplicate), None, Some(Duplicate)])
        );
        // Both fields say so, however the amount is written.
        assert_eq!(
            checked(&["10,000", "10000"]),
            Err(vec![Some(Duplicate), Some(Duplicate)])
        );
        for not_whole in ["", " ", "abc", "-5000", "1e4", "5k", "$"] {
            assert_eq!(
                checked(&[not_whole]),
                Err(vec![Some(NotWhole)]),
                "{not_whole:?}"
            );
        }
    }

    #[test]
    fn quick_size_labels_are_short_but_exact() {
        for (amount, label) in [
            (10, "$10"),
            (500, "$500"),
            (1_000, "$1k"),
            (2_500, "$2.5k"),
            (25_000, "$25k"),
            (1_250, "$1,250"),
            (1_234_567, "$1,234,567"),
        ] {
            assert_eq!(QuickSizes::label(amount), label);
        }
    }

    #[test]
    fn a_quick_size_list_has_one_to_four_entries() {
        assert_eq!(checked(&[]), Err(vec![]));
        assert_eq!(checked(&["10", "20", "30", "40"]), Ok(vec![10, 20, 30, 40]));
        // Five fields that are each fine: no field to blame, still refused.
        assert_eq!(checked(&["10", "20", "30", "40", "50"]), Err(vec![None; 5]));
    }

    #[test]
    fn settings_without_quick_sizes_load_the_default_and_keep_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"{"v":1,"network":"testnet","mainnet_trading":true}"#,
        )
        .unwrap();
        assert_eq!(
            store.settings(),
            Settings {
                squawk_off: Default::default(),
                quick_sizes: QuickSizes::default(),
                squawk: Kept::default(),
                squawk_last: Default::default(),
                leftovers_cleaned: false,
            }
        );
    }

    #[test]
    fn a_stored_quick_size_list_that_breaks_a_rule_loads_as_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        for bad in [
            "[]",
            "[5]",
            "[5000, 5000]",
            "[10, 20, 30, 40, 50]",
            "[-5]",
            "[2500.5]",
            r#""5000""#,
        ] {
            std::fs::write(
                dir.path().join(SETTINGS_FILE),
                format!(
                    r#"{{"v":1,"network":"testnet","mainnet_trading":true,"quick_sizes":{bad}}}"#
                ),
            )
            .unwrap();
            let settings = store.settings();
            assert_eq!(settings.quick_sizes, QuickSizes::default(), "{bad}");
            // Only the list falls back: the file is still read.
            assert_eq!(settings, Settings::default(), "{bad}");
        }
    }

    #[test]
    fn a_saved_quick_size_list_is_remembered() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let settings = Settings {
            squawk_off: Default::default(),
            quick_sizes: QuickSizes::check(&["20000", "2000"]).unwrap(),
            squawk: Kept::default(),
            squawk_last: Default::default(),
            leftovers_cleaned: false,
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.settings(), settings);
        assert_eq!(store.settings().quick_sizes.amounts(), [2_000, 20_000]);
    }

    #[test]
    fn where_squawk_left_off_is_remembered_beside_the_rest_and_holds_no_address() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let settings = Settings {
            squawk: Kept {
                off: vec![Topic::Book],
                volume: 60,
                last_entry: 300,
            },
            ..Settings::default()
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(Store::at(dir.path()).settings(), settings);
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        let record: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            record["squawk"],
            serde_json::json!({"off": ["book"], "volume": 60, "last_entry": 300}),
            "the switches, the volume and a number"
        );
        assert!(
            !text.to_lowercase().contains("token") && !text.contains("voice"),
            "{text}"
        );
    }

    #[test]
    fn a_file_from_before_squawk_reads_with_every_topic_on() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"{"v":1,"network":"testnet"}"#,
        )
        .unwrap();
        let settings = Store::at(dir.path()).settings();
        assert_eq!(settings.squawk, Kept::default());
        assert_eq!(Kept::default().volume, 100);
        // Saved again without Squawk ever used, the file names no Squawk.
        Store::at(dir.path()).save_settings(&settings).unwrap();
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(!text.contains("squawk"), "{text}");
    }

    #[test]
    fn the_last_entry_handled_is_kept_for_each_environment_apart() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let mut settings = store.settings();
        settings.squawk_last.insert("production".into(), 300);
        settings.squawk_last.insert("development".into(), 12);
        store.save_settings(&settings).unwrap();
        let read = Store::at(dir.path()).settings();
        assert_eq!(read.squawk_last.get("production"), Some(&300));
        assert_eq!(read.squawk_last.get("development"), Some(&12));
        assert_eq!(read.squawk_last.get("another"), None);
        let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
        assert!(
            !text.contains("http") && !text.contains(".ts.net"),
            "{text}"
        );
    }
}

#[cfg(test)]
mod squawk_switches_by_environment {
    use super::*;

    #[test]
    fn the_switches_survive_a_restart_for_each_environment() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let mut settings = store.settings();
        settings
            .squawk_off
            .insert("development".into(), vec![Topic::Algos]);
        settings.squawk_off.insert("production".into(), Vec::new());
        store.save_settings(&settings).unwrap();
        // Opened again: each environment keeps its own.
        let again = Store::at(dir.path()).settings();
        assert_eq!(again.squawk_off["development"], [Topic::Algos]);
        assert!(again.squawk_off["production"].is_empty());
    }
}
