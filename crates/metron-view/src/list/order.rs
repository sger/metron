//! Sorting by one column.

use std::cmp::Ordering;
use std::collections::HashMap;

use metron_sampler::{ProcessRow, QosClass};

use super::{Arrangement, disk_per_s, network_per_s};
use crate::columns::Column;
use crate::format::notable_status;
use crate::text::natural_cmp;

/// A row's value in the column.
enum Key<'a> {
    Number(f64),
    Text(&'a str),
}

/// Sorts pids by one column. Missing values always go last, whichever the
/// direction; ties break on the pid, so the order is stable from tick to
/// tick.
pub(super) struct Order<'a> {
    keys: HashMap<i32, Key<'a>>,
    ascending: bool,
}

impl<'a> Order<'a> {
    pub(super) fn new(list: &'a Arrangement, column: Column, ascending: bool) -> Self {
        let keys = list
            .places
            .keys()
            .filter_map(|&pid| Some((pid, key(list.shown(pid)?, column)?)))
            .collect();
        Self { keys, ascending }
    }

    pub(super) fn sort(&self, pids: &mut [i32]) {
        // Looked up once per row, not once per comparison.
        let mut rows: Vec<(Option<&Key>, i32)> =
            pids.iter().map(|&pid| (self.keys.get(&pid), pid)).collect();
        rows.sort_unstable_by(|(a, p), (b, q)| self.compare(*a, *b).then(p.cmp(q)));
        for (place, (_, pid)) in pids.iter_mut().zip(rows) {
            *place = pid;
        }
    }

    fn compare(&self, a: Option<&Key>, b: Option<&Key>) -> Ordering {
        let (a, b) = match (a, b) {
            (Some(a), Some(b)) => (a, b),
            _ => return a.is_none().cmp(&b.is_none()),
        };
        let order = match (a, b) {
            (Key::Number(a), Key::Number(b)) => a.total_cmp(b),
            (Key::Text(a), Key::Text(b)) => natural_cmp(a, b),
            // One column has one kind.
            _ => Ordering::Equal,
        };
        if self.ascending {
            order
        } else {
            order.reverse()
        }
    }
}

fn key(r: &ProcessRow, column: Column) -> Option<Key<'_>> {
    // As shown, with one decimal: rows that all say 0.0 keep their place
    // instead of trading it over a few thousandths.
    let percent = |v: Option<f64>| v.map(|v| (v * 10.0).round() / 10.0);
    let number = match column {
        Column::Name => return Some(Key::Text(&r.name)),
        Column::User => return r.user.as_deref().map(Key::Text),
        // Only the states worth seeing get a key, so they sort first.
        Column::Status => return notable_status(r.status).map(Key::Text),
        Column::History => None,
        Column::Pid => Some(f64::from(r.pid)),
        Column::Threads => r.threads.map(f64::from),
        Column::Cpu => percent(r.cpu_pct),
        Column::CpuAvg => percent(r.cpu_avg_pct),
        Column::TopTier => percent(r.top_tier_cpu_pct),
        Column::Gpu => percent(r.gpu_pct),
        Column::CpuTime => r.cpu_time_ns.map(|v| v as f64),
        Column::Footprint => r.footprint_bytes.map(|v| v as f64),
        Column::Neural => r.neural_bytes.map(|v| v as f64),
        Column::DiskIo => disk_per_s(r),
        Column::Network => network_per_s(r),
        Column::Wakeups => r.wakeups_per_s,
        Column::Energy => r.power_w,
        Column::Qos => r.qos.map(urgency),
        Column::Nice => r.nice.map(f64::from),
        Column::Demoted => r.demoted.map(|d| f64::from(u8::from(d))),
    };
    // Adding 0 turns -0 into 0, which `total_cmp` tells apart.
    number.map(|v| Key::Number(v + 0.0))
}

/// 0 is the most urgent; "Unspecified" goes last.
fn urgency(q: QosClass) -> f64 {
    match q {
        QosClass::UserInteractive => 0.0,
        QosClass::UserInitiated => 1.0,
        QosClass::Default => 2.0,
        QosClass::Utility => 3.0,
        QosClass::Background => 4.0,
        QosClass::Maintenance => 5.0,
        QosClass::Unspecified => 6.0,
    }
}
