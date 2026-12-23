//! The table of totals per process name.

use metron_model::InsightRow;
use metron_view::totals::arrange;
use metron_view::{Clock, TotalsColumn, TotalsOrder};

fn row(name: &str, cpu_seconds: f64) -> InsightRow {
    InsightRow {
        name: name.into(),
        cpu_seconds,
        ..InsightRow::default()
    }
}

fn names<'a>(rows: &'a [InsightRow], search: &str, order: TotalsOrder) -> Vec<&'a str> {
    let found = arrange(rows, search, order).into_iter();
    found.map(|ix| rows[ix].name.as_str()).collect()
}

#[test]
fn the_busiest_come_first_and_the_same_figures_go_by_name() {
    let rows = vec![
        row("node10", 0.),
        row("compiler", 924.),
        row("node9", 0.),
        row("Archive", 0.),
        row("Quill", 18.),
    ];
    let order = TotalsOrder::default();
    let expected = ["compiler", "Quill", "Archive", "node9", "node10"];
    assert_eq!(names(&rows, "", order), expected);
    // Turned around, those with the same figure still go by name.
    let order = order.clicked(TotalsColumn::CpuTime);
    let expected = ["Archive", "node9", "node10", "Quill", "compiler"];
    assert_eq!(names(&rows, "", order), expected);
}

#[test]
fn a_click_on_another_title_starts_with_what_matters_there() {
    let order = TotalsOrder::default().clicked(TotalsColumn::Name);
    assert_eq!((order.column, order.ascending), (TotalsColumn::Name, true));
    let order = order.clicked(TotalsColumn::Spikes);
    assert!(!order.ascending);
    assert!(order.clicked(TotalsColumn::Spikes).ascending);
}

#[test]
fn a_name_without_a_spike_counts_as_the_oldest() {
    let spiked = |name: &str, last_spike_ms| InsightRow {
        last_spike_ms,
        ..row(name, 0.)
    };
    let rows = vec![
        spiked("never", None),
        spiked("early", Some(1_000)),
        spiked("late", Some(2_000)),
    ];
    let order = TotalsOrder::default().clicked(TotalsColumn::LastSpike);
    assert_eq!(names(&rows, "", order), ["late", "early", "never"]);
}

#[test]
fn the_search_ignores_case_and_spaces_around_it() {
    let rows = vec![row("Orbit Helper", 1.), row("Ünit", 2.), row("Orbit", 3.)];
    let find = |search| names(&rows, search, TotalsOrder::default());
    assert_eq!(find(" orbit "), ["Orbit", "Orbit Helper"]);
    assert_eq!(find("ün"), ["Ünit"]);
    assert_eq!(find("   ").len(), 3);
    assert!(find("quill").is_empty());
}

#[test]
fn cells_say_nothing_instead_of_zero() {
    use TotalsColumn::*;
    let clock = Clock::default();
    let texts = |row: &InsightRow| TotalsColumn::ALL.map(|c| c.cell(row, &clock, false));
    let idle = texts(&row("shell", 0.));
    assert_eq!(idle[..3], ["shell", "0:00.00", "0.0"]);
    assert!(idle[3..].iter().all(String::is_empty), "{idle:?}");
    let busy = InsightRow {
        peak_cpu_pct: 404.6,
        peak_time_ms: Some(0),
        spikes: 2,
        last_spike_ms: Some(0),
        starts: 7,
        exits: 6,
        gpu_seconds: 61.5,
        received_bytes: 3 << 20,
        sent_bytes: 1 << 20,
        memory_bytes: Some(metron_model::history::Mean {
            avg: 1.5 * 1_073_741_824.0,
            max: 2.0 * 1_073_741_824.0,
        }),
        read_bytes: 5 << 20,
        written_bytes: 3 << 20,
        ..row("compiler", 924.075)
    };
    let said = texts(&busy);
    let first = [
        "compiler", "15:24.07", "404.6", "1.5 GB", "1:01.50", "8.0 MB", "4.0 MB", "2",
    ];
    assert_eq!(said[..8], first);
    assert_eq!(said[9..], ["7", "6"]);
    assert_eq!(said[8], clock.time_with_seconds(0));

    let peak = PeakCpu.tooltip(&busy, &clock, false).unwrap();
    assert_eq!(peak, format!("at {}", clock.time_with_seconds(0)));
    let traffic = Network.tooltip(&busy, &clock, false).unwrap();
    assert_eq!(traffic, "Received 3.0 MB, sent 1.0 MB");
    let files = Disk.tooltip(&busy, &clock, false).unwrap();
    assert_eq!(files, "Read 5.0 MB, wrote 3.0 MB");
    let most = Memory.tooltip(&busy, &clock, false).unwrap();
    assert_eq!(most, "On average while it ran, at most 2.0 GB");
    // A name can be cut off.
    assert_eq!(Name.tooltip(&busy, &clock, false).unwrap(), "compiler");
    assert_eq!(PeakCpu.tooltip(&row("shell", 0.), &clock, false), None);

    // Over several days a time alone says too little.
    assert_eq!(LastSpike.cell(&busy, &clock, true), "1 Jan, 0:00");
    let peak = PeakCpu.tooltip(&busy, &clock, true).unwrap();
    assert_eq!(peak, "on 1 Jan 1970 at 0:00:00");
}

#[test]
fn the_live_table_leaves_out_what_is_only_read_now_and_then() {
    let live = TotalsColumn::live();
    assert_eq!(live.len(), 9);
    assert!(!live.contains(&TotalsColumn::GpuTime) && !live.contains(&TotalsColumn::Network));
}

#[test]
fn the_graphs_figure_puts_its_own_column_first() {
    use metron_model::history::Figure;
    let first = |figure| TotalsOrder::by(figure).column;
    assert_eq!(TotalsOrder::by(Figure::Cpu), TotalsOrder::default());
    assert_eq!(first(Figure::Gpu), TotalsColumn::GpuTime);
    assert_eq!(first(Figure::Network), TotalsColumn::Network);
    assert_eq!(first(Figure::Memory), TotalsColumn::Memory);
    assert_eq!(first(Figure::Disk), TotalsColumn::Disk);
    // There is no such column: what makes heat is work.
    assert_eq!(first(Figure::Heat), TotalsColumn::CpuTime);
}
