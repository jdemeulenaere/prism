# Design: frame-measurement

## Context

See `proposal.md` for the motivation. What the code did:

- **A frame's time is busy time** (`crates/prism-ui/src/statistics.rs`, `app.rs`): the wall-clock time of the frame loop's iterations between two presents, without the waits for events and without what is not measured (dumps, edits, waits for reloads, pauses, finding a script target). `--frame-stats` printed each stage's median, 99th percentile and maximum from fixed histograms.
- **The benchmark** (`crates/prism-cli/tests/app_frame_timing.rs`) ran each session five times and took the median of the runs' medians and the largest of their 99th percentiles. A run of 100 frames holds the first composition, so its 99th percentile is its slowest other frame, and the largest of five is the slowest of 495.
- **The paced sessions** sleep 100 ms after each frame (`pause 100`, D15 of `strong-skipping`). Finding F4 of the Milestone 2 review explained their slowness by the core clocking down while the thread sleeps, and found that the user-interactive class changed nothing.
- **`paced_clicks`** compared the fastest of five runs of a process with a `pause 50` against the fastest of five without: two noisy minima, 50 ms apart by construction, so a busy machine could put them 49.4 ms apart.

Reference machine: the user's Mac mini, an M4 Pro with ten performance cores in two clusters and four efficiency cores, macOS 27.0.1. Every figure below is of a release build, headless unless it says otherwise, on 2026-11-15, with other agents building on the machine most of the time; the machine's state is given with each.

## What the paced figure measured

Method. A temporary build (not committed) read the kernel's per-thread counters (`thread_selfcounts`: instructions, cycles and processor time, each split between performance and efficiency cores) at the bounds of every frame and stage, the process's page faults and context switches, and the core number, and wrote a row per frame. A harness ran configurations in turn, in short runs of 40 paced toggles of `large.prism`, and recorded with each run the share of the machine's processor time that was in use meanwhile (all cores, from `host_processor_info`), so that the runs could be sorted by the machine's state afterwards. 113 back-to-back runs and 112 or 113 paced runs of each of four configurations (the two classes, each with and without 0.2 ms of spinning before the frame) were kept, at the commit before `uniform-words` landed; the windows were measured with the same counters through `app_windows`'s 1,000-item scenario (20 toggles at least 100 ms apart, both threads).

What a paced toggle is, against a back-to-back one (the same script without its pauses):

| | Back to back | Paced, on a performance core | Paced, on an efficiency core, machine idle | The same, machine loaded |
|---|---|---|---|---|
| Instructions | 3.953 million | 3.985 million | 3.985 million | 3.985 million |
| Cycles | 0.79 million | 1.44 to 1.56 million | 3.7 to 4.9 million | 4.4 million |
| Clock (cycles per second of processor time) | 3.3 to 3.9 GHz | 3.9 GHz in the median, the slowest tenth of the frames at 2.1 to 3.8 | 1.02 to 1.35 GHz | 2.59 GHz |
| Frame | 0.25 ms | 0.37 to 0.40 ms, p99 0.5 to 0.9 | 2.9 to 3.7 ms, p99 3.9 to 4.4 | 1.7 ms, p99 2.2 to 2.9 |

The stages of a toggle (median instructions and cycles; the cycles of the paced frames are over all the cores they ran on, on a machine less than a quarter busy):

| Stage | Instructions | Cycles back to back | Cycles paced, median and 99th percentile |
|---|---|---|---|
| Events (a press and a release, hit test and handler) | 1.49 million | 0.29 million | 0.65 and 3.5 million |
| Recomposition | 0.52 million | 0.08 million | 0.21 and 0.79 million |
| Layout | 9 thousand | 2 thousand | 16 and 33 thousand |
| Display list | 1.85 million | 0.39 million | 0.56 and 2.5 million |

Every stage slows, the earlier ones more: events 2.2 times in the median, recomposition 2.7 times, the display list 1.4 times (12, 10 and 6.5 times at the 99th percentile), as of a frame that starts cold, and sometimes on an efficiency core that it leaves on its way (2 to 15 % of the frames of those runs ran on both kinds). In a window a toggle's frame runs 7.62 million instructions on the program thread, and the main thread 6.28 million to rasterize and 21.1 million to present (softbuffer's copy into a new surface); hot on performance cores they take 0.63, 0.30 and 1.1 ms, and on an idle machine 4.0, 0.92 and 2.7 ms in the median.

Where a paced frame ran, by the machine's state (share of all cores in use during the run):

| Machine | Runs, frames | Frames partly or wholly on an efficiency core | Frame p50, p90, p99 | Each run's p99: smallest, median, largest |
|---|---|---|---|---|
| Idle (under 15 %) | 84, 3,360 | 83 % | 2.63, 3.32, 3.93 ms | 0.39, 3.79, 5.28 ms |
| In between (15 to 35 %) | 9, 360 | 4 % | 0.39, 0.49, 1.77 ms | 0.47, 1.60, 2.78 ms |
| Loaded (over 35 %) | 20, 800 | 61 % | 0.59, 1.75, 2.28 ms | 0.50, 1.85, 4.10 ms |
| Back to back, any | 113, 4,520 | 0.5 % | 0.245, 0.258, 0.286 ms | 0.203, 0.265, 1.400 ms |

The hypotheses:

