//! A position's take-profit and stop-loss on the Positions tab of an open
//! environment (`order-actions`): a new level is one request on the
//! position's own account with no size of its own, so it covers the whole
//! position; a level is moved by amending the desk's own order in place and
//! removed by cancelling it; a level the desk did not place is shown and
//! left as it is. Each change is confirmed first, naming the account and the
//! environment.
//!
//! Nothing in a test reaches a galata-markets or a venue. Names and figures
//! are invented.

use std::rc::Rc;

use galata_desk_core::feed::{Section, Snapshot};
use galata_desk_core::market::MarketId;
use galata_desk_core::markets::hand::{Act, Acted, Placed, Refuser};
use galata_desk_core::model::Side;
use galata_desk_core::model::{Holdings, OrderRow, PositionRow};
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use super::book_orders::{click, d, limit};
use super::book_positions::{Staged as Placing, facts, position};
use super::ticket_accounts::account;
use crate::book::{Book, Tab};
use crate::desk::{Desk, Room};

type Changing = super::book_orders::Staged;

struct Opened {
    window: WindowHandle<Root>,
    book: Entity<Book>,
    desk: Entity<Desk>,
    placing: Rc<Placing>,
    changing: Rc<Changing>,
    _dir: tempfile::TempDir,
}

/// A take-profit (`tp`) or a stop-loss of the desk's own on `NVDA`, known by
/// `d-<oid>`, at `price`: as the account's orders list it, and as the
/// execution route lists the desk's own.
fn level(oid: u64, tp: bool, price: &str) -> (OrderRow, serde_json::Value) {
    let (mut row, mut own) = limit(oid, "NVDA");
    row.kind = if tp {
        "Take Profit Market"
    } else {
        "Stop Market"
    }
    .into();
    row.side = Side::Sell;
    row.trigger = Some(format!(
        "Price {} {price}",
        if tp { "above" } else { "below" }
    ));
    row.trigger_px = Some(d(price));
    row.reduce_only = true;
    row.tif = None;
    own["side"] = "ask".into();
    own["type"] = if tp { "take_profit" } else { "stop_loss" }.into();
    own["trigger_price"] = price.into();
    (row, own)
}

/// Production open on its Positions tab, holding `positions`, with
/// `listed` resting on the account.
fn open(
    cx: &mut TestAppContext,
    positions: Vec<PositionRow>,
    listed: Vec<(OrderRow, serde_json::Value)>,
) -> Opened {
    let (rows, own): (Vec<_>, Vec<_>) = listed.into_iter().unzip();
    let ((window, book, changing, dir), desk) = super::book_orders::open_listing_desk(
        cx,
        rows.clone(),
        serde_json::from_value(serde_json::Value::Array(own)).unwrap(),
    );
    let placing = Rc::new(Placing::default());
    let closer = placing.closer();
    cx.update(|cx| {
        book.update(cx, |view, cx| {
            view.set_snapshot(
                Snapshot {
                    holdings: Section {
                        data: Some(Holdings {
                            positions,
                            ..Holdings::default()
                        }),
                        fetched_at: None,
                        error: None,
                    },
                    orders: Section {
                        data: Some(rows),
                        fetched_at: None,
                        error: None,
                    },
                    ..Snapshot::default()
                },
                cx,
            );
            view.set_closer(closer);
            view.set_tab(Tab::Positions, cx);
        })
    });
    Opened {
        window,
        book,
        desk,
        placing,
        changing,
        _dir: dir,
    }
}

fn long_nvda() -> PositionRow {
    // Long 10, entered at 152, marked at 154.
    let mut p = position("acct", "NVDA", "10", "154");
    p.entry = d("152");
    p
}

impl Opened {
    fn press(&self, cx: &mut TestAppContext, market: &str) {
        let book = self.book.clone();
        super::book_positions::press(cx, self.window, &book, "edit-tpsl", market);
    }

    fn read_market(&self, cx: &mut TestAppContext, mid: &str) {
        let read = facts(mid);
        cx.update(|cx| {
            self.book
                .update(cx, |view, cx| view.set_tpsl_facts(read, cx))
        });
    }

    fn type_levels(&self, cx: &mut TestAppContext, tp: &str, sl: &str) {
        cx.update_window(self.window.into(), |_, window, cx| {
            self.book
                .update(cx, |view, cx| view.type_tpsl(tp, sl, window, cx));
        })
        .unwrap();
    }

    fn said(&self, cx: &mut TestAppContext) -> crate::book::Confirming {
        cx.update(|cx| self.book.read(cx).setting_tpsl(cx))
            .expect("the form is open")
    }

