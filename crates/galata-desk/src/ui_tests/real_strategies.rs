//! A real account's strategies (`attribute-real-accounts`,
//! `strategy-account-link`, `strategy-desk-view`, `order-actions`): the
//! wallet linked to a galata account, its Strategies tab with periods, moves,
//! renames and histories, and the ticket's strategy stored by client id
//! before the order is sent. Nothing here reaches galata-markets: the view
//! is given what it would read, and what it writes is recorded.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::str::FromStr;

use galata_desk_core::paper::{
    InstrumentRow, Instruments, LabelChange, RealAccount, Strategies, StrategyPeriod, StrategyRow,
    strategy_fills_of,
};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::store::GalataAccount;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};
use serde_json::json;

use super::{Staged, click, on_view, ticket};
use crate::portfolio::Portfolio;
use crate::portfolio::strategies::{Editing, Real, Write};

fn d(s: &str) -> Decimal {
    Decimal::from_str(s).unwrap()
}

fn account(venue: &str, alias: &str) -> GalataAccount {
    GalataAccount {
        venue: venue.into(),
        alias: alias.into(),
    }
}

fn main_account() -> GalataAccount {
    account("hyperliquid", "acct")
}

/// What the stand-ins were asked, and what they answer.
#[derive(Default)]
struct Asked {
    writes: RefCell<Vec<Write>>,
    write_answers: RefCell<VecDeque<Result<String, String>>>,
    stores: RefCell<Vec<(GalataAccount, String, String)>>,
    store_answers: RefCell<VecDeque<Result<(), String>>>,
}

fn real(asked: &Rc<Asked>, linked: Option<GalataAccount>) -> Real {
    let (w, s) = (asked.clone(), asked.clone());
    Real {
        client: None,
        linked,
        others: vec![
            RealAccount {
                account: main_account(),
                name: None,
            },
            RealAccount {
                account: account("derive-xyz", "acct_s1"),
                name: Some("Options".into()),
            },
        ],
        writer: Some(Rc::new(move |write| {
            w.writes.borrow_mut().push(write);
            let answer = w
                .write_answers
                .borrow_mut()
                .pop_front()
                .unwrap_or_else(|| Ok("Done.".into()));
            Box::pin(async move { answer })
        })),
        storer: Some(Rc::new(move |account, client_id, strategy| {
            s.stores.borrow_mut().push((account, client_id, strategy));
            let answer = s.store_answers.borrow_mut().pop_front().unwrap_or(Ok(()));
            Box::pin(async move { answer })
        })),
    }
}

fn strategy(name: &str, realised: Option<&str>) -> StrategyRow {
    StrategyRow {
        name: name.into(),
        realised: realised.map(d),
        unrealised: Some(d("10")),
        fees: d("0"),
        funding: d("0"),
        total: realised.map(|r| d(r) + d("10")),
        net_exposure: d("1000"),
        stale: false,
    }
}

fn listing(rows: Vec<StrategyRow>, at: i64) -> Strategies {
    Strategies {
        epoch: 0,
        history_from: Some(1_793_000_000_000_000),
        computed_at: at,
        total_includes_unrealised: true,
        openings_unknown: Vec::new(),
        rows,
    }
}

