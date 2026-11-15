//! Frame statistics (D7 of `reactive-app-verification`): what `prism run --frame-stats` measures
//! of each app's frames and reports on stderr when `runApp` returns.
//!
//! - **A frame** is the program thread's work for one presented image: from `runApp`'s start,
//!   or the end of the previous present, up to and including the next present. Headless, the
//!   script's `frame` command is the present, and work after the last one forms a last frame.
//!   Its time is the busy time of its frame-loop iterations: waiting for events, `dump`
//!   commands, `edit` and `wait reload` are not counted, nor are the dumps' allocations.
//!   Neither is what an event script does for itself: finding the node a target names, and
//!   freeing a line once it ran, so that the report shows the app's allocations only.
//! - **Stages** are summed per frame: `events` (hit testing and handlers of presses, releases,
//!   characters, keys and resizes), `reload` (applying reloads at the reload point),
//!   `recomposition` (every pass), `layout`, `display list` (building it) and `frame` (the
//!   whole). A stage that did not run in a frame has no sample for it.
//! - **The thread's own counters** (D2 of `frame-measurement`) are read at the end of each
//!   frame, where the platform has them ([`crate::thread_clock`]): `frame cpu`, the processor
//!   time the program thread used since the previous frame ended, `frame instructions`, the
//!   instructions it ran, and how many frames spent any of that time on an efficiency core,
//!   with the processor time of the others apart (`frame cpu on performance cores`): an
//!   efficiency core takes several times longer over the same frame, and which core a frame
//!   gets is the system's choice, so only the frames of one kind of core compare.
//!   What is not measured is taken out of them as it is out of the frame's time. A thread that
//!   waits uses no processor, so waiting for events is in none of them; unlike the frame's
//!   time, they do not grow when the thread waits for a core or runs on a slow one, which is
//!   what makes the instructions the same from run to run. A reading that the system refuses
//!   ends them for the run: the report then says nothing of the thread's counters, rather
//!   than a frame of zeros and one that holds everything since.
//! - **Pauses** of an event script are counted, with the time the thread slept in all.
//! - **Allocations** are the program thread's, from `prism_runtime::allocation_counter`, which
//!   the `prism` binary enables with the option: per frame, and live after each frame.
//! - **Measuring allocates nothing.** Each stage keeps a [`Histogram`] of fixed buckets,
//!   allocated once when the app starts, so the report's own bookkeeping never shows up in the
//!   allocations it reports. Maxima are exact; medians and percentiles are nearest-rank, the
//!   mean of the values that share the bucket of that rank, so within 1 % and exact when those
//!   values are equal.
//!
//! The report's lines all start with `frame stats: ` ([`FrameStatistics::report`]).

use crate::thread_clock::{Capabilities, ThreadClock, ThreadUsage};
use std::fmt::Write;
use std::time::Duration;

/// Values below this are counted exactly, one bucket each.
const EXACT: u64 = 128;
/// The buckets of each power of two at and above [`EXACT`]: its upper half, 64 wide.
const PER_OCTAVE: u64 = 64;
/// The highest power of two counted apart: 2^37 ns is about 137 s, above the 100 s the
/// histograms must cover. Larger values share the last bucket.
const HIGHEST_EXPONENT: u32 = 37;
/// How many buckets a histogram has.
pub const BUCKETS: usize = (EXACT + (HIGHEST_EXPONENT as u64 - 6) * PER_OCTAVE) as usize;

/// A log-linear histogram of `u64` values, nanoseconds or counts: exact below 128, and with
/// 64 buckets per power of two above, so the values of a bucket are within 1/64 of one
/// another. Each bucket keeps the sum of its values and stands for their mean, which is within
/// 1/64 of every value in it and is the value itself when they are equal, as the instructions
/// of a program's frames mostly are. It holds its buckets inline, so building one allocates
/// nothing and a `const` one can be a static.
#[derive(Clone)]
pub struct Histogram {
    buckets: [u32; BUCKETS],
    sums: [u64; BUCKETS],
    count: u64,
    min: u64,
    max: u64,
}

