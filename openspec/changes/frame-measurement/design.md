# Design: frame-measurement

## Context

See `proposal.md` for the motivation. What the code did:

- **A frame's time is busy time** (`crates/prism-ui/src/statistics.rs`, `app.rs`): the wall-clock time of the frame loop's iterations between two presents, without the waits for events and without what is not measured (dumps, edits, waits for reloads, pauses, finding a script target). `--frame-stats` printed each stage's median, 99th percentile and maximum from fixed histograms.
- **The benchmark** (`crates/prism-cli/tests/app_frame_timing.rs`) ran each session five times and took the median of the runs' medians and the largest of their 99th percentiles. A run of 100 frames holds the first composition, so its 99th percentile is its slowest other frame, and the largest of five is the slowest of 495.
- **The paced sessions** sleep 100 ms after each frame (`pause 100`, D15 of `strong-skipping`). Finding F4 of the Milestone 2 review explained their slowness by the core clocking down while the thread sleeps, and found that the user-interactive class changed nothing.
- **`paced_clicks`** compared the fastest of five runs of a process with a `pause 50` against the fastest of five without: two noisy minima, 50 ms apart by construction, so a busy machine could put them 49.4 ms apart.

Reference machine: the user's Mac mini, an M4 Pro with ten performance cores in two clusters and four efficiency cores, macOS 27.0.1. Every figure below is of a release build, headless unless it says otherwise, on 2026-11-15, with other agents building on the machine most of the time; the machine's state is given with each.

## What the paced figure measured

Method. A temporary build (not committed) read the kernel's per-thread counters (`thread_selfcounts`: instructions, cycles and processor time, each split between performance and efficiency cores) at the bounds of every frame and stage, the process's page faults and context switches, and the core number, and wrote a row per frame. A harness ran configurations in turn, in short runs of 40 paced toggles of `large.prism`, and recorded with each run the share of the machine's processor time that was in use meanwhile (all cores, from `host_processor_info`), so that the runs could be sorted by the machine's state afterwards. 113 back-to-back runs and 113 to 115 paced runs of each of four configurations were kept; the windows were measured with the same counters through `app_windows`'s 1,000-item scenario (20 toggles at least 100 ms apart, both threads).

What a paced toggle is, against a back-to-back one (the same script without its pauses):

| | Back to back | Paced, on a performance core | Paced, on an efficiency core, machine idle | The same, machine loaded |
|---|---|---|---|---|
| Instructions | 3.953 million | 3.985 million | 3.985 million | 3.985 million |
| Cycles | 0.79 million | 1.44 to 1.56 million | 3.7 to 4.9 million | 4.4 million |
| Clock (cycles per second of processor time) | 3.3 to 3.9 GHz | 3.9 GHz (a tenth of the frames under 2.6) | 1.02 to 1.35 GHz | 2.59 GHz |
| Frame | 0.25 ms | 0.37 to 0.40 ms, p99 0.5 to 0.9 | 2.9 ms, p99 3.9 to 4.4 | 1.7 ms, p99 2.2 to 2.9 |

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
- **Cold caches: supported, a factor of 1.8.** On a performance core at full clock a paced frame takes 1.44 to 1.56 million cycles for the instructions that take 0.79 million back to back. The same factor shows after a pause of 20 ms, and after 100 ms spent spinning without sleeping (1.21 to 1.37 million cycles), so it comes with the time between frames, not with sleeping. Not tested: what evicts (the performance cores of a cluster share their second-level cache, and anything else that runs there for 100 ms would do it). Typing is hit harder: its recomposition takes 3.2 times the cycles.
- **Timer wake-up latency: not in the frame.** `pause 100` sleeps 5 to 7 ms too long in the median and 10 ms at the 90th percentile, whatever the class; the pause is not measured, and inside a frame the thread was off a core for under 0.02 ms at the 99th percentile on an idle machine.
- **Page faults and the allocator: not supported.** No frame took a page fault, and every toggle frame makes the same 4 allocations.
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

Back to back is the frame's work: the cores are awake, the caches hold what the last frame touched, and the figure moves when the program changes. It is also what sustained input meets: a drag or a scroll sends an event every 8 to 16 ms, and at 20 ms apart 98 % of the frames still ran on a performance core. Its target is on the program thread's processor time (D2), which a wait for a core does not lengthen: with a load average of 34 to 42, ten runs of 300 back-to-back toggles gave a frame time of 10.6 ms at the 99th percentile (0.23 to 33 ms from run to run) where the processor time was 1.1 ms (0.23 to 1.8 ms). And it is taken over the frames that ran on performance cores: on such a machine 12 of the 300 frames ran on an efficiency core in the median run, at five times the processor time, and they were what was left in that 1.1 ms.

Paced is what an isolated input meets, and on this machine that is one of three states that the benchmark does not choose. It stays in the benchmark, printed with the frames that ran on an efficiency core so that a reader sees which state the run met, and its target is looser (D6).

