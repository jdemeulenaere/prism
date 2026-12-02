# Spec Delta: ui

## ADDED Requirements

### Requirement: Callback Parameters Are Compose's
Toolkit callback parameters MUST match Compose: `onClick: () -> Unit` (`Button`, `clickable`), `onCheckedChange: ((Boolean) -> Unit)?` (`Checkbox`), `onValueChange` (`toggleable`, `TextField`, `BasicTextField`), `Layout`'s `measurePolicy`, and `Modifier.layout`'s `measure`. Deviations: `Layout` takes a function over `&List<Measurable>` (lent reused list) not `MeasurePolicy`; `TextField`/`BasicTextField` take `value: &String` (like `Text`); unimplemented optional params are omitted.

#### Scenario: The toolkit's callback parameters in the ABI
- **WHEN** `prism abi` prints the ABIs of `/prism/compose/material3` and `/prism/compose/foundation`
- **THEN** `onClick` of `Button` and `clickable` is shown as `onClick: () -> Unit`, and no parameter of the two modules is a reference to a function type or `escaping`

#### Scenario: A row passes its callback on
- **WHEN** a headless app composes `compose fun Row(label: String, onPick: () -> Unit) { Button(onClick = onPick) { Text(label) } }` and `compose fun Screen() { val n = remember { mutableStateOf(0) }; Column { Row("add") { n.value += 1 }; Text("${n.value}") } }` under `--check-allocations`, and its script is `click button 1` and `dump`
- **THEN** the dump holds a text node reading `1`, and the exit status is 0

#### Scenario: A row's checkbox writes its item's own state
- **WHEN** a headless app composes `struct Item { val id: Int, val title: String, val done: MutableState<Bool> }`, `compose fun ItemRow(item: &Item) { Row { Checkbox(checked = item.done.value, onCheckedChange = { item.done.value = it }); Text(item.title) } }`, and `compose fun Screen() { val items = remember { mutableStateOf(listOf(Rc(Item(1, "a", mutableStateOf(false))), Rc(Item(2, "b", mutableStateOf(false))))) }; Column { for (item in items.value) { key(item.id) { ItemRow(item) } } } }` under `--check-allocations`, and its script is `click checkbox 2` then `dump`
- **THEN** the dump shows the second checkbox checked and the first one not, and the exit status is 0

### Requirement: Content Parameters the Composition Keeps Are Not Inline
A composable whose content parameter the composition keeps to restart it MUST NOT be `inline fun`, since nothing is expanded at calls and a kept lambda cannot borrow its caller's frame. The Compose-`inline` composables in `/prism/compose` kept non-inline for this reason are: `Column`, `Row`, `Box`, and `Layout` (each starts a restart scope keeping `content`; `Button`, `Surface`, `runApp`, `composition`, and `setContent` are non-inline in Compose too, while `remember` and `key` are `inline`).

#### Scenario: Column keeps its content
- **WHEN** `prism abi` prints the ABI of `/prism/compose/layout/column`
- **THEN** `Column` is not marked `inline`, and its `content` parameter is a composable function type without a modifier

#### Scenario: Row, Box, and Layout keep their content
- **WHEN** `prism abi` prints the ABIs of `/prism/compose/layout/row`, `/prism/compose/layout/box`, and `/prism/compose/ui/layout`
- **THEN** none of `Row`, `Box`, or `Layout` is marked `inline`, and each declares its `content` parameter without `noinline` or `crossinline`

## MODIFIED Requirements

### Requirement: Toolkit Composables Take Values and Callbacks
As Compose hoists state, every public composable of the toolkit modules MUST take what it shows as values, its content as composable lambdas and its events as function-value callbacks (`onClick: () -> Unit`), and MUST NOT take a `State` or a `MutableState` in any parameter, receiver or context type. This is guidance, not a compiler rule: an app's composable that takes a state, to read it late as Compose's deferred reads do, MUST be accepted without a diagnostic.

#### Scenario: Toolkit composables take no state
- **WHEN** the library's tests read the public composables of `/prism/compose/ui`, `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3` from their ABIs
- **THEN** no parameter, receiver or context type of any of them names `State` or `MutableState`, and `Text`, `Column`, `Box`, `Button`, `Checkbox` and `TextField` are among them

