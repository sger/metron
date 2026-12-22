//! What the list says when the pointer rests on it. Made only then, not for
//! every cell and second.

use std::time::Duration;

use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::*;
use metron_sampler::ProcessRow;
use metron_view::{Column, format};

use crate::model::Model;

/// As long as macOS waits.
const DELAY: Duration = Duration::from_millis(1000);

/// Whether there is something to say. Asked for every cell, so it makes no
/// text itself.
pub fn has_text(model: &Model, column: Column, row: &ProcessRow, shown: &str) -> bool {
    match column {
        Column::History => true,
        Column::Name => row.path.is_some() || row.restricted || row.pid < 0,
        Column::Cpu | Column::Footprint => model.arrangement.totals_note(row.pid).is_some(),
        Column::DiskIo | Column::Network | Column::Energy => shown != format::MISSING,
        Column::Status => format::notable_status(row.status).is_some(),
        _ => false,
    }
}

pub fn text(model: &Model, column: Column, pid: i32) -> Option<String> {
    let rows = &model.arrangement;
    let row = rows.shown(pid)?;
    match column {
        Column::Name => {
            // For an app this would be about its main process.
            let restricted = (pid > 0).then(|| format::tooltip(column, row)).flatten();
            let parts = [row.path.clone(), rows.totals_note(pid), restricted];
            let parts: Vec<String> = parts.into_iter().flatten().collect();
            (!parts.is_empty()).then(|| parts.join("\n"))
        }
        Column::Cpu | Column::Footprint => rows.totals_note(pid),
        Column::History => {
            let points = model.process_history.points(&model.keys(pid));
            let peak = points.iter().map(|p| p.cpu_pct).reduce(f64::max);
            Some(match peak {
                Some(peak) => format!("Peak {}% in the last 60 s", format::percent(peak)),
                None => "No CPU history".to_owned(),
            })
        }
        _ => format::tooltip(column, row),
    }
}

pub trait Tip: StatefulInteractiveElement + Sized {
    fn tip(self, text: impl Fn(&App) -> Option<String> + 'static) -> Self {
        self.tooltip_show_delay(DELAY).tooltip(move |window, cx| {
            let Some(text) = text(cx) else {
                return cx.new(|_| Empty).into();
            };
            let lines = move |_: &mut Window, _: &mut App| {
                let lines = text.lines().map(|line| div().child(line.to_owned()));
                div()
                    .max_w(px(320.))
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .children(lines)
            };
            Tooltip::element(lines).build(window, cx)
        })
    }
}

impl<E: StatefulInteractiveElement + Sized> Tip for E {}

#[cfg(test)]
mod tests {
    use super::{has_text, text};
    use crate::demo::filled;
    use metron_view::{Column, format};

    #[test]
    fn every_cell_that_promises_a_text_has_one() {
        let mut model = filled();
        model.toggle(3305);
        for line in &model.lines {
            let row = model.arrangement.shown(line.pid).unwrap();
            for column in Column::ALL {
                let shown = format::cell(column, row);
                let promised = has_text(&model, column, row, &shown);
                let text = text(&model, column, line.pid);
                assert_eq!(
                    promised,
                    text.is_some(),
                    "{column:?} of {}: {text:?}",
                    row.name
                );
            }
        }
    }

    #[test]
    fn a_closed_row_says_what_it_adds_up() {
        let mut model = filled();
        assert_eq!(text(&model, Column::Cpu, 3305), None);
        model.toggle(3305);
        let cpu = text(&model, Column::Cpu, 3305).unwrap();
        assert!(cpu.starts_with("Closed: 3 processes"), "{cpu}");
        assert!(text(&model, Column::Name, 3305).unwrap().ends_with(&cpu));
        let peak = text(&model, Column::History, 940).unwrap();
        assert_eq!(peak, "Peak 140.0% in the last 60 s");
    }
}
