# Spec Delta: execution

## ADDED Requirements

### Requirement: Runtime Errors Propagate to the Code That Called the Program
A runtime error that is raised MUST return through the function that raised it and through each of its callers, running no further statement of any of them, until it reaches code of the runtime that called the program: the program's entry, or a boundary of the compose and UI runtimes (`compose`, `ui`). What the program did before the error (output, assignments, state writes) MUST stand.

#### Scenario: An error leaves three functions
- **WHEN** `fun zero(): Int = 0`, `fun inner(): Int { println("inner"); val n = 1 / zero(); println("lost"); return n }`, `fun middle(): Int { val n = inner(); println("lost"); return n }` and `fun main() { println("start"); println(middle()); println("lost") }` run with `--check-allocations`
- **THEN** stdout is `start` and `inner`, stderr is `panic: division by zero` and the location of `1 / zero()`, and the exit status is 101

#### Scenario: An error leaves a closure, a default generator and a top-level initializer
- **WHEN** `fun zero(): Int = 0` is declared and a `main` prints `start` and then runs `apply { 1 / zero() }` with `fun apply(f: () -> Int): Int = f() + 1`, or calls `pick()` with `fun pick(n: Int = 1 / zero()): Int = n`, or prints `V` with `val V: Int = 1 / zero()`, each with `--check-allocations`
- **THEN** each form prints `start`, writes `panic: division by zero` and the location of its division to stderr, and exits with status 101

### Requirement: A Raised Error Frees What Its Frames Hold
Each function a raised error leaves MUST drop every value it holds there, exactly once and newest first, as a `return` at that point would: locals, temporaries, the arguments it owns, owned closure environments, boxes and shares, with their drop hooks. A value moved away before the error MUST NOT be dropped by it. A run that ends with an uncaught error MUST pass the allocation check.

#### Scenario: Hooks run newest first on the way out
- **WHEN** with the `Noisy` of "Locals run their hooks in reverse order", `fun zero(): Int = 0` and `fun work(a: Noisy): Int { val b = Noisy("b"); val c = Noisy("c"); return 1 / zero() }` are declared and `fun main() { val m = Noisy("m"); println(work(Noisy("a"))) }` runs with `--check-allocations`
- **THEN** stdout is `drop c`, `drop b`, `drop a` and `drop m`, one per line, stderr holds only the runtime error, and the exit status is 101

#### Scenario: A moved value is dropped by its new owner only
- **WHEN** with that `Noisy`, `fun zero(): Int = 0`, `fun keep(n: Noisy): Int = 1 / zero()` and `fun main() { val a = Noisy("a"); val b = Noisy("b"); println(keep(a)) }` run with `--check-allocations`
- **THEN** stdout is `drop a` and `drop b`: `keep` drops the value it was given, and `main`, on its way out, drops only `b`

#### Scenario: Every kind of owner is freed
- **WHEN** `struct Todo { val title: String }` and `fun zero(): Int = 0` are declared and `fun main() { val s = "a" + "b"; val xs = listOf("c" + "d", "e" + "f"); val h = Heap(Todo("g" + "h")); val r = Rc(Todo("i" + "j")); val r2 = r.clone(); val n: String? = "k" + "l"; val f: () -> Int = { r2.title.length }; println(f()); println(xs[2]) }` runs with `--check-allocations`
- **THEN** stdout is `2`, stderr holds only `panic: list index 2 out of range for size 2` with its location, and the exit status is 101: nothing is reported as leaked or freed twice

#### Scenario: A value moved in one branch before the error
- **WHEN** with that `Noisy`, `fun zero(): Int = 0`, `fun take(n: Noisy) {}` and `fun work(c: Bool): Int { val a = Noisy("a"); val b = Noisy("b"); if (c) take(a); return 1 / zero() }` are declared, and a `main` prints `work(true)`, or `work(false)`, with `--check-allocations`
- **THEN** the first prints `drop a` and `drop b`, the second `drop b` and `drop a`, and both exit with status 101 and no leak

