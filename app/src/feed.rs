//! Reads the Mac away from the main thread, one sample per call.

use std::fs::{self, File};
use std::io::{self, BufWriter};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use metron_model::{AlertFiring, AlertRule, Event, InsightRow, Monitor};
use metron_sampler::record::{Session, Summary};
use metron_sampler::{
    Extras, Sampler, Snapshot, SourceStatus, ThermalState, Topology, thermal_state,
};

use crate::demo;

/// What the window shows that costs extra to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Request {
    pub gpu: bool,
    pub network: bool,
    /// Power, temperatures and frequencies, for whoever sees any figure.
    pub power: bool,
    /// The totals per process name.
    pub insights: bool,
}

/// Totals per process name since the start, or since the user began again.
#[derive(Debug, Clone, PartialEq)]
pub struct Insights {
    /// Unix ms. `None` before the first sample.
    pub since_ms: Option<u64>,
    /// By name.
    pub rows: Arc<[InsightRow]>,
}

#[derive(Debug, Clone)]
pub struct Tick {
    pub snapshot: Snapshot,
    pub events: Vec<Event>,
    pub alerts: Vec<AlertFiring>,
    pub thermal: Option<ThermalState>,
    pub recording: Option<Recording>,
    pub insights: Option<Insights>,
}

impl Default for Insights {
    fn default() -> Self {
        Self {
            since_ms: None,
            rows: Arc::new([]),
        }
    }
}

/// The CSV files being written, and how far they are.
#[derive(Debug, Clone, PartialEq)]
pub struct Recording {
    pub files: Vec<String>,
    pub summary: Summary,
    /// Why nothing more is written.
    pub error: Option<String>,
}

/// Below this, in % of a core, a process isn't recorded.
const LEAST_CPU: f64 = 0.5;

/// Writes every sample down, as `metron record` does.
struct Recorder {
    /// Gone after a write that failed.
    session: Option<Session<BufWriter<File>>>,
    state: Recording,
}

impl Recorder {
    fn new(folder: &Path, stamp: &str, now_ms: u64) -> io::Result<Self> {
        fs::create_dir_all(folder)?;
        let system = folder.join(format!("metron-{stamp}.csv"));
        let processes = folder.join(format!("metron-{stamp}-procs.csv"));
        let session = Session::create(&system, Some(&processes), LEAST_CPU, now_ms)?;
        Ok(Self {
            session: Some(session),
            state: Recording {
                files: [system, processes].map(|p| p.display().to_string()).into(),
                summary: Summary::default(),
                error: None,
            },
        })
    }

    fn write(&mut self, snapshot: &Snapshot) {
        let Some(session) = &mut self.session else {
            return;
        };
        match session.write(snapshot) {
            Ok(()) => self.state.summary = session.summary(),
            Err(e) => {
                self.state.error = Some(e.to_string());
                self.session = None;
            }
        }
    }
}

enum Source {
    Live(Box<Sampler>, Box<Monitor>),
    /// Made-up data, by the second.
    Demo(i64, Box<Monitor>),
}

pub struct Feed {
    source: Source,
    recorder: Option<Recorder>,
}

impl Feed {
    /// Takes about 120 ms.
    pub fn new(demo: bool) -> Result<Self> {
        let source = if demo {
            Source::Demo(0, Box::default())
        } else {
            Source::Live(Box::new(Sampler::new()?), Box::default())
        };
        let recorder = None;
        Ok(Self { source, recorder })
    }

    pub fn tick(&mut self, request: Request) -> Result<Tick> {
        // A recording has everything, whatever the window shows.
        let records = self.recorder.as_ref().is_some_and(|r| r.session.is_some());
        let mut tick = match &mut self.source {
            Source::Demo(second, monitor) => {
                *second += 1;
                let mut tick = demo::tick(*second);
                if !(request.power || records) {
                    demo::without_sensors(&mut tick.snapshot);
                    tick.snapshot.power_status = SourceStatus::NotRead;
                }
                tick.alerts = monitor.ingest(&tick.snapshot).alerts;
                tick
            }
            Source::Live(sampler, monitor) => {
                let every_tick = |on: bool| (on || records).then_some(Duration::ZERO);
                sampler.set_extras(Extras {
                    process_gpu: every_tick(request.gpu),
                    process_network: every_tick(request.network),
                });
                sampler.set_power(request.power || records);
                let snapshot = sampler.tick()?;
                let found = monitor.ingest(&snapshot);
                Tick {
                    events: found.events,
                    alerts: found.alerts,
                    snapshot,
                    thermal: thermal_state(),
                    recording: None,
                    insights: None,
                }
            }
        };
        if let Some(recorder) = &mut self.recorder {
            recorder.write(&tick.snapshot);
            tick.recording = Some(recorder.state.clone());
        }
        tick.insights = request.insights.then(|| self.insights());
        Ok(tick)
    }

