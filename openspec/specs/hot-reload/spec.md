# Hot Reload Specification

## Purpose
Defines `prism run --watch`: a watch session that keeps a program running while its source files change. It covers how changes are detected, what a reload compiles, where and when a reload is applied, which code old frames and old function values call after it (slot contracts), what happens to top-level values, how long old code stays mapped, what errors and runtime errors do to the session, how `main` runs again after it returns, how scripted edits drive reloads deterministically, and the reload latency target. What a single run of a program does is in `execution`; the function table and the code it holds are in `code-generation`.

## Requirements

### Requirement: Watching a Running Program
`prism run --watch <file.prism>` MUST compile and run the program as `prism run` does, and keep the process running after `main` returns. It MUST watch every file of the program and the target path of every unresolved import. When one of them changes, it MUST reload the program, patching the running program without restarting it. The session MUST end only when interrupted, when its edit script ends, or when its workspace root is removed.

#### Scenario: Saving an edited body while the program runs
- **WHEN** `prism run --watch main.prism` runs `fun value(): Int = 1` and `fun main() { var n = 0; while (value() == 1) { n += 1 }; println(value()) }`, and `main.prism` is then saved on disk with `fun value(): Int = 2`
- **THEN** the program prints `2` without being restarted, and stderr holds `reload: applied main.prism` and then `watch: main returned with status 0; waiting for changes`

### Requirement: Only the Program's Files Are Watched
A change of a file that is not one of the program's files, nor the target of one of its unresolved imports, nor a file of the last dep-info of its crates' library or one of their `Cargo.toml` files, MUST not reload the program, and the session MUST NOT read it: neither the other files of the program's directories nor a file created in them. A file the program stops importing is no longer watched, so it MUST be read again when an import brings it back.

#### Scenario: An edit to a file outside the program does nothing
- **WHEN** `fun main() { println(1) }` runs under `after exit: edit notes.prism notes.prism.v2`, and no file of the program imports `notes.prism`
- **THEN** stdout is exactly `1`, stderr is exactly `watch: main returned with status 0; waiting for changes`, and the session exits with status 0

#### Scenario: A file imported again is read again
- **WHEN** a Rust test of the watch session runs `main.prism`, which imports `helper.prism`, then edits `main.prism` to drop the import, then changes `helper.prism` on disk so that `value` divides by zero, and then edits `main.prism` to import it again
- **THEN** the last run of `main` stops with `ArithmeticException: / by zero` in `helper.prism`

#### Scenario: A broken file created beside the program does nothing
- **WHEN** a Rust test of the watch session runs `app/main.prism`, then creates `app/draft.prism`, which no file imports, holding text that does not parse, and then saves `app/main.prism` with another body
- **THEN** creating the draft reloads nothing and reports nothing, and the save reloads `app/main.prism` alone

### Requirement: Session Status Lines
The program's output MUST go to stdout, and the session's status lines to stderr, each starting with `reload:` or `watch:`. An applied reload MUST print `reload: applied <files>`. `<files>` lists the files whose code units the reload defines, compiled or loaded from the build cache, relative to the workspace root, in topological order, separated by `, `. When the reload defines instance units, the list MUST be followed by ` (<n> instance)` or ` (<n> instances)`.

#### Scenario: A body edit compiles one file
- **WHEN** `lib/math.prism` declares `public fun twice(n: Int): Int = n * 2`, `app/main.prism` imports `/lib/math` and declares `fun main() { println(twice(1)); println(twice(1)) }`, and the edit script `after line 1: edit lib/math.prism lib/math.prism.v2` replaces the body with `n * 3`
- **THEN** stdout holds `2` and `3`, stderr is exactly `reload: applied lib/math.prism` and `watch: main returned with status 0; waiting for changes`, and the session exits with status 0

### Requirement: Reloads Check Only Files Whose Check Key Changed
A reload MUST parse again only the files whose content changed. It MUST check again only the files whose check key changed, using the key `prism check` uses for its build cache (`build-cache`). A change that leaves every file's content unchanged MUST do nothing.

#### Scenario: A signature change compiles its importers
- **WHEN** `lib/math.prism` declares `public fun twice(n: Int): Int = n * 2` and `lib/text.prism` declares `public fun greet(): String = "hi"`, `app/main.prism` imports both and declares `fun main() { println(twice(1)); println(greet()) }`, and `after line 1: edit lib/math.prism lib/math.prism.v2` changes the declaration to `public fun twice(n: Int, k: Int = 2): Int = n * k`
- **THEN** stderr begins with `reload: applied lib/math.prism, app/main.prism`, which does not name `lib/text.prism`

### Requirement: Reloads Compile Only Changed Units
A reload MUST compile exactly the code units whose code key in the program's build plan (`build-cache`) is new or changed: the units of the files it checked again, and the instance units whose generic's record or type arguments changed. It MUST define them into one new JIT module, linked against the program's function table, and leave the code and slots of every other unit unchanged.

#### Scenario: A generic body edit compiles its instances
- **WHEN** `lib/pick.prism` declares `public fun <T : Copy> pick(a: T, b: T): T = a`, `app/main.prism` imports it and declares `fun main() { println(pick(1, 2)); println(pick(1, 2)) }`, and `after line 1: edit lib/pick.prism lib/pick.prism.v2` changes the body to `b`
- **THEN** stdout holds `1` and `2`, and stderr begins with `reload: applied lib/pick.prism (1 instance)`

#### Scenario: A reload links a library unit first used
- **WHEN** `main.prism` imports `/prism/core` and `/prism/text/get_or_null`, declares `fun value(): Int = 1` and a `main` that loops while `value()` is 1 and then prints it, runs with `prism run --watch`, and `value` is edited to `if ("ab".last() == 'b') 2 else 3`
- **THEN** the reload, which defines the unit of `prism/text/get_or_null` that nothing linked before (`compilation-and-abi`, "A Library Unit Is Linked When Something of It Is"), prints `reload: applied main.prism`, and the program prints `2`

### Requirement: Reloads Are Applied on the Program's Thread at Its Next Call
A reload MUST be compiled while the program keeps running. It MUST be applied on the program's own thread at the next safe point: entry to a compiled body, entry to glue, or a runtime call at which an edit script stops the program. All of a reload's slot changes MUST take effect together, between two operations of the program.

#### Scenario: A running loop reaches new code at its next call
- **WHEN** `fun step(i: Int): Int = i` and `fun main() { var i = 0; while (i < 4) { println(step(i)); i += 1 } }` run under the script `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` declares `fun step(i: Int): Int = i * 10` and the same `main`
- **THEN** stdout holds `0`, `1`, `20` and `30`

### Requirement: Running Frames Keep Their Code
A frame that is already running when a reload is applied MUST continue in the code it entered. Every later call of a slot that the reload repointed MUST run the new code, whether it comes from new code, from a frame of old code, or through a function value made before the reload.