#### Scenario: Hooks run in a return's order
- **WHEN** with that `Noisy` and `fun zero(): Int = 0`, `fun work(fail: Bool): Int { var a = Noisy("a1"); val b = Noisy("b"); a = Noisy("a2"); val c = Noisy("c"); return if (fail) 1 / zero() else 0 }` is declared and a `main` calls `work(false)` and then `work(true)` with `--check-allocations`
- **THEN** stdout is `drop a1` and the three hooks `work(false)`'s return runs, then `drop a1` and the same three hooks in the same order, and the exit status is 101: the error drops what a `return` there drops, in its order

#### Scenario: An argument that raises beside a moved one
- **WHEN** with that `Noisy`, `fun take(n: Noisy, k: Int): Int = k` and `fun main() { val xs = listOf(1); val a = Noisy("a"); println(take(a, xs[3])) }` run with `--check-allocations`
- **THEN** stdout is `drop a`, stderr holds only `panic: list index 3 out of range for size 1` with its location, and the exit status is 101: `a` was still `main`'s when the element read failed

#### Scenario: A closure that owns a capture built before a raising argument
- **WHEN** `fun run(f: () -> Int, x: Int): Int = f() + x`, `fun boom(x: Int): Int = 10 / x` and `fun main() { val s = "abc" + "d"; println(run({ s.length }, boom(1))); val t = "abcd" + "e"; println(run({ t.length }, boom(0))) }` run with `--check-allocations`
- **THEN** stdout is `14`, stderr holds only `panic: division by zero` with its location, and the exit status is 101: the closure holding `t` was freed once

#### Scenario: A value moved on one branch before a raising call
- **WHEN** `fun take(s: String): Int = s.length`, `fun boom(x: Int): Int = 10 / x` and `fun f(c: Boolean, z: Int): Int { val s = "x" + "y"; var n = 0; if (c) n = take(s); return n + boom(z) }` are declared and `main` prints `f(true, 1)`, `f(false, 1)` and `f(true, 0)` with `--check-allocations`
- **THEN** stdout is `12` and `10`, stderr holds only the division's error, and the exit status is 101: `s`, moved on the path that raises, is not released by `f`

#### Scenario: A destructured value and a raising call
- **WHEN** `struct Pair { val a: String, val b: String }`, that `take` and that `boom` are declared and `fun main() { val (a, b) = Pair("a" + "1", "b" + "2"); val n = take(a); println(n + boom(0) + b.length) }` runs with `--check-allocations`
- **THEN** stderr holds only the division's error and the exit status is 101: `b` is released once and `a`, moved, by `take`

#### Scenario: A closure built before a raising argument
- **WHEN** with the `Noisy` of "Locals run their hooks in reverse order", `fun run(f: () -> Int, x: Int): Int = f() + x` and that `boom`, `fun main() { val n = Noisy("kept"); val m = Noisy("captured"); println(run({ m.name.length }, boom(0))) }` runs with `--check-allocations`
- **THEN** each hook runs once, stderr holds only the division's error, and the exit status is 101

#### Scenario: A replacement through a reference before a raise
- **WHEN** with that `Noisy`, `struct Holder { var n: Noisy }` and `mut fun Holder.change(v: Noisy, z: Int): Int { n = v; return boom(z) }`, `fun main() { var h = Holder(Noisy("first")); println(h.change(Noisy("second"), 1)); println(h.change(Noisy("third"), 0)) }` runs with `--check-allocations`
- **THEN** each of the three values' hooks runs once, stderr holds only the division's error, and the exit status is 101: the write through the receiver moved `v`, which the raise does not release again

#### Scenario: A field dropped before its write and a raise
- **WHEN** with that `Noisy` and `struct Pair { var a: Noisy, var b: Noisy }`, `fun main() { var p = Pair(Noisy("a1"), Noisy("b")); p.a = Noisy("a2"); println(boom(0)) }` runs with `--check-allocations`
- **THEN** stdout is `drop a1` and then the hooks of `a2` and `b`, stderr holds only the division's error, and the exit status is 101: the assignment's drop of a field leaves `p` recorded

#### Scenario: An access held below the protected call
- **WHEN** a headless app's handler holds an access to a remembered struct's list while it reads a top-level value whose initializer divides by zero, and the script clicks it, then a button that assigns the list, then the first again, under `--check-allocations`
- **THEN** each click of the first reports the error with `  uncaught in an event handler`, the assignment is not a conflicting access, and the exit status is 101: the raise ended the accesses of the frames it left, and only those

