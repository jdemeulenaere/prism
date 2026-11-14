# Stage 0 Spikes: Cycles and Skipping

**Study of 2026-11-14 for [`../memory-model.md`](../memory-model.md).** Two experiments on today's compiler, for risks 1 and 4 of the [migration study](migration.md). Today's `Rc<T>` is a non-atomic counted share whose cycles `--check-allocations` reports, so `Rc<struct>` stands for the target's objects. The programs and their sessions are in [`stage0-samples/`](stage0-samples); `run.sh cycles|skipping|frames` there reruns them.

How to read it: every run is headless, on the reference machine (M4 Pro, 14 cores), at commit `7447abeb`, with the release binary built on 2026-10-22 from the tree's last compiler and library change. (At 19:50 another agent's build replaced that binary with one holding its uncommitted pool allocator; later runs used the identical older file in `target/release/deps`.) Counts of allocations, recompositions and leaks are exact. Times are weaker: other agents ran test suites on every core (load averages up to 74), so a paced run started only once the machine had been 85% idle for three seconds, and counts only if it was still 80% idle afterwards.

## Verdict in brief

1. **Cycles.** None of the three ordinary programs leaks, and the two cycles in the six study programs go through libraries that can break them from a lifecycle call. But three idioms Kotlin developers write without thinking (a lambda stored in the object it captures, the same lambda in a state, a parent link) leak one model per visit of a screen, unmarked. A leak report is enough for the migration and the reference apps; the first release needs the collector, as planned.
2. **Skipping.** Closures compared by their captures and objects compared by identity keep today's skipping exactly: the same recomposition counts in all four sessions. With no count removed, owning shares adds 5% to a typing pass. What does not carry over is allocation: today a closure that owns shares in more than one word is allocated every time it is written, taking the typing frame from 4 allocations to 1,005. The target must build such environments in the frame and allocate them only when stored.

## 1. Cycles in practice

### Method