#### Scenario: A running main keeps its own body
- **WHEN** `fun main() { println(1); println(2) }` runs under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `fun main() { println(10); println(20) }`
- **THEN** stdout holds `1` and `2`, and stderr holds `reload: applied main.prism`

#### Scenario: A function value made before a reload runs the new body
- **WHEN** `fun main() { val f: (Int) -> Int = { n -> n + 1 }; println(f(1)); println(f(1)) }` runs under `after line 1: edit main.prism main.prism.v2`, where the closure becomes `{ n -> n + 2 }`
- **THEN** stdout holds `2` and `3`

### Requirement: Slots Record the Contract of Their Code
Each slot of the function table MUST record the contract of the code it holds: the type fingerprints of its parameter and result types and, for a closure's code, its environment's captures with their modes, type fingerprints and paths (`t.id`). A type fingerprint MUST be a structural hash of the type. It covers the names, markers, drop and clone hooks' presence, type arguments, fields, variants and payloads of every struct and enum the type reaches, with type arguments substituted. A parameter, result or top-level value whose type names a class or an interface MUST be fingerprinted as written, the interface and every type argument included, although its representation is the same word for every one of them.

#### Scenario: A changed field type keeps old values with old code
- **WHEN** `struct P { val x: Int }`, `fun show(p: &P) { println(p.x) }` and `fun main() { val p = P(1); show(p); show(p) }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `struct P { val x: Double }`, `fun show(p: &P) { println(p.x + 0.5) }` and `fun main() { val p = P(1.0); show(p); show(p) }`
- **THEN** stdout holds `1` and `1`, and stderr notes that the signature of `main::show` changed

#### Scenario: A changed state type keeps old handles with old code
- **WHEN** `val Count: MutableState<Int> = mutableStateOf(1)` and `fun main() { var i = 0; while (i < 3) { Count.value += 1; println(Count.value); i += 1 } }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `val Count: MutableState<String> = mutableStateOf("a")` and a `main` that writes it
- **THEN** stdout holds `2`, `3` and `4`, stderr notes that the signatures of `main::Count#init` and `main::Count#get` changed, and the session exits with status 0: the running `main` keeps the handle of its `MutableState<Int>` cell

#### Scenario: A changed type argument keeps old code on its values
- **WHEN** `val Items: MutableList<Int> = mutableListOf(1)` and a `main` that adds `i` to it and prints `Items.first() + i` three times run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `val Items: MutableList<String> = mutableListOf("a")` and a `main` that adds `"b"`
- **THEN** stdout holds `1`, `2` and `3`, stderr notes that the signatures of `main::Items#init` and `main::Items#get` changed, and the session exits with status 0

#### Scenario: Adding a drop hook changes the contracts that mention its type
- **WHEN** `struct T { val id: Int }`, `fun show(t: &T) { println(t.id) }` and `fun main() { val t = T(1); show(t); show(t) }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` adds `operator mut fun T.drop() {}` and `show` prints `t.id * 10`
- **THEN** stdout holds `1` and `1`, and stderr notes that the signature of `main::show` changed

### Requirement: Hooks Are Reloaded Like Functions
A reload that changes a hook's body and leaves its type's fingerprint unchanged MUST repoint the hook's slot, so that every later drop or clone of a value of that type runs the new body, whichever code made the value and whichever glue drops it.

#### Scenario: A value made before a reload runs the new hook
- **WHEN** `struct Noisy { val name: String }`, `operator mut fun Noisy.drop() { println("drop " + name) }` and `fun main() { val n = Noisy("a"); println("made"); println("end") }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where the hook prints `"bye " + name`
- **THEN** stdout holds `made`, `end` and `bye a`, stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`, and the session exits with status 0

### Requirement: Values Keep the Hooks of the Code That Made Them
A reload that adds or removes a type's hook changes its fingerprint, so a value made before it MUST be dropped and cloned as the code that made it would, with or without the hook, and never by glue of the other kind.

#### Scenario: A hook added by a reload does not run for older values
- **WHEN** `struct Ticket { val id: Int }` and `fun main() { val t = Ticket(1); println("made"); println(t.id) }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` adds `operator mut fun Ticket.drop() { println("hook") }`
- **THEN** stdout holds `made` and `1` and no `hook`, and the session exits with status 0

### Requirement: Type Fingerprints Depend on the Type Alone
A type's fingerprint MUST be the same in every unit and in every version of a unit that uses the type: it MUST not depend on the order in which a unit declares or uses its types.

#### Scenario: Reordering declarations keeps their contracts
- **WHEN** `struct P { val x: Int }`, `fun show(p: &P) { println(p.x) }`, `fun take(p: P): Int = p.x` and `fun main() { val p = P(1); var i = 0; while (i < 3) { show(p); i += 1 } }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `take` before `show` and `show` prints `p.x * 10`
- **THEN** stdout holds `1`, `10` and `10`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

### Requirement: A Slot Is Repointed Only to Code With the Same Contract
A reload MUST repoint a symbol's slot only to code with the same contract. Code with a different contract MUST get a new slot for the symbol, which code compiled from then on calls, while code compiled before keeps calling the old slot and its old code. No reload MUST be refused, and no live value MUST be converted, because a type's layout changed.

#### Scenario: A changed signature keeps old callers on the old function
- **WHEN** `fun step(i: Int): Int = i` and `fun main() { var i = 0; while (i < 3) { println(step(i)); i += 1 } }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `fun step(i: Int, k: Int): Int = i * k` and calls `step(i, 10)`
- **THEN** stdout holds `0`, `1` and `2`

#### Scenario: A closure whose captures changed keeps its old code for old values
- **WHEN** `fun main() { val k = 1; val f: (Int) -> Int = { n -> n + k }; println(f(1)); println(f(1)) }` runs under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `val j = 5` before `f` and the closure `{ n -> n + k + j }`
- **THEN** stdout holds `2` and `2`

#### Scenario: A closure whose captured path changed keeps its old code for old values
- **WHEN** `struct T { val id: Int, val count: Int }`, `struct Holder { val f: () -> Int }`, `fun make(t: &T): () -> Int = { t.id }` and a `main` that keeps `Holder(make(t))` for `val t = T(1, 10)`, prints `holder.f()`, then builds `val fresh = make(t)` and prints `holder.f()` and `fresh()` run under `after line 1: edit main.prism main.prism.v2`, where the closure becomes `{ t.count + 1000 }`
- **THEN** stdout holds `1`, `1` and `1010`, and stderr notes that the captures of `main::make#closure0` changed: the value made before keeps its copy of `t.id` with the code that reads it as `t.id`

### Requirement: Contract Changes Are Reported
When a reload gives a symbol a new slot while the program runs, it MUST say so on stderr after its `reload: applied` line. For a function the line is `reload: the signature of <symbol> changed; code already running keeps calling its previous version`. For a closure it is `reload: the captures of <symbol> changed; values made before keep calling its previous version`.

