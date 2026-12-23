//! The order ticket's account list in an open environment (`order-actions`,
//! "The ticket chooses the sub-account to trade from"): the market's venue,
//! that venue's accounts, which can be chosen and why another cannot, and
//! the account last chosen on each venue.
//!
//! The ticket is handed the environment's execution accounts as a read
//! would give them; nothing in a test reaches a galata-markets or a venue.
//! Names are invented.

use galata_desk_core::market::MarketId;
use galata_desk_core::markets::{ExecAccount, OrderLimits};
use galata_desk_core::store::Store;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use crate::desk::Desk;
use crate::portfolio::Portfolio;

pub(super) fn account(venue: &str, alias: &str, kind: &str, halted: bool) -> ExecAccount {
    let shared = kind == "shared";
    ExecAccount {
        capabilities: None,
        guard: None,
        venue: venue.into(),
        alias: alias.into(),
        kind: kind.into(),
        named: shared,
        halted: Some(halted),
        limits: shared.then(OrderLimits::default),
    }
}

/// A venue with a master and a sub-account that take hand orders and an
/// algo account, and a second venue with two that take hand orders.
pub(super) fn two_venues() -> Vec<ExecAccount> {
    vec![
        account("hyperliquid", "acct", "shared", false),
        account("hyperliquid", "acct_s2", "shared", false),
        account("hyperliquid", "acct_s3", "algo", false),
        account("venue-b", "main", "shared", false),
        account("venue-b", "main_s2", "shared", false),
    ]
}

/// The development environment open on Markets, its accounts read.
pub(super) fn open_with(
    cx: &mut TestAppContext,
    accounts: Vec<ExecAccount>,
) -> (
    WindowHandle<Root>,
    Entity<Desk>,
    Entity<Portfolio>,
    tempfile::TempDir,
) {
    let (window, desk, dir) = super::environment::open(cx);
    super::environment::list(cx, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("environment-0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let book = cx
        .update_window(window.into(), |_, window, cx| {
            // The ticket is drawn over Markets, where it opens from.
            desk.update(cx, |desk, cx| {
                desk.show_room(crate::desk::Room::Markets, cx)
            });
            let book = desk.read(cx).environment_account();
            book.update(cx, |view, cx| view.set_exec_accounts(accounts, cx));
            window.render_frame(cx);
            book
        })
        .unwrap();
    (window, desk, book, dir)
}

pub(super) fn open_ticket(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    book: &Entity<Portfolio>,
    venue: &str,
    coin: &str,
) {
    cx.update_window(window.into(), |_, window, cx| {
        book.update(cx, |view, cx| {
            view.open_ticket_on(venue, MarketId::new(coin), true, window, cx)
        });
        window.render_frame(cx);
    })
    .unwrap();
}

type Listed = Vec<(String, Option<String>, bool)>;

fn listed(cx: &mut TestAppContext, book: &Entity<Portfolio>) -> (String, Listed) {
    cx.update(|cx| book.read(cx).ticket_account_list(cx))
        .expect("the ticket lists its venue's accounts")
}

#[gpui_kit::test]
fn two_shared_accounts_and_an_algo_account(cx: &mut TestAppContext) {
    let (window, _desk, book, _dir) = open_with(cx, two_venues());
    open_ticket(cx, window, &book, "hyperliquid", "BTC");

    // The market's venue, and that venue's three accounts and no other's.
    let (venue, accounts) = listed(cx, &book);
    assert_eq!(venue, "hyperliquid");
    assert_eq!(
        accounts,
        [
            ("acct".to_string(), None, true),
            ("acct_s2".to_string(), None, false),
            (
                "acct_s3".to_string(),
                Some("Only its algos trade this account.".to_string()),
                false
            ),
        ]
    );
    cx.update_window(window.into(), |_, window, cx| {
        // The first two can be chosen; the algo's is listed with its reason
        // and is no button.
        assert!(window.try_find(("ticket-account", 0usize)).is_some());
        assert!(window.try_find(("ticket-account", 1usize)).is_some());
        assert!(window.try_find(("ticket-account", 2usize)).is_none());
        let refused = window
            .try_find("ticket-account-refused-2")
            .expect("the algo account is listed");
        assert_eq!(
            refused.label(),
            Some("acct_s3: Only its algos trade this account.")
        );
        assert!(window.try_find("ticket-no-account").is_none());

        // Choosing the sub-account trades from it.
        window.click(("ticket-account", 1usize), cx);
        window.render_frame(cx);
    })
    .unwrap();
    let (_, accounts) = listed(cx, &book);
    assert_eq!(
        accounts.iter().map(|a| a.2).collect::<Vec<_>>(),
        [false, true, false]
    );
}

#[gpui_kit::test]
fn the_account_is_remembered_per_venue(cx: &mut TestAppContext) {
    let (window, _desk, book, dir) = open_with(cx, two_venues());
    // Venue A was last traded from its sub-account, venue B from its master
    // (after its sub-account, to show the last one counts).
    open_ticket(cx, window, &book, "hyperliquid", "BTC");
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("ticket-account", 1usize), cx);
    })
    .unwrap();
    open_ticket(cx, window, &book, "venue-b", "ETH");
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("ticket-account", 1usize), cx);
        window.render_frame(cx);
        window.click(("ticket-account", 0usize), cx);
    })
    .unwrap();
    let store = Store::at(dir.path());
    assert_eq!(
        store.ticket_account("hyperliquid").as_deref(),
        Some("acct_s2")
    );
    assert_eq!(store.ticket_account("venue-b").as_deref(), Some("main"));

    // A new ticket on a market of A starts on A's sub-account, then one on
    // a market of B on B's master.
    let chosen = |cx: &mut TestAppContext| {
        let (venue, accounts) = listed(cx, &book);
        let on = accounts.into_iter().find(|a| a.2).map(|a| a.0);
        (venue, on)
    };
    open_ticket(cx, window, &book, "hyperliquid", "SOL");
    assert_eq!(
        chosen(cx),
        ("hyperliquid".to_string(), Some("acct_s2".to_string()))
    );
    open_ticket(cx, window, &book, "venue-b", "SOL");
    assert_eq!(
        chosen(cx),
        ("venue-b".to_string(), Some("main".to_string()))
    );
}