Rejected: keeping only the paced sessions (their figure is the machine's); dropping them (an isolated click is what people do most, and the efficiency cluster is where it runs); a warm-up before each paced frame, or a spinning thread beside the benchmark, to hold a performance core awake (it measures a machine no user has); the processor time of paced frames as the gate (an efficiency core lengthens processor time exactly as it lengthens the frame: 3.75 against 3.81 ms at the 99th percentile).

### D2. The program thread's own counters

`crates/prism-ui/src/thread_clock.rs` reads what the program thread used: processor time, the part of it on efficiency cores, and instructions. The report gains `frame cpu`, `frame cpu on performance cores` (the processor time of the frames that spent none on an efficiency core), `frame instructions` and `frames on efficiency cores <k> of <n>`, each only where the platform counts it.

- **Instructions are the stable figure.** Thirty runs of one script on a machine with a load average of 20 gave medians within 0.03 % of one another (debug) and 0.05 % (release); 113 back-to-back runs of the toggle, at every load, 3.952 to 3.954 million. A change that makes a frame heavier shows there whatever the machine does. They are printed, and not a target yet: a bound in instructions needs a model of the slowest core (about one instruction per cycle at 1 GHz, so 4 million instructions are 4 ms), which this change does not assert.
- **Where they are read.** At the end of each frame, and around each stretch that is not measured, whose use is taken out. Not at every bound of busy time: a thread that waits uses no processor, so the span from one frame's end to the next, less what is not measured, is the frame's own use, and one system call a frame is enough. The frame loop's own bookkeeping is in it (about 1 µs: a counter click reads 0.003 ms of frame time and 0.004 ms of processor time).
- **macOS.** One call of `thread_selfcounts` gives all three. It is not in the SDK's headers, so it is found by name (`dlsym`) when the statistics are made, and a kernel without it, or whose counters read zero (a virtual machine), falls back to the thread's processor clock (`clock_gettime_nsec_np`), which gives the first line only. The efficiency cores are told apart only when `hw.nperflevels` is 2 and the second level is named `Efficiency`.
- **Linux**: `clock_gettime(CLOCK_THREAD_CPUTIME_ID)`, the first line. **Elsewhere**: no line.
- **Cost.** Nothing without `--frame-stats`. With it, one system call per frame and two per stretch that is not measured. Each such stretch leaves about 4,000 instructions in its frame (the two calls' own halves): a pause adds 2 to 6 % to a counter click's 75,000 instructions, and 0.1 % to a toggle of the 1,000 items. The toggle reads 3.852 million instructions with one call a frame, where the investigation's build, which read counters at every stage, read 3.953 million.

Rejected: `proc_pid_rusage`, which is in the headers but counts the whole process, so a window's raster on the main thread would be in the program thread's frames; reading the counters at every bound of busy time (fourteen calls for a toggle frame, a third of a counter click's time); cycles in the report (they separate cold caches from a slow clock, which the investigation needed and a reader of a report does not).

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

Under 8 ms of frame time at the 99th percentile, instead of 4. An isolated input is what the paced sessions model, and it needs to reach the screen in a refresh, not to keep a rate: nothing is moving when it arrives. One refresh of a 120 Hz display is 8.3 ms. Sustained input, where a late frame is a dropped one, is the back-to-back target, far below: 1 ms of processor time, where the toggle takes 0.27 ms and typing 0.35 ms.

Why not keep 4 ms. On an idle machine the toggle's figure is 3.8 ms because four frames in five run on an efficiency core at 1 GHz, and typing, which runs 1.7 times the instructions, is over it. A target at the edge of what the machine's idle state gives is undecided on idle nights and met on busy ones, and says nothing of the program either way. The honest reading of 4 ms on an idle Mac is a budget of instructions (about four million), and the way to it is lighter frames, which the instructions line now tracks.

This loosens a number of gate 3 as the benchmark reads it; the proposed wording is below, for the owner.

### D7. What stays as it was

The frame's time stays busy wall-clock time; the first frame stays in the percentiles (a run's maximum is its first composition); the window's `raster` and `input to present` lines only gain their 90th percentile; `app_windows` keeps its own 16 ms target for input to present, which a person's run checks.

## Proposed wording of gate 3, first and third lines

> - 1,000-item list, release build on the reference machine, headless; each figure is the median over ten runs of the run's 99th percentile:
>   - sustained input (frames one after the other): toggle and typing frames use at most 1 ms of the UI thread's processor time on performance cores;
>   - isolated input (100 ms after the last one, when macOS may run the frame on an efficiency core at its lowest clock): toggle and typing frames take at most 8 ms, one refresh at 120 Hz.
> - Frames that change nothing allocate nothing, in every run; live allocations stay equal over repeated inputs; an idle app uses no CPU.

The second line (the 10,000-item lazy list at 120 Hz in a real window) needs the same care when it is built: on an idle machine a window's toggle takes 7.8 ms from input to present in the median today, most of it on efficiency cores.

## Risks / Trade-offs

- **A private kernel entry.** `thread_selfcounts` may change. It is looked up at run time and checked once; without it the report loses two lines and the benchmark their printing, and no target depends on them.
- **Undecided is not a failure.** A target that sits on its bound stays undecided for as long as it sits there. The benchmark prints it in capitals; the gate audit of phase 6 should require "met".
- **The 8 ms bound hides a typing frame of 5 or 6 ms on an idle machine.** It is printed with its spread and the frames on efficiency cores, and the instructions say what it costs.
- **Hosted runners.** A virtual machine has no instruction counter, and its cores are not the reference machine's: the nightly's absolute bounds are still a number to compare, as before.

## Results

Filled in by task 3.2.

## Follow-ups (one line each in `ROADMAP.md`)

- A target in instructions per frame for the 1,000 items, once the frames are lighter than four million.
- Lighter toggle frames: the dispatch of a press and release and the display list are 1.5 and 1.9 of its 3.85 million instructions.
- The frames' instructions on Linux (`perf_event_open`), and processor time on Windows.
- A window with real input measured against delivered events, by a person.
