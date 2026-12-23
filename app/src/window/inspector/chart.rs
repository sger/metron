//! The process's CPU over the last minute, between the load of the tiers.

use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use metron_view::history::{ProcessKey, ProcessPoint};
use metron_view::{ProcessHistory, format};

use super::parts;
use crate::draw::{Ink, Line, even_digits, paint_line, points};
use crate::history::Subject;
use crate::look;
use crate::model::{Inspected, Model};
use crate::window::spoken::Press;
use crate::window::tip::Tip;
use crate::windows::ShowInTimeline;

const SPAN: u64 = ProcessHistory::SPAN_MS;
/// Between two of the dashed lines.
const STEP_MS: u64 = 15_000;
const HEIGHT: Pixels = px(132.);
const DASHED: &[Pixels] = &[px(3.), px(3.)];

/// The figures along the right edge, from the bottom up: at most five steps
/// to the full number of cores that has room for `most`.
fn marks(most: f64) -> Vec<u32> {
    let top = (most.max(1.0) / 100.0).ceil() as u32 * 100;
    let steps = [25, 50, 100, 200, 500, 1000, 2000];
    let step = steps.into_iter().find(|s| top / s <= 5).unwrap_or(top);
    (0..=top / step).map(|i| i * step).collect()
}

/// Where the dashed lines are, from 0 (left) to 1: at every full quarter of
/// a minute.
fn quarters(now_ms: u64) -> Vec<f32> {
    let from = now_ms.saturating_sub(SPAN);
    let first = from.div_ceil(STEP_MS) * STEP_MS;
    (first..=now_ms)
        .step_by(STEP_MS as usize)
        .map(|at| (at - from) as f32 / SPAN as f32)
        .collect()
}

/// Leads to the hours and days before.
fn to_timeline(model: &Model, inspected: &Inspected, cx: &App) -> Stateful<Div> {
    let row = &inspected.row;
    let names = model.arrangement.history_names(row.pid);
    let mut names: Vec<String> = names.into_iter().map(str::to_owned).collect();
    if names.is_empty() {
        // It has ended.
        names.push(row.name.clone());
    }
    let lines = if row.pid < 0 {
        "its busiest processes"
    } else {
        "its line"
    };
    let help = format!("Draw {lines} over the recorded hours and days");
    let title = "Show in Timeline";
    div()
        .id(title)
        .debug_selector(|| title.into())
        .text_size(px(12.))
        .line_height(px(16.))
        .text_color(look::link(cx))
        .cursor_pointer()
        .child(title)
        .role(Role::Link)
        .aria_label(title)
        .on_press(move |_, window, cx| {
            let subject = Subject::Processes(names.clone());
            window.dispatch_action(Box::new(ShowInTimeline(subject)), cx);
        })
        .tip(move |_| Some(help.clone()))
}

