//! Pairs shutdowns with the starts after them.

use crate::raw::Boot;

/// The kernel's own time of the last start and the recorded one differ by
/// some seconds.
const SAME_MS: u64 = 60_000;

/// `records` are times (Unix ms) and whether each is a start; otherwise it is
/// a shutdown. `last` is the last start as the kernel has it, in case nothing
/// was recorded.
pub(crate) fn pair(mut records: Vec<(u64, bool)>, last: Option<u64>) -> Vec<Boot> {
    let is_known = |ms: u64| records.iter().any(|r| r.1 && r.0.abs_diff(ms) <= SAME_MS);
    if let Some(ms) = last.filter(|&ms| !is_known(ms)) {
        records.push((ms, true));
    }
    records.sort_unstable();
    let mut boots = Vec::new();
    let mut shut_down_ms = None;
    for (ms, is_start) in records {
        if is_start {
            boots.push(Boot {
                shut_down_ms: shut_down_ms.take(),
                started_ms: ms,
            });
        } else {
            shut_down_ms = Some(ms);
        }
    }
    boots
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boot(shut_down_ms: Option<u64>, started_ms: u64) -> Boot {
        Boot {
            shut_down_ms,
            started_ms,
        }
    }

    #[test]
    fn a_start_belongs_to_the_shutdown_before_it() {
        const HOUR: u64 = 3_600_000;
        let records = vec![
            (9 * HOUR, true), // crashed: no shutdown before it
            (5 * HOUR, true),
            (4 * HOUR, false),
            (HOUR, true),
        ];
        let expected = [
            boot(None, HOUR),
            boot(Some(4 * HOUR), 5 * HOUR),
            boot(None, 9 * HOUR),
        ];
        assert_eq!(pair(records.clone(), None), expected);
        // The kernel's time is the same start a little later…
        assert_eq!(pair(records.clone(), Some(9 * HOUR + 20_000)), expected);
        // …or one that wasn't recorded.
        let last = pair(records, Some(12 * HOUR)).pop();
        assert_eq!(last, Some(boot(None, 12 * HOUR)));
        assert_eq!(pair(vec![], Some(7)), [boot(None, 7)]);
        assert_eq!(pair(vec![(3, false)], None), []);
    }
}