    fn monitor(&mut self) -> &mut Monitor {
        let (Source::Live(_, monitor) | Source::Demo(_, monitor)) = &mut self.source;
        monitor
    }

    /// The totals up to the last sample.
    pub fn insights(&mut self) -> Insights {
        let insights = self.monitor().insights();
        Insights {
            since_ms: insights.since_ms(),
            rows: insights.rows().into_iter().cloned().collect(),
        }
    }

    /// Counts again from the next sample on.
    pub fn reset_insights(&mut self) {
        self.monitor().reset_insights();
    }

    /// The Mac's cores, which never change.
    pub fn topology(&self) -> Topology {
        match &self.source {
            Source::Live(sampler, _) => sampler.topology().clone(),
            Source::Demo(..) => demo::topology(),
        }
    }

    /// What to watch for from the next sample on.
    pub fn set_rules(&mut self, rules: Vec<AlertRule>) {
        self.monitor().set_rules(rules);
    }

    /// Writes two files into `folder` from now on. `stamp` is part of their
    /// names.
    pub fn start_recording(
        &mut self,
        folder: &Path,
        stamp: &str,
        now_ms: u64,
    ) -> io::Result<Recording> {
        let recorder = Recorder::new(folder, stamp, now_ms)?;
        Ok(self.recorder.insert(recorder).state.clone())
    }

    /// Closes the files.
    pub fn stop_recording(&mut self) -> Option<Recording> {
        self.recorder.take().map(|r| r.state)
    }
}

#[cfg(test)]
mod tests {
    use super::{Feed, Request};
    use crate::testing::Folder;
    use metron_sampler::record::Session;
    use std::fs::{self, File};
    use std::io::BufWriter;

    #[test]
    fn a_recording_has_a_line_per_sample_in_two_files() {
        let folder = Folder::new("recording");
        let mut feed = Feed::new(true).unwrap();
        let place = folder.path().join("Metron");
        let started = feed
            .start_recording(&place, "2026-01-15-100000", 0)
            .unwrap();
        assert_eq!(started.files.len(), 2);
        assert!(started.files[0].ends_with("Metron/metron-2026-01-15-100000.csv"));
        assert!(started.files[1].ends_with("-100000-procs.csv"));
        for _ in 0..3 {
            let tick = feed.tick(Request::default()).unwrap();
            assert_eq!(tick.recording.unwrap().error, None);
        }
        let ended = feed.stop_recording().unwrap();
        assert_eq!((ended.summary.rows, ended.summary.seconds), (3, 3.));
        let lines = |i: usize| fs::read_to_string(&ended.files[i]).unwrap().lines().count();
        assert_eq!(lines(0), 4, "a heading and three samples");
        assert_eq!(lines(1), ended.summary.proc_rows + 1);
        assert!(ended.summary.proc_rows > 10);
        // Nothing is written after that, and it can start again.
        assert!(feed.tick(Request::default()).unwrap().recording.is_none());
        assert_eq!(feed.stop_recording(), None);
        assert_eq!(lines(0), 4);
        assert!(feed.start_recording(&place, "2026-01-15-100009", 0).is_ok());
        assert_eq!(fs::read_dir(&place).unwrap().count(), 4);
    }

    #[test]
    fn a_write_that_fails_ends_the_recording_and_nothing_else() {
        let folder = Folder::new("full-disk");
        let mut feed = Feed::new(true).unwrap();
        feed.start_recording(folder.path(), "x", 0).unwrap();
        feed.tick(Request::default()).unwrap();
        // A file nobody can write to stands in for a full disk.
        let recorder = feed.recorder.as_mut().unwrap();
        let file = BufWriter::new(File::open(&recorder.state.files[0]).unwrap());
        recorder.session = Some(Session::new(file, None, 0., 0).unwrap());
        let state = feed.tick(Request::default()).unwrap().recording.unwrap();
        assert!(state.error.is_some());
        assert_eq!(state.summary.rows, 1, "as far as it got");
        let later = feed.tick(Request::default()).unwrap().recording.unwrap();
        assert_eq!(later, state);
        assert_eq!(feed.stop_recording(), Some(state));
    }

    #[test]
    fn a_folder_that_cannot_be_written_to_starts_nothing() {
        let folder = Folder::new("no-recording");
        let file = folder.path().join("file");
        fs::write(&file, "").unwrap();
        let mut feed = Feed::new(true).unwrap();
        assert!(feed.start_recording(&file, "x", 0).is_err());
        assert!(feed.tick(Request::default()).unwrap().recording.is_none());
    }
}
