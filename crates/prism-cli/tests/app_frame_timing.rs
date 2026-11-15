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
//! Where the platform counts them, a session also prints the instructions of its median frame,
//! which are the same within a thousandth whatever the machine does: compare those across a
//! change before believing a time.
//!
//! # Targets
//!
//! A target compares a figure with its bound through the runs' spread: with ten runs, the
//! second smallest and the second largest run bracket the figure 98 times in 100. A target is
//! **met** when the second largest run is under the bound, **missed** when the second smallest
//! is not, and **undecided** when the bound lies between them, which is printed and fails
//! nothing: the runs do not say on which side the figure is. Fewer than six runs bracket
//! nothing with that confidence, so they miss no target. Allocation counts are exact, and
//! must hold in every run. With `PRISM_ASSERT_TIMING=1` the test fails on a missed target:
//!
//! | App and action | Measure | Target |
//! |---|---|---|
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
const FIRST_FRAME_RUNS: usize = 20;

/// The `layout` median of the resize session with the native layout pass, in milliseconds, on
/// the M4 Pro that measured `layout-primitive`'s baseline (D18).
const NATIVE_RESIZE_LAYOUT: f64 = 0.177;

/// The `layout` median of the resize session with the policies in Prism and the layout
/// modifiers native, in milliseconds, on the same machine, before `layout-in-prism` (D9).
const POLICIES_RESIZE_LAYOUT: f64 = 0.528;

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
        }
    }
}

/// A session: an app and a script, and the reports of its runs.
struct Session {
    title: &'static str,
    entry: &'static str,
    script: PathBuf,
    reports: Vec<Report>,
}

impl Session {
    fn new(title: &'static str, entry: &'static str, script: PathBuf) -> Session {
        Session {
            title,
            entry,
            script,
            reports: Vec::new(),
        }
    }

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
    let script = |name: &str, text: String| {
        let path = directory.join(name);
        std::fs::write(&path, text).unwrap();
        path
    };
    const COUNTER: &str = "apps/counter/main.prism";
    const LARGE: &str = "apps/todo/large.prism";
    // The back-to-back and resize sessions of the todo app run 300 frames, so that a run's
    // 99th percentile is its fourth slowest frame, the first composition aside; a paced run's
    // 100 frames take ten seconds, and its 99th percentile is its slowest frame but the first.
    // A point no node covers in either app: the counter's 320 × 200 window right of its
    // buttons, and the 1,000-item list's window right of the filter row. A full relayout at
    // every frame of the resize session: a new width gives every row new constraints.
    let mut sessions = [
        Session::new(
            "counter, click button 1 then frame",
            COUNTER,
            script("clicks.events", "click button 1\nframe\n".repeat(200)),
        ),
        Session::new(
            "todo of 1,000 items, click checkbox 2 then frame, back to back",
            LARGE,
            script("toggles.events", "click checkbox 2\nframe\n".repeat(300)),
        ),
        Session::new(
            "todo of 1,000 items, type \"a\" then frame, back to back",
            LARGE,
            script(
                "typing.events",
                format!(
                    "click textfield\nframe\n{}",
                    "type \"a\"\nframe\n".repeat(300)
                ),
            ),
        ),
        Session::new(
            "todo of 1,000 items, click checkbox 2, frame, pause 100",
            LARGE,
            script(
                "paced-toggles.events",
                "click checkbox 2\nframe\npause 100\n".repeat(100),
            ),
        ),
        Session::new(
            "todo of 1,000 items, type \"a\", frame, pause 100",
            LARGE,
            script(
                "paced-typing.events",
                format!(
                    "click textfield\nframe\npause 100\n{}",
                    "type \"a\"\nframe\npause 100\n".repeat(100)
                ),
            ),
        ),
        Session::new(
            "counter, a click on empty space then frame",
            COUNTER,
            script(
                "counter-empty.events",
                format!("frame\n{}", "click 300 190\nframe\n".repeat(50)),
            ),
        ),
        Session::new(
            "todo of 1,000 items, a click on empty space then frame",
            LARGE,
            script(
                "todo-empty.events",
                format!("frame\n{}", "click 600 80\nframe\n".repeat(50)),
            ),
        ),
        Session::new(
            "todo of 1,000 items, resized between 800 and 801 wide, frame after each",
            LARGE,
            script(
                "resizes.events",
                format!(
                    "frame\n{}",
                    "resize 801 600\nframe\nresize 800 600\nframe\n".repeat(150)
                ),
            ),
        ),
    ];
    let warm = cache.as_os_str();
    // The first runs fill the build cache.
    run(COUNTER, None, warm);
    run(LARGE, None, warm);

