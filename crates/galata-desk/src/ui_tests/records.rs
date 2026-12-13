//! History of the open environment (`desk-data-source`): what every real
//! account traded, ordered, paid in funding and moved, by account, with the
//! shown list's totals and its CSV.
//!
//! The section is given what was read off the stand-in galata-markets,
//! which serves two real accounts and one paper account. Nothing in a test
//! reaches a venue or a real galata-markets. Names and figures are invented.

use galata_desk_core::records::{self, Period, Records, Tab};
use galata_desk_core::standin::StandIn;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};
use serde_json::json;

use crate::desk::{Desk, Room};

/// Every list of the stand-in's real accounts, after `arrange` has changed
/// what it answers; and what it was asked.
fn read(arrange: impl FnOnce(&StandIn)) -> (Records, Vec<String>) {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let lab = StandIn::start("development").await;
        arrange(&lab);
        let read = records::read_book(&lab.client(), &Tab::ALL, 0, 100)
            .await
            .expect("the accounts were listed");
        (read, lab.asked().into_iter().map(|a| a.path).collect())
    })
}

/// The development environment open on History, given `read`.
fn open_with(
    cx: &mut TestAppContext,
    read: Option<Records>,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let (window, desk, dir) = super::environment::open_in_development(cx, 900.);
    cx.update_window(window.into(), |_, window, cx| {
        // The tabs: the book, Markets, Funding, then History.
        desk.update(cx, |desk, cx| desk.show_tab(3, window, cx));
        assert_eq!(desk.read(cx).room(), Some(Room::History));
        if let Some(read) = read {
            let view = desk.read(cx).records_view();
            view.update(cx, |view, cx| view.set_read(read, cx));
        }
    })
    .unwrap();
    render(cx, window);
    (window, desk, dir)
}

fn render(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
    })
    .unwrap();
}

fn found(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> bool {
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.try_find(id).is_some()
    })
    .unwrap()
}

fn drawn(cx: &mut TestAppContext, desk: &Entity<Desk>) -> crate::records::Drawn {
    cx.update(|cx| desk.read(cx).records_view().read(cx).drawn())
}

fn column(cx: &mut TestAppContext, desk: &Entity<Desk>, tab: Tab, col: usize) -> Vec<String> {
    cx.update(|cx| desk.read(cx).records_view().read(cx).column(tab, col, cx))
}

fn show(cx: &mut TestAppContext, window: WindowHandle<Root>, desk: &Entity<Desk>, tab: Tab) {
    cx.update(|cx| {
        let view = desk.read(cx).records_view();
        view.update(cx, |view, cx| view.set_tab(tab, cx));
    });
    render(cx, window);
}

#[gpui_kit::test]
fn history_lists_every_real_accounts_trades_and_never_a_paper_accounts(cx: &mut TestAppContext) {
    let (read, asked) = read(|_| {});
    // Only account history of the real accounts was asked for.
    assert!(
        asked.iter().all(|p| p.starts_with("/v1/accounts")),
        "{asked:?}"
    );
    assert!(!asked.iter().any(|p| p.contains("paper")), "{asked:?}");
    let (window, desk, _dir) = open_with(cx, Some(read));
    assert!(found(cx, window, "records"));
    assert!(found(cx, window, "records-totals"));
    let said = drawn(cx, &desk);
    assert_eq!(said.state, "shown");
    assert!(said.notices.is_empty(), "{:?}", said.notices);
    assert_eq!(
        said.totals,
        [
            "Trades: 2",
            "Volume: $9,900.00",
            "Fees: $0.80",
            "Closed PNL: $0.00"
        ]
    );
    // Each row says whose it is.
    let mut accounts = column(cx, &desk, Tab::Trades, 1);
    accounts.sort();
    assert_eq!(accounts, ["hyperliquid/acct", "hyperliquid/acct_s2"]);
    assert_eq!(column(cx, &desk, Tab::Trades, 3), ["Buy", "Buy"]);
    // The stand-in states no liquidity: a dash, not a guess.
    assert_eq!(column(cx, &desk, Tab::Trades, 10), ["\u{2014}", "\u{2014}"]);
}

#[gpui_kit::test]
fn each_list_has_its_own_rows_and_totals_and_an_unknown_is_said_as_unknown(
    cx: &mut TestAppContext,
) {
    let (read, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, Some(read));

    show(cx, window, &desk, Tab::Orders);
    assert_eq!(drawn(cx, &desk).totals, ["Updates: 2"]);
    assert_eq!(column(cx, &desk, Tab::Orders, 9), ["filled", "open"]);

    show(cx, window, &desk, Tab::Funding);
    assert_eq!(
        drawn(cx, &desk).totals,
        [
            "Payments: 2",
            "Paid: $0.24",
            "Received: $0.00",
            "Net: -$0.24"
        ]
    );

    show(cx, window, &desk, Tab::Transfers);
    assert_eq!(drawn(cx, &desk).totals, ["Transfers: 2"]);
    assert_eq!(column(cx, &desk, Tab::Transfers, 2), ["send", "deposit"]);
    // The send's direction and its effect on margin are not known, and are
    // not shown as nothing or as zero.
    assert_eq!(column(cx, &desk, Tab::Transfers, 5), ["Unknown", "In"]);
    assert_eq!(
        column(cx, &desk, Tab::Transfers, 6),
        ["Unknown", "+$1,000.00"]
    );
}