impl std::fmt::Debug for Histogram {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Histogram")
            .field("count", &self.count)
            .field("min", &self.min)
            .field("max", &self.max)
            .finish_non_exhaustive()
    }
}

impl Default for Histogram {
    fn default() -> Histogram {
        Histogram::new()
    }
}

/// The bucket of `value`.
fn bucket(value: u64) -> usize {
    if value < EXACT {
        return value as usize;
    }
    let exponent = (63 - value.leading_zeros()).min(HIGHEST_EXPONENT);
    let value = value.min((1u64 << (HIGHEST_EXPONENT + 1)) - 1);
    let sub = (value >> (exponent - 6)) - PER_OCTAVE;
    (EXACT + (exponent as u64 - 7) * PER_OCTAVE + sub) as usize
}

/// The midpoint of bucket `index`.
#[cfg(test)]
fn representative(index: usize) -> u64 {
    let index = index as u64;
    if index < EXACT {
        return index;
    }
    let offset = index - EXACT;
    let exponent = 7 + offset / PER_OCTAVE;
    let sub = PER_OCTAVE + offset % PER_OCTAVE;
    let width = 1u64 << (exponent - 6);
    sub * width + width / 2
}

impl Histogram {
    /// An empty histogram.
    pub const fn new() -> Histogram {
        Histogram {
            buckets: [0; BUCKETS],
            sums: [0; BUCKETS],
            count: 0,
            min: u64::MAX,
            max: 0,
        }
    }

    /// Counts `value`.
    pub fn record(&mut self, value: u64) {
        let index = bucket(value);
        self.buckets[index] = self.buckets[index].saturating_add(1);
        self.sums[index] = self.sums[index].saturating_add(value);
        self.count += 1;
        self.min = self.min.min(value);
        self.max = self.max.max(value);
    }

    /// Counts a duration, in nanoseconds.
    pub fn record_duration(&mut self, duration: Duration) {
        self.record(duration.as_nanos().min(u64::MAX as u128) as u64);
    }

    /// How many values were counted.
    pub fn count(&self) -> u64 {
        self.count
    }

    /// The largest value counted, exactly, or `None` before any.
    pub fn max(&self) -> Option<u64> {
        (self.count > 0).then_some(self.max)
    }

    /// The nearest-rank `percentile`, from 0 to 100, or `None` before any value: the mean of
    /// the smallest bucket at or below which `ceil(percentile / 100 × count)` values lie, kept
    /// between the smallest and the largest value, so a histogram of one value, or of equal
    /// values, gives that value exactly. The last rank is the largest value.
    pub fn percentile(&self, percentile: f64) -> Option<u64> {
        if self.count == 0 {
            return None;
        }
        let rank = ((percentile / 100.0 * self.count as f64).ceil() as u64).clamp(1, self.count);
        if rank == self.count {
            return Some(self.max);
        }
        let mut seen = 0u64;
        for (index, &count) in self.buckets.iter().enumerate() {
            seen += count as u64;
            if seen >= rank {
                let mean = self.sums[index] / count as u64;
                return Some(mean.clamp(self.min, self.max));
            }
        }
        Some(self.max)
    }

    /// The median, nearest-rank.
    pub fn median(&self) -> Option<u64> {
        self.percentile(50.0)
    }

    /// Forgets every value.
    pub fn clear(&mut self) {
        self.buckets.fill(0);
        self.sums.fill(0);
        self.count = 0;
        self.min = u64::MAX;
        self.max = 0;
    }
}

