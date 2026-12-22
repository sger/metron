//! The last five minutes of one or two figures, small: in the tiles and
//! their details.

use gpui_kit::*;
use metron_sampler::Snapshot;
use metron_view::history::{SystemPoint, graph_top};
use metron_view::{SystemHistory, Tile};

use crate::draw::{Ink, Line, lines, points};
use crate::model::Model;

type Value = dyn Fn(&SystemPoint) -> Option<f64>;

/// A figure over time.
pub struct Trace {
    /// What it is called where there are two.
    pub name: Option<&'static str>,
    pub ink: Ink,
    value: Box<Value>,
}

/// What a tile's graph shows.
pub fn traces(tile: Tile, s: &Snapshot) -> Vec<Trace> {
    fn trace(
        name: Option<&'static str>,
        ink: Ink,
        value: impl Fn(&SystemPoint) -> Option<f64> + 'static,
    ) -> Trace {
        let value = Box::new(value);
        Trace { name, ink, value }
    }
    match tile {
        Tile::Cluster(id) => {
            let cluster = s.clusters.iter().find(|c| c.cluster_id == id);
            let tier = cluster.map_or(0, |c| c.tier);
            let load = move |p: &SystemPoint| p.tier_load_pct.get(tier).copied();
            vec![trace(None, Ink::tier(tier), load)]
        }
        Tile::Gpu => vec![trace(None, Ink::Cyan, |p| p.gpu_pct)],
        Tile::Memory => vec![trace(Some("Pressure"), Ink::Purple, |p| {
            p.memory_pressure_pct
        })],
        Tile::Network => vec![
            trace(Some("Received"), Ink::Teal, |p| p.net_in_per_s),
            trace(Some("Sent"), Ink::Pink, |p| p.net_out_per_s),
        ],
        Tile::Disk => vec![
            trace(Some("Read"), Ink::Indigo, |p| p.disk_read_per_s),
            trace(Some("Written"), Ink::Brown, |p| p.disk_written_per_s),
        ],
        Tile::Battery => vec![trace(None, Ink::Green, |p| p.battery_pct)],
        Tile::Power => vec![trace(None, Ink::Orange, |p| p.chip_w)],
    }
}

/// The largest value any of them had.
pub fn peak(model: &Model, traces: &[Trace]) -> Option<f64> {
    let moments = model.history.points();
    let values = traces
        .iter()
        .flat_map(|trace| moments.iter().filter_map(|p| (trace.value)(p)));
    values.reduce(f64::max)
}

/// All of them with one scale. A single one is filled.
pub fn trend(model: &Model, tile: Tile, traces: &[Trace], cx: &App) -> Canvas<()> {
    let least = tile.graph_least();
    // A percentage ends at 100.
    let top = if least == 100. {
        least
    } else {
        graph_top(peak(model, traces).unwrap_or(0.), least)
    };
    let line = |trace: &Trace| {
        let moments = model.history.points().iter();
        let values = moments.filter_map(|p| Some((p.time_ms, (trace.value)(p)?)));
        let color = trace.ink.of(cx);
        Line {
            width: 1.,
            fill: (traces.len() == 1).then(|| color.opacity(0.18)),
            ..Line::new(
                points(values, model.now(), SystemHistory::SPAN_MS, top),
                color,
            )
        }
    };
    lines(traces.iter().map(line).collect())
}