#### Scenario: Reporting a changed signature
- **WHEN** the program of "A changed signature keeps old callers on the old function" runs under its script
- **THEN** stderr holds `reload: applied main.prism` and then `reload: the signature of main::step changed; code already running keeps calling its previous version`

#### Scenario: Reporting changed captures
- **WHEN** the program of "A closure whose captures changed keeps its old code for old values" runs under its script
- **THEN** stderr holds `reload: the captures of main::main#closure0 changed; values made before keep calling its previous version`

### Requirement: Old Code Stays Mapped
The code and data of every JIT module MUST stay mapped for as long as the program runs: its string literals' data, its closures' descriptors, its type descriptors and its glue included. So running frames, function values, objects, drop entries, slots and strings made by old code stay valid. A module MUST be freed only with its program, when the process exits or `main` runs again in a fresh program.

#### Scenario: A string literal of old code outlives its reload
- **WHEN** `fun greeting(): String = "hello"` and `fun main() { val g = greeting(); println(g); println(g); println(greeting()) }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `greeting` returns `"bye"`
- **THEN** stdout holds `hello`, `hello` and `bye`, and the session exits with status 0

### Requirement: Top-Level Values Are Kept Unless Their Declaration Changed
A top-level value's storage MUST belong to the program, keyed by three things: the value's symbol, its type fingerprint, and a hash of its declared type and initializer that ignores positions. A reload that keeps all three MUST keep the value, so an initialized value is not initialized again. A reload that changes any of them MUST give the value new storage, which is initialized at the next read, as on a first read.

#### Scenario: An unchanged value keeps its value
- **WHEN** `fun noisy(): Int { println(0); return 5 }`, `val V: Int = noisy()`, `fun helper(): Int = 1` and `fun main() { println(V); println(V + helper()) }` run under `after line 2: edit main.prism main.prism.v2`, where `helper` returns `2`, and `fun main()` is unchanged
- **THEN** stdout holds `0`, `5` and `7`

#### Scenario: An edited initializer runs again at the next read
- **WHEN** the same program runs under `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` declares `val V: Int = noisy() + 1`
- **THEN** stdout holds `0`, `5`, `0` and `7`

### Requirement: Replaced Top-Level Storage Stays Valid
Storage that a reload replaced MUST stay valid for the code and borrows that still refer to it. The allocation check MUST release what it owns, as it releases every top-level value.

#### Scenario: A replaced string value is released
- **WHEN** `val NAME: String = "a" + "b"` and `fun main() { println(NAME); println(NAME) }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `NAME` is `"c" + "d"`
- **THEN** stdout holds `ab` and `cd`, and the session exits with status 0

### Requirement: Removed Declarations Keep Their Code
A reload that removes a declaration MUST leave the slots of its functions holding their last code, so that old frames and old function values calling them keep working. A declaration added again later with the same contract MUST get its slot back.

#### Scenario: A removed function still serves the running main
- **WHEN** `fun old(): Int = 1` and `fun main() { println(old()); println(old()) }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` removes `old` and declares `fun main() { println(2) }`
- **THEN** stdout holds `1` and `1`, and stderr holds `reload: applied main.prism`

### Requirement: A Reload With Errors Keeps the Previous Code
When a reload's files report errors, the session MUST print the diagnostics as `prism run` does and then `reload: not applied; the program keeps running its previous code`. It MUST leave the program and its own state as they were. This holds for errors of every stage: resolution, parsing, type and borrow checking, `E6001`, and `E6002` or `E6003` for the entry's `main`.

#### Scenario: A type error keeps the previous code
- **WHEN** `fun step(i: Int): Int = i` and `fun main() { println(step(1)); println(step(2)) }` run under `after line 1: edit main.prism main.prism.v2`, where `step`'s body becomes `true`
- **THEN** stdout holds `1` and `2`, stderr holds an `E4005` diagnostic and `reload: not applied; the program keeps running its previous code`, and the session exits with status 0

### Requirement: A Program That Does Not Compile at Start Waits
When the program does not compile as the session starts, the session MUST print its diagnostics and `watch: waiting for changes`, and wait for a change instead of exiting.

The session MUST watch every file it reached while trying, the file in error included, so that fixing any of them is seen.

#### Scenario: A program that does not compile at start waits for a change
- **WHEN** `fun main() { val x: Int = true }` runs under `after exit: edit main.prism main.prism.v2`, where `main.prism.v2` declares `fun main() { println(1) }`
- **THEN** stderr holds an `E4002` diagnostic and `watch: waiting for changes`, stdout holds `1`, and the session exits with status 0

#### Scenario: A syntax error in an imported file at start
- **WHEN** `prism run --watch app/main.prism` starts on `app/main.prism`, which imports `/lib/math`, while `lib/math.prism` declares `public fun twice(n: Int): Int = n *`, and `lib/math.prism` is then saved on disk with `n * 2`
- **THEN** stderr holds an `E2001` diagnostic and `watch: waiting for changes`, and then the program runs and prints `4`

### Requirement: A Newer Change Replaces a Pending Reload
When a file changes while a compiled reload has not been applied yet, the session MUST discard that reload and prepare a new one from the latest sources. The new reload is computed against the code the program is running.

#### Scenario: Two saves before the program calls anything
- **WHEN** a Rust test of the watch session holds the program before its next call, changes `value` to return `2` and then to return `3`, and then lets the program call `value`
- **THEN** the program reads `3`, and only one reload is applied

### Requirement: A Change After main Returns Runs It Again
When `main` returns, the session MUST run the end-of-run steps as `prism run` does, the allocation check included, print `watch: main returned with status <status>; waiting for changes`, and keep watching. The next change that compiles MUST print `watch: running main again` and run `main` in a fresh program. Every unit is linked again into new modules, top-level values are initialized again on their first read, and the old program's modules are freed.

#### Scenario: Editing after main returns
- **WHEN** `fun noisy(): Int { println(0); return 1 }`, `val V: Int = noisy()` and `fun main() { println(V) }` run under `after exit: edit main.prism main.prism.v2`, where `main` prints `V + 1`
- **THEN** stdout holds `0`, `1`, `0` and `2`, and stderr holds, in order, `watch: main returned with status 0; waiting for changes`, `watch: running main again` and the same `main returned` line

### Requirement: A Runtime Error Stops the Program, Not the Session
Under `--watch`, a runtime error that ends the run MUST be reported as the `execution` spec requires, and MUST end the run and not the session: no further code of the program runs. The session MUST print `watch: the program stopped with a runtime error; waiting for changes` and keep watching. The next change that compiles MUST run `main` again in a fresh program.

#### Scenario: Fixing a division by zero
- **WHEN** `fun main() { val zero = 0; println(1 / zero) }` runs under `after exit: edit main.prism main.prism.v2`, where `main.prism.v2` prints `1 / 1`
- **THEN** stderr holds `ArithmeticException: / by zero` with its location, `watch: the program stopped with a runtime error; waiting for changes` and `watch: running main again`, stdout holds `1`, and the session exits with status 0

