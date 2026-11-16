//! The frame benchmark of the example apps (D9 and D10 of `reactive-app-verification`, redone by
//! `frame-measurement`): the frame, recomposition and allocation numbers of `prism run
//! --frame-stats` on the real apps of `examples/apps`, driven headless by generated event
//! scripts, and the time from `prism`'s start to the todo app's first frame, without the build
//! cache and with a warm one.
//!
//! It is ignored by default, since a debug build says nothing about the targets. Run it on a
//! release build with
//!
//! ```text
//! cargo test --release -p prism-cli --test app_frame_timing -- --ignored --nocapture
//! ```
//!
//! It takes about four minutes: the paced sessions sleep 100 ms after each frame.
//!
//! # What it measures
//!
//! Each session runs ten times (`PRISM_FRAME_RUNS` changes that), the sessions taking turns so
//! that a busy minute of the machine reaches all of them, and each run reports its own median,
//! 90th and 99th percentile and maximum of every stage. A session's figure is the **median
//! over its runs** of a run's statistic, printed with the smallest and the largest run. One
//! bad run in ten moves no figure; the largest of five runs' 99th percentiles, which this
//! benchmark took before, was the single worst frame of five hundred.
//!
//! Two kinds of sessions give the todo app's frames two meanings (D1 of `frame-measurement`):
//!
//! - **Back to back**: one input after the other, the cores awake. This is the frame's work,
//!   and what a person meets while scrolling, dragging or typing fast. Its target is on the
//!   program thread's processor time, which a wait for a core does not lengthen, over the
//!   frames that ran on performance cores: on a loaded machine a few back-to-back frames in a
//!   hundred run on an efficiency core too, and take five times longer there.
//! - **Paced**: 100 ms of sleep between inputs, as between a person's separate clicks and
//!   keys. On an idle machine macOS runs a thread that wakes after such a sleep on an
//!   efficiency core at its lowest frequency, four frames in five, where the same instructions
//!   take ten times longer; on a machine busy with other work, half of them at a higher
//!   frequency; in between, on a performance core. Which of the three a run meets is the
//!   machine's, not the app's, so the figure is the frame as a person's isolated input meets
//!   it, and its target is one refresh of a 120 Hz display rather than half of one. The
//!   session prints how many of its frames ran on an efficiency core, which says which machine
//!   it met.
//!
//! # The frames' work: instructions and allocations against their record
//!
//! The timed targets below say whether a frame fits its budget, and the budgets leave a
//! margin of two to five: a frame that became twice as heavy still meets them. Measured in
//! the review of `frame-measurement`: with 0.3 ms of work added to every recomposition, which
//! took the toggle's processor time from 0.2 or 0.3 ms to 0.63 ms at the 99th percentile, no
//! timed target was missed, and with one more allocation in every frame that composes, none
//! was even undecided. What does not depend on the machine is what the frame runs. So each
//! session has a **record** ([`Record`]): the instructions of its median frame and the
//! allocations of its median frame, as measured on the reference machine when they last
//! changed. They are the benchmark's first targets, and the ones that say whether a change
//! made a frame heavier:
//!
//! - **Instructions**: the median over the runs of each run's median `frame instructions`
//!   must be within 2 % of the record ([`INSTRUCTIONS_TOLERANCE`]), heavier or lighter. The
//!   figure moves by 0.02 % between runs and between an idle and a loaded machine, so there
//!   is no spread to judge through: it is met or missed, with one run as with ten. They are
//!   judged where they are the record's (macOS on Apple silicon); a virtual machine, which
//!   counts none, judges none, and a machine that should count them and does not misses.
//! - **Allocations**: the median frame's allocations must equal the record in every run.
//!
//! A miss is not noise. Heavier: find what the change added, and either remove it or record
//! the new count in the commit that explains it. Lighter: record the new count, so that the
//! bound follows the frames down. Since a record moves only when someone writes it, changes
//! too small to miss one cannot add up beyond the tolerance unseen. `PRISM_FRAME_RUNS=1`
//! judges these targets in half a minute. What they do not see is time without instructions
//! (cache misses), which the processor-time targets see at their bounds.
//!
//! # Timed targets
//!
//! A timed target compares a figure with its bound through the runs' spread: with ten runs,
//! the second smallest and the second largest run bracket the figure 98 times in 100. A target
//! is **met** when the second largest run is under the bound, **missed** when the second
//! smallest is not, and **undecided** when the bound lies between them, which is printed and
//! fails nothing: the runs do not say on which side the figure is. Fewer than six runs bracket
//! nothing with that confidence, so they miss no timed target.
//!
//! The spread shows a load that comes and goes, not one that lasts: when other processes keep
//! the cores busy for the whole benchmark, every wall-clock run waits for them and the runs
//! agree on the machine. So the benchmark measures the share of the cores' time that other
//! processes used during its runs ([`ProcessorTime`]), and above a third ([`BUSY`]) a
//! **wall-clock** figure over its bound (a frame's or a stage's time, the first frame) is
//! undecided, the machine having been busy. The thread's processor time is judged at any
//! load. The runs that time the first frame take turns with the sessions, two without the
//! build cache and two with it after each round.
//!
//! Allocation counts are exact, and must hold in every run, whatever the number of runs.
//! With `PRISM_ASSERT_TIMING=1` the test fails on a missed target:
//!
//! | App and action | Measure | Target |
//! |---|---|---|
//! | every session | `frame instructions` median | within 2 % of its record |
//! | every session | allocations of the median frame | its record, in every run |
//! | counter, `click button 1` then `frame` | `frame` median, p99 | under 1 ms, under 2 ms |
//! | `large.prism`, `click checkbox 2` then `frame` | `recomposition` median | under 1 ms |
//! | the same | `frame cpu on performance cores` p99 | under 1 ms |
//! | `large.prism`, `type "a"` then `frame` | `recomposition` median | under 2 ms |
//! | the same | `frame cpu on performance cores` p99 | under 1 ms |
//! | both, with `pause 100` after each frame | `frame` p99 | under 8 ms |
//! | both apps, a click on empty space then `frame` | allocations of those frames | zero |
//! | counter clicks and todo toggles | live allocations after each frame | constant |
//! | todo app, `main.prism` | first frame after start, cold and warm | under 50 ms, under 20 ms |
//! | `large.prism`, a first `frame`, then `resize 801 600`, `frame`, `resize 800 600`, `frame` | `frame cpu on performance cores` p99 | under 4 ms |
//! | the same | allocations of the frames after the first | zero |
//!
//! Where the platform does not tell the kinds of cores apart, the processor time is that of
//! all frames (`frame cpu`), and where it has no clock per thread, the frame's time.
//!
//! The resize session lays out the 1,000-item app in full at every frame, about 7,000 nodes,
//! every container through its measure policy written in Prism (`layout-primitive` D18), and
//! prints its `layout` median against the native layout's, measured before that change on the
//! machine that set the budget ([`NATIVE_RESIZE_LAYOUT`]). Since `layout-in-prism`, every
//! layout modifier is a measurement step written in Prism too, so the session also prints its
//! median against the one measured just before that change ([`POLICIES_RESIZE_LAYOUT`]), which
//! it should stay within 1.5 times of (`layout-in-prism` D9 and D16). The 4 ms target is on the
//! resize frame's processor time, nine tenths of which is the layout: the `layout` stage's own
//! time, which the session prints, moved from 0.9 to 43 ms at the 99th percentile from run to
//! run on a loaded machine while the frame's processor time stayed between 0.96 and 1.42 ms.

