# Example Apps Specification

## Purpose
The reference reactive apps under `examples/` show what Milestone 2 does: a counter, a todo list and a tour of the toolkit, written as Compose code. This capability states what each app must do, the sessions that verify them under the allocation check, how they keep their state across hot reloads, and the frame, allocation and startup targets they must meet.

## Requirements

### Requirement: Every Example Checks, Is Formatted and Runs
Every `.prism` file under `examples/` MUST pass `prism check` with no diagnostic and be formatted as `prism fmt` would format it. The UI entries `examples/apps/counter/main.prism`, `examples/apps/todo/main.prism`, `examples/apps/todo/large.prism` and `examples/demo/ui/ui.prism` MUST each run under `prism run --check-allocations --headless` with status 0 and nothing on stderr. No example MUST be exempt from these rules.

#### Scenario: Checking and formatting the examples
- **WHEN** `prism check` runs on each `.prism` file under `examples/`, and `prism fmt --check examples/` runs
- **THEN** no diagnostic is reported and no file is listed

#### Scenario: Running the UI entries headless
- **WHEN** `prism run --check-allocations --headless <entry>` runs on each of the four UI entries, without an event script
- **THEN** each composes, lays out and returns, and exits with status 0 with nothing on stderr

### Requirement: The Apps Are Packages Under examples/apps
Each app MUST be a directory `examples/apps/<name>/` whose files declare `package apps.<name>`, with its entry in `main.prism`. The counter MUST be one file. The todo app MUST keep its data and operations, its composables and its entries in separate files, so that its composables reach its model through an import and declarations with explicit types.

#### Scenario: The todo app's files
- **WHEN** `prism check examples/apps/todo` runs
- **THEN** it checks `model.prism`, `screen.prism`, `main.prism` and `large.prism`, all declaring `package apps.todo`, with no diagnostic

### Requirement: A Session Is an Event Script Beside Its App
A session MUST be an event script `<name>.events` in a `sessions` directory beside an app's files, whose leading comment lines name its entry (`# entry: <path>`, relative to the script) and optionally its window size (`# headless: <width>x<height>`). Its name MUST be the slug of a scenario of this specification.

#### Scenario: A session named after no scenario
- **WHEN** a session is renamed to a name that is no scenario of this specification
- **THEN** `example_app_sessions` fails, naming the session

### Requirement: Sessions Pass Under the Allocation Check
Run headless under `--check-allocations`, and under `--watch` when it holds `edit` commands, every session MUST exit with status 0 and print exactly the stdout and stderr recorded beside it.

#### Scenario: Running every session
- **WHEN** `cargo test -p prism-cli --test fixture_tests example_app_sessions` runs
- **THEN** every session under `examples/` passes, and the test fails for a session whose name is no scenario of this specification or for a scenario naming a session that does not exist

### Requirement: The Counter Counts Clicks
The counter app MUST show a button whose label is `Count: <n>`, starting at 0, and add one to `n` on each click, through its remembered `CounterModel`'s `inc`. It MUST show a `Reset` button that sets `n` to 0 through `reset` and is disabled while `n` is 0.

#### Scenario: Counting to three
- **WHEN** the session `counting-to-three` runs the counter with `click "Count: 0"`, `click "Count: 1"`, `click "Count: 2"` and `dump`
- **THEN** the dump holds a text node reading `Count: 3` inside a button, and a `Reset` button that is not disabled

#### Scenario: Resetting the count
- **WHEN** the session `resetting-the-count` runs the counter with `click "Reset"`, `click "Count: 0"`, `click "Count: 1"`, `click "Reset"` and `dump`
- **THEN** the first click changes nothing, and the dump reads `Count: 0` with the `Reset` button disabled

### Requirement: The Todo App Adds Items From Its Text Field
The todo app MUST keep its items in a remembered `TodoList`: a state list of shared `Todo`s (`SnapshotStateList<Rc<Todo>>`) and the next identifier, a plain `var` field, changed only by `add` and `remove`; each `Todo`'s `toggle` changes its own `MutableState<Bool>`. Clicking `Add` MUST append an item, not done, titled with the text field's value, and clear the field; with an empty field it MUST add nothing. Below the items, the app MUST show `<n> left`, the number of items not done.