/// `<name> median <m> ms, p90 <q> ms, p99 <p> ms, max <x> ms`, or `<name> none`, of a
/// histogram of nanoseconds, as a report line after `frame stats: `.
pub fn stage_line(out: &mut String, name: &str, histogram: &Histogram) {
    let milliseconds = |nanoseconds: u64| nanoseconds as f64 / 1_000_000.0;
    match (
        histogram.median(),
        histogram.percentile(90.0),
        histogram.percentile(99.0),
        histogram.max(),
    ) {
        (Some(median), Some(p90), Some(p99), Some(max)) => {
            let _ = write!(
                out,
                "frame stats: {} median {:.3} ms, p90 {:.3} ms, p99 {:.3} ms, max {:.3} ms",
                name,
                milliseconds(median),
                milliseconds(p90),
                milliseconds(p99),
                milliseconds(max)
            );
        }
        _ => {
            let _ = write!(out, "frame stats: {} none", name);
        }
    }
}

/// `<name> median <m>, p90 <q>, p99 <p>, max <x>`, or `<name> none`, of a histogram of counts,
/// as a report line after `frame stats: `.
pub fn count_line(out: &mut String, name: &str, histogram: &Histogram) {
    match (
        histogram.median(),
        histogram.percentile(90.0),
        histogram.percentile(99.0),
        histogram.max(),
    ) {
        (Some(median), Some(p90), Some(p99), Some(max)) => {
            let _ = write!(
                out,
                "frame stats: {} median {}, p90 {}, p99 {}, max {}",
                name, median, p90, p99, max
            );
        }
        _ => {
            let _ = write!(out, "frame stats: {} none", name);
        }
    }
}

/// The stages of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Events,
    Reload,
    Recomposition,
    Layout,
    DisplayList,
}

const STAGES: usize = 5;

/// What one app's frames measured, and the frame being measured.
#[derive(Debug)]
pub struct FrameStatistics {
    stages: [Histogram; STAGES],
    frame: Histogram,
    /// The program thread's processor time and instructions per frame, where the platform
    /// counts them (`capabilities`), and the frames that spent time on an efficiency core.
    cpu: Histogram,
    /// The processor time of the frames that spent none of it on an efficiency core.
    performance_cpu: Histogram,
    instructions: Histogram,
    frames_on_efficiency_cores: u64,
    clock: ThreadClock,
    capabilities: Capabilities,
    allocations: Histogram,
    frames: u64,
    input_events: u64,
    passes: u64,
    reloads: u64,
    frames_without_allocations: u64,
    smallest_live: u64,
    largest_live: u64,
    /// From `runApp`'s call, and from the run's start, to the end of the first composition and
    /// layout.
    first_frame_after_run_app: Option<Duration>,
    first_frame_after_start: Option<Duration>,
    /// The pauses of the event script, and the time the thread slept in them.
    pauses: u64,
    paused: Duration,
    // The frame being measured.
    current: [Option<u64>; STAGES],
    busy: u64,
    work: bool,
    /// The thread's counters when the frame started, and what instrumentation used of them
    /// since.
    usage_at_start: ThreadUsage,
    excluded_usage: ThreadUsage,
    allocations_at_start: u64,
    excluded_allocations: u64,
    /// The allocations less the frees that instrumentation made since the app started, which
    /// are not live allocations of the app: negative once an event script freed lines that
    /// were allocated before the app started.
    excluded_live: i64,
}

impl FrameStatistics {
    /// The statistics of an app whose frame starts now, with the program thread's allocation
    /// count `allocations`. Allocated once, when the app starts.
    pub fn new(allocations: u64) -> Box<FrameStatistics> {
        let clock = ThreadClock::new();
        FrameStatistics::with_clock(allocations, clock, clock.capabilities())
    }

    /// The thread's counters now, or `None` when nothing is counted: the platform counts
    /// nothing, or the system refused a reading, after which the report holds none of the
    /// thread's lines (a refused reading is not a usage of zero).
    fn read(&mut self) -> Option<ThreadUsage> {
        if self.capabilities == Capabilities::default() {
            return None;
        }
        let usage = self.clock.now();
        if usage.is_none() {
            self.capabilities = Capabilities::default();
        }
        usage
    }

