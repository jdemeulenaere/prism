## ADDED Requirements

### Requirement: Callback Parameters Are Function References
The toolkit's callback parameters MUST be function references: `onClick` of `Button` and `clickable`, `onCheckedChange` of `Checkbox`, `onValueChange` of `toggleable`, `TextField` and `BasicTextField`, the measure policy of `Layout` and the step of `Modifier.layout`, and the parameters of the externals that register them. Composable content parameters MUST stay by value, as MUST `runApp`'s content.

#### Scenario: A row's checkbox writes its item's own state
- **WHEN** a headless app composes `compose fun ItemRow(item: &Item) { Row { Checkbox(checked = item.done.value, onCheckedChange = { item.done.value = it }); Text(item.title) } }` and `compose fun Screen() { val items = remember { mutableStateOf(listOf(Rc(Item(1, "a", mutableStateOf(false))), Rc(Item(2, "b", mutableStateOf(false))))) }; Column { for (item in items.value) { key(item.id) { ItemRow(item) } } } }`, with `struct Item { val id: Int, val title: String, val done: MutableState<Bool> }`, under `--check-allocations`, and its script is `click checkbox 2` then `dump`
- **THEN** the dump shows the second checkbox checked and the first one not, and the exit status is 0

#### Scenario: The toolkit's callback parameters in the ABI
- **WHEN** `prism abi` prints the ABIs of `/prism/compose/material3` and `/prism/compose/foundation`
- **THEN** `onClick` of `Button` and `clickable`, `onCheckedChange` of `Checkbox` and `onValueChange` of `toggleable`, `TextField` and `BasicTextField` are shown as function references (`onClick: &() -> Unit`)

### Requirement: Modifiers Hold the Callbacks They Name
`clickable`, `toggleable` and `Modifier.layout` MUST stay plain functions, as in Compose, and `Modifier` MUST be a keeper (references, "Values Built From Callbacks Hold Them"): a modifier holds the borrows of the callbacks it names, so it reaches nodes only through composable calls, and a closure written in a composable body for one of these factories is kept by the composition (references, "Closures Kept by the Composition Capture What Outlives Them").

#### Scenario: A modifier stored past its callbacks rejected
- **WHEN** a screen declares `val saved = remember { mutableStateOf(Modifier) }` and composes `Button(onClick = { saved.value = Modifier.clickable { println("x") } }) { Text("make") }`, and `compose fun Keep(saved: &MutableState<Modifier>) { val m = Modifier.clickable { println("x") }; SideEffect { saved.value = m } }` is declared, importing the toolkit and the runtime
- **THEN** the borrow checker emits `E5007` at each write of `saved.value`, a modifier holding a borrow given to a state

## MODIFIED Requirements

### Requirement: Toolkit Composables Take Values and Callbacks
As Compose hoists state, every public composable of the toolkit modules MUST take what it shows as values, its content as composable lambdas and its events as function-reference callbacks (`onClick: &() -> Unit`), and MUST NOT take a `State` or a `MutableState` in any parameter, receiver or context type. This is guidance, not a compiler rule: an app's composable that takes a state, to read it late as Compose's deferred reads do, MUST be accepted without a diagnostic.

#### Scenario: Toolkit composables take no state
- **WHEN** the library's tests read the public composables of `/prism/compose/ui`, `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3` from their ABIs
- **THEN** no parameter, receiver or context type of any of them names `State` or `MutableState`, and `Text`, `Column`, `Box`, `Button`, `Checkbox` and `TextField` are among them

#### Scenario: A composable taking a state is accepted
- **WHEN** a headless app declares `compose fun Label(count: &State<Int>) { Text("count ${count.value}") }` and a screen remembering `val count = remember { mutableStateOf(0) }` that composes `Button(onClick = { count.value += 1 }) { Text("+") }` and `Label(count)`, and its script is `dump recompositions`, `click "+"`, `dump recompositions` and `dump`, under `--check-allocations`
- **THEN** it checks with no diagnostic and exits with status 0, the second section lists `ran 1 skipped 0` for `Label` alone, and the dump shows the text `count 1`

### Requirement: Checkboxes
`Checkbox(checked, onCheckedChange: &(Bool) -> Unit, modifier = Modifier, enabled = true)` MUST be a box node with the caller's modifier, `toggleable` with the role `Checkbox` and `size(20.dp)`, then a background and a border of 2 in `#FF6750A4` when checked, or a border of 2 in `#FF49454F`, with corners of 2. A click on an enabled checkbox MUST call `onCheckedChange` with the opposite of `checked`, and the box MUST NOT change until the program passes a new `checked`.