#### Scenario: Adding, toggling and removing
- **WHEN** the session `adding-toggling-and-removing` adds `Milk`, `Eggs` and `Bread` by `click textfield`, `type` and `click "Add"`, then runs `click checkbox 2`, `click "Remove" 1` and `dump`
- **THEN** the dump shows two rows, `Eggs` checked and `Bread` not, an empty text field and `1 left`, and the session passes the allocation check

#### Scenario: An empty title is not added
- **WHEN** the session `an-empty-title-is-not-added` runs `click "Add"` and `dump` on the empty app
- **THEN** the dump shows no row and `0 left`

### Requirement: Rows Toggle and Remove Their Item
Each item MUST be shown in a row of a `Checkbox` showing whether it is done, its title and a `Remove` button. The checkbox MUST write only the item's own done state, through the item's own `toggle` (`onCheckedChange = { todo.toggle() }`), and `Remove` MUST remove the item, keeping the others in order. A row MUST be `TodoRow(todo, onRemove)`, given its shared item and a function-reference callback that the screen makes and the row forwards to its `Remove` button from inside its row's content.

#### Scenario: Toggling an item back
- **WHEN** the session `toggling-an-item-back` adds `Milk`, runs `click checkbox 1`, `dump`, `click checkbox 1` and `dump`
- **THEN** the first dump shows the checkbox checked and `0 left`, and the second shows it unchecked and `1 left`

#### Scenario: Removing a row after the screen recomposed
- **WHEN** the session `removing-a-row-after-the-screen-recomposed` adds `Milk`, `Eggs` and `Bread`, runs `click textfield` and `type "x"`, which recomposes the screen while every row skips, then `click "Remove" 2` and `dump`
- **THEN** the dump shows the rows `Milk` and `Bread`, the text field reading `x` and `2 left`, and the session passes the allocation check

### Requirement: Filtering Items
The todo app MUST show the buttons `All`, `Active` and `Done`, the selected one disabled. `All` MUST show every item, `Active` the items not done and `Done` the done items, in their order, without changing the items. The buttons MUST be `FilterRow(selected, onSelect)`, which makes them in one loop over the filters, each button's handler calling the one function-reference callback `onSelect` the row was given.

#### Scenario: Filtering by state
- **WHEN** the session `filtering-by-state` adds `Milk`, `Eggs` and `Bread`, checks `Eggs`, and runs `click "Active"`, `dump`, `click "Done"`, `dump`, `click "All"` and `dump`
- **THEN** the dumps show `Milk` and `Bread`, then `Eggs` only, then all three, each time with the selected filter's button disabled

#### Scenario: Filtering after the screen recomposed
- **WHEN** the session `filtering-after-the-screen-recomposed` adds `Milk` and `Eggs`, checks `Eggs`, runs `click textfield` and `type "x"`, which recomposes the screen while the filter row skips, then `click "Done"` and `dump`
- **THEN** the dump shows the row `Eggs` alone, the `Done` button disabled and the text field reading `x`, and the session passes the allocation check

### Requirement: Rows Are Keyed by Their Item
Each row MUST be composed in `key(todo.id)`, so that removing or filtering out an item keeps the other rows' groups, nodes and state.

#### Scenario: Removing the first row keeps the others' nodes
- **WHEN** the session `removing-the-first-row-keeps-the-others-nodes` adds `Milk`, `Eggs` and `Bread`, runs `dump`, `click "Remove" 1` and `dump`
- **THEN** in the second dump, the rows of `Eggs` and `Bread` and their checkbox, text and button nodes have the numbers they had in the first