#### Scenario: A substring out of range is raised
- **WHEN** with that `Noisy`, `fun cut(s: String, end: Int): String { val n = Noisy("cut"); return s.substring(1, end) }` and `fun main() { val m = Noisy("main"); val s = "ab" + "c"; println(cut(s, 3)); println(cut(s, 5)) }` run with `--check-allocations`
- **THEN** stdout is `drop cut`, `bc`, `drop cut` and `drop main`, stderr holds only `panic: string range 1..5 out of range for length 3` and the location of the call, and the exit status is 101: the entry raised after freeing what it made, and the error object, released at `main`, is not reported

#### Scenario: A superclass initializer that raises
- **WHEN** `open class Base(d: Int)` initializes a `Part` property, then `val n: Int = 10 / d`, then another `Part`, `class Derived(d: Int) : Base(d)` adds a `Part` of its own, and `main` makes a thousand `Derived(1)` and then a `Derived(0)` under `--check-allocations`
- **THEN** stderr holds only the division's error and the exit status is 101: the half-built object is released with the part written before the error, and nothing is released for the rest

### Requirement: Fatal Errors End the Program Without Cleanup
The fatal errors MUST end the program where they happen, printed as "Runtime Errors End the Program" states, with status 101, no further code and no drop: out of memory; an error raised in a drop hook, a clone hook, or an `equals` operator that glue or a comparison runs; a stack overflow or a conflicting field access inside glue; composition and UI misuse; event script and display failures. The allocation check MUST NOT run.

#### Scenario: An equals operator that raises inside a list search
- **WHEN** `fun zero(): Int = 0`, `struct Key { val k: Int }` and `operator fun Key.equals(other: &Key): Bool = k / zero() == other.k` are declared and `fun main() { val s = "a" + "b"; val xs = listOf(Key(1)); val key = Key(1); println(xs.contains(key)); println("lost") }` runs with `--check-allocations`
- **THEN** stdout is empty, stderr holds only `panic: division by zero` and the location of `k / zero()`, and the exit status is 101: `s` and `xs` are never freed and no leak is reported

#### Scenario: A clone hook that raises
- **WHEN** `fun zero(): Int = 0`, `struct Tag : Clone { val n: Int }` and `operator fun Tag.clone(): Tag = Tag(n / zero())` are declared and `fun main() { val t = Tag(1); val u = t.clone(); println("lost") }` runs
- **THEN** stderr holds `panic: division by zero` located in the hook, and the exit status is 101

### Requirement: A Top-Level Initializer That Raises Runs Again
When a top-level value's initializer raises, the value MUST stay uninitialized and the error MUST continue in the code whose read ran the initializer. The next read of the value MUST run the initializer again.

#### Scenario: Two reads of a value whose initializer raises
- **WHEN** `fun zero(): Int = 0`, `fun make(): Int { println("init"); return 10 / zero() }` and `val V: Int = make()` are declared, and a headless app composes `Button(onClick = { println(V) }) { Text("read") }` under `--check-allocations` with the script `click "read"` and `click "read"`
- **THEN** stdout is `init` and `init`, stderr holds the division's error twice, each with `  uncaught in an event handler`, and the exit status is 101

### Requirement: The Exit Status of a Run That Reported an Error
When `main` returns after an uncaught error was reported at a boundary where the program went on (`ui`), `prism run` MUST run the end-of-run steps as for any return, the allocation check included, and exit with status 101, or with 102 when the check fails.

#### Scenario: An app that reported an error and was closed
- **WHEN** `fun zero(): Int = 0` is declared and a headless app composes `Button(onClick = { println(1 / zero()) }) { Text("boom") }`, calls `println("after")` once `runApp` returns, and runs under `--check-allocations` with the script `click "boom"`
- **THEN** stdout is `after`, stderr holds `panic: division by zero`, its location and `  uncaught in an event handler`, and the exit status is 101

### Requirement: Injecting an Error
`prism run --inject-error=<n>`, before the file, MUST make the n-th entry into a function of the program, counting `main`'s as the first, raise the runtime error `injected error` located at that function's declaration, and MUST change nothing else. `--inject-error=count` MUST run the program unchanged and then write `inject: <count> function entries` to stderr.