#### Scenario: Toggling a checkbox
- **WHEN** a headless app of 400 × 300 composes `compose fun Task() { val done = remember { mutableStateOf(false) }; Row { Checkbox(checked = done.value, onCheckedChange = { done.value = it }); Text("milk") } }`, and its script is `click 10 10` then `dump`
- **THEN** stdout is the lines `window 400x300`, `  row #1 0,0 52x20`, `    box #2 0,0 20x20 toggleable(Checkbox on) size(20x20) background(#FF6750A4 RoundedCorner(2)) border(2 #FF6750A4 RoundedCorner(2))` and `    text #3 20,0 32x20 "milk"`

### Requirement: The Layout Primitive
`/prism/compose/ui` MUST declare `Layout(content: compose () -> Unit, modifier: Modifier = Modifier, measurePolicy: &MeasureScope.(&List<Measurable>, Constraints) -> MeasureResult)`. A call MUST make one node of kind `layout`, whose children are those `content` composes, and whose content is measured by calling `measurePolicy` with the node's children as measurables, in order, and the constraints left by its modifier chain.

#### Scenario: A custom layout places its children diagonally
- **WHEN** a headless app of 400 × 300 composes `Diagonal { Text("a"); Text("bb") }`, where `compose fun Diagonal(content: compose () -> Unit) { Layout(content = content) { measurables, constraints -> val placeables = measurables.map { it.measure(constraints) }; var width = 0; var height = 0; for (p in placeables) { width += p.width; height += p.height }; layout(width, height) { var x = 0; var y = 0; for (p in placeables) { p.place(x, y); x += p.width; y += p.height } } } }`, runs under `--check-allocations`, and its script is `dump`
- **THEN** stdout is the lines `window 400x300`, `  layout #1 0,0 24x40`, `    text #2 0,0 8x20 "a"` and `    text #3 8,20 16x20 "bb"`, and the exit status is 0

#### Scenario: A grid of two columns
- **WHEN** a headless app of 400 × 300 composes `Grid(columns = 2) { Text("a"); Text("b"); Text("c") }`, where `Grid`'s policy measures each child with `Constraints(0, constraints.maxWidth / columns, 0, constraints.maxHeight)`, places child `i` at column `i % columns` of that width and below the rows before it, and takes the maximum width and the rows' total height, and its script is `dump`
- **THEN** stdout is the lines `window 400x300`, `  layout #1 0,0 400x40`, `    text #2 0,0 8x20 "a"`, `    text #3 200,0 8x20 "b"` and `    text #4 0,20 8x20 "c"`

### Requirement: The Layout Modifier
`/prism/compose/ui` MUST declare `Modifier.layout(measure: &MeasureScope.(Measurable, Constraints) -> MeasureResult)`, which appends an element whose step is `measure`. The node MUST name the step function through a registration, as it names a handler. Two such elements MUST be equal when they name the same registration, which a step closure rebuilt equal at the same position keeps. `dump` MUST print the element as `layout`.

#### Scenario: A layout modifier moves its content
- **WHEN** a headless app of 400 × 300 composes `Text("a", modifier = Modifier.layout { measurable, constraints -> val p = measurable.measure(constraints); layout(p.width + 10, p.height) { p.place(10, 0) } }.background(Color.Red))` and its script is `dump` then `dump draw`
- **THEN** stdout is the lines `window 400x300`, `  text #1 0,0 18x20 "a" layout background(#FFFF0000)`, `clear 400x300 #FFFFFFFF`, `rect 10,0 8x20 #FFFF0000` and `text 10,0 size 16 #FF000000 "a"`

#### Scenario: A card with an equal layout modifier is skipped
- **WHEN** `compose fun Card(modifier: Modifier) { println("card"); Box(modifier = modifier) { } }` is called as `Card(modifier = Modifier.layout { measurable, constraints -> val p = measurable.measure(constraints); layout(p.width, p.height) { p.place(0, 0) } })` in a column beside `Text("${c.value}")` and a `Button` incrementing `c`, and the headless script is `click "+"`
- **THEN** stdout is `card` once: the recomposition after the click skips `Card`

### Requirement: Clickable and Toggleable Modifiers
`clickable(enabled = true, role = null, onClick)` MUST make the bounds of the rest of the chain at its position a click target that calls `onClick`, and `toggleable(value, enabled = true, role = null, onValueChange)` one that calls `onValueChange(!value)`; both are plain functions whose result holds the callback ("Modifiers Hold the Callbacks They Name").