### Requirement: The Examples Hoist Their State
Every composable under `examples/` MUST take values (`T`, `&T`, or model objects that hold their own states) and function-reference callbacks, never a `State` or a `MutableState`, as Compose hoists state. The todo app's screen MUST be `TodoScreen(list)`, given the remembered `TodoList`, whose items are a state list of shared items (`SnapshotStateList<Rc<Todo>>`), with the draft and the selected filter remembered in the screen; the count of items left MUST be `LeftCount(list)`.

#### Scenario: The examples' composables take no state
- **WHEN** the tests parse every `compose fun` declared in a `.prism` file under `examples/` or in a session's reload copy of one (`<name>.prism.v<n>`), whatever its visibility
- **THEN** no parameter, receiver or context type of any of them names `State` or `MutableState`

### Requirement: The Examples Keep Their State in Model Objects
The examples' state MUST live in model objects with methods, as Kotlin code would write them: the counter's `CounterModel` (`count`, `inc`, `reset`), the todo app's `Todo` (`toggle`), a class holding its `done` state as todo.kt's `TodoItem` does, and `TodoList` (`add`, `remove`), each remembered by the composable that owns it and constructed with field and property defaults (`remember { CounterModel() }`, `remember { TodoList() }`). Callbacks MUST call the methods of the objects they were given (`{ counter.inc() }`, `{ todo.toggle() }`).

#### Scenario: The examples' models
- **WHEN** the tests read `examples/apps/counter/main.prism` and `examples/apps/todo/model.prism`
- **THEN** they declare `CounterModel` with a `count` field defaulting to `mutableStateOf(0)` and the extensions `inc` and `reset`, `Todo` a class whose `done` property is initialized to `mutableStateOf(initialDone)`, and `toggle`, and `TodoList` with an `items` field defaulting to `mutableStateListOf()` and `add` and `remove`

### Requirement: The Toolkit Tour
`examples/demo/ui/ui.prism` MUST be a runnable app that composes every composable of `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3`, uses every modifier, shape, arrangement and alignment kind at least once, and declares and composes a layout of its own over `Layout`.

#### Scenario: Touring the toolkit
- **WHEN** the session `touring-the-toolkit` runs the tour with `dump` and `dump draw`
- **THEN** the tree dump holds at least one node of each kind (`column`, `row`, `box`, `text`, `spacer`, `textfield`, `layout`), a `clickable(Button)` and a `toggleable(Checkbox ...)` element, and the display list holds rectangles, rounded rectangles, borders and text

### Requirement: A Thousand Items Run Cleanly
`examples/apps/todo/large.prism` MUST compose the todo app's screen over 1,000 sample items in an 800 × 600 window, and free everything when it ends.

#### Scenario: A thousand items start and end cleanly
- **WHEN** the session `a-thousand-items-start-and-end-cleanly` runs `large.prism` with `click checkbox 2`, `frame`, `click checkbox 2` and `frame`
- **THEN** stdout and stderr are empty, and the exit status is 0 under the allocation check

### Requirement: Hot Reload Keeps the Apps' State
Under `prism run --watch`, an edit of an app's composable that keeps the types of its remembered values MUST keep every remembered value, state, item, checked state, text field value and focus, and the next frame MUST show the new code.

#### Scenario: Relabelling keeps the count
- **WHEN** the session `relabelling-keeps-the-count` clicks the counter three times, edits `main.prism` so that the label reads `Clicks: ${count.value}`, then runs `dump`, `click "Clicks: 3"` and `dump`
- **THEN** the first dump reads `Clicks: 3` and the second `Clicks: 4`, and stderr holds `reload: applied apps/counter/main.prism`

#### Scenario: Editing the row layout keeps the list
- **WHEN** the session `editing-the-row-layout-keeps-the-list` adds three items, checks the second, types `Jam` into the field without adding it, edits `screen.prism` so that a row shows its title before its checkbox, with a vertical padding of 4 and done titles in grey, and then runs `dump`, `type "s"`, `click "Add"` and `dump`
- **THEN** the first dump shows the three items in the new layout, the second checked, and the field focused with `Jam`, every node keeping its number, and the second dump shows a fourth item `Jams`

