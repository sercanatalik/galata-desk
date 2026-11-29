//! Paper accounts (`add-paper-trading`, `paper-desk`): shown in place of the
//! connected account, marked as paper wherever they are, and traded through
//! galata-markets, never through the gate. Nothing in a test reaches
//! galata-markets: the desk is given its paper accounts directly.

use galata_desk_core::market::MarketId;
use galata_desk_core::paper::PaperAccount;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{AppContext, Entity, TestAppContext, WindowHandle, base::Root};

use super::watcher::{open_settings_page, open_tall};
use crate::desk::{Desk, Section};
use crate::portfolio::Portfolio;

const MARKETS: &str = "http://100.64.0.7:8780";
const TOKEN: &str = "test-markets-token";

fn redraw(cx: &mut TestAppContext, window: WindowHandle<Root>) {
    cx.run_until_parked();
    cx.update_window(window.into(), |_, window, cx| window.render_frame(cx))
        .unwrap();
}

/// Open the app connected, with galata-markets saved when `saved`, and the
/// paper account `alpha` served to it.
fn open_with_paper(
    cx: &mut TestAppContext,
    saved: bool,
) -> (WindowHandle<Root>, Entity<Desk>, tempfile::TempDir) {
    let (window, desk, dir) = open_tall(cx);
    if saved {
        let settings = open_settings_page(cx, window, &desk);
        cx.update_window(window.into(), |_, window, cx| {
            settings.update(cx, |view, cx| {
                view.set_markets_text(MARKETS, TOKEN, window, cx);
                view.click_save_markets(window, cx);
            });
            window.render_frame(cx);
            window.click("settings-done", cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(window.into(), |_, _, cx| {
            desk.update(cx, |desk, cx| {
                desk.set_paper_accounts(
                    vec![PaperAccount {
                        alias: "alpha".into(),
                        epoch: 1,
                    }],
                    cx,
                )
            });
        })
        .unwrap();
    }
    redraw(cx, window);
    (window, desk, dir)
}

fn show(
    cx: &mut TestAppContext,
    window: WindowHandle<Root>,
    desk: &Entity<Desk>,
    alias: Option<&str>,
) -> Entity<Portfolio> {
    cx.update_window(window.into(), |_, window, cx| {
        desk.update(cx, |desk, cx| {
            desk.show_account(alias.map(str::to_string), window, cx)
        });
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, _, cx| {
        desk.read(cx).portfolio_view().unwrap()
    })
    .unwrap()
}

#[gpui_kit::test]
fn without_galata_markets_no_paper_account_is_offered(cx: &mut TestAppContext) {
    let (window, _desk, _dir) = open_with_paper(cx, false);
    cx.update_window(window.into(), |_, window, _| {
        assert!(
            window.try_find("paper-unavailable").is_some(),
            "the desk says paper trading needs galata-markets"
        );
        assert!(window.try_find("account-picker").is_none());
        assert!(window.try_find("paper-badge").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_paper_account_is_chosen_and_marked_paper(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with_paper(cx, true);
    cx.update_window(window.into(), |_, window, _| {
        assert!(window.try_find("paper-unavailable").is_none());
        assert!(
            window.try_find("paper-badge").is_none(),
            "the wallet is shown first"
        );
    })
    .unwrap();

    // Chosen in the picker: the wallet, then each paper account.
    cx.update_window(window.into(), |_, window, cx| {
        window.within("account-picker").click(1usize, cx);
    })
    .unwrap();
    redraw(cx, window);
    let view = cx
        .update_window(window.into(), |_, _, cx| {
            desk.read(cx).portfolio_view().unwrap()
        })
        .unwrap();
    cx.update_window(window.into(), |_, window, cx| {
        let portfolio = view.read(cx);
        assert_eq!(
            portfolio.paper().map(|p| p.label.as_str()),
            Some("paper/alpha")
        );
        // No key is saved, and the paper account acts anyway: the gate, which
        // would need one, is not what acts for it.
        assert_eq!(portfolio.acting_as(), (true, Some("paper/alpha".into())));
        assert!(
            window.try_find("paper-badge").is_some(),
            "PAPER in the title"
        );
        assert!(
            window.try_find("paper-account").is_some(),
            "named paper/alpha"
        );
        assert_eq!(desk.read(cx).section(), Some(Section::Portfolio));
    })
    .unwrap();

    // History reads the connected wallet's own history, so it is not offered
    // beside a paper account: the fourth section is Risk.
    cx.update_window(window.into(), |_, window, cx| {
        window.within("sections").click(3usize, cx);
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, _, cx| {
        assert_eq!(desk.read(cx).section(), Some(Section::Risk));
    })
    .unwrap();
}

#[gpui_kit::test]
fn the_paper_ticket_names_the_account_and_its_strategy(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with_paper(cx, true);
    let view = show(cx, window, &desk, Some("alpha"));
    cx.update_window(window.into(), |_, window, cx| {
        view.update(cx, |v, cx| {
            v.open_ticket(MarketId::new("HYPE"), true, window, cx)
        });
    })
    .unwrap();
    redraw(cx, window);
    cx.update_window(window.into(), |_, window, cx| {
        assert!(view.read(cx).ticket_open().is_some());
        assert!(
            window.try_find("ticket-paper-badge").is_some(),
            "the ticket says PAPER"
        );
        assert!(
            window.try_find("ticket-strategy-default").is_some(),
            "and that an empty strategy is the venue's name"
        );
        assert!(
            window.try_find("ticket-tpsl").is_none(),
            "a paper order takes no take-profit or stop-loss"
        );
        assert_eq!(view.read(cx).ticket_strategy_text(cx), Some(String::new()));
    })
    .unwrap();
}

#[gpui_kit::test]
fn switching_back_returns_to_the_wallet_and_its_gate(cx: &mut TestAppContext) {
    let (window, desk, _dir) = open_with_paper(cx, true);
    let paper = show(cx, window, &desk, Some("alpha"));
    cx.update_window(window.into(), |_, window, cx| {
        paper.update(cx, |v, cx| {
            v.open_ticket(MarketId::new("HYPE"), true, window, cx)
        });
    })
    .unwrap();
    redraw(cx, window);

    let wallet = show(cx, window, &desk, None);
    cx.update_window(window.into(), |_, window, cx| {
        let portfolio = wallet.read(cx);
        assert!(portfolio.paper().is_none());
        assert!(
            portfolio.ticket_open().is_none(),
            "the paper ticket is not carried over"
        );
        // The gate again: with no key saved, nothing can be placed.
        assert!(!portfolio.acting_as().0);
        assert!(window.try_find("paper-badge").is_none());
        assert!(window.try_find("paper-account").is_none());
    })
    .unwrap();
}
