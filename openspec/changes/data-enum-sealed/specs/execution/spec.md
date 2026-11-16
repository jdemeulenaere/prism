## ADDED Requirements

### Requirement: The Errors of Enum Classes and Exhaustive Whens
`valueOf` of an unknown name MUST raise the run-time error `IllegalArgumentException` with the message `No enum constant <package>.<Enum>.<name>`, and a `when` that matches nothing at run time MUST raise `NoWhenBranchMatchedException`; each is located, reported and recovered at its boundary as any run-time error until `exceptions-surface` makes them classes.

#### Scenario: A bad name in a handler
- **WHEN** a headless app's click handler calls `Mode.valueOf("Up")` for `enum class Mode { On, Off }` of `package app`, and the session clicks twice
- **THEN** stderr reports `No enum constant app.Mode.Up` twice, each as uncaught in an event handler, and the app goes on

### Requirement: Objects and Entries Are Freed by the Allocation Check
Under `--check-allocations`, objects and enum entry tables MUST be dropped when `main` returns with the top-level values, in reverse order of initialization, so that no leak is reported for them.

#### Scenario: An object holding a string
- **WHEN** `object Names { val first: String = "a" + "b" }` and `fun main() { println(Names.first) }` run with `--check-allocations`
- **THEN** stdout is `ab` and the exit status is 0, with no leak reported

### Requirement: Data Classes Are Measured Against Targets
`data_timing.rs` MUST report, on a release build, each over its baseline: a data class of three properties made and dropped over a plain class (target +0.2 ns), `copy` over construction (+1.5 ns), `==` of equal distinct objects of three properties (2.0 ns) and of ten `Int`s (2.5 ns), `==` of an object with itself (0.5 ns), `hashCode()` of ten `Int`s (2.5 ns) and an object's member access over a local's (+0.5 ns).

#### Scenario: The data class figures
- **WHEN** `cargo test --release -p prism-cli --test data_timing -- --ignored --nocapture` runs
- **THEN** it prints each figure beside its target, failing on a miss only with `PRISM_ASSERT_TIMING=1`