#### Scenario: A composable taking a state is accepted
- **WHEN** a headless app declares `compose fun Label(count: &State<Int>) { Text("count ${count.value}") }` and a screen remembering `val count = remember { mutableStateOf(0) }` that composes `Button(onClick = { count.value += 1 }) { Text("+") }` and `Label(count)`, and its script is `dump recompositions`, `click "+"`, `dump recompositions` and `dump`, under `--check-allocations`
- **THEN** it checks with no diagnostic and exits with status 0, the second section lists `ran 1 skipped 0` for `Label` alone, and the dump shows the text `count 1`

#### Scenario: A remembered model's methods in callbacks
- **WHEN** a headless app declares `struct CounterModel { val count: MutableState<Int> = mutableStateOf(0) }` with `fun CounterModel.inc() { count.value += 1 }` and `fun CounterModel.dec() { count.value -= 1 }`, and composes `compose fun Counter() { val counter = remember { CounterModel() }; Row { Button(onClick = { counter.dec() }) { Text("-") }; Text("${counter.count.value}"); Button(onClick = { counter.inc() }) { Text("+") } } }`, and its script is `click "+"`, `click "+"`, `click "-"`, `click "+"` and `dump`, under `--check-allocations`
- **THEN** it exits with status 0, and the dump shows the text `2` between the buttons `-` and `+`

### Requirement: Checkboxes
`Checkbox(checked, onCheckedChange: ((Bool) -> Unit)?, modifier = Modifier, enabled = true)` MUST be a box node with the caller's modifier, `toggleable` with the role `Checkbox` (when `onCheckedChange` is non-null) and `size(20.dp)`, then a background and a border of 2 in `#FF6750A4` when checked, or a border of 2 in `#FF49454F`, with corners of 2. A click on an enabled checkbox with a callback MUST call `onCheckedChange` with the opposite of `checked`, and the box MUST NOT change until a new `checked` is passed.

#### Scenario: Toggling a checkbox
- **WHEN** a headless app of 400 × 300 composes `compose fun Task() { val done = remember { mutableStateOf(false) }; Row { Checkbox(checked = done.value, onCheckedChange = { done.value = it }); Text("milk") } }`, and its script is `click 10 10` then `dump`
- **THEN** stdout is the lines `window 400x300`, `  row #1 0,0 52x20`, `    box #2 0,0 20x20 toggleable(Checkbox on) size(20x20) background(#FF6750A4 RoundedCorner(2)) border(2 #FF6750A4 RoundedCorner(2))` and `    text #3 20,0 32x20 "milk"`

### Requirement: Modifier Chains Are Built Only Through Modifier Functions
The constructor and properties of `Modifier` (`count`, `element`, `callback`, `previous`) MUST be `internal` to the bundled library. A program MUST build and combine chains only through `Modifier` and the modifier functions (`padding`, `size`, `clickable`, `then`, ...): constructing `Modifier` or reading its properties outside the bundled library MUST be `E4007`.

#### Scenario: A chain cannot be built or read by hand
- **WHEN** a file importing `/prism/compose/ui/modifier` declares `fun count(m: Modifier): Int = m.count` and `fun empty(): Modifier = Modifier(0, ModifierElement.None, null, null)`
- **THEN** the type checker emits `E4007` at `count` and at the construction of `Modifier`, each naming an internal member or constructor of `Modifier`

#### Scenario: Chains built through modifier functions still compare
- **WHEN** a file importing `/prism/compose/ui`, `/prism/compose/layout` and `/prism/core` runs `fun main() { println(Modifier.padding(4.dp).size(8.dp) == Modifier.padding(4.dp).then(Modifier.size(8.dp))) }` with `--check-allocations`
- **THEN** stdout is `true`, and the exit status is 0

### Requirement: Modifiers Hold the Callbacks They Name
`clickable`, `toggleable` and `Modifier.layout` MUST stay plain functions, as in Compose. `Modifier` MUST be a shared `data class` of `val`s that directly owns a counted share of each callback it names (with no composition handler registration needed to construct a modifier), so it MAY be stored in state (`MutableState<Modifier>`), remembered, passed across branches, and given to any number of nodes, and MUST hold no borrow: `Modifier` is not a keeper.