use std::path::{Path, PathBuf};
use std::process::Command;

/// How many times each session runs, unless `PRISM_FRAME_RUNS` says otherwise.
const RUNS: usize = 10;
/// How many times each round of the sessions starts the todo app without the build cache, and
/// with it: twenty runs of each in ten rounds.
const FIRST_FRAMES_PER_ROUND: usize = 2;

/// The `layout` median of the resize session with the native layout pass, in milliseconds, on
/// the M4 Pro that measured `layout-primitive`'s baseline (D18).
const NATIVE_RESIZE_LAYOUT: f64 = 0.177;

/// The `layout` median of the resize session with the policies in Prism and the layout
/// modifiers native, in milliseconds, on the same machine, before `layout-in-prism` (D9).
const POLICIES_RESIZE_LAYOUT: f64 = 0.528;

/// How far the instructions of a session's median frame may be from its record, either way.
///
/// The figure is the median over the runs of each run's median frame. Over ten runs it moved
/// by 0.005 % on a quiet machine (3,852,082 to 3,852,268 for the toggle) and its median by
/// 0.03 % over five benchmark runs from a quiet machine to one whose cores were all busy
/// (3,852,081 to 3,853,228). A paced session, which shares the record of its back-to-back
/// one, read 0.15 to 0.66 % over it: the two readings of the counters around each pause, and
/// what the kernel does on the thread's account when it wakes on a busy machine. So 2 % is a
/// hundred times what the machine does to a back-to-back figure and three times the most a
/// paced one read: a miss is a change of the frames' work. It is also the most the frames
/// can drift from a record without a miss, however small the steps.
const INSTRUCTIONS_TOLERANCE: f64 = 0.02;

/// What the median frame of a session costs: recorded on the reference machine of
/// `docs/north-star.md` (an M4 Pro, macOS 27.0, release build) at the commit that last moved
/// one of them, and written again, with the reason, by any change that moves one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Record {
    /// The instructions the program thread runs over the median frame.
    instructions: u64,
    /// The allocations of the median frame.
    allocations: u64,
}

/// The records, as of `numeric-tower`'s flag day (2026-11-16): measured at `e7872dd2`, where
/// `Int` became 32 bits and its arithmetic stopped checking for overflow. They were recorded
/// first at `frame-measurement`'s archive (`39727e5c`); the commit that wrote these says by how
/// much each moved.
const COUNTER_CLICK: Record = Record {
    instructions: 69_543,
    allocations: 4,
};
const TODO_TOGGLE: Record = Record {
    instructions: 3_808_894,
    allocations: 4,
};
const TODO_TYPING: Record = Record {
    instructions: 6_604_623,
    allocations: 4,
};
const COUNTER_EMPTY_CLICK: Record = Record {
    instructions: 9_832,
    allocations: 0,
};
const TODO_EMPTY_CLICK: Record = Record {
    instructions: 1_491_955,
    allocations: 0,
};
const TODO_RESIZE: Record = Record {
    instructions: 17_528_395,
    allocations: 0,
};

/// The `examples/` workspace.
fn examples() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples")
}

/// The statistics a report gives of each stage, in its order.
const STATISTICS: [&str; 4] = ["median", "p90", "p99", "max"];
const MEDIAN: usize = 0;
const P99: usize = 2;

/// The numbers of one `frame stats:` report.
#[derive(Debug, Default, Clone)]
struct Report {
    frames: u64,
    /// Median, 90th percentile, 99th percentile and maximum of a stage, by its name: in
    /// milliseconds, or a count for `frame instructions`.
    stages: Vec<(String, [f64; 4])>,
    /// The frames that ran partly on an efficiency core, where the platform tells.
    efficiency_frames: Option<u64>,
    allocations_median: u64,
    allocations_max: u64,
    frames_without_allocations: u64,
    live: (u64, u64),
    first_frame_after_start: f64,
}

impl Report {
    fn stage(&self, name: &str) -> Option<[f64; 4]> {
        self.stages
            .iter()
            .find(|(stage, _)| stage == name)
            .map(|(_, numbers)| *numbers)
    }
}

/// The number of `"<label><number>[ ms]"`.
fn number(text: &str, label: &str) -> f64 {
    text.trim()
        .strip_prefix(label)
        .map(|rest| rest.trim_end_matches(" ms"))
        .and_then(|rest| rest.parse().ok())
        .unwrap_or_else(|| panic!("not {:?}<number>: {:?}", label, text))
}

/// The word after `label` in `text`, up to a comma or a space.
fn word_after<'a>(text: &'a str, label: &str) -> &'a str {
    text.split(label)
        .nth(1)
        .and_then(|rest| rest.split([',', ' ']).next())
        .unwrap_or_else(|| panic!("no {:?} in {:?}", label, text))
}

/// Parses the `frame stats:` lines of `stderr`.
fn parse(stderr: &str) -> Report {
    let mut report = Report::default();
    for line in stderr.lines() {
        let Some(line) = line.strip_prefix("frame stats: ") else {
            continue;
        };
        if let Some(rest) = line.strip_prefix("frames on efficiency cores ") {
            report.efficiency_frames = rest.split(' ').next().and_then(|n| n.parse().ok());
        } else if let Some(rest) = line.strip_prefix("frames ") {
            report.frames = rest.split(',').next().unwrap().parse().unwrap();
            let after = rest.split(" ms after runApp, ").nth(1).unwrap();
            report.first_frame_after_start = number(after.trim_end_matches(" after start"), "");
        } else if line.starts_with("allocations per frame median ") {
            report.allocations_median = word_after(line, "median ").parse().unwrap();
            report.allocations_max = word_after(line, "max ").parse().unwrap();
            report.frames_without_allocations = word_after(line, "none in ").parse().unwrap();
        } else if let Some(rest) = line.strip_prefix("live allocations after each frame from ") {
            let (low, high) = rest.split_once(" to ").unwrap();
            report.live = (low.parse().unwrap(), high.parse().unwrap());
        } else if let Some((name, rest)) = line.split_once(" median ") {
            // `<a>[ ms], p90 <b>[ ms], p99 <c>[ ms], max <d>[ ms]`, and for a window's raster
            // line ` (<k> frames presented)` after it.
            let rest = rest.split(" (").next().unwrap();
            let parts: Vec<&str> = rest.split(", ").collect();
            assert_eq!(parts.len(), 4, "{}", line);
            report.stages.push((
                name.to_string(),
                [
                    number(parts[0], ""),
                    number(parts[1], "p90 "),
                    number(parts[2], "p99 "),
                    number(parts[3], "max "),
                ],
            ));
        }
    }
    report
}

