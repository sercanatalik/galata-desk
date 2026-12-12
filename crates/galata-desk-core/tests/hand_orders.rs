//! An order by hand through the stand-in galata-markets (`order-actions`):
//! every order under its own id, the same id placing once, and the outcome
//! read by id. Names and figures are invented.

use std::time::Duration;

use galata_desk_core::markets::exec::NewOrder;
use galata_desk_core::markets::hand::{
    self, Act, Acted, Answered, Change, HandOrder, Placed, Refuser,
};
use galata_desk_core::markets::{Address, Client};
use galata_desk_core::standin::StandIn;

const QUICK: [Duration; 2] = [Duration::from_millis(5), Duration::from_millis(5)];

fn order(id: &str, price: &str) -> HandOrder {
    HandOrder {
        venue: "hyperliquid".into(),
        alias: "acct".into(),
        order: NewOrder {
            client_order_id: id.into(),
            ticker: "BTC".into(),
            side: Some("buy".into()),
            size: Some("0.01".into()),
            price: Some(price.into()),
            time_in_force: Some("gtc".into()),
            strategy: Some("trend".into()),
            ..NewOrder::default()
        },
    }
}

#[tokio::test]
async fn two_orders_are_each_sent_with_their_own_id_and_both_accepted() {
    let lab = StandIn::start("lab").await;
    let first = hand::place(&lab.client(), &order("id-one", "90000"), &QUICK).await;
    let second = hand::place(&lab.client(), &order("id-two", "91000"), &QUICK).await;
    for answered in [first, second] {
        assert_eq!(
            answered,
            Answered {
                placed: Placed::Resting,
                repeat: false
            }
        );
    }
    assert_eq!(lab.order_status("id-one").as_deref(), Some("open"));
    assert_eq!(lab.order_status("id-two").as_deref(), Some("open"));
    // One request to place each, carrying its id and its strategy, and the
    // outcome read by that id.
    let placed: Vec<_> = lab
        .writes()
        .into_iter()
        .map(|w| w.body.unwrap()["client_order_id"].clone())
        .collect();
    assert_eq!(placed, ["id-one", "id-two"]);
    assert_eq!(lab.writes()[0].body.as_ref().unwrap()["strategy"], "trend");
    assert!(
        lab.asked()
            .iter()
            .any(|a| a.path == "/v1/exec/hyperliquid/acct/orders/id-one")
    );
}

#[tokio::test]
async fn an_order_sent_again_under_the_same_id_places_one_and_says_it_is_a_repeat() {
    let lab = StandIn::start("lab").await;
    let first = hand::place(&lab.client(), &order("id-one", "90000"), &QUICK).await;
    assert!(!first.repeat);
    // Its answer was lost, so it is sent again.
    let again = hand::place(&lab.client(), &order("id-one", "90000"), &QUICK).await;
    assert_eq!(
        again,
        Answered {
            placed: Placed::Resting,
            repeat: true
        }
    );
    let open = lab
        .client()
        .open_orders("hyperliquid", "acct")
        .await
        .unwrap();
    assert_eq!(open.orders.len(), 1, "one order rests");
}

#[tokio::test]
async fn the_outcome_is_what_galata_markets_states_for_the_id() {
    let lab = StandIn::start("lab").await;
    // Filled by the time it is read.
    let client = lab.client();
    let placing = order("id-one", "90000");
    let filled = {
        let waits = [Duration::from_millis(60)];
        let reading = hand::place(&client, &placing, &waits);
        let filling = async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            lab.set_order_status("id-one", "filled");
        };
        tokio::join!(reading, filling).0
    };
    assert!(matches!(filled.placed, Placed::Filled { .. }), "{filled:?}");

    // Refused by galata-markets before it is stored: a halted account.
    lab.halt(true);
    let refused = hand::place(&lab.client(), &order("id-two", "90000"), &QUICK).await;
    assert_eq!(
        refused.placed,
        Placed::Refused {
            by: Refuser::Markets,
            reason: "halted: hyperliquid/acct is halted".into()
        }
    );
    assert_eq!(lab.order_status("id-two"), None, "nothing was stored");
}

#[tokio::test]
async fn no_answer_is_unknown_after_the_order_was_sent_twice_under_one_id() {
    // Nothing listens here.
    let nowhere = Client::new(Address::on_this_mac(9));
    let answered = hand::place(&nowhere, &order("id-one", "90000"), &QUICK).await;
    assert!(
        matches!(answered.placed, Placed::Unknown(_)),
        "{answered:?}"
    );
}

#[tokio::test]
async fn a_markets_size_step_and_mid_are_read_from_galata_markets() {
    let lab = StandIn::start("lab").await;
    let listed = lab.client().instruments("hyperliquid").await.unwrap();
    assert_eq!(hand::asset(&listed, "BTC").map(|a| a.sz_decimals), Some(3));
    assert_eq!(
        hand::mid(&lab.client(), "hyperliquid", "BTC").await,
        Ok(Some("100000".parse().unwrap()))
    );
    assert_eq!(
        hand::mid(&lab.client(), "hyperliquid", "NONE").await,
        Ok(None)
    );
}

fn to(id: &str, act: Act) -> Change {
    Change {
        venue: "hyperliquid".into(),
        alias: "acct".into(),
        id: id.into(),
        act,
    }
}

#[tokio::test]
async fn an_order_of_the_desks_is_amended_and_cancelled_by_its_id() {
    let lab = StandIn::start("lab").await;
    let client = lab.client();
    hand::place(&client, &order("id-one", "90000"), &QUICK).await;

    // The price changes; the size, left out, is kept.
    let amended = hand::change(
        &client,
        &to(
            "id-one",
            Act::Amend {
                price: Some("89500".into()),
                size: None,
            },
        ),
        &QUICK,
    )
    .await;
    assert_eq!(amended, Acted::Done);
    let now = client.order("hyperliquid", "acct", "id-one").await.unwrap();
    assert_eq!(
        (now.price.as_deref(), now.size.as_deref()),
        (Some("89500"), Some("0.01"))
    );
    let sent = lab.writes();
    let patch = sent.iter().find(|w| w.method == "PATCH").unwrap();
    assert_eq!(patch.path, "/v1/exec/hyperliquid/acct/orders/id-one");
    assert_eq!(patch.body, Some(serde_json::json!({"price": "89500"})));

    assert_eq!(
        hand::change(&client, &to("id-one", Act::Cancel), &QUICK).await,
        Acted::Done
    );
    assert_eq!(lab.order_status("id-one").as_deref(), Some("cancelled"));

    // Cancelled already: galata-markets refuses, and says why.
    assert_eq!(
        hand::change(&client, &to("id-one", Act::Cancel), &QUICK).await,
        Acted::Refused {
            by: Refuser::Markets,
            reason: "the order is cancelled".into()
        }
    );
}

#[tokio::test]
async fn a_change_with_no_answer_is_unknown_once_the_order_cannot_be_read_either() {
    let nowhere = Client::new(Address::on_this_mac(9));
    assert!(matches!(
        hand::change(&nowhere, &to("id-one", Act::Cancel), &QUICK).await,
        Acted::Unknown(_)
    ));
}
