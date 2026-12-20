//! `metron probe-perms`: which per-process reads fail, and for which owners.

use std::collections::BTreeMap;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use metron_sampler::{FieldSource, ProcessRow, Sampler};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Owner {
    Me,
    Root,
    OtherUser,
    Unknown,
}

impl Owner {
    fn of(p: &ProcessRow, me: u32) -> Self {
        match p.uid {
            Some(u) if u == me => Owner::Me,
            Some(0) => Owner::Root,
            Some(_) => Owner::OtherUser,
            None => Owner::Unknown,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Owner::Me => "own user",
            Owner::Root => "root",
            Owner::OtherUser => "other users",
            Owner::Unknown => "unknown uid",
        }
    }
}

const SOURCES: [FieldSource; 4] = [
    FieldSource::BsdInfo,
    FieldSource::TaskInfo,
    FieldSource::Rusage,
    FieldSource::DarwinBg,
];

fn source_label(s: FieldSource) -> &'static str {
    match s {
        FieldSource::BsdInfo => "PROC_PIDTBSDINFO",
        FieldSource::TaskInfo => "PROC_PIDTASKINFO",
        FieldSource::Rusage => "proc_pid_rusage",
        FieldSource::DarwinBg => "PRIO_DARWIN_PROCESS",
    }
}

fn errno_name(e: i32) -> String {
    match e {
        1 => "EPERM".into(),
        3 => "ESRCH".into(),
        13 => "EACCES".into(),
        22 => "EINVAL".into(),
        _ => format!("errno {e}"),
    }
}

pub fn run(interval: Duration) -> Result<()> {
    let me = metron_sampler::current_uid();
    let mut sampler = Sampler::new()?;
    thread::sleep(interval);
    let snap = sampler.tick()?;

    let mut totals: BTreeMap<Owner, (usize, usize)> = BTreeMap::new();
    // (owner, source) -> errno -> count
    let mut failures: BTreeMap<(Owner, usize), BTreeMap<i32, usize>> = BTreeMap::new();
    // (owner, field) -> missing count
    let mut missing: BTreeMap<(Owner, &'static str), usize> = BTreeMap::new();

    for p in &snap.processes {
        let owner = Owner::of(p, me);
        let t = totals.entry(owner).or_default();
        t.0 += 1;
        t.1 += usize::from(p.restricted);
        for f in &p.failed {
            let idx = SOURCES.iter().position(|s| *s == f.source).unwrap_or(0);
            *failures
                .entry((owner, idx))
                .or_default()
                .entry(f.errno)
                .or_default() += 1;
        }
        let fields: [(&str, bool); 10] = [
            ("threads", p.threads.is_none()),
            ("cpu_pct", p.cpu_pct.is_none()),
            ("cpu_time", p.cpu_time_ns.is_none()),
            ("footprint", p.footprint_bytes.is_none()),
            ("disk_read/written", p.disk_read.is_none()),
            ("wakeups", p.wakeups.is_none()),
            ("energy_nj", p.energy_nj.is_none()),
            ("nice", p.nice.is_none()),
            ("user", p.user.is_none()),
            ("demoted", p.demoted.is_none()),
        ];
        for (name, is_missing) in fields {
            if is_missing {
                *missing.entry((owner, name)).or_default() += 1;
            }
        }
    }

    println!(
        "metron probe-perms · running as uid {me} · {} processes\n",
        snap.process_count
    );
    println!("{:<12} {:>9} {:>11}", "OWNER", "PROCESSES", "RESTRICTED");
    for (owner, (n, r)) in &totals {
        println!("{:<12} {:>9} {:>11}", owner.label(), n, r);
    }

    println!("\nFailed reads by source:");
    if failures.is_empty() {
        println!("  none");
    }
    for ((owner, idx), errs) in &failures {
        let errs: Vec<String> = errs
            .iter()
            .map(|(e, n)| format!("{} ×{n}", errno_name(*e)))
            .collect();
        println!(
            "  {:<12} {:<20} {}",
            owner.label(),
            source_label(SOURCES[*idx]),
            errs.join(", ")
        );
    }

    println!("\nProcessRow fields left empty (\"—\"):");
    if missing.is_empty() {
        println!("  none");
    }
    for ((owner, field), n) in &missing {
        let total = totals.get(owner).map_or(0, |t| t.0);
        println!("  {:<12} {:<18} {n}/{total}", owner.label(), field);
    }

    let examples: Vec<&ProcessRow> = snap
        .processes
        .iter()
        .filter(|p| p.restricted)
        .take(5)
        .collect();
    if !examples.is_empty() {
        println!("\nExamples of restricted rows:");
        for p in examples {
            let failed: Vec<String> = p
                .failed
                .iter()
                .map(|f| format!("{}={}", source_label(f.source), errno_name(f.errno)))
                .collect();
            println!(
                "  pid {:>6} {:<24} uid {:<5} {}",
                p.pid,
                p.name,
                p.uid.map_or("?".into(), |u| u.to_string()),
                failed.join(" ")
            );
        }
    }
    Ok(())
}