#### Scenario: A clickable box
- **WHEN** a headless app composes `Box(modifier = Modifier.size(40.dp).clickable { println("box") }) { }` and its script is `click 10 10`
- **THEN** stdout is `box` and a newline

#### Scenario: The clickable area follows the chain
- **WHEN** a headless app composes `Box(modifier = Modifier.padding(20.dp).clickable { println("hit") }.size(10.dp)) { }` and its script is `click 5 5` then `click 25 25`
- **THEN** stdout is `hit` once

#### Scenario: A toggleable text
- **WHEN** a headless app composes `compose fun Switcher() { val on = remember { mutableStateOf(false) }; Text(if (on.value) "on" else "off", modifier = Modifier.toggleable(value = on.value) { on.value = it }) }` and its script is `click "off"` then `dump`
- **THEN** the dump holds `text #1 0,0 16x20 "on" toggleable(on)`

### Requirement: Nodes Name Handlers Their Groups Own
A callback given to `clickable`, `toggleable`, a text field, a `Layout` or `Modifier.layout` MUST be named by its node through a registration, owned by the group open where the modifier or node is made, that refers to the callback without owning it: the callback outlives that group (references, "Arguments of Composables Outlive Them"), and the group releases the registration. Any number of nodes MAY name one callback, whatever its captures.

#### Scenario: A Copy handler shared by two nodes
- **WHEN** a headless app composes `compose fun Two() { val c = remember { mutableStateOf(0) }; val m = Modifier.size(10.dp).clickable { c.value += 1 }; Column { Box(modifier = m) { }; Box(modifier = m) { }; Text("${c.value}") } }` and its script is `click 5 5`, `click 5 15` and `dump`
- **THEN** the dump holds `text #4 0,20 8x20 "2"`, and the exit status is 0

#### Scenario: A handler owning a String shared by two nodes
- **WHEN** a headless app composes `compose fun Two() { val label = "x" + "y"; val m = Modifier.size(10.dp).clickable { println(label) }; Column { Box(modifier = m) { }; Box(modifier = m) { } } }` under `--check-allocations`, and its script is `click 5 5` and `click 5 15`
- **THEN** stdout is `xy` twice, one per line, and the exit status is 0

#### Scenario: A remembered clickable modifier keeps its handler
- **WHEN** a headless app composes `compose fun Screen() { val c = remember { mutableStateOf(0) }; val m = Modifier.size(20.dp).clickable { c.value += 1 }; Column { Box(modifier = m) { }; Text("${c.value}") } }` under `--check-allocations`, and its script is `click 5 5`, `click 5 5` and `dump`
- **THEN** the dump holds a text node reading `2`, and the exit status is 0: each pass rebuilds an equal closure, which keeps its storage and its registration, while a `remember` calculation building the modifier would be `E5008`

### Requirement: Toolkit Handler Misuse
Registering a toolkit callback while no app runs a pass on the thread, and naming a released registration in a node, MUST end the program with `ui misuse: modifier handlers are made only while runApp runs` and `ui misuse: stale modifier handler`; a modifier holding a callback can only reach a node while its registration lives (references, "Values Built From Callbacks Hold Them"), so the second remains a safety net.

#### Scenario: Handlers need a running app
- **WHEN** `fun main() { val m = Modifier.clickable { } }` runs
- **THEN** stderr is exactly `panic: ui misuse: modifier handlers are made only while runApp runs` and a newline, and the exit status is 101

#### Scenario: A modifier kept past the handler a handler made
- **WHEN** a headless app composes `compose fun Screen() { val saved = remember { mutableStateOf(Modifier) }; Column { Box(modifier = saved.value.size(10.dp)) { }; Button(onClick = { saved.value = Modifier.clickable { println("x") } }) { Text("make") } } }`
- **THEN** the borrow checker emits `E5007` at `saved.value`: the modifier holds a borrow of the click handler's closure, a temporary of its statement, so it cannot be written into a state

#### Scenario: A remembered modifier kept past its parent's handler
- **WHEN** `compose fun Card(onClick: &() -> Unit) { val m = remember { Modifier.size(20.dp).clickable(onClick = onClick) }; Box(modifier = m) { } }` is checked
- **THEN** the borrow checker emits `E5007`: a remembered modifier cannot hold the callback, so Compose's stale-lambda bug of a remembered modifier is a compile error

