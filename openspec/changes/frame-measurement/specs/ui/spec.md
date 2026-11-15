# ui (delta of frame-measurement)

## MODIFIED Requirements

### Requirement: Frame Statistics Report
When a measured app returns from `runApp`, after its composition is dropped, it MUST print to stderr lines starting with `frame stats: `: first the counts of frames, input events, passes and reloads, and when the first frame was ready (its first composition and layout done) after `runApp` and after the run started; then, for `events`, `reload` (only after reloads), `recomposition`, `layout`, `display list` and `frame`, the median, 90th percentile, 99th percentile and maximum per frame in milliseconds, as `<stage> median <a> ms, p90 <b> ms, p99 <c> ms, max <d> ms`, or `<stage> none`. A percentile MUST be the nearest rank's, within 1 % of it, and exactly it when the frames near that rank measured the same; the maximum MUST be exact.

#### Scenario: The lines of a report
- **WHEN** a test of `run_cli_tests.rs` runs the counter screen headless with `--frame-stats` and ten rounds of `click "+"` and `frame`
- **THEN** stderr holds, in this order, lines starting with `frame stats: frames 10, `, `frame stats: events median `, `frame stats: recomposition median `, `frame stats: layout median `, `frame stats: display list median ` and `frame stats: frame median `, each stage line giving its median, `p90`, `p99` and `max` in that order and in increasing order; then the program thread's own lines that the platform gives, in their order; then `frame stats: allocations per frame median ` and `frame stats: live allocations after each frame from `; and no `reload` or `pauses` line

#### Scenario: Equal counts are reported exactly
- **WHEN** a Rust test of `prism-ui` records fifty frames of 3,953,012 instructions and one of 31,000,000 in a histogram, and then ten frames of 3,951,000 alternating with ten of 3,955,000 in another
- **THEN** the first's median and 90th percentile are 3,953,012 and its maximum 31,000,000, and the second's median is 3,953,000, the mean of the frames at that rank

### Requirement: Pausing an Event Script
An event script's `pause <milliseconds>` MUST sleep the program thread for that many milliseconds before the next command. A pause MUST count as waiting: its time MUST be part of no frame, and neither MUST what the thread used to sleep and wake. The report of a script that paused MUST hold, before its allocation lines, `frame stats: pauses <n>, <t> ms asleep`: how many pauses ran, and how long the thread slept in them in all, which is at least what they asked for. A script without a pause MUST have no such line.

#### Scenario: Paced clicks
- **WHEN** a test of `run_cli_tests.rs` runs the counter screen headless with `--frame-stats` and the script `click "+"`, `frame`, `pause 300`, `click "+"` and `frame`
- **THEN** the report's first line starts with `frame stats: frames 2, events 4, passes 3, `, the third line from its end is `frame stats: pauses 1, <t> ms asleep` with `<t>` at least 300, and its frame maximum is under 300 ms; and the same script without the pause reports no `pauses` line

#### Scenario: A pause without a duration
- **WHEN** `prism run --headless --events script main.prism` runs an app whose `script` holds `pause`
- **THEN** stderr is `Error: script:1: expected a number of milliseconds after 'pause'`, the exit status is 1, and the program does not run

## ADDED Requirements

### Requirement: The Report Gives the Program Thread's Processor Time
Where the platform has a clock per thread (macOS and Linux), the report MUST give, after its `frame` line, `frame stats: frame cpu median <a> ms, p90 <b> ms, p99 <c> ms, max <d> ms`: the processor time the program thread used, in user and kernel mode, from the end of the previous frame, or `runApp`'s start, to the end of each frame. It MUST NOT include the time the thread waited for a core. Elsewhere the line MUST be absent.

#### Scenario: Processor time of a counter's frames
- **WHEN** a test of `run_cli_tests.rs` runs the counter screen headless with `--frame-stats` and three rounds of `click "+"`, `frame` and `pause 100`, on macOS or Linux
- **THEN** the line after `frame stats: frame median ` starts with `frame stats: frame cpu median `, its median is above zero, and its maximum is under 100 ms: no frame's processor time holds a pause

#### Scenario: The thread's counters follow its work
- **WHEN** a Rust test of `prism-ui` reads the thread's counters around a loop of two million additions, and then around a sleep of 50 ms
- **THEN** where the platform counts instructions, the loop ran at least two million; where it has a clock per thread, the loop used processor time and the sleep less than 25 ms of it; and the time on efficiency cores is never more than the processor time