    fn cell(&self, cx: &mut TestAppContext, market: &str) -> (String, Option<bool>) {
        let (_, text, usable) = cx
            .update(|cx| self.book.read(cx).tpsl_cells())
            .into_iter()
            .find(|c| c.0 == market)
            .expect("the position is listed");
        (text, usable)
    }

    /// Each placement sent: its account, market, kind and trigger price,
    /// and whatever else it states.
    fn placed(&self) -> Vec<String> {
        self.placing
            .sent
            .borrow()
            .iter()
            .map(|sent| {
                let o = &sent.order;
                assert!(!o.client_order_id.is_empty(), "each carries an id");
                let mut text = format!(
                    "{}/{} {} {} at {}",
                    sent.venue,
                    sent.alias,
                    o.ticker,
                    o.kind.as_deref().unwrap_or("limit"),
                    o.trigger_price.as_deref().unwrap_or("?")
                );
                for (field, stated) in [
                    ("size", &o.size),
                    ("price", &o.price),
                    ("side", &o.side),
                    ("time in force", &o.time_in_force),
                ] {
                    if stated.is_some() {
                        text.push_str(&format!(" with a {field}"));
                    }
                }
                text
            })
            .collect()
    }

    /// Each cancel or amendment sent, by the order's id.
    fn changed(&self) -> Vec<(String, Act)> {
        self.changing
            .sent
            .borrow()
            .iter()
            .map(|c| {
                assert_eq!(
                    (c.venue.as_str(), c.alias.as_str()),
                    ("hyperliquid", "acct")
                );
                (c.id.clone(), c.act.clone())
            })
            .collect()
    }

    fn reported(&self, cx: &mut TestAppContext) -> Option<(String, bool)> {
        cx.update(|cx| self.book.read(cx).order_reported())
    }
}

#[gpui_kit::test]
fn setting_both_sends_one_request_each_covering_the_whole_position(cx: &mut TestAppContext) {
    let o = open(cx, vec![long_nvda()], Vec::new());
    assert_eq!(
        o.cell(cx, "NVDA"),
        ("\u{2013} / \u{2013}".into(), Some(true))
    );
    o.press(cx, "NVDA");
    // It waits for the market to be read before a price can be checked.
    o.type_levels(cx, "160", "148");
    let said = o.said(cx);
    assert_eq!(said.title, "Take-profit and stop-loss");
    assert_eq!(said.problem.as_deref(), Some("Reading the market\u{2026}"));
    assert!(!said.can_send);
    o.read_market(cx, "154");
    let said = o.said(cx);
    assert!(said.can_send, "{said:?}");
    assert_eq!(
        said.lines,
        [
            "Position: Long 10 NVDA, entered at 152",
            "Place a take-profit at 160: an estimated profit of $80.00",
            "Place a stop-loss at 148: an estimated loss of $40.00",
            "Each covers the whole position, whatever its size when it triggers, and closes it at market.",
            "Account: hyperliquid/acct",
            "Environment: production, which trades real accounts",
        ]
    );
    assert!(o.placed().is_empty(), "nothing is sent before confirming");
    // Each rests at the venue, waiting for its price.
    o.placing
        .answers
        .borrow_mut()
        .extend([Placed::Resting, Placed::Resting]);
    click(cx, o.window, "dialog-confirm");
    // Two requests on the position's own account, each with no size, side,
    // price or time in force of its own.
    assert_eq!(
        o.placed(),
        [
            "hyperliquid/acct NVDA take_profit at 160",
            "hyperliquid/acct NVDA stop_loss at 148",
        ]
    );
    assert!(o.changed().is_empty());
    assert_eq!(
        o.reported(cx),
        Some((
            "NVDA: Take-profit at 160 placed: it waits for its price. Stop-loss at 148 placed: it waits for its price.".into(),
            false
        ))
    );
    // Once the venue lists them, the column shows both.
    let (rows, own): (Vec<_>, Vec<_>) = [level(5, true, "160"), level(6, false, "148")]
        .into_iter()
        .unzip();
    cx.update(|cx| {
        o.book.update(cx, |view, cx| {
            view.set_listed_orders(rows, cx);
            view.set_own_orders(
                "hyperliquid",
                "acct",
                serde_json::from_value(serde_json::Value::Array(own)).unwrap(),
                cx,
            );
        })
    });
    assert_eq!(o.cell(cx, "NVDA"), ("160 / 148".into(), Some(true)));
}