    /// [`FrameStatistics::new`] reading `clock`, and reporting what `capabilities` names: a
    /// test reports counters the platform does not have, from the usage it gives each frame.
    pub fn with_clock(
        allocations: u64,
        clock: ThreadClock,
        capabilities: Capabilities,
    ) -> Box<FrameStatistics> {
        Box::new(FrameStatistics {
            stages: [
                Histogram::new(),
                Histogram::new(),
                Histogram::new(),
                Histogram::new(),
                Histogram::new(),
            ],
            frame: Histogram::new(),
            cpu: Histogram::new(),
            performance_cpu: Histogram::new(),
            instructions: Histogram::new(),
            frames_on_efficiency_cores: 0,
            clock,
            capabilities,
            allocations: Histogram::new(),
            frames: 0,
            input_events: 0,
            passes: 0,
            reloads: 0,
            frames_without_allocations: 0,
            smallest_live: u64::MAX,
            largest_live: 0,
            first_frame_after_run_app: None,
            first_frame_after_start: None,
            pauses: 0,
            paused: Duration::ZERO,
            current: [None; STAGES],
            busy: 0,
            work: false,
            usage_at_start: clock.now().unwrap_or_default(),
            excluded_usage: ThreadUsage::default(),
            allocations_at_start: allocations,
            excluded_allocations: 0,
            excluded_live: 0,
        })
    }

    /// Adds `duration` to `stage` of the current frame.
    pub fn stage(&mut self, stage: Stage, duration: Duration) {
        let slot = &mut self.current[stage as usize];
        *slot = Some(slot.unwrap_or(0) + duration.as_nanos() as u64);
        self.work = true;
    }

    /// Adds busy time to the current frame.
    pub fn busy(&mut self, duration: Duration) {
        self.busy += duration.as_nanos() as u64;
    }

    /// Counts an input event, a pass or an applied reload.
    pub fn input_event(&mut self) {
        self.input_events += 1;
        self.work = true;
    }

    pub fn passes(&mut self, passes: u64) {
        self.passes += passes;
        if passes > 0 {
            self.work = true;
        }
    }

    pub fn reload(&mut self) {
        self.reloads += 1;
        self.work = true;
    }

    /// Excludes the `allocations` and `frees` the program thread made for instrumentation (a
    /// dump, an event script's own work): the allocations from the current frame, and both
    /// from the live allocations after every later frame.
    pub fn exclude(&mut self, allocations: u64, frees: u64) {
        self.excluded_allocations += allocations;
        self.excluded_live += allocations as i64 - frees as i64;
    }

    /// What the program thread has used so far, to take out of the current frame what
    /// instrumentation uses ([`FrameStatistics::exclude_usage`]); `None` when nothing is
    /// counted.
    pub fn usage(&mut self) -> Option<ThreadUsage> {
        self.read()
    }

    /// Excludes from the current frame what the program thread used since `before` for
    /// instrumentation: its processor time and instructions are no work of the app.
    pub fn exclude_usage(&mut self, before: Option<ThreadUsage>) {
        if let (Some(before), Some(now)) = (before, self.read()) {
            self.excluded_usage.add(now.since(before));
        }
    }

    /// Counts a pause of the event script, in which the thread slept for `slept`.
    pub fn pause(&mut self, slept: Duration) {
        self.pauses += 1;
        self.paused += slept;
    }

    /// Records that the first composition and layout are done, at these times.
    pub fn first_frame_ready(&mut self, after_run_app: Duration, after_start: Duration) {
        if self.first_frame_after_run_app.is_none() {
            self.first_frame_after_run_app = Some(after_run_app);
            self.first_frame_after_start = Some(after_start);
        }
    }

    /// Whether anything happened since the last frame ended.
    pub fn has_work(&self) -> bool {
        self.work
    }

    /// Ends the current frame, the program thread's counts of allocations and frees being
    /// `allocations` and `frees`.
    pub fn end_frame(&mut self, allocations: u64, frees: u64) {
        // Without a reading nothing of the thread is recorded: `read` saw to that.
        let usage = self.read().unwrap_or_default();
        self.end_frame_with(allocations, frees, usage);
    }

