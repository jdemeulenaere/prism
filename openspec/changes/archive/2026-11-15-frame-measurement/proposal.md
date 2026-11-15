# Proposal: frame-measurement

## Why

Gate 3 of [`docs/north-star.md`](../../../docs/north-star.md) asks for toggle and typing frames of the 1,000-item list of at most 4 ms at the 99th percentile, and the frame benchmark (`crates/prism-cli/tests/app_frame_timing.rs`) is what checks it. Its paced sessions, which sleep 100 ms between inputs as a person does, gave one program bands of 0.6 to 2.6 ms and 99th percentiles of 4.4 to 6.6 ms on a quiet machine, while the same frames back to back take 0.2 ms; it missed its paced targets before and after every change for weeks, so it told nothing, and `paced_clicks` failed now and then at 49.4 ms against its 50. A number nobody can trust gates nothing.

The investigation (`design.md`, "What the paced figure measured") read the kernel's per-thread counters around each frame. A paced frame runs the same instructions as a back-to-back one, within 1 %. What changes is where macOS runs it: on an idle machine a thread that wakes after 100 ms asleep runs on an efficiency core at 1.0 to 1.4 GHz in four frames out of five, where the frame takes ten times longer; on a moderately busy machine it wakes on a performance core; on a loaded one, on an efficiency core at 2.6 GHz half the time. The paced figure was the machine's state, read through the single worst frame of five hundred.

## What Changes

- **`--frame-stats` reports the program thread's own counters** where the platform has them: `frame cpu` (processor time per frame, macOS and Linux), `frame instructions` and `frames on efficiency cores <k> of <n>` (macOS). The instructions of a frame are the same from run to run within a thousandth whatever the machine does, so they say whether a change made a frame heavier when the times cannot.
- **Every stage line gains its 90th percentile**: `<stage> median <a> ms, p90 <b> ms, p99 <c> ms, max <d> ms`. **BREAKING** for whatever parses the lines; nothing outside this repository does.
- **A script's pauses are counted**: `pauses <n>, <t> ms asleep`. `paced_clicks` reads the sleep there instead of comparing how long two processes took.
- **The frame benchmark is redone.** Ten runs of each session, taking turns; a figure is the median over the runs of a run's statistic, printed with the smallest and largest run; a target is met, missed or undecided through the runs that bracket the figure with 95 % confidence, and only a miss fails.
- **The targets of the 1,000 items change their definition.** Back to back, the frame's work: under 1 ms of the program thread's processor time at the 99th percentile (it is 0.3 ms). Paced, what an isolated input meets: under 8 ms of frame time at the 99th percentile, one refresh of a 120 Hz display, instead of 4 ms. The recomposition medians move to the back-to-back sessions, and the full relayout's 4 ms is judged on the resize frame's processor time instead of its `layout` stage's time.

- **Added by the review** (`design.md`, "Review"): each session's median frame has a record of its instructions, judged within 2 %, and of its allocations, judged exactly, before any timed target, since the timed targets passed a frame made 2.7 times slower; the first frames take turns with the sessions, and a wall-clock figure over its bound is undecided on a machine that other processes kept busy, since a loaded machine alone missed the cold first frame; a counter reading that the system refuses ends the thread's lines of the report instead of counting as zeros.

Already committed as a plain change, before this packet: an app's thread runs at the user-interactive scheduling class, which keeps its frames on performance cores when other work loads the machine, and changes nothing on an idle one.

Not in scope: making the frames lighter (of a toggle's 3.85 million instructions, 1.5 million are the dispatch of its press and release and 1.9 million the display list, against 0.5 million of recomposition); a real window in the benchmark (`app_windows` measures input to present, by hand); counters on Linux beyond processor time, and any on Windows; gate 3's wording in `docs/north-star.md`, which the owner edits.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `ui`: the report's stage lines, the program thread's own lines, pauses in the report, the "Paced clicks" scenario.
- `desktop`: the window's report lines follow the stage lines' new form.
- `example-apps`: what the frame benchmark runs, what a figure is, how a target is judged, and the targets of the 1,000 items.

## Impact

- `crates/prism-ui`: `thread_clock.rs` (new), `statistics.rs`, `app.rs`.
- `crates/prism-desktop`: one test of the window's lines.
- `crates/prism-cli/tests`: `app_frame_timing.rs` rewritten, `run_cli_tests.rs` (the report's tests, `paced_clicks`).
- `.github/workflows/nightly.yml`: what a red step means.
- Compile time: none; no compiler stage is touched.
- Run time: nothing without `--frame-stats`; with it, one system call per frame and two around each stretch that is not measured.