#### Scenario: Injecting at the second entry
- **WHEN** `fun size(s: String): Int = s.length` and `fun main() { val a = "x" + "y"; val n = size("p" + "q") }` run with `prism run --check-allocations --inject-error=2 main.prism`
- **THEN** stderr is `panic: injected error` and the location of the declaration of `size`, and the exit status is 101: `size` freed its argument and `main` freed `a`

#### Scenario: Counting the entries
- **WHEN** the same program runs with `--inject-error=count`
- **THEN** stderr is `inject: 2 function entries`, and the exit status is 0

#### Scenario: Every executable fixture balances under injection
- **WHEN** the fixture suite runs an executable case or an app session with `--check-allocations` and an error injected at its first entry, at its last, and at two entries chosen from the case's name
- **THEN** no run reports a leak, an invalid free or an internal error, or ends on a signal, whatever its status and output

### Requirement: A Raise Never Leaves a Frame of the Runtime
Under `--check-allocations`, before an error unwinds, the runtime MUST check the frames it is about to leave: those of the runtime entry that raised, if any, then only frames of generated code, down to the protected call. A frame of the runtime below a frame of generated code MUST end the program with `panic: internal error: a raise would leave a frame of the runtime` and the name of that frame's function, with status 101.

#### Scenario: A runtime frame between two Prism frames
- **WHEN** a Rust test, with the check armed, calls through the protected call a Rust function that calls a generated function directly, and that function divides by zero
- **THEN** the run ends with `panic: internal error: a raise would leave a frame of the runtime`, naming the Rust function, and no record is released

#### Scenario: The checked suite
- **WHEN** the fixture suite and the example sessions run, each under `--check-allocations`
- **THEN** no run reports that internal error

### Requirement: Errors Are Measured Against Targets
On a release build, a timing benchmark (`error_timing`) MUST report, against figures recorded in it before errors were raised: naive `fib(40)`, a loop of 500 million small calls and a loop of 300 million calls of a function value (within 2% each); a loop that allocates and calls (6%); a protected call that does not raise (50 instructions over a direct call); and an error raised and released through 2 and through 22 frames (20 ns, and 2.5 ns per frame).

#### Scenario: Running the error benchmark
- **WHEN** `cargo test --release -p prism-cli --test error_timing -- --ignored --nocapture` runs on a developer machine
- **THEN** it prints each program's instructions, the fewest of 16 runs, beside the figure recorded with errors fatal and its target, with its fastest time; the protected call's cost in instructions; the raise's figures as the fastest of 16 rounds; and fails on a figure only when `PRISM_ASSERT_TIMING=1` is set

## RENAMED Requirements

- FROM: `### Requirement: Conflicting Field Accesses End the Program`
- TO: `### Requirement: Conflicting Field Accesses Are Runtime Errors`

- FROM: `### Requirement: State Errors End the Program Where They Happen`
- TO: `### Requirement: State Errors Are Located Where They Happen`

## MODIFIED Requirements

### Requirement: Runtime Errors End the Program
A runtime error that reaches the program's entry, and a fatal one where it happens, MUST flush the program's output, write `panic: <message>` and then `  at <path>:<line>:<column>` to stderr, where the path is the file's path relative to the workspace root and the position is that of the failing operation, and end the run with status 101. No further code of the program MUST run. "out of memory", "stack overflow" raised inside glue, and composition misuse (compose) MUST write no location line.

#### Scenario: Runtime error location
- **WHEN** `app/main.prism` declares `fun zero(): Int = 0` on line 2 and `fun main() { val a = 1; println(a / zero()) }` on line 3, with `a / zero()` starting at column 33
- **THEN** stderr is exactly `panic: division by zero` and `  at app/main.prism:3:33`, each followed by a newline

#### Scenario: A composition misuse has no location
- **WHEN** `import /prism/composer` and `fun main() { val c = startComposition { k -> endGroup(k) } }` run
- **THEN** stderr is exactly `panic: composition misuse: end of a group that was not started` and a newline, with no location line

