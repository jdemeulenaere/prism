## ADDED Requirements

### Requirement: Counting Modes Run the Same Program
`prism run` MUST accept the counting mode in `PRISM_COUNTS`: `all` (the default), `naive`, or `all` less the listed rules (`-lent`, `-fusion`, `-immediates`, `-last-use`). Every mode MUST give the same output, exit status and allocation report for a program whose output does not depend on destruction order, since the modes differ only inside bodies. The mode MUST be part of every code cache key, and bodies of different modes MUST link and run together.

#### Scenario: Naive and optimized runs agree
- **WHEN** an executable fixture runs with `--check-allocations`, once with `PRISM_COUNTS=naive` and once with the default mode
- **THEN** both runs print the same output, exit with the same status and report no leak or invalid free

#### Scenario: A mode does not reuse another mode's code
- **WHEN** a program runs with the default mode on a build cache, then with `PRISM_COUNTS=naive` on the same cache
- **THEN** the second run compiles the program's units anew and writes their entries under another key

#### Scenario: A naive library under an optimized program
- **WHEN** `PRISM_COUNTS=naive PRISM_COUNTS_LIBRARY=1` runs a program that adds to and reads from a `mutableListOf` of objects, with `--check-allocations`
- **THEN** it prints what the default mode prints, and the allocation check reports nothing

### Requirement: A Removal That Changes a Program Is Named
`PRISM_COUNTS_LIMIT=<n>` MUST apply only the first `n` removals of the run, numbered in the order of units, bodies and statements. When a program behaves differently in the default mode and in the naive one, the fixture harness MUST find by bisection the first removal that makes the difference and report its rule, body, source location and statement.

#### Scenario: The limit at zero is the naive mode
- **WHEN** a program runs with `PRISM_COUNTS_LIMIT=0`
- **THEN** its generated code removes no count, as with `PRISM_COUNTS=naive`

#### Scenario: A wrong removal is named
- **WHEN** a test build makes the fusion rule ignore calls in its window and the fixture harness runs `replace(h, h.child)` of "A value read from a var property is retained for the call"
- **THEN** the harness reports `counts: removal <k> (fusion) in main::main at main.prism:<line>:<column>` with the statement, and the run with the limit just below it passes

### Requirement: Counts Are Measured Against Bounds
On a release build, `count_timing` MUST report the instructions per operation, over each operation's baseline, of `ArrayList.add` of an `Int`, `xs[i]` through `MutableList<Int>`, the index loop over an `ArrayList`, a map `get` with `Int` and `String` keys, a class value passed down five calls, a member call, a direct call in the generic form, a call through `Comparator<Int>`, a two-level construction and a read of a `var` property of class type, each beside its bound.

#### Scenario: Running the count benchmark
- **WHEN** `cargo test --release -p prism-cli --test count_timing -- --ignored --nocapture` runs
- **THEN** it prints each row's fewest instructions per operation over its baseline, in both counting modes, beside its bound (`add` 125, `xs[i]` 48, the loop 36, `get` 400 and 705, the chain 6, the member call 4, the generic-form call 18, `Comparator<Int>` 50, the construction 55, the `var` read 10), and fails on a bound only when `PRISM_ASSERT_TIMING=1` is set

#### Scenario: Every executable fixture balances under injection in both modes
- **WHEN** the nightly workflow runs every executable fixture and example session with `PRISM_INJECT=all`, in the default mode and with `PRISM_COUNTS=naive PRISM_COUNTS_LIBRARY=1`
- **THEN** no run reports a leak, an invalid free, a write to freed memory or an internal error, or ends on a signal