/// The connected wallet, linked or not, on its Strategies tab when linked.
fn wallet(
    cx: &mut TestAppContext,
    linked: bool,
) -> (
    WindowHandle<Root>,
    Entity<Portfolio>,
    Rc<Asked>,
    Rc<Staged>,
    tempfile::TempDir,
) {
    let staged = Rc::new(Staged::new(Ok(())));
    let asked = Rc::new(Asked::default());
    let (window, _desk, view, dir) = ticket(cx, &staged, vec![], true);
    let source = real(&asked, linked.then(main_account));
    on_view(cx, window, &view, |v, _, cx| {
        v.dismiss_dialog(cx);
        v.set_real(source, cx)
    });
    if linked {
        cx.update_window(window.into(), |_, window, cx| {
            window.within("holdings").click(3usize, cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
    (window, view, asked, staged, dir)
}

fn give(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    view: &Entity<Portfolio>,
    s: Strategies,
) {
    on_view(cx, window, view, |v, _, cx| {
        v.set_account_strategies(Ok(s), cx)
    });
}

fn finds(cx: &mut TestAppContext, window: WindowHandle<Root>, id: &'static str) -> bool {
    cx.update_window(window.into(), |_, window, _| window.try_find(id).is_some())
        .unwrap()
}

// ---- the tab (5.1, 5.2) -----------------------------------------------------------

#[gpui_kit::test]
fn a_linked_real_account_lists_its_strategies_and_names_the_account(cx: &mut TestAppContext) {
    let (window, view, _, _, _dir) = wallet(cx, true);
    give(
        cx,
        window,
        &view,
        listing(
            vec![strategy("trend", Some("4500")), strategy("opening", None)],
            1,
        ),
    );
    assert!(finds(cx, window, "strategy-trend"));
    assert!(finds(cx, window, "strategy-opening"), "its opening holding");
    assert!(finds(cx, window, "strategies-account"), "names the account");
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(view.read(cx).strategy_account(), Some(main_account()));
        // An unknown realised PnL is not shown as a figure.
        assert_eq!(view.read(cx).strategies().unwrap().rows[1].realised, None);
    })
    .unwrap();
}

#[gpui_kit::test]
fn without_a_link_no_strategies_tab_is_offered(cx: &mut TestAppContext) {
    let (window, view, _, _, _dir) = wallet(cx, false);
    cx.update_window(window.into(), |_, _, cx| {
        assert!(!view.read(cx).offers_strategies());
        assert_eq!(view.read(cx).strategy_account(), None);
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_derive_subaccount_is_shown_in_the_tab_only(cx: &mut TestAppContext) {
    let (window, view, _, _, _dir) = wallet(cx, true);
    give(
        cx,
        window,
        &view,
        listing(vec![strategy("trend", Some("1"))], 1),
    );
    cx.update_window(window.into(), |_, window, cx| {
        // The picker lists the other account: the Derive one.
        window.click(("strategies-account-pick", 1usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, _, cx| {
        let v = view.read(cx);
        assert_eq!(v.strategy_account(), Some(account("derive-xyz", "acct_s1")));
        // Read again for it: nothing of the linked account's is kept.
        assert!(v.strategies().is_none());
        // The ticket's strategies stay the linked account's.
        assert!(v.offered_strategies().is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn choosing_7d_reads_that_period_and_says_positions_are_now(cx: &mut TestAppContext) {
    let (window, view, _, _, _dir) = wallet(cx, true);
    give(
        cx,
        window,
        &view,
        listing(vec![strategy("trend", Some("4500"))], 1),
    );
    click(cx, window, "strategies-period-7D");
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(view.read(cx).drill().period, StrategyPeriod::Week);
        assert!(view.read(cx).strategies().is_none(), "read again for 7D");
    })
    .unwrap();
    let mut week = listing(vec![strategy("trend", Some("2000"))], 2);
    week.total_includes_unrealised = false;
    give(cx, window, &view, week);
    assert!(finds(cx, window, "strategies-now-note"));
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(
            view.read(cx).strategies().unwrap().rows[0].realised,
            Some(d("2000"))
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_real_fill_updates_the_figures(cx: &mut TestAppContext) {
    let (window, view, _, _, _dir) = wallet(cx, true);
    give(
        cx,
        window,
        &view,
        listing(vec![strategy("trend", Some("1"))], 1),
    );
    give(
        cx,
        window,
        &view,
        listing(vec![strategy("trend", Some("7"))], 2),
    );
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(
            view.read(cx).strategies().unwrap().rows[0].realised,
            Some(d("7"))
        );
    })
    .unwrap();
    // A failed read keeps what was read, said not to be current.
    on_view(cx, window, &view, |v, _, cx| {
        v.set_account_strategies(Err("galata-markets did not answer.".into()), cx)
    });
    cx.update_window(window.into(), |_, _, cx| {
        assert!(view.read(cx).strategies().is_some());
    })
    .unwrap();
}

// ---- moves, openings, renames, histories (5.3–5.5) -------------------------------

/// `trend` drilled into BTC, with three fills of two orders and an opening.
fn into_fills(cx: &mut TestAppContext, window: WindowHandle<Root>, view: &Entity<Portfolio>) {
    give(
        cx,
        window,
        view,
        listing(
            vec![
                strategy("hyperliquid", Some("0")),
                strategy("trend", Some("1")),
            ],
            1,
        ),
    );
    click(cx, window, "strategy-hyperliquid");
    on_view(cx, window, view, |v, _, cx| {
        v.set_instruments(
            Ok(Instruments {
                strategy: "hyperliquid".into(),
                computed_at: 1,
                rows: vec![InstrumentRow {
                    ticker: "BTC".into(),
                    leg: "perp".into(),
                    size: d("1.5"),
                    entry: None,
                    entry_unknown: true,
                    opening: Some(d("0.5")),
                    mark: Some(d("95000")),
                    realised: Some(d("0")),
                    unrealised: None,
                    fees: d("0"),
                    funding: d("0"),
                    total: None,
                    spot: d("0"),
                    perp: d("142500"),
                    options: d("0"),
                    net: d("142500"),
                    stale: false,
                }],
            }),
            cx,
        )
    });
    click(cx, window, "instrument-BTC");
    on_view(cx, window, view, |v, _, cx| {
        v.set_strategy_fills(
            Ok(strategy_fills_of(&json!({"rows": [
                {"order_id": "501", "ticker": "BTC", "side": "bid", "size": "0.5", "price": "90000", "fee": "0", "at_micros": 3},
                {"order_id": "501", "ticker": "BTC", "side": "bid", "size": "0.25", "price": "90010", "fee": "0", "at_micros": 2},
                {"order_id": "502", "ticker": "BTC", "side": "bid", "size": "0.25", "price": "91000", "fee": "0", "at_micros": 1},
                {"order_id": "opening:BTC", "ticker": "BTC", "side": "bid", "size": "0.5", "price": null, "fee": "0", "at_micros": 0}
            ]}))),
            cx,
        )
    });
}

fn says(cx: &mut TestAppContext, window: WindowHandle<Root>, view: &Entity<Portfolio>) -> String {
    let _ = window;
    cx.update_window(window.into(), |_, _, cx| {
        view.read(cx)
            .drill()
            .notice
            .as_ref()
            .map(|(t, _)| t.clone())
            .unwrap_or_default()
    })
    .unwrap()
}

fn type_edit(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    view: &Entity<Portfolio>,
    text: &str,
) {
    let text = text.to_string();
    on_view(cx, window, view, move |v, w, cx| {
        v.set_edit_text(&text, w, cx);
        cx.notify();
    });
}

fn confirmation(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    view: &Entity<Portfolio>,
) -> String {
    assert!(finds(cx, window, "strategy-edit-says"));
    cx.update_window(window.into(), |_, _, cx| view.read(cx).edit_says(cx))
        .unwrap()
}

#[gpui_kit::test]
fn two_orders_are_moved_with_every_fill_after_a_confirmation(cx: &mut TestAppContext) {
    let (window, view, asked, _, _dir) = wallet(cx, true);
    into_fills(cx, window, &view);
    // Two fills of 501 and one of 502: two orders.
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("strategy-fill-select", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("strategy-fill-select", 2usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    click(cx, window, "strategy-move");
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(
            view.read(cx).drill().editing,
            Some(Editing::Move {
                orders: vec!["501".into(), "502".into()]
            })
        );
    })
    .unwrap();
    type_edit(cx, window, &view, "trend");
    let text = confirmation(cx, window, &view);
    assert!(text.contains("2 orders (501, 502) to trend"), "{text}");
    assert!(
        text.contains("Every fill of each order moves with it"),
        "{text}"
    );
    assert!(
        asked.writes.borrow().is_empty(),
        "nothing before confirming"
    );
    click(cx, window, "strategy-edit-confirm");
    assert_eq!(
        *asked.writes.borrow(),
        vec![Write::Move {
            account: main_account(),
            orders: vec!["501".into(), "502".into()],
            to: "trend".into(),
        }]
    );
    assert_eq!(says(cx, window, &view), "Done.");
    cx.update_window(window.into(), |_, _, cx| {
        assert!(view.read(cx).drill().selected.is_empty());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_name_that_is_not_a_token_is_refused_before_sending(cx: &mut TestAppContext) {
    let (window, view, asked, _, _dir) = wallet(cx, true);
    into_fills(cx, window, &view);
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("strategy-fill-select", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    click(cx, window, "strategy-move");
    type_edit(cx, window, &view, "basis carry");
    click(cx, window, "strategy-edit-confirm");
    assert!(asked.writes.borrow().is_empty());
    assert!(
        says(cx, window, &view).contains("letters, digits"),
        "{}",
        says(cx, window, &view)
    );
    // `opening` is galata-markets' own word.
    type_edit(cx, window, &view, "opening");
    click(cx, window, "strategy-edit-confirm");
    assert!(asked.writes.borrow().is_empty());
}

#[gpui_kit::test]
fn the_opening_holding_is_moved_whole_and_returned(cx: &mut TestAppContext) {
    let (window, view, asked, _, _dir) = wallet(cx, true);
    into_fills(cx, window, &view);
    // An opening holding is never chosen with the orders.
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("strategy-fill-select", 3usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, _, cx| {
        assert!(view.read(cx).drill().selected.is_empty());
    })
    .unwrap();
    click(cx, window, "opening-move-BTC");
    type_edit(cx, window, &view, "basis-carry");
    let text = confirmation(cx, window, &view);
    assert!(
        text.contains("opening BTC holding, 0.5, to basis-carry"),
        "{text}"
    );
    click(cx, window, "strategy-edit-confirm");
    click(cx, window, "opening-clear-BTC");
    assert_eq!(
        *asked.writes.borrow(),
        vec![
            Write::Opening {
                account: main_account(),
                ticker: "BTC".into(),
                to: "basis-carry".into(),
            },
            Write::ClearOpening {
                account: main_account(),
                ticker: "BTC".into(),
            },
        ]
    );
}

#[gpui_kit::test]
fn renaming_the_default_counts_what_it_moves_and_warns(cx: &mut TestAppContext) {
    let (window, view, asked, _, _dir) = wallet(cx, true);
    into_fills(cx, window, &view);
    click(cx, window, "strategy-rename-hyperliquid");
    on_view(cx, window, &view, |v, _, cx| {
        v.set_rename_count(Ok((2, 1)), cx)
    });
    type_edit(cx, window, &view, "trend");
    let text = confirmation(cx, window, &view);
    assert!(
        text.contains("It moves 2 orders and 1 opening holdings"),
        "{text}"
    );
    assert!(
        text.contains("trend already exists: the two will be merged"),
        "{text}"
    );
    assert!(
        text.contains("Orders placed later with no strategy will be hyperliquid again"),
        "{text}"
    );
    click(cx, window, "strategy-edit-confirm");
    assert_eq!(
        *asked.writes.borrow(),
        vec![Write::Rename {
            account: main_account(),
            from: "hyperliquid".into(),
            to: "trend".into(),
        }]
    );
}

#[gpui_kit::test]
fn an_orders_history_lists_both_moves(cx: &mut TestAppContext) {
    let (window, view, _, _, _dir) = wallet(cx, true);
    into_fills(cx, window, &view);
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("strategy-fill-history", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    on_view(cx, window, &view, |v, _, cx| {
        v.set_label_history(
            "501".into(),
            Ok(vec![
                LabelChange {
                    strategy: Some("trend".into()),
                    from: "hyperliquid".into(),
                    by: "controlboard".into(),
                    at_micros: 1,
                },
                LabelChange {
                    strategy: Some("momentum".into()),
                    from: "trend".into(),
                    by: "operator".into(),
                    at_micros: 2,
                },
            ]),
            cx,
        )
    });
    assert!(finds(cx, window, "label-history"));
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find(("label-change", 0usize)).is_some());
        assert!(window.try_find(("label-change", 1usize)).is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn galata_markets_away_changes_nothing_shown(cx: &mut TestAppContext) {
    let (window, view, asked, _, _dir) = wallet(cx, true);
    into_fills(cx, window, &view);
    asked
        .write_answers
        .borrow_mut()
        .push_back(Err("galata-markets did not answer.".into()));
    cx.update_window(window.into(), |_, window, cx| {
        window.click(("strategy-fill-select", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    click(cx, window, "strategy-move");
    type_edit(cx, window, &view, "trend");
    click(cx, window, "strategy-edit-confirm");
    assert_eq!(
        says(cx, window, &view),
        "Not changed: galata-markets did not answer."
    );
    cx.update_window(window.into(), |_, _, cx| {
        let v = view.read(cx);
        // Still as galata-markets last stated, and still chosen to retry.
        assert_eq!(v.strategies().unwrap().rows[0].name, "hyperliquid");
        assert!(v.drill().selected.contains("501"));
    })
    .unwrap();
}

// ---- the ticket (4.3) ---------------------------------------------------------------

/// A $100 market buy of HYPE, with `strategy` typed, confirmed.
fn place(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    view: &Entity<Portfolio>,
    strategy: &str,
) {
    let strategy = strategy.to_string();
    on_view(cx, window, view, move |v, w, cx| {
        v.open_ticket(galata_desk_core::market::MarketId::new("HYPE"), true, w, cx);
        v.type_ticket("100", "", w, cx);
        v.type_ticket_strategy(&strategy, w, cx);
    });
    click(cx, window, "dialog-confirm");
}

#[gpui_kit::test]
fn an_empty_strategy_is_the_venues_and_stores_nothing(cx: &mut TestAppContext) {
    let (window, view, asked, staged, _dir) = wallet(cx, true);
    place(cx, window, &view, "");
    assert_eq!(staged.placed.borrow().len(), 1);
    assert!(asked.stores.borrow().is_empty());
}

#[gpui_kit::test]
fn a_chosen_strategy_is_stored_under_the_orders_client_id_before_it_is_sent(
    cx: &mut TestAppContext,
) {
    let (window, view, asked, staged, _dir) = wallet(cx, true);
    place(cx, window, &view, "trend");
    let placed = staged.placed.borrow();
    let stores = asked.stores.borrow();
    assert_eq!(placed.len(), 1);
    assert_eq!(
        *stores,
        vec![(
            main_account(),
            placed[0].client_id.hex(),
            "trend".to_string()
        )]
    );
    drop((placed, stores));
    assert!(finds(cx, window, "ticket-strategy-stored"));
}

#[gpui_kit::test]
fn with_galata_markets_away_the_order_is_still_sent_and_stored_again(cx: &mut TestAppContext) {
    let (window, view, asked, staged, _dir) = wallet(cx, true);
    asked
        .store_answers
        .borrow_mut()
        .push_back(Err("galata-markets did not answer within 3 seconds.".into()));
    place(cx, window, &view, "trend");
    assert_eq!(staged.placed.borrow().len(), 1, "sent anyway");
    assert!(finds(cx, window, "ticket-strategy-failed"));
    // Storing again, under the same client id.
    click(cx, window, "ticket-strategy-retry");
    let stores = asked.stores.borrow();
    assert_eq!(stores.len(), 2);
    assert_eq!(stores[0].1, stores[1].1);
    drop(stores);
    assert!(finds(cx, window, "ticket-strategy-stored"));
}

#[gpui_kit::test]
fn an_unlinked_wallet_places_under_the_venues_name_and_says_so(cx: &mut TestAppContext) {
    let (window, view, asked, staged, _dir) = wallet(cx, false);
    on_view(cx, window, &view, |v, w, cx| {
        v.open_ticket(galata_desk_core::market::MarketId::new("HYPE"), true, w, cx);
        v.type_ticket("100", "", w, cx);
    });
    assert!(finds(cx, window, "ticket-strategy-unlinked"));
    click(cx, window, "dialog-confirm");
    assert_eq!(staged.placed.borrow().len(), 1);
    assert!(asked.stores.borrow().is_empty());
}

// ---- the link (3.1) -----------------------------------------------------------------

/// Open the app connected, with a galata-markets address and token saved.
fn open_with_markets(
    cx: &mut TestAppContext,
) -> (
    WindowHandle<Root>,
    Entity<crate::desk::Desk>,
    tempfile::TempDir,
) {
    let (window, desk, dir) = super::watcher::open_tall(cx);
    let settings = super::watcher::open_settings_page(cx, window, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        settings.update(cx, |view, cx| {
            view.set_markets_text("http://100.64.0.7:8780", "test-markets-token", window, cx);
            view.click_save_markets(window, cx);
        });
        window.render_frame(cx);
        window.click("settings-done", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
    (window, desk, dir)
}

#[gpui_kit::test]
fn the_wallet_is_linked_in_settings_and_its_strategies_follow(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with_markets(cx);
    let settings = super::watcher::open_settings_page(cx, window, &desk);
    cx.update_window(window.into(), |_, window, cx| {
        settings.update(cx, |s, cx| {
            s.set_real_accounts(
                Ok(vec![
                    RealAccount {
                        account: main_account(),
                        name: None,
                    },
                    RealAccount {
                        account: account("derive-xyz", "acct_s1"),
                        name: Some("Options".into()),
                    },
                ]),
                cx,
            )
        });
        window.render_frame(cx);
        assert!(window.try_find("wallet-linked").is_some());
        window.click(("link-wallet", 0usize), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(settings.read(cx).linked(), Some(&main_account()));
        // Kept on this machine, for this wallet.
        let core = crate::Core::get(cx);
        let wallet = core.store.account().unwrap().address;
        assert_eq!(core.store.link(&wallet), Some(main_account()));
        // The wallet's portfolio reads its strategies under it now.
        let view = desk.read(cx).portfolio_view().unwrap();
        assert!(view.read(cx).offers_strategies());
        assert_eq!(view.read(cx).strategy_account(), Some(main_account()));
    })
    .unwrap();
    // Unlinked: no Strategies tab for the wallet.
    cx.update_window(window.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("unlink-wallet", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window.into(), |_, _, cx| {
        let view = desk.read(cx).portfolio_view().unwrap();
        assert!(!view.read(cx).offers_strategies());
    })
    .unwrap();
}
