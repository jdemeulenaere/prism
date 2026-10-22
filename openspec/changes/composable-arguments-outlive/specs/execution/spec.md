## MODIFIED Requirements

### Requirement: Closures Use the Paths They Capture
A closure that borrows a captured path MUST read and write that place where it lives each time it is called, a closure that copies a captured path MUST read the value the path held when the closure was built, and one that captures a durable place as a pointer MUST reach that place each time it is called. None MUST take the path's binding, which its owner frees exactly once.

#### Scenario: A closure writes one field while another is written
- **WHEN** `struct P { var x: Int, var y: Int }` is declared and `fun main() { var p = P(1, 2); val bump = { p.x += 10 }; p.y += 1; bump(); bump(); println(p.x); println(p.y) }` runs with `--check-allocations`
- **THEN** stdout is `21` and then `3`, and the exit status is 0

#### Scenario: A copied path keeps the value it was built with
- **WHEN** `struct P { val x: Int }` and `fun make(p: &P): () -> Int = { p.x * 10 }` are declared and `fun main() { var p = P(1); val f = make(p); p = P(2); println(f()); println(p.x) }` runs with `--check-allocations`
- **THEN** stdout is `10` and then `2`, and the exit status is 0

#### Scenario: A closure copying a field leaves its binding to its owner
- **WHEN** `struct User { val id: Int, val name: String }` and `struct Button { val onClick: () -> Int }` are declared and `fun main() { val u = User(7, "a" + "b"); val b = Button({ u.id * 2 }); println(b.onClick()); println(u.name) }` runs with `--check-allocations`
- **THEN** stdout is `14` and then `ab`, no live allocation is reported, and the exit status is 0

#### Scenario: A handler writes a state field of a borrowed item
- **WHEN** `struct Todo { val id: Int, val done: MutableState<Bool> }`, `fun deliver(v: Bool, f: &(Bool) -> Unit) { f(v) }` and `fun toggle(todo: &Todo) { deliver(true, { todo.done.value = it }) }` are declared and `fun main() { val t = Todo(1, mutableStateOf(false)); toggle(t); println(t.done.value) }` runs with `--check-allocations`
- **THEN** stdout is `true`, and the exit status is 0: the closure, a temporary of its statement, borrows `todo`, and `t` frees the state once

### Requirement: Live Runtime Objects Are Reported
Under `--check-allocations`, when `main` returns with no live composition, the program thread's live groups, slots, state cells, handlers (kept values and registrations) and nodes MUST be reported after the composition report and before the live allocations, one line per non-zero count in that order: `allocation check: groups still live at exit: <n>`, then `slots`, `state cells`, `handlers` and `nodes` alike. Any line MUST make the exit status 102. With a live composition, or without the option, none MUST be reported.

#### Scenario: A leaked group, cell and node are reported
- **WHEN** a Rust test leaks one group, one state cell and one node through the runtime's test hooks, with no composition live, and runs the program's finish report
- **THEN** the report is exactly the lines `allocation check: groups still live at exit: 1`, `allocation check: state cells still live at exit: 1` and `allocation check: nodes still live at exit: 1`

#### Scenario: A leaked handler is reported
- **WHEN** a Rust test keeps one value for a group through the runtime's test hooks and never releases it, with no composition live, and runs the program's finish report
- **THEN** the report is exactly the line `allocation check: handlers still live at exit: 1`

#### Scenario: An app that ends cleanly reports nothing
- **WHEN** `fun main() { runApp(width = 200, height = 100) { val c = remember { mutableStateOf(0) }; Text("n = ${c.value}") } }` runs with `import /prism/compose/ui` and `import /prism/compose/material3` under `prism run --check-allocations --headless`
- **THEN** stderr is empty and the exit status is 0

## REMOVED Requirements

### Requirement: Attached Function Values Run in Any Code
**Reason**: `attached` is removed; a function reference is called like any function value.
**Migration**: None.

### Requirement: State Errors Are Runtime Errors at the Access
**Reason**: Its scenario read a stale handle through a weak reference, which this change removes: no program code names a state its owner dropped. Replaced by "State Errors End the Program Where They Happen", without `stale state handle`.
**Migration**: "Location of a stale access" becomes "Location of a write during composition".

## ADDED Requirements

### Requirement: State Errors End the Program Where They Happen
The runtime errors of state, `state accessed while borrowed`, `state written during composition` and `state created during composition outside remember`, MUST end the program as every runtime error does (execution, "Runtime Errors End the Program"), with the location of the access, write or creation that failed.

#### Scenario: Location of a write during composition
- **WHEN** `main.prism` declares `val Count: MutableState<Int> = mutableStateOf(0)`, `fun bump() { Count.value = 1 }` with the write on line 8 at column 5, and `compose fun Screen() { bump() }`, and `fun main() { val c = composition { Screen() } }` runs
- **THEN** stderr is exactly `panic: state written during composition` and `  at main.prism:8:5`, each followed by a newline, and the exit status is 101
