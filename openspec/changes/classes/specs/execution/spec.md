# Spec Delta: execution

## ADDED Requirements

### Requirement: Objects Are Destroyed With Their Last Reference
An object of a class MUST be destroyed exactly once, when its last reference is released or right after the destruction in which that happens, wherever its references are held (locals, properties, list elements, struct fields, closures, nullables, states, top-level values, values of type `Any`). Destroying it MUST release what its properties hold, in declaration order, a property never initialized holding nothing. A program whose objects form no cycle MUST pass `--check-allocations`.

#### Scenario: Objects shared through every kind of holder
- **WHEN** `class Todo(val id: Int, var title: String)`, `class Holder(var current: Todo?)` and `struct Row { val todo: Todo }` are declared and `fun main() { val t = Todo(1, "a" + "b"); val h = Holder(t); val r = Row(t); val xs = listOf(t, Todo(2, "c" + "d")); val any: Any = t; val f = { t.id }; h.current = null; println(f() + xs.size + r.todo.id) }` runs with `--check-allocations`
- **THEN** stdout is `4`, the exit status is 0, and no leak or invalid free is reported

#### Scenario: Objects built from other objects release what they hold
- **WHEN** `class Pair(val a: String) { val n: Int = a.length; val b: String = "x" + a }` and `class Wrap(p: Pair) { val first: Pair = p; val second: Pair? = null }` are declared and `fun main() { val w = Wrap(Pair("k" + "l")); println(w.first.n) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: Reading an Uninitialized Property Is a Runtime Error
A checked read of a property that construction has not initialized MUST end the program as a runtime error: `panic: uninitialized property: '<name>' of <module>::<Class> was read before it was initialized`, then the location of the read, exit status 101, with no further code and no drop, as every runtime error. In a body annotated `@TrackCaller` the location MUST be the one the body received.

#### Scenario: The error and its location
- **WHEN** `main.prism` declares `class Greeting { val length: Int = size(); val text: String = "hello"; fun size(): Int = text.length }` on line 1 and `fun main() { println(Greeting().length) }` on line 2, and runs
- **THEN** stdout is empty, stderr is `panic: uninitialized property: 'text' of main::Greeting was read before it was initialized` and `  at main.prism:1:` followed by the column of `text` in `size`, and the exit status is 101

### Requirement: Leak Reports Name Classes
Under `--check-allocations`, an object of a class still live when `main` returns MUST be listed as `  <module>::<Class>, created at <file>:<line>:<column>: <count>`, the site being the construction expression that made it. Objects of classes that hold each other through properties MUST be listed as a cycle.

#### Scenario: A cycle of two classes
- **WHEN** `main.prism` declares `class Parent { var child: Child? = null }`, `class Child(val parent: Parent)` and, on line 3, `fun main() { val p = Parent(); p.child = Child(p) }`, and runs with `--check-allocations`
- **THEN** stderr holds `allocation check: objects still live at exit: 2`, `  main::Child, created at main.prism:3:42: 1`, `  main::Parent, created at main.prism:3:22: 1`, `allocation check: reference cycles: 1` and `  main::Parent (main.prism:3:22) -> main::Child (main.prism:3:42) -> main::Parent (main.prism:3:22)`, and the exit status is 102

### Requirement: Objects Held Through Stored Function Values Are Listed Without a Cycle
An object kept alive only through a function value stored in a property MUST be listed as live, without a cycle line, until closure environments are traced.

#### Scenario: A callback stored in the object it captures
- **WHEN** `class Model { var n: Int = 0; var onDone: (() -> Unit)? = null }` is declared and `fun main() { val m = Model(); m.onDone = { m.n += 1 } }` runs with `--check-allocations`
- **THEN** stderr holds `allocation check: objects still live at exit: 1` and a line for `main::Model`, lists no cycle, and the exit status is 102

### Requirement: Class Operations Are Measured Against Targets
On a release build, a timing benchmark (`class_timing`) MUST report, each against a baseline program: a read of a stored property of another file's class (target: 0.4 ns over the read in its own file); a checked read of a `String` and of a class property (0.3 ns over a proved read); a member call (1.2 ns over an extension on a struct reference); an object of two properties made and dropped (1.5 ns over `Rc` of a struct); and a class value passed down five calls, without a target.

#### Scenario: Running the class benchmark
- **WHEN** `cargo test --release -p prism-cli --test class_timing -- --ignored --nocapture` runs on a developer machine
- **THEN** it prints each figure as the difference of the medians of 15 interleaved runs of a program and its baseline, beside its target, and fails on a time only when `PRISM_ASSERT_TIMING=1` is set