#[gpui_kit::test]
fn no_account_takes_hand_orders(cx: &mut TestAppContext) {
    // An algo account and a halted one: neither takes this login's orders.
    let (window, _desk, book, _dir) = open_with(
        cx,
        vec![
            account("hyperliquid", "acct", "shared", true),
            account("hyperliquid", "acct_s3", "algo", false),
        ],
    );
    open_ticket(cx, window, &book, "hyperliquid", "BTC");
    let said = "No account on hyperliquid takes this login\u{2019}s orders by hand.";
    cx.update_window(window.into(), |_, window, cx| {
        assert_eq!(
            window
                .try_find("ticket-no-account")
                .expect("the ticket says so")
                .label(),
            Some(said)
        );
        // Both are listed with why, and neither can be chosen.
        assert!(window.try_find(("ticket-account", 0usize)).is_none());
        assert_eq!(
            window.try_find("ticket-account-refused-0").unwrap().label(),
            Some("acct: The account is halted.")
        );
        assert!(window.try_find("ticket-account-refused-1").is_some());
        // And it cannot send, whatever is typed.
        book.update(cx, |view, cx| view.type_ticket("100", "", window, cx));
        window.render_frame(cx);
        assert_eq!(
            book.read(cx).ticket_state(cx),
            Some((said.to_string(), false))
        );
    })
    .unwrap();

    // A venue the environment has no account on says the same.
    open_ticket(cx, window, &book, "venue-c", "BTC");
    let (venue, accounts) = listed(cx, &book);
    assert_eq!((venue.as_str(), accounts.len()), ("venue-c", 0));
    assert_eq!(
        cx.update(|cx| book.read(cx).ticket_state(cx)),
        Some((
            "No account on venue-c takes this login\u{2019}s orders by hand.".to_string(),
            false
        ))
    );
}