## REMOVED Requirements

### Requirement: Handler Parameters Are Attached
**Reason**: `attached` is removed; callbacks are function references.
**Migration**: See "Callback Parameters Are Function References", which keeps both scenarios, the first over shared items.

## MODIFIED Requirements

### Requirement: Text Takes Borrowed Text
`Text(text: &String, modifier = Modifier, color = Color.Unspecified, fontSize = TextUnit.Unspecified, style = MaterialTheme.typography.bodyLarge)` MUST show its text in one text node, through `BasicText`. The text MUST be borrowed, so literals, templates and a state's contents in a composable context pass without a clone. A specified `color` or `fontSize` MUST take precedence over the style's, and an unspecified font size MUST be 16.

#### Scenario: Text of a state's string
- **WHEN** `compose fun Name(name: &State<String>) { Text(name.value.clone()); Text("Hello ${name.value}") }` is checked (a state's value is replaced by a write, so a composable is given a clone of it or a template, which the composition keeps, `composable-arguments-outlive`)
- **THEN** the file typechecks, without `E4017`

#### Scenario: An explicit colour wins over the style
- **WHEN** a headless app composes `Text("a", color = Color.Blue, style = TextStyle(Color.Red, 24.sp))` and its script is `dump`
- **THEN** the dump holds `text #1 0,0 12x30 "a" color #FF0000FF fontSize 24`

### Requirement: Text Fields
`TextField(value: &String, onValueChange, modifier = Modifier, enabled = true, textStyle = MaterialTheme.typography.bodyLarge)` MUST be a `BasicTextField` whose modifier is the caller's followed by `defaultMinSize(minWidth = 200.dp)`, a frame of `#FF79747E` and `#FF6750A4`, and `padding(8.dp)`. A text field node MUST show one unwrapped line of `value`, and only `value`: an edit calls `onValueChange` with the new text, and the field changes when the program passes a new `value`.

#### Scenario: Typing into a text field
- **WHEN** a headless app of 400 × 300 composes `compose fun Form() { val name = remember { mutableStateOf("") }; Column { TextField(value = name.value.clone(), onValueChange = { name.value = it }); Text("Hello ${name.value}") } }`, and its script is `click 100 18`, `type "ab"`, `key backspace`, `type "c"` and `dump`
- **THEN** stdout is the lines `window 400x300`, `  column #1 0,0 200x56`, `    textfield #2 0,0 200x36 "ac" focused defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)` and `    text #3 0,36 64x20 "Hello ac"`

#### Scenario: A field the program does not update
- **WHEN** the same app's `onValueChange` is `{ println(it) }` and its script is `click 100 18`, `type "ab"` and `dump`
- **THEN** stdout holds `a` and `b` on their own lines, and the dump shows the text field with no text

### Requirement: Offset
`offset(x: Dp = 0.dp, y: Dp = 0.dp)` of `/prism/compose/layout` MUST lay out the rest of the chain under the same constraints, keep its size, and place it at `(x, y)`, so that the elements after it, the content and the children are drawn and hit there while the node keeps its size and position. `dump` MUST print it as `offset(<x>,<y>)`.

#### Scenario: An offset background
- **WHEN** a headless app of 400 × 300 composes `Box(modifier = Modifier.offset(x = 10.dp, y = 5.dp).background(Color.Red).size(20.dp)) { }` and its script is `dump` then `dump draw`
- **THEN** stdout is the lines `window 400x300`, `  box #1 0,0 20x20 offset(10,5) background(#FFFF0000) size(20x20)`, `clear 400x300 #FFFFFFFF` and `rect 10,5 20x20 #FFFF0000`

#### Scenario: The clickable area follows an offset
- **WHEN** a headless app composes `Box(modifier = Modifier.offset(x = 20.dp).clickable { println("hit") }.size(10.dp)) { }` and its script is `click 5 5` then `click 25 5`
- **THEN** stdout is `hit` once

#### Scenario: A text field is hit where it is drawn
- **WHEN** a headless app of 400 × 300 composes `TextField(name.value.clone(), { name.value = it }, modifier = Modifier.offset(x = 150.dp))` and its script is `click 50 18`, `dump`, `click 250 18`, `type "a"` and `dump`
- **THEN** the first dump holds `textfield #1 0,0 200x36 offset(150,0) defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)`, unfocused, and the second `textfield #1 0,0 200x36 "a" focused offset(150,0) defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)`
