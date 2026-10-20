## REMOVED Requirements

### Requirement: Handlers Are Owned by the Nodes That Use Them
**Reason**: A handler is an attached function value, a `Copy` handle owned by the group that made it (compose, "Handlers Belong to the Group That Made Them"); a node names it without owning it, so no node claims, duplicates or drops handlers, and an unclaimed handler is not dropped at the end of its pass.
**Migration**: See "Nodes Name Handlers Their Groups Own", which keeps the scenario "A Copy handler shared by two nodes" and lets handlers owning captures that are not `Copy` be shared too.

### Requirement: Handler Misuse
**Reason**: Its misuse `a handler that owns captures that are not Copy was given to two nodes` no longer exists, since nodes name handlers without owning them and any handler may be shared (scenario "A handler owning a String shared by two nodes"); the other two misuses move to "Toolkit Handler Misuse".
**Migration**: See "Toolkit Handler Misuse", which keeps the scenario "Handlers need a running app".

## ADDED Requirements

### Requirement: Nodes Name Handlers Their Groups Own
A handler given to `clickable`, `toggleable`, a text field, a `Layout` or `Modifier.layout` MUST be named by its node through its handle, without the node owning it: the group that made the handler releases it (compose, "Handlers Belong to the Group That Made Them"). Any number of nodes MAY name one handler, whatever its captures.

#### Scenario: A Copy handler shared by two nodes
- **WHEN** a headless app composes `compose fun Two() { val c = remember { mutableStateOf(0) }; val m = Modifier.size(10.dp).clickable { c.value += 1 }; Column { Box(modifier = m) { }; Box(modifier = m) { }; Text("${c.value}") } }` and its script is `click 5 5`, `click 5 15` and `dump`
- **THEN** the dump holds `text #4 0,20 8x20 "2"`, and the exit status is 0

#### Scenario: A handler owning a String shared by two nodes
- **WHEN** a headless app composes `compose fun Two() { val label = "x" + "y"; val m = Modifier.size(10.dp).clickable { println(label) }; Column { Box(modifier = m) { }; Box(modifier = m) { } } }` under `--check-allocations`, and its script is `click 5 5` and `click 5 15`
- **THEN** stdout is `xy` twice, one per line, and the exit status is 0

#### Scenario: A remembered clickable modifier keeps its handler
- **WHEN** a headless app composes `compose fun Screen() { val c = remember { mutableStateOf(0) }; val m = remember { Modifier.size(20.dp).clickable { c.value += 1 } }; Column { Box(modifier = m) { }; Text("${c.value}") } }` under `--check-allocations`, and its script is `click 5 5`, `click 5 5` and `dump`
- **THEN** the dump holds a text node reading `2`, and the exit status is 0: the handler belongs to the `remember` slot whose calculation made it

### Requirement: Toolkit Handler Misuse
Making a toolkit handler while no app runs on the thread, and naming a released handler in a node, MUST end the program with `ui misuse: modifier handlers are made only while runApp runs` and `ui misuse: stale modifier handler`.

#### Scenario: Handlers need a running app
- **WHEN** `fun main() { val m = Modifier.clickable { } }` runs
- **THEN** stderr is exactly `panic: ui misuse: modifier handlers are made only while runApp runs` and a newline, and the exit status is 101

#### Scenario: A modifier kept past the handler a handler made
- **WHEN** a headless app composes `compose fun Screen() { val saved = remember { mutableStateOf(Modifier) }; Column { Box(modifier = saved.value.size(10.dp)) { }; Button(onClick = { saved.value = Modifier.clickable { println("x") } }) { Text("make") } } }` and its script is `click "make"`
- **THEN** stderr is exactly `panic: ui misuse: stale modifier handler` and a newline, and the exit status is 101: the handler made in the click handler was released at the end of its statement, before the pass that gave the box its modifier

