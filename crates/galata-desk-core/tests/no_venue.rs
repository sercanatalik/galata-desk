//! **The desk reaches no venue** (`desk-data-source`, "The desk reads and
//! writes only through galata-markets"; task 5.6). Every HTTP client the
//! desk builds is pointed at the open environment's galata-markets: no
//! source of either crate names a venue's API host or opens a websocket,
//! and neither manifest carries a websocket client or a signer.
//!
//! **The desk holds no secret** (`desk-data-source`): the environment admits
//! this Mac by its Tailscale login, so no source sends an `Authorization`
//! header or a bearer token.

use std::path::{Path, PathBuf};

/// The venues' API hosts, and the shapes of a venue stream or action.
const VENUE: [&str; 7] = [
    "api.hyperliquid.xyz",
    "api.hyperliquid-testnet.xyz",
    "hyperliquid.xyz/info",
    "hyperliquid.xyz/exchange",
    "api.lyra.finance",
    "api.derive.xyz",
    "wss://",
];

fn sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            sources(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            into.push(path);
        }
    }
}

fn crates() -> [PathBuf; 2] {
    let core = Path::new(env!("CARGO_MANIFEST_DIR"));
    [
        core.to_path_buf(),
        core.parent().unwrap().join("galata-desk"),
    ]
}

#[test]
fn no_source_of_the_desk_names_a_venue_host() {
    let mut files = Vec::new();
    for krate in crates() {
        sources(&krate.join("src"), &mut files);
    }
    assert!(files.len() > 50, "the sources were found: {}", files.len());
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for host in VENUE {
            assert!(
                !text.contains(host),
                "{} names {host}: the desk reaches galata-markets alone",
                file.display()
            );
        }
    }
}

#[test]
fn neither_manifest_carries_a_websocket_client_or_a_signer() {
    for krate in crates() {
        let manifest = std::fs::read_to_string(krate.join("Cargo.toml")).unwrap();
        for dependency in [
            "tokio-tungstenite",
            "k256",
            "sha3",
            "rmp-serde",
            "rust-embed",
        ] {
            assert!(
                !manifest.contains(dependency),
                "{} depends on {dependency}",
                krate.display()
            );
        }
    }
}

#[test]
fn the_desks_client_asks_only_the_admitted_listener() {
    use galata_desk_core::markets::Address;
    // The one client the desk reads and orders through is built from an
    // environment found on the tailnet: whatever the device, it is asked at
    // the admitted galata-markets listener's port, for galata-markets'
    // own routes.
    let address = Address::of_device("mac-one.example-net.ts.net").unwrap();
    assert_eq!(
        address.route("/v1/prices"),
        "https://mac-one.example-net.ts.net:8445/v1/prices"
    );
}

/// How a request would carry a credential.
const CREDENTIAL: [&str; 4] = ["Authorization", "AUTHORIZATION", "Bearer", "bearer_auth"];

#[test]
fn no_source_of_the_desk_sends_an_authorization_header() {
    let mut files = Vec::new();
    for krate in crates() {
        sources(&krate.join("src"), &mut files);
    }
    // The stand-in galata-markets is a test server: it may only ever look
    // for the header's absence.
    files.retain(|f| !f.ends_with("standin.rs"));
    assert!(files.len() > 50, "the sources were found: {}", files.len());
    for file in files {
        let text = std::fs::read_to_string(&file).unwrap();
        for word in CREDENTIAL {
            assert!(
                !text.contains(word),
                "{} names {word}: the desk sends no credential of its own",
                file.display()
            );
        }
    }
}
