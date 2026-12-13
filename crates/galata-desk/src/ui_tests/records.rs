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
    cx.update_window(window.into(), |_, _window, cx| {
        desk.update(cx, |desk, cx| desk.show_room(Room::History, cx));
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
    // Fills carry their totals as their last row (`redesign-desk-history`);
    // the funding preview and the freshness panel sit beside the tabs.
    assert!(found(cx, window, "records-funding-preview"));
    assert!(found(cx, window, "records-freshness"));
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
    // (The totals row, last under the fills, names no account.)
    let mut accounts = column(cx, &desk, Tab::Trades, 1);
    accounts.retain(|a| !a.is_empty());
    accounts.sort();
    assert_eq!(accounts, ["hyperliquid/acct", "hyperliquid/acct_s2"]);
    let mut sides = column(cx, &desk, Tab::Trades, 3);
    sides.retain(|s| !s.is_empty());
    assert_eq!(sides, ["Buy", "Buy"]);
    // The stand-in states no liquidity: a dash, not a guess.
    let mut liquidity = column(cx, &desk, Tab::Trades, 10);
    liquidity.retain(|l| !l.is_empty());
    assert_eq!(liquidity, ["\u{2014}", "\u{2014}"]);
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
            "hyperliquid/acct_s2's fills could not be read and are not listed. \
          the window holds more than 200000 rows"
        ]
    );
    let mut accounts = column(cx, &desk, Tab::Trades, 1);
    accounts.retain(|a| !a.is_empty());
    assert_eq!(accounts, ["hyperliquid/acct"]);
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
        // History opens on the last 7 days (`redesign-desk-history`).
        assert_eq!(view.read(cx).period(), Period::Week);
        view.update(cx, |view, cx| view.set_period(Period::Quarter, cx));
    });
    render(cx, window);
    // Not the 30 days' rows under a 90-day heading.
    assert!(found(cx, window, "records-loading"));
    assert_eq!(drawn(cx, &desk).state, "loading");
}

// ---- History as the "5 History and funding" board draws it -------------------

fn fill(
    alias: &str,
    pnl: &str,
    fee: &str,
    by: galata_desk_core::placed::PlacedBy,
) -> galata_desk_core::records::Trade {
    use galata_desk_core::rust_decimal::Decimal;
    let d = |t: &str| t.parse::<Decimal>().unwrap();
    galata_desk_core::records::Trade {
        account: galata_desk_core::model::AccountRef::new("hyperliquid", alias),
        at_micros: 1_000,
        market: "BTC".into(),
        buy: Some(true),
        direction: None,
        price: d("100"),
        size: d("1"),
        value: d("100"),
        fee: Some(d(fee)),
        fee_token: None,
        closed_pnl: Some(d(pnl)),
        taker: None,
        order_id: "1".into(),
        trade_id: "t".into(),
        placed_by: by,
        protective: false,
    }
}

fn redesigned() -> Records {
    use galata_desk_core::model::AccountRef;
    use galata_desk_core::placed::PlacedBy;
    Records {
        trades: vec![
            fill("acct", "60", "1.80", PlacedBy::Client("desk".into())),
            fill(
                "acct_s2",
                "-15",
                "0.90",
                PlacedBy::Algo("example-algo-1".into()),
            ),
            fill("acct", "10", "0.90", PlacedBy::Outside),
        ],
        orders: Vec::new(),
        payments: Vec::new(),
        transfers: Vec::new(),
        unread: Vec::new(),
        accounts: 2,
        listed: vec![
            (AccountRef::new("hyperliquid", "acct"), Some(900)),
            (AccountRef::new("hyperliquid", "acct_s2"), None),
        ],
        from_micros: 0,
        read_micros: 2_000,
    }
}

#[gpui_kit::test]
fn every_fill_says_who_placed_it_and_the_totals_follow_the_account_chosen(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with(cx, Some(redesigned()));
    let view = cx.update(|cx| desk.read(cx).records_view());
    let placed = cx.update(|cx| view.read(cx).column(Tab::Trades, 11, cx));
    assert_eq!(
        &placed[..3],
        ["By hand (desk)", "example-algo-1", "Placed outside Galata"]
    );
    // The totals row under the fills.
    let first = cx.update(|cx| view.read(cx).column(Tab::Trades, 0, cx));
    assert_eq!(first.last().map(String::as_str), Some("3 fills"));
    // One sub-account: every list, count and total follows it.
    cx.update(|cx| {
        view.update(cx, |v, cx| {
            v.set_account(
                Some(galata_desk_core::model::AccountRef::new(
                    "hyperliquid",
                    "acct",
                )),
                cx,
            )
        })
    });
    render(cx, window);
    let first = cx.update(|cx| view.read(cx).column(Tab::Trades, 0, cx));
    assert_eq!(first.last().map(String::as_str), Some("2 fills"));
    let (_, name) = cx.update(|cx| view.read(cx).csv());
    assert!(name.starts_with("galata-fills-"), "{name}");
}

#[gpui_kit::test]
fn the_section_says_how_fresh_its_rows_are_and_previews_funding(cx: &mut TestAppContext) {
    let (_window, desk, _dir) = open_with(cx, Some(redesigned()));
    let said = drawn(cx, &desk);
    assert!(
        said.freshness[0].starts_with("Ledger read to"),
        "{:?}",
        said.freshness
    );
    assert!(said.freshness[1].starts_with("Newest fill"));
    assert_eq!(said.freshness[2], "Accounts covered 1 of 2");
    assert_eq!(
        said.freshness[3],
        "hyperliquid/acct_s2 has no read time stated"
    );
    assert!(
        said.funding_preview.starts_with("Funding, 7D"),
        "{}",
        said.funding_preview
    );
    // Choosing the preview opens the Funding tab.
    let view = cx.update(|cx| desk.read(cx).records_view());
    cx.update(|cx| view.update(cx, |v, cx| v.show_funding(cx)));
    assert!(cx.update(|cx| view.read(cx).showing_funding()));
}
