## ADDED Requirements

### Requirement: Values Read Through a Type-Parameter Position Are Checked
A value read from a property, parameter or result declared with a type parameter, where it meets a position of another type, MUST be checked as a cast is: a word that does not hold a value of that type, such as one an unchecked cast (`x as Box<Int>`) let in, MUST be the runtime error `class cast: <found> cannot be cast to <type>`, located at the read, never a value of another type.

#### Scenario: A box of a pet read as a box of numbers
- **WHEN** `class Box<T>(val value: T)` and `class Pet(val id: Int)` are declared and a `main` prints `before` and then runs `val any: Any = Box(Pet(1)); val b = any as Box<Int>; println(b.value + 1)`
- **THEN** stdout holds `before` and a newline, stderr holds `panic: class cast: main::Pet cannot be cast to Int`, located at `b.value`, and the exit status is 101: the cast checked the class only

### Requirement: Objects of a Generic Class Are Named Without Arguments
The leak report, a failed cast and the default `toString()` MUST name an object of a generic class by the class alone, without type arguments, since none exists at run time.

#### Scenario: A cycle of generic nodes
- **WHEN** `main.prism` declares `class Node<T>(val value: T) { var next: Node<T>? = null }` and its `main` runs `val a = Node(1)` on line 3, the call starting at column 13, and then `a.next = a`, with `--check-allocations`
- **THEN** stderr holds `  main::Node, created at main.prism:3:13: 1`, `allocation check: reference cycles: 1` and `  main::Node (main.prism:3:13) -> main::Node (main.prism:3:13)`, and the exit status is 102

### Requirement: Generic Classes Are Measured Against Targets
On a release build, `generic_timing` MUST report, each against a baseline: a `Box<Int>` property read (target: 0.2 ns over a final class's `Int`); a call through `Comparator<Int>` (1.2 ns over a final member of two `Int`s); a direct call of an override in the generic form (0.9 ns over the same); a `Box<Int>` made and dropped (0.3 ns over a final class holding an `Any?`); and, without targets, the same of `Box<Long>` and a call through a thunk.

#### Scenario: Running the generic benchmark
- **WHEN** `cargo test --release -p prism-cli --test generic_timing -- --ignored --nocapture` runs on a developer machine
- **THEN** it prints each figure as the difference of the medians of 15 interleaved runs of a program and its baseline, beside its target, and fails on a time only when `PRISM_ASSERT_TIMING=1` is set