### Requirement: A Runtime Error Under Watch Ends Only the Run
Under `prism run --watch`, a runtime error that ends the run MUST be reported as "Runtime Errors End the Program" states, and MUST end the program's run instead of the process: no further code of the run runs, and the watch session continues (`hot-reload`).

#### Scenario: A runtime error under watch
- **WHEN** `prism run --watch --edits edits app/main.prism` runs the program of "Runtime error location", with an edit script whose only step is `after exit` and fixes `zero` to return `1`
- **THEN** stderr holds `panic: division by zero` and `  at app/main.prism:3:33`, then `watch: the program stopped with a runtime error; waiting for changes`, and the program runs again

### Requirement: Stack Overflow Is a Runtime Error
A program whose calls nest deeper than its stack allows MUST raise the runtime error "stack overflow" at the declaration of the function being entered, which propagates as any raised error and leaves the stack usable afterwards. When the stack runs out inside drop, clone or equality glue the error MUST be fatal and have no location. A program MUST get a stack of the same size on every platform.

#### Scenario: Unbounded recursion
- **WHEN** `fun deep(n: Int): Int = 1 + deep(n + 1)` is declared and `fun main() { println(1); println(deep(0)) }` runs
- **THEN** stdout holds `1` and a newline, stderr holds `panic: stack overflow` and the location of the declaration of `deep`, and the exit status is 101

#### Scenario: Dropping a structure deeper than the stack
- **WHEN** `struct Node { val next: Heap<Node>? }` is declared and `fun main() { var list: Heap<Node>? = null; var i = 0; while (i < 1000000) { list = Heap(Node(list)); i += 1 }; println(i) }` runs
- **THEN** stdout holds `1000000` and a newline, stderr holds exactly `panic: stack overflow` and a newline, and the exit status is 101

#### Scenario: Unbounded recursion in an event handler
- **WHEN** `fun deep(n: Int): Int = 1 + deep(n + 1)` is declared and a headless app composes `Button(onClick = { println(deep(0)) }) { Text("deep") }` and `Button(onClick = { println("ok") }) { Text("ok") }` under `--check-allocations`, with the script `click "deep"`, `click "ok"`, `click "deep"` and `click "ok"`
- **THEN** stdout is `ok` and `ok`, stderr holds `panic: stack overflow`, the location of the declaration of `deep` and `  uncaught in an event handler`, twice, and the exit status is 101

### Requirement: Allocation Checking
With the option `--check-allocations` before the file, `prism run` MUST track every allocation of the program; without it nothing MUST be tracked. When `main` returns, allocations still live that no top-level value owns MUST be reported, after the output is flushed, as `allocation check: allocations still live at exit: <n> (<b> bytes)` on stderr, and the program MUST exit with status 102. A run ending with an uncaught error MUST be checked the same way; one ending with a fatal error MUST NOT.

#### Scenario: A program that frees what it allocates
- **WHEN** `prism run --check-allocations main.prism` runs on `fun main() { val s = "a" + "b"; println(s) }`
- **THEN** it prints `ab`, writes nothing to stderr and exits with status 0

#### Scenario: A leak is reported
- **WHEN** a program run with `--check-allocations` returns from `main` while one allocation of 5 bytes, owned by no top-level value, is still live
- **THEN** stderr holds `allocation check: allocations still live at exit: 1 (5 bytes)` and the exit status is 102

#### Scenario: A runtime error is not checked
- **WHEN** `prism run --check-allocations main.prism` runs on `fun zero(): Int = 0`, `struct Bomb { val n: Int }`, `operator mut fun Bomb.drop() { println(n / zero()) }` and `fun main() { val s = "a" + "b"; val b = Bomb(1) }`
- **THEN** stderr holds only the runtime error, raised in the hook and so fatal, and the exit status is 101: `s` is never freed and no leak is reported

#### Scenario: An uncaught error is checked
- **WHEN** `prism run --check-allocations main.prism` runs on `fun zero(): Int = 0` and `fun main() { val s = "a" + "b"; println(1 / zero()) }`
- **THEN** stderr holds only the runtime error, and the exit status is 101: `main` freed `s` on its way out, and the check found nothing live

### Requirement: A Run After a Stopped Run Allocates Anew
Under `prism run --watch`, a run that a runtime error, fatal or not, or `exitProcess` ended MUST leave the allocator usable: the next run allocates and frees as a first run does, and its allocation check counts only its own allocations, not those the stopped run never freed.