#[gpui_kit::test]
fn after_a_partial_close_the_stop_still_covers_what_is_left(cx: &mut TestAppContext) {
    let o = open(cx, vec![long_nvda()], vec![level(6, false, "148")]);
    assert_eq!(o.cell(cx, "NVDA"), ("\u{2013} / 148".into(), Some(true)));
    // Half is closed: the stop has no size of its own and stays listed.
    let mut half = long_nvda();
    half.size = d("5");
    cx.update(|cx| {
        o.book.update(cx, |view, cx| {
            let mut snapshot = Snapshot::default();
            snapshot.holdings.data = Some(Holdings {
                positions: vec![half],
                ..Holdings::default()
            });
            snapshot.orders.data = Some(vec![level(6, false, "148").0]);
            view.set_snapshot(snapshot, cx);
        })
    });
    assert_eq!(o.cell(cx, "NVDA"), ("\u{2013} / 148".into(), Some(true)));
    o.press(cx, "NVDA");
    o.read_market(cx, "154");
    o.type_levels(cx, "", "149");
    let said = o.said(cx);
    assert_eq!(said.lines[0], "Position: Long 5 NVDA, entered at 152");
    assert!(said.lines.contains(
        &"Each covers the whole position, whatever its size when it triggers, and closes it at market."
            .to_string()
    ));
}

#[gpui_kit::test]
fn clearing_the_take_profit_cancels_it_and_leaves_the_stop(cx: &mut TestAppContext) {
    let o = open(
        cx,
        vec![long_nvda()],
        vec![level(5, true, "160"), level(6, false, "148")],
    );
    o.press(cx, "NVDA");
    // The form starts from what rests.
    assert_eq!(
        cx.update(|cx| o.book.read(cx).tpsl_typed(cx)),
        Some(("160".into(), "148".into()))
    );
    o.read_market(cx, "154");
    o.type_levels(cx, "", "148");
    let said = o.said(cx);
    assert!(
        said.lines
            .contains(&"Remove the take-profit at 160".to_string())
    );
    click(cx, o.window, "dialog-confirm");
    assert_eq!(o.changed(), [("d-5".to_string(), Act::Cancel)]);
    assert!(o.placed().is_empty());
    assert_eq!(
        o.reported(cx),
        Some(("NVDA: Take-profit removed.".into(), false))
    );
}

#[gpui_kit::test]
fn moving_the_stop_amends_it_in_place_and_cancels_nothing(cx: &mut TestAppContext) {
    let o = open(
        cx,
        vec![long_nvda()],
        vec![level(5, true, "160"), level(6, false, "148")],
    );
    o.press(cx, "NVDA");
    o.read_market(cx, "154");
    o.type_levels(cx, "160", "150");
    let said = o.said(cx);
    assert!(said.lines.contains(
        &"Move the stop-loss from 148 to 150, in place: an estimated loss of $20.00".to_string()
    ));
    click(cx, o.window, "dialog-confirm");
    // One request amends the existing stop-loss; no cancel, no placement.
    assert_eq!(
        o.changed(),
        [(
            "d-6".to_string(),
            Act::Amend {
                price: Some("150".into()),
                size: None
            }
        )]
    );
    assert!(o.placed().is_empty());
    assert_eq!(
        o.reported(cx),
        Some(("NVDA: Stop-loss moved to 150.".into(), false))
    );
}

#[gpui_kit::test]
fn the_estimate_is_shown_as_a_level_is_typed(cx: &mut TestAppContext) {
    let o = open(cx, vec![long_nvda()], Vec::new());
    o.press(cx, "NVDA");
    o.read_market(cx, "154");
    o.type_levels(cx, "", "148");
    assert_eq!(
        cx.update(|cx| o.book.read(cx).tpsl_estimates(cx)),
        ["Stop-loss at 148: an estimated loss of $40.00"]
    );
}

#[gpui_kit::test]
fn a_level_on_the_wrong_side_of_the_mark_cannot_be_sent(cx: &mut TestAppContext) {
    let o = open(cx, vec![long_nvda()], Vec::new());
    o.press(cx, "NVDA");
    o.read_market(cx, "154");
    o.type_levels(cx, "", "156");
    let said = o.said(cx);
    assert_eq!(
        said.problem.as_deref(),
        Some("Stop-loss: A stop-loss for a long must be below the mark.")
    );
    assert!(!said.can_send);
    click(cx, o.window, "dialog-confirm");
    assert!(o.placed().is_empty());
    // Nothing typed is nothing to send.
    o.type_levels(cx, "", "");
    assert_eq!(o.said(cx).problem.as_deref(), Some("Nothing is changed."));
}

#[gpui_kit::test]
fn a_take_profit_below_the_mark_is_accepted_for_a_short(cx: &mut TestAppContext) {
    let o = open(cx, vec![position("acct", "NVDA", "-10", "154")], Vec::new());
    o.press(cx, "NVDA");
    o.read_market(cx, "154");
    o.type_levels(cx, "150", "");
    let said = o.said(cx);
    assert!(said.can_send, "{said:?}");
    click(cx, o.window, "dialog-confirm");
    assert_eq!(o.placed(), ["hyperliquid/acct NVDA take_profit at 150"]);
}

