//! Times what one tick costs here: the rows of ended processes, the list and
//! the histories, for 800 invented processes of which ten end and ten start
//! every second.
//!
//! `cargo run --release -p metron-view --example time-arrange`

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;

use metron_sampler::{AppInfo, ProcessRow, ProcessStatus, Snapshot, SourceStatus, TopologySource};
use metron_view::history::{ProcessHistory, SystemHistory};
use metron_view::linger::RowLinger;
use metron_view::list::{Arrangement, Layout, Query, Scope, arrange};

const PROCESSES: usize = 800;
const TICKS: u64 = 200;
/// The histories are full enough by then.
const WARM_UP: u64 = 100;

const NAMES: [&str; 8] = [
    "Orbit",
    "Orbit Helper (Renderer)",
    "node",
    "cargo",
    "rustc",
    "com.example.sync",
    "mdworker_shared",
    "zsh",
];

/// The same numbers on every run (SplitMix64).
struct Machine {
    state: u64,
    pid: i32,
    rows: Vec<ProcessRow>,
}

impl Machine {
    fn below(&mut self, limit: u64) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) % limit
    }

    fn start(&mut self) {
        self.pid += 1;
        let parent = if self.below(2) == 0 || self.rows.is_empty() {
            1
        } else {
            let index = self.below(self.rows.len() as u64);
            self.rows[index as usize].pid
        };
        let restricted = self.below(3) == 0;
        let app = (self.below(2) == 0).then(|| 1 + self.below(40));
        let name = NAMES[self.below(8) as usize];
        let name = format!("{name} {}", self.below(60));
        let known = !restricted;
        let footprint = known.then(|| self.below(1 << 30));
        self.rows.push(ProcessRow {
            pid: self.pid,
            ppid: Some(parent),
            uid: Some(501),
            user: Some("dev".to_owned()),
            start_time_ms: known.then_some(self.pid as u64),
            path: Some(format!(
                "/Applications/App {}.app/Contents/MacOS/{name}",
                app.unwrap_or(0)
            )),
            name,
            app_id: app,
            script: None,
            status: Some(ProcessStatus::Running),
            threads: Some(8),
            cpu_pct: known.then_some(0.0),
            cpu_avg_pct: known.then_some(0.0),
            top_tier_cpu_pct: None,
            cpu_time_ns: Some(1_000_000),
            top_tier_time_ns: None,
            qos: None,
            qos_times: None,
            footprint_bytes: footprint,
            neural_bytes: None,
            gpu_pct: None,
            net_in_per_s: None,
            net_out_per_s: None,
            disk_read: None,
            disk_written: None,
            disk_read_per_s: Some(0.0),
            disk_written_per_s: Some(0.0),
            wakeups: None,
            wakeups_per_s: Some(1.0),
            energy_nj: None,
            power_w: Some(0.1),
            nice: Some(0),
            demoted: Some(false),
            restricted,
            failed: Vec::new(),
        });
    }

    fn tick(&mut self, second: u64) -> Snapshot {
        for _ in 0..10 {
            let index = 100 + self.below(self.rows.len() as u64 - 100);
            self.rows.remove(index as usize);
            self.start();
        }
        for index in 0..self.rows.len() {
            if self.rows[index].restricted {
                continue;
            }
            let busy = self.below(3) == 0;
            let cpu = if busy {
                self.below(1000) as f64 / 10.0
            } else {
                0.0
            };
            self.rows[index].cpu_pct = Some(cpu);
            self.rows[index].cpu_avg_pct = Some(cpu / 2.0);
        }
        let app = |id| AppInfo {
            id,
            name: format!("App {id}"),
            path: Some(format!("/Applications/App {id}.app")),
        };
        Snapshot {
            taken_at_ms: 1_768_471_200_000 + second * 1000,
            interval_ms: 1000.0,
            chip: "Test".to_owned(),
            topology_source: TopologySource::Assumed,
            tiers: Vec::new(),
            clusters: Vec::new(),
            cores: Vec::new(),
            power_status: SourceStatus::NotRead,
            power_note: None,
            power: None,
            gpu: None,
            temps: None,
            fans: Vec::new(),
            memory: None,
            network: None,
            disk: None,
            battery: None,
            process_gpu: None,
            process_network: None,
            apps: (1..=40).map(app).collect(),
            processes: self.rows.clone(),
            cpu_user_pct: 1.0,
            cpu_system_pct: 1.0,
            cpu_total_pct: 2.0,
            process_count: PROCESSES,
            thread_count: 1,
            restricted_count: 0,
            load_avg: None,
            boot_time_ms: None,
        }
    }
}

fn main() {
    let mut machine = Machine {
        state: 7,
        pid: 0,
        rows: Vec::new(),
    };
    for _ in 0..PROCESSES {
        machine.start();
    }
    let snapshots: Vec<_> = (0..TICKS).map(|n| Arc::new(machine.tick(n))).collect();
    for (layout, scope, filter) in [
        (Layout::Tree, Scope::Active, ""),
        (Layout::Tree, Scope::All, ""),
        (Layout::Apps, Scope::Active, ""),
        (Layout::Apps, Scope::All, ""),
        (Layout::Flat, Scope::All, ""),
        (Layout::Tree, Scope::All, "orbit cpu:>1"),
    ] {
        let query = Query {
            layout,
            scope,
            filter: filter.to_owned(),
            ..Query::default()
        };
        time(&snapshots, &query);
    }
}

fn time(snapshots: &[Arc<Snapshot>], query: &Query) {
    let nobody = HashSet::new();
    let mut linger = RowLinger::default();
    let mut system = SystemHistory::default();
    let mut processes = ProcessHistory::default();
    let mut last = Arrangement::default();
    let mut times = Vec::new();
    let (mut parts, mut shown) = ([0.0; 3], 0);
    for (n, s) in (0..).zip(snapshots) {
        let mut tick = [0.0; 3];
        let start = Instant::now();
        linger.ingest(s);
        tick[0] = start.elapsed().as_secs_f64() * 1000.0;

        // The order changes every other tick.
        let start = Instant::now();
        let new = arrange(s, linger.exited(), query, &HashSet::new());
        last = if n % 2 == 1 {
            new.keeping_order(&last)
        } else {
            new
        };
        tick[1] = start.elapsed().as_secs_f64() * 1000.0;

        let start = Instant::now();
        system.append(s, &nobody);
        processes.append(s);
        tick[2] = start.elapsed().as_secs_f64() * 1000.0;

        shown += last.matched_count();
        if n >= WARM_UP {
            times.push(tick.iter().sum::<f64>());
            (0..3).for_each(|i| parts[i] += tick[i]);
        }
    }
    times.sort_by(f64::total_cmp);
    let count = times.len() as f64;
    let (median, worst) = (times[times.len() / 2], times[times.len() - 1]);
    let [ended, list, histories] = parts.map(|total| total / count);
    println!(
        "{:?} {:?} {:?}: median {median:.3} ms, worst {worst:.3} ms \
         (ended rows, list, histories: {ended:.3} + {list:.3} + {histories:.3}), {shown} rows",
        query.layout, query.scope, query.filter
    );
}