    /// [`FrameStatistics::end_frame`] with the program thread's counters reading `usage`.
    pub fn end_frame_with(&mut self, allocations: u64, frees: u64, usage: ThreadUsage) {
        for (histogram, value) in self.stages.iter_mut().zip(self.current.iter_mut()) {
            if let Some(nanoseconds) = value.take() {
                histogram.record(nanoseconds);
            }
        }
        self.frame.record(self.busy);
        let used = usage.since(self.usage_at_start).since(self.excluded_usage);
        if self.capabilities.cpu {
            self.cpu.record(used.cpu);
        }
        if self.capabilities.instructions {
            self.instructions.record(used.instructions);
        }
        if used.efficiency > 0 {
            self.frames_on_efficiency_cores += 1;
        } else if self.capabilities.core_kinds {
            self.performance_cpu.record(used.cpu);
        }
        self.usage_at_start = usage;
        self.excluded_usage = ThreadUsage::default();
        let made = allocations
            .saturating_sub(self.allocations_at_start)
            .saturating_sub(self.excluded_allocations);
        self.allocations.record(made);
        if made == 0 {
            self.frames_without_allocations += 1;
        }
        let live = (allocations.saturating_sub(frees) as i64 - self.excluded_live).max(0) as u64;
        self.smallest_live = self.smallest_live.min(live);
        self.largest_live = self.largest_live.max(live);
        self.frames += 1;
        self.busy = 0;
        self.work = false;
        self.allocations_at_start = allocations;
        self.excluded_allocations = 0;
    }

    /// The report's lines, each followed by a newline: the counts, the stages, the frame, the
    /// thread's counters where the platform has them, the lines of `window` (the window's
    /// raster and input-to-present lines), the pauses of a script that paused, then the
    /// allocations.
    pub fn report(&self, window: &[String]) -> String {
        let mut out = String::new();
        let milliseconds = |duration: Option<Duration>| {
            duration.map_or(0.0, |duration| duration.as_secs_f64() * 1000.0)
        };
        let _ = writeln!(
            out,
            "frame stats: frames {}, events {}, passes {}, reloads {}, first frame ready {:.3} ms after runApp, {:.3} ms after start",
            self.frames,
            self.input_events,
            self.passes,
            self.reloads,
            milliseconds(self.first_frame_after_run_app),
            milliseconds(self.first_frame_after_start),
        );
        let names = [
            (Stage::Events, "events"),
            (Stage::Reload, "reload"),
            (Stage::Recomposition, "recomposition"),
            (Stage::Layout, "layout"),
            (Stage::DisplayList, "display list"),
        ];
        for (stage, name) in names {
            if stage == Stage::Reload && self.reloads == 0 {
                continue;
            }
            stage_line(&mut out, name, &self.stages[stage as usize]);
            out.push('\n');
        }
        stage_line(&mut out, "frame", &self.frame);
        out.push('\n');
        if self.capabilities.cpu {
            stage_line(&mut out, "frame cpu", &self.cpu);
            out.push('\n');
        }
        if self.capabilities.core_kinds {
            stage_line(
                &mut out,
                "frame cpu on performance cores",
                &self.performance_cpu,
            );
            out.push('\n');
        }
        if self.capabilities.instructions {
            count_line(&mut out, "frame instructions", &self.instructions);
            out.push('\n');
        }
        if self.capabilities.core_kinds {
            let _ = writeln!(
                out,
                "frame stats: frames on efficiency cores {} of {}",
                self.frames_on_efficiency_cores, self.frames
            );
        }
        for line in window {
            out.push_str(line);
            out.push('\n');
        }
        if self.pauses > 0 {
            let _ = writeln!(
                out,
                "frame stats: pauses {}, {:.3} ms asleep",
                self.pauses,
                self.paused.as_secs_f64() * 1000.0
            );
        }
        let _ = writeln!(
            out,
            "frame stats: allocations per frame median {}, max {}, none in {} of {} frames",
            self.allocations.median().unwrap_or(0),
            self.allocations.max().unwrap_or(0),
            self.frames_without_allocations,
            self.frames
        );
        let smallest = if self.frames == 0 {
            0
        } else {
            self.smallest_live
        };
        let _ = writeln!(
            out,
            "frame stats: live allocations after each frame from {} to {}",
            smallest, self.largest_live
        );
        out
    }