- **Core migration: supported, and it is most of it.** On an idle machine macOS runs a thread that wakes after 100 ms on the efficiency cluster, which is awake while the performance clusters sleep; on a loaded one, a thread of the default class that wakes finds the performance cores taken. Only in between, when something else keeps a performance core awake and free, does the frame start there. F4 saw the same from the other side: one unrelated busy process brought every stage of a window's frame down to its back-to-back time.
- **Frequency scaling: supported for the efficiency cluster, not for the performance cores.** The efficiency cores run at 1.0 to 1.4 GHz when the machine idles and at their 2.59 GHz when it is loaded, which is why an idle machine gives the slowest frames. Frames that ran on a performance core ran at 3.9 GHz in the median. F4's "the core's clock comes back up" is not what happens: the frame runs on another kind of core.
- **Cold caches: supported, a factor of 1.6 to 1.9.** On a performance core at full clock a paced frame takes 1.44 to 1.56 million cycles for the instructions that take 0.79 million back to back. Nearly the same shows after a pause of 20 ms (1.24 to 1.39 million), and after 100 ms spent spinning without sleeping (1.21 to 1.37 million), so it comes with the time between frames, not with sleeping. Not tested: what evicts (the performance cores of a cluster share their second-level cache, and anything else that runs there meanwhile would do it). Typing is hit harder: a paced typing frame on a performance core takes 2.9 times the cycles of a back-to-back one (3.40 against 1.18 million).
- **Timer wake-up latency: not in the frame.** `pause 100` sleeps 5 to 7 ms too long in the median and 10 ms at the 90th percentile, whatever the class; the pause is not measured, and inside a frame the thread was off a core for under 0.1 ms at the 99th percentile on an idle machine.
- **Page faults and the allocator: not supported.** No toggle frame took a page fault (a typing frame at most two, as its text grows), and every toggle frame makes the same 4 allocations.
- **The script's own pacing: not supported.** The pause, the wake-up and the search for the script's target are taken out of the frame; a pause of 20 ms instead of 100 leaves 98 % of the frames on a performance core.
- **The statistic: supported.** The benchmark's figure was the slowest of 495 frames. Each run's own p99 is 3.8 ms in the median of 84 idle runs and 5.3 ms in the worst.

