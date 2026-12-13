//! A market's funding rate over time against the stand-in galata-markets
//! (`desk-data-source`): the funding tape read as JSON, a long window asked
//! in parts, a tape that begins inside the window, a market the tape holds
//! nothing for, and a part that could not be read. Names and figures are
//! invented.

use galata_desk_core::book_funding::rate_history;
use galata_desk_core::funding::history::{HOUR_MS, Resolution};
use galata_desk_core::markets::MarketsError;
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::standin::{FUNDING_TAPE_STARTS_MICROS, StandIn, funding_tape_rate};
use serde_json::json;

const HOUR: i64 = 3_600_000_000;
const DAY: i64 = 24 * HOUR;

fn dec(text: &str) -> Decimal {
    text.parse().unwrap()
}

fn tape_requests(lab: &StandIn) -> Vec<String> {
    lab.asked()
        .into_iter()
        .filter(|asked| asked.path.starts_with("/v1/tape/funding"))
        .map(|asked| asked.path)
        .collect()
}

#[tokio::test]
async fn a_week_by_the_hour_is_read_in_one_request_as_json() {
    let lab = StandIn::start("lab").await;
    // Ten days and a half hour after the tape begins.
    let now = FUNDING_TAPE_STARTS_MICROS + 10 * DAY + HOUR / 2;
    let read = rate_history(&lab.client(), "hyperliquid", "BTC", Resolution::Hour, now)
        .await
        .unwrap();
    let asked = tape_requests(&lab);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(asked[0].contains("format=json"), "{}", asked[0]);
    assert!(asked[0].contains("venue=hyperliquid&ticker=BTC"));
    assert!(
        asked[0].contains("every=3600000000"),
        "one row an hour: {}",
        asked[0]
    );

    let shown = read.history.window(Resolution::Hour);
    assert_eq!(shown.buckets.len(), 168, "the whole window");
    assert_eq!(read.history.missing_hours(&shown), 0);
    assert_eq!(read.hours_behind(), Some(0));
    // The tape has older rows than the window: it is not where it begins.
    assert_eq!(read.history.starts_ms(), None);
    // Each hour's rate is the tape's own, exactly.
    let newest = shown.buckets.last().unwrap();
    assert_eq!(
        newest.end_ms as i64 * 1_000,
        FUNDING_TAPE_STARTS_MICROS + 10 * DAY
    );
    assert_eq!(newest.rate, dec(funding_tape_rate(240)));
    let summary = shown.summary().unwrap();
    // Of every six hours, five at 0.00001 and one at -0.00002.
    assert_eq!(summary.positive, 140);
    assert_eq!(summary.cumulative, dec("0.00084"));
}

#[tokio::test]
async fn ninety_days_are_asked_in_parts_and_a_tape_that_begins_inside_says_where() {
    let lab = StandIn::start("lab").await;
    let now = FUNDING_TAPE_STARTS_MICROS + 10 * DAY + HOUR / 2;
    let read = rate_history(&lab.client(), "hyperliquid", "BTC", Resolution::Day, now)
        .await
        .unwrap();
    // No part is longer than galata-markets answers for.
    let asked = tape_requests(&lab);
    assert_eq!(asked.len(), 3, "{asked:?}");

    let shown = read.history.window(Resolution::Day);
    // Whole days only, the newest ending at the newest hour.
    assert_eq!(shown.buckets.len(), 10);
    assert_eq!(
        read.history.starts_ms().map(|ms| ms as i64 * 1_000),
        Some(FUNDING_TAPE_STARTS_MICROS)
    );
    // A day is four runs of six hours: 4 * (5 * 0.00001 - 0.00002).
    assert!(shown.buckets.iter().all(|b| b.rate == dec("0.00012")));
}

#[tokio::test]
async fn a_market_the_tape_holds_nothing_for_reads_empty_not_failed() {
    let lab = StandIn::start("lab").await;
    let now = FUNDING_TAPE_STARTS_MICROS + 10 * DAY;
    let read = rate_history(&lab.client(), "hyperliquid", "TKNA", Resolution::Hour, now)
        .await
        .unwrap();
    assert!(read.history.is_empty());
    assert!(read.history.is_started());
    assert_eq!(read.hours_behind(), None);
}

