## ADDED Requirements

### Requirement: Attached Function Values Run in Any Code
Plain functions, composables, handlers and side effects MUST be able to make, copy, forward, share, lend and call attached values; each call MUST run the closure it was made from with the captures it was made with, and each registration's environment MUST be freed exactly once.

#### Scenario: Forwarding and sharing handlers in plain code
- **WHEN** `fun deliver(f: attached (Int) -> Unit) { f(1); val g = f; g(2) }`, `fun runNow(f: () -> Unit) { f() }` and `fun both(f: attached (Int) -> Unit) { deliver(f); deliver { f(it * 10) }; runNow { f(5) } }` are declared and `fun main() { val prefix = "n=" + ""; both { println("$prefix$it") } }` runs with `--check-allocations`
- **THEN** stdout is `n=1`, `n=2`, `n=10`, `n=20` and `n=5`, one per line, and the exit status is 0

#### Scenario: Lending a handler to a plain parameter
- **WHEN** `fun twice(f: () -> Unit) { f(); f() }` and `fun run(onClick: attached () -> Unit) { twice(onClick) }` are declared and `fun main() { run { println("click") } }` runs with `--check-allocations`
- **THEN** stdout is `click` twice, and the exit status is 0

## MODIFIED Requirements

### Requirement: Live Runtime Objects Are Reported
Under `--check-allocations`, when `main` returns with no live composition, the program thread's live groups, slots, state cells, handlers and nodes MUST be reported after the composition report and before the live allocations, one line per non-zero count in this order: `allocation check: groups still live at exit: <n>`, then `slots`, `state cells`, `handlers` and `nodes` in the same form. Any line MUST make the exit status 102. With a live composition, which holds them, or without the option, none MUST be reported.

#### Scenario: A leaked group, cell and node are reported
- **WHEN** a Rust test leaks one group, one state cell and one node through the runtime's test hooks, with no composition live, and runs the program's finish report
- **THEN** the report is exactly the lines `allocation check: groups still live at exit: 1`, `allocation check: state cells still live at exit: 1` and `allocation check: nodes still live at exit: 1`

#### Scenario: A leaked handler is reported
- **WHEN** a Rust test registers one handler outside a pass through the runtime's test hooks and never releases it, with no composition live, and runs the program's finish report
- **THEN** the report is exactly the line `allocation check: handlers still live at exit: 1`

#### Scenario: An app that ends cleanly reports nothing
- **WHEN** `fun main() { runApp(width = 200, height = 100) { val c = remember { mutableStateOf(0) }; Text("n = ${c.value}") } }` runs with `import /prism/compose/ui` and `import /prism/compose/material3` under `prism run --check-allocations --headless`
- **THEN** stderr is empty and the exit status is 0