#### Scenario: A remembered modifier kept past its parent's handler
- **WHEN** a headless app composes `compose fun Card(onClick: attached () -> Unit) { val m = remember { Modifier.size(20.dp).clickable(onClick = onClick) }; Box(modifier = m) { } }` from `compose fun Screen() { val c = remember { mutableStateOf(0) }; val n = c.value; Column { Text("${c.value}"); Card(onClick = { println("clicked $n"); c.value = n + 1 }) } }`, and its script is `click 5 25` twice
- **THEN** stdout is `clicked 0`, stderr is exactly `panic: ui misuse: stale modifier handler` and a newline, and the exit status is 101: the first click's pass gave `Card` a new handler and released the one its remembered modifier names, so the second click reaches a released handler, which is never silently skipped

## MODIFIED Requirements

### Requirement: Modifiers Are Stable Parameters
A composable parameter of type `Modifier` MUST be stable, so a skippable composable called with an equal chain MUST skip its body. Handler elements MUST compare by handle, so an element that a group builds again from an equal handler made at the same position (compose, "An Equal Handler Keeps Its Handle") MUST compare equal to the kept one, including when the captures hold chains naming handlers themselves.

#### Scenario: A card with an equal modifier is skipped
- **WHEN** `compose fun Card(modifier: Modifier) { println("card"); Box(modifier = modifier) { } }` is called as `Card(modifier = Modifier.padding(4.dp))` in a column beside `Text("${c.value}")` and a `Button` incrementing `c`, and the headless script is `click "+"`
- **THEN** stdout is `card` once: the recomposition after the click skips `Card`

#### Scenario: A card with an equal clickable modifier is skipped
- **WHEN** a headless app of 400 × 300 composes `compose fun Screen() { val c = remember { mutableStateOf(0) }; Column { Text("${c.value}"); Card(modifier = Modifier.size(40.dp).clickable { c.value += 1 }) } }`, with `Card` as above, and its script is `click 20 40`, `click 20 40` and `dump`
- **THEN** stdout is `card` once, followed by the lines `window 400x300`, `  column #1 0,0 40x60`, `    text #2 0,0 8x20 "2"` and `    box #3 0,20 40x40 size(40x40) clickable`

#### Scenario: A card skips again after its toggleable modifier changed
- **WHEN** a headless app of 400 × 300 composes `compose fun Screen() { val c = remember { mutableStateOf(0) }; val t = remember { mutableStateOf(false) }; Column { Text("${c.value}"); Card(modifier = Modifier.size(20.dp).toggleable(value = t.value) { t.value = it }); Box(modifier = Modifier.size(20.dp).clickable { c.value += 1 }) { } } }`, with `Card` as above, and its script is `click 5 25`, `click 5 45`, `click 5 45` and `dump`
- **THEN** stdout is `card` twice, for the first pass and after the toggle, followed by the dump, whose text reads `2`: the passes after the two clicks skip `Card` again

#### Scenario: A handler that captures a clickable modifier
- **WHEN** a headless app of 400 × 300 composes `compose fun Screen() { val c = remember { mutableStateOf(0) }; val inner = Modifier.clickable { c.value += 1 }; Column { Text("${c.value}"); Box(modifier = Modifier.size(20.dp).clickable { println(inner != Modifier) }) { }; Box(modifier = inner.size(20.dp)) { } } }` and its script is `click 5 45`, `click 5 25` and `dump`
- **THEN** stdout is `true` followed by the dump, whose text reads `1`, and the exit status is 0: the second pass compares the first box's handlers, and with them the handler of the modifier they capture

### Requirement: Measure Policies Are Kept by Their Nodes
A node MUST name its measure policy by its handle, as it names its handlers. On each pass, a node given the policy it names MUST keep its measurement; given another, it MUST be measured again at the next layout. A policy MUST be called through its code's function-table slot.