    /// The histogram of a stage, for tests.
    pub fn stage_histogram(&self, stage: Stage) -> &Histogram {
        &self.stages[stage as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A deterministic spread of values over the histograms' range.
    fn samples() -> Vec<u64> {
        let mut state = 0x2545_f491_4f6c_dd1du64;
        (0..20_000)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                // From 1 µs to 100 s, spread over the decades.
                let base = 10u64.pow(3 + (state % 8) as u32);
                base + (state >> 8) % (9 * base)
            })
            .collect()
    }

    #[test]
    fn percentiles_are_within_one_percent_and_the_maximum_is_exact() {
        let values = samples();
        let mut histogram = Histogram::new();
        for &value in &values {
            histogram.record(value);
        }
        let mut sorted = values.clone();
        sorted.sort_unstable();
        for percentile in [1.0, 10.0, 50.0, 90.0, 99.0, 99.9, 100.0] {
            let rank = ((percentile / 100.0 * sorted.len() as f64).ceil() as usize).max(1);
            let exact = sorted[rank - 1] as f64;
            let estimate = histogram.percentile(percentile).unwrap() as f64;
            assert!(
                (estimate - exact).abs() <= exact * 0.01,
                "p{}: {} against {}",
                percentile,
                estimate,
                exact
            );
        }
        assert_eq!(histogram.max(), sorted.last().copied());
        assert_eq!(histogram.count(), values.len() as u64);
    }

    #[test]
    fn small_values_are_exact_and_an_empty_histogram_has_none() {
        let mut histogram = Histogram::new();
        assert_eq!(histogram.median(), None);
        assert_eq!(histogram.max(), None);
        for value in [0, 0, 2, 5, 127] {
            histogram.record(value);
        }
        assert_eq!(histogram.median(), Some(2));
        assert_eq!(histogram.percentile(100.0), Some(127));
        histogram.record(u64::MAX);
        assert_eq!(histogram.max(), Some(u64::MAX));
        histogram.clear();
        assert_eq!(histogram.count(), 0);
        let mut line = String::new();
        stage_line(&mut line, "events", &histogram);
        assert_eq!(line, "frame stats: events none");
    }

    /// A report of one frame, or of frames that all took the same, reads the same number as its
    /// median, 99th percentile and maximum, although the bucket's midpoint differs.
    #[test]
    fn percentiles_stay_between_the_smallest_and_largest_value() {
        let mut histogram = Histogram::new();
        histogram.record(629);
        assert_ne!(
            representative(bucket(629)),
            629,
            "629 is not its bucket's midpoint"
        );
        assert_eq!(histogram.median(), Some(629));
        assert_eq!(histogram.percentile(99.0), Some(629));
        histogram.record(629);
        histogram.record(629);
        assert_eq!(histogram.percentile(1.0), Some(629));
        histogram.clear();
        // Both lie in one bucket whose midpoint, 1,003,520, is above them both.
        histogram.record(999_999);
        histogram.record(1_000_001);
        let low = histogram.percentile(1.0).unwrap();
        let high = histogram.percentile(100.0).unwrap();
        assert!((999_999..=1_000_001).contains(&low), "{}", low);
        assert_eq!(high, 1_000_001);
    }