### Requirement: Changes Are Detected From File-System Events
Without an edit script, the session MUST detect changes from the platform's file-system events on the directories that hold the program's files and its unresolved imports' targets, registered again after each reload. A file saved between a build's read and the registration MUST reload once it is done. After the first event it MUST wait for 10 ms without events, and at most 100 ms, before reloading. If events are unavailable, it MUST poll the files every 100 ms and say so on stderr.

#### Scenario: An atomic save is seen
- **WHEN** an editor saves `main.prism` by writing `main.prism.tmp` and renaming it to `main.prism` while the program runs
- **THEN** the session reloads the program once

### Requirement: A Removed Workspace Root Ends the Session
Without an edit script, when the workspace root of the program, or the entry file's directory before any graph was built, no longer exists, removed or renamed away, the session MUST print `watch: the workspace root <path> was removed; the session ends`, with the absolute path, and exit with status 1, ending a program that still runs. It MUST not report the program's files as missing first.

#### Scenario: Removing the workspace root ends the session
- **WHEN** `prism run --watch main.prism` runs `fun value(): Int = 1` and `fun main() { var n = 0; while (value() == 1) { n += 1 }; println(value()) }`, and the directory holding `main.prism` is then removed
- **THEN** stderr holds `watch: the workspace root <path> was removed; the session ends` and no `reload:` line, stdout is empty, and the process exits with status 1

### Requirement: Unchanged Content Does Not Reload
A file-system event for a file whose content is the same as when it was last read MUST not cause a reload. A file whose last content did not parse MUST count as changed at its next event, whatever it then holds.

#### Scenario: Saving without changes does nothing
- **WHEN** `prism run --watch main.prism` runs a program whose `main` loops calling a function, and `main.prism` is written again with the same content
- **THEN** stderr holds no `reload:` line

#### Scenario: Changing a file back after a syntax error
- **WHEN** a Rust test of the watch session runs `fun main() { println(1) }` until `main` returns, then edits `main.prism` to `fun main() { println(1 }`, and then edits it back to `fun main() { println(1) }`
- **THEN** the first edit does not compile, the second runs `main` again, and it prints `1`

### Requirement: Edit Scripts
`prism run --watch --edits <script>` MUST replace file watching with the script's steps, one per line, ignoring blank lines and lines starting with `#`. A step is `<trigger>: edit <target> <replacement>`, both paths relative to the script's directory. It makes the session read `<target>` as the content of `<replacement>` without changing any file on disk, and a missing target becomes a new file. Another line, or `--edits` without `--watch`, MUST be a usage error with status 1.

#### Scenario: Edits at an output line
- **WHEN** `fun step(i: Int): Int = i` and `fun main() { var i = 0; while (i < 4) { println(step(i)); i += 1 } }` run under `after line 2: edit main.prism main.prism.v2`, where `step` returns `i * 10`
- **THEN** stdout holds exactly `0`, `1`, `20` and `30`, every time the session runs, and `main.prism` on disk is unchanged

### Requirement: Edit Triggers
The trigger `after line <n>` MUST stop the program when it writes its `n`-th newline in the current run. The session then applies the step's edits and runs the reload, and the program applies the reload at that point, if it compiled, and continues. The trigger `after exit` MUST apply its edits once no program is running. Consecutive steps with the same trigger MUST form one reload.

#### Scenario: Two files edited in one reload
- **WHEN** the program of "A body edit compiles one file" runs under `after line 1: edit lib/math.prism lib/math.prism.v2` and `after line 1: edit app/main.prism app/main.prism.v2`
- **THEN** stderr holds one `reload: applied lib/math.prism, app/main.prism` line

### Requirement: The End of an Edit Script
The session MUST end when no step is left and no program is running. Its exit status MUST be that of the last run of `main`, or 1 when the last reload came after that run and did not compile. A step whose line is never written MUST end the session with `watch: the edit script's step "after line <n>" was never reached` and status 1.

#### Scenario: A step that is never reached
- **WHEN** `fun main() { println(1) }` runs under `after line 5: edit main.prism main.prism.v2`
- **THEN** stderr ends with `watch: the edit script's step "after line 5" was never reached`, and the session exits with status 1

### Requirement: Frame Loops Can Defer Reloads to Reload Points
The runtime MUST let a frame loop defer reloads to reload points it calls itself. Once a loop asks for this, reloads MUST not be applied at function entries. The session MUST wake the loop instead, and the reload MUST be applied when the loop next calls the reload point, which MUST report which modules the applied reload compiled.

#### Scenario: A deferred reload is applied at the reload point
- **WHEN** a Rust test runs a program whose loop calls the runtime's reload point between iterations, defers reloads to it, and requests a reload while an iteration runs
- **THEN** the iteration finishes on the old code, the reload is applied at the next reload point, which reports the reloaded module, and the next iteration runs the new code

### Requirement: Reload Latency
Reloading a one-line body edit of one file in a 100-file program SHOULD take under 50 ms on a release build, as a median from the write on disk to the program running the new code, debounce included. A benchmark MUST measure and report it. With `--watch`, `--timings` MUST print, after each reload, the time of its stages and the number of live modules.

#### Scenario: Timing a reload
- **WHEN** `prism run --watch --timings --edits edits main.prism` applies one reload
- **THEN** stderr holds one line starting with `timing: reload` giving the reload's total and per-stage times in milliseconds, and one line giving the number of live modules

### Requirement: Edit Steps Wait for the Reload Point of a Frame Loop
While a frame loop defers reloads to its reload points, an `after line <n>` step MUST still stop the program at its newline and let the session prepare the reload, but the reload MUST be applied at the loop's next reload point rather than at that output call.

#### Scenario: A line printed during a pass
- **WHEN** a headless counter app whose `Counter` prints `composing` runs under `--watch` with the edit script `after line 1: edit main.prism main.prism.v2`, which changes the label, and the event script `click "+"` and `dump`
- **THEN** the pass that printed `composing` finishes on the old code, and the dump holds the new label with the count `1`

### Requirement: A Restart Function's Contract Covers Its Composable's
The contract of a restart function's slot MUST include the contract of the composable it restarts, so that a reload that changes that composable's parameter types gives the restart function a new slot too. Such a split MUST be reported only by the composable's own note, `reload: the signature of <symbol> changed; ...`.

#### Scenario: A changed parameter type splits the restart function
- **WHEN** a Rust test of `prism-codegen` computes the contracts of `compose fun Label(n: Int)`'s restart function and of `compose fun Label(n: Double)`'s
- **THEN** the two contracts differ, while the contracts of the restart functions of `compose fun Label(n: Int) { Text("a") }` and `compose fun Label(n: Int) { Text("b") }` are equal

### Requirement: Leaving Reload Points Applies a Pending Reload at the Next Call
When a frame loop stops deferring reloads to its reload points, a reload that is still pending MUST be applied at the program's next call, as if it had been requested then.