#[tokio::test]
async fn a_tape_that_stopped_is_hours_behind_and_a_hole_is_counted() {
    let lab = StandIn::start("lab").await;
    let now = FUNDING_TAPE_STARTS_MICROS + 10 * DAY;
    // The tape as it would be had capture been down for two of its hours,
    // and stopped five hours ago.
    let rows: Vec<_> = (0..=235)
        .filter(|hour| ![100, 101].contains(hour))
        .map(|hour| {
            json!({"at_micros": FUNDING_TAPE_STARTS_MICROS + hour * HOUR,
                   "rate": "0.00001", "next_micros": null, "premium": null})
        })
        .collect();
    lab.answers(
        "GET",
        "/v1/tape/funding",
        200,
        json!({"kind": "funding", "venue": "hyperliquid", "ticker": "BTC", "bound": 9,
               "rows": rows}),
    );
    let read = rate_history(&lab.client(), "hyperliquid", "BTC", Resolution::Hour, now)
        .await
        .unwrap();
    assert_eq!(read.hours_behind(), Some(5));
    assert_eq!(
        read.latest_ms,
        240 * HOUR_MS + (FUNDING_TAPE_STARTS_MICROS / 1_000) as u64
    );
    let shown = read.history.window(Resolution::Hour);
    assert_eq!(read.history.missing_hours(&shown), 2);
}

#[tokio::test]
async fn untimed_rows_are_placed_by_receipt_and_asked_for_one_an_hour() {
    let lab = StandIn::start("lab").await;
    let now = FUNDING_TAPE_STARTS_MICROS + DAY;
    // The tape as galata-markets reduces it: no venue time, received 59
    // minutes into each hour.
    let rows: Vec<_> = (0..24)
        .map(|hour| {
            json!({"at_micros": null,
                   "recv_micros": FUNDING_TAPE_STARTS_MICROS + hour * HOUR + 59 * 60_000_000,
                   "rate": funding_tape_rate(hour), "next_micros": null, "premium": null})
        })
        .collect();
    lab.answers(
        "GET",
        "/v1/tape/funding",
        200,
        json!({"kind": "funding", "venue": "hyperliquid", "ticker": "BTC", "bound": 9,
               "rows": rows}),
    );
    let read = rate_history(&lab.client(), "hyperliquid", "BTC", Resolution::Hour, now)
        .await
        .unwrap();
    let asked = tape_requests(&lab);
    assert!(
        asked.iter().all(|a| a.contains("every=3600000000")),
        "{asked:?}"
    );
    let shown = read.history.window(Resolution::Hour);
    let drawn: Vec<_> = shown
        .buckets
        .iter()
        .filter(|b| b.end_ms as i64 * 1_000 >= FUNDING_TAPE_STARTS_MICROS)
        .collect();
    assert_eq!(drawn.len(), 24, "every hour has its rate");
    assert_eq!(drawn[5].rate, dec(funding_tape_rate(5)));
}

#[tokio::test]
async fn a_part_that_could_not_be_read_fails_the_read_in_galata_markets_words() {
    let lab = StandIn::start("lab").await;
    lab.answers(
        "GET",
        "/v1/tape/funding",
        422,
        json!({"error": "the answer holds 2500000 rows, over the limit of 2000000"}),
    );
    let read = rate_history(
        &lab.client(),
        "hyperliquid",
        "BTC",
        Resolution::Day,
        FUNDING_TAPE_STARTS_MICROS + 10 * DAY,
    )
    .await;
    assert_eq!(
        read,
        Err(MarketsError::Refused(
            "the answer holds 2500000 rows, over the limit of 2000000".into()
        ))
    );
}

#[tokio::test]
async fn a_market_on_a_dex_is_asked_for_by_the_tapes_name_and_draws() {
    let lab = StandIn::start("lab").await;
    let now = FUNDING_TAPE_STARTS_MICROS + 10 * DAY + HOUR / 2;
    // The desk names a dex position `dex:MARKET`; the tape names it `MARKET`.
    let read = rate_history(
        &lab.client(),
        "hyperliquid",
        "xyz:CL",
        Resolution::Hour,
        now,
    )
    .await
    .unwrap();
    let asked = tape_requests(&lab);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert!(
        asked[0].contains("venue=hyperliquid&ticker=CL&"),
        "asked under the tape's name: {}",
        asked[0]
    );
    let shown = read.history.window(Resolution::Hour);
    assert_eq!(shown.buckets.len(), 168, "the whole window draws");
    assert_eq!(read.history.missing_hours(&shown), 0);
}