    /// ui: "Equal counts are reported exactly". A bucket stands for the mean of its values, so
    /// the instructions of frames that do the same work read as that count, not as a bucket's
    /// midpoint, and a change of a thousandth shows.
    #[test]
    fn a_bucket_stands_for_the_mean_of_its_values() {
        let mut histogram = Histogram::new();
        for _ in 0..50 {
            histogram.record(3_953_012);
        }
        // One frame that did much more: the first composition.
        histogram.record(31_000_000);
        assert_eq!(histogram.median(), Some(3_953_012));
        assert_eq!(histogram.percentile(90.0), Some(3_953_012));
        assert_eq!(histogram.max(), Some(31_000_000));
        assert_eq!(histogram.percentile(100.0), Some(31_000_000));
        histogram.clear();
        // Two counts of one bucket, alternating as a toggle's frames do: their mean.
        for _ in 0..10 {
            histogram.record(3_951_000);
            histogram.record(3_955_000);
        }
        assert_eq!(bucket(3_951_000), bucket(3_955_000));
        assert_eq!(histogram.median(), Some(3_953_000));
        let mut line = String::new();
        count_line(&mut line, "frame instructions", &histogram);
        assert_eq!(
            line,
            "frame stats: frame instructions median 3953000, p90 3953000, p99 3955000, max 3955000"
        );
        histogram.clear();
        line.clear();
        count_line(&mut line, "frame instructions", &histogram);
        assert_eq!(line, "frame stats: frame instructions none");
    }

    #[test]
    fn every_bucket_holds_the_values_it_stands_for() {
        for index in 0..BUCKETS - 1 {
            assert_eq!(bucket(representative(index)), index, "bucket {}", index);
        }
        assert_eq!(
            bucket(1 << 40),
            BUCKETS - 1,
            "larger values share the last bucket"
        );
    }

    /// What a report holds when the platform counts nothing of the thread.
    fn no_counters() -> Box<FrameStatistics> {
        FrameStatistics::with_clock(10, ThreadClock::new(), Capabilities::default())
    }

    #[test]
    fn a_report_of_two_frames() {
        let mut statistics = no_counters();
        statistics.passes(1);
        statistics.stage(Stage::Recomposition, Duration::from_micros(30));
        statistics.stage(Stage::Layout, Duration::from_micros(10));
        statistics.busy(Duration::from_micros(50));
        statistics.first_frame_ready(Duration::from_micros(45), Duration::from_millis(12));
        statistics.end_frame(14, 2);
        assert!(!statistics.has_work());
        statistics.input_event();
        statistics.stage(Stage::Events, Duration::from_micros(5));
        statistics.busy(Duration::from_micros(5));
        // Instrumentation allocated three times and freed five allocations, two of them made
        // before the app started: none counts in the frame, and the live count stays.
        statistics.exclude(3, 5);
        statistics.end_frame(17, 7);
        let report = statistics.report(&[]);
        assert_eq!(
            report,
            "frame stats: frames 2, events 1, passes 1, reloads 0, first frame ready 0.045 ms after runApp, 12.000 ms after start\n\
             frame stats: events median 0.005 ms, p90 0.005 ms, p99 0.005 ms, max 0.005 ms\n\
             frame stats: recomposition median 0.030 ms, p90 0.030 ms, p99 0.030 ms, max 0.030 ms\n\
             frame stats: layout median 0.010 ms, p90 0.010 ms, p99 0.010 ms, max 0.010 ms\n\
             frame stats: display list none\n\
             frame stats: frame median 0.005 ms, p90 0.050 ms, p99 0.050 ms, max 0.050 ms\n\
             frame stats: allocations per frame median 0, max 4, none in 1 of 2 frames\n\
             frame stats: live allocations after each frame from 12 to 12\n"
        );
    }