#### Scenario: A run after a runtime error passes the allocation check
- **WHEN** `fun zero(): Int = 0` and `fun main() { var kept = listOf<String>(); for (i in 0..<2000) { kept.add("item " + i.toString()) }; println(kept.size); println(1 / zero()) }` run with `--check-allocations` under `after exit: edit main.prism main.prism.v2`, where `zero` returns `1`
- **THEN** stdout is `2000`, then `2000` and `1`, and stderr holds the runtime error, then `watch: the program stopped with a runtime error; waiting for changes`, `watch: running main again` and `watch: main returned with status 0; waiting for changes`

#### Scenario: An app's run after a runtime error passes the allocation check
- **WHEN** an app whose `Screen` remembers `mutableStateListOf<String>()` and shows, in a `Column`, three buttons and a `Text` per name (`fill` adds 300 names, `go` runs `val b = Bomb(1)` and adds `"last"`, and `count` prints the list's size), with `fun zero(): Int = 0`, `struct Bomb { val n: Int }` and `operator mut fun Bomb.drop() { val q = n / zero() }`, runs headless with `--check-allocations` and the script `click "fill"`, `click "count"`, `click "go"`, `click "fill"` and `click "count"`, under `after exit: edit main.prism main.prism.v2`, where `zero` returns `1`
- **THEN** stdout is `300`, then `300` and `601`, and stderr holds the runtime error, fatal since a hook raised it, then `watch: the program stopped with a runtime error; waiting for changes`, `watch: running main again` and `watch: main returned with status 0; waiting for changes`

### Requirement: List Indices Are Checked
An element access, `removeAt(i)` or `insert(i, e)` whose index is outside `0..<size` (for `insert`, outside `0..size`) MUST raise the runtime error "list index <i> out of range for size <n>", located at the access or the call, after the operands of the access or the call are evaluated and before the list changes. `removeLast()` on an empty list MUST raise the runtime error "removeLast() on an empty list".

#### Scenario: A list index out of range
- **WHEN** `fun main() { val xs = listOf(1, 2, 3); println(xs[0]); println(xs[3]) }` runs
- **THEN** stdout holds `1` and a newline, stderr holds `panic: list index 3 out of range for size 3` and the location of `xs[3]`, and the exit status is 101

#### Scenario: Negative indices and bad removals
- **WHEN** `fun main() { var xs = listOf(1); xs.removeAt(-1) }`, `fun main() { var xs = listOf(1); xs.insert(2, 5) }` or `fun main() { var xs = listOf<Int>(); xs.removeLast() }` runs
- **THEN** stderr holds `panic: list index -1 out of range for size 1`, `panic: list index 2 out of range for size 1` or `panic: removeLast() on an empty list` respectively, with the call's location, and the exit status is 101

### Requirement: A Failed Cast Is a Runtime Error
A cast `e as T` of a word that does not hold a `T` MUST raise the runtime error `class cast: <found> cannot be cast to <type>`, located at the cast, where `<found>` is `null`, the name of the type of the number, character or boolean held, or the name of the object's type. A cast to a nullable type MUST accept `null`. This is the error that becomes Kotlin's `ClassCastException` when errors become exceptions.

#### Scenario: Casting a word to another type
- **WHEN** `struct Todo { val id: Int }` is declared and a `main` prints `before` and then runs `val x: Any = 'c'; println(x as Double)`, or `val y: Any? = null; println(y as Char)`, or `val z: Any = Rc(Todo(1)); println(z as Double)`, or `val w: Any = 1.5; println((w as Rc<Todo>).id)`
- **THEN** stdout holds `before` and a newline, stderr holds `panic: class cast: Char cannot be cast to Double`, `panic: class cast: null cannot be cast to Char`, `panic: class cast: main::Todo cannot be cast to Double` or `panic: class cast: Double cannot be cast to Rc<main::Todo>` respectively, with the location of the cast, and the exit status is 101

#### Scenario: A cast to a nullable type accepts null
- **WHEN** `fun main() { val y: Any? = null; val c = y as Char?; println(c == null); val d = y as? Double; println(d ?: 0.5) }` runs with `--check-allocations`
- **THEN** it prints `true` and `0.5` and exits with status 0

### Requirement: Conflicting Field Accesses Are Runtime Errors
A conflicting access to a guarded field (references, "Writes of Guarded Fields Are Exclusive Accesses") MUST raise the runtime error `field accessed while borrowed`, located at the access that failed, which uncaught ends the program with status 101 ("Runtime Errors End the Program"). Each frame the error leaves MUST end the accesses it holds. A program whose accesses never conflict MUST run as it would without them and free every value once.

#### Scenario: Location of a conflicting write
- **WHEN** `app/main.prism` declares `struct Bag { var items: List<String> }` and `fun clear(a: &Bag, b: &Bag) { for (s in a.items) { b.items = listOf() } }`, with `b.items` starting at line 9, column 52, and `main` calls `clear(bag, bag)`
- **THEN** stderr is exactly `panic: field accessed while borrowed` and `  at app/main.prism:9:52`, each followed by a newline, and the exit status is 101

#### Scenario: Model objects changed through references
- **WHEN** a program declares `struct Todo { val id: Int, var title: String, var done: Bool }` and `fun Todo.toggle() { done = !done }`, `fun Todo.rename(t: String) { title = t }`, builds `val todos = listOf(Todo(1, "a", false), Todo(2, "b", false))`, runs `for (t in todos) { t.toggle() }`, `todos[1].rename("c")` and prints each item's title and `done` with `--check-allocations`
- **THEN** stdout is `a true` and `c true`, one per line, and the exit status is 0

#### Scenario: A conflict in an event handler ends its accesses
- **WHEN** `struct Bag { var items: List<String> }` is declared and a headless app remembers `Bag(listOf("a"))` as `bag` and composes `Button(onClick = { for (s in bag.items) { bag.items = listOf() } }) { Text("clear") }` and `Button(onClick = { bag.items = listOf("b", "c"); println(bag.items.size) }) { Text("set") }` under `--check-allocations`, with the script `click "clear"` and `click "set"`
- **THEN** stdout is `2`, stderr holds `panic: field accessed while borrowed`, the location of the write in the loop and `  uncaught in an event handler`, once, and the exit status is 101: the access the loop held ended with its handler

### Requirement: State Errors Are Located Where They Happen
The runtime errors of state, `state written during composition` and `state created during composition outside remember`, raised by the state library, and `field accessed while borrowed` for its values, MUST be raised with the location of the program's access, write or creation that failed, and uncaught MUST end the program as every runtime error does (execution, "Runtime Errors End the Program").

#### Scenario: Location of a write during composition
- **WHEN** `main.prism` declares `val Count: MutableState<Int> = mutableStateOf(0)`, `fun bump() { Count.value = 1 }` with the write on line 8 at column 5, and `compose fun Screen() { bump() }`, and `fun main() { val c = composition { Screen() } }` runs
- **THEN** stderr is exactly `panic: state written during composition` and `  at main.prism:8:5`, each followed by a newline, and the exit status is 101

#### Scenario: Location of a creation during composition
- **WHEN** `app/main.prism` creates a state during a pass outside `remember` with `val s = mutableStateOf(0)` in a composable on line 10, `mutableStateOf(0)` starting at column 13
- **THEN** stderr is exactly `panic: state created during composition outside remember` and `  at app/main.prism:10:13`, each followed by a newline, and the exit status is 101

### Requirement: Reading an Uninitialized Property Is a Runtime Error
A checked read of a property that construction has not initialized MUST raise the runtime error `uninitialized property: '<name>' of <module>::<Class> was read before it was initialized`, located at the read, which uncaught ends the program with status 101 ("Runtime Errors End the Program"). In a body annotated `@TrackCaller` the location MUST be the one the body received.

#### Scenario: The error and its location
- **WHEN** `main.prism` declares `class Greeting { val length: Int = size(); val text: String = "hello"; fun size(): Int = text.length }` on line 1 and `fun main() { println(Greeting().length) }` on line 2, and runs
- **THEN** stdout is empty, stderr is `panic: uninitialized property: 'text' of main::Greeting was read before it was initialized` and `  at main.prism:1:` followed by the column of `text` in `size`, and the exit status is 101