    print_load("at the start");
    // The sessions take turns, so that what the machine does meanwhile reaches them all.
    for _ in 0..runs {
        for session in sessions.iter_mut() {
            let report = run(session.entry, Some(&session.script), warm);
            session.reports.push(report);
        }
    }
    print_load("after the sessions");
    for session in &sessions {
        session.print();
    }
    let [counter, toggles, typing, paced_toggles, paced_typing, counter_idle, todo_idle, resizing] =
        &sessions;
    let resize_layout = resizing.figure("layout", MEDIAN).unwrap().median;
    println!(
        "  resize layout median {:.3} ms, {:.2} x the native layout's {:.3} ms, {:.2} x the native \
         layout modifiers' {:.3} ms (budget 1.5 x)",
        resize_layout,
        resize_layout / NATIVE_RESIZE_LAYOUT,
        NATIVE_RESIZE_LAYOUT,
        resize_layout / POLICIES_RESIZE_LAYOUT,
        POLICIES_RESIZE_LAYOUT
    );

    let first_frames = |cache: &std::ffi::OsStr| {
        Figure::of(
            (0..FIRST_FRAME_RUNS)
                .map(|_| run("apps/todo/main.prism", None, cache).first_frame_after_start)
                .collect(),
        )
    };
    let cold = first_frames(std::ffi::OsStr::new("off"));
    run("apps/todo/main.prism", None, warm);
    let warm_first = first_frames(warm);
    let build = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    println!(
        "todo app's first frame after start, {} build, median of {} (smallest .. largest): {:.3} ms ({:.3} .. {:.3}) cold, {:.3} ms ({:.3} .. {:.3}) warm",
        build,
        FIRST_FRAME_RUNS,
        cold.median,
        cold.smallest,
        cold.largest,
        warm_first.median,
        warm_first.smallest,
        warm_first.largest
    );
    print_load("at the end");
    let _ = std::fs::remove_dir_all(&directory);

    // A timed target: its name, its figure and the bound it must be under, in milliseconds.
    let timed = |name: &str, figure: Figure, bound: f64| {
        let verdict = Verdict::under(&figure, bound);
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
    let exact = |name: &str, held: bool| (name.to_string(), Verdict::exact(held));
    let (toggle_work, toggle_figure) = toggles.work(P99);
    let (typing_work, typing_figure) = typing.work(P99);
    // The resize frame is nine tenths layout, and a back-to-back session as the two above:
    // its processor time bounds its layout's, and does not move with the machine's load as
    // the `layout` stage's time does.
    let (resize_work, resize_figure) = resizing.work(P99);
    let targets = [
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
        timed(
            &format!("todo toggle {} p99, back to back", toggle_work),
            toggle_figure,
            1.0,
        ),
        timed(
            "todo typing recomposition median, back to back",
            typing.figure("recomposition", MEDIAN).unwrap(),
            2.0,
        ),
        timed(
            &format!("todo typing {} p99, back to back", typing_work),
            typing_figure,
            1.0,
        ),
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
        timed(
            &format!("todo resize {} p99", resize_work),
            resize_figure,
            4.0,
        ),
        exact(
            "todo resize frames after the first allocate nothing, in every run",
            resizing.frames_after_the_first_allocate_nothing(),
        ),
        timed("first frame cold", cold, 50.0),
        timed("first frame warm", warm_first, 20.0),
    ];
    for (target, verdict) in &targets {
        println!("  target: {}: {}", target, verdict.text());
    }
    let count = |wanted: Verdict| targets.iter().filter(|(_, v)| *v == wanted).count();
    println!(
        "  {} targets met, {} missed, {} undecided{}",
        count(Verdict::Met),
        count(Verdict::Missed),
        count(Verdict::Undecided),
        if count(Verdict::Undecided) > 0 {
            ": the runs differ by more than the margin to the bound, which a busy machine \
             does; run it again when the load average above is low, and compare the frames' \
             instructions meanwhile"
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
        assert!(missed.is_empty(), "missed targets: {:?}", missed);
    }
}