pub fn chart(model: &Model, inspected: &Inspected, cx: &App) -> Div {
    let row = &inspected.row;
    let own = model.process_history.points(&[ProcessKey::from(row)]);
    let now = model.now();
    let peak = own.iter().map(|p| p.cpu_pct).fold(100., f64::max);
    let spoken = own.last().map_or("no figures".to_owned(), |now| {
        let own_peak = own.iter().map(|p| p.cpu_pct).fold(0., f64::max);
        let [now, peak] = [now.cpu_pct, own_peak].map(format::percent);
        format!("now {now}%, peak {peak}%")
    });
    let marks = marks(peak);
    // The line ends at the top of the process's own full cores, even where
    // the marks are further apart.
    let top = (peak / 100.).ceil() * 100.;
    let name = if row.pid < 0 {
        "This app"
    } else {
        "This process"
    };

    let ink = cx.theme().foreground;
    let of = |values: Vec<ProcessPoint>| {
        points(
            values.iter().map(|p| (p.time_ms, p.cpu_pct)),
            now,
            SPAN,
            top,
        )
    };
    let mut lines = vec![Line {
        width: 2.,
        ..Line::new(of(own), ink)
    }];
    let mut names = vec![(ink, name.to_owned())];
    for (i, tier) in model.history.tier_names().iter().enumerate() {
        let color = Ink::tier(i).of(cx);
        let moments = model.history.points();
        let old = moments.len().saturating_sub(ProcessHistory::CAPACITY);
        let load = moments.iter().skip(old).filter_map(|p| {
            Some(ProcessPoint {
                time_ms: p.time_ms,
                cpu_pct: *p.tier_load_pct.get(i)?,
            })
        });
        lines.push(Line {
            width: 1.,
            ..Line::new(of(load.collect()), color)
        });
        names.push((color, format!("{tier} load")));
    }

    let rule = look::chart_rule(cx);
    let heights: Vec<f32> = marks.iter().map(|m| *m as f32 / top as f32).collect();
    let dashed = quarters(now);
    let plot = canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let across = |points| Line {
                width: 1.,
                ..Line::new(points, rule)
            };
            for y in heights {
                paint_line(&across(vec![(0., y), (1., y)]), bounds, window);
            }
            for x in dashed {
                let line = Line {
                    dash: DASHED,
                    ..across(vec![(x, 1.), (x, 0.)])
                };
                paint_line(&line, bounds, window);
            }
            // The process's own line lies on top.
            for line in lines.iter().rev() {
                paint_line(line, bounds, window);
            }
        },
    );
    let digits = marks.last().map_or(1, |m| m.to_string().len());
    let room = px(5. + 6.4 * digits as f32);
    let grey = cx.theme().muted_foreground;
    let labels = marks.iter().map(|mark| {
        let from_top = HEIGHT * (1. - *mark as f32 / top as f32);
        div()
            .absolute()
            .top(from_top - px(6.))
            .left(px(4.))
            .child(mark.to_string())
    });
    let labels = div()
        .relative()
        .w(room)
        .h_full()
        .flex_none()
        .whitespace_nowrap()
        .font_features(even_digits())
        .children(labels);
    let legend = names.into_iter().map(|(color, name)| {
        div()
            .flex()
            .items_center()
            .gap(px(5.))
            .child(div().size(px(8.)).rounded_full().bg(color))
            .child(name)
    });
    let note = format!(
        "{name}'s CPU is % of one core (200% = two busy cores). Tier load is % of all the \
         tier's cores."
    );
    parts::section()
        .child(parts::heading("CPU, last 60 s").child(to_timeline(model, inspected, cx)))
        .children(row.cpu_pct.is_none().then(|| {
            let why = "macOS doesn't report CPU figures for this process without root.";
            parts::caption(why, cx)
        }))
        .child(
            div()
                .id("chart")
                .role(Role::Image)
                .aria_label(format!("{name}'s CPU over the last minute"))
                .aria_value(spoken)
                .h(px(150.))
                .text_size(px(11.))
                .line_height(px(12.))
                .text_color(grey)
                .child(
                    div()
                        .h(HEIGHT)
                        .flex()
                        .child(plot.flex_1().h_full())
                        .child(labels),
                )
                .child(
                    div()
                        .pt(px(5.))
                        .flex()
                        .gap(px(8.))
                        .whitespace_nowrap()
                        .children(legend),
                ),
        )
        .child(parts::footnote(note, cx))
}

#[cfg(test)]
mod tests {
    use super::{marks, quarters};

    #[test]
    fn the_marks_have_room_and_reach_the_full_cores() {
        assert_eq!(marks(30.), [0, 25, 50, 75, 100]);
        assert_eq!(marks(100.1), [0, 50, 100, 150, 200]);
        assert_eq!(marks(450.), [0, 100, 200, 300, 400, 500]);
        assert_eq!(marks(560.), [0, 200, 400, 600]);
        assert_eq!(marks(1450.), [0, 500, 1000, 1500]);
    }

    #[test]
    fn the_dashed_lines_move_with_the_time() {
        assert_eq!(quarters(120_000), [0., 0.25, 0.5, 0.75, 1.]);
        assert_eq!(quarters(126_000), [0.15, 0.4, 0.65, 0.9]);
    }
}
