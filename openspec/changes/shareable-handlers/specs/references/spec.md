## MODIFIED Requirements

### Requirement: Attached Function Values Stay Attached
An attached value MAY be called, copied into a local, captured by a closure that does not escape or is itself attached, passed to an `attached` or plain parameter and kept by a composable as its argument. Any other escape (returned, stored in a struct, enum, box, list, state or top-level value, passed to an `escaping` or generic parameter, `remember` included, or captured by an escaping closure) MUST be rejected with `AttachedFunctionEscapes` (`E5010`).

#### Scenario: Forwarding an attached handler
- **WHEN** `fun keep(f: attached () -> Unit) {}` is declared and `fun forward(onClick: attached () -> Unit) { keep(onClick) }` and `fun wrap(onClick: attached () -> Unit) { keep { println("x"); onClick() } }` are checked
- **THEN** the file passes `prism check`

#### Scenario: Keeping an attached handler elsewhere rejected
- **WHEN** `struct Button { val onClick: () -> Unit }` and `fun store(f: escaping () -> Unit) {}` are declared and `fun a(onClick: attached () -> Unit): Button = Button(onClick)` and `fun b(onClick: attached () -> Unit) { store(onClick) }` are checked
- **THEN** the borrow checker emits `E5010` at `onClick` in each, saying that an attached function value is kept only by the composition, with help suggesting to declare the receiving parameter `attached`

#### Scenario: Forwarding a handler from inside a content lambda
- **WHEN** `compose fun Row(content: compose () -> Unit) { content() }` and `compose fun Button(onClick: attached () -> Unit) { }` are declared and `compose fun TodoRow(onRemove: attached () -> Unit) { Row { Button(onClick = onRemove); Button(onClick = { onRemove() }) } }` is checked
- **THEN** the file passes `prism check`: the content lambda copies the handle `onRemove` each time it runs

#### Scenario: Sharing one callback among handlers
- **WHEN** `compose fun Button(onClick: attached () -> Unit) { }` is declared and `compose fun Picker(onSelect: attached (Int) -> Unit) { for (n in 1..3) { Button(onClick = { onSelect(n) }) } }` is checked
- **THEN** the file passes `prism check`: each handler copies `onSelect` into its environment

#### Scenario: Remembering an attached value rejected
- **WHEN** `compose fun Keeper(onClick: attached () -> Unit) { val kept = remember { onClick } }` is checked with `import /prism/compose/runtime`
- **THEN** the borrow checker emits `E5010` at `onClick` in the calculation, saying that the attached parameter `onClick` cannot escape

#### Scenario: An escaping closure capturing an attached value rejected
- **WHEN** `fun later(f: escaping () -> Unit) {}` is declared and `fun f(onClick: attached () -> Unit) { later { onClick() } }` is checked
- **THEN** the borrow checker emits `E5010`, labelling the capture of `onClick` and the escaping parameter `f` of `later`

## ADDED Requirements

### Requirement: Handlers Made Outside Composable Code Last Until the End of Their Statement
Outside composable contexts, an attached value registered for a call MUST be a borrow of a temporary that lives until the end of the call's statement, or as long as the `val` or `var` the call initializes. At an `attached` parameter of a function annotated `@DrivesComposition`, the composition takes it and it borrows no temporary. A keeper holding the borrow longer MUST be rejected with `E5006`, or `E5008` when returned.

#### Scenario: A composition kept past the handler made for its call rejected
- **WHEN** `fun start(onDone: attached () -> Unit): Composition = composition { onDone() }` is declared and `fun main() { var c = composition { }; c = start { println("done") }; println(c.recompose()) }` is checked
- **THEN** the borrow checker emits `E5006` at `{ println("done") }`, saying that the handler made for this call is released at the end of its statement, with `c.recompose()` as the later use and help suggesting to bind the call's result with `val`

#### Scenario: A composition returned with the handler made for its call rejected
- **WHEN** `fun start(onDone: attached () -> Unit): Composition = composition { onDone() }` is declared and `fun f(): Composition = start { println("x") }` is checked
- **THEN** the borrow checker emits `E5008`, labelling `{ println("x") }` as the handler made for this call, released at the end of its statement, with help suggesting to take the handler as an `attached` parameter

#### Scenario: A composition bound with the handler made for its call
- **WHEN** `fun start(onDone: attached () -> Unit): Composition = composition { onDone() }` is declared and `fun main() { val c = start { println("done") }; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `done` and then `false`, and the exit status is 0

#### Scenario: A composition returned with the content it was given
- **WHEN** `fun show(): Composition = composition { println("shown") }` is declared and `fun main() { val c = show(); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `shown` and then `false`, and the exit status is 0: the composition owns its content, so the content borrows nothing of `show`