/// Runs `prism run --frame-stats --headless [--events <script>] <entry>` from `examples/`,
/// with `cache` as the build cache, and gives its report.
fn run(entry: &str, script: Option<&Path>, cache: &std::ffi::OsStr) -> Report {
    let mut command = Command::new(env!("CARGO_BIN_EXE_prism"));
    command
        .env("PRISM_CACHE", cache)
        .args(["run", "--frame-stats", "--headless"]);
    if let Some(script) = script {
        command.arg("--events").arg(script);
    }
    let output = command
        .arg(entry)
        .current_dir(examples())
        .output()
        .expect("failed to run prism");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(0), "{}", stderr);
    parse(&stderr)
}

/// A figure: the median over the runs of one statistic, with what the runs say about it.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Figure {
    median: f64,
    /// The runs that bracket the median with at least 95 % confidence ([`bracket`]).
    low: f64,
    high: f64,
    /// The smallest and the largest run.
    smallest: f64,
    largest: f64,
    runs: usize,
}

/// How many runs to leave out at each end of `runs` sorted values so that the rest still
/// brackets their distribution's median with at least 95 % confidence: the largest `k` whose
/// interval from the `(k + 1)`-th smallest to the `(k + 1)`-th largest value has coverage
/// `1 - 2 P(Binomial(runs, 1/2) <= k)` of at least 0.95. One of ten runs, five of twenty, none
/// of fewer than six.
fn bracket(runs: usize) -> usize {
    let mut cumulative = 0.0;
    let mut choose = 1.0;
    let total = 2f64.powi(runs as i32);
    let mut k = 0;
    for i in 0..runs / 2 {
        cumulative += choose / total;
        if 1.0 - 2.0 * cumulative < 0.95 {
            break;
        }
        k = i;
        choose = choose * (runs - i) as f64 / (i + 1) as f64;
    }
    k
}

impl Figure {
    fn of(mut values: Vec<f64>) -> Figure {
        assert!(!values.is_empty());
        values.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let runs = values.len();
        let median = if runs.is_multiple_of(2) {
            (values[runs / 2 - 1] + values[runs / 2]) / 2.0
        } else {
            values[runs / 2]
        };
        let k = bracket(runs);
        Figure {
            median,
            low: values[k],
            high: values[runs - 1 - k],
            smallest: values[0],
            largest: values[runs - 1],
            runs,
        }
    }
}

/// The fewest runs whose smallest and largest bracket their median with 95 % confidence
/// (`1 - 2 / 2^6` is 0.969; five runs give 0.9375).
const CONFIDENT_RUNS: usize = 6;

/// What the runs say of a figure against its bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Verdict {
    Met,
    Missed,
    /// The bound lies within the runs that bracket the figure.
    Undecided,
    /// The runs are over the bound of a wall-clock target, on a machine that other processes
    /// kept busy ([`BUSY`]): they waited for cores, and say nothing of the program.
    Busy,
}

impl Verdict {
    /// Whether `figure` is under `bound`. Fewer than six runs do not bracket their median
    /// with 95 % confidence, so they never say that a target is missed.
    fn under(figure: &Figure, bound: f64) -> Verdict {
        if figure.high < bound {
            Verdict::Met
        } else if figure.low >= bound && figure.runs >= CONFIDENT_RUNS {
            Verdict::Missed
        } else {
            Verdict::Undecided
        }
    }

    /// An exact property that held or did not.
    fn exact(held: bool) -> Verdict {
        if held {
            Verdict::Met
        } else {
            Verdict::Missed
        }
    }

    fn text(self) -> &'static str {
        match self {
            Verdict::Met => "met",
            Verdict::Missed => "MISSED",
            Verdict::Undecided => "UNDECIDED: the bound lies within the runs' spread",
            Verdict::Busy => {
                "UNDECIDED: over the bound in the runs, on a machine that other processes kept \
                 busy"
            }
        }
    }

    /// The verdict of a wall-clock figure: a miss is one only on a machine that was not busy.
    fn of_wall_clock(self, machine: &Machine) -> Verdict {
        if self == Verdict::Missed && machine.busy() {
            Verdict::Busy
        } else {
            self
        }
    }
}

/// A session: an app and a script, what its median frame is recorded to cost, and the reports
/// of its runs.
struct Session {
    title: &'static str,
    /// The session's name in its targets.
    name: &'static str,
    entry: &'static str,
    /// The script's file name and its text.
    script: (&'static str, String),
    record: Record,
    reports: Vec<Report>,
}

const COUNTER: &str = "apps/counter/main.prism";
const LARGE: &str = "apps/todo/large.prism";

/// The sessions, in the order [`targets`] takes them.
///
/// The back-to-back and resize sessions of the todo app run 300 frames, so that a run's 99th
/// percentile is its fourth slowest frame, the first composition aside; a paced run's 100
/// frames take ten seconds, and its 99th percentile is its slowest frame but the first. A
/// paced session runs its back-to-back one's frames, and shares its record. The clicks on
/// empty space are at a point no node covers in either app: the counter's 320 × 200 window
/// right of its buttons, and the 1,000-item list's window right of the filter row. The resize
/// session lays out in full at every frame: a new width gives every row new constraints.
fn sessions() -> [Session; 8] {
    let session = |title, name, entry, file, text, record| Session {
        title,
        name,
        entry,
        script: (file, text),
        record,
        reports: Vec::new(),
    };
    [
        session(
            "counter, click button 1 then frame",
            "counter click",
            COUNTER,
            "clicks.events",
            "click button 1\nframe\n".repeat(200),
            COUNTER_CLICK,
        ),
        session(
            "todo of 1,000 items, click checkbox 2 then frame, back to back",
            "todo toggle, back to back",
            LARGE,
            "toggles.events",
            "click checkbox 2\nframe\n".repeat(300),
            TODO_TOGGLE,
        ),
        session(
            "todo of 1,000 items, type \"a\" then frame, back to back",
            "todo typing, back to back",
            LARGE,
            "typing.events",
            format!(
                "click textfield\nframe\n{}",
                "type \"a\"\nframe\n".repeat(300)
            ),
            TODO_TYPING,
        ),
        session(
            "todo of 1,000 items, click checkbox 2, frame, pause 100",
            "todo toggle, paced",
            LARGE,
            "paced-toggles.events",
            "click checkbox 2\nframe\npause 100\n".repeat(100),
            TODO_TOGGLE,
        ),
        session(
            "todo of 1,000 items, type \"a\", frame, pause 100",
            "todo typing, paced",
            LARGE,
            "paced-typing.events",
            format!(
                "click textfield\nframe\npause 100\n{}",
                "type \"a\"\nframe\npause 100\n".repeat(100)
            ),
            TODO_TYPING,
        ),
        session(
            "counter, a click on empty space then frame",
            "counter empty click",
            COUNTER,
            "counter-empty.events",
            format!("frame\n{}", "click 300 190\nframe\n".repeat(50)),
            COUNTER_EMPTY_CLICK,
        ),
        session(
            "todo of 1,000 items, a click on empty space then frame",
            "todo empty click",
            LARGE,
            "todo-empty.events",
            format!("frame\n{}", "click 600 80\nframe\n".repeat(50)),
            TODO_EMPTY_CLICK,
        ),
        session(
            "todo of 1,000 items, resized between 800 and 801 wide, frame after each",
            "todo resize",
            LARGE,
            "resizes.events",
            format!(
                "frame\n{}",
                "resize 801 600\nframe\nresize 800 600\nframe\n".repeat(150)
            ),
            TODO_RESIZE,
        ),
    ]
}

impl Session {
    /// The figure of `stage`'s statistic `index` over the runs whose report has that stage,
    /// if any has: a run whose frames all ran on efficiency cores has no processor time on
    /// performance cores, and is no run of that figure.
    fn figure(&self, stage: &str, index: usize) -> Option<Figure> {
        let values: Vec<f64> = self
            .reports
            .iter()
            .filter_map(|report| report.stage(stage).map(|numbers| numbers[index]))
            .collect();
        (!values.is_empty()).then(|| Figure::of(values))
    }

