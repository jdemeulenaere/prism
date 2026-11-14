## ADDED Requirements

### Requirement: Objects Are Destroyed One at a Time
Destruction of shared values MUST NOT nest. A shared value that has something to drop, whose last share is dropped while another one is being destroyed (during its drop hook or the drop of its parts), MUST be destroyed right after it, in the order in which their last shares were dropped, and all of them before the drop that began the first returns. So dropping shares that hold each other in a chain of any length MUST NOT overflow the stack.

#### Scenario: Dropping a long chain of shares
- **WHEN** `struct Node { val next: Rc<Node>? }` is declared and `fun main() { var list: Rc<Node>? = null; var i = 0; while (i < 1000000) { list = Rc(Node(list)); i += 1 }; println(i) }` runs with `--check-allocations`
- **THEN** stdout holds `1000000` and a newline, stderr is empty and the exit status is 0

#### Scenario: Shared values are destroyed after their holder, in order
- **WHEN** `struct Node { val name: String, val first: Rc<Node>?, val second: Rc<Node>? }` and `operator mut fun Node.drop() { println("drop $name") }` are declared and `fun main() { val d = Rc(Node("d", null, null)); val b = Rc(Node("b", d, null)); val c = Rc(Node("c", null, null)); val a = Rc(Node("a", b, c)); println("end") }` runs with `--check-allocations`
- **THEN** it prints `end`, `drop a`, `drop b`, `drop c` and `drop d`, and exits with status 0: `d`, held by `b`, waits for `c`, whose last share was dropped first

#### Scenario: A share dropped inside a hook waits for the hook's object
- **WHEN** `struct Noisy { val name: String }`, `operator mut fun Noisy.drop() { println("drop $name") }`, `fun make() { val t = Rc(Noisy("temp")) }`, `struct Outer { val inner: Rc<Noisy> }` and `operator mut fun Outer.drop() { make(); println("hook") }` are declared and `fun main() { val o = Rc(Outer(Rc(Noisy("inner")))); println("end") }` runs with `--check-allocations`
- **THEN** it prints `end`, `hook`, `drop temp` and `drop inner`, and exits with status 0

#### Scenario: A hook of a value that is not shared destroys what it drops at once
- **WHEN** the declarations of "A share dropped inside a hook waits for the hook's object" are used with `fun main() { val o = Outer(Rc(Noisy("inner"))); println("end") }`, run with `--check-allocations`
- **THEN** it prints `end`, `drop temp`, `hook` and `drop inner`, and exits with status 0: `o` is not a shared value, so nothing is being destroyed when `make` drops its share

### Requirement: Objects That Need No Drop Are Freed at Once
An object whose type descriptor has no drop entry runs no code when its last share is dropped: it holds nothing to release and has no hook, so nothing can observe when it goes. The runtime MUST free it before the release that dropped the last share returns, even while another object is being destroyed, and MUST NOT make it wait for that destruction.

#### Scenario: An object without a drop entry is freed at once
- **WHEN** a Rust test of the runtime releases, under the allocation check, the only reference to an object whose drop entry releases the only reference to an object without a drop entry, and then the only reference to an object with a recording drop entry
- **THEN** the first of the two is no longer a live allocation when its release returns, inside the holder's drop entry, the second is still live when that entry returns, its own drop entry runs once afterwards, and no allocation is live at the end

### Requirement: Leaked Objects Are Reported With Their Type and Creation Site
Under `--check-allocations`, objects still live when `main` returns MUST be listed after the line of live allocations: `allocation check: objects still live at exit: <n>`, then one line per type and creation site, `  <type>, created at <file>:<line>:<column>: <count>`, sorted by type name and then site, at most 20, then `  ... and <k> more`. The site MUST be where the share was constructed, or the call of the `@TrackCaller` function that constructed it.