Each program in `cycles/` is written as a Kotlin developer would write it if every class were shared: a model class is an `Rc<struct>`, and closures take shares (today's compiler does that by itself for a closure stored in a field, a list or a state). A shell opens and closes the screen, which remembers its view-model as `viewModel { }` scopes one. Each session opens, uses and closes the screen twice under `--check-allocations`.

Today's report gives only a count and a size, so each model type has a destructor that prints: the objects that never print are the leaked ones.

### Results

"Per visit" is what one open, use and close leaves behind.

| Program | Leak per visit | The cycle | Would a Kotlin developer see it coming? |
|---|---|---|---|
| `todo`, `settings` (user-code study): twelve callbacks capture a view-model | none | | |
| `chat` (study), entered as `viewModel { }` does: a coroutine started in `init` | none | view-model → scope → job → lambda → view-model, broken when the store cancels the scope | |
| `chat` with a scope nobody cancels | 10 allocations, 461 bytes; a tick after closing still delivers a message | the same | Yes: on the JVM the coroutine keeps running too |
| `callbacks`: callbacks and an action list stored in the view-model | 8 allocations, 349 bytes: the view-model and all it holds | view-model → lambda → view-model, also through the list | No |
| `tree`: replies that know their parent | 9 allocations, 469 bytes: every comment of a thread that has a reply | comment → replies → comment → parent | No |
| `state_callback`: the UI state is `Error(message, onRetry = { refresh() })` | 4 allocations, 144 bytes if the screen closes while the error shows; none after a retry | view-model → state → error → lambda → view-model | No, and it leaks only on some runs |
| `navigation`: destinations capture the controller that holds the graph | 5 allocations, 232 bytes | controller → graph → destination → lambda → controller | No, but the cycle is the library's |
| `navigation`, the host emptying its graph when it leaves the composition | none, same app code | | |
| `listener`: a view-model listens to an app-wide bus | 7 allocations, 255 bytes; the closed screen's view-model still receives events | bus → listener → lambda → view-model → bus, garbage only once the app drops the bus | Yes: Kotlin's own leak |
| `listener` with `onCleared` removing the listener | none | | |

### What today's Prism could not express

- **Coroutines.** A job is a closure that a dispatcher resumes; the shell's `Tick` button is time passing. A store with a library destructor stands for `ViewModelStore`: cleared when its destination goes, it cancels its models' scopes.
- **Interfaces.** No `ViewModel` base class, so `onCleared` is a callback the store runs.
- **Initializers that name `this`.** A stored callback is a `var` field assigned by a constructor function.
- **Function values as plain values.** One in a `var` field cannot be given to a composable (`E4037`). One held in a state must be an `Rc<() -> Unit>`: called in place, it replaces the state under the state's guard (`field accessed while borrowed`).

None of this changes what points at what.

### Findings

1. **Ordinary screens do not form cycles of their own.** In `todo`, `settings` and `chat`, fourteen lambdas capture a view-model. The composition holds them all, and no model points back at it, so closing the screen frees everything.
2. **Libraries make cycles for the app, and can break them without `weak`.** The coroutine scope and the navigation graph are the only cycles in the six programs of the user-code study. Counting frees both when the library drops what it holds at a lifecycle call, with app code unchanged. The rule for every library object that stores app lambdas: release them at the lifecycle call, never from the destructor of an object inside the cycle.
3. **Three idioms leak silently:** a lambda stored in the object it captures, the same lambda inside a state, and a parent link. None is in the six study programs, but all are everyday Kotlin: MVI states with callbacks, callbacks stored to stay stable, trees that walk upwards. Each leaks a model per visit.
4. **Two leaks are Kotlin's own** (the listener, the scope nobody cancels): reachable objects that still run, which no collector frees.
5. **Today's report cannot locate a cycle.** Stage 1's must name the types and should print one path around each cycle.

### Conclusion

Cycles made by app code are absent from simple screens and near certain in an app of some size, because the idioms that make them are common and unmarked. A leak report is enough for the migration and the reference apps, which have none, and is the right answer to the leaks that are Kotlin's own. It is not enough for a release: the only fixes for finding 3 are `WeakReference` or another architecture, the memory lesson gate 1 exists to avoid, in programs that are correct Kotlin. So the collector is needed by the first release and not before, as decided: the tracer and its report with stage 1, the collector before gate 2 is claimed. Finding 2's library rule should be adopted now.

## 2. Skipping and allocations when everything is shared

### The rewrite

`skipping/shared/` is `examples/apps/todo` (model, screen and the 1,000-item entry) lowered by hand as the target would without any count optimization:

- Every class is an object: `Rc<Todo>`, `Rc<TodoList>`, and the state holders too (`Rc<MutableState<Bool>>` in each item, the state list, the remembered draft and filter).
- A title is an `Rc<String>`. The draft stays its state's value, which `State` already keeps in an `Rc`; adding an item clones it where the target would share.
- Every read of an object into a local takes a share: the loop variable, `todo.title`, `todo.done`, `list.items`.
- Every closure takes shares: `{ todo.toggle() }` owns one, `{ shared.remove(todo) }` and the add callback two.
- Composables are given the contents of a local share, which the composition keeps with `keep_share` and compares by allocation: "kept by sharing, compared by identity".

The row's toggle callback is built by the screen, as in `todo.kt`, because a composable given `&Todo` cannot get the share back to capture it. Four controls sit beside the rewrite:

- `hoisted`: the example with only the toggle callback moved to the screen, both callbacks capturing a pointer and a copy: what a second callback costs without any share.
- `inline`: `shared` with the add and remove callbacks cut down to one captured share, so that every environment fits the word today's compiler keeps inline (the buttons no longer work).
- `eager`: `shared`, also allocating each row closure's environment as an object on every pass.
- `identity`: `shared` with the row's callbacks made objects on every pass and compared by identity.

### Recomposition counts

The four 1,000-item sessions of `examples/apps/todo/sessions` give the same `dump recompositions` output, line for line, on the original, `hoisted`, `shared` and `eager` (and on `inline`, whose button adds nothing, in the other three), and the allocation check passes on all. Typing runs the screen and skips 1,000 rows. Toggling an item runs its row and the count only. Adding an item runs the screen, the new row and the count, and skips 1,000 rows; typing then skips 1,001. In `identity` every row runs whenever the screen does.

### Allocations

| Allocations | Original | `hoisted` | `shared` | `inline` | `eager` | `identity` |
|---|---|---|---|---|---|---|
| First frame | 97,344 | 98,344 | 101,349 | 100,348 | 103,349 | 103,349 |
| Live after it | 95,270 | 96,270 | 99,275 | 98,274 | 99,275 | 101,275 |
| A toggle frame | 13 | 13 | 13 | 13 | 13 | 13 |
| A typing frame | 4 | 4 | 1,005 | 4 | 3,005 | 5,024 |
| A frame that changes nothing | 0 | 0 | 0 | 0 | 0 | 0 |

In every variant, live allocations stay constant across toggles and grow by one per typed character (the draft).

### Times

Recomposition, in milliseconds. Paced runs are `app_frame_timing`'s: an input, a frame, 100 ms, 100 frames a run. Back-to-back runs are 300 frames without pauses, which keeps the core busy: seven runs each, variants interleaved, the median of the runs' medians. The second set adds `hoisted`, on a busier machine.

| Recomposition | Original | `hoisted` | `shared` | `inline` | `eager` | `identity` |
|---|---|---|---|---|---|---|
| Typing, back to back | 0.185 | | 0.228 | 0.216 | 0.268 | 2.47 |
| Typing, back to back, second set | 0.191 | 0.216 | 0.243 | 0.226 | | |
| Typing, paced, three runs each | 0.59, 1.38, 2.61 | | 2.31, 2.61, 2.70 | 2.28, 2.54, 2.70 | 2.57, 2.70, 3.13 | 2.90, 9.63, 11.08 |

Back to back, the seven medians of a variant lie within 3% of each other, so differences of 0.01 ms are real. First-frame recomposition was 6.4 to 6.8 ms in every variant (original 6.44, `shared` 6.78), runs of one variant lying 0.4 to 0.6 ms apart.

**The paced times cannot rank the variants.** One binary on one program gave typing passes of 0.59 to 2.61 ms and toggle passes of 0.11 to 0.44 ms, in bands, according to the core the frame woke on after its 100 ms of sleep; a quiet machine gave the slow band more often than a busy one. In the one round where all five typing runs fell in one band they read 2.61, 2.61, 2.28, 2.57 and 9.63 ms. Paced toggle frames had medians of 3.1 to 3.7 ms and 99th percentiles of 4.4 to 6.6 ms in all four variants measured, the original too: above gate 3's 4 ms, and above the 1.48 and 3.59 ms the migration study measured on a busier machine. The paced benchmark needs its own look before stage 4's exit test is trusted.

### Every difference, explained

**4,005 more allocations in the first frame, all live: four per item and five for the screen.** Undoing the rewrite step by step removes exactly 1,000 each time: the box of the title, the box of the item's state, the block in which the row's group keeps its share of the title, and one block more for a toggle closure that owns a share than for one that captures a pointer. The five: the boxes of the list, the state list and the two remembered states, and the share kept for the count. None of the four is the target's cost if a string stays one allocation, a state holds a `Bool` inline where today's holds an `Rc<Bool>`, and a kept object needs no block of its own ([migration study](migration.md), section 2). They make the first frame 0.1 to 0.3 ms longer, within the spread of its runs.

**1,001 more allocations in a typing frame, each freed in the same pass.** This is the spike's finding. Today a closure that owns only copies or pointers is built in the frame, compared with the kept one, and copied to the heap only when stored: its descriptor has a `duplicate-environment` entry. A closure that owns a share has `equals-environment` and `drop-environment` but no such entry: unless its environment fits in one word, it is allocated when written, found equal, and freed. The 1,001 are the thousand remove callbacks and the add callback, the ones with two shares. Checked by editing: with the remove callback owning one share the frame allocates 5, with the add callback also owning one, 4, and with the remove callback owning a share and a copied `Int`, 1,005 again. Today's four are all in the text path: a screen holding only a `TextField` also allocates 4 per character.

**A typing pass is 0.04 to 0.05 ms longer back to back, 23 to 27%, for three reasons** that the second set separates:

- `hoisted` is 0.025 ms above the original (13%): each row's second callback, built, compared with the kept one and dropped, costs 25 ns with no share involved. This is `todo.kt`'s shape, not a cost of sharing.
- `inline` is 0.010 ms above `hoisted` (5%): owning shares instead of pointers and copies, which is three count pairs a row and a call to drop each discarded environment.
- `shared` is 0.012 to 0.017 ms above `inline` (6 to 9%): the 1,001 allocations, at 12 to 17 ns each with today's allocator.

**Nothing more in a toggle frame:** thirteen allocations and 0.017 ms back to back in every variant. The row takes two shares and the count one.

**The controls.** `eager` adds two allocations per row and pass and still skips: 0.268 ms, 45% above the original. `identity` loses skipping: every row runs on every character, for 5,024 allocations and 2.47 ms, thirteen times the original, and 9.6 to 11.1 ms paced where the others take 2.3 to 3.1.

### Conclusion

Closures compared by their captures and objects compared by identity keep today's skipping, exactly, with every object shared and no count removed. Nothing new is needed: `keep_share` and environment equality compare by allocation. Callbacks compared by identity instead cost thirteen typing passes in one.

For a typing frame to stay at 4 allocations, the target must do one thing today's compiler does not: **build an environment that holds objects in the frame, and promote it only when the composition stores it.** Today only environments of copies and pointers are built that way. A frame environment should borrow what it captures, so that building, comparing and discarding it costs no count and no allocation; promotion allocates the environment object and retains each capture. In today's terms, every closure gets a `duplicate-environment` entry, which retains. That makes `shared` cost what `hoisted` costs. It belongs to stage 2.

For the pass to stay at 1.3 ms, three more things follow:

- **Count removals are not needed for this frame.** With none, shares cost 10 ns a row, 5% of the pass, and borrowing frame environments removes most of that.
- **The shape of the port matters more than its counts.** A row with two callbacks built by the screen, as `todo.kt` has, costs 13% more than the example's one. If paced times scale as back-to-back ones do, which I could not measure, that alone takes 1.22 ms to 1.38 ms. Either keeping a callback rebuilt equal gets cheaper (comparing captures in place before building anything, as Compose memoizes lambdas), or the removals the migration study counts on (guard brackets, `keep_value` calls) pay for it, or the exit test is set for the port's shape.
- **Objects must not cost blocks**, or the first frame grows by the four allocations per item measured here.

## Not verified

- **Paced times under sharing.** The bands hide differences below a factor of two, so "5%" and "13%" are back-to-back figures. Why a quiet machine gives the slow band, and whether agent shells are scheduled as a user's are, I did not investigate.
- **The target itself.** The rewrite runs today's compose runtime and state library, guard brackets and kept blocks included: it shows what sharing costs today, not what the target's lowering will.
- **Shares inside callees.** A closure written in a composable still captures the composable's parameters by pointer (`FilterRow`'s); the target retains there.
- **Kotlin and the collector.** The cycle programs are transcriptions of toy models; no Kotlin was run, and no collector, so that trial deletion frees these leaks is argued, not shown.
- **Tests.** No compiler or library code changed, so the suite was not run; `run.sh` reruns the samples, no test does.
