//! What each plugin costs: the processor time its code took, how many calls
//! into it ran, and what its instances hold in memory.
//!
//! The helper measures all three around every call it makes into a plugin
//! (the thread's own clock on Linux, the wall clock elsewhere) and tells the
//! parent each plugin's totals at most once a second, with one more report
//! within a second of the last call. What is kept here is those totals and,
//! for the last ten seconds, what each report added, so the page can say what
//! a plugin is doing now and not only what it did since Yapfast started.
//!
//! Nothing here is per call: one report a second per running plugin, a few
//! numbers each, and a ring of at most [`RING`] of them.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// How far back "now" reaches.
pub const RECENT: Duration = Duration::from_secs(10);

/// The most reports kept for [`RECENT`]: the helper sends one a second, so
/// this is room for twice as many before the oldest go.
const RING: usize = 24;

/// One plugin's measured cost.
#[derive(Clone, Debug, Default)]
pub struct Usage {
    /// What each report added, the oldest first, for the last ten seconds.
    added: VecDeque<(Instant, Duration, u64)>,
    /// The helper's totals as it last told them, to take the next report's
    /// difference from: they start again at zero when the helper does.
    told_cpu: Duration,
    told_calls: u64,
    /// Everything since Yapfast started, across helper restarts.
    pub cpu: Duration,
    pub calls: u64,
    /// What its instances hold in linear memory, as last told; `None` where
    /// the helper can't measure it, or before it said.
    pub memory: Option<u64>,
    /// The most it held at once since Yapfast started.
    pub peak_memory: Option<u64>,
}

/// What the page shows of one plugin's cost.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// Processor time and calls in the last ten seconds.
    pub recent_cpu: Duration,
    pub recent_calls: u64,
    pub cpu: Duration,
    pub calls: u64,
    pub memory: Option<u64>,
    pub peak_memory: Option<u64>,
}

impl Shown {
    /// The share of one processor core it took over the last ten seconds, as
    /// a percentage.
    pub fn recent_percent(&self) -> f64 {
        self.recent_cpu.as_secs_f64() / RECENT.as_secs_f64() * 100.0
    }
}

impl Usage {
    /// Takes one report of the helper's: its totals since it started, and the
    /// memory now.
    pub fn note(&mut self, now: Instant, cpu: Duration, calls: u64, memory: Option<u64>) {
        // A total smaller than the last one is a helper that started again,
        // whose count began at zero: what it says is all new.
        let restarted = cpu < self.told_cpu || calls < self.told_calls;
        let (added_cpu, added_calls) = if restarted {
            (cpu, calls)
        } else {
            (cpu - self.told_cpu, calls - self.told_calls)
        };
        self.told_cpu = cpu;
        self.told_calls = calls;
        self.cpu += added_cpu;
        self.calls += added_calls;
        if !added_cpu.is_zero() || added_calls > 0 {
            if self.added.len() == RING {
                self.added.pop_front();
            }
            self.added.push_back((now, added_cpu, added_calls));
        }
        if memory.is_some() {
            self.memory = memory;
            self.peak_memory = self.peak_memory.max(memory);
        }
        self.forget_old(now);
    }

    /// The helper stopped, so no instance holds anything any more.
    pub fn stopped(&mut self) {
        if self.memory.is_some() {
            self.memory = Some(0);
        }
    }

    fn forget_old(&mut self, now: Instant) {
        while self
            .added
            .front()
            .is_some_and(|(at, _, _)| now.duration_since(*at) > RECENT)
        {
            self.added.pop_front();
        }
    }

    /// What the page shows, as of `now`.
    pub fn shown(&self, now: Instant) -> Shown {
        let (recent_cpu, recent_calls) = self
            .added
            .iter()
            .filter(|(at, _, _)| now.duration_since(*at) <= RECENT)
            .fold((Duration::ZERO, 0), |(cpu, calls), (_, added, more)| {
                (cpu + *added, calls + more)
            });
        Shown {
            recent_cpu,
            recent_calls,
            cpu: self.cpu,
            calls: self.calls,
            memory: self.memory,
            peak_memory: self.peak_memory,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn the_last_ten_seconds_are_what_the_reports_in_them_added() {
        let start = Instant::now();
        let mut usage = Usage::default();
        usage.note(start, ms(100), 10, Some(1 << 20));
        usage.note(start + Duration::from_secs(5), ms(150), 15, Some(2 << 20));
        let shown = usage.shown(start + Duration::from_secs(6));
        assert_eq!(shown.recent_cpu, ms(150));
        assert_eq!(shown.recent_calls, 15);
        assert_eq!(shown.memory, Some(2 << 20));
        // Eleven seconds after the first report, only the second is recent.
        let shown = usage.shown(start + Duration::from_secs(11));
        assert_eq!(shown.recent_cpu, ms(50));
        assert_eq!(shown.cpu, ms(150), "the total keeps everything");
        // A plugin nobody calls costs nothing now.
        assert_eq!(
            usage.shown(start + Duration::from_secs(30)).recent_cpu,
            ms(0)
        );
    }

    #[test]
    fn a_helper_that_started_again_counts_from_zero_on_top() {
        let start = Instant::now();
        let mut usage = Usage::default();
        usage.note(start, ms(400), 40, None);
        usage.note(start + Duration::from_secs(1), ms(30), 3, None);
        let shown = usage.shown(start + Duration::from_secs(1));
        assert_eq!(shown.cpu, ms(430));
        assert_eq!(shown.calls, 43);
        assert_eq!(shown.memory, None, "never measured");
    }

    #[test]
    fn the_peak_is_the_most_it_held() {
        let start = Instant::now();
        let mut usage = Usage::default();
        usage.note(start, ms(1), 1, Some(5));
        usage.note(start, ms(2), 2, Some(9));
        usage.note(start, ms(3), 3, Some(4));
        usage.stopped();
        let shown = usage.shown(start);
        assert_eq!((shown.memory, shown.peak_memory), (Some(0), Some(9)));
        assert!((usage.shown(start).recent_percent() - 0.03).abs() < 1e-9);
    }
}
