# example-apps (delta of frame-measurement)

## MODIFIED Requirements

### Requirement: The Apps Meet Their Frame Budgets
An ignored benchmark MUST measure the apps' frames through `--frame-stats` on a release build, headless, and report them. It MUST run each session at least ten times, the sessions taking turns, and take as a session's figure the median over its runs of a run's statistic; it MUST print each figure with the smallest and the largest run, for the median, 90th percentile, 99th percentile and maximum of every stage, with the instructions of the frames and the frames on efficiency cores where the report gives them, and the machine's load average before and after.

The figures SHOULD meet these targets on the reference machine of `docs/north-star.md`:

- **The counter**, one click after the other: a click and the frame that shows it under 1 ms in the median and under 2 ms at the 99th percentile.
- **The 1,000 items, back to back** (one input after the other, the cores awake: the frame's work, and what sustained input meets): toggling one item of `large.prism` under 1 ms of recomposition in the median, typing one character into its field under 2 ms; each under 1 ms of the program thread's processor time per frame at the 99th percentile, over the frames that ran on performance cores (over all frames where the platform does not tell the cores apart, and of frame time where it has no clock per thread).
- **The 1,000 items, paced** (100 ms of sleep after each frame, as between a person's separate inputs, which a thread then meets on whatever core the system wakes it on): each under 8 ms of frame time at the 99th percentile, one refresh of a 120 Hz display.

A timed target MUST be judged through the runs' spread: with the runs sorted, the ones that bracket the figure with at least 95 % confidence (of ten runs, the second smallest and the second largest) are compared with the bound. The target is met when the upper one is under the bound, missed when the lower one is not, and otherwise undecided, which MUST be reported as such; fewer than six runs MUST NOT miss a target. With `PRISM_ASSERT_TIMING=1` the benchmark MUST fail when a target is missed, and MUST NOT fail on an undecided one.

#### Scenario: Timing the apps' frames
- **WHEN** `crates/prism-cli/tests/app_frame_timing.rs` runs on a release build with `PRISM_ASSERT_TIMING=1`
- **THEN** it reports, for each session, the median over ten runs of each stage's median, 90th percentile, 99th percentile and maximum with the smallest and largest run, the frames' instructions and the frames on efficiency cores where the platform counts them, and each target as met, missed or undecided, and passes unless a target is missed

#### Scenario: A figure is the median of its runs, bracketed by them
- **WHEN** a test of `app_frame_timing.rs` takes the figure of ten runs that measured 0.26, 0.25, 0.27, 0.25, 1.40, 0.26, 0.24, 0.27, 0.26 and 0.25 ms
- **THEN** the figure is 0.26 ms, bracketed by 0.25 and 0.27 ms, with 0.24 and 1.40 ms as its smallest and largest run; it meets a bound of 1 ms, misses a bound of 0.2 ms, and is undecided against a bound of 0.26 ms; twenty runs are bracketed by the sixth smallest and the sixth largest; and three runs that are all over a bound are undecided, not missed

### Requirement: A Full Relayout of a Thousand Items
On a release build, headless, a frame that resizes the window of `examples/apps/todo/large.prism`, which measures every node again through its measure policy, SHOULD take under 4 ms of the program thread's processor time at the 99th percentile, judged as the back-to-back frames of "The Apps Meet Their Frame Budgets" are; the layout is nine tenths of it. Every frame of such a resize after the first frame of the run MUST allocate nothing. The frame benchmark MUST measure and report both, with the `layout` stage's median and 99th percentile, and the allocations of every run.

#### Scenario: Resizing a thousand items allocates nothing
- **WHEN** a test of `run_cli_tests.rs` runs `large.prism` headless with `--frame-stats`, a first `frame`, and then ten rounds of `resize 801 600`, `frame`, `resize 800 600` and `frame`
- **THEN** stderr holds `frame stats: allocations per frame median 0` and `none in 20 of 21 frames`, and the exit status is 0

#### Scenario: Timing a full relayout
- **WHEN** `crates/prism-cli/tests/app_frame_timing.rs` runs on a release build with `PRISM_ASSERT_TIMING=1`
- **THEN** it reports the `layout` median and 99th percentile and the frames' processor time of three hundred resizes of `large.prism` between 800 × 600 and 801 × 600 over its runs, and fails if the processor time's 99th percentile misses 4 ms or a resize frame after the first of any run allocates

### Requirement: The Apps Start Quickly
The benchmark MUST report when the todo app's first frame is ready after `prism run` starts, headless on a release build, without the build cache and with a warm one. It SHOULD be under 50 ms and under 20 ms.

#### Scenario: Timing the first frame
- **WHEN** the same benchmark runs `prism run --frame-stats --headless examples/apps/todo/main.prism` twenty times without the cache and twenty times with it
- **THEN** it reports the median `first frame ready ... after start` of each with its smallest and largest run, and, with `PRISM_ASSERT_TIMING=1`, fails if either misses its target, judged through the twenty runs' spread