#[gpui_kit::test]
fn a_level_the_desk_did_not_place_is_shown_and_left_as_it_is(cx: &mut TestAppContext) {
    // A stop placed at the venue, outside galata.
    let (mut outside, _) = level(7, false, "140");
    outside.client_id = None;
    let o = open(cx, vec![long_nvda()], Vec::new());
    cx.update(|cx| {
        o.book
            .update(cx, |view, cx| view.set_listed_orders(vec![outside], cx))
    });
    assert_eq!(o.cell(cx, "NVDA"), ("\u{2013} / 140".into(), Some(true)));
    o.press(cx, "NVDA");
    o.read_market(cx, "154");
    o.type_levels(cx, "160", "");
    let said = o.said(cx);
    assert!(said.lines.contains(
        &"Stop-loss at 140, placed by placed outside galata: it is not the desk\u{2019}s and is left as it is."
            .to_string()
    ));
    click(cx, o.window, "dialog-confirm");
    // The take-profit is placed; the stop is neither cancelled nor changed.
    assert_eq!(o.placed(), ["hyperliquid/acct NVDA take_profit at 160"]);
    assert!(o.changed().is_empty());
}

#[gpui_kit::test]
fn each_outcome_is_said_with_who_refused(cx: &mut TestAppContext) {
    let o = open(cx, vec![long_nvda()], vec![level(6, false, "148")]);
    o.placing.answers.borrow_mut().push_back(Placed::Refused {
        by: Refuser::Markets,
        reason: "halted: hyperliquid/acct is halted".into(),
    });
    o.changing
        .answers
        .borrow_mut()
        .push_back(Acted::Unknown("galata-markets did not answer".into()));
    o.press(cx, "NVDA");
    o.read_market(cx, "154");
    o.type_levels(cx, "160", "150");
    click(cx, o.window, "dialog-confirm");
    let (text, problem) = o.reported(cx).expect("said");
    assert!(problem);
    assert!(
        text.contains("galata-markets refused the take-profit: halted: hyperliquid/acct is halted"),
        "{text}"
    );
    assert!(
        text.contains(
            "Move the stop-loss from 148 to 150, in place: no answer from galata-markets"
        ),
        "{text}"
    );
}

#[gpui_kit::test]
fn an_algo_or_halted_accounts_levels_cannot_be_changed(cx: &mut TestAppContext) {
    let o = open(
        cx,
        vec![long_nvda(), position("acct_s3", "ETH", "2", "2000")],
        Vec::new(),
    );
    assert_eq!(o.cell(cx, "ETH").1, Some(false));
    o.press(cx, "ETH");
    assert_eq!(cx.update(|cx| o.book.read(cx).setting_tpsl(cx)), None);
    // The account is halted: the form says so and cannot send.
    o.press(cx, "NVDA");
    o.read_market(cx, "154");
    o.type_levels(cx, "160", "");
    cx.update(|cx| {
        o.book.update(cx, |view, cx| {
            view.set_exec_accounts(vec![account("hyperliquid", "acct", "shared", true)], cx)
        })
    });
    let said = o.said(cx);
    assert_eq!(said.problem.as_deref(), Some("The account is halted."));
    assert!(!said.can_send);
    assert_eq!(o.cell(cx, "NVDA").1, Some(false));
    click(cx, o.window, "dialog-confirm");
    assert!(o.placed().is_empty());
}

#[gpui_kit::test]
fn the_markets_panels_set_tp_sl_opens_the_portfolio_sections_form(cx: &mut TestAppContext) {
    let o = open(cx, vec![long_nvda()], Vec::new());
    let held = cx.update(|cx| o.desk.read(cx).environment_account());
    let nvda = MarketId::new("NVDA");
    cx.update_window(o.window.into(), |_, window, cx| {
        o.desk
            .update(cx, |desk, cx| desk.show_room(Room::Markets, cx));
        held.update(cx, |held, cx| held.open_tpsl(&nvda, window, cx));
    })
    .unwrap();
    cx.run_until_parked();
    let said = o.said(cx);
    assert_eq!(said.lines[0], "Position: Long 10 NVDA, entered at 152");
    assert_eq!(
        cx.update(|cx| o.desk.read(cx).room()),
        Some(Room::Portfolio)
    );
    // Backing out sends nothing.
    cx.update(|cx| o.book.update(cx, |view, cx| view.keep_tpsl(cx)));
    assert!(o.placed().is_empty());
    assert!(o.changed().is_empty());
}
