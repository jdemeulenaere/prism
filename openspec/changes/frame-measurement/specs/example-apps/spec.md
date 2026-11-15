# example-apps (delta of frame-measurement)

## MODIFIED Requirements

### Requirement: The Apps Meet Their Frame Budgets
An ignored benchmark MUST measure the apps' frames through `--frame-stats` on a release build, headless, and report them. It MUST run each session at least ten times, the sessions and the runs that time the first frame taking turns, and take as a session's figure the median over its runs of a run's statistic; it MUST print each figure with the smallest and the largest run, for the median, 90th percentile, 99th percentile and maximum of every stage, with the instructions of the frames and the frames on efficiency cores where the report gives them, the machine's load average before and after, and, where the system tells, the share of the cores' time that other processes used meanwhile.

The benchmark MUST hold a record for each session: the instructions of its median frame and the allocations of its median frame, as measured on the reference machine of `docs/north-star.md` when they last changed; a paced session shares the record of its back-to-back one. These are its first targets, and they say whether a change made a frame heavier, which no state of the machine does:

- **Instructions.** Where the counts are the record's (macOS on Apple silicon), the median over the runs of each run's median `frame instructions` MUST be within 2 % of the record, heavier or lighter, judged on the figure itself whatever the number of runs. A machine that must count instructions (not a virtual one) and whose reports lack them MUST miss these targets; elsewhere they are not judged.
- **Allocations.** The median frame's allocations MUST equal the record in every run.

A change that moves a record beyond its tolerance MUST write the new count in the benchmark with the commit that explains it.

The figures SHOULD meet these targets on the reference machine of `docs/north-star.md`:

- **The counter**, one click after the other: a click and the frame that shows it under 1 ms in the median and under 2 ms at the 99th percentile.
- **The 1,000 items, back to back** (one input after the other, the cores awake: the frame's work, and what sustained input meets): toggling one item of `large.prism` under 1 ms of recomposition in the median, typing one character into its field under 2 ms; each under 1 ms of the program thread's processor time per frame at the 99th percentile, over the frames that ran on performance cores (over all frames where the platform does not tell the cores apart, and of frame time where it has no clock per thread).
- **The 1,000 items, paced** (100 ms of sleep after each frame, as between a person's separate inputs, which a thread then meets on whatever core the system wakes it on): each under 8 ms of frame time at the 99th percentile, one refresh of a 120 Hz display.

A timed target MUST be judged through the runs' spread: with the runs sorted, the ones that bracket the figure with at least 95 % confidence (of ten runs, the second smallest and the second largest) are compared with the bound. The target is met when the upper one is under the bound, missed when the lower one is not, and otherwise undecided, which MUST be reported as such; fewer than six runs MUST NOT miss a timed target. A wall-clock figure (a frame's or a stage's time, the first frame) holds the waits for a core: where other processes used more than a third of the cores' time during the runs, such a figure over its bound MUST be reported as undecided, the machine having been busy, and not as missed; the program thread's processor time is judged at any load. Targets on allocations are exact: they MUST hold in every run and be missed by one run that does not, whatever the number of runs. With `PRISM_ASSERT_TIMING=1` the benchmark MUST fail when a target is missed, and MUST NOT fail on an undecided one.

#### Scenario: Timing the apps' frames
- **WHEN** `crates/prism-cli/tests/app_frame_timing.rs` runs on a release build with `PRISM_ASSERT_TIMING=1`
- **THEN** it reports, for each session, the median over ten runs of each stage's median, 90th percentile, 99th percentile and maximum with the smallest and largest run, the frames' instructions and the frames on efficiency cores where the platform counts them, and each target as met, missed or undecided, the sessions' instructions and allocations against their records first, and passes unless a target is missed

#### Scenario: The frames' work is judged against its record
- **WHEN** a test of `app_frame_timing.rs` judges the sessions after one run and after ten, each run having measured what the records say, and then with the back-to-back toggle's median frame at 1.019, 1.021, 2, 0.981 and 0.979 times its recorded instructions
- **THEN** every target is met for the records' own counts; the toggle's instructions are met at 1.019 and 0.981 times, missed as heavier at 1.021 and 2 times, and missed as lighter at 0.979 times, with one run as with ten; one run of ten that counted twice as much moves nothing; reports without instructions miss the eight instruction targets on a machine that must count them, and have none where the counts are not the record's

#### Scenario: Exact targets hold in every run, whatever their number
- **WHEN** a test of `app_frame_timing.rs` judges three runs, and then ten, in which every run of the toggle used five times its bound of processor time, one run of the clicks on empty space allocated in two frames after its first, and then one run of the toggle allocated five times in its median frame against the four recorded
- **THEN** "frames that change nothing allocate nothing" is missed with three runs as with ten, the toggle's allocations are missed, and the toggle's processor time is undecided with three runs and missed with ten

#### Scenario: A busy machine misses no wall-clock target
- **WHEN** a test of `app_frame_timing.rs` judges ten runs that are all over every timed bound, on a machine where other processes used 15 % of the cores' time, on one where they used 90 %, and on one that does not tell
- **THEN** the counter's frame, the recomposition medians, the paced frames and the first frames are missed on the first and the third and undecided on the second, the processor time of the toggle, typing and resize frames is missed on all three, and the records and the exact targets are met on all three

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
- **WHEN** the same benchmark runs `prism run --frame-stats --headless examples/apps/todo/main.prism` twenty times without the cache and twenty times with it, two of each after every round of the sessions
- **THEN** it reports the median `first frame ready ... after start` of each with its smallest and largest run, and, with `PRISM_ASSERT_TIMING=1`, fails if either misses its target, judged through the twenty runs' spread as the wall-clock figures are
