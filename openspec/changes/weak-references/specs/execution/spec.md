## MODIFIED Requirements

### Requirement: Reference Cycles Are Reported
When unreachable live objects hold each other, found from counts and trace entries without writing any count, the check MUST add `allocation check: reference cycles: <c>` and one line per cycle, ordered by first-made object: a shortest path back to itself, `  <type> (<file>:<line>:<column>) .<property> -> ...` (omitting ` .<property>` when unnamed), ending with that object again, excluding `@Weak` edges. Paths MUST cut after 8 objects (` -> ...`); list after 10 (`  ... and <k> more`).

#### Scenario: A cycle of two objects and what they hold
- **WHEN** `main.prism` declares `struct Leaf { val id: Int }` and `struct Node { val leaf: Rc<Leaf>, var other: Rc<Node>? }`, and its `main` runs `val a = Rc(Node(Rc(Leaf(1)), null))` on line 7, `val b = Rc(Node(Rc(Leaf(2)), a.clone()))` on line 8 and `a.other = b.clone()`, the outer `Rc(` starting at column 13 and the inner ones at column 21, with `--check-allocations`
- **THEN** stderr is exactly `allocation check: allocations still live at exit: 4 (112 bytes)`, `allocation check: objects still live at exit: 4`, `  main::Leaf, created at main.prism:7:21: 1`, `  main::Leaf, created at main.prism:8:21: 1`, `  main::Node, created at main.prism:7:13: 1`, `  main::Node, created at main.prism:8:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:7:13) .other -> main::Node (main.prism:8:13) .other -> main::Node (main.prism:7:13)`, one per line, and the exit status is 102: the leaves are held by the cycle and are no part of it

#### Scenario: Long paths and many cycles are cut
- **WHEN** a Rust test of the runtime leaves live, under the allocation check, a ring of 12 objects each holding the next, made in ring order, and then 11 objects each holding itself, and takes the finish report
- **THEN** the report holds `allocation check: reference cycles: 12`, a first line naming the first 8 objects of the ring and ending in ` -> ...`, nine lines of one object each, and then `  ... and 2 more`

#### Scenario: A cycle held from outside is not reported as unreachable
- **WHEN** a Rust test of the runtime builds a cycle whose member also has an outside reference (a frame value, a static object, a foreign hold, a composition slot, a handler, or an untraced holder) and runs the cycle analysis
- **THEN** no cycle is reported and every count word is unchanged

#### Scenario: A weak back-edge breaks a cycle
- **WHEN** a parent holds a list of children and each child holds `@Weak val parent: Node?`, and the parent goes out of scope under `--check-allocations`
- **THEN** all objects and weak cells are freed with zero leaks and no cycle reported

## ADDED Requirements

### Requirement: Weak References Clear Before Destruction
When an object's last strong reference is released, its weak cell MUST be cleared before the object is queued for destruction or any drop entry runs, so neither a drop hook nor another object destroyed in the same release can observe a dying object. `WeakReference.clear()` MUST release only its own cell reference without clearing other weak holders of the same target.

#### Scenario: Weak read during destruction queue observes null
- **WHEN** releasing object A drops both object B (with a drop hook that reads a weak cell to C) and object C (queued in the same destruction batch)
- **THEN** C's weak cell is already cleared when B's drop hook runs, so the weak read yields null and never retains or touches C