#### Scenario: A reload pending when runApp returns
- **WHEN** a Rust test requests a reload while a program defers reloads to reload points, and the program then stops deferring them and calls a function
- **THEN** the reload is applied at that call

### Requirement: Shares Keep Their Counts Across Reloads
A share made before a reload MUST keep its count and contents: closures and values holding shares keep them, the new code reads and writes through them, and every share is still dropped exactly once.

#### Scenario: A share held by a closure across a reload
- **WHEN** `struct Counter { var n: Int }`, `struct Button { val onClick: () -> Unit }` and `fun bump(c: &Counter) { c.n += 1; println(c.n) }` are declared and `fun main() { val c = Rc(Counter(0)); val b = Button({ bump(c) }); var i = 0; while (i < 3) { b.onClick(); i += 1 } }` runs under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` makes `bump` add 10, with `--check-allocations`
- **THEN** stdout holds `1`, `11` and `21`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

### Requirement: An Object Is Released by the Descriptor It Was Made With
An object made before a reload MUST keep the type descriptor it was made with. Its last release, by whatever code, MUST run that descriptor's drop entry and free the size that descriptor gives, even when the reload changed the definition of its type, so that no object is ever dropped by the glue of another layout. Hooks that the entry calls MUST still run the current code of their slots.

#### Scenario: An object outlives a reload that changes its type
- **WHEN** `struct Ticket { val name: String }` and `fun main() { val t = Rc(Ticket("a" + "b")); println("made"); println(t.name) }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `struct Ticket { val id: Int, val name: String }`, `operator mut fun Ticket.drop() { println("hook") }` and a `main` that builds `Rc(Ticket(1, "a" + "b"))`
- **THEN** stdout holds `made` and `ab` and no `hook`, and the session exits with status 0: the object made before the reload is dropped as a `Ticket` of one field, and nothing is leaked or freed with another size

#### Scenario: A release by code that does not know the type
- **WHEN** a Rust test compiles `struct T { val name: String }` and `fun make(): Rc<T> = Rc(T("a" + "b"))`, calls `make`, applies a reload in which `T` is `struct T { val id: Int, val name: String }`, and then releases the object through `prism_rt_object_release`, under the allocation check
- **THEN** the string's buffer and the object's allocation of 48 bytes are freed, no allocation is live and no free was invalid

### Requirement: Type Ids Survive Reloads
A reload MUST keep the type id of every fingerprint it keeps, and once it is applied the registry MUST give the new load's descriptor for that id. A type whose definition the reload changed has another fingerprint and MUST get another id, while the old id keeps the descriptor it had, so a word tagged before a reload reads as before it. A reload that is prepared and not applied MUST publish nothing.

#### Scenario: An unchanged type keeps its id
- **WHEN** a Rust test links a program from an artifact whose descriptor asks for an id, then prepares and applies a reload from another artifact whose descriptor has the same fingerprint, reading the registry before the reload is applied and after
- **THEN** both loads are given the same tag word, the registry gives the first load's descriptor before the reload is applied and the second load's after, and the first load's descriptor is still readable

#### Scenario: A changed type gets another id
- **WHEN** a Rust test links a program from an artifact whose descriptor asks for an id, then prepares and applies a reload whose descriptor has another fingerprint
- **THEN** the second descriptor is loaded with the tag of another id, and the registry still gives the first load's descriptor for the first id

#### Scenario: A reload that is not applied publishes nothing
- **WHEN** a Rust test links a program from an artifact whose descriptor asks for an id, prepares a reload from an artifact with the same fingerprint, and drops the prepared reload without applying it
- **THEN** the registry gives the first load's descriptor for the id throughout

### Requirement: An Object of a Changed Type Fails the Tests of the New Type
After a reload that changes a type's definition, a word holding an object made before it MUST fail the new code's tests and casts for that type: `is` gives `false`, `as?` gives `null`, and `as` is the class-cast error, which names what it found as `<type> of another definition`. A word holding an object of a type the reload did not change MUST pass them, although its descriptor is the old load's.

#### Scenario: A word holding an object of a changed type
- **WHEN** `struct Ticket { val name: String }`, `fun check(x: &Any) { println(x is Rc<Ticket>) }` and `fun main() { val t: Any = Rc(Ticket("a" + "b")); check(t); println("made"); check(t) }` run with `--check-allocations` under `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` declares `struct Ticket { val id: Int, val name: String }`, the same `check`, and a `main` that builds `Rc(Ticket(1, "a" + "b"))`
- **THEN** stdout holds `true`, `made` and `false`, and the session exits with status 0: the object made before the reload is dropped as a `Ticket` of one field

#### Scenario: A cast of an object of a changed type
- **WHEN** the program of "A word holding an object of a changed type" runs under the same edit, where `main.prism.v2`'s `check` is `fun check(x: &Any) { println((x.clone() as Rc<Ticket>).name) }`
- **THEN** stdout holds `true` and `made`, and stderr holds `ClassCastException: main::Ticket of another definition cannot be cast to Rc<main::Ticket>`

#### Scenario: A word holding an object of an unchanged type
- **WHEN** the program of "A word holding an object of a changed type" runs with `--check-allocations` under `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` changes only `check`, to `fun check(x: &Any) { println(x is Rc<Ticket>); println((x.clone() as Rc<Ticket>).name) }`
- **THEN** stdout holds `true`, `made`, `true` and `ab`, and the session exits with status 0

### Requirement: Overloads Have Their Own Slots
Each overload MUST have its own slot, under its own symbol, with the contract of its code: a reload that changes one overload's body MUST repoint that slot only, and one that changes an overload's parameter types removes a symbol and adds another, the removed one keeping its code. When a reload makes a name overloaded, or leaves one declaration of a name that was, it MUST say so on stderr after its `reload: applied` line, naming the old and the new symbol.