The scheduling class. With the user-interactive class instead of the default one (now what an app's thread has, committed before this packet):

| | Default class | User-interactive |
|---|---|---|
| Headless, machine idle (84 and 88 runs) | 83 % of frames on an efficiency core, p99 3.93 ms | 81 %, p99 3.93 ms |
| Headless, machine loaded (20 runs each) | 61 %, p99 2.28 ms | 55 %, p99 2.15 ms |
| In a window, machine loaded (load average 8 to 14; 10 runs each, in two batches) | 43 of 201 frames, frame p99 2.4 and 4.2 ms, input to present p99 4.0 and 4.9 ms | 0 of 200 frames, frame p99 0.9 and 1.1 ms, input to present p99 2.7 ms |
| In a window, machine idle (load average 1; 6 runs each) | 99 of 120 frames, frame p50 4.0 ms and p99 5.4 ms, input to present p50 7.8 ms and p99 9.9 ms | 111 of 121 frames, frame p50 4.4 ms and p99 5.4 ms, input to present p50 8.3 ms and p99 9.8 ms |

So the class is worth having for an app that shares the machine with a build, and it is no answer to the idle machine, as F4 found. In a window on an idle machine the main thread, which has that class by itself, rasterized on an efficiency core in 64 and 77 of 120 frames.

What no app controls. The frame of a single input on an idle Mac is run by the efficiency cluster at its lowest clock. An app can ask for the class (done), and can do less per frame; it cannot ask for a core. Not tried, and not proposed: keeping a thread busy so that a performance core stays awake (it breaks "an idle app uses no CPU"), and the kernel's work-interval interface, which is private. Not verified: whether an input from a real mouse or keyboard, which reaches the app through the window server, finds the performance cores awake more often than the events these tests deliver from a thread; a window with real input needs a person.

## Goals / Non-Goals

**Goals:** figures that say the same thing twice on the same program; targets that fail when the program got worse and not when the machine was busy or idle; a paced figure that is still what a person's input meets, said honestly; `paced_clicks` that cannot fail by a busy moment.

**Non-Goals:** lighter frames; a window in the benchmark; counters beyond processor time off macOS.

## Decisions

### D1. Two sessions, two meanings

The todo app's frames are measured **back to back** and **paced**, and each has its own target.

Back to back is the frame's work: the cores are awake, the caches hold what the last frame touched, and the figure moves when the program changes. It is also what sustained input meets: a drag or a scroll sends an event every 8 to 16 ms, and at 20 ms apart 98 % of the frames still ran on a performance core. Its target is on the program thread's processor time (D2), which a wait for a core does not lengthen: with a load average of 34 to 41, ten runs of 300 back-to-back toggles gave a frame time of 10.6 ms at the 99th percentile (0.23 to 33 ms from run to run) where the processor time was 1.1 ms (0.23 to 1.8 ms). And it is taken over the frames that ran on performance cores: on such a machine 12 of the 300 frames ran on an efficiency core in the median run, at five times the processor time, and they were what was left in that 1.1 ms.

Paced is what an isolated input meets, and on this machine that is one of three states that the benchmark does not choose. It stays in the benchmark, printed with the frames that ran on an efficiency core so that a reader sees which state the run met, and its target is looser (D6).

Rejected: keeping only the paced sessions (their figure is the machine's); dropping them (an isolated click is what people do most, and the efficiency cluster is where it runs); a warm-up before each paced frame, or a spinning thread beside the benchmark, to hold a performance core awake (it measures a machine no user has); the processor time of paced frames as the gate (an efficiency core lengthens processor time exactly as it lengthens the frame: 3.75 against 3.81 ms at the 99th percentile).

### D2. The program thread's own counters

`crates/prism-ui/src/thread_clock.rs` reads what the program thread used: processor time, the part of it on efficiency cores, and instructions. The report gains `frame cpu`, `frame cpu on performance cores` (the processor time of the frames that spent none on an efficiency core), `frame instructions` and `frames on efficiency cores <k> of <n>`, each only where the platform counts it.

- **Instructions are the stable figure.** Thirty runs of one script on a machine with a load average of 20 gave medians within 0.03 % of one another (debug) and 0.05 % (release); 113 back-to-back runs of the toggle, at every load, 3.952 to 3.954 million. A change that makes a frame heavier shows there whatever the machine does. They are printed, and not a target yet: a bound in instructions needs a model of the slowest core (about one instruction per cycle at 1 GHz, so 4 million instructions are 4 ms), which this change does not assert.
- **Where they are read.** At the end of each frame, and around each stretch that is not measured, whose use is taken out. Not at every bound of busy time: a thread that waits uses no processor, so the span from one frame's end to the next, less what is not measured, is the frame's own use, and one system call a frame is enough. The frame loop's own bookkeeping is in it (about 1 µs: a counter click reads 0.003 ms of frame time and 0.004 ms of processor time).
- **macOS.** One call of `thread_selfcounts` gives all three. It is not in the SDK's headers, so it is found by name (`dlsym`) when the statistics are made, and a kernel without it, or whose counters read zero (a virtual machine), falls back to the thread's processor clock (`clock_gettime_nsec_np`), which gives the first line only. The efficiency cores are told apart only when `hw.nperflevels` is 2 and the second level is named `Efficiency`.
- **Linux**: `clock_gettime(CLOCK_THREAD_CPUTIME_ID)`, the first line. **Elsewhere**: no line.
- **Cost.** Nothing without `--frame-stats`. With it, one system call per frame and two per stretch that is not measured. Each such stretch leaves about 4,000 instructions in its frame (the two calls' own halves): a pause adds 2 to 6 % to a counter click's 75,000 instructions, and 0.1 % to a toggle of the 1,000 items. The toggle reads 3.852 million instructions with one call a frame, where the investigation's build, which read counters at every stage, read 3.953 million.

Rejected: `proc_pid_rusage`, which is in the headers but counts the whole process, so a window's raster on the main thread would be in the program thread's frames; reading the counters at every bound of busy time (fourteen calls for a toggle frame where three are enough); cycles in the report (they separate cold caches from a slow clock, which the investigation needed and a reader of a report does not).

### D3. A bucket stands for the mean of its values

A histogram bucket keeps the sum of its values beside their count, and a percentile is the mean of its rank's bucket, kept between the smallest and largest value; the last rank is the maximum. The midpoint, which it was, is up to 0.8 % from the values: more than the difference between a paced and a back-to-back frame's instructions, and a regression of a thousandth would show as nothing, or as 1.5 % when it crossed a bucket's edge. Equal values now read exactly. A histogram grows from 8 to 25 KB, allocated once with the statistics; recording stays two additions.

Rejected: keeping every frame's sample (unbounded, or a second path past a limit); finer buckets for counts only (two kinds of histogram).

### D4. A figure is the median over ten runs, and a target is judged through their spread

Each session runs ten times (`PRISM_FRAME_RUNS`), the sessions taking turns so that a busy minute reaches all of them. A session's figure for a statistic (a stage's median, 90th percentile, 99th percentile or maximum) is the median over its runs, printed with the smallest and the largest run. One run in ten that met another machine moves nothing: of the 113 back-to-back runs, the worst p99 was 1.40 ms and the median 0.265 ms.

A target compares the figure with its bound through the runs that bracket the figure with at least 95 % confidence: with the runs sorted, the `(k + 1)`-th smallest and largest, for the largest `k` whose coverage `1 - 2 P(Binomial(runs, 1/2) <= k)` is at least 0.95. Of ten runs that is the second smallest and the second largest (97.9 %); of the first frame's twenty, the sixth of each end (95.9 %). **Met**: the upper one is under the bound. **Missed**: the lower one is not, and there are at least six runs (five bracket their median with 93.75 % only, and three runs at a load average of 68 were all over a bound that ten runs straddle). **Undecided** otherwise, printed, and no failure: the runs do not say on which side the figure is, and a nightly that fails on it would fail by the machine. This is the noise allowance: it is the measured spread itself, with no constant to tune.

Allocation counts are exact, and hold in every run or the target is missed.

Rejected: the largest of the runs (an extreme, which is what failed); the pooled percentile of all frames (the report gives each run's statistics, and the frames themselves would need a new output of `prism run`); a fixed allowance such as 10 % (too much for the instructions' 0.05 %, too little for a paced frame); failing on undecided.

### D5. Pauses are counted

The report of a script that paused says `pauses <n>, <t> ms asleep`, the time the thread measured around its own sleeps. `paced_clicks` asks for a pause of 300 ms and reads there that the thread slept at least that, with the frame maximum under 300 ms: a sleep never returns early, so the first cannot fail, and the second fails only if a frame of a few milliseconds is kept off the cores for 300 ms. Fifty runs of it, with the three other timing-sensitive tests of the report, beside a load average of 16 to 57: none failed.

Rejected: a larger margin on the old comparison of two processes' run times (their start alone varies by more than a short pause); reading the sleep from the processor-time line (a sleeping thread uses none either way).

### D6. The paced bound is 8 ms

Under 8 ms of frame time at the 99th percentile, instead of 4. An isolated input is what the paced sessions model, and it needs to reach the screen in a refresh, not to keep a rate: nothing is moving when it arrives. One refresh of a 120 Hz display is 8.3 ms. Sustained input, where a late frame is a dropped one, is the back-to-back target, far below: 1 ms of processor time, where the toggle takes 0.26 to 0.29 ms and typing 0.51 to 0.64 ms ("Results").

Why not keep 4 ms. On an idle machine the toggle's figure is 3.8 ms because four frames in five run on an efficiency core at 1 GHz, and typing, which runs 1.7 times the instructions, is over it (4.8 ms at the 99th percentile of its frames on an efficiency core at the low clock, 25 frames of the investigation). A target at the edge of what the machine's idle state gives is undecided on idle nights and met on busy ones, and says nothing of the program either way. The honest reading of 4 ms on an idle Mac is a budget of instructions (about four million), and the way to it is lighter frames, which the instructions line now tracks.

This loosens a number of gate 3 as the benchmark reads it; the proposed wording is below, for the owner.

### D7. What stays as it was

The frame's time stays busy wall-clock time; the first frame stays in the percentiles (a run's maximum is its first composition); the window's `raster` and `input to present` lines only gain their 90th percentile; `app_windows` keeps its own 16 ms target for input to present, which a person's run checks.

### D8. The resize target is on processor time too

The full relayout's target was 4 ms of the `layout` stage's time at the 99th percentile. It is now 4 ms of the resize frame's processor time on performance cores, judged as the other back-to-back targets are, over 300 frames instead of 100. The layout is nine tenths of that frame (0.77 of 0.87 ms), so the new target bounds the old one's quantity from above, and it holds still: in one benchmark run whose load average went from 8 to 28, the `layout` stage's 99th percentile went from 0.86 to 43 ms from run to run and the target was undecided, as in four of the five runs of the benchmark before it, while the frame's processor time on performance cores stayed between 0.96 and 1.42 ms. The stage's median and 99th percentile are still printed.

Rejected: leaving the target on the stage's time (undecided whenever two runs in ten are kept off a core for a few milliseconds); a processor-time clock per stage (a system call at every stage of every frame).

## Proposed wording of gate 3, first and third lines

> - 1,000-item list, release build on the reference machine, headless; each figure is the median over ten runs of the run's 99th percentile:
>   - sustained input (frames one after the other): toggle and typing frames use at most 1 ms of the UI thread's processor time on performance cores;
>   - isolated input (100 ms after the last one, when macOS may run the frame on an efficiency core at its lowest clock): toggle and typing frames take at most 8 ms, one refresh at 120 Hz.
> - Frames that change nothing allocate nothing, in every run; live allocations stay equal over repeated inputs; an idle app uses no CPU.

The second line (the 10,000-item lazy list at 120 Hz in a real window) needs the same care when it is built: on an idle machine a window's toggle takes 7.8 ms from input to present in the median today, most of it on efficiency cores.

## Risks / Trade-offs

- **A private kernel entry.** `thread_selfcounts` may change. It is looked up at run time and checked once; without it the report loses three lines, the benchmark their printing, and the back-to-back targets read `frame cpu`, the processor time of all frames, which a loaded machine spreads more.
- **Undecided is not a failure.** A target that sits on its bound stays undecided for as long as it sits there. The benchmark prints it in capitals; the gate audit of phase 6 should require "met". Since the review a frame cannot get there unseen: its record misses first (D9).
- **The 8 ms bound hides a typing frame of 5 or 6 ms on an idle machine.** It is printed with its spread and the frames on efficiency cores, and the instructions say what it costs.
- **Hosted runners.** A virtual machine has no instruction counter, and its cores are not the reference machine's: the nightly's absolute bounds are still a number to compare, as before.

## Results

`PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test app_frame_timing -- --ignored --nocapture` on the reference machine, 2026-11-15, on the branch rebased on `main` at `0fd7e7e4`. Other agents were building throughout: the machine was never idle for a whole run. Each figure is the median over ten runs (twenty for the first frame), with the smallest and largest run.

The last run, with the code as committed; load average 31 when the sessions started and 17 when they ended. **14 targets met, none missed, none undecided:**

| Target | Figure | Smallest .. largest run | Bound |
|---|---|---|---|
| Counter, frame median | 0.003 ms | 0.003 .. 0.005 | 1 ms |
| Counter, frame p99 | 0.005 ms | 0.005 .. 0.062 | 2 ms |
| Toggle back to back, recomposition median | 0.019 ms | 0.019 .. 0.023 | 1 ms |
| Toggle back to back, processor time on performance cores, p99 | 0.285 ms | 0.208 .. 0.353 | 1 ms |
| Typing back to back, recomposition median | 0.190 ms | 0.189 .. 0.341 | 2 ms |
| Typing back to back, processor time on performance cores, p99 | 0.641 ms | 0.507 .. 0.718 | 1 ms |
| Toggle paced, frame p99 | 2.244 ms | 0.497 .. 3.733 | 8 ms |
| Typing paced, frame p99 | 3.207 ms | 1.318 .. 11.866 | 8 ms |
| Resize, processor time on performance cores, p99 | 0.986 ms | 0.938 .. 1.291 | 4 ms |
| First frame, cold | 44.2 ms | 43.2 .. 47.4 | 50 ms |
| First frame, warm | 6.1 ms | 5.6 .. 6.3 | 20 ms |
| Frames that change nothing allocate nothing; live allocations constant; resize frames allocate nothing | | every run | exact |

What the same run's other lines read:

| Session | Instructions of the median frame | Frames on efficiency cores | Frame time p99, on whatever cores |
|---|---|---|---|
| Counter click | 74,844 (74,838 .. 74,850) | 0 of 200 (0 .. 94) | 0.005 ms (0.005 .. 0.062) |
| Toggle back to back | 3,852,896 (3,852,095 .. 3,884,338) | 2 of 300 (0 .. 101) | 0.332 ms (0.213 .. 1.121) |
| Typing back to back | 6,681,282 (6,681,000 .. 6,720,082) | 0 of 301 (0 .. 150) | 0.655 ms (0.511 .. 1.354) |
| Toggle paced | 3,857,932 (3,857,116 .. 3,915,567) | 24 of 100 (1 .. 81) | 2.244 ms (0.497 .. 3.733) |
| Typing paced | 6,702,166 (6,683,347 .. 6,708,749) | 22 of 101 (8 .. 80) | 3.207 ms (1.318 .. 11.866) |
| Resize | 17,558,748 (17,558,057 .. 17,695,927) | 4 of 301 (1 .. 180) | 1.010 ms (0.955 .. 4.120); its `layout` stage 0.885 ms (0.846 .. 2.870) |

The five runs before it, as the benchmark took its shape, with the load average at the start and at the end of the sessions:

| Run | Load | Toggle, typing back to back (processor time p99) | Toggle, typing paced (frame p99) | Verdicts |
|---|---|---|---|---|
| Before the performance-core line | 41, 34 | all cores: 1.1 ms (0.23 .. 1.8), 1.7 ms (0.36 .. 2.1) | 3.7 ms (1.9 .. 10.7), 6.6 ms (2.5 .. 17.1) | 10 met, 4 undecided |
| With it | 16, 25 | 0.257 ms (0.199 .. 0.361), 0.532 ms (0.339 .. 0.661) | 4.6 ms (1.7 .. 6.7), 3.6 ms (3.1 .. 6.3) | 13 met, 1 undecided (resize layout) |
| Rebased on `28a9f250` | 2.4, 13 | 0.258 ms (0.204 .. 0.363), 0.573 ms (0.357 .. 0.959) | 2.4 ms (0.6 .. 4.8), 4.8 ms (1.7 .. 10.4) | 13 met, 1 undecided (typing paced) |
| Rebased on `0fd7e7e4` | 3.9, 2.2 | 0.257 ms (0.220 .. 0.311), 0.509 ms (0.308 .. 0.832) | 3.9 ms (2.0 .. 4.6), 4.0 ms (2.4 .. 21.4) | 13 met, 1 undecided (resize layout) |
| Resize of 300 frames | 8, 28 | 0.292 ms (0.248 .. 0.467), 0.630 ms (0.410 .. 0.849) | 3.9 ms (2.2 .. 7.0), 4.7 ms (2.7 .. 8.6) | 13 met, 1 undecided (resize layout) |

Across the six runs, at load averages from 2 to 41: no target was ever read as missed with ten runs; the back-to-back processor time on performance cores, in the five runs that have it, stayed within 0.26 to 0.29 ms for the toggle and 0.51 to 0.64 ms for typing; the instructions of the median toggle frame within 3,852,324 to 3,853,125, and of the median typing frame within 6,681,228 to 6,681,372. Three runs at a load average of 32 to 68 read one target as missed (typing's back-to-back processor time on all cores, 1.6 to 2.0 ms in all three), which is why fewer than six runs now miss nothing.

Not measured with the final benchmark: a whole run on an idle machine. The investigation's 84 idle runs of 40 paced toggles say what to expect there: each run's p99 at 3.8 ms in the median (0.39 .. 5.3), four frames in five on an efficiency core, and for typing about 5 ms (from 25 of its frames on an efficiency core at the low clock).

The tests, on the branch rebased on `0fd7e7e4`: `cargo test --workspace`, 109 `test result:` lines, 5,086 passed, 0 failed, 27 ignored; `cargo fmt --all -- --check` and `cargo clippy --workspace --all-targets -- -D warnings` clean; `bash .github/scripts/check-examples.sh target/debug/prism` prints `examples: ok`. The Linux branch of `thread_clock.rs` was type-checked by retargeting it once (no Linux machine built it), and the fallback for other systems by `cargo check --target aarch64-linux-android`.

## Review (2026-11-15)

A fresh reviewer attacked the method and the code on the reference machine, with other agents building on it by spells: every figure below has the machine's state beside it (the load average, and what `top` gave as idle when the run started and ended). The scratch data is in `/private/tmp/claude-501/frame-measurement-review-x9r4`. What it found, and what it changed ("Fix ... in frame-measurement", each with tests):

### R1. The benchmark passed a frame made more than twice as heavy

Regressions were injected into a scratch build (never committed) and the whole benchmark run on each, ten runs, with `PRISM_ASSERT_TIMING=1`. The spins are a loop of register arithmetic in every recomposition that ran a pass, sized to take 0.3, 1 and 3 ms on a performance core at full clock (260,000, 860,000 and 2,600,000 iterations of a multiply and an add, 0.78, 2.6 and 7.8 million instructions). The verdicts of the fourteen targets as implemented:

| Injected | Machine | The fourteen targets as implemented | The records (D9 below) |
|---|---|---|---|
| 0.3 ms spin | other processes on 35 % of the cores; load average 8 to 20 | **14 met**: the toggle's processor time 0.63 ms (0.59 to 0.66) and typing's 0.89 ms (0.84 to 0.96) against 1 ms | missed: toggle +20.3 %, typing +11.7 % |
| 0.3 ms spin | loaded: load average 10 to 56, nothing idle at the start | 11 met, **none missed**, 3 undecided (typing's processor time, 1.00 ms with runs from 0.86 to 1.38, and both paced frames) | missed: +20.3 %, +11.7 % |
| 1 ms spin | others on 41 %; load average 19 to 21 | 8 met, 2 missed (processor time: toggle 1.26 ms, typing 1.54 ms), 4 undecided | missed: +67 %, +39 % |
| 1 ms spin | loaded: load average 56 to 13 | 8 met, 2 missed (processor time: 1.33 and 1.73 ms), 4 undecided | missed: +67 %, +39 % |
| 3 ms spin | load average 13 to 14, 79 % idle at the start and 9 % at the end | 5 met, 6 missed, 3 undecided (both paced frames, the cold first frame) | missed: +203 %, +117 % |
| The 1,000 rows recomposed on a toggle | others on 54 %; load average 20 to 18 | 10 met, 1 missed (the toggle's processor time, 2.7 ms), 3 undecided (its recomposition median, 2.06 ms against 1 ms, by the busy machine's rule of D10; its paced frame; the cold first frame) | missed: toggle +1,148 %, typing +11.5 % |
| The same | loaded: load average 16 to 8, nothing idle at the start | 10 met, 3 missed (the toggle's recomposition median 2.0 ms, its processor time 2.6 ms, its paced frame 11.6 ms), 1 undecided (the cold first frame) | not judged in that run; a toggle ran 48.1 million instructions for 3.85 |
| An allocation in every frame | three runs; others on 67 % | 11 met, 2 missed ("frames that change nothing allocate nothing" and the resize frames'), 1 undecided | missed: the allocations of all eight sessions |
| An allocation in every frame that ran a pass | three runs; others on 27 % | **14 met** | missed: the allocations of the five sessions that compose (5 for 4) |

The rows that give the others' share were run with the benchmark as it is after this review, which measures it; the others with the records added and nothing else changed. The full recomposition is the todo screen passing each row the count of items left, so that a toggle reruns the screen and no row skips: 12 times the toggle's instructions.

So the timed targets catch what crosses a bound, as they should, and nothing below it. With 0.3 ms more in every recomposition the toggle's processor time at the 99th percentile went from 0.21 to 0.31 ms (the five whole runs below, without an injection) to 0.63 ms, two to three times, and met its target on both machines; typing's went from 0.32 to 0.69 ms up to 0.89 and 1.00 ms, met on one machine and undecided on the other; nothing was missed. One more allocation in every frame that composes (five for four per toggle) met all fourteen. The bounds are gate 3's, and a frame within them is within the gate; but a benchmark that is run to learn whether a change made the frames worse said nothing.

**D9. Records are the first targets.** Each session has a record in the benchmark: the instructions of its median frame and the allocations of its median frame, as measured on the reference machine. The median over the runs of each run's median `frame instructions` must be within 2 % of the record, heavier or lighter, and every run's median allocations must equal it. Both are judged on the figure itself, with one run as with ten (`PRISM_FRAME_RUNS=1` takes half a minute), and a paced session shares the record of its back-to-back one, which makes "a paced frame runs the instructions of a back-to-back one" an assertion.

- *Why instructions are the primary assertion.* They are the one figure that the machine does not move: the median over ten runs moved by 0.005 % on a quiet machine and by 0.01 to 0.04 % on a loaded one (the toggle: 3,852,152 quiet, 3,852,644 at a load average of 34), against a factor of two for the same frames' processor time on performance cores (typing: 0.316 ms quiet, 0.637 ms loaded). Every spin and the full recomposition above miss them at any load, by 12 % at the least.
- *Why 2 %.* A hundred times the back-to-back figures' movement with the machine, and three times the most a paced session read over the record it shares (0.15 to 0.66 %: the two counter readings around each pause, and what the kernel does on the thread's account when it wakes on a busy machine); the smallest session, a click on empty space in the counter (9,815 instructions), read up to 0.5 % over. It is also the most the frames can drift from a record without a miss, however small the steps, since a record moves only when someone writes it. Rejected: 1 % (a paced session read up to two thirds of it over its record, and an update of macOS's allocator could cross the rest); 5 or 10 % (a pass over the 1,000 rows of forty instructions each is 1 % of a toggle); a tolerance one-sided (a frame that got lighter would leave its record loose by as much).
- *What a miss means.* Heavier: remove what the change added, or write the new count in the benchmark in the commit that explains it. Lighter: write the new count. The records are of arm64 code on macOS, so they are judged there; a virtual machine counts no instructions and judges none (the nightly's hosted runner), and a machine that must count them and whose reports lack them misses, so that a broken counter cannot pass for a machine without one.
- *What they do not see.* A regression that adds time without instructions: cache misses, or a slow path of the processor. The first spin tried here (a sum kept in memory, six instructions an iteration) ran at two speeds, 4.5 times apart, for the same instructions, by store forwarding. The processor-time targets see those, at their bounds. Cycles on performance cores would see them below the bounds, and are a follow-up.
- Cost: nothing at compile time or at run time; six constants to keep.

### R2. A loaded machine missed the cold first frame

The second whole run, beside other agents' builds (by `top`, 88 % of the cores busy when it started and 99 % when it ended; load average 34, then 10): 13 of the 14 targets as implemented met, and **first frame cold missed**, 58.0 ms (52.0 to 67.2 in all but ten of the twenty runs) against 50 ms, where a quiet machine gives 40.1 ms (39.9 to 40.5). Two causes. The forty runs that time the first frame were made one after the other at the end, in two seconds, so that one busy moment held them all, against the benchmark's own rule that sessions take turns. And the spread of the runs shows the machine only when its load comes and goes: under a load that lasts, every wall-clock run waits for cores, the runs agree, and they agree on the machine.

**D10. Wall-clock targets are missed only on a machine that was not busy, and the first frames take turns.** Two first frames without the cache and two with it follow each round of the sessions. The benchmark reads the processors' busy and idle time (`host_statistics`) and its children's processor time (`getrusage`) before and after the runs, and prints the share of the cores' time that other processes used; above a third, a wall-clock figure over its bound through the spread is undecided, "the machine was busy", not missed. The thread's processor time, the records and the exact targets are judged at any load. A third is under where the machine began to show in the cold first frame's bracketing runs: with others on 27 and 35 % of the cores they stayed under 45.2 ms, and with others on 41 and 54 % they reached 51.5 ms; the investigation's own classes put "loaded" at over 35 %. Under the rule a full recomposition's recomposition median, 2.06 ms against 1 ms on a machine at 54 %, was undecided where it would have been missed: the frame's processor time and its record missed in the same run. Rejected: the smallest run as the figure (it needs every run slowed to miss, which a lasting load does); judging the first frame on processor time (the cold start is on two threads, and an efficiency core lengthens processor time as it does the wall clock); filtering each run by the load during it (a second figure per run for little more).

### R3. A counter reading that failed was reported as zeros

`ThreadClock::now` ignored whether the kernel answered: a refused reading was a usage of zero, so a frame would have counted no processor time and no instructions, and the next one everything since the thread started. No such failure was seen; it is what a kernel that stops answering would give. A reading is now `None` when the system refuses it, and from the first one the report holds none of the thread's lines ("A reading the system refuses is no reading").

What the counters were checked against, on macOS 27.0 (M4 Pro):

- **The fallback agrees.** Around 65 to 105 ms of work the thread's processor clock and the kernel's counters differ by 2 to 10 µs, and the process's own accounting (`proc_pid_rusage`, one thread) by 0.003 % in instructions; a test now pins the first ("The fallback clock agrees with the kernel's counters").
- **The record of each kind of core.** A process at background priority, which macOS keeps on the efficiency cores, counted all of its time and instructions in the second record, at 1.0 to 1.2 GHz: the efficiency cores, as `hw.perflevel1.name` says.
- **A kernel that does not know the call.** An unknown kind returns "not supported" and a null symbol is checked: both fall back to the clock. In a sandbox that denies the system call (`sandbox-exec`, `deny syscall-unix` of number 186) `prism run --frame-stats` exits with status 0 and reports `frame cpu` and none of the three other lines.
- **Not verified.** An Intel Mac (by reading: one kind of core, the totals record, a timebase of one). Rosetta, which is not installed on the machine: a translated process is told a timebase of one nanosecond per tick while the kernel answers in its own ticks of 125/3 ns, so its times would have read 41 times too short; such a process now falls back to the clock (`sysctl.proc_translated`), by reading only. Linux: its branch was run on macOS with macOS's clock number, where it passes "The thread's counters follow its work"; the clock number 3 and the layout of `timespec` are Linux's by its headers, and nothing was built or run there.

### R4. The scheduling class

- **Only the app's thread.** A thread started by a user-interactive thread has the default class (a probe, and now "Only the app's thread gets the class"); the watch session, the watcher and the compiler run on threads the app's thread did not start. In a window, `ps -M` shows the program thread at priority 47 with the request and 31 without; the others are the window system's and its workers', at 47, 37 or 31 either way.
- **Once.** One call per `runApp`, given back when it returns; asking twice is accepted and changes nothing.
- **Idle.** The counter app in a window, ten seconds idle after four to settle, a debug build with the request and one without: 0.63 against 0.49 ms of processor time, four wake-ups by interrupt and none from idle in both, 12.0 against 12.7 mJ billed. An idle app uses no processor either way. Two windows were opened for it, fourteen seconds each, and closed.
- **Headless and tests.** The class is given back at the end of every app; `cargo test --workspace` passes with it.

### R5. What held

- **`paced_clicks` and the report's tests.** A hundred runs of the five timing-sensitive tests of the report (`paced_clicks`, "The same clicks run the same instructions", "Processor time of a counter's frames", "The lines of a report", "Frame statistics of a headless app") at a load average of 50 falling to 17: none failed.
- **Exact targets.** An allocation injected into every frame misses "frames that change nothing allocate nothing" with three runs, which miss no timed target: exact targets do not go through the spread (now pinned by "Exact targets hold in every run, whatever their number").
- **The paced bound.** On the quiet machine the paced toggle read 3.97 ms (3.88 to 4.38) and typing 4.90 ms (4.72 to 4.98) at the 99th percentile, 58 and 48 of 100 frames on an efficiency core: what the implementer expected of an idle machine (3.8 and 5 ms), under the 8 ms of the restated gate with a margin of 1.6 for typing.

### The whole benchmark at different loads

Five whole runs, ten runs of each session in each, with `PRISM_ASSERT_TIMING=1`. A figure is followed by the runs that bracket it (all but two of ten; all but ten of twenty for the first frame).

| Run | Benchmark and build | Machine | Verdicts | Paced toggle, typing (frame p99, bound 8 ms) | Toggle, typing back to back (processor time on performance cores, p99, bound 1 ms) | Cold first frame (bound 50 ms) |
|---|---|---|---|---|---|---|
| 1 | as implemented, `39727e5c` | load average 8.9 to 2.2; 83 to 88 % idle | 14 met | 3.97 ms (3.88 to 4.38), 4.90 ms (4.72 to 4.98); 58 and 48 of 100 frames on efficiency cores | 0.206 ms (0.201 to 0.220), 0.316 ms (0.301 to 0.579) | 40.1 ms (39.9 to 40.5) |
| 2 | with the records, `39727e5c` | load average 34 to 10; 12 % idle, then 1 % | 29 met, **1 missed** (the cold first frame: R2) | 4.86 ms (1.70 to 6.48), 5.01 ms (4.46 to 5.77) | 0.240 ms (0.204 to 0.324), 0.637 ms (0.332 to 0.786) | 58.0 ms (52.0 to 67.2) |
| 3 | as it is now, `39727e5c` | others on 27 % of the cores; load average 10 to 8.5 | 30 met | 1.44 ms (0.50 to 3.82), 1.73 ms (1.22 to 4.83) | 0.305 ms (0.244 to 0.334), 0.643 ms (0.542 to 0.702) | 44.3 ms (43.8 to 45.1) |
| 4 | as it is now, rebased on `1e97e5a0` | others on 47 %; load average 12 to 7.7 | 30 met | 3.08 ms (1.93 to 3.53), 3.29 ms (2.27 to 4.58) | 0.300 ms (0.274 to 0.378), 0.692 ms (0.619 to 0.755) | 44.4 ms (43.0 to 46.1) |
| 5 | the same, beside sixteen processes writing zeros as fast as they can | others on 99 %; load average 9 to 23 | 30 met | 2.01 ms (1.83 to 2.08), 2.26 ms (2.21 to 2.84) | 0.215 ms (0.201 to 0.251), 0.439 ms (0.307 to 0.544) | 42.6 ms (42.0 to 44.7) |

The instructions of the median frame over the five runs: the counter's click 74,817 to 74,874, the toggle 3,852,081 to 3,853,228, typing 6,681,233 to 6,681,364, the resize 17,558,075 to 17,558,954; paced, the toggle 3,857,680 to 3,858,364 and typing 6,692,363 to 6,707,332. The records hold on the rebased branch within 0.03 % (0.39 % for paced typing).

What the runs say. No verdict changed with the load except the one that R2 fixed, and no target was undecided without an injection. The timed figures themselves move with the machine by more than a regression would: typing's processor time on performance cores reads 0.32 ms on the quietest machine and 0.64 to 0.69 ms beside builds, and the paced frames 1.4 to 5.0 ms, lowest when other work keeps the performance cores awake. Run 5 shows that loads differ: sixteen busy processes of the default class took nothing from the runs, while the builds of run 2 slowed the cold start by 45 %. Why was not looked for; the builds use memory and caches as well as cores, which the sixteen do not, so the share of the cores that others use is a sign of such a load and not a measure of it.

### Not verified

A machine with nothing else running (other agents built throughout; the quietest run left them 12 % of the cores); the counters on an Intel Mac, under Rosetta and on Linux (R3); the nightly workflow, which has never run, and which on a hosted runner judges the allocations and the timed targets but no instructions; real mouse and keyboard input in a window, which needs a person.

## Follow-ups (one line each in `ROADMAP.md`)

- A target in instructions per frame for the 1,000 items, once the frames are lighter than four million.
- Lighter toggle frames: the dispatch of a press and release and the display list are 1.5 and 1.9 of its 3.85 million instructions.
- The frames' instructions on Linux (`perf_event_open`), and processor time on Windows.
- A window with real input measured against delivered events, by a person.
- From the review: the benchmark every night on the reference machine, since a hosted runner counts no instructions; the frames' cycles on performance cores, for regressions that add time without instructions; the counters on an Intel Mac, under Rosetta and on Linux.