    /// The figure of the frame's work, and its name: the program thread's processor time
    /// over the frames that ran on performance cores, where the platform tells them apart;
    /// else over all frames; else the frame's time, where it has no clock per thread.
    fn work(&self, index: usize) -> (&'static str, Figure) {
        ["frame cpu on performance cores", "frame cpu", "frame"]
            .into_iter()
            .find_map(|stage| self.figure(stage, index).map(|figure| (stage, figure)))
            .expect("a frame line")
    }

    fn print(&self) {
        let first = &self.reports[0];
        println!(
            "{} ({} runs of {} frames; median of the runs, smallest .. largest run):",
            self.title,
            self.reports.len(),
            first.frames
        );
        for (stage, _) in &first.stages {
            let instructions = stage == "frame instructions";
            let mut line = format!("  {:<18}", stage);
            let mut runs = 0;
            for (index, statistic) in STATISTICS.iter().enumerate() {
                let figure = self
                    .figure(stage, index)
                    .expect("the first run has the stage");
                runs = figure.runs;
                if instructions {
                    line.push_str(&format!(
                        " {} {:.0} ({:.0} .. {:.0})",
                        statistic, figure.median, figure.smallest, figure.largest
                    ));
                } else {
                    line.push_str(&format!(
                        " {} {:.3} ({:.3} .. {:.3})",
                        statistic, figure.median, figure.smallest, figure.largest
                    ));
                }
            }
            if !instructions {
                line.push_str(" ms");
            }
            if runs < self.reports.len() {
                line.push_str(&format!(", in {} of the runs", runs));
            }
            println!("{}", line);
        }
        if first.efficiency_frames.is_some() {
            let figure = Figure::of(
                self.reports
                    .iter()
                    .map(|report| report.efficiency_frames.unwrap_or(0) as f64)
                    .collect(),
            );
            println!(
                "  frames on efficiency cores {:.0} of {} ({:.0} .. {:.0})",
                figure.median, first.frames, figure.smallest, figure.largest
            );
        }
        println!(
            "  allocations per frame median {}, max {}, none in {} of {} frames; live after each frame from {} to {}",
            first.allocations_median,
            first.allocations_max,
            first.frames_without_allocations,
            first.frames,
            first.live.0,
            first.live.1
        );
    }

    /// Whether every run's live allocations stayed equal.
    fn constant_live(&self) -> bool {
        self.reports.iter().all(|r| r.live.0 == r.live.1)
    }

    /// Whether every frame after the first of every run allocated nothing.
    fn frames_after_the_first_allocate_nothing(&self) -> bool {
        self.reports
            .iter()
            .all(|r| r.frames_without_allocations + 1 >= r.frames)
    }
}

/// The machine's load, as `uptime` prints it, for the reader of the figures.
fn print_load(when: &str) {
    if let Ok(output) = Command::new("uptime").output() {
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(load) = text.split("load average").nth(1) {
            println!("machine load average{} {}", load.trim_end(), when);
        }
    }
}

/// The share of the cores' time that other processes may use during the runs before the
/// machine counts as busy: a third. Above it a wall-clock figure over its bound is no miss.
///
/// A wall-clock time holds the waits for a core, and the spread of the runs shows them only
/// when the load comes and goes. Beside builds that kept 88 % of the cores busy when the
/// benchmark started and 99 % when it ended, the cold first frame read 58 ms (52 to 67 in
/// all but ten of twenty runs) where it takes 40 ms (39.9 to 40.5) on a quiet machine: a miss
/// of its 50 ms by the machine alone (the review of `frame-measurement`). A third is under
/// where the machine began to show in that figure's bracketing runs: with others on 27 and
/// 35 % of the cores they stayed under 45.2 ms, and with others on 41 and 54 % they reached
/// 51.5 ms.
const BUSY: f64 = 1.0 / 3.0;

/// What the machine is to the targets: whether its instruction counts are the records', and
/// how busy other processes kept it during the runs.
#[derive(Debug, Clone, Copy)]
struct Machine {
    /// Whether its counts are the records': the records are of arm64 code on macOS.
    records_apply: bool,
    /// Whether it must count instructions: macOS on Apple silicon outside a virtual machine,
    /// whose kernel counts none. There a report without them is a broken measurement (the
    /// kernel entry gone, or refused), which must not pass for a machine that cannot count.
    counts_expected: bool,
    /// The share of all cores' time that other processes used during the runs, where the
    /// system tells ([`ProcessorTime`]).
    others: Option<f64>,
}

impl Machine {
    fn this(others: Option<f64>) -> Machine {
        let records_apply = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        let virtual_machine = Command::new("sysctl")
            .args(["-n", "kern.hv_vmm_present"])
            .output()
            .is_ok_and(|output| String::from_utf8_lossy(&output.stdout).trim() == "1");
        Machine {
            records_apply,
            counts_expected: records_apply && !virtual_machine,
            others,
        }
    }

