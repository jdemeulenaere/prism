# Spec Delta: compose

## ADDED Requirements

### Requirement: A Pass Ends at the Scope That Raises
When the content or the restart function of a scope returns an error, the pass MUST close every group the scope left open as if the rest of its body had been skipped: what the pass composed in those groups stays, and what the error skipped keeps the children, slots, nodes and handlers it had, or has none in a first composition. The pass MUST then end as any pass does and release what it removed.

#### Scenario: A recomposed scope that raises keeps what it had
- **WHEN** a Rust test composes a scope whose body starts a group with three children, each remembering a value, then invalidates the scope and recomposes it with a restart function that composes the first child anew and returns an error before the second
- **THEN** the pass ends without a misuse, the group holds the three children in order, the first with its new value and the other two with the values, slots and nodes of the first composition, and no group stays open

#### Scenario: A first composition that raises keeps what it composed
- **WHEN** a Rust test starts a composition whose content starts a restart group, composes one child with a node and returns an error
- **THEN** the composition holds the root, the group and the child with its node, the group has no restart function, and disposing the composition under the allocation check reports nothing live

#### Scenario: An error inside a remember calculation
- **WHEN** a Rust test recomposes a scope whose body opens a `remember` window for a missing slot and returns an error before writing it
- **THEN** the window is closed, the slot stays missing, and a later pass that runs the calculation to its end stores the value

### Requirement: A Pass Stops at Its First Error
A pass MUST stop at the first scope that raises. The invalid scopes it had not reached MUST stay invalid for the next pass, and the side effects it queued MUST NOT run. The scope that raised MUST NOT be left invalid: it is recomposed when a state it read, its parent or a reload invalidates it. The reads it made before the error MUST stay registered.

#### Scenario: The scopes after the one that raised wait for the next pass
- **WHEN** a Rust test invalidates three sibling scopes, the second of which returns an error, and recomposes twice
- **THEN** the first pass recomposes the first scope and calls the second, the second pass recomposes the third and does not call the second, and a write of a state the second read before its error makes a third pass call it again

#### Scenario: Side effects of a pass that raised do not run
- **WHEN** `fun zero(): Int = 0`, `compose fun First() { SideEffect { println("effect") } }`, `compose fun Second() { println(1 / zero()) }` and `fun main() { val c = composition { First(); Second() } }` run with `--check-allocations`
- **THEN** stdout is empty, stderr holds only the division's error, and the exit status is 101

### Requirement: The Driver of a Pass Gets Its Error
Starting a composition, setting its content and recomposing it MUST give the error of a pass that raised to their caller, after the pass ended: the library's `composition`, `setContent` and `recompose` raise it where they were called. A composition whose first pass raised under `composition` MUST be disposed before the error is raised.

#### Scenario: A composable that raises in a composition started by main
- **WHEN** `fun zero(): Int = 0`, `compose fun Bad() { val s = remember { "a" + "b" }; println(1 / zero()) }` and `fun main() { val t = "c" + "d"; val c = composition { Bad() }; println("lost") }` run with `--check-allocations`
- **THEN** stdout is empty, stderr holds only `panic: division by zero` and the location of `1 / zero()`, and the exit status is 101: the composition was disposed, and neither a composition nor an allocation is reported live

#### Scenario: A recomposition that raises
- **WHEN** `val Count: MutableState<Int> = mutableStateOf(0)`, `compose fun Screen() { println(10 / (1 - Count.value)) }` and `fun main() { val c = composition { Screen() }; Count.value = 1; println(c.recompose()); println("lost") }` run with `--check-allocations`
- **THEN** stdout is `10`, stderr holds only `panic: division by zero` and the location of the division, and the exit status is 101: `main`, on its way out, dropped the composition

### Requirement: A Scope That Never Ended Recomposes With Its Enclosing Scope
A restart scope that raised before it first ended has no restart function. Invalidating it MUST invalidate the nearest enclosing scope that has one, the root's content at the latest.

#### Scenario: A state read by a scope that raised in its first composition
- **WHEN** a Rust test composes a parent scope whose body composes a child restart group that reads a state and returns an error, and then writes the state
- **THEN** the next pass recomposes the parent, which composes the child again

### Requirement: A Side Effect That Raises
A side effect that returns an error MUST end the run of its pass's side effects, those queued after it not being run, and its error MUST be given to the pass's driver as a composable's is.

#### Scenario: The first of two effects raises
- **WHEN** `fun zero(): Int = 0`, `compose fun Log() { SideEffect { println(1 / zero()) }; SideEffect { println("second") } }` and `fun main() { val c = composition { Log() }; println("lost") }` run with `--check-allocations`
- **THEN** stdout is empty, stderr holds only the division's error, and the exit status is 101

## RENAMED Requirements

- FROM: `### Requirement: State Writes During a Pass End the Program`
- TO: `### Requirement: State Writes During a Pass Are Runtime Errors`

- FROM: `### Requirement: State Created During a Pass Outside Remember Ends the Program`
- TO: `### Requirement: State Created During a Pass Outside Remember Is a Runtime Error`

## MODIFIED Requirements

### Requirement: State Writes During a Pass Are Runtime Errors
A write of a state, `update` or a change of a state list, run while a pass runs on the thread, MUST raise the runtime error `state written during composition`, located at the program's call (the library's state functions are annotated `@TrackCaller`).

#### Scenario: A plain function writes during composition
- **WHEN** `fun reset(s: &MutableState<Int>) { s.value = 0 }` and `compose fun Bad(s: &MutableState<Int>) { reset(s) }` are declared and `fun main() { val s = mutableStateOf(1); val c = composition { Bad(s) } }` runs
- **THEN** stderr is `panic: state written during composition` and the location of `s.value = 0`, and the exit status is 101

### Requirement: State Created During a Pass Outside Remember Is a Runtime Error
Creating a state while a pass runs, outside a `remember` calculation and outside a top-level value's initializer, MUST raise the runtime error `state created during composition outside remember`, at the call of `mutableStateOf`.

#### Scenario: A plain function creates state during composition
- **WHEN** `fun make(): MutableState<Int> = mutableStateOf(0)` and `compose fun Bad() { val s = make() }` are declared and `fun main() { val c = composition { Bad() } }` runs
- **THEN** stderr is `panic: state created during composition outside remember` and the location of `mutableStateOf(0)`, and the exit status is 101

### Requirement: Groups Are Balanced
Ending a group when none is open in the current scope MUST be the misuse `end of a group that was not started`. `endGroup` closing a restart group, or `endRestartGroup` closing a group of another kind, MUST be the misuse `group ended with the wrong kind`. A content or restart function returning without an error while a group it started is open MUST be the misuse `group left open`.

#### Scenario: Ending a group that was not started
- **WHEN** `fun main() { val c = startComposition { k -> endGroup(k) } }` runs
- **THEN** stderr is exactly `panic: composition misuse: end of a group that was not started` and a newline, and the exit status is 101

#### Scenario: A group left open
- **WHEN** `fun main() { val c = startComposition { k -> startGroup(k, 1) } }` runs
- **THEN** the program ends with `panic: composition misuse: group left open` and status 101

#### Scenario: A group ended with the wrong kind
- **WHEN** `fun main() { val c = startComposition { k -> startRestartGroup(k, 1); endGroup(k) } }` runs, or its content is `{ k -> startGroup(k, 1); endRestartGroup(k) { c -> } }`
- **THEN** each form ends with `panic: composition misuse: group ended with the wrong kind` and status 101