    /// ui: "A reading the system refuses is no reading". A frame is counted, then the system
    /// refuses the readings: the report holds none of the thread's lines, not a frame of zero
    /// processor time and instructions, and the frames, their times and their allocations are
    /// all there.
    #[test]
    fn a_report_after_a_refused_reading() {
        let all = Capabilities {
            cpu: true,
            instructions: true,
            core_kinds: true,
        };
        let mut statistics = FrameStatistics::with_clock(0, ThreadClock::new(), all);
        let start = statistics.usage_at_start;
        statistics.busy(Duration::from_micros(300));
        statistics.end_frame_with(
            0,
            0,
            ThreadUsage {
                cpu: start.cpu + 250_000,
                efficiency: start.efficiency,
                instructions: start.instructions + 4_000_000,
            },
        );
        statistics.clock = ThreadClock::refused();
        // Around something that is not measured, and at the end of two frames.
        let before = statistics.usage();
        assert_eq!(before, None);
        statistics.exclude_usage(before);
        statistics.busy(Duration::from_micros(400));
        statistics.end_frame(2, 0);
        statistics.busy(Duration::from_micros(500));
        statistics.end_frame(2, 0);
        assert_eq!(
            statistics.report(&[]),
            "frame stats: frames 3, events 0, passes 0, reloads 0, first frame ready 0.000 ms after runApp, 0.000 ms after start\n\
             frame stats: events none\n\
             frame stats: recomposition none\n\
             frame stats: layout none\n\
             frame stats: display list none\n\
             frame stats: frame median 0.400 ms, p90 0.500 ms, p99 0.500 ms, max 0.500 ms\n\
             frame stats: allocations per frame median 0, max 2, none in 2 of 3 frames\n\
             frame stats: live allocations after each frame from 0 to 2\n"
        );
    }

    /// ui: "The thread's counters in a report". Three frames of a thread whose counters are
    /// given: the second ran partly on an efficiency core, the script's own work between the
    /// second and the third is taken out, and the script paused twice.
    #[test]
    fn the_threads_counters_in_a_report() {
        let clock = ThreadClock::new();
        let all = Capabilities {
            cpu: true,
            instructions: true,
            core_kinds: true,
        };
        let mut statistics = FrameStatistics::with_clock(0, clock, all);
        let start = statistics.usage_at_start;
        let after = |cpu: u64, efficiency: u64, instructions: u64| ThreadUsage {
            cpu: start.cpu + cpu,
            efficiency: start.efficiency + efficiency,
            instructions: start.instructions + instructions,
        };
        statistics.busy(Duration::from_micros(300));
        statistics.end_frame_with(0, 0, after(250_000, 0, 4_000_000));
        statistics.busy(Duration::from_micros(3_000));
        statistics.end_frame_with(0, 0, after(3_150_000, 2_000_000, 8_100_100));
        statistics.pause(Duration::from_millis(100));
        statistics.pause(Duration::from_micros(100_250));
        // The script used 50 µs and 1,000 instructions of the thread for itself.
        statistics.excluded_usage = ThreadUsage {
            cpu: 50_000,
            efficiency: 0,
            instructions: 1_000,
        };
        statistics.busy(Duration::from_micros(300));
        statistics.end_frame_with(0, 0, after(3_450_000, 2_000_000, 12_101_100));
        let report = statistics.report(&["frame stats: raster none".to_string()]);
        assert_eq!(
            report,
            "frame stats: frames 3, events 0, passes 0, reloads 0, first frame ready 0.000 ms after runApp, 0.000 ms after start\n\
             frame stats: events none\n\
             frame stats: recomposition none\n\
             frame stats: layout none\n\
             frame stats: display list none\n\
             frame stats: frame median 0.300 ms, p90 3.000 ms, p99 3.000 ms, max 3.000 ms\n\
             frame stats: frame cpu median 0.250 ms, p90 2.900 ms, p99 2.900 ms, max 2.900 ms\n\
             frame stats: frame cpu on performance cores median 0.250 ms, p90 0.250 ms, p99 0.250 ms, max 0.250 ms\n\
             frame stats: frame instructions median 4000000, p90 4100100, p99 4100100, max 4100100\n\
             frame stats: frames on efficiency cores 1 of 3\n\
             frame stats: raster none\n\
             frame stats: pauses 2, 200.250 ms asleep\n\
             frame stats: allocations per frame median 0, max 0, none in 3 of 3 frames\n\
             frame stats: live allocations after each frame from 0 to 0\n"
        );
    }
}
