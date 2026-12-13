//! First start after the wallet went (`merge-controlroom-into-desk`, design
//! D10): what the desk kept before is removed once, from a stand-in keychain
//! and the app's directory, and a note says what went, at that start only.
//! Nothing here touches the real keychain. The address is invented.

use galata_desk_core::secrets::{MemorySecrets, Secrets};
use galata_desk_core::store::Store;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, TestAppContext};

/// What the desk that connected a wallet left behind in `dir`.
fn an_old_desk(dir: &std::path::Path) {
    std::fs::write(
        dir.join("settings.json"),
        r#"{"v": 1, "network": "testnet", "mainnet_trading": true,
            "quick_sizes": [2000, 20000],
            "watcher_url": "http://127.0.0.1:8790",
            "markets_url": "http://100.64.0.7:8780"}"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("account.json"),
        r#"{"address": "0x010461c14e146ac35fe42271bdc1134ee31c703a", "proven_at": 1}"#,
    )
    .unwrap();
}

fn note_shown(
    cx: &mut TestAppContext,
    window: gpui_kit::WindowHandle<gpui_kit::base::Root>,
) -> Option<String> {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window
            .try_find("leftovers-note")
            .and_then(|note| note.label().map(str::to_string))
    })
    .unwrap()
}

#[gpui_kit::test]
fn the_first_start_removes_what_the_desk_kept_before_and_says_so_once(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    an_old_desk(dir.path());
    let keychain = MemorySecrets::default();
    for (name, _) in galata_desk_core::leftovers::KEYCHAIN {
        keychain.set(name, "secret").unwrap();
    }
    // An entry the desk never kept is left alone.
    keychain.set("voice-token", "not the desk's").unwrap();

    let size = super::default_size();
    let (window, _desk) = super::open_at_with(cx, dir.path(), size, &keychain);
    for (name, _) in galata_desk_core::leftovers::KEYCHAIN {
        assert_eq!(keychain.get(name).unwrap(), None, "{name} is still kept");
    }
    assert_eq!(
        keychain.get("voice-token").unwrap().as_deref(),
        Some("not the desk's")
    );
    let store = Store::at(dir.path());
    assert!(
        !store.holds_a_wallet(),
        "the wallet's address is still kept"
    );
    let settings = store.settings();
    assert_eq!(settings.watcher_url, None);
    assert_eq!(settings.markets_url, None);
    assert!(!settings.allow_mainnet_trading);
    // What is not the wallet's is kept.
    assert_eq!(settings.quick_sizes.amounts(), [2_000, 20_000]);
    assert_eq!(
        note_shown(cx, window).as_deref(),
        Some(
            "The desk now reaches everything through the open environment and keeps no key, token or wallet. Removed from this Mac: the mainnet API key, the testnet API key, galata-watcher's token, galata-markets' token, the remembered wallet address and the network, mainnet switch and addresses saved in settings."
        )
    );
    // Dismissed, it goes.
    cx.update_window(window.into(), |_, window, cx| {
        window.click("leftovers-dismiss", cx);
        window.render_frame(cx);
        assert!(window.try_find("leftovers-note").is_none());
    })
    .unwrap();

    // The next start says nothing, even with an entry put back meanwhile.
    keychain.set("api-key-mainnet", "secret").unwrap();
    let (window, _desk) = super::open_at_with(cx, dir.path(), size, &keychain);
    assert_eq!(note_shown(cx, window), None);
    assert_eq!(
        keychain.get("api-key-mainnet").unwrap().as_deref(),
        Some("secret")
    );
}

#[gpui_kit::test]
fn a_desk_that_kept_nothing_says_nothing(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let keychain = MemorySecrets::default();
    let (window, _desk) = super::open_at_with(cx, dir.path(), super::default_size(), &keychain);
    assert_eq!(note_shown(cx, window), None);
    assert!(Store::at(dir.path()).settings().leftovers_cleaned);
}