#### Scenario: A changed policy lays its node out again
- **WHEN** a headless app of 400 × 300 composes `Column { Spaced(gap.value) { Text("a"); Text("b") }; Button(onClick = { gap.value = 10 }) { Text("wider") } }`, with `val gap = remember { mutableStateOf(0) }` and `compose fun Spaced(gap: Int, content: compose () -> Unit)` a `Layout` that stacks its children with `gap` pixels after each, runs under `--check-allocations`, and its script is `dump`, `click "wider"` and `dump`
- **THEN** the first dump holds `layout #2 0,0 8x40` and `text #4 0,20 8x20 "b"`, the second holds `layout #2 0,0 8x60` and `text #4 0,30 8x20 "b"`, and the exit status is 0

### Requirement: The Layout Modifier
`/prism/compose/ui` MUST declare `Modifier.layout(measure: attached MeasureScope.(Measurable, Constraints) -> MeasureResult)`, which appends an element whose step is `measure`. The node MUST name the step function by its handle, as it names a handler. Two such elements MUST be equal when they name the same handle. `dump` MUST print the element as `layout`.

#### Scenario: A layout modifier moves its content
- **WHEN** a headless app of 400 × 300 composes `Text("a", modifier = Modifier.layout { measurable, constraints -> val p = measurable.measure(constraints); layout(p.width + 10, p.height) { p.place(10, 0) } }.background(Color.Red))` and its script is `dump` then `dump draw`
- **THEN** stdout is the lines `window 400x300`, `  text #1 0,0 18x20 "a" layout background(#FFFF0000)`, `clear 400x300 #FFFFFFFF`, `rect 10,0 8x20 #FFFF0000` and `text 10,0 size 16 #FF000000 "a"`

#### Scenario: A card with an equal layout modifier is skipped
- **WHEN** `compose fun Card(modifier: Modifier) { println("card"); Box(modifier = modifier) { } }` is called as `Card(modifier = Modifier.layout { measurable, constraints -> val p = measurable.measure(constraints); layout(p.width, p.height) { p.place(0, 0) } })` in a column beside `Text("${c.value}")` and a `Button` incrementing `c`, and the headless script is `click "+"`
- **THEN** stdout is `card` once: the recomposition after the click skips `Card`

### Requirement: Nodes Own Their Values
A node MUST own the strings it is given, each dropped when it is replaced and the rest when the node is released. The handlers a node names belong to the groups that made them.

#### Scenario: Replaced handlers are freed
- **WHEN** `compose fun Greeter() { val c = remember { mutableStateOf(0) }; val label = "clicked ${c.value}"; Button(onClick = { println(label); c.value += 1 }) { Text("greet") } }` runs headless under `--check-allocations` with the script `click "greet"` twice
- **THEN** stdout is `clicked 0` and `clicked 1`, one per line, and the exit status is 0: every replaced handler's string was freed

### Requirement: Steady-State Frames Allocate Nothing
Once its buffers have grown, an iteration of the frame loop whose event handler, pass, layout and display list create nothing new MUST allocate nothing in the toolkit, including the registration of handlers equal to the previous pass's, whatever their environments, and the comparison of the elements naming them.

#### Scenario: Allocation-counting test
- **WHEN** `crates/prism-ui/tests/allocations.rs` drives an app with a counting allocator through 100 events whose handler writes nothing, each followed by a pass that registers a clickable handler capturing two `Copy` values, a layout and a display list build
- **THEN** no allocation happens after the first iteration

### Requirement: A Removed Item's Handlers Never Reach Its Freed State
When a pass removes the groups of an item whose handlers captured the item's states, their nodes and the handlers those groups own MUST be released before the item's states are freed, so no event reaches a handler of a freed state and no stale state is reported.

#### Scenario: Removing an item with its own state
- **WHEN** the app of "A row's checkbox writes its item's own state" also composes `Button(onClick = { items.value.removeAt(0) }) { Text("remove first") }` below its rows, runs under `--check-allocations`, and its script is `click checkbox 1`, `click "remove first"`, `click checkbox 1` and `dump`
- **THEN** stderr is empty, the exit status is 0, and the dump shows one row, `b`, with its checkbox checked