    /// Whether other processes kept the machine busy during the runs. A machine that does
    /// not tell is taken as quiet.
    fn busy(&self) -> bool {
        self.others.is_some_and(|share| share > BUSY)
    }
}

/// The time the machine's cores have spent busy and idle since it started, and the processor
/// time of this process's finished children, the runs: what two readings differ by says how
/// much of the cores' time other processes used between them.
#[derive(Debug, Clone, Copy)]
struct ProcessorTime {
    /// Ticks of a hundredth of a second, over all cores; the kernel's counts wrap.
    busy: u32,
    idle: u32,
    /// Seconds.
    children: f64,
}

impl ProcessorTime {
    /// The reading now, where the system gives one (macOS).
    #[cfg(target_os = "macos")]
    fn now() -> Option<ProcessorTime> {
        use std::ffi::{c_int, c_long};
        /// `struct timeval` and the start of `struct rusage`.
        #[repr(C)]
        #[derive(Default)]
        struct Timeval {
            seconds: c_long,
            microseconds: i32,
        }
        #[repr(C)]
        #[derive(Default)]
        struct Usage {
            user: Timeval,
            system: Timeval,
            rest: [c_long; 14],
        }
        extern "C" {
            fn mach_host_self() -> u32;
            fn host_statistics(host: u32, flavor: c_int, info: *mut u32, count: *mut u32) -> c_int;
            fn getrusage(who: c_int, usage: *mut Usage) -> c_int;
        }
        const HOST_CPU_LOAD_INFO: c_int = 3;
        const RUSAGE_CHILDREN: c_int = -1;
        // User, system, idle and nice ticks.
        let mut ticks = [0u32; 4];
        let mut count = ticks.len() as u32;
        let mut usage = Usage::default();
        // SAFETY: the buffers are locals of the calls' types, with their sizes.
        let read = unsafe {
            host_statistics(
                mach_host_self(),
                HOST_CPU_LOAD_INFO,
                ticks.as_mut_ptr(),
                &mut count,
            ) == 0
                && getrusage(RUSAGE_CHILDREN, &mut usage) == 0
        };
        let seconds = |time: &Timeval| time.seconds as f64 + time.microseconds as f64 / 1e6;
        read.then(|| ProcessorTime {
            busy: ticks[0].wrapping_add(ticks[1]).wrapping_add(ticks[3]),
            idle: ticks[2],
            children: seconds(&usage.user) + seconds(&usage.system),
        })
    }

    #[cfg(not(target_os = "macos"))]
    fn now() -> Option<ProcessorTime> {
        None
    }

