//! Discovery against stand-ins (`merge-controlroom-into-desk`, task 3.2):
//! which of the user's devices are environments, what each says of itself,
//! and why none can be opened where none can. Names are invented.

use std::collections::BTreeMap;
use std::time::Duration;

use galata_desk_core::discovery::{Discovery, NoneBecause, Standing, none_because};
use galata_desk_core::markets::Address;
use galata_desk_core::standin::StandIn;
use galata_desk_core::tailscale::{Device, Tailnet};

const WAIT: Duration = Duration::from_millis(500);

fn device(short: &str, online: bool) -> Device {
    Device {
        name: format!("{short}.example-net.ts.net"),
        short: short.to_string(),
        online,
    }
}

/// A tailnet of this Mac and the user's other devices.
fn tailnet(others: &[(&str, bool)]) -> Tailnet {
    Tailnet {
        login: "user@example.com".into(),
        this_mac: device("mac-one", true),
        mine: others
            .iter()
            .map(|(short, online)| device(short, *online))
            .collect(),
    }
}

/// A discovery that finds each named device's stand-in.
fn discovery(at: &[(&str, Address)]) -> Discovery {
    let at: BTreeMap<String, Address> = at
        .iter()
        .map(|(short, address)| (short.to_string(), address.clone()))
        .collect();
    Discovery::asking(move |device| at.get(&device.short).cloned(), WAIT)
}

/// An address nothing answers at.
async fn silent() -> Address {
    StandIn::start("gone").await.address()
}

#[tokio::test]
async fn two_environments_are_listed_and_a_silent_device_is_not() {
    let development = StandIn::start("development").await;
    let production = StandIn::trading_real_accounts("production").await;
    production.says_it_is("warning");
    let mut found = discovery(&[
        ("mac-one", development.address()),
        ("mac-two", production.address()),
        ("phone", silent().await),
    ]);
    let list = found
        .read(&tailnet(&[("mac-two", true), ("phone", true)]))
        .await;

    // What trades no real account first; each under the name it states.
    let labels: Vec<String> = list.iter().map(|e| e.label()).collect();
    assert_eq!(labels, ["development", "production"]);
    assert_eq!(list[0].trades_real_accounts, Some(false));
    assert!(!list[0].needs_the_users_choice() && list[0].can_open());
    assert_eq!(list[1].trades_real_accounts, Some(true));
    assert!(list[1].needs_the_users_choice() && list[1].can_open());
    assert_eq!(list[1].device, "mac-two");
    // Whether it is healthy, as the service states it.
    assert_eq!(
        list[0].standing,
        Standing::Open {
            state: Some("well".into())
        }
    );
    assert_eq!(
        list[1].standing,
        Standing::Open {
            state: Some("warning".into())
        }
    );
    assert_eq!(none_because(&list), None);

    // Discovery only reads.
    assert!(development.writes().is_empty() && production.writes().is_empty());
}

#[tokio::test]
async fn a_device_that_is_not_the_users_or_is_offline_is_never_asked() {
    let mine = StandIn::start("development").await;
    let offline = StandIn::start("offline").await;
    let colleague = StandIn::start("theirs").await;
    // The colleague's device is not in the user's own devices at all: the
    // tailnet read leaves it out, so no address is ever made for it.
    let mut found = discovery(&[
        ("mac-one", mine.address()),
        ("mac-two", offline.address()),
        ("colleague", colleague.address()),
    ]);
    let list = found.read(&tailnet(&[("mac-two", false)])).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].label(), "development");
    assert!(offline.asked().is_empty(), "an offline device was asked");
    assert!(
        colleague.asked().is_empty(),
        "another user's device was asked"
    );
}

#[tokio::test]
async fn an_environment_that_stops_answering_stays_listed_and_cannot_be_chosen() {
    let development = StandIn::start("development").await;
    let production = StandIn::trading_real_accounts("production").await;
    let mut found = discovery(&[
        ("mac-one", development.address()),
        ("mac-two", production.address()),
    ]);
    let both = tailnet(&[("mac-two", true)]);
    assert_eq!(found.read(&both).await.len(), 2);

    // Its service stops; then its device goes offline.
    drop(production);
    let list = found.read(&both).await;
    assert_eq!(list.len(), 2);
    assert_eq!(list[1].label(), "production");
    assert_eq!(list[1].standing, Standing::NotAnswering);
    assert!(!list[1].can_open() && list[0].can_open());
    let list = found.read(&tailnet(&[("mac-two", false)])).await;
    assert_eq!(list[1].standing, Standing::NotAnswering);

    // With every one silent, that is the cause.
    drop(development);
    let list = found.read(&both).await;
    assert_eq!(none_because(&list), Some(NoneBecause::NotAnswering));
}

#[tokio::test]
async fn an_unnamed_service_is_listed_by_its_device_and_nothing_is_guessed() {
    let unnamed = StandIn::unnamed().await;
    let mut found = discovery(&[("mac-one", unnamed.address())]);
    let list = found.read(&tailnet(&[])).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, None);
    assert_eq!(list[0].label(), "unnamed (mac-one)");
    // It does not say whether it trades real accounts: unknown, so the
    // user's own choice is needed, as for one that says it does.
    assert_eq!(list[0].trades_real_accounts, None);
    assert!(list[0].needs_the_users_choice());
}

#[tokio::test]
async fn why_no_environment_can_be_opened_is_said_in_its_own_words() {
    // Nothing answers.
    let mut found = discovery(&[("mac-one", silent().await)]);
    let list = found.read(&tailnet(&[])).await;
    assert!(list.is_empty());
    let nothing = none_because(&list).unwrap();
    assert_eq!(nothing, NoneBecause::NothingAnswered);

    // One answers and refuses this login: named, and not to be chosen.
    let production = StandIn::trading_real_accounts("production").await;
    production.refuses_the_login();
    let mut found = discovery(&[("mac-one", production.address())]);
    let list = found.read(&tailnet(&[])).await;
    assert_eq!(list[0].standing, Standing::Refused);
    assert!(!list[0].can_open());
    let refused = none_because(&list).unwrap();
    assert_eq!(refused, NoneBecause::Refused("production".into()));
    assert!(refused.words().starts_with("production does not admit"));
    assert_ne!(refused.words(), nothing.words());
    assert_ne!(NoneBecause::NotAnswering.words(), nothing.words());
}