#### Scenario: A leaked object names its type and creation site
- **WHEN** `main.prism` declares `struct Model { var n: Int, var onChange: (() -> Unit)? }` and `fun main() { val m = Rc(Model(1, null)); m.onChange = { println(m.n) }; println("end") }`, `Rc(Model(1, null))` starting at line 8, column 13, and runs with `--check-allocations`
- **THEN** stdout is `end`, stderr is exactly `allocation check: allocations still live at exit: 1 (48 bytes)`, `allocation check: objects still live at exit: 1` and `  main::Model, created at main.prism:8:13: 1`, one per line, and the exit status is 102: the closure's environment holds the share and is not traced, so no cycle is listed

#### Scenario: A state names the call that created it
- **WHEN** `main.prism` declares `struct Model { var me: Rc<Model>?, val count: MutableState<Int> }` and `fun main() { val m = Rc(Model(null, mutableStateOf(0))); m.me = m.clone(); println("end") }`, `Rc(` starting at line 9, column 13 and `mutableStateOf(0)` at column 28, and runs with `--check-allocations` and `import /prism/compose/runtime`
- **THEN** stderr holds, in this order, `allocation check: objects still live at exit: 2`, `  Int, created at main.prism:9:28: 1` and `  main::Model, created at main.prism:9:13: 1`, names no file of the library, and the exit status is 102

#### Scenario: Leaked objects are grouped and the list is cut
- **WHEN** a Rust test of the runtime leaves live, under the allocation check, three objects of the type `A` made at one site and one object of each of 22 other types whose names sort after `A`, and takes the finish report
- **THEN** the report holds `allocation check: objects still live at exit: 25`, the line of `A` ending in `: 3` first, 19 more lines in order of type name, and then `  ... and 3 more`

### Requirement: Objects Made by Foreign Code Are Reported
An object allocated through the runtime table MUST be reported like any other, by its descriptor's name and by the site its library gave, which is a place in that library's own source. An object allocated without a site MUST be listed as `  <type>, created by foreign code: <count>`, after the lines of its type that have a site.

#### Scenario: A leak of a foreign object names it
- **WHEN** a Rust test of the runtime allocates through the runtime table, under the allocation check, one object of a descriptor named `demo::Store` with the site `src/store.rs:3:9` and one without a site, releases neither and takes the finish report
- **THEN** the report holds `allocation check: objects still live at exit: 2`, `  demo::Store, created at src/store.rs:3:9: 1` and `  demo::Store, created by foreign code: 1`, in this order

### Requirement: References Held by Foreign Code Are Reported
Under `--check-allocations`, a reference taken through the table's `hold` entry MUST be recorded with its label until `unhold` gives it up. For objects still live when `main` returns, the report MUST add, after the objects and before the cycles, `allocation check: references held by foreign code: <n>` and one line per type, site and label, `  <type>, created at <site>, held by <label>: <count>`, sorted, at most 20, then `  ... and <k> more`.

#### Scenario: A reference foreign code still holds
- **WHEN** a Rust test of the runtime allocates an object of a descriptor named `main::Model` with the site `main.prism:8:13`, under the allocation check, holds it twice with the label `todo::Store` and once with `todo::Sync`, gives up the latter with `unhold`, releases its own reference and takes the finish report
- **THEN** the report holds `allocation check: objects still live at exit: 1`, `  main::Model, created at main.prism:8:13: 1`, `allocation check: references held by foreign code: 2` and `  main::Model, created at main.prism:8:13, held by todo::Store: 2`, in this order, and no line naming `todo::Sync`

### Requirement: An Object Is Used Only on the Thread That Made It
Under `--check-allocations`, the check MUST record the thread that allocated each object, and the runtime table's `retain`, `release`, `hold` and `unhold` entries MUST end the program with `allocation check: an object was used on another thread than its own` and status 102 when another thread calls them for it. Without the option they MUST NOT check.

#### Scenario: A release on another thread is reported
- **WHEN** a Rust test of the runtime allocates an object through the runtime table, under the allocation check, and calls the table's `release` for it on a thread it spawns
- **THEN** stderr holds `allocation check: an object was used on another thread than its own`, the object's drop entry never ran, and the exit status is 102

