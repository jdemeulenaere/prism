## ADDED Requirements

### Requirement: A Development Session Reports a Cycle When It Becomes Unreachable
A `prism run --watch` session and a checked run MUST report, when the program goes idle after activity and at exit, each set of objects that only each other keep alive: once, with the types, the creation sites, the property each step of a shortest path goes through, and a reference to mark `@Weak`. The report MUST free nothing and MUST write no count.

#### Scenario: A parent link written without a marker
- **WHEN** a session's screen builds a comment whose reply holds it through `val parent: Comment?`, and the screen closes
- **THEN** within a second of the session going idle, stderr has a `cycle:` line, the path `main::Comment … .replies -> … .parent -> main::Comment …`, and a help line that names `parent` and `@Weak`; and the objects are still allocated

#### Scenario: A callback in a state held by its owner
- **WHEN** a session's screen holds a model with `val action: MutableState<(() -> Unit)?> = mutableStateOf(null)` storing a lambda that captures `this`, and the screen closes
- **THEN** within a second of the session going idle, stderr has a `cycle:` line, the path naming `() -> Unit` and `.this ->`, and a help line suggesting `'@Weak { ... }'`; and clearing `action.value = null` before closing leaves nothing live and prints nothing

#### Scenario: Two models that name each other
- **WHEN** a session's screen builds `ModelA` and `ModelB` holding each other through `var peer`, and the screen closes
- **THEN** within a second of the session going idle, stderr has a `cycle:` line, the path through `.peer ->`, and a help line naming `'peer'` and `'@Weak'`; and clearing `peer = null` before closing leaves nothing live and prints nothing

#### Scenario: Reported once
- **WHEN** the session goes idle again with nothing allocated or released in between
- **THEN** no pass runs and nothing is printed

#### Scenario: A run without the report
- **WHEN** the same program runs with neither `--watch` nor `--check-allocations`
- **THEN** it executes the instructions it executed before this requirement existed

## MODIFIED Requirements

### Requirement: Reference Cycles Are Reported
When unreachable live objects hold each other, found from counts and trace entries without writing any count, the check MUST add `allocation check: reference cycles: <c>` and one line per cycle, ordered by first-made object: a shortest path back to itself, `  <type> (<file>:<line>:<column>) .<property> -> ...` (omitting ` .<property>` when unnamed), ending with that object again. Paths MUST be cut after 8 objects with ` -> ...`, and the list after 10 cycles with `  ... and <k> more`.

#### Scenario: A cycle of two objects and what they hold
- **WHEN** `main.prism` declares `struct Leaf { val id: Int }` and `struct Node { val leaf: Rc<Leaf>, var other: Rc<Node>? }`, and its `main` runs `val a = Rc(Node(Rc(Leaf(1)), null))` on line 7, `val b = Rc(Node(Rc(Leaf(2)), a.clone()))` on line 8 and `a.other = b.clone()`, the outer `Rc(` starting at column 13 and the inner ones at column 21, with `--check-allocations`
- **THEN** stderr is exactly `allocation check: allocations still live at exit: 4 (112 bytes)`, `allocation check: objects still live at exit: 4`, `  main::Leaf, created at main.prism:7:21: 1`, `  main::Leaf, created at main.prism:8:21: 1`, `  main::Node, created at main.prism:7:13: 1`, `  main::Node, created at main.prism:8:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:7:13) .other -> main::Node (main.prism:8:13) .other -> main::Node (main.prism:7:13)`, one per line, and the exit status is 102: the leaves are held by the cycle and are no part of it

#### Scenario: Long paths and many cycles are cut
- **WHEN** a Rust test of the runtime leaves live, under the allocation check, a ring of 12 objects each holding the next, made in ring order, and then 11 objects each holding itself, and takes the finish report
- **THEN** the report holds `allocation check: reference cycles: 12`, a first line naming the first 8 objects of the ring and ending in ` -> ...`, nine lines of one object each, and then `  ... and 2 more`

#### Scenario: A cycle held from outside is not reported as unreachable
- **WHEN** a Rust test of the runtime builds a cycle whose member also has an outside reference (a frame value, a static object, a foreign hold, a composition slot, a handler, or an untraced holder) and runs the cycle analysis
- **THEN** no cycle is reported and every count word is unchanged