### Requirement: The Report Gives the Program Thread's Instructions
Where the platform counts them (macOS), the report MUST give, after the thread's processor time, `frame stats: frame instructions median <n>, p90 <n>, p99 <n>, max <n>`: the instructions the thread ran over each frame's span. They MUST NOT depend on the core the thread ran on, on its clock or on how long it waited. Elsewhere the line MUST be absent.

#### Scenario: The same clicks run the same instructions
- **WHEN** a test of `run_cli_tests.rs` runs the counter screen headless with `--frame-stats` twice with thirty rounds of `click "+"` and `frame`, and once with thirty rounds of `click "+"`, `frame` and `pause 20`, on a platform that counts instructions
- **THEN** the medians of the two first reports' `frame instructions` lines differ by at most a fiftieth, and the third's from the first's by at most a tenth; on a platform that does not count them, no report has the line

### Requirement: The Report Tells Efficiency Cores Apart
On a machine with performance and efficiency cores, where the platform says which the thread ran on (macOS), the report MUST give, after `frame cpu`, `frame stats: frame cpu on performance cores median <a> ms, p90 <b> ms, p99 <c> ms, max <d> ms`, the processor time of the frames that spent none of it on an efficiency core, and, after the instructions, `frame stats: frames on efficiency cores <k> of <n>`, the frames that spent some there. Elsewhere the lines MUST be absent.

#### Scenario: The thread's counters in a report
- **WHEN** a Rust test of `prism-ui` ends three frames of a thread whose counters it gives: 0.25 ms and 4,000,000 instructions; 2.9 ms, 2 ms of it on an efficiency core, and 4,100,100 instructions; and 0.3 ms and 4,001,000 instructions of which 0.05 ms and 1,000 instructions were excluded; with two pauses of 100 ms and 100.25 ms
- **THEN** the report holds, after its `frame` line, `frame stats: frame cpu median 0.250 ms, p90 2.900 ms, p99 2.900 ms, max 2.900 ms`, `frame stats: frame cpu on performance cores median 0.250 ms, p90 0.250 ms, p99 0.250 ms, max 0.250 ms`, `frame stats: frame instructions median 4000000, p90 4100100, p99 4100100, max 4100100` and `frame stats: frames on efficiency cores 1 of 3`, then the window's lines, then `frame stats: pauses 2, 200.250 ms asleep`, then the allocation lines; and a report of a platform that counts nothing has none of the four

### Requirement: Counters That Cannot Be Read Are Not Reported
A reading of the program thread's counters that the system refuses MUST NOT be reported as a measurement: from that reading on, the report MUST hold none of the thread's own lines, and the run MUST go on and report everything else. Where macOS does not give the kernel's per-thread counters (a kernel without the entry, a virtual machine whose counters read zero, a sandbox that refuses the call, or an x86-64 process that Rosetta translates), the report MUST give the processor time from the thread's processor clock, and none of `frame cpu on performance cores`, `frame instructions` and `frames on efficiency cores`. Where both sources exist they MUST agree.

#### Scenario: A reading the system refuses is no reading
- **WHEN** a Rust test of `prism-ui` ends one frame with the counters it gives, then, with a clock whose readings are refused, excludes a stretch and ends two frames that took 0.4 and 0.5 ms, the first after two allocations
- **THEN** the report holds three frames, `frame stats: frame median 0.400 ms, p90 0.500 ms, p99 0.500 ms, max 0.500 ms` and the allocation lines, and no line of the thread's counters; and a refused reading of the clock itself is none, not a usage of zeros

#### Scenario: The fallback clock agrees with the kernel's counters
- **WHEN** a Rust test of `prism-ui` on a Mac that gives the kernel's counters reads them and the thread's processor clock around a loop of twenty million steps
- **THEN** the two processor times differ by at most a hundredth of the stretch and 20 µs

### Requirement: The Thread's Counters Leave Out What Is Not Measured
What the statistics do not measure (dumps, edits, waits for reloads, pauses, and finding the node a script's target names) MUST be taken out of the thread's processor time, instructions and efficiency-core time as it is out of the frame's time. Reading the counters MUST allocate nothing, and without frame statistics the frame loop MUST NOT read them.

#### Scenario: A pause's wake-up is in no frame
- **WHEN** the test of "Processor time of a counter's frames" and the Rust test of "The thread's counters in a report" run
- **THEN** the first finds no frame with 100 ms of processor time, and the second's third frame reads 0.250 ms and 4,000,000 instructions, what it used less what was excluded