### Requirement: Apps Free What They Drop in the Same Frame
An app MUST free every value it drops during the frame that drops it. Over repeated clicks of the counter or toggles of a todo item, the live allocations after each frame MUST stay equal.

#### Scenario: Repeated clicks keep the live allocations constant
- **WHEN** a test of `run_cli_tests.rs` runs the counter headless with `--frame-stats` and ten rounds of `click button 1` and `frame`
- **THEN** stderr holds `frame stats: live allocations after each frame from <n> to <n>`, the same number twice

### Requirement: Frames That Change Nothing Allocate Nothing
A frame whose events invalidate no scope and change no node MUST allocate nothing.

#### Scenario: Clicking empty space
- **WHEN** a test of `run_cli_tests.rs` runs the counter headless with `--frame-stats`, a first `frame`, and then ten rounds of a click on a position no node covers and `frame`
- **THEN** stderr holds `frame stats: allocations per frame median 0` and `none in 10 of 11 frames`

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
The benchmark MUST report when the todo app's first frame is ready after `prism run` starts, headless on a release build, without the build cache and with a warm one. It SHOULD be under 25 ms and under 20 ms.

#### Scenario: Timing the first frame
- **WHEN** the same benchmark runs `prism run --frame-stats --headless examples/apps/todo/main.prism` twenty times without the cache and twenty times with it, two of each after every round of the sessions
- **THEN** it reports the median `first frame ready ... after start` of each with its smallest and largest run, and, with `PRISM_ASSERT_TIMING=1`, fails if either misses its target, judged through the twenty runs' spread as the wall-clock figures are

### Requirement: Rows Rerun Only for Their Own Item
Over the 1,000 items of `large.prism`, toggling an item MUST rerun only that item's row and the count of items left, typing into the text field MUST rerun the screen and skip every row, and adding an item MUST run only the new item's row, the others keeping their shared items and skipping, as `dump recompositions` shows.

#### Scenario: Toggling one of a thousand items recomposes its row
- **WHEN** the session `toggling-one-of-a-thousand-items-recomposes-its-row` runs `large.prism` with `dump recompositions`, `click checkbox 2` and `dump recompositions`
- **THEN** the second section lists `ran 1 skipped 0` for `TodoRow` and for `LeftCount`, and no other composable, and the session passes the allocation check

#### Scenario: Typing into the field of a thousand items skips every row
- **WHEN** the session `typing-into-the-field-of-a-thousand-items-skips-every-row` runs `large.prism` with `click textfield`, `dump recompositions`, `type "a"` and `dump recompositions`
- **THEN** the second section lists `ran 1 skipped 0` for `TodoScreen` and `ran 0 skipped 1000` for `TodoRow`, and no other composable that ran

#### Scenario: Adding an item to a thousand runs only its row
- **WHEN** the session `adding-an-item-to-a-thousand-runs-only-its-row` runs `large.prism` with `click textfield`, `type "x"`, `dump recompositions`, `click "Add"`, `dump recompositions`, `click textfield`, `type "y"` and `dump recompositions`
- **THEN** the second section lists `ran 1 skipped 1000` for `TodoRow`, and the third `ran 0 skipped 1001`

### Requirement: Cold Starts Are Bounded in Instructions
An ignored benchmark MUST run, on a release build without the build cache (`PRISM_CACHE=off`), `prism run --timings --headless` with `PRISM_INSTRUCTION_STATS=1` five times on each of: the todo app; the todo app whose `main` first builds a `mutableListOf`, a `mutableMapOf` and a `mutableSetOf`; and a file whose `main` prints one string. It MUST report the fewest instructions to `main` of each, and with `PRISM_ASSERT_TIMING=1` fail above 207 M, 250 M and 45 M.

#### Scenario: Timing the cold starts
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test cold_start_timing -- --ignored --nocapture` runs
- **THEN** it prints the three programs' fewest instructions to `main` with their time to `main`, and the todo app's warm start from a build cache of its own that one run filled, not bounded, and fails naming each program over its bound, whatever the machine's load