#[gpui_kit::test]
fn a_list_that_could_not_be_read_is_named_above_the_rows_that_were(cx: &mut TestAppContext) {
    let (read, _) = read(|lab| {
        lab.answers(
            "GET",
            "/v1/accounts/hyperliquid/acct_s2/fills",
            422,
            json!({"error": "the window holds more than 200000 rows"}),
        );
    });
    let (window, desk, _dir) = open_with(cx, Some(read));
    assert!(found(cx, window, "records-notice-0"));
    let said = drawn(cx, &desk);
    assert_eq!(said.state, "shown");
    assert_eq!(
        said.notices,
        [
            "hyperliquid/acct_s2's trades could not be read and are not listed. \
          the window holds more than 200000 rows"
        ]
    );
    assert_eq!(column(cx, &desk, Tab::Trades, 1), ["hyperliquid/acct"]);
    // The other lists were read whole, and say nothing of it.
    show(cx, window, &desk, Tab::Funding);
    assert!(drawn(cx, &desk).notices.is_empty());
}

#[gpui_kit::test]
fn with_paper_accounts_only_history_says_there_is_no_real_account(cx: &mut TestAppContext) {
    let (read, asked) = read(|lab| {
        lab.answers(
            "GET",
            "/v1/accounts",
            200,
            json!({"accounts": [{"venue": "paper", "alias": "paper_one", "paper": true}]}),
        );
    });
    assert_eq!(asked, ["/v1/accounts"], "no history is asked for");
    let (window, desk, _dir) = open_with(cx, Some(read));
    assert!(found(cx, window, "records-no-real-account"));
    assert!(
        !found(cx, window, "records-totals"),
        "no empty table is shown"
    );
    assert_eq!(drawn(cx, &desk).state, "no-real-account");
}

#[gpui_kit::test]
fn before_a_read_it_says_it_is_reading_and_a_failed_read_says_so(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, None);
    assert!(found(cx, window, "records-loading"));
    cx.update(|cx| {
        let view = desk.read(cx).records_view();
        view.update(cx, |view, cx| {
            view.set_failed("galata-markets did not answer.".into(), cx)
        });
    });
    render(cx, window);
    assert!(found(cx, window, "records-unreachable"));
    assert_eq!(
        drawn(cx, &desk).notices,
        ["History could not be read: galata-markets did not answer."]
    );

    // A read that fails after one that worked keeps what was read, and says
    // it is as last read.
    let (read, _) = read(|_| {});
    cx.update(|cx| {
        let view = desk.read(cx).records_view();
        view.update(cx, |view, cx| {
            view.set_read(read, cx);
            view.set_failed("galata-markets did not answer.".into(), cx);
        });
    });
    render(cx, window);
    let said = drawn(cx, &desk);
    assert_eq!(said.state, "shown");
    assert_eq!(
        said.notices,
        ["galata-markets is not answering: history is as last read."]
    );
}

#[gpui_kit::test]
fn the_shown_list_exports_as_csv_and_says_what_it_wrote(cx: &mut TestAppContext) {
    let (read, _) = read(|_| {});
    let (window, desk, dir) = open_with(cx, Some(read));
    show(cx, window, &desk, Tab::Funding);
    let path = dir.path().join("funding.csv");
    cx.update(|cx| {
        let view = desk.read(cx).records_view();
        let (_, name) = view.read(cx).csv();
        assert!(
            name.starts_with("galata-funding-") && name.ends_with(".csv"),
            "{name}"
        );
        view.update(cx, |view, cx| view.export_to(path.clone(), cx));
    });
    render(cx, window);
    assert!(found(cx, window, "records-exported"));
    assert_eq!(
        drawn(cx, &desk).exported.as_deref(),
        Some("Exported 2 rows to funding.csv.")
    );
    let written = std::fs::read_to_string(&path).unwrap();
    let mut lines = written.lines();
    assert_eq!(
        lines.next().unwrap(),
        "time_utc,venue,account,market,usdc,position_size,rate"
    );
    assert_eq!(lines.count(), 2);
    assert!(written.contains(",hyperliquid,acct_s2,BTC,-0.12,0.05,0.0000125"));
}

#[gpui_kit::test]
fn a_new_period_lets_go_of_the_old_periods_rows_until_it_is_read(cx: &mut TestAppContext) {
    let (read, _) = read(|_| {});
    let (window, desk, _dir) = open_with(cx, Some(read));
    cx.update(|cx| {
        let view = desk.read(cx).records_view();
        assert_eq!(view.read(cx).period(), Period::Month);
        view.update(cx, |view, cx| view.set_period(Period::Quarter, cx));
    });
    render(cx, window);
    // Not the 30 days' rows under a 90-day heading.
    assert!(found(cx, window, "records-loading"));
    assert_eq!(drawn(cx, &desk).state, "loading");
}
