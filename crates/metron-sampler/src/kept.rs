//! Figures that change slowly and cost a lot to read.

use std::time::Duration;

/// Repeats a figure until it is time to read it again.
#[derive(Debug)]
pub(crate) struct Kept<T> {
    every_ns: u64,
    /// The last figure and when it was read.
    last: Option<(u64, T)>,
}

impl<T> Kept<T> {
    /// Ticks come a little early or late: reading every tenth one has to
    /// stay every tenth.
    const SLACK_NS: u64 = 500_000_000;

    pub(crate) fn new(every: Duration) -> Self {
        Self {
            every_ns: every.as_nanos() as u64,
            last: None,
        }
    }

    pub(crate) fn is_due(&self, now_ns: u64) -> bool {
        self.last.as_ref().is_none_or(|(read_ns, _)| {
            now_ns.saturating_sub(*read_ns) + Self::SLACK_NS >= self.every_ns
        })
    }

    pub(crate) fn keep(&mut self, figure: T, now_ns: u64) {
        self.last = Some((now_ns, figure));
    }

    pub(crate) fn get(&self) -> Option<&T> {
        self.last.as_ref().map(|(_, figure)| figure)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_a_figure_until_it_is_due() {
        let mut kept = Kept::new(Duration::from_secs(10));
        let mut reads = vec![];
        // A tick every second, each a bit late or early.
        for tick in 0..=30_u64 {
            let now_ns = 5_000_000_000 + tick * 1_000_000_000 + (tick % 3) * 40_000_000;
            if kept.is_due(now_ns) {
                kept.keep(tick, now_ns);
                reads.push(tick);
            }
            assert_eq!(kept.get(), Some(&(tick / 10 * 10)));
        }
        assert_eq!(reads, [0, 10, 20, 30]);
    }

    #[test]
    fn is_due_after_a_pause() {
        let mut kept = Kept::new(Duration::from_secs(10));
        assert!(kept.is_due(0) && kept.get().is_none());
        kept.keep('a', 0);
        assert!(!kept.is_due(9_000_000_000));
        assert!(kept.is_due(3_600_000_000_000));
    }
}
