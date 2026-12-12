//! The funding rate chart's plot: the rate per bucket and its running
//! total, drawn for the wallet path's Funding and for the Funding of an
//! open environment alike. It reaches nothing: it draws the window given.

use chrono::{DateTime, Local};
use galata_desk_core::funding::history::{self, HOUR_MS, Held, Resolution};
use galata_desk_core::rust_decimal::Decimal;
use galata_desk_core::rust_decimal::prelude::ToPrimitive;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Hsla, PathBuilder, Pixels, canvas, div, point, px};

use crate::theme::{MONO, Palette};

/// The chart's plot, and the columns of labels either side of it.
const PLOT_HEIGHT: f32 = 176.;
const LEFT_AXIS: f32 = 62.;
const RIGHT_AXIS: f32 = 56.;
/// The chart panel under its heading: the figures, the legend, the plot and
/// its times. The states without a chart take the same height, so the table
/// above does not move when a chart arrives.
pub const CHART_BODY: f32 = 257.;

/// A day, and the hour too where the chart is cut by the hour.
pub fn date_label(ms: u64, with_hour: bool) -> String {
    let at = DateTime::from_timestamp_millis(ms as i64)
        .unwrap_or_default()
        .with_timezone(&Local);
    if with_hour {
        at.format("%-d %b %H:%M").to_string()
    } else {
        at.format("%-d %b").to_string()
    }
}

/// The plot: the rate per bucket against the left scale and its running
/// total against the right, on one zero line, with the scales' labels either
/// side and five times beneath.
///
/// The rate line is cut where it crosses zero. With a position each stretch
/// takes the colour of what that side did there, received or paid; without
/// one the whole line is amber.
pub fn plot(shown: &history::Window, held: Option<Held>) -> AnyElement {
    let slots = shown.resolution.buckets();
    let count = shown.buckets.len();
    // The buckets are the window's newest: a short history sits at the right.
    let x = move |i: usize| (slots - count + i) as f64 / (slots - 1) as f64;
    let percent = |d: Decimal| d.to_f64().unwrap_or_default() * 100.;
    let rates: Vec<f64> = shown.buckets.iter().map(|b| percent(b.rate)).collect();
    let totals: Vec<f64> = shown.cumulative().into_iter().map(percent).collect();
    let axes = history::axes(&rates, &totals);

    let colour_of = |positive: bool| match held {
        None => Palette::amber(),
        Some(side) => {
            let rate = if positive {
                Decimal::ONE
            } else {
                -Decimal::ONE
            };
            if side.sign_of(rate) > 0 {
                Palette::gain()
            } else {
                Palette::loss()
            }
        }
    };
    let rate_points: Vec<(f64, f64)> = rates.iter().enumerate().map(|(i, r)| (x(i), *r)).collect();
    let stretches: Vec<(Hsla, Vec<(f64, f64)>)> = history::split_at_zero(&rate_points)
        .into_iter()
        .map(|s| {
            (
                colour_of(s.positive),
                s.points
                    .into_iter()
                    .map(|(x, v)| (x, axes.left_y(v)))
                    .collect(),
            )
        })
        .collect();
    let total_line: Vec<(f64, f64)> = totals
        .iter()
        .enumerate()
        .map(|(i, t)| (x(i), axes.right_y(*t)))
        .collect();
    let steps = axes.steps();
    let zero_y = axes.zero_y();

    let lines = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let at = |x: f64, y: f64| {
                point(
                    bounds.origin.x + bounds.size.width * x as f32,
                    bounds.origin.y + bounds.size.height * y as f32,
                )
            };
            let mut stroke = |points: &[(f64, f64)], width: f32, colour: Hsla, dash: &[Pixels]| {
                let mut path = PathBuilder::stroke(px(width));
                if !dash.is_empty() {
                    path = path.dash_array(dash);
                }
                let mut points = points.iter();
                let Some(&(x, y)) = points.next() else {
                    return;
                };
                path.move_to(at(x, y));
                for &(x, y) in points {
                    path.line_to(at(x, y));
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, colour);
                }
            };
            // The grid: one line per step, and a dotted one at zero.
            for k in 0..=steps {
                let y = k as f64 / steps as f64;
                if (y - zero_y).abs() > 1e-9 {
                    stroke(&[(0., y), (1., y)], 1., Palette::rule(), &[]);
                }
            }
            stroke(
                &[(0., zero_y), (1., zero_y)],
                1.,
                Palette::faint(),
                &[px(2.), px(4.)],
            );
            stroke(&total_line, 1.5, Palette::text(), &[]);
            for (colour, points) in &stretches {
                stroke(points, 1.5, *colour, &[]);
            }
        },
    )
    .size_full();

    let ticks = axes.ticks();
    let label = |text: String, at: usize| {
        div()
            .absolute()
            .top(px(PLOT_HEIGHT * at as f32 / steps as f32 - 7.))
            .font_family(MONO)
            .text_size(px(11.))
            .text_color(Palette::muted())
            .child(text)
    };
    let left_labels = ticks
        .iter()
        .enumerate()
        .map(|(i, (left, _))| label(history::axis_label(*left, axes.left_step), i).right_0());
    let right_labels = ticks
        .iter()
        .enumerate()
        .map(|(i, (_, right))| label(history::axis_label(*right, axes.right_step), i).left_0());

    // Five times along the bottom, from the window's first bucket to its last.
    let span = shown.resolution.bucket_hours() * HOUR_MS;
    let end = shown.buckets.last().map(|b| b.end_ms).unwrap_or_default();
    let start = end.saturating_sub((slots as u64 - 1) * span);
    let by_hour = shown.resolution == Resolution::Hour;
    let times = (0..5u64).map(|i| {
        div()
            .font_family(MONO)
            .text_size(px(11.))
            .text_color(Palette::muted())
            .child(date_label(start + (end - start) * i / 4, by_hour))
    });

    v_flex()
        .gap_1()
        .pt(px(6.))
        .child(
            h_flex()
                .items_start()
                .gap_2()
                .child(
                    div()
                        .relative()
                        .w(px(LEFT_AXIS))
                        .h(px(PLOT_HEIGHT))
                        .flex_shrink_0()
                        .children(left_labels),
                )
                .child(div().flex_1().min_w_0().h(px(PLOT_HEIGHT)).child(lines))
                .child(
                    div()
                        .relative()
                        .w(px(RIGHT_AXIS))
                        .h(px(PLOT_HEIGHT))
                        .flex_shrink_0()
                        .children(right_labels),
                ),
        )
        .child(
            h_flex()
                .justify_between()
                .pl(px(LEFT_AXIS + 8.))
                .pr(px(RIGHT_AXIS + 8.))
                .children(times),
        )
        .into_any_element()
}
