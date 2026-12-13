//! **What the desk kept before it read through an environment**
//! (`merge-controlroom-into-desk`, design D10).
//!
//! The desk that connected a wallet kept an API key per network, a token
//! for galata-watcher and one for galata-markets in the keychain, the
//! wallet's address and its link to a galata account in files, and the
//! network, the mainnet switch and two addresses in its settings. The desk
//! now holds none of these. At its first start it removes them once and says
//! what it removed.
//!
//! Only the desk's own entries are touched: galata-controlroom keeps its
//! tokens under a service of its own, and those stay.

use crate::secrets::Secrets;
use crate::store::Store;

/// The keychain entries the desk kept under its own service, each with what
/// it was, as the note says it.
pub const KEYCHAIN: [(&str, &str); 4] = [
    ("api-key-mainnet", "the mainnet API key"),
    ("api-key-testnet", "the testnet API key"),
    ("watcher-api-token", "galata-watcher's token"),
    ("markets-controlboard-token", "galata-markets' token"),
];

/// What a cleanup removed, and what it could not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Cleaned {
    pub removed: Vec<String>,
    /// What could not be removed, with why. The cleanup is tried again at
    /// the next start while anything is left here.
    pub failed: Vec<String>,
}

impl Cleaned {
    /// What the desk says once: `None` where there was nothing to remove.
    pub fn note(&self) -> Option<String> {
        if self.removed.is_empty() && self.failed.is_empty() {
            return None;
        }
        let mut note = String::from(
            "The desk now reaches everything through the open environment and keeps no key, token or wallet.",
        );
        if !self.removed.is_empty() {
            note.push_str(&format!(" Removed from this Mac: {}.", list(&self.removed)));
        }
        if !self.failed.is_empty() {
            note.push_str(&format!(
                " Not removed, tried again at the next start: {}.",
                list(&self.failed)
            ));
        }
        Some(note)
    }
}

fn list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Remove what the desk kept before, once. `None` when it was done at an
/// earlier start; otherwise what was removed, which may be nothing.
pub fn clean(store: &Store, secrets: &dyn Secrets) -> Option<Cleaned> {
    let mut settings = store.settings();
    if settings.leftovers_cleaned {
        return None;
    }
    let mut cleaned = Cleaned::default();
    for (name, what) in KEYCHAIN {
        match secrets.get(name) {
            Ok(None) => {}
            Ok(Some(_)) => match secrets.delete(name) {
                Ok(()) => cleaned.removed.push(what.to_string()),
                Err(e) => cleaned.failed.push(format!("{what} ({e})")),
            },
            Err(e) => cleaned.failed.push(format!("{what} ({e})")),
        }
    }
    if store.holds_a_wallet() {
        match store.forget() {
            Ok(()) => cleaned.removed.push("the remembered wallet address".into()),
            Err(e) => cleaned
                .failed
                .push(format!("the remembered wallet address ({e})")),
        }
    }
    let held = store.wallet_settings_held();
    // The settings are written again without the wallet's fields, keeping
    // the quick sizes and Squawk's place.
    settings.network = Default::default();
    settings.allow_mainnet_trading = false;
    settings.watcher_url = None;
    settings.markets_url = None;
    settings.leftovers_cleaned = cleaned.failed.is_empty();
    match store.save_settings(&settings) {
        Ok(()) if !held.is_empty() => cleaned
            .removed
            .push("the network, mainnet switch and addresses saved in settings".into()),
        Ok(()) => {}
        Err(e) => cleaned.failed.push(format!("the settings file ({e})")),
    }
    Some(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemorySecrets;

    #[test]
    fn the_note_names_each_thing_removed() {
        let cleaned = Cleaned {
            removed: vec![
                "the mainnet API key".into(),
                "galata-watcher's token".into(),
            ],
            failed: Vec::new(),
        };
        assert_eq!(
            cleaned.note().as_deref(),
            Some(
                "The desk now reaches everything through the open environment and keeps no key, token or wallet. Removed from this Mac: the mainnet API key and galata-watcher's token."
            )
        );
        assert_eq!(Cleaned::default().note(), None);
    }

    #[test]
    fn a_fresh_desk_has_nothing_to_remove_and_is_not_asked_again() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let secrets = MemorySecrets::default();
        assert_eq!(clean(&store, &secrets), Some(Cleaned::default()));
        assert_eq!(clean(&store, &secrets), None);
    }

    #[test]
    fn only_the_desks_own_entries_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::at(dir.path());
        let secrets = MemorySecrets::default();
        secrets.set("api-key-testnet", "0x01").unwrap();
        // A name the desk never kept is not touched.
        secrets.set("voice-token", "kept").unwrap();
        let cleaned = clean(&store, &secrets).unwrap();
        assert_eq!(cleaned.removed, ["the testnet API key"]);
        assert_eq!(secrets.get("api-key-testnet").unwrap(), None);
        assert_eq!(secrets.get("voice-token").unwrap().as_deref(), Some("kept"));
    }
}