### Requirement: Reference Cycles Are Reported
When objects still live hold each other, which the check finds by calling each one's trace entry, it MUST add `allocation check: reference cycles: <c>` and one line per cycle, in order of their first-made objects: a shortest path from that object back to itself, `  <type> (<file>:<line>:<column>) -> ...`, ending with that object again. A path MUST be cut after 8 objects with ` -> ...`, and the list after 10 cycles with `  ... and <k> more`.

#### Scenario: A cycle of two objects and what they hold
- **WHEN** `main.prism` declares `struct Leaf { val id: Int }` and `struct Node { val leaf: Rc<Leaf>, var other: Rc<Node>? }`, and its `main` runs `val a = Rc(Node(Rc(Leaf(1)), null))` on line 7, `val b = Rc(Node(Rc(Leaf(2)), a.clone()))` on line 8 and `a.other = b.clone()`, the outer `Rc(` starting at column 13 and the inner ones at column 21, with `--check-allocations`
- **THEN** stderr is exactly `allocation check: allocations still live at exit: 4 (112 bytes)`, `allocation check: objects still live at exit: 4`, `  main::Leaf, created at main.prism:7:21: 1`, `  main::Leaf, created at main.prism:8:21: 1`, `  main::Node, created at main.prism:7:13: 1`, `  main::Node, created at main.prism:8:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:7:13) -> main::Node (main.prism:8:13) -> main::Node (main.prism:7:13)`, one per line, and the exit status is 102: the leaves are held by the cycle and are no part of it

#### Scenario: Long paths and many cycles are cut
- **WHEN** a Rust test of the runtime leaves live, under the allocation check, a ring of 12 objects each holding the next, made in ring order, and then 11 objects each holding itself, and takes the finish report
- **THEN** the report holds `allocation check: reference cycles: 12`, a first line naming the first 8 objects of the ring and ending in ` -> ...`, nine lines of one object each, and then `  ... and 2 more`

## MODIFIED Requirements

### Requirement: Shared Values Are Freed After Their Last Share
A value in an `Rc` MUST be dropped exactly once, with its hooks, when its last share is dropped or right after the destruction in which that happens, wherever the shares are held (locals, fields, list elements, closures, nullables, top-level values), and its allocation freed. A cycle of shares MUST NOT be freed, and `--check-allocations` MUST report its allocations, its objects and the cycle.

#### Scenario: Shares held by a list and a closure
- **WHEN** a program declares `struct Todo { val title: String }` with `operator mut fun Todo.drop() { println("drop $title") }`, builds `val t = Rc(Todo("a"))`, `val xs = listOf(t.clone(), t.clone())` and `val f = { println(t.title) }`, then prints `"start"`, calls `f()` and returns, with `--check-allocations`
- **THEN** stdout is `start`, `a` and `drop a`, one per line, and the exit status is 0

#### Scenario: A cycle is reported as a leak
- **WHEN** `main.prism` declares `struct Node { var next: Rc<Node>? }` and runs `val a = Rc(Node(null)); a.next = a.clone()` in `main`, `Rc(Node(null))` starting at line 6, column 13, with `--check-allocations`
- **THEN** stderr is exactly `allocation check: allocations still live at exit: 1 (24 bytes)`, `allocation check: objects still live at exit: 1`, `  main::Node, created at main.prism:6:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:6:13) -> main::Node (main.prism:6:13)`, one per line, and the exit status is 102

#### Scenario: Shares in nullables and top-level values
- **WHEN** a program declares `struct Counter { var n: Int }` and `val GLOBAL = Rc(Counter(5))`, and its `main` runs `GLOBAL.n += 1; val g: Rc<Counter>? = GLOBAL.clone(); val none: Rc<Counter>? = null; println(GLOBAL.n + (g?.n ?: 0) + (none?.n ?: 100))` with `--check-allocations`
- **THEN** stdout is `112`, and the exit status is 0: the top-level share is dropped by the allocation check with the others
