# Tasks

Each group is one commit ("Implement frame-measurement: <group>") that leaves `cargo test --workspace` green; read the `test result:` lines before committing. A scenario that starts with "a Rust test of" or "a test of" is a Rust test named after it, in the file its task names. Measure on as idle a machine as there is (`top -l 1 -o cpu | head -15`), and write the load beside every figure.

## 1. The report and paced clicks (D2, D3, D5)

- [x] 1.1 Add `crates/prism-ui/src/thread_clock.rs`: `ThreadUsage` (processor time, the part of it on efficiency cores, instructions), `Capabilities`, and `ThreadClock`, which on macOS looks `thread_selfcounts` up by name and falls back to the thread's processor clock, on 64-bit Linux reads that clock, and elsewhere counts nothing. Tests in the file: "The thread's counters follow its work", and the differences of two readings.
- [x] 1.2 In `crates/prism-ui/src/statistics.rs`: a sum per histogram bucket, a percentile being the mean of its rank's bucket and the last rank the maximum ("Equal counts are reported exactly"); `stage_line` with the 90th percentile and `count_line`; in `FrameStatistics`, the processor time and instructions per frame, the frames on efficiency cores, what instrumentation used (`usage`, `exclude_usage`), the pauses (`pause`), `end_frame_with`, and the report's new lines in their order ("The thread's counters in a report", which also checks "A pause's wake-up is in no frame").
- [x] 1.3 In `crates/prism-ui/src/app.rs`: `unmeasured` takes what the thread used out of the frame; freeing a script's line is `uncounted`, its allocations left out and its few nanoseconds not; a pause tells the statistics how long the thread slept.
- [x] 1.4 The report's tests in `crates/prism-cli/tests/run_cli_tests.rs`: "The lines of a report" (the 90th percentile, the thread's lines in order where the platform gives them), "Frame statistics of a headless app" (eight lines beside the thread's), "Processor time of a counter's frames", "The same clicks run the same instructions"; and the window's lines in `crates/prism-desktop/src/statistics.rs`.
- [x] 1.5 `paced_clicks` in `run_cli_tests.rs`: one run with `pause 300`, the sleep read from the report's `pauses` line, the frame maximum under 300 ms, and no `pauses` line without a pause. Run it fifty times on a loaded machine with the other timing-sensitive tests of the report, to check that it no longer fails, and record it in `design.md`.

## 2. The benchmark (D1, D4, D6)

- [x] 2.1 Rewrite `crates/prism-cli/tests/app_frame_timing.rs`: sessions that take turns over ten runs (`PRISM_FRAME_RUNS`), figures with their bracketing runs and their smallest and largest run, the back-to-back toggle and typing sessions of 300 frames with their processor-time targets, the paced ones with the 8 ms bound, the instructions and efficiency-core frames printed, verdicts met, missed and undecided (fewer than six runs miss nothing), the machine's load average. Tests in the file that run in `cargo test`: "A figure is the median of its runs, bracketed by them", and the parsing of a report.
- [x] 2.2 The line the back-to-back targets read, `frame cpu on performance cores`, in `crates/prism-ui/src/statistics.rs` ("The thread's counters in a report") and in the order of the thread's lines that `run_cli_tests.rs` checks: found while running the benchmark on a loaded machine, where a few back-to-back frames in a hundred run on an efficiency core.
- [x] 2.3 The resize session: 300 frames, and its target on the frame's processor time (D8), found while verifying: the `layout` stage's time left the target undecided on a busy machine in five runs of the benchmark out of six.

## 3. Documents and verification

- [x] 3.1 `.github/workflows/nightly.yml`: what the frame step asserts now. `ROADMAP.md`: the item on the paced targets missed (finding F4) names what was found and what is left, and one line each for the follow-ups of `design.md`. `docs/agent-workflow.md` §5: compare the frames' instructions first.
- [x] 3.2 Run the benchmark with `PRISM_ASSERT_TIMING=1` on the reference machine, at least once with the machine idle (it was idle when the last run started and busy when it ended: `design.md` says so), and record in `design.md` every figure with its spread and the load. Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `bash .github/scripts/check-examples.sh target/debug/prism`, and read the `test result:` lines.

## Workflow follow-up

- A fresh reviewer checks the counters against another source (Instruments' counters, or `powermetrics`) on one session, runs the benchmark on a loaded and on an idle machine and compares the verdicts, tries to make `paced_clicks` and "The same clicks run the same instructions" fail under load (a hundred runs beside a build), promotes the decisions worth keeping to `openspec/specs/ui/rationale.md` and `openspec/specs/example-apps/rationale.md`, and archives. The owner edits gate 3 of `docs/north-star.md` from `design.md`'s proposed wording.