#### Scenario: A modifier stored past its callbacks rejected
- **WHEN** a headless app's screen declares `val saved = remember { mutableStateOf(Modifier) }`, composes `Button(onClick = { saved.value = Modifier.clickable { println("x") } }) { Text("make") }` and a `Box(modifier = saved.value.size(20.dp)) { }`, under `--check-allocations`, and its script clicks the button and then the box
- **THEN** the program is accepted, where storing a clickable modifier was `E5007`: stdout is `x`, nothing is live at exit, and the exit status is 0

#### Scenario: A Copy handler shared by two nodes
- **WHEN** a headless app composes `compose fun Two() { val c = remember { mutableStateOf(0) }; val m = Modifier.size(10.dp).clickable { c.value += 1 }; Column { Box(modifier = m) { }; Box(modifier = m) { }; Text("${c.value}") } }` and its script is `click 5 5`, `click 5 15` and `dump`
- **THEN** the dump holds `text #4 0,20 8x20 "2"`, and the exit status is 0

#### Scenario: A handler owning a String shared by two nodes
- **WHEN** a headless app composes `compose fun Two() { val label = "x" + "y"; val m = Modifier.size(10.dp).clickable { println(label) }; Column { Box(modifier = m) { }; Box(modifier = m) { } } }` under `--check-allocations`, and its script is `click 5 5` and `click 5 15`
- **THEN** stdout is `xy` twice, one per line, and the exit status is 0

#### Scenario: A remembered clickable modifier keeps its handler
- **WHEN** a headless app composes `compose fun Screen() { val c = remember { mutableStateOf(0) }; val m = Modifier.size(20.dp).clickable { c.value += 1 }; Column { Box(modifier = m) { }; Text("${c.value}") } }` under `--check-allocations`, and its script is `click 5 5`, `click 5 5` and `dump`
- **THEN** the dump holds a text node reading `2`, and the exit status is 0

### Requirement: Toolkit Handler Misuse
Constructing a `Modifier` with `clickable`, `toggleable`, or `Modifier.layout` MUST NOT require a running app or composition pass, and storing or remembering a `Modifier` past its creating group or handler MUST keep its callbacks alive until the last `Modifier` and node holding them drop, releasing replaced callbacks immediately when overwritten. Registering a text field or measure policy handler outside an active pass of the running app, or naming a released registration in a node, MUST still end the program with the corresponding `ui misuse:` diagnostic.

#### Scenario: Handlers need a running app
- **WHEN** `fun main() { val m = Modifier.clickable { } }` runs under `--check-allocations`
- **THEN** the modifier owns a share of its callback and drops it cleanly on scope exit: stderr is empty, nothing is live at exit, and the exit status is 0

#### Scenario: A modifier kept past the handler a handler made
- **WHEN** a headless app composes `compose fun Screen() { val saved = remember { mutableStateOf(Modifier) }; Column { Box(modifier = saved.value.size(20.dp)) { }; Button(onClick = { saved.value = Modifier.clickable { println("made") } }) { Text("make") } } }` under `--check-allocations`, clicks the button repeatedly (overwriting `saved.value`), and clicks the box
- **THEN** each overwritten modifier and its callback captures drop before `runApp` exits, clicking the box invokes the latest saved callback, nothing is live at exit, and the exit status is 0

#### Scenario: A remembered modifier kept past its parent's handler
- **WHEN** a headless app composes `compose fun Card(onClick: () -> Unit) { val m = remember { Modifier.size(20.dp).clickable(onClick = onClick) }; Box(modifier = m) { } }` under `--check-allocations`, recomposes its parent, and clicks the box
- **THEN** the program is accepted and runs without error: the remembered modifier keeps its callback alive across recompositions, nothing is live at exit, and the exit status is 0

## REMOVED Requirements

### Requirement: Callback Parameters Are Function References
**Reason**: The function reference type `&F` leaves the language; callbacks are function values in Compose's signatures ("Callback Parameters Are Compose's").
**Migration**: Write `onClick: () -> Unit`; its scenario "A row's checkbox writes its item's own state" stays under "Callback Parameters Are Compose's" once its fixture is rewritten by the codemod.

### Requirement: Nodes Name Handlers Their Groups Own
**Reason**: A registration owns a share of its callback (`compose`, "A Handler Entry Owns What It Calls"), so the callback need not outlive a group; its three scenarios keep running and move under that requirement with the codemod.
**Migration**: None.
