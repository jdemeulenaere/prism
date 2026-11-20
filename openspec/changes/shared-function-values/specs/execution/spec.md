# Spec Delta: execution

## ADDED Requirements

### Requirement: The Leak Report Follows Closures
Under `--check-allocations`, a closure object still live when `main` returns MUST be listed among the leaked objects by its function type and the place its lambda is written, and what it captures MUST be found through it, so that a cycle through a lambda is reported as a cycle.

#### Scenario: A callback stored in the object it captures
- **WHEN** `class Model { var n: Int = 0; var onDone: (() -> Unit)? = null }` is declared and `fun main() { val m = Model(); m.onDone = { m.n += 1 } }` runs with `--check-allocations`
- **THEN** stderr holds `allocation check: objects still live at exit: 2`, a line for `() -> Unit` created at the lambda, a line for `main::Model`, `allocation check: reference cycles: 1` and the path `main::Model (...) -> () -> Unit (...) -> main::Model (...)`, and the exit status is 102: the lambda is written to the model from outside it, so it is no part of the model (`function-values`)

## MODIFIED Requirements

### Requirement: Leaked Objects Are Reported With Their Type and Creation Site
Under `--check-allocations`, objects still live when `main` returns MUST be listed after the line of live allocations: `allocation check: objects still live at exit: <n>`, then one line per type and creation site, `  <type>, created at <file>:<line>:<column>: <count>`, sorted by type name and then site, at most 20, then `  ... and <k> more`. The site MUST be where the share was constructed, the call of the `@TrackCaller` function that constructed it, or, for a closure object, where its lambda is written.

#### Scenario: A leaked object names its type and creation site
- **WHEN** `main.prism` declares `struct Model { var n: Int, var onChange: (() -> Unit)? }` and `fun main() { val m = Rc(Model(1, null)); m.onChange = { println(m.n) }; println("end") }`, `Rc(Model(1, null))` starting at line 8, column 13 and the lambda at line 9, column 18, and runs with `--check-allocations`
- **THEN** stdout is `end`, stderr is exactly `allocation check: allocations still live at exit: 2 (56 bytes)`, `allocation check: objects still live at exit: 2`, `  () -> Unit, created at main.prism:9:18: 1`, `  main::Model, created at main.prism:8:13: 1`, `allocation check: reference cycles: 1` and `  main::Model (main.prism:8:13) -> () -> Unit (main.prism:9:18) -> main::Model (main.prism:8:13)`, one per line, and the exit status is 102: the closure object holds the share and is traced

#### Scenario: A state names the call that created it
- **WHEN** `main.prism` declares `struct Model { var me: Rc<Model>?, val count: MutableState<Int> }` and `fun main() { val m = Rc(Model(null, mutableStateOf(0))); m.me = m.clone(); println("end") }`, `Rc(` starting at line 9, column 13 and `mutableStateOf(0)` at column 28, and runs with `--check-allocations` and `import /prism/compose/runtime`
- **THEN** stderr holds, in this order, `allocation check: objects still live at exit: 2`, `  Int, created at main.prism:9:28: 1` and `  main::Model, created at main.prism:9:13: 1`, names no file of the library, and the exit status is 102

#### Scenario: Leaked objects are grouped and the list is cut
- **WHEN** a Rust test of the runtime leaves live, under the allocation check, three objects of the type `A` made at one site and one object of each of 22 other types whose names sort after `A`, and takes the finish report
- **THEN** the report holds `allocation check: objects still live at exit: 25`, the line of `A` ending in `: 3` first, 19 more lines in order of type name, and then `  ... and 3 more`

### Requirement: Function Values Are Held, Moved and Dropped Like Other Values
A function value MUST be storable in a struct field, an enum payload, a nullable, a local, a property, a collection or a top-level `val`, and given and returned like any object: every holder shares one closure object. Calling it through any holder MUST run the same closure, and its last holder's release MUST release whatever it captured exactly once.

#### Scenario: A struct holding a function value
- **WHEN** `struct Task { val name: String, val run: () -> Int }` and `fun start(t: &Task): Int = t.run()` are declared and `fun main() { val t = Task("a".clone(), { 42 }); println(start(t)); val u = t; println(u.run()) }` runs with `--check-allocations`
- **THEN** it prints `42` twice, reports no live allocation and exits with status 0

#### Scenario: A nullable function value
- **WHEN** `fun call(f: (() -> Int)?): Int { val g = f ?: { 0 }; return g() }` is declared and `fun main() { println(call(null)); val f: () -> Int = { 5 }; println(call(f)) }` runs
- **THEN** it prints `0` and then `5`

#### Scenario: A function value in a top-level value
- **WHEN** `fun double(n: Int): Int = n * 2`, `val TWICE: (Int) -> Int = double`, `val SEVEN: () -> Int = { 7 }` and `fun main() { println(TWICE(4)); println(TWICE(5)); println(SEVEN()) }` are declared and run with `--check-allocations`
- **THEN** it prints `8`, `10` and `7`, reports no live allocation and exits with status 0

#### Scenario: Function values returned from a function
- **WHEN** `fun pick(big: Bool): (Int) -> Int { if (big) return { n -> n * 100 }; return { n -> n + 1 } }` is declared and `fun main() { val f = pick(true); val g = pick(false); println(f(2)); println(g(2)) }` runs
- **THEN** it prints `200` and then `3`

#### Scenario: Two holders of one lambda
- **WHEN** `class Row(val onClick: () -> Int)` is declared and `fun main() { val s = "a" + "b"; val f = { s.length }; val a = Row(f); val b = Row(f); println(a.onClick() + b.onClick() + f()) }` runs with `--check-allocations`
- **THEN** it prints `6`, reports no live allocation and exits with status 0

### Requirement: Owned Environments Are Freed Exactly Once
A closure object on the heap MUST be freed exactly once, with its last reference: at the end of its last holder's scope, when the variable holding it is assigned another value, or with the object, struct, enum, box, collection or nullable holding it, and what it captured MUST be released with it. A closure in a frame or a static one MUST be freed by nothing.

#### Scenario: Reassigning a variable frees the old environment
- **WHEN** `fun make(s: String): () -> Int = { s.length }` and `fun main() { var h = make("a" + "b"); println(h()); h = make("cde"); println(h()) }` run with `--check-allocations`
- **THEN** it prints `2` and then `3`, reports no live allocation and exits with status 0

#### Scenario: A closure kept past its binding's block
- **WHEN** `fun main() { var h: () -> Int = { 0 }; var i = 0; while (i < 3) { val s = "a" + i.toString(); h = { s.length + 10 }; i += 1 }; println(h()) }` runs with `--check-allocations`
- **THEN** it prints `12`, reports no live allocation and exits with status 0

#### Scenario: A dropped struct frees its handler
- **WHEN** `struct Item { val name: String, val onSelect: () -> Int }` and `fun item(name: String): Item { val n = name.clone(); return Item(name, { n.length }) }` are declared and `fun main() { val a = item("x" + "yz"); println(a.onSelect()); val b = item("w"); println(b.name) }` run with `--check-allocations`
- **THEN** it prints `3` and then `w`, reports no live allocation and exits with status 0

## REMOVED Requirements

### Requirement: Objects Held Through Stored Function Values Are Listed Without a Cycle
**Reason**: Closure objects are traced, so the cycle is found and reported ("The Leak Report Follows Closures").
**Migration**: None.