    /// The share of all cores' time between `earlier` and this reading that processes other
    /// than the runs used.
    fn others_since(&self, earlier: &ProcessorTime) -> Option<f64> {
        let busy = self.busy.wrapping_sub(earlier.busy) as f64 / 100.0;
        let idle = self.idle.wrapping_sub(earlier.idle) as f64 / 100.0;
        let own = self.children - earlier.children;
        (busy + idle > 0.0).then(|| ((busy - own).max(0.0) / (busy + idle)).min(1.0))
    }
}

/// The target of a session's instructions against their record: met within
/// [`INSTRUCTIONS_TOLERANCE`] of it, missed beyond, heavier or lighter. It is judged on the
/// figure itself, whatever the number of runs: the runs differ by a hundredth of the
/// tolerance.
fn recorded(name: &str, figure: &Figure, record: u64) -> (String, Verdict) {
    let change = (figure.median - record as f64) / record as f64;
    let met = change.abs() <= INSTRUCTIONS_TOLERANCE;
    let advice = if met {
        ""
    } else if change > 0.0 {
        ", HEAVIER: remove what the change added, or record the new count with its reason"
    } else {
        ", LIGHTER: record the new count"
    };
    (
        format!(
            "{}: frame instructions {:.0}, {:+.2} % of the recorded {} (within {:.0} %){}",
            name,
            figure.median,
            change * 100.0,
            record,
            INSTRUCTIONS_TOLERANCE * 100.0,
            advice
        ),
        Verdict::exact(met),
    )
}

/// The targets and what the runs say of each: the frames' work against its record first
/// (instructions, then allocations), then the timed targets and the exact ones. `cold` and
/// `warm` are the first frame's figures.
fn targets(
    sessions: &[Session; 8],
    cold: Figure,
    warm: Figure,
    machine: Machine,
) -> Vec<(String, Verdict)> {
    // A timed target: its name, its figure and the bound it must be under, in milliseconds.
    let judged = |name: &str, figure: Figure, bound: f64, wall_clock: bool| {
        let verdict = Verdict::under(&figure, bound);
        let verdict = if wall_clock {
            verdict.of_wall_clock(&machine)
        } else {
            verdict
        };
        (
            format!(
                "{}: {:.3} ms, {:.3} to {:.3} in all but {} of {} runs, bound {} ms",
                name,
                figure.median,
                figure.low,
                figure.high,
                2 * bracket(figure.runs),
                figure.runs,
                bound
            ),
            verdict,
        )
    };
    // A wall-clock figure, which holds the waits for a core, is missed only on a machine
    // that was not busy; the thread's processor time is judged at any load.
    let timed = |name: &str, figure: Figure, bound: f64| judged(name, figure, bound, true);
    // The frame's work: processor time, or the frame's time where the platform has no clock
    // per thread ([`Session::work`]).
    let work = |name: &str, (stage, figure): (&str, Figure), bound: f64| {
        judged(&name.replace("{}", stage), figure, bound, stage == "frame")
    };
    let exact = |name: &str, held: bool| (name.to_string(), Verdict::exact(held));
    let mut targets = Vec::new();
    for session in sessions {
        match session.figure("frame instructions", MEDIAN) {
            Some(figure) if machine.records_apply => {
                targets.push(recorded(session.name, &figure, session.record.instructions));
            }
            // The counts of another instruction set are printed with the session, not judged.
            Some(_) => {}
            None if machine.counts_expected => targets.push(exact(
                &format!(
                    "{}: frame instructions, which this machine counts and the report lacks",
                    session.name
                ),
                false,
            )),
            None => {}
        }
    }
    for session in sessions {
        let medians = session.reports.iter().map(|r| r.allocations_median);
        let least = medians.clone().min().unwrap_or(0);
        let most = medians.max().unwrap_or(0);
        let measured = if least == most {
            least.to_string()
        } else {
            format!("{} to {}", least, most)
        };
        targets.push(exact(
            &format!(
                "{}: allocations of the median frame {}, recorded {}, in every run",
                session.name, measured, session.record.allocations
            ),
            least == session.record.allocations && most == session.record.allocations,
        ));
    }
    let [counter, toggles, typing, paced_toggles, paced_typing, counter_idle, todo_idle, resizing] =
        sessions;
    targets.extend([
        timed(
            "counter frame median",
            counter.figure("frame", MEDIAN).unwrap(),
            1.0,
        ),
        timed(
            "counter frame p99",
            counter.figure("frame", P99).unwrap(),
            2.0,
        ),
        timed(
            "todo toggle recomposition median, back to back",
            toggles.figure("recomposition", MEDIAN).unwrap(),
            1.0,
        ),
        work("todo toggle {} p99, back to back", toggles.work(P99), 1.0),
        timed(
            "todo typing recomposition median, back to back",
            typing.figure("recomposition", MEDIAN).unwrap(),
            2.0,
        ),
        work("todo typing {} p99, back to back", typing.work(P99), 1.0),
        timed(
            "todo toggle frame p99, paced",
            paced_toggles.figure("frame", P99).unwrap(),
            8.0,
        ),
        timed(
            "todo typing frame p99, paced",
            paced_typing.figure("frame", P99).unwrap(),
            8.0,
        ),
        exact(
            "frames that change nothing allocate nothing, in every run",
            counter_idle.frames_after_the_first_allocate_nothing()
                && todo_idle.frames_after_the_first_allocate_nothing(),
        ),
        exact(
            "live allocations constant over clicks and toggles, in every run",
            counter.constant_live() && toggles.constant_live() && paced_toggles.constant_live(),
        ),
        // The resize frame is nine tenths layout, and a back-to-back session as the two
        // above: its processor time bounds its layout's, and does not move with the
        // machine's load as the `layout` stage's time does.
        work("todo resize {} p99", resizing.work(P99), 4.0),
        exact(
            "todo resize frames after the first allocate nothing, in every run",
            resizing.frames_after_the_first_allocate_nothing(),
        ),
        timed("first frame cold", cold, 50.0),
        timed("first frame warm", warm, 20.0),
    ]);
    targets
}

#[test]
fn a_figure_is_the_median_of_its_runs_bracketed_by_them() {
    assert_eq!(bracket(10), 1);
    assert_eq!(bracket(20), 5);
    assert_eq!(bracket(5), 0);
    assert_eq!(bracket(1), 0);
    // Ten runs, one of which met a busy machine.
    let figure = Figure::of(vec![
        0.26, 0.25, 0.27, 0.25, 1.40, 0.26, 0.24, 0.27, 0.26, 0.25,
    ]);
    assert_eq!(figure.median, 0.26);
    assert_eq!((figure.low, figure.high), (0.25, 0.27));
    assert_eq!((figure.smallest, figure.largest), (0.24, 1.40));
    assert_eq!(Verdict::under(&figure, 1.0), Verdict::Met);
    assert_eq!(Verdict::under(&figure, 0.2), Verdict::Missed);
    assert_eq!(Verdict::under(&figure, 0.26), Verdict::Undecided);
    let few = Figure::of(vec![3.0, 1.0, 2.0]);
    assert_eq!(few.median, 2.0);
    // Three runs all over a bound say nothing with confidence.
    assert_eq!(Verdict::under(&few, 0.5), Verdict::Undecided);
    assert_eq!(Verdict::under(&few, 4.0), Verdict::Met);
}

#[test]
fn a_report_is_parsed() {
    let report = parse(
        "frame stats: frames 100, events 200, passes 101, reloads 0, first frame ready 6.764 ms after runApp, 13.645 ms after start\n\
         frame stats: events median 0.074 ms, p90 0.080 ms, p99 0.086 ms, max 0.122 ms\n\
         frame stats: reload none\n\
         frame stats: frame median 0.194 ms, p90 0.210 ms, p99 0.276 ms, max 7.006 ms\n\
         frame stats: frame cpu median 0.195 ms, p90 0.211 ms, p99 0.277 ms, max 6.900 ms\n\
         frame stats: frame cpu on performance cores median 0.194 ms, p90 0.209 ms, p99 0.230 ms, max 6.900 ms\n\
         frame stats: frame instructions median 3852062, p90 3852062, p99 3852070, max 109450287\n\
         frame stats: frames on efficiency cores 17 of 100\n\
         frame stats: raster median 1.352 ms, p90 1.500 ms, p99 1.548 ms, max 1.550 ms (21 frames presented)\n\
         frame stats: pauses 100, 10600.123 ms asleep\n\
         frame stats: allocations per frame median 4, max 97392, none in 0 of 100 frames\n\
         frame stats: live allocations after each frame from 95281 to 95281\n",
    );
    assert_eq!(report.frames, 100);
    assert_eq!(report.first_frame_after_start, 13.645);
    assert_eq!(report.stage("events"), Some([0.074, 0.080, 0.086, 0.122]));
    assert_eq!(report.stage("frame"), Some([0.194, 0.210, 0.276, 7.006]));
    assert_eq!(
        report.stage("frame cpu"),
        Some([0.195, 0.211, 0.277, 6.900])
    );
    assert_eq!(
        report.stage("frame cpu on performance cores"),
        Some([0.194, 0.209, 0.230, 6.900])
    );
    assert_eq!(
        report.stage("frame instructions"),
        Some([3852062.0, 3852062.0, 3852070.0, 109450287.0])
    );
    assert_eq!(report.stage("raster"), Some([1.352, 1.500, 1.548, 1.550]));
    assert_eq!(report.stage("reload"), None);
    assert_eq!(report.efficiency_frames, Some(17));
    assert_eq!(
        (
            report.allocations_median,
            report.allocations_max,
            report.frames_without_allocations
        ),
        (4, 97392, 0)
    );
    assert_eq!(report.live, (95281, 95281));
}

/// A report of a run whose stages all measured `milliseconds` and whose median frame ran
/// `instructions` and allocated as `record` says, the first frame alone allocating in a
/// session whose median frame does not.
fn report_of(record: Record, instructions: Option<f64>, milliseconds: f64) -> Report {
    let mut stages: Vec<(String, [f64; 4])> = [
        "recomposition",
        "layout",
        "frame",
        "frame cpu",
        "frame cpu on performance cores",
    ]
    .into_iter()
    .map(|stage| (stage.to_string(), [milliseconds; 4]))
    .collect();
    if let Some(instructions) = instructions {
        stages.push(("frame instructions".to_string(), [instructions; 4]));
    }
    Report {
        frames: 100,
        stages,
        efficiency_frames: Some(0),
        allocations_median: record.allocations,
        allocations_max: 100,
        frames_without_allocations: if record.allocations == 0 { 99 } else { 0 },
        live: (1000, 1000),
        first_frame_after_start: 5.0,
    }
}

/// The sessions after `runs` runs that each measured what the records say, in 0.1 ms.
fn measured(runs: usize) -> [Session; 8] {
    let mut sessions = sessions();
    for session in sessions.iter_mut() {
        let report = report_of(
            session.record,
            Some(session.record.instructions as f64),
            0.1,
        );
        session.reports = vec![report; runs];
    }
    sessions
}

/// The verdict of the target whose text starts with `name`.
fn verdict_of(targets: &[(String, Verdict)], name: &str) -> Verdict {
    let found: Vec<&(String, Verdict)> = targets
        .iter()
        .filter(|(target, _)| target.starts_with(name))
        .collect();
    assert_eq!(found.len(), 1, "{:?} in {:#?}", name, targets);
    found[0].1
}

const REFERENCE: Machine = Machine {
    records_apply: true,
    counts_expected: true,
    others: Some(0.15),
};

/// example-apps: "The frames' work is judged against its record". The instructions of a
/// session's median frame are met within 2 % of their record and missed beyond, heavier or
/// lighter, with one run as with ten; they are not judged where the counts are another
/// machine's, and their absence is a miss only where the machine must count them.
#[test]
fn the_frames_work_is_judged_against_its_record() {
    let first = Figure::of(vec![5.0; 20]);
    const TOGGLE: &str = "todo toggle, back to back: frame instructions ";
    for runs in [1, 10] {
        let sessions = measured(runs);
        let judged = targets(&sessions, first, first, REFERENCE);
        // Eight sessions' instructions, their allocations, and the fourteen other targets.
        assert_eq!(judged.len(), 30);
        assert!(
            judged.iter().all(|(_, verdict)| *verdict == Verdict::Met),
            "{:#?}",
            judged
        );
        assert!(judged[0]
            .0
            .starts_with("counter click: frame instructions 69543, +0.00 %"));
        for (factor, verdict, advice) in [
            (1.019, Verdict::Met, None),
            (1.021, Verdict::Missed, Some("HEAVIER")),
            (2.0, Verdict::Missed, Some("HEAVIER")),
            (0.981, Verdict::Met, None),
            (0.979, Verdict::Missed, Some("LIGHTER")),
        ] {
            let mut sessions = measured(runs);
            let toggles = &mut sessions[1];
            let instructions = toggles.record.instructions as f64 * factor;
            toggles.reports = vec![report_of(toggles.record, Some(instructions), 0.1); runs];
            let judged = targets(&sessions, first, first, REFERENCE);
            assert_eq!(verdict_of(&judged, TOGGLE), verdict, "{} x", factor);
            let text = &judged
                .iter()
                .find(|(t, _)| t.starts_with(TOGGLE))
                .unwrap()
                .0;
            match advice {
                Some(advice) => assert!(text.contains(advice), "{}", text),
                None => assert!(text.ends_with("(within 2 %)"), "{}", text),
            }
            // The paced session shares the record, and its own runs still meet it.
            assert_eq!(
                verdict_of(&judged, "todo toggle, paced: frame instructions "),
                Verdict::Met
            );
        }
    }
    // One run of ten that counted twice as much moves nothing: the figure is the median.
    let mut sessions = measured(10);
    let doubled = report_of(
        TODO_TOGGLE,
        Some(2.0 * TODO_TOGGLE.instructions as f64),
        0.1,
    );
    sessions[1].reports[3] = doubled;
    let judged = targets(&sessions, first, first, REFERENCE);
    assert_eq!(verdict_of(&judged, TOGGLE), Verdict::Met);
    // Reports without instructions: a miss per session where the machine must count them,
    // and no target where it cannot.
    let mut sessions = measured(10);
    for session in sessions.iter_mut() {
        session.reports = vec![report_of(session.record, None, 0.1); 10];
    }
    let uncounted = targets(&sessions, first, first, REFERENCE);
    assert_eq!(uncounted.len(), 30);
    assert_eq!(
        uncounted
            .iter()
            .filter(|(target, verdict)| target.contains("frame instructions")
                && *verdict == Verdict::Missed)
            .count(),
        8
    );
    let elsewhere = Machine {
        records_apply: false,
        counts_expected: false,
        others: None,
    };
    let unjudged = targets(&sessions, first, first, elsewhere);
    assert_eq!(unjudged.len(), 22);
    assert!(unjudged.iter().all(|(_, verdict)| *verdict == Verdict::Met));
    // Counts of another instruction set are not the records'.
    let mut sessions = measured(10);
    sessions[1].reports = vec![report_of(TODO_TOGGLE, Some(9_000_000.0), 0.1); 10];
    let other = targets(&sessions, first, first, elsewhere);
    assert_eq!(other.len(), 22);
}

/// example-apps: "Exact targets hold in every run, whatever their number". Three runs miss no
/// timed target, and one run of the three that allocated where it must not misses its exact
/// one.
#[test]
fn exact_targets_hold_in_every_run_whatever_their_number() {
    let first = Figure::of(vec![5.0; 20]);
    const NOTHING: &str = "frames that change nothing allocate nothing";
    const WORK: &str = "todo toggle frame cpu on performance cores p99";
    const ALLOCATIONS: &str = "todo toggle, back to back: allocations of the median frame ";
    for runs in [3, 10] {
        let mut sessions = measured(runs);
        // Every run of the toggle is five times over its bound.
        sessions[1].reports =
            vec![report_of(TODO_TOGGLE, Some(TODO_TOGGLE.instructions as f64), 5.0); runs];
        // One run of the clicks on empty space allocated in two frames after the first.
        sessions[6].reports[1].frames_without_allocations = 97;
        let judged = targets(&sessions, first, first, REFERENCE);
        assert_eq!(verdict_of(&judged, NOTHING), Verdict::Missed);
        assert_eq!(
            verdict_of(&judged, WORK),
            if runs < CONFIDENT_RUNS {
                Verdict::Undecided
            } else {
                Verdict::Missed
            }
        );
        assert_eq!(verdict_of(&judged, ALLOCATIONS), Verdict::Met);
        // One run whose median frame allocated once more.
        sessions[1].reports[2].allocations_median = 5;
        let judged = targets(&sessions, first, first, REFERENCE);
        assert_eq!(verdict_of(&judged, ALLOCATIONS), Verdict::Missed);
        assert!(judged.iter().any(|(target, _)| target.starts_with(
            "todo toggle, back to back: allocations of the median frame 4 to 5, recorded 4"
        )));
    }
}

/// example-apps: "A busy machine misses no wall-clock target". Runs that are all over their
/// bounds miss every timed target on a quiet machine; on one that other processes kept busy,
/// the wall-clock ones are undecided, and the thread's processor time is still missed.
#[test]
fn a_busy_machine_misses_no_wall_clock_target() {
    let slow = Figure::of(vec![60.0; 20]);
    let mut sessions = measured(10);
    for session in sessions.iter_mut() {
        let instructions = Some(session.record.instructions as f64);
        session.reports = vec![report_of(session.record, instructions, 9.0); 10];
    }
    let busy = Machine {
        others: Some(0.9),
        ..REFERENCE
    };
    let untold = Machine {
        others: None,
        ..REFERENCE
    };
    assert!(busy.busy() && !REFERENCE.busy() && !untold.busy());
    let quiet = targets(&sessions, slow, slow, REFERENCE);
    let loaded = targets(&sessions, slow, slow, busy);
    let unknown = targets(&sessions, slow, slow, untold);
    for wall_clock in [
        "counter frame median",
        "counter frame p99",
        "todo toggle recomposition median",
        "todo typing recomposition median",
        "todo toggle frame p99, paced",
        "todo typing frame p99, paced",
        "first frame cold",
        "first frame warm",
    ] {
        assert_eq!(verdict_of(&quiet, wall_clock), Verdict::Missed);
        assert_eq!(verdict_of(&loaded, wall_clock), Verdict::Busy);
        assert_eq!(verdict_of(&unknown, wall_clock), Verdict::Missed);
    }
    for processor_time in [
        "todo toggle frame cpu on performance cores p99",
        "todo typing frame cpu on performance cores p99",
        "todo resize frame cpu on performance cores p99",
    ] {
        assert_eq!(verdict_of(&quiet, processor_time), Verdict::Missed);
        assert_eq!(verdict_of(&loaded, processor_time), Verdict::Missed);
    }
    // The records and the exact targets do not depend on the load.
    let met = |judged: &[(String, Verdict)]| {
        judged
            .iter()
            .filter(|(_, verdict)| *verdict == Verdict::Met)
            .count()
    };
    assert_eq!(met(&quiet), 19);
    assert_eq!(met(&loaded), 19);
    // The share other processes used: of ten seconds of the cores' time, six were busy,
    // three of them the runs' own, across a wrap of the kernel's count.
    let earlier = ProcessorTime {
        busy: u32::MAX - 99,
        idle: 1000,
        children: 2.0,
    };
    let later = ProcessorTime {
        busy: 500,
        idle: 1400,
        children: 5.0,
    };
    assert_eq!(later.others_since(&earlier), Some(0.3));
    assert_eq!(earlier.others_since(&earlier), None);
    if cfg!(target_os = "macos") {
        let now = ProcessorTime::now().expect("macOS tells its processors' time");
        assert!(now.busy > 0 && now.idle > 0, "{:?}", now);
    }
}

#[test]
#[ignore = "a benchmark: run it on a release build with --ignored --nocapture"]
fn the_example_apps_meet_their_frame_budgets() {
    let runs = std::env::var("PRISM_FRAME_RUNS")
        .ok()
        .and_then(|runs| runs.parse().ok())
        .filter(|runs| *runs > 0)
        .unwrap_or(RUNS);
    let directory =
        std::env::temp_dir().join(format!("prism_app_frame_timing_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&directory);
    std::fs::create_dir_all(&directory).unwrap();
    let cache = directory.join("cache");
    let mut sessions = sessions();
    let scripts: Vec<PathBuf> = sessions
        .iter()
        .map(|session| {
            let path = directory.join(session.script.0);
            std::fs::write(&path, &session.script.1).unwrap();
            path
        })
        .collect();
    let warm = cache.as_os_str();
    const TODO: &str = "apps/todo/main.prism";
    // The first runs fill the build cache.
    run(COUNTER, None, warm);
    run(LARGE, None, warm);
    run(TODO, None, warm);

    print_load("at the start");
    let started = ProcessorTime::now();
    // The sessions and the first frames take turns, so that what the machine does meanwhile
    // reaches them all, and no busy second holds every run of one figure.
    let (mut cold, mut warm_first) = (Vec::new(), Vec::new());
    for _ in 0..runs {
        for (session, script) in sessions.iter_mut().zip(&scripts) {
            let report = run(session.entry, Some(script), warm);
            session.reports.push(report);
        }
        for _ in 0..FIRST_FRAMES_PER_ROUND {
            let uncached = std::ffi::OsStr::new("off");
            cold.push(run(TODO, None, uncached).first_frame_after_start);
            warm_first.push(run(TODO, None, warm).first_frame_after_start);
        }
    }
    let others = started
        .zip(ProcessorTime::now())
        .and_then(|(started, ended)| ended.others_since(&started));
    print_load("at the end");
    if let Some(others) = others {
        println!(
            "other processes used {:.0} % of the cores' time during the runs: the machine was {}",
            others * 100.0,
            if others > BUSY {
                "busy, and a wall-clock figure over its bound is no miss"
            } else {
                "quiet"
            }
        );
    }
    for session in &sessions {
        session.print();
    }
    let resize_layout = sessions[7].figure("layout", MEDIAN).unwrap().median;
    println!(
        "  resize layout median {:.3} ms, {:.2} x the native layout's {:.3} ms, {:.2} x the native \
         layout modifiers' {:.3} ms (budget 1.5 x)",
        resize_layout,
        resize_layout / NATIVE_RESIZE_LAYOUT,
        NATIVE_RESIZE_LAYOUT,
        resize_layout / POLICIES_RESIZE_LAYOUT,
        POLICIES_RESIZE_LAYOUT
    );

    let (cold, warm_first) = (Figure::of(cold), Figure::of(warm_first));
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "todo app's first frame after start, {} build, median of {} (smallest .. largest): {:.3} ms ({:.3} .. {:.3}) cold, {:.3} ms ({:.3} .. {:.3}) warm",
        build,
        cold.runs,
        cold.median,
        cold.smallest,
        cold.largest,
        warm_first.median,
        warm_first.smallest,
        warm_first.largest
    );
    let _ = std::fs::remove_dir_all(&directory);

    let machine = Machine::this(others);
    let targets = targets(&sessions, cold, warm_first, machine);
    if !targets
        .iter()
        .any(|(target, _)| target.contains("frame instructions"))
    {
        println!(
            "  the frames' instructions are not judged: {}",
            if machine.records_apply {
                "this machine counts none (a virtual machine)"
            } else {
                "the records are of macOS on Apple silicon"
            }
        );
    }
    for (target, verdict) in &targets {
        println!("  target: {}: {}", target, verdict.text());
    }
    let count = |wanted: Verdict| targets.iter().filter(|(_, v)| *v == wanted).count();
    let undecided = count(Verdict::Undecided) + count(Verdict::Busy);
    println!(
        "  {} targets met, {} missed, {} undecided{}",
        count(Verdict::Met),
        count(Verdict::Missed),
        undecided,
        if undecided > 0 {
            ": the runs differ by more than the margin to the bound, which a busy machine \
             does; the frames' instructions above say whether their work changed, and a run \
             when the load average is low says the rest"
        } else {
            ""
        }
    );
    if std::env::var_os("PRISM_ASSERT_TIMING").is_some_and(|value| value == "1") {
        let missed: Vec<&str> = targets
            .iter()
            .filter(|(_, verdict)| *verdict == Verdict::Missed)
            .map(|(target, _)| target.as_str())
            .collect();
        assert!(missed.is_empty(), "missed targets: {:#?}", missed);
    }
}