#### Scenario: Editing one overload's body
- **WHEN** `fun step(i: Int): Int = i`, `fun step(s: &String): Int = 0` and `fun main() { var i = 0; while (i < 3) { println(step(i) + step("a")); i += 1 } }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `fun step(i: Int): Int = i * 10`
- **THEN** stdout holds `0`, `10` and `20`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A name that becomes overloaded
- **WHEN** `fun step(i: Int): Int = i` and `fun main() { var i = 0; while (i < 3) { println(step(i)); i += 1 } }` run under `after line 1: edit main.prism main.prism.v2`, where `main.prism.v2` declares `fun step(i: Int): Int = i * 10` and adds `fun step(s: &String): Int = 0`
- **THEN** stdout holds `0`, `1` and `2`, and stderr holds `reload: applied main.prism` and then `reload: main::step is now main::step(Int); code already running keeps calling its previous version`

#### Scenario: Editing an overload's parameter types
- **WHEN** `compose fun Counter(step: Int)` and `compose fun Counter(label: &String)`, each remembering a value whose calculation prints, are composed by `compose fun App() { Counter(1); Counter("a") }` in a `main` that prints `first` and then the result of `recompose()`, under `after line 5: edit main.prism main.prism.v2`, where `main.prism.v2` gives the second the parameters `(label: &String, extra: Int = 0)` and another text to print
- **THEN** the recomposition makes the second composable's remembered value again and keeps the first's, since only the second is another function, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

### Requirement: Members and Constructors Are Reloaded Like Functions
A reload that changes the body of a member function, an accessor, a constructor, an initializer or an `init` block and leaves the class's layout unchanged MUST repoint the slots of the changed bodies, so that every later call runs the new body on every object, whichever code made the object. A member or constructor whose signature changed MUST get a new slot, as any function. A slot's contract MUST mention a class by its type fingerprint, which does not change with the class's body.

#### Scenario: An object made before a reload runs the new member
- **WHEN** `class Counter { var count: Int = 0; fun inc() { count += 1 } }` and `fun main() { val c = Counter(); c.inc(); println(c.count); c.inc(); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `inc` adds `10`
- **THEN** stdout holds `1` and `11`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A new initializer applies to objects made after the reload
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val a = Counter(); println(a.count); val b = Counter(); println(a.count + b.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `count` is initialized with `5`
- **THEN** stdout holds `0` and `5`: `a` keeps its value and `b` is constructed by the new code

### Requirement: A Reload That Changes a Class's Layout Runs main Again
A reload in which a class the running program declares has another layout fingerprint (a stored property added, removed, renamed, reordered or changed in type or mutability, private ones included) MUST NOT be applied to the running program. It MUST end the program at its next reload point or call, without an error, print `reload: the layout of <module>::<Class> changed; running main again` once per such class in order of their names, and run `main` in a fresh program.

#### Scenario: A property added to a class
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val c = Counter(); c.count = 7; println(c.count); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `Counter` gains `var step: Int = 2` as its first member and `main` prints `c.count + c.step` twice
- **THEN** stdout holds `7`, then `9` and `9`, and stderr holds, in order, `reload: the layout of main::Counter changed; running main again` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A private property added in another file
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int)`, `app/main.prism` holds a `Todo` in a top-level `val` and prints its `id` in a loop, and the session edits `lib/todo.prism` to add `private val pad: String = "x"` before the next line is printed
- **THEN** stderr holds `reload: the layout of lib/todo::Todo changed; running main again`, `app/main.prism` is neither checked nor compiled again, and the lines printed after it come from a fresh program

### Requirement: A Class's Layout Fingerprint Covers Names and Mutability
The layout fingerprint of a class MUST cover, for each stored property in storage order, its name, whether it is a `var`, its position and its storage type, as a struct's type fingerprint covers its fields. Two properties of one type that change places, a renamed property and a `val` made a `var` MUST therefore change it: code that is still running reads a `val` property in place, unguarded, and no object made before a reload may be read with one property where it holds another.

#### Scenario: Two properties of one type change places
- **WHEN** `class Model { var x: Int = 10; var y: Int = 20 }`, `fun show(m: Model) { println("${m.x} ${m.y}") }` and `fun main() { val m = Model(); show(m); m.x = 11; show(m) }` run under `after line 1: edit main.prism main.prism.v2`, where the declarations of `x` and `y` change places and nothing else changes
- **THEN** stdout holds `10 20`, then `10 20` and `11 20`, and stderr holds `reload: the layout of main::Model changed; running main again`: the object made before the edit is never read with `x` where it holds `y`

#### Scenario: A val property made a var
- **WHEN** `class Pet(val name: String)`, `class Model { val pet: Pet = Pet("first" + " pet") }`, `fun tick(m: Model) { }`, `fun use(s: &String, m: Model): Int { tick(m); println(s); return s.length }` and `fun main() { val m = Model(); println("start"); println(use(m.pet.name, m)) }` run under `after line 1: edit main.prism main.prism.v2`, where `pet` becomes a `var` and `tick` assigns `m.pet = Pet("other")`
- **THEN** stderr holds `reload: the layout of main::Model changed; running main again` and stdout holds `start`, then `start`, `first pet` and `9`: the `main` that lent `m.pet.name` in place never runs the `tick` that replaces `pet`

### Requirement: An Event Script Goes On After a Layout Restart
When a layout change runs `main` again, an app's event script MUST go on in the fresh program with the command after the one the reload arrived at. The commands before it, an `edit` that brought the reload included, MUST NOT run again.

#### Scenario: A layout change in an app driven by an event script
- **WHEN** an app whose composable remembers a `CounterModel` (a class with `val count: MutableState<Int>` and `fun inc() { count.value += 1 }`) and shows `Count: <count>` above a button `Add` that calls `inc`, runs headless under the event script `click "Add"`, `click "Add"`, `dump`, `edit main.prism main.prism.v2`, `dump`, `click "Add"`, `dump`, where the edit gives `CounterModel` a first property `var step: Int = 10` that `inc` adds
- **THEN** the three dumps show `Count: 2`, `Count: 0` and `Count: 10`, stderr is exactly `reload: the layout of main::CounterModel changed; running main again` and `watch: main returned with status 0; waiting for changes`, and the session ends with status 0: the script's first three commands ran once

### Requirement: Reloads That Keep Every Layout Keep the Program
A reload that leaves every class's layout and tables as they were MUST keep the program running: one that adds or removes a class or an interface, or that changes only bodies, initializers, final members and final computed properties. No object made before a reload MUST be read or written by code compiled for another layout of its class, nor called through tables built for other positions.

#### Scenario: A member added to a class keeps the program
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val c = Counter(); c.count = 7; println(c.count); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `Counter` gains `fun reset() { count = 0 }` and the computed property `val twice: Int get() = count * 2` and nothing else changes
- **THEN** stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`, and stdout holds `7` and `7`

#### Scenario: A final member and a new subclass keep the program
- **WHEN** `open class Shape { open fun area(): Int = 1 }` and `fun main() { val s = Shape(); println(s.area()); println(s.area()) }` run under `after line 1: edit main.prism main.prism.v2`, where `Shape` gains `fun twice(): Int = area() * 2` and the file gains `class Square : Shape() { override fun area(): Int = 4 }`
- **THEN** stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`, and stdout holds `1` and `1`

### Requirement: Overrides and Default Methods Are Reloaded Like Functions
A reload that changes the body of an override, of an interface's default method, of an initializer or of a member of an object expression, and leaves every class's layout and tables as they were, MUST repoint the slots of the changed bodies: every later call, through any supertype, on any object, made before or after the reload, runs the new body.

#### Scenario: An object made before a reload runs the new override
- **WHEN** `open class Shape { open fun area(): Int = 1 }`, `class Square : Shape() { override fun area(): Int = 4 }` and `fun main() { val s: Shape = Square(); println(s.area()); println(s.area()) }` run under `after line 1: edit main.prism main.prism.v2`, where `Square.area` returns `9`
- **THEN** stdout holds `4` and `9`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A default method's body
- **WHEN** `interface Named { fun id(): Int = 1 }`, `class A : Named` and `fun main() { val n: Named = A(); println(n.id()); println(n.id()) }` run under `after line 1: edit main.prism main.prism.v2`, where the default body of `id` returns `2`
- **THEN** stdout holds `1` and `2`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

### Requirement: A Reload That Changes a Class's Tables Runs main Again
A reload that gives a class of the running program other tables MUST NOT be applied to it: a supertype added or removed; an overridable member added, removed or retyped, in the class or a supertype; an override added or removed; a member opened or made final. It MUST end the program at its next reload point or call, print `reload: the supertypes or overridable members of <module>::<Class> changed; running main again` once per such class in name order, and run `main` in a fresh program.

#### Scenario: An override added
- **WHEN** `open class Shape { open fun area(): Int = 1 }`, `class Square : Shape()` and `fun main() { val s: Shape = Square(); println(s.area()); println(s.area()) }` run under `after line 1: edit main.prism main.prism.v2`, where `Square` gains `override fun area(): Int = 4`
- **THEN** stdout holds `1`, then `4` and `4`, and stderr holds, in order, `reload: the supertypes or overridable members of main::Square changed; running main again` and `watch: main returned with status 0; waiting for changes`

#### Scenario: An open member added to a superclass in another file
- **WHEN** `lib/base.prism` declares `public open class Base { open fun a(): Int = 1 }`, `app/main.prism`, importing it, declares `class Sub : Base()`, holds a `Sub` in a top-level `val` and prints its `a()` in a loop, and the session edits `lib/base.prism` to add `open fun b(): Int = 2` before the next line is printed
- **THEN** stderr holds `reload: the supertypes or overridable members of app/main::Sub changed; running main again` and the same line for `lib/base::Base`, and the lines printed after them come from a fresh program

#### Scenario: A changed parameter type of an interface member
- **WHEN** `interface Sink { fun put(n: Int): Int }`, `class Sum : Sink { override fun put(n: Int): Int = n }` and `fun main() { val s: Sink = Sum(); println(s.put(1)); println(s.put(1)) }` run under `after line 1: edit main.prism main.prism.v2`, where `put` takes and returns a `Double` in both declarations and `main` prints `s.put(1.5)` twice
- **THEN** stdout holds `1`, then `1.5` and `1.5`, and stderr holds `reload: the supertypes or overridable members of main::Sum changed; running main again`

### Requirement: Type Tests Answer Alike Before and After a Reload
A test or cast to a class or an interface MUST give the same answer for an object whether the object and the testing code were compiled before or after a reload that the program survived.

#### Scenario: An old object tested by new code
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named`, `fun check(x: Any): Boolean = x is Shape` and `fun main() { val c: Any = Circle(); println(check(c)); println(check(c)) }` run under `after line 1: edit main.prism main.prism.v2`, where the body of `check` becomes `x is Circle && x is Named && x !is Int`
- **THEN** stdout holds `true` and `true`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

### Requirement: A Reload Applied While an Error Propagates
A reload applied while an error unwinds (at the entry of a hook that releasing a frame's values runs) MUST leave the frames being left in the code they entered: each MUST release what it holds as the code that made it recorded, and the error MUST reach its boundary unchanged. A reload MUST register, retire or look up nothing for errors.

#### Scenario: An edit applied inside a hook on an error path
- **WHEN** with the `Noisy` of `execution`'s "Locals run their hooks in reverse order", `fun zero(): Int = 0`, `fun fail(): Int = 1 / zero()`, `fun work(): Int { val a = Noisy("a"); return fail() }` and `fun main() { println(work()) }` run with `--check-allocations` under `after line 1: edit main.prism main.prism.v2`, where `work` returns `7` without calling `fail`
- **THEN** stdout is `drop a`, stderr holds `reload: applied main.prism` and `ArithmeticException: / by zero` with the location of the division in the first version, then `watch: the program stopped with a runtime error; waiting for changes`, and no leak is reported

#### Scenario: A run after an uncaught error runs the new code
- **WHEN** the same program runs under `after exit: edit main.prism main.prism.v2`
- **THEN** stderr holds the runtime error, `watch: the program stopped with a runtime error; waiting for changes` and `watch: running main again`, and stdout is `drop a`, then `drop a` and `7`

### Requirement: Edits of a Class's Type Parameters Keep the Program
Under `prism run --watch`, an edit that only adds, removes or renames a type parameter of a class or interface, or changes its bound or variance, MUST keep the program running and its state, since no object depends on its arguments; an edit that changes what a stored property or an overridable member declares with a type parameter MUST be judged as any change of a layout or of a table is.

#### Scenario: A bound loosened, then a property retyped
- **WHEN** `prism run --watch` runs a program declaring `open class Entity(val id: Int)`, `class Repository<T : Entity>(var last: T)` and `val kept: Repository<Entity> = Repository(Entity(7))`, whose `main` calls four times a function that prints `kept.last.id` and replaces `last` with an `Entity` of the next id; after the first line the bound is changed to `Any` and the uses to `(kept.last as Entity).id`, then after the second `var last: T` is changed to `var last: Entity`
- **THEN** the first edit is applied and the state kept (the second line is `8`), and the second runs `main` again with the line naming the changed layout of `main::Repository` (`7` to `10` follow)

#### Scenario: An override's form changed in a file main does not import
- **WHEN** `lib/base.prism` declares `public open class G<T>(val seed: T) { public open fun pick(x: T, flag: Boolean): T }` and `public interface Src<T> { public fun produce(): T }`, `app/middle.prism` imports it and declares `public open class M : G<Double>(1.5)`, `app/model.prism` declares `public class C : M()` overriding `pick` at `Double` with `super.pick(x, flag) + 1.0` and `public class LongSrc(val n: Long) : Src<Long>`, and `app/main.prism` imports `model` alone, holds a `C` and a `LongSrc` and calls `c.pick(11.5, true)` before and after an edit of a file it does not import, under `--check-allocations`; each edit alone: `pick`'s parameter and result made `Double` in `G` (or, from there, made `T` again); a second type parameter added to `G` (and `M`'s supertype given it); `G`'s bound made `Any`; `Src`'s parameter made `out`; an override of `pick` added to `M`
- **THEN** an edit that changes which form `C.pick` takes (made concrete, made `T` again) or adds an override runs `main` again, naming the classes whose overridable members changed; an edit of type parameters alone (added, bound, variance) is applied and the running `main` goes on; every run prints `12.5` for the call (`24.0` after the override of `M`) and the exit status is 0, no box leaked

#### Scenario: A parameter made nullable under a dispatched call
- **WHEN** `prism run --watch` runs a program declaring `interface Sink<T> { fun put(x: T): Int }`, `class Counted : Sink<Int>` whose override adds `x` to a total, and `val kept: Counted`, whose `main` prints `feed(kept)` twice, `feed` calling `put(2)` through a `Sink<Int>`; after the first line `put`'s parameter is made `T?` and the override's `Int?`, adding `(x ?: 0) * 10`
- **THEN** the edit is applied, since the member's form is a word before and after it (no table changes), and the second line is `22`

### Requirement: A Member or Constructor That Becomes Overloaded
A reload that makes a member function or a constructor overloaded, or leaves one declaration of a name that was, changes its symbol, and MUST say so as it says it of a function, naming the old and the new symbol. When the member is overridable its table key changes, so the reload changes the class's tables and MUST run `main` again ("A Reload That Changes a Class's Tables Runs main Again"); any other member, and a constructor, MUST be applied without running `main` again.

#### Scenario: A private member that becomes overloaded
- **WHEN** `class Counter { var count: Int = 0; fun inc() { step(1) }; private fun step(n: Int) { count += n } }` and a `main` that increments a `Counter` and prints its count in a loop run under an edit that gives `Counter` a second `private fun step(s: String) { count += s.length }` and makes `inc` call `step(10)`
- **THEN** stderr holds `reload: applied main.prism` and then `reload: main::main.Counter.step is now main::main.Counter.step(Int); code already running keeps calling its previous version`, and the counts printed after the reload grow by 10 from the count before it: the object kept its state

#### Scenario: An open member that becomes overloaded
- **WHEN** `open class Counter { var count: Int = 0; open fun step(n: Int) { count += n } }` and a `main` that steps a `Counter` held in a top-level `val` and prints its count in a loop run under an edit that adds `open fun step(s: String) { count += s.length }`
- **THEN** stderr holds `reload: the supertypes or overridable members of main::Counter changed; running main again`, and the lines printed after it come from a fresh program

### Requirement: Library Files Are Never Reloaded
A watch session MUST take the library files its program reaches from the executable, precompiled or not, MUST NOT watch any library file, and MUST NOT reload one. A file on disk under a directory named `prism`, the compiler repository's `library/prism/` included, MUST NOT change what a session runs; a library edit takes effect when `prism` is built again and the session started again.

#### Scenario: Editing the library's sources on disk does nothing
- **WHEN** a Rust test of the watch session runs `app/main.prism`, which imports `/prism/core` and prints `1`, in a workspace that also holds `prism/core.prism` declaring `public fun println(x: Int) {}`, then changes that file, then saves `app/main.prism` printing `2`
- **THEN** stdout is `1` then `2`, the save reloads `app/main.prism` alone, and the session never reads or names the workspace's `prism/core.prism`

### Requirement: A Reload That Changes an Enum Class's Entries Runs main Again
A reload in which an enum class gains, loses, renames or reorders entries, or changes its constructor's properties, MUST run `main` again, printing `reload: the entries of <module>::<Enum> changed; running main again`. A reload that changes only entries' arguments MUST keep the program and initialize the entries' properties again at their next access; held enum values MUST keep naming their entries.

#### Scenario: An entry's argument edited, then an entry added
- **WHEN** `enum class Size(val px: Int) { Small(10), Big(20) }` and a `main` holding `Size.Big` in a top-level value and printing its `px` in a loop run under an edit script that changes `Big(20)` to `Big(30)` and later adds `Huge(40)`
- **THEN** the lines printed after the first edit read `30` from the same running program, and the second edit prints the restart line and runs `main` again

### Requirement: An Object Is Kept Across Reloads That Keep Its Layout
An object's instance MUST be kept across a reload that keeps its class's layout and tables, without running its initializers again, and a reload that changes them MUST run `main` again, as for any class.

#### Scenario: A member edited, the state kept
- **WHEN** `object Counter { var n: Int = 0; fun bump(): Int { n += 1; return n } }` and a `main` printing `Counter.bump()` in a loop run under an edit that makes `bump` add 10
- **THEN** the printed numbers go on from the count reached, by steps of 10 after the edit, with no restart line

### Requirement: A Rust Edit Restarts the Program
On a change of a crate's file, the session MUST rebuild the library while the program runs on; if the Prism files check against the new records it MUST restart the program in a fresh process, with every unchanged Prism unit taken from the cache, and say `watch: rebuilt the Rust library; restarting`, and if not, it MUST report the errors and keep the program. A loaded library MUST NOT be replaced in place.

#### Scenario: A Rust body edit under watch
- **WHEN** a session runs a program that prints `greet("Ada")` and the body of `greet` changes
- **THEN** the session prints the restart line and the new greeting, and recompiles no Prism unit

### Requirement: A Watch Session Reports Unreachable Cycles
A `prism run --watch` session with cycle reporting active MUST report each unreachable reference cycle once on stderr when the program goes idle after activity or on demand: object count, retained bytes, shortest path with property names, and `@Weak` help, freeing nothing and writing no count word. An idle session with no allocation or release since the last pass MUST run no pass, and an object reported once MUST NOT be reported again until freed.

#### Scenario: An unreachable cycle in a watch session is reported once
- **WHEN** a `prism run --watch` session with cycle reporting active creates two objects that only each other keep alive and goes idle
- **THEN** stderr prints one `cycle:` block naming both objects, their creation sites, the property names along the shortest path, and a `= help:` line referencing `@Weak`, and leaves both objects allocated with unchanged count words

#### Scenario: A watch session runs no pass without activity
- **WHEN** a `prism run --watch` session remains idle after a pass with no object allocation or release
- **THEN** no cycle-analysis pass runs and nothing more is printed to stderr

#### Scenario: On-demand cycle report in a watch session
- **WHEN** a `prism run --watch` session closes a screen that leaks a cycle, requests an on-demand `cycles` pass, and then applies a body reload
- **THEN** stderr prints the `cycle:` block once on demand, applies the body reload without crashing or double-reporting, and leaves the cycle objects allocated

### Requirement: A Closure Object Keeps the Descriptor It Was Made With
A closure object made before a reload MUST keep its descriptor, in a module that stays mapped: it MUST be compared, hashed, traced, promoted and released by that descriptor and its capture table. When the reload leaves its lambda's contract as it was, a call MUST run the new code through the slot; when the reload changes what the lambda captures, the object MUST keep calling the code it was made for, and objects the new code builds MUST have the new descriptor.

#### Scenario: A kept lambda whose captures change keeps its version
- **WHEN** a `--watch` session runs an app whose button's `onClick` lambda captures one state, the lambda is edited to capture a second state as well, and the button is clicked before and after the composition recomposes
- **THEN** no click reads a capture the object does not hold, the object made before the reload is released by the descriptor it was made with, and the session ends with nothing live under `--check-allocations`

#### Scenario: A kept lambda whose body changes runs the new body
- **WHEN** a `--watch` session runs an app whose button's `onClick` lambda is `{ n.value += 1 }`, the body is edited to `{ n.value += 10 }` and the button is clicked
- **THEN** the count rises by 10: the object made before the reload calls through its lambda's slot
