# UI Specification

## Purpose
The UI toolkit turns compositions into user interfaces: the toolkit modules `/prism/compose/ui`, `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3`, split and named as Jetpack Compose's artifacts, with their composables and ordered modifier chains; the native node tree they drive and the handler table their modifiers name; constraint layout; the display list; input dispatched to handlers owned by nodes; `runApp`'s frame loop; and the headless mode with event scripts and text dumps through which every behaviour is tested. Unless a scenario names its imports, its program imports the four toolkit modules.

## Requirements

### Requirement: The Toolkit Is a Native Node Tree Without Window Code
The node tree, layout, display list, input and frame loop MUST be in a `prism-ui` crate that depends only on `prism-runtime` and `prism-compose`. Generated code MUST reach it only through its C entry points, called by symbol. No window system crate MUST be a dependency of `prism-ui` or of the backend.

#### Scenario: Headless programs link no window code
- **WHEN** a Rust test of `prism-ui` reads its `Cargo.toml`, and `cargo test -p prism-ui` builds the crate's tests
- **THEN** its only dependencies are `prism-runtime` and `prism-compose`, and the tests build and pass without any window crate

### Requirement: The Toolkit Modules Follow Compose's Artifacts
The toolkit MUST be declared by four bundled modules, one per Jetpack Compose artifact: `/prism/compose/ui` (`compose-ui`), `/prism/compose/foundation` (`compose-foundation`), `/prism/compose/layout` (`compose-foundation-layout`) and `/prism/compose/material3` (`compose-material3`). Each name MUST be declared by the module of the artifact that declares it in Compose, so that a file uses it only after importing that module.

#### Scenario: UI toolkit is imported
- **WHEN** a file without imports declares `compose fun Screen() { Column { } }`
- **THEN** the type checker emits `E4001` for `Column`, with help naming `import /prism/compose/layout`, and the file typechecks once it declares `import /prism/compose/layout`

#### Scenario: Names live in their Compose module
- **WHEN** a file declares `import /prism/compose/ui`, `import /prism/compose/layout` and `compose fun Screen() { Box(modifier = Modifier.background(Color.Red)) { } }`
- **THEN** the type checker emits `E4006` for `background`, with help naming `import /prism/compose/foundation`, and the file typechecks once it also declares `import /prism/compose/foundation`

### Requirement: Running an App
`runApp(title, width, height, content)` MUST compose `content` once, lay it out in a window of `width` × `height` logical pixels, and then run the frame loop until the window closes or the event script ends. It MUST then drop its composition, releasing every node, every handler and the values nodes own, and return.

#### Scenario: runApp returns and frees everything
- **WHEN** `fun main() { runApp(width = 200, height = 100) { Text("hi") }; println("after") }` runs with `prism run --check-allocations --headless` and no event script
- **THEN** stdout is `after` and a newline, and the exit status is 0

### Requirement: One App at a Time
A thread MUST run at most one app. Calling `runApp` while an app runs on the thread, for instance from a handler, MUST end the program with `ui misuse: runApp called while an app is running`.

#### Scenario: runApp from a handler
- **WHEN** `compose fun Screen() { Button(onClick = { runApp { } }) { Text("nest") } }` is the content of a headless app whose script is `click "nest"`
- **THEN** stderr is exactly `panic: ui misuse: runApp called while an app is running` and a newline, and the exit status is 101

### Requirement: Apps Need a Window or Headless Mode
When `prism run` has no window system to offer and `--headless` is not given, `runApp` MUST end the program with `ui misuse: no window system is available; run with --headless`.

#### Scenario: No window and no headless mode
- **WHEN** `fun main() { runApp { Text("hi") } }` runs with `prism run --check-allocations main.prism` in a build without a window host
- **THEN** stderr is exactly `panic: ui misuse: no window system is available; run with --headless` and a newline, and the exit status is 101

### Requirement: Starting an App in a Composable Is Rejected
A call of `runApp` in a composable context MUST be rejected with `E4030` (`CompositionInComposable`), as calls of `composition` are. In a non-composable closure written inside a composable, it MUST be accepted.

#### Scenario: runApp inside a composable
- **WHEN** `compose fun Screen() { runApp { } }` is checked with `import /prism/compose/ui`
- **THEN** the type checker emits `E4030` at `runApp`

### Requirement: Toolkit Composables Run Only in an App
A toolkit composable composed in a composition that `runApp` did not start MUST end the program with `ui misuse: toolkit composables run only inside runApp`.

#### Scenario: A toolkit composable in a plain composition
- **WHEN** `fun main() { val c = composition { Text("a") } }` runs
- **THEN** stderr is exactly `panic: ui misuse: toolkit composables run only inside runApp` and a newline, and the exit status is 101

### Requirement: Toolkit Composables Take Values and Callbacks
As Compose hoists state, every public composable of the toolkit modules MUST take what it shows as values, its content as composable lambdas and its events as function-reference callbacks (`onClick: &() -> Unit`), and MUST NOT take a `State` or a `MutableState` in any parameter, receiver or context type. This is guidance, not a compiler rule: an app's composable that takes a state, to read it late as Compose's deferred reads do, MUST be accepted without a diagnostic.

#### Scenario: Toolkit composables take no state
- **WHEN** the library's tests read the public composables of `/prism/compose/ui`, `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3` from their ABIs
- **THEN** no parameter, receiver or context type of any of them names `State` or `MutableState`, and `Text`, `Column`, `Box`, `Button`, `Checkbox` and `TextField` are among them

#### Scenario: A composable taking a state is accepted
- **WHEN** a headless app declares `compose fun Label(count: &State<Int>) { Text("count ${count.value}") }` and a screen remembering `val count = remember { mutableStateOf(0) }` that composes `Button(onClick = { count.value += 1 }) { Text("+") }` and `Label(count)`, and its script is `dump recompositions`, `click "+"`, `dump recompositions` and `dump`, under `--check-allocations`
- **THEN** it checks with no diagnostic and exits with status 0, the second section lists `ran 1 skipped 0` for `Label` alone, and the dump shows the text `count 1`

#### Scenario: A remembered model's methods in callbacks
- **WHEN** a headless app declares `struct CounterModel { val count: MutableState<Int> = mutableStateOf(0) }` with `fun CounterModel.inc() { count.value += 1 }` and `fun CounterModel.dec() { count.value -= 1 }`, and composes `compose fun Counter() { val counter = remember { CounterModel() }; Row { Button(onClick = { counter.dec() }) { Text("-") }; Text("${counter.count.value}"); Button(onClick = { counter.inc() }) { Text("+") } } }`, and its script is `click "+"`, `click "+"`, `click "-"`, `click "+"` and `dump`, under `--check-allocations`
- **THEN** it exits with status 0, and the dump shows the text `2` between the buttons `-` and `+`

### Requirement: Layout Composables
`/prism/compose/layout` MUST declare `Column(modifier, verticalArrangement, horizontalAlignment, content)`, `Row(modifier, horizontalArrangement, verticalAlignment, content)` and `Box(modifier, contentAlignment, content)`, each with the defaults `Modifier`, `Arrangement.Top` or `Arrangement.Start`, and `Alignment.Start`, `Alignment.Top` or `Alignment.TopStart`, and a composable content lambda with the receiver `ColumnScope`, `RowScope` or `BoxScope` as the last parameter.

#### Scenario: Counter screen
- **WHEN** `compose fun Counter() { val c = remember { mutableStateOf(0) }; Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) { Text("Count: ${c.value}"); Button(onClick = { c.value += 1 }) { Text("+") } } }` is checked
- **THEN** the file typechecks, and the `Button` closure captures `c` by copy

### Requirement: Text Takes Borrowed Text
`Text(text: &String, modifier = Modifier, color = Color.Unspecified, fontSize = TextUnit.Unspecified, style = MaterialTheme.typography.bodyLarge)` MUST show its text in one text node, through `BasicText`. The text MUST be borrowed, so literals, templates and a state's contents in a composable context pass without a clone. A specified `color` or `fontSize` MUST take precedence over the style's, and an unspecified font size MUST be 16.

#### Scenario: Text of a state's string
- **WHEN** `compose fun Name(name: &State<String>) { Text(name.value); Text("Hello ${name.value}") }` is checked (a state's value is read through its durable getter, and a written value is kept for the compositions that read it, `library-state`)
- **THEN** the file typechecks, without `E4017`

#### Scenario: An explicit colour wins over the style
- **WHEN** a headless app composes `Text("a", color = Color.Blue, style = TextStyle(Color.Red, 24.sp))` and its script is `dump`
- **THEN** the dump holds `text #1 0,0 12x30 "a" color #FF0000FF fontSize 24`

### Requirement: Buttons
`Button(onClick, modifier = Modifier, enabled = true, shape = ButtonDefaults.shape, colors = ButtonDefaults.buttonColors(), content: compose RowScope.() -> Unit)` MUST be a box node with the caller's modifier followed by `background(container colour, shape)` and `clickable` with the role `Button`, its content colour that of `colors`, holding a row with `defaultMinSize(58.dp, 40.dp)` and `padding(horizontal = 24.dp, vertical = 8.dp)`, arranged `Center` and aligned `CenterVertically`.

#### Scenario: A button's size and label position
- **WHEN** a headless app of 400 × 300 composes `Button(onClick = { }) { Text("+") }` and its script is `dump`
- **THEN** the dump holds `box #1 0,0 58x40 contentColor #FFFFFFFF background(#FF6750A4 RoundedCorner(50%)) clickable(Button)`, then `row #2 0,0 58x40 arrangement Center alignment CenterVertically defaultMinSize(58x40) padding(24,8,24,8)` one level deeper, and `text #3 25,10 8x20 "+"` one level deeper again

### Requirement: Button Colours and Shape
`ButtonDefaults.buttonColors()` MUST give the container and content colours `#FF6750A4` and `#FFFFFFFF`, and `#1F1D1B20` and `#611D1B20` when disabled, and `ButtonDefaults.shape` MUST have corners of 50 percent.

#### Scenario: A button label is drawn in its content colour
- **WHEN** a headless app of 400 × 300 composes `Button(onClick = { }) { Text("+") }` and its script is `dump draw`
- **THEN** stdout is the lines `clear 400x300 #FFFFFFFF`, `rect 0,0 58x40 #FF6750A4 radius 20` and `text 25,10 size 16 #FFFFFFFF "+"`

### Requirement: Checkboxes
`Checkbox(checked, onCheckedChange: &(Bool) -> Unit, modifier = Modifier, enabled = true)` MUST be a box node with the caller's modifier, `toggleable` with the role `Checkbox` and `size(20.dp)`, then a background and a border of 2 in `#FF6750A4` when checked, or a border of 2 in `#FF49454F`, with corners of 2. A click on an enabled checkbox MUST call `onCheckedChange` with the opposite of `checked`, and the box MUST NOT change until the program passes a new `checked`.

#### Scenario: Toggling a checkbox
- **WHEN** a headless app of 400 × 300 composes `compose fun Task() { val done = remember { mutableStateOf(false) }; Row { Checkbox(checked = done.value, onCheckedChange = { done.value = it }); Text("milk") } }`, and its script is `click 10 10` then `dump`
- **THEN** stdout is the lines `window 400x300`, `  row #1 0,0 52x20`, `    box #2 0,0 20x20 toggleable(Checkbox on) size(20x20) background(#FF6750A4 RoundedCorner(2)) border(2 #FF6750A4 RoundedCorner(2))` and `    text #3 20,0 32x20 "milk"`

### Requirement: Text Fields
`TextField(value: &String, onValueChange, modifier = Modifier, enabled = true, textStyle = MaterialTheme.typography.bodyLarge)` MUST be a `BasicTextField` whose modifier is the caller's followed by `defaultMinSize(minWidth = 200.dp)`, a frame of `#FF79747E` and `#FF6750A4`, and `padding(8.dp)`. A text field node MUST show one unwrapped line of `value`, and only `value`: an edit calls `onValueChange` with the new text, and the field changes when the program passes a new `value`.

#### Scenario: Typing into a text field
- **WHEN** a headless app of 400 × 300 composes `compose fun Form() { val name = remember { mutableStateOf("") }; Column { TextField(value = name.value, onValueChange = { name.value = it }); Text("Hello ${name.value}") } }`, and its script is `click 100 18`, `type "ab"`, `key backspace`, `type "c"` and `dump`
- **THEN** stdout is the lines `window 400x300`, `  column #1 0,0 200x56`, `    textfield #2 0,0 200x36 "ac" focused defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)` and `    text #3 0,36 64x20 "Hello ac"`

#### Scenario: A field the program does not update
- **WHEN** the same app's `onValueChange` is `{ println(it) }` and its script is `click 100 18`, `type "ab"` and `dump`
- **THEN** stdout holds `a` and `b` on their own lines, and the dump shows the text field with no text

### Requirement: Surfaces
`Surface(modifier = Modifier, shape: Shape = RectangleShape, color: Color = MaterialTheme.colorScheme.surface, contentColor: Color = MaterialTheme.colorScheme.onSurface, content: compose () -> Unit)` MUST be a box node with the caller's modifier followed by `background(color, shape)`, whose content colour is `contentColor`.

#### Scenario: A surface sets its content colour
- **WHEN** a headless app of 400 × 300 composes `Surface(color = Color.Black, contentColor = Color.White) { Text("a") }` and its script is `dump draw`
- **THEN** stdout is the lines `clear 400x300 #FFFFFFFF`, `rect 0,0 8x20 #FF000000` and `text 0,0 size 16 #FFFFFFFF "a"`

### Requirement: Spacers
`Spacer(modifier: Modifier)` MUST be a node without content, whose size comes from its modifier and its constraints only.

#### Scenario: A spacer between texts
- **WHEN** a headless app composes `Column { Text("a"); Spacer(modifier = Modifier.height(8.dp)); Text("b") }` and its script is `dump`
- **THEN** the dump holds `spacer #3 0,20 0x8 height(8)` and `text #4 0,28 8x20 "b"`

### Requirement: Modifier Is an Ordered Chain
`Modifier` MUST be a `Copy` value holding a sequence of elements, and its companion value `Modifier` MUST be the empty chain. Each modifier function MUST return a copy with one element appended, and `then(other)` MUST append the elements of `other` in order. Two chains MUST be equal exactly when they hold equal elements in the same order. No modifier function MUST be composable.

#### Scenario: Modifier order matters
- **WHEN** `fun main() { println(Modifier.background(Color.Red).padding(8.dp) == Modifier.padding(8.dp).background(Color.Red)); println(Modifier.padding(8.dp).background(Color.Red) == Modifier.padding(8.dp).background(Color.Red)); println(Modifier.padding(4.dp).then(Modifier.size(10.dp)) == Modifier.padding(4.dp).size(10.dp)) }` runs
- **THEN** stdout is `false`, `true` and `true`, one per line

#### Scenario: Order decides what a background covers
- **WHEN** a headless app of 400 × 300 composes `Column { Box(modifier = Modifier.padding(8.dp).background(Color.Red)) { Text("a") }; Box(modifier = Modifier.background(Color.Blue).padding(8.dp)) { Text("b") } }` and its script is `dump draw`
- **THEN** stdout is the lines `clear 400x300 #FFFFFFFF`, `rect 8,8 8x20 #FFFF0000`, `text 8,8 size 16 #FF000000 "a"`, `rect 0,36 24x36 #FF0000FF` and `text 8,44 size 16 #FF000000 "b"`

### Requirement: Modifier Chains Hold at Most Sixteen Elements
Appending a seventeenth element to a chain MUST end the program with `ui misuse: a modifier chain holds more than 16 elements`.

#### Scenario: A seventeenth element
- **WHEN** `fun main() { var m = Modifier; for (i in 1..17) { m = m.padding(1.dp) }; println("never") }` runs
- **THEN** stdout is empty, stderr is exactly `panic: ui misuse: a modifier chain holds more than 16 elements` and a newline, and the exit status is 101

### Requirement: Modifier Chains Are Built Only Through Modifier Functions
The fields of `Modifier` (`count`, `first` and `second`) and of `ModifierElements` (`e0` to `e7`) MUST be `private` to `/prism/compose/ui`. A program MUST build and combine chains only through `Modifier` and the modifier functions (`padding`, `size`, `clickable`, `then`, ...): constructing either struct or reading its fields outside that module MUST be `E4007`.

#### Scenario: A chain cannot be built or read by hand
- **WHEN** a file importing `/prism/compose/ui` declares `fun count(m: &Modifier): Int = m.count` and `fun empty(): Modifier = Modifier(0, Modifier.first, Modifier.second)`
- **THEN** the type checker emits `E4007` at `count`, at the construction of `Modifier`, and at `first` and `second`, each naming a private field of `prism/compose/ui`

#### Scenario: Chains built through modifier functions still compare
- **WHEN** a file importing `/prism/compose/ui`, `/prism/compose/layout` and `/prism/core` runs `fun main() { println(Modifier.padding(4.dp).size(8.dp) == Modifier.padding(4.dp).then(Modifier.size(8.dp))) }` with `--check-allocations`
- **THEN** stdout is `true`, and the exit status is 0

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

### Requirement: Padding Accumulates
`padding(all = 0.dp, horizontal = all, vertical = all, start = horizontal, top = vertical, end = horizontal, bottom = vertical)` MUST lay out the rest of the chain inside the padding, so that chained paddings add up.

#### Scenario: Chained paddings add up
- **WHEN** a headless app composes `Box(modifier = Modifier.padding(8.dp).padding(4.dp)) { Text("a") }` and its script is `dump`
- **THEN** the dump holds `box #1 0,0 32x44 padding(8) padding(4)` and `text #2 12,12 8x20 "a"`

#### Scenario: Horizontal padding
- **WHEN** a headless app composes `Box(modifier = Modifier.padding(horizontal = 8.dp)) { Text("a") }` and its script is `dump`
- **THEN** the dump holds `box #1 0,0 24x20 padding(8,0,8,0)` and `text #2 8,0 8x20 "a"`

### Requirement: Size Modifiers
`width(w)`, `height(h)` and `size(width, height = width)` MUST make the size of the rest of the chain exact, clamped into its constraints. An element MUST constrain the elements after it, so a padding before a size adds to the node's size and a padding after it does not.

#### Scenario: A size larger than the window is clamped
- **WHEN** a headless app of 400 × 300 composes `Box(modifier = Modifier.size(500.dp)) { }` and its script is `dump`
- **THEN** the dump holds `box #1 0,0 400x300 size(500x500)`

#### Scenario: Padding before or after a size
- **WHEN** a headless app composes `Column { Box(modifier = Modifier.padding(8.dp).size(40.dp)) { Text("a") }; Box(modifier = Modifier.size(40.dp).padding(8.dp)) { Text("b") } }` and its script is `dump`
- **THEN** the dump holds `box #2 0,0 56x56 padding(8) size(40x40)`, `text #3 8,8 8x20 "a"`, `box #4 0,56 40x40 size(40x40) padding(8)` and `text #5 8,64 8x20 "b"`

### Requirement: Minimum and Filling Sizes
`defaultMinSize(minWidth, minHeight)` MUST raise a minimum of 0 to each specified value. `fillMaxWidth(fraction = 1.0)`, `fillMaxHeight(fraction)` and `fillMaxSize(fraction)` MUST make the size that fraction of the maximum the constraints allow on that axis, rounded down, when that maximum is bounded.

#### Scenario: Minimum and fractional sizes
- **WHEN** a headless app of 400 × 300 composes `Column { Box(modifier = Modifier.defaultMinSize(minWidth = 30.dp)) { Text("a") }; Box(modifier = Modifier.fillMaxWidth(0.5)) { } }` and its script is `dump`
- **THEN** the dump holds `box #2 0,0 30x20 defaultMinSize(30x-)` and `box #4 0,20 200x0 fillMaxWidth(0.5)`

### Requirement: Offset
`offset(x: Dp = 0.dp, y: Dp = 0.dp)` of `/prism/compose/layout` MUST lay out the rest of the chain under the same constraints, keep its size, and place it at `(x, y)`, so that the elements after it, the content and the children are drawn and hit there while the node keeps its size and position. `dump` MUST print it as `offset(<x>,<y>)`.

#### Scenario: An offset background
- **WHEN** a headless app of 400 × 300 composes `Box(modifier = Modifier.offset(x = 10.dp, y = 5.dp).background(Color.Red).size(20.dp)) { }` and its script is `dump` then `dump draw`
- **THEN** stdout is the lines `window 400x300`, `  box #1 0,0 20x20 offset(10,5) background(#FFFF0000) size(20x20)`, `clear 400x300 #FFFFFFFF` and `rect 10,5 20x20 #FFFF0000`

#### Scenario: The clickable area follows an offset
- **WHEN** a headless app composes `Box(modifier = Modifier.offset(x = 20.dp).clickable { println("hit") }.size(10.dp)) { }` and its script is `click 5 5` then `click 25 5`
- **THEN** stdout is `hit` once

#### Scenario: A text field is hit where it is drawn
- **WHEN** a headless app of 400 × 300 composes `TextField(name.value, { name.value = it }, modifier = Modifier.offset(x = 150.dp))` and its script is `click 50 18`, `dump`, `click 250 18`, `type "a"` and `dump`
- **THEN** the first dump holds `textfield #1 0,0 200x36 offset(150,0) defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)`, unfocused, and the second `textfield #1 0,0 200x36 "a" focused offset(150,0) defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)`

### Requirement: Weights Share the Remaining Space of a Row or Column
In a row or column, the children with a `weight(weight, fill = true)` MUST share, by weight, the space that the children without one leave on the main axis, when the main axis is bounded: exactly with `fill`, and at most without it.

#### Scenario: A weighted text fills a row
- **WHEN** a headless app composes `Row(modifier = Modifier.width(200.dp)) { Text("a", modifier = Modifier.weight(1.0)); Text("bb") }` and its script is `dump`
- **THEN** the dump holds `row #1 0,0 200x20 width(200)`, `text #2 0,0 184x20 "a" weight(1.0)` and `text #3 184,0 16x20 "bb"`

### Requirement: A Child's Alignment
A child's `align(alignment)` MUST override its parent's alignment for that child, on the axes the parent aligns: horizontal in a column, vertical in a row, both in a box.

#### Scenario: Aligning one child
- **WHEN** a headless app composes `Column { Column(modifier = Modifier.width(100.dp)) { Text("a"); Text("b", modifier = Modifier.align(Alignment.End)) }; Box(modifier = Modifier.size(100.dp)) { Text("c", modifier = Modifier.align(Alignment.BottomEnd)) } }` and its script is `dump`
- **THEN** the dump holds `text #3 0,0 8x20 "a"`, `text #4 92,20 8x20 "b" align(End)` and `text #6 92,120 8x20 "c" align(BottomEnd)`

### Requirement: Scoped Modifiers Need Their Scope
`weight` MUST be available only in the content of a row or a column, and `align` only in the content of a box, a row or a column, as extensions of `Modifier` whose context is `RowScope`, `ColumnScope` or `BoxScope`, resolved against the innermost implicit receiver.

#### Scenario: A scoped modifier outside its scope
- **WHEN** `compose fun Screen() { Box { Text("a", modifier = Modifier.weight(1.0)) } }` is checked
- **THEN** the type checker rejects `weight`, which needs a `RowScope` or `ColumnScope` receiver, with the error `receiver-lambdas` reports for a missing context

### Requirement: Backgrounds and Borders
`background(color, shape = RectangleShape)` and `border(width, color, shape = RectangleShape)` MUST draw over the bounds of the rest of the chain at their position, in chain order, before the node's own content. `RectangleShape`, `CircleShape`, `RoundedCornerShape(size)` and `RoundedCornerShape(percent = p)` MUST give corner radii of 0, half the smaller side, `size`, and `p` percent of the smaller side.

#### Scenario: A rounded background around padding
- **WHEN** a headless app composes `Box(modifier = Modifier.background(Color.Red, RoundedCornerShape(4.dp)).padding(8.dp)) { Text("a") }` and its script is `dump draw`
- **THEN** stdout is the lines `clear 400x300 #FFFFFFFF`, `rect 0,0 24x36 #FFFF0000 radius 4` and `text 8,8 size 16 #FF000000 "a"`, for a window of 400 × 300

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

### Requirement: Units
`Dp` and `TextUnit` MUST be `Copy` structs holding whole logical pixels in `value`, and `n.dp` and `n.sp` MUST build them from an `Int`.

#### Scenario: Building units
- **WHEN** `fun main() { println(16.dp == Dp(16)); println(16.dp.value + 2.sp.value) }` runs
- **THEN** stdout is `true` and `18`, one per line

### Requirement: Colors
`Color` MUST be a `Copy` struct holding an ARGB value in `argb`, built by `Color(0xAARRGGBB)`. Its companion value `Color` MUST hold `Black`, `DarkGray`, `Gray`, `LightGray`, `White`, `Red`, `Green`, `Blue`, `Yellow`, `Cyan`, `Magenta`, `Transparent` and `Unspecified` with Jetpack Compose's values, and `Unspecified` MUST be `Color(0x1_0000_0000)`.

#### Scenario: Named and constructed colours are equal
- **WHEN** `fun main() { println(Color.Red == Color(0xFFFF0000)); println(Color.Unspecified.argb) }` runs
- **THEN** stdout is `true` and `4294967296`, one per line

### Requirement: Content Colour Is Inherited
A text whose colour is unspecified MUST be drawn in the content colour of its nearest ancestor that sets one, and in black when none does. `Surface` and `Button` MUST set their node's content colour.

#### Scenario: A button label is white
- **WHEN** the counter screen runs headless in a window of 400 × 300 with the script `dump draw`
- **THEN** stdout is the lines `clear 400x300 #FFFFFFFF`, `text 16,16 size 16 #FF000000 "Count: 0"`, `rect 16,44 58x40 #FF6750A4 radius 20` and `text 41,54 size 16 #FFFFFFFF "+"`

### Requirement: Arrangements and Alignments
`Arrangement` MUST offer `Top`, `Bottom`, `Start`, `End`, `Center`, `SpaceBetween`, `SpaceAround`, `SpaceEvenly` and `spacedBy(space)` on a row's or column's main axis, with integer positions. `Alignment` MUST offer the nine two-axis values (`TopStart` to `BottomEnd`, `Center`) and the one-axis `Start`, `CenterHorizontally`, `End`, `Top`, `CenterVertically` and `Bottom`.

#### Scenario: Column stacks children
- **WHEN** a headless app composes `Column(verticalArrangement = Arrangement.spacedBy(8.dp)) { Text("a"); Text("b") }` and its script is `dump`
- **THEN** the dump holds `column #1 0,0 8x48 arrangement spacedBy(8)`, `text #2 0,0 8x20 "a"` and `text #3 0,28 8x20 "b"`: the second is placed 28 pixels below the first

#### Scenario: Space between two texts
- **WHEN** a headless app composes `Row(modifier = Modifier.width(100.dp), horizontalArrangement = Arrangement.SpaceBetween) { Text("a"); Text("b") }` and its script is `dump`
- **THEN** the dump holds `text #2 0,0 8x20 "a"` and `text #3 92,0 8x20 "b"`

#### Scenario: Centred content in a box
- **WHEN** a headless app of 400 × 300 composes `Box(modifier = Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { Text("ab") }` and its script is `dump`
- **THEN** the dump holds `box #1 0,0 400x300 alignment Center fillMaxSize` and `text #2 192,140 16x20 "ab"`

### Requirement: Constraint Layout in Logical Pixels
Layout MUST be one measure-and-place pass over the node tree: a parent gives each child minimum and maximum sizes, the child gives back its size, and the parent places it. In a node, each modifier element MUST constrain and size the elements after it, from the first, and the content MUST be measured under what remains, by its measure policy or by text measurement. Sizes and positions MUST be `Int` logical pixels. The window MUST give its children 0 to its size and place them at its top-left.

#### Scenario: Padding around a column
- **WHEN** a headless app composes `Column(modifier = Modifier.padding(16.dp)) { Text("Hi") }` and its script is `dump`
- **THEN** the dump holds `column #1 0,0 48x52 padding(16)` and `text #2 16,16 16x20 "Hi"`

### Requirement: Text Measurement
Text MUST be measured through a font metrics interface. Headless runs MUST use fixed-advance metrics: every character advances half the font size, rounded down, and a line is 5/4 of the font size high, rounded down. Lines MUST break at each newline, and greedily at spaces when the next word would exceed the maximum width. A word wider than the line MUST stay whole.

#### Scenario: Wrapped text
- **WHEN** a headless app composes `Text("aa bb cc", modifier = Modifier.width(40.dp))` and its script is `dump` then `dump draw`
- **THEN** the dump holds `text #1 0,0 40x40 "aa bb cc" width(40)`, and the display list holds `text 0,0 size 16 #FF000000 "aa bb"` and `text 0,20 size 16 #FF000000 "cc"`

#### Scenario: A larger font
- **WHEN** a headless app composes `Text("abc", fontSize = 24.sp)` and its script is `dump`
- **THEN** the dump holds `text #1 0,0 36x30 "abc" fontSize 24`

### Requirement: Layout Reuses Clean Measurements
A node whose properties, modifier chain, measure policy and descendants did not change since its last measurement, and that is measured with the same constraints, MUST reuse its last size without measuring its subtree or calling its policy. A node whose changed children keep their sizes MUST keep its size and their positions without calling its policy.

#### Scenario: One changed text is measured alone
- **WHEN** a Rust test lays out a tree of a column of 100 texts with a measurer that counts the characters it measures, changes one text, and lays out again
- **THEN** the second layout measures only the changed text's characters

#### Scenario: A text keeping its size calls no policy
- **WHEN** a Rust test lays out a column of 100 texts, measured by a test support policy that counts its calls, changes one text to another of the same width, and lays out again
- **THEN** the second layout calls the column's policy zero times, and a change to a wider text calls it once

### Requirement: The Rest of a Clean Chain Reuses Its Measurement
When a node is measured again with no change to its properties, modifier chain, measure policy or descendants, and one of its layout modifiers measures the rest of its chain under the constraints it gave it last time, the rest MUST reuse its last size, without running the layout modifiers after it or measuring the node's content.

#### Scenario: A resized node reuses the rest after a size
- **WHEN** a headless app of 400 × 300 composes `Column { Layout(content = { }, modifier = Modifier.size(20.dp).padding(2.dp)) { measurables, constraints -> println("measured ${constraints.minWidth}x${constraints.minHeight}"); layout(constraints.minWidth, constraints.minHeight) { } } }` and its script is `resize 300 200` then `dump`
- **THEN** stdout is the lines `measured 16x16`, once, `window 300x200`, `  column #1 0,0 20x20` and `    layout #2 0,0 20x20 size(20x20) padding(2)`

### Requirement: The Layout Primitive
`/prism/compose/ui` MUST declare `Layout(content: compose () -> Unit, modifier: Modifier = Modifier, measurePolicy: &MeasureScope.(&List<Measurable>, Constraints) -> MeasureResult)`. A call MUST make one node of kind `layout`, whose children are those `content` composes, and whose content is measured by calling `measurePolicy` with the node's children as measurables, in order, and the constraints left by its modifier chain.

#### Scenario: A custom layout places its children diagonally
- **WHEN** a headless app of 400 × 300 composes `Diagonal { Text("a"); Text("bb") }`, where `compose fun Diagonal(content: compose () -> Unit) { Layout(content = content) { measurables, constraints -> val placeables = measurables.map { it.measure(constraints) }; var width = 0; var height = 0; for (p in placeables) { width += p.width; height += p.height }; layout(width, height) { var x = 0; var y = 0; for (p in placeables) { p.place(x, y); x += p.width; y += p.height } } } }`, runs under `--check-allocations`, and its script is `dump`
- **THEN** stdout is the lines `window 400x300`, `  layout #1 0,0 24x40`, `    text #2 0,0 8x20 "a"` and `    text #3 8,20 16x20 "bb"`, and the exit status is 0

#### Scenario: A grid of two columns
- **WHEN** a headless app of 400 × 300 composes `Grid(columns = 2) { Text("a"); Text("b"); Text("c") }`, where `Grid`'s policy measures each child with `Constraints(0, constraints.maxWidth / columns, 0, constraints.maxHeight)`, places child `i` at column `i % columns` of that width and below the rows before it, and takes the maximum width and the rows' total height, and its script is `dump`
- **THEN** stdout is the lines `window 400x300`, `  layout #1 0,0 400x40`, `    text #2 0,0 8x20 "a"`, `    text #3 200,0 8x20 "b"` and `    text #4 0,20 8x20 "c"`

### Requirement: Constraints
`Constraints` MUST be a `Copy` struct of `minWidth`, `maxWidth`, `minHeight` and `maxHeight`, all `Int` logical pixels, with the companion value `Constraints.Infinity`, `Int`'s maximum, as the unbounded maximum. It MUST offer Compose's `fixed`, `fixedWidth`, `fixedHeight`, `hasBoundedWidth`, `hasBoundedHeight`, `hasFixedWidth`, `hasFixedHeight`, `isZero`, `constrainWidth`, `constrainHeight`, `constrain`, `offset` and `copy`.

#### Scenario: Building and using constraints
- **WHEN** a file importing `/prism/compose/ui` and `/prism/core` runs `fun main() { val c = Constraints.fixed(10, 20); println(c.constrainWidth(30)); println(c.hasFixedHeight); val loose = Constraints(0, Constraints.Infinity, 5, 50); println(loose.hasBoundedWidth); println(loose.constrainHeight(2)); println(loose.offset(vertical = -10).minHeight); println(loose.copy(maxHeight = 40).maxHeight) }` with `--check-allocations`
- **THEN** stdout is `10`, `true`, `false`, `5`, `0` and `40`, one per line

### Requirement: Measuring a Child
`Measurable.measure(constraints)` MUST measure the child under `constraints` and return a `Placeable` of its size. It MUST be called only by the measure policy of the child's parent while that policy runs, at most once per child in one call of the policy, and with constraints whose minimums are at least 0 and at most their maximums. A child keeps its last measurement when it and its constraints did not change.

#### Scenario: Measuring a child twice
- **WHEN** a headless app composes `Layout(content = { Text("a") }) { measurables, constraints -> val a = measurables[0].measure(constraints); val b = measurables[0].measure(constraints); layout(a.width, b.height) { } }`
- **THEN** stderr is exactly `panic: ui misuse: a measurable was measured twice in one measurement` and a newline, and the exit status is 101

#### Scenario: Invalid constraints
- **WHEN** a headless app composes `Layout(content = { Text("a") }) { measurables, constraints -> val a = measurables[0].measure(Constraints(10, 5, 0, 0)); layout(a.width, a.height) { } }`
- **THEN** stderr is exactly `panic: ui misuse: invalid constraints: a minimum is negative or above its maximum` and a newline, and the exit status is 101

### Requirement: Placing Children
`MeasureScope.layout(width, height, placementBlock)` MUST give the node's content that size, clamped into the content's constraints, run `placementBlock` at once, and return the `MeasureResult` a policy returns. In the block, `Placeable.place(x, y)` and `placeRelative(x, y)` MUST place a child measured in the same call at `(x, y)` from the content's top-left corner. Outside a placement block, `place` MUST be rejected with `E4034`.

#### Scenario: A flow row wraps its children
- **WHEN** a headless app of 400 × 300 composes `Box(modifier = Modifier.width(40.dp)) { FlowRow { Text("aa"); Text("bb"); Text("cc") } }`, where `FlowRow`'s policy measures each child with `constraints.copy(minWidth = 0, minHeight = 0)`, starts a new line when a child would pass `constraints.maxWidth`, and lays itself out as wide as its widest line and as high as its lines, and its script is `dump`
- **THEN** stdout is the lines `window 400x300`, `  box #1 0,0 40x40 width(40)`, `    layout #2 0,0 32x40`, `      text #3 0,0 16x20 "aa"`, `      text #4 16,0 16x20 "bb"` and `      text #5 0,20 16x20 "cc"`

#### Scenario: Placing outside a placement block
- **WHEN** `compose fun Screen() { Layout(content = { Text("a") }) { measurables, constraints -> val a = measurables[0].measure(constraints); a.place(0, 0); layout(a.width, a.height) { } } }` is checked
- **THEN** the type checker emits `E4034` at `place`, saying that it needs a `PlacementScope` and that the innermost receiver is a `MeasureScope`

### Requirement: Layout Sizes and Positions Are Bounded
A node's size MUST be at most 2,147,483,647 logical pixels on each axis, and a child MUST be placed at most that far from its parent's content's top-left corner on each axis. Larger values that a program asks for, through a modifier's size or padding, constraints without a bound or a measure policy's `layout` or `place`, MUST be clamped to that range, and never end the program.

#### Scenario: A child placed out of range
- **WHEN** a headless app of 400 × 300 composes `Column(modifier = Modifier.padding(10.dp)) { Layout(content = { Text("far"); Text("near") }) { measurables, constraints -> val far = measurables[0].measure(constraints); val near = measurables[1].measure(constraints); layout(near.width, near.height) { far.place(Constraints.Infinity, -9223372036854775807 - 1); near.place(0, 0) } } }` under `--check-allocations`, and its script is `dump`
- **THEN** the dump holds `text #3 2147483657,-2147483637 24x20 "far"` and `text #4 10,10 32x20 "near"`, and the exit status is 0

#### Scenario: A layout under unbounded constraints
- **WHEN** a headless app of 400 × 300 composes a `Layout` that measures its child, `Box(modifier = Modifier.padding(5.dp).background(Color.Red)) { Layout(content = { }) { measurables, constraints -> layout(constraints.maxWidth, constraints.maxHeight) { } } }`, under `Constraints(0, Constraints.Infinity, 0, Constraints.Infinity)`, and its script is `dump` and `dump draw`
- **THEN** the dump holds `box #2 0,0 2147483647x2147483647 padding(5) background(#FFFF0000)` and `layout #3 5,5 2147483647x2147483647`, and the exit status is 0

#### Scenario: A padding out of range
- **WHEN** a headless app of 400 × 300 composes `Column(modifier = Modifier.padding(start = 9223372036854775807.dp).padding(start = 9223372036854775807.dp).size(9223372036854775807.dp)) { Text("a") }` and its script is `dump`
- **THEN** the dump holds `column #1 0,0 400x300 padding(2147483647,0,0,0) padding(2147483647,0,0,0) size(2147483647x2147483647)` and `text #2 4294967294,0 0x20 "a"`, and the exit status is 0

### Requirement: Children a Policy Does Not Place
A child that its parent's policy did not place in its last measurement, and that child's subtree, MUST NOT be drawn, hit by presses or found by script targets. The children of a text or text field, which only a raw node group of `/prism/composer` can give it, MUST be unplaced too. `dump` MUST print an unplaced node with `unplaced` after its other properties and before its modifier elements.

#### Scenario: An unplaced text
- **WHEN** a headless app of 400 × 300 composes `Layout(content = { Text("shown"); Text("hidden") }) { measurables, constraints -> val first = measurables[0].measure(constraints); layout(first.width, first.height) { first.place(0, 0) } }` and its script is `dump`, `dump draw` and `click "hidden"`
- **THEN** stdout is the lines `window 400x300`, `  layout #1 0,0 40x20`, `    text #2 0,0 40x20 "shown"`, `    text #3 0,0 0x0 "hidden" unplaced`, `clear 400x300 #FFFFFFFF` and `text 0,0 size 16 #FF000000 "shown"`, stderr is exactly `panic: event script line 3: no node shows the text "hidden"` and a newline, and the exit status is 101

### Requirement: Measure Policies Are Kept by Their Nodes
A node MUST name its measure policy by its handle, as it names its handlers. On each pass, a node given the policy it names MUST keep its measurement; given another, it MUST be measured again at the next layout. A policy MUST be called through its code's function-table slot.

#### Scenario: A changed policy lays its node out again
- **WHEN** a headless app of 400 × 300 composes `Column { Spaced(gap.value) { Text("a"); Text("b") }; Button(onClick = { gap.value = 10 }) { Text("wider") } }`, with `val gap = remember { mutableStateOf(0) }` and `compose fun Spaced(gap: Int, content: compose () -> Unit)` a `Layout` that stacks its children with `gap` pixels after each, runs under `--check-allocations`, and its script is `dump`, `click "wider"` and `dump`
- **THEN** the first dump holds `layout #2 0,0 8x40` and `text #4 0,20 8x20 "b"`, the second holds `layout #2 0,0 8x60` and `text #4 0,30 8x20 "b"`, and the exit status is 0

### Requirement: A Layout Node Needs a Measure Policy
A node of kind `column`, `row`, `box`, `spacer` or `layout` that is measured without a measure policy, which only a raw node group of `/prism/composer` can make, MUST end the program with `ui misuse: a layout node has no measure policy`.

#### Scenario: A raw column without a policy
- **WHEN** a headless app composes `compose fun Raw() { val k = currentComposer(); startNodeGroup(k, 125, 1); endGroup(k) }` and its script is `dump`
- **THEN** stderr is exactly `panic: ui misuse: a layout node has no measure policy` and a newline, and the exit status is 101

### Requirement: Measure Policies Run as Program Code
A measure policy MUST run during layout, outside any pass, as a handler of the app's composition: states it creates belong to whatever holds them, and a runtime error in it ends the program with its location. A state it writes MUST invalidate its readers, which the frame loop recomposes and lays out again before the next event, for at most eight layouts in a row. A policy's reads of states MUST NOT make its node measure again when those states change.

#### Scenario: A policy writes a state
- **WHEN** a headless app of 400 × 300 composes `Column { Text("width ${width.value}"); Layout(content = { Text("abc") }) { measurables, constraints -> val a = measurables[0].measure(constraints); width.value = a.width; layout(a.width, a.height) { a.place(0, 0) } } }`, with `val width = remember { mutableStateOf(0) }`, under `--check-allocations`, and its script is `dump`
- **THEN** the dump holds `text #2 0,0 64x20 "width 24"`, and the exit status is 0

#### Scenario: A policy that writes on every layout
- **WHEN** a headless app of 400 × 300 composes `Column { Layout(content = { Spacer(modifier = Modifier.width(count.value.dp)) }) { measurables, constraints -> count.value = count.value + 1; ... }; Text("count ${count.value}") }`, with `val count = remember { mutableStateOf(1) }`, and its script is `dump`
- **THEN** the dump holds `spacer #3 0,0 8x0 width(8)` and `text #4 0,0 56x20 "count 8"`: eight layouts ran before the event, and the exit status is 0

#### Scenario: A policy divides by zero
- **WHEN** a headless app of 400 × 300 composes `Layout(content = { }) { measurables, constraints -> val zero = constraints.minWidth; layout(constraints.maxWidth / zero, 0) { } }` and no script
- **THEN** stderr starts with `panic: division by zero` and names the division's location in `main.prism`, and the exit status is 101

### Requirement: Measure Policy Misuse
Calling `measure` or `layout` outside the measurement of the node they name, calling `layout` twice in one measurement, and placing a child outside its parent's placement block or before measuring it MUST end the program with `ui misuse: a measurable was measured outside its parent's measure policy`, `ui misuse: layout was called outside its node's measurement`, `ui misuse: layout was called twice in one measurement` and `ui misuse: a placeable was placed outside its parent's placement`.

#### Scenario: Measuring with no layout running
- **WHEN** a Rust test of `prism-ui` calls the measure entry point with the handle of a child of a laid-out node during a handler of a running app
- **THEN** the runtime error `ui misuse: a measurable was measured outside its parent's measure policy` ends the test's child process with status 101

#### Scenario: Calling layout twice
- **WHEN** a headless app composes `Layout(content = { }) { measurables, constraints -> layout(0, 0) { }; layout(1, 1) { } }`
- **THEN** stderr is exactly `panic: ui misuse: layout was called twice in one measurement` and a newline, and the exit status is 101

### Requirement: A Measure Policy Calls layout
A measure policy that returns without having called `layout` in its measurement MUST end the program with `ui misuse: a measure policy returned without calling layout`.

#### Scenario: A policy that never calls layout
- **WHEN** a Rust test of `prism-ui` lays out an app whose node's Rust policy measures its child and returns without calling the placement entry points
- **THEN** the runtime error `ui misuse: a measure policy returned without calling layout` ends the test's child process with status 101

### Requirement: Columns, Rows, Boxes and Spacers Are Layouts
`Column`, `Row`, `Box` and `Spacer` MUST be Prism code of `/prism/compose/layout` over the measure policy protocol, with their arrangements, alignments and weights computed in Prism. Their nodes MUST keep the kinds `column`, `row`, `box` and `spacer`, and the layouts they compute MUST be those that this specification states for them.

#### Scenario: The counter screen through Prism layouts
- **WHEN** the counter screen runs headless in a window of 400 × 300 with the script `dump`
- **THEN** stdout is exactly the lines `window 400x300`, `  column #1 0,0 96x100 arrangement spacedBy(8) padding(16)`, `    text #2 16,16 64x20 "Count: 0"`, `    box #3 16,44 58x40 contentColor #FFFFFFFF background(#FF6750A4 RoundedCorner(50%)) clickable(Button)`, `      row #4 16,44 58x40 arrangement Center alignment CenterVertically defaultMinSize(58x40) padding(24,8,24,8)` and `        text #5 41,54 8x20 "+"`

### Requirement: Layout Allocates Nothing
Once its buffers have grown, a layout MUST allocate nothing in the toolkit, including the calls of the containers' measure policies and the measurables lent to them.

#### Scenario: Resizing an app allocates nothing
- **WHEN** `crates/prism-ui/tests/allocations.rs` drives an app of a column of rows, boxes and texts, measured by the test support's policies, through 100 resizes alternating between two window sizes, each followed by a layout of the whole tree and a display list build
- **THEN** no allocation happens after the first iteration

### Requirement: Layout Modifiers Are Measurement Steps
Each layout element of a chain (`padding`, `width`, `height`, `size`, `defaultMinSize`, `fillMax*`, `offset` and `layout`) MUST be a step written in Prism, as Compose's layout modifier nodes are: it measures the rest of the chain, the elements after it and then the node's content, once, under constraints it chooses, and places it. Other elements MUST pass the constraints on unchanged and record the bounds of the rest at their position.

#### Scenario: Layout modifiers inside a custom layout
- **WHEN** a headless app of 400 × 300 composes `Diagonal { Text("a", modifier = Modifier.padding(4.dp)); Text("b", modifier = Modifier.size(10.dp).padding(2.dp)) }`, with `Diagonal` as in "A custom layout places its children diagonally", and its script is `dump`
- **THEN** stdout is the lines `window 400x300`, `  layout #1 0,0 26x38`, `    text #2 0,0 16x28 "a" padding(4)` and `    text #3 16,28 10x10 "b" size(10x10) padding(2)`

### Requirement: The Layout Modifier
`/prism/compose/ui` MUST declare `Modifier.layout(measure: &MeasureScope.(Measurable, Constraints) -> MeasureResult)`, which appends an element whose step is `measure`. The node MUST name the step function through a registration, as it names a handler. Two such elements MUST be equal when they name the same registration, which a step closure rebuilt equal at the same position keeps. `dump` MUST print the element as `layout`.

#### Scenario: A layout modifier moves its content
- **WHEN** a headless app of 400 × 300 composes `Text("a", modifier = Modifier.layout { measurable, constraints -> val p = measurable.measure(constraints); layout(p.width + 10, p.height) { p.place(10, 0) } }.background(Color.Red))` and its script is `dump` then `dump draw`
- **THEN** stdout is the lines `window 400x300`, `  text #1 0,0 18x20 "a" layout background(#FFFF0000)`, `clear 400x300 #FFFFFFFF`, `rect 10,0 8x20 #FFFF0000` and `text 10,0 size 16 #FF000000 "a"`

#### Scenario: A card with an equal layout modifier is skipped
- **WHEN** `compose fun Card(modifier: Modifier) { println("card"); Box(modifier = modifier) { } }` is called as `Card(modifier = Modifier.layout { measurable, constraints -> val p = measurable.measure(constraints); layout(p.width, p.height) { p.place(0, 0) } })` in a column beside `Text("${c.value}")` and a `Button` incrementing `c`, and the headless script is `click "+"`
- **THEN** stdout is `card` once: the recomposition after the click skips `Card`

### Requirement: A Layout Modifier Places Its Content
A layout modifier's step that returns without placing the rest of its chain MUST end the program with `ui misuse: a layout modifier did not place its content`.

#### Scenario: A layout modifier that hides its content
- **WHEN** a headless app composes `Text("a", modifier = Modifier.layout { measurable, constraints -> val p = measurable.measure(constraints); layout(p.width, p.height) { } })`
- **THEN** stderr is exactly `panic: ui misuse: a layout modifier did not place its content` and a newline, and the exit status is 101

### Requirement: Layout Modifier Steps Allocate Nothing
Once its buffers have grown, a layout MUST allocate nothing in the toolkit for the steps of `padding`, `width`, `height`, `size`, `defaultMinSize`, `fillMax*` and `offset`, including the elements passed to their steps.

#### Scenario: Resizing padded rows allocates nothing
- **WHEN** `crates/prism-ui/tests/allocations.rs` drives an app of a column of rows whose nodes carry paddings, sizes, minimum sizes and fills, measured by the test support's policies and steps, through 100 resizes alternating between two window sizes, each followed by a layout and a display list build
- **THEN** no allocation happens after the first iteration

### Requirement: Nodes Follow Their Composables
Each node call of a toolkit composable MUST own one node, created the first time its group is composed and reused while its group is matched. Its properties MUST be updated in place on later passes, and it MUST be removed when its group is removed. Nodes MUST be numbered from 1 per app in creation order, never reusing a number.

#### Scenario: Recomposition updates the node in place
- **WHEN** the counter screen runs headless with the script `click "+"` then `dump`
- **THEN** the dump holds `text #2 16,16 64x20 "Count: 1"`: the same node shows the new text

#### Scenario: A removed text is recreated as a new node
- **WHEN** `compose fun Toggle() { val on = remember { mutableStateOf(true) }; Column { if (on.value) { Text("shown") }; Button(onClick = { on.value = !on.value }) { Text("toggle") } } }` runs headless with the script `click "toggle"`, `dump`, `click "toggle"` and `dump`
- **THEN** the first dump holds no `shown` node and `box #3 0,0 96x40`, and the second holds `text #6 0,0 40x20 "shown"` and `box #3 0,20 96x40`

#### Scenario: Keyed items move their nodes
- **WHEN** `compose fun Items() { val reversed = remember { mutableStateOf(false) }; Column { val ids = if (reversed.value) listOf(3, 2, 1) else listOf(1, 2, 3); for (id in ids) { key(id) { Text("item $id") } }; Button(onClick = { reversed.value = true }) { Text("reverse") } } }` runs headless with the script `click "reverse"` then `dump`
- **THEN** the dump lists `text #4 0,0 48x20 "item 3"`, `text #3 0,20 48x20 "item 2"` and `text #2 0,40 48x20 "item 1"`, in this order

### Requirement: Nodes Own Their Values
A node MUST own the strings it is given, each dropped when it is replaced and the rest when the node is released. The handlers a node names belong to the groups that made them.

#### Scenario: Replaced handlers are freed
- **WHEN** `compose fun Greeter() { val c = remember { mutableStateOf(0) }; val label = "clicked ${c.value}"; Button(onClick = { println(label); c.value += 1 }) { Text("greet") } }` runs headless under `--check-allocations` with the script `click "greet"` twice
- **THEN** stdout is `clicked 0` and `clicked 1`, one per line, and the exit status is 0: every replaced handler's string was freed

### Requirement: Pointer Clicks
A press MUST hit-test the laid-out tree topmost first, in reverse drawing order, for a `clickable` or `toggleable` element, in the bounds at its position, or a text field. A release that hits the same target MUST perform its click: call a `clickable`'s `onClick`, call a `toggleable`'s `onValueChange` with the opposite of its value, or focus a text field. A press that hits no text field MUST clear the focus.

#### Scenario: Click increments a counter
- **WHEN** the counter screen runs headless with the script `click "+"`, `click "+"` and `dump`
- **THEN** the dump holds a text node reading `Count: 2`, and the run passes the allocation check

#### Scenario: Releasing elsewhere does not click
- **WHEN** the counter screen runs headless with the script `press "+"`, `release 300 200` and `dump`
- **THEN** the dump holds `text #2 16,16 64x20 "Count: 0"`

#### Scenario: The topmost button is clicked
- **WHEN** a headless app composes `Box { Button(onClick = { println("under") }) { Text("under") }; Button(onClick = { println("over") }) { Text("over") } }` and its script is `click 10 20`
- **THEN** stdout is `over` and a newline

### Requirement: Disabled Targets Absorb Input
A `clickable` or `toggleable` element with `enabled = false`, or a text field with `enabled = false`, MUST be hit by presses as an enabled one is, and MUST call no handler and take no focus.

#### Scenario: A disabled button
- **WHEN** a headless app composes `Button(onClick = { println("clicked") }, enabled = false) { Text("Go") }` and its script is `click "Go"` then `dump`
- **THEN** stdout holds no `clicked`, and the dump holds `box #1 0,0 64x40 contentColor #611D1B20 background(#1F1D1B20 RoundedCorner(50%)) clickable(Button disabled)`

### Requirement: Keyboard Input Goes to the Focused Text Field
A typed character MUST make the focused, enabled text field call `onValueChange` with its value followed by that character. Backspace MUST call it with the value without its last character, and do nothing when the value is empty. Enter MUST be consumed with no effect.

#### Scenario: Backspace on an empty field
- **WHEN** the typing app, with `onValueChange = { println(it) }`, runs the script `click 100 18`, `key backspace`, `key enter` and `dump`
- **THEN** stdout is the dump alone, which shows `textfield #2 0,0 200x36 focused defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)`

### Requirement: Each Event Sees the Previous Event's Result
Events MUST be dispatched one at a time, outside composition. After each event, the frame loop MUST recompose every invalid scope and lay out again before it dispatches the next event.

#### Scenario: Two typed characters both arrive
- **WHEN** the typing app's script is `click 100 18`, `type "ab"` and `dump`
- **THEN** the dump shows the text field reading `ab`: the second character is appended to the value that the first one's recomposition passed

### Requirement: Handlers Run Outside Composition
Handlers MUST run as handlers of the app's composition, outside any pass, so they may write states and create them; a state a handler creates belongs to whatever holds its state object.

#### Scenario: A handler creates and writes a state
- **WHEN** a headless app composes `Button(onClick = { val s = mutableStateOf(41); s.value += 1; println(s.value) }) { Text("go") }` under `--check-allocations`, and its script is `click "go"`
- **THEN** stdout is `42` and a newline, and the exit status is 0: the state, dropped with the handler's local, drops its value and releases its observation record at once

### Requirement: Idle Apps Do No Work
When no scope is invalid, no layout is dirty and no event arrives, the frame loop MUST run no pass, no layout and no display list build.

#### Scenario: Frames without changes compose nothing
- **WHEN** `compose fun Screen() { println("compose"); Text("idle") }` runs headless with the script `frame`, `frame` and `dump`
- **THEN** stdout is `compose` once, followed by the dump

### Requirement: The Display List
After layout, when anything drawn or laid out changed, the toolkit MUST build a display list in tree order, parents before children. It MUST hold a clear of the window, then for each node its drawing elements in chain order, each at the bounds of its position in the chain, and then its kind's own text runs and caret, one text run per line.

#### Scenario: A display list dump
- **WHEN** a headless app of 400 × 300 composes `Box(modifier = Modifier.border(1.dp, Color.Black)) { Text("ab") }` and its script is `dump draw`
- **THEN** stdout is the lines `clear 400x300 #FFFFFFFF`, `border 0,0 16x20 width 1 #FF000000` and `text 0,0 size 16 #FF000000 "ab"`

### Requirement: Headless Runs Follow an Event Script
A headless run MUST read its event script's commands in order and end the app after the last one: `click`, `press` and `release` at a text target, at a kind target ("Script Targets by Kind") or at `<x> <y>`, `type "<text>"`, `key backspace`, `key enter`, `resize <width> <height>`, `frame`, `pause <milliseconds>`, `dump`, `dump tree`, `dump draw` and `dump recompositions`, and, under `--watch`, `edit <target> <replacement>` and `wait reload`. Blank lines and `#` comments MUST be ignored.

#### Scenario: Scripted counter session
- **WHEN** the counter program runs headless with the script `# two clicks`, `click "+"`, `click "+"` and `dump`
- **THEN** stdout holds a tree whose text node reads `Count: 2`, and the run passes the allocation check

#### Scenario: Resizing the window
- **WHEN** a headless app composes `Box(modifier = Modifier.fillMaxSize()) { }` and its script is `resize 200 100` then `dump`
- **THEN** stdout is the lines `window 200x100` and `  box #1 0,0 200x100 fillMaxSize`

### Requirement: Script Targets Are Found by Their Text
A target `"<text>" [<n>]` MUST name the n-th node, 1 by default and in tree order, whose text, or text field value, is exactly the string. The command MUST act at the centre of that node's content, where its steps placed it, rounded down, hit-testing from there. A target that matches no node MUST end the program with `event script line <n>: no node shows the text "<text>"`.

#### Scenario: A missing target
- **WHEN** the counter program runs headless with the script `click "Minus"`
- **THEN** stderr is exactly `panic: event script line 1: no node shows the text "Minus"` and a newline, and the exit status is 101

#### Scenario: Typing without a focused field
- **WHEN** the counter program runs headless with the script `type "x"`
- **THEN** stderr is exactly `panic: event script line 1: no text field is focused` and a newline, and the exit status is 101

#### Scenario: A text target follows an offset
- **WHEN** a headless app of 400 × 300 composes `Text("go", modifier = Modifier.offset(x = 100.dp).clickable { println("go") })` and its script is `click "go"`
- **THEN** stdout is `go` and a newline

### Requirement: Script Targets by Kind
Wherever an event script accepts a text target, it MUST also accept `<kind> [<n>]`: the n-th node, 1 by default and in tree order, of kind `column`, `row`, `box`, `text`, `spacer`, `textfield` or `layout`, or whose `clickable` or `toggleable` element has the role `button` or `checkbox`. The command MUST act, rounded down and hit-testing from there, at the centre of that node's content, where its steps placed it, or for a role, of that element's bounds.

#### Scenario: Clicking the second checkbox
- **WHEN** a headless app of 400 × 300 composes `compose fun Two() { val a = remember { mutableStateOf(false) }; val b = remember { mutableStateOf(false) }; Column { Checkbox(checked = a.value, onCheckedChange = { a.value = it }); Checkbox(checked = b.value, onCheckedChange = { b.value = it }) } }`, and its script is `click checkbox 2` then `dump`
- **THEN** stdout is the lines `window 400x300`, `  column #1 0,0 20x40`, `    box #2 0,0 20x20 toggleable(Checkbox off) size(20x20) border(2 #FF49454F RoundedCorner(2))` and `    box #3 0,20 20x20 toggleable(Checkbox on) size(20x20) background(#FF6750A4 RoundedCorner(2)) border(2 #FF6750A4 RoundedCorner(2))`

#### Scenario: Focusing a field by its kind
- **WHEN** the typing app of `ui`'s "Typing into a text field" runs headless with the script `click textfield`, `type "ab"` and `dump`
- **THEN** the dump holds `textfield #2 0,0 200x36 "ab" focused defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)`

#### Scenario: Clicking inside a custom layout by its kind
- **WHEN** a headless app of 400 × 300 composes `Diagonal { Button(onClick = { println("hit") }) { Text("go") } }`, with `Diagonal` as in "A custom layout places its children diagonally", and its script is `click layout`
- **THEN** stdout is `hit` and a newline

### Requirement: Kind Target Errors
Another word in a target's place MUST be reported before the program runs as `Error: <script>:<line>: unknown target '<word>'`, with status 1. A kind target that matches fewer than `n` nodes MUST end the program with `event script line <line>: the tree has no <kind> <n>`.

#### Scenario: A missing kind target
- **WHEN** the counter screen runs headless with the script `click checkbox`
- **THEN** stderr is exactly `panic: event script line 1: the tree has no checkbox 1` and a newline, and the exit status is 101

#### Scenario: An unknown target word
- **WHEN** `prism run --headless --events events main.prism` runs an app and `events` holds `click slider` on its first line
- **THEN** stderr is exactly `Error: events:1: unknown target 'slider'` and a newline, nothing runs, and the exit status is 1

### Requirement: Dumping the Laid-Out Tree
`dump` MUST print `window <width>x<height>`, then one line per node in tree order, indented by two spaces per depth: `<kind> #<number> <x>,<y> <width>x<height>` in absolute bounds, the kind one of `column`, `row`, `box`, `text`, `spacer`, `textfield` and `layout`. Its non-default properties MUST follow, in the order text, `color`, `fontSize`, `contentColor`, `disabled`, `focused`, `arrangement`, `alignment` and `unplaced`, then its modifier elements in chain order, arguments in parentheses.

#### Scenario: A dump of the counter screen
- **WHEN** the counter screen runs headless in a window of 400 × 300 with the script `dump`
- **THEN** stdout is exactly the lines `window 400x300`, `  column #1 0,0 96x100 arrangement spacedBy(8) padding(16)`, `    text #2 16,16 64x20 "Count: 0"`, `    box #3 16,44 58x40 contentColor #FFFFFFFF background(#FF6750A4 RoundedCorner(50%)) clickable(Button)`, `      row #4 16,44 58x40 arrangement Center alignment CenterVertically defaultMinSize(58x40) padding(24,8,24,8)` and `        text #5 41,54 8x20 "+"`

### Requirement: Dumping the Display List
`dump draw` MUST print the display list, one command per line: `clear <width>x<height> <color>`, `rect <x>,<y> <width>x<height> <color>`, `border <x>,<y> <width>x<height> width <n> <color>` and `text <x>,<y> size <n> <color> "<text>"`. Rectangles and borders with rounded corners MUST end with `radius <r>`, and colours MUST be written `#AARRGGBB`.

#### Scenario: A rounded border
- **WHEN** a headless app composes `Box(modifier = Modifier.border(2.dp, Color.Blue, CircleShape).size(40.dp)) { }` and its script is `dump draw`
- **THEN** stdout holds `border 0,0 40x40 width 2 #FF0000FF radius 20`

### Requirement: Dumps Are Program Output
Dumps MUST be written to stdout through the program's output buffer, in order with what the program prints.

#### Scenario: Prints and dumps interleave
- **WHEN** `compose fun Screen() { println("composed"); Text("x") }` runs headless with the script `dump`, after `main` printed `start` before calling `runApp`
- **THEN** stdout is `start`, `composed`, `window 800x600` and `  text #1 0,0 8x20 "x"`, in this order

### Requirement: UI Runtime Errors Have No Location
The UI runtime errors, `ui misuse: <detail>` and `event script line <n>: <detail>`, MUST end the program as every runtime error does, without a location line. The misuse details MUST include `stale node handle`, `unknown node kind <k>` and `node property set outside composition` for uses that only the toolkit's own code can make.

#### Scenario: A stale node handle
- **WHEN** a Rust test calls the text setter entry point with the handle of a released node during a pass of an app
- **THEN** the runtime error `ui misuse: stale node handle` ends the test's child process with status 101

### Requirement: Node Identity Survives Unrelated Edits
A node MUST be identified by its node group, which `Node` or `LeafNode` starts with Compose's constant node key under the calling toolkit composable's group, and which matches the old node group at the same position among its siblings. A node MUST keep its number, focus and layout cache while that group is matched, and a node group composed with another kind MUST get a new node.

#### Scenario: Inserting a button before a text keeps the text's node
- **WHEN** `compose fun Screen() { val more = remember { mutableStateOf(false) }; Column { if (more.value) { Button(onClick = { }) { Text("new") } }; Text("kept"); Button(onClick = { more.value = true }) { Text("more") } } }` runs headless with the script `click "more"` then `dump`
- **THEN** the dump shows `kept` as node `#2`, the node it was created as

#### Scenario: A node group composed with another kind gets a new node
- **WHEN** a composable of a headless app starts two node groups with the key 125 through `/prism/composer`, the first of kind text or text field and holding two `Text`s, the second of kind text field or text, each kind chosen by a state that a button flips, and the script is `dump`, `click "flip"`, `dump`, `click "flip"` and `dump`
- **THEN** each flip gives both node groups new nodes of their new kinds, the two texts keep their node numbers inside the new first node, where they are unplaced, and the program exits with status 0 under `--check-allocations`

### Requirement: Layout and Drawing Take Linear Time
A full layout and a display list build MUST take time linear in the nodes, their modifier elements and the characters of text measured, with one call of a measure policy per node it measures. A relayout MUST take time linear in the dirty nodes, their ancestors and those ancestors' children.

#### Scenario: Layout timing benchmark
- **WHEN** `crates/prism-ui/tests/ui_timing.rs` runs with `PRISM_ASSERT_TIMING=1` on trees of 1,000, 10,000 and 100,000 nodes
- **THEN** each tenfold increase multiplies the full layout and display list times by at most 15, and relaying out after one text change of the 10,000-node tree takes under a tenth of its full layout

### Requirement: Steady-State Frames Allocate Nothing
Once its buffers have grown, an iteration of the frame loop whose event handler, pass, layout and display list create nothing new MUST allocate nothing in the toolkit, including the registration of handlers equal to the previous pass's, whatever their environments, and the comparison of the elements naming them.

#### Scenario: Allocation-counting test
- **WHEN** `crates/prism-ui/tests/allocations.rs` drives an app with a counting allocator through 100 events whose handler writes nothing, each followed by a pass that registers a clickable handler capturing two `Copy` values, a layout and a display list build
- **THEN** no allocation happens after the first iteration

### Requirement: The Toolkit Adds Linear Compile Time
Checking and lowering calls of toolkit composables MUST take time linear in the calls and modifier chains.

#### Scenario: Compile timing of a large screen
- **WHEN** `compile_timing.rs` runs its `ui-calls` shape, one composable calling `n` toolkit composables with modifier chains inside a `Column`, with `PRISM_ASSERT_TIMING=1`
- **THEN** each doubling of `n` at most roughly doubles the front end and code generation times

### Requirement: The Frame Loop Applies Reloads Between Events
While `runApp` runs, a reload MUST be applied only at the top of an iteration of its frame loop: after the handlers of the previous event have returned and before the loop recomposes, never during a pass, a handler, layout or drawing. The pass that follows MUST recompose the scopes the reload invalidated.

#### Scenario: A reload waits for the running handler
- **WHEN** a Rust test of `prism-ui` requests a reload from inside a click handler of a running app
- **THEN** the handler finishes in its old code, the reload is applied before the next pass, and that pass runs the new code

### Requirement: A Pending Reload Wakes an Idle App
A reload that becomes pending while the app waits for events MUST wake the frame loop, which then applies it, recomposes and presents a frame without any input. When `runApp` returns, reloads MUST again be applied at the program's next call, a reload still pending included.

#### Scenario: Saving a file under a waiting headless app
- **WHEN** a headless counter app runs under `prism run --watch --headless --events` with the script `dump`, `wait reload` and `dump`, and a test saves `main.prism` on disk with the label `Clicks:` once the first dump is printed
- **THEN** stdout holds a second dump with a text node reading `Clicks: 0`

#### Scenario: A reload is presented without input
- **WHEN** a Rust test of `prism-desktop` runs an app against a window host without a window, the app shows its first frame and idles, and the test requests a reload whose code changes the app's text, sending the window nothing else
- **THEN** the next frame the host presents shows the new text: the reload's wake-up returns the frame loop to its top, which applies the reload and recomposes before the frame is built, and the frame follows without any input

### Requirement: Handlers Written by Reloaded Code Are Replaced Before the Next Event
A handler whose closure's captures did not change MUST run its new body at its next call. A handler whose captures changed MUST keep its old code until its node is given a new handler; the pass after the reload MUST give a new handler to every node whose handler an affected composable body writes, before the next event is dispatched.

#### Scenario: A handler whose captures changed
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"` three times, an edit that declares `val step = 2` in `Counter` and makes the handler `{ c.value += step }`, then `click "+"` and `dump`
- **THEN** the dump holds the text node reading `Count: 5`, and stderr notes that the handler's captures changed

#### Scenario: A handler body edit reaches the next click
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"`, an edit of the handler to `{ c.value += 10 }`, `click "+"` and `dump`
- **THEN** the dump holds the text node reading `Count: 11`

### Requirement: Layout and Drawing After a Reload
After the pass that follows a reload, the frame loop MUST lay out again every node measured by a measure policy or holding a `layout` modifier, as the reload may have changed the code they run, and build the display list only when that layout or the pass changed a node's bounds or what it draws. Matched nodes MUST keep their numbers and focus, and no frame MUST be presented when nothing visible changed.

#### Scenario: A focused field keeps its focus and text across a reload
- **WHEN** the typing app, run headless under `--watch`, gets the script `click 100 18`, `type "ab"`, an edit of `Text("Hello ${name.value}")` to `Text("Hi ${name.value}")`, then `type "c"` and `dump`
- **THEN** the dump holds `textfield #2 0,0 200x36 "abc" focused defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)` and `text #3 0,36 48x20 "Hi abc"`: both nodes kept their numbers, and the field its focus

#### Scenario: Editing a function a policy calls
- **WHEN** a headless app under `--watch` composes, in `app/main.prism`, `Spaced { Text("a"); Text("b") }`, where `Spaced` is a `Layout` that stacks its children with `gap()` pixels after each and `public fun gap(): Int = 0` is declared in `lib/gaps.prism`, and its script is `dump`, `edit lib/gaps.prism lib/gaps.prism.v2`, whose `gap()` returns 10, and `dump`
- **THEN** the first dump holds `text #3 0,20 8x20 "b"` and the second `layout #1 0,0 8x60` and `text #3 0,30 8x20 "b"`, although no composable body changed

#### Scenario: Editing a function a layout modifier calls
- **WHEN** a headless app under `--watch` composes, in `app/main.prism`, `Text("a", modifier = Modifier.layout { measurable, constraints -> val p = measurable.measure(constraints); layout(p.width + shift(), p.height) { p.place(shift(), 0) } })`, with `public fun shift(): Int = 0` declared in `lib/shifts.prism`, and its script is `dump`, `edit lib/shifts.prism lib/shifts.prism.v2`, whose `shift()` returns 10, and `dump`
- **THEN** the first dump holds `text #1 0,0 8x20 "a" layout` and the second `text #1 0,0 18x20 "a" layout`

### Requirement: A Reload With Errors Keeps the Running UI
When a reload does not compile, the app MUST keep running its previous code, its composition and its nodes unchanged, and keep handling events, while the session prints the diagnostics and `reload: not applied; the program keeps running its previous code` on stderr.

#### Scenario: A type error in a composable
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"`, an edit whose `Text` call passes an `Int`, `click "+"` and `dump`
- **THEN** stderr holds a type error and `reload: not applied; the program keeps running its previous code`, and the dump holds the text node reading `Count: 2`

### Requirement: A Runtime Error in Reloaded Code Ends the Program
A runtime error raised by reloaded code, during the pass after the reload or later, MUST end the program as every runtime error does. Under `--watch`, that stops the program and not the session.

#### Scenario: Reloaded code divides by zero
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"`, then an edit whose `Counter` body prints `10 / (c.value - 1)`, then `dump`
- **THEN** stderr holds `panic: division by zero` with its location and `watch: the program stopped with a runtime error; waiting for changes`, no dump is printed, and the session exits with status 101

### Requirement: Event Scripts Can Edit Files Under Watch
Under `prism run --watch`, the event script command `edit <target> <replacement>` MUST make the session read `<target>` as the content of `<replacement>`, both relative to the script's directory, as an edit script's `edit` does. Consecutive `edit` commands MUST form one reload, applied before the next command runs. Without `--watch`, `edit` MUST be a script error with status 1.

#### Scenario: Edit without watch
- **WHEN** `prism run --headless --events events main.prism` runs a script whose first line is `edit main.prism main.prism.v2`
- **THEN** stderr is `Error: events:1: the edit command needs --watch` and a newline, nothing runs, and the exit status is 1

#### Scenario: Two edits form one reload
- **WHEN** a headless app run under `--watch` gets the script `edit lib/labels.prism lib/labels.prism.v2`, `edit app/main.prism app/main.prism.v2` and `dump`
- **THEN** stderr holds one line `reload: applied lib/labels.prism, app/main.prism`

### Requirement: Event Scripts Can Wait for a Reload
Under `prism run --watch`, the event script command `wait reload` MUST write out what the program printed so far and block the frame loop until a reload from the session's file watcher is pending, which the loop applies before the next command. When none is applied within 10 seconds, it MUST end the program with `event script line <n>: no reload arrived within 10 seconds`. Without `--watch`, it MUST be a script error with status 1.

#### Scenario: Waiting for a reload that never comes
- **WHEN** a Rust test of `prism-ui` runs a headless app whose script is `wait reload`, with the wait shortened to 10 milliseconds and no reload requested
- **THEN** the runtime error `event script line 1: no reload arrived within 10 seconds` ends the test's child process with status 101

### Requirement: UI Reload Latency
On a release build, saving a one-line edit of a composable body of the counter app SHOULD reach the frame that shows it in a median under 50 ms, debounce included, measured from the write on disk to the display list of that frame. A benchmark MUST measure and report it. With `--watch`, `--timings` MUST print `timing: reload pass <ms> (<n> scopes)` after the pass of each reload.

#### Scenario: Timing a UI reload
- **WHEN** `prism run --watch --timings --headless --events events main.prism` runs the counter app with an `edit` command
- **THEN** stderr holds a `timing: reload` line and then a line starting with `timing: reload pass` that gives the pass's time in milliseconds and the number of scopes it recomposed

### Requirement: Frames Are Measured Between Presents
With frame statistics on, a frame MUST be the program thread's work from `runApp`'s start, or the end of the previous present, up to and including the next present: events and handlers, reloads, passes, layout, and the display list. Headless, the script's `frame` command MUST count as the present, and work after the last one MUST form a last frame when the app ends.

#### Scenario: Two clicks and one frame
- **WHEN** the counter screen runs headless with `--frame-stats` and the script `click "+"`, `click "+"` and `frame`
- **THEN** the report's first line starts with `frame stats: frames 1, events 4, passes 3, reloads 0, `: the first composition, two presses, two releases and their passes form one frame

### Requirement: Frame Time Is Busy Time
A frame's time MUST be the busy time of its frame-loop iterations, without the time spent waiting for events. Only presses, releases, characters, keys and resizes MUST count as input events. The script's `dump` commands MUST NOT count in any frame, neither their time nor their allocations, and an app that waits with nothing to do MUST have no frame.

#### Scenario: Dumps are not measured
- **WHEN** the same app runs with the script `frame`, `dump` and `dump`
- **THEN** the report's first line starts with `frame stats: frames 1, events 0, passes 1, `, as for the script `frame` alone

### Requirement: Frame Statistics Report
When a measured app returns from `runApp`, after its composition is dropped, it MUST print to stderr lines starting with `frame stats: `: first the counts of frames, input events, passes and reloads, and when the first frame was ready (its first composition and layout done) after `runApp` and after the run started; then, for `events`, `reload` (only after reloads), `recomposition`, `layout`, `display list` and `frame`, the median, 99th percentile and maximum per frame in milliseconds, or `none`.

#### Scenario: The lines of a report
- **WHEN** a test of `run_cli_tests.rs` runs the counter screen headless with `--frame-stats` and ten rounds of `click "+"` and `frame`
- **THEN** stderr holds, in this order, lines starting with `frame stats: frames 10, `, `frame stats: events median `, `frame stats: recomposition median `, `frame stats: layout median `, `frame stats: display list median `, `frame stats: frame median `, `frame stats: allocations per frame median ` and `frame stats: live allocations after each frame from `, and no `reload` line

### Requirement: The Report Counts Allocations per Frame
After its stage lines, the report MUST give the median and maximum number of allocations of the program thread per frame and how many frames allocated nothing, and then the smallest and largest number of live allocations of the program thread after a frame.

#### Scenario: Allocations of a counter
- **WHEN** a test of `run_cli_tests.rs` runs the counter screen headless with `--frame-stats` and the script `frame`, `click "+"` and `frame`
- **THEN** the report's last two lines start with `frame stats: allocations per frame median ` and `frame stats: live allocations after each frame from `

### Requirement: Measuring Frames Costs Nothing When Off
Without frame statistics, the frame loop MUST do no timing and the `prism` binary MUST count no allocation. With them, measuring MUST allocate nothing after `runApp` has started, so that the allocations a report shows are the app's own.

#### Scenario: The statistics allocate nothing
- **WHEN** a Rust test of `prism-ui` drives an app with a counting allocator through 100 frames with frame statistics on, whose handlers write nothing
- **THEN** no allocation happens after the first frame, as with frame statistics off

### Requirement: A Removed Item's Handlers Never Reach Its Freed State
When a pass removes the groups of an item whose handlers captured the item's states, their nodes and the handlers those groups own MUST be released before the item's states are freed, so no event reaches a handler of a freed state.

#### Scenario: Removing an item with its own state
- **WHEN** the app of "A row's checkbox writes its item's own state" with its items in `remember { mutableStateListOf(...) }` iterated by `for (item in items)`, also composes `Button(onClick = { items.removeAt(0) }) { Text("remove first") }` below its rows, runs under `--check-allocations`, and its script is `click checkbox 1`, `click "remove first"`, `click checkbox 1` and `dump`
- **THEN** stderr is empty, the exit status is 0, and the dump shows one row, `b`, with its checkbox checked

### Requirement: Dumping Recompositions
An event script's `dump recompositions` MUST print `recompositions`, then one line per composable function of the program's own files, not of the bundled library, whose body ran or was skipped since the run started or the previous `dump recompositions`: two spaces, its declaration path as `prism dump-mir` names its body, ` ran <n> skipped <m>`, sorted by path. Composable lambdas MUST NOT be counted. Without this command in the script, nothing MUST be counted.

#### Scenario: Counting a click's recompositions
- **WHEN** a headless app composes `compose fun Badge(n: Int) { Text("$n") }` and `compose fun Screen() { val c = remember { mutableStateOf(0) }; Column { Text("${c.value}"); Badge(1); Button(onClick = { c.value += 1 }) { Text("+") } } }` through `runApp { Screen() }`, and its script is `dump recompositions`, `click "+"` and `dump recompositions`
- **THEN** stdout is the lines `recompositions`, `  main::Badge ran 1 skipped 0`, `  main::Screen ran 1 skipped 0`, `recompositions`, `  main::Badge ran 0 skipped 1` and `  main::Screen ran 1 skipped 0`

#### Scenario: A misspelled dump kind
- **WHEN** `prism run --headless --events script main.prism` runs an app whose `script` holds `dump recomposition`
- **THEN** stderr is `Error: script:1: expected 'tree', 'draw' or 'recompositions' after 'dump'`, the exit status is 1, and the program does not run

### Requirement: Pausing an Event Script
An event script's `pause <milliseconds>` MUST sleep the program thread for that many milliseconds before the next command. A pause MUST count as waiting: its time MUST be part of no frame.

#### Scenario: Paced clicks
- **WHEN** a test of `run_cli_tests.rs` runs the counter screen headless with `--frame-stats` and the script `click "+"`, `frame`, `pause 50`, `click "+"` and `frame`
- **THEN** the run takes at least 50 ms longer than the same script without the pause, the report's first line starts with `frame stats: frames 2, events 4, passes 3, `, and its frame maximum is under 50 ms

#### Scenario: A pause without a duration
- **WHEN** `prism run --headless --events script main.prism` runs an app whose `script` holds `pause`
- **THEN** stderr is `Error: script:1: expected a number of milliseconds after 'pause'`, the exit status is 1, and the program does not run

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

## Design Rationale

Decisions from `ui-toolkit` (planned on 2026-10-18 and revised on 2026-10-19 by user direction to follow Jetpack Compose's APIs and modules, implemented and reviewed on 2026-10-19, and logged in `docs/decisions-for-review.md`):

- **A `prism-ui` crate behind C entry points, with per-thread state** (D1, D2). The node arena and tree, the handler table, layout, the display list, input, the frame loop, the headless host and its scripts live in `prism-ui`, which depends only on `prism-runtime` and `prism-compose`, so headless programs and its tests build without a window crate (`desktop-window` adds one). Generated code reaches it through `UI_FUNCTIONS`, searched after the runtime's and the compose runtime's tables. Its state is a `thread_local!`, and nothing in it is borrowed while program code runs: handlers are copied out of their entries before they are called, released values are dropped after the state is let go, and handler equality copies both function values out before it runs their equality entry, which may compare handler ids again (found in review: such a re-entrant comparison aborted the process). Rejected: UI code in `prism-compose`, a locked global state, one crate with the window.
- **Toolkit composables are Prism code over two node intrinsics** (D3, D24). `/prism/compose/ui` declares, with `package` visibility, `Node(kind, update, content)`, `LeafNode(kind, update)`, `NodeId`, six node kinds and the `prism_ui_*` setters, so the toolkit modules of `prism.compose` share them and no program reaches them; `update` runs on every pass and each setter compares before it invalidates layout or drawing. Material components have no nodes of their own: a `Button` is a clickable `Surface` box holding a `Row`, a `Checkbox` a toggleable box, a `TextField` a framed `BasicTextField`, so dumps show the nodes Compose's tree would hold and a user component can do what `Button` does. Rejected: composables in Rust (no skipping or hot reload), a public node layer (a stopgap API that `Layout` and `Modifier.Node` should replace), a Rust kind per component.
- **Compose's names, parameter order, defaults and modules** (D5, D21, user direction). Each composable and modifier has Compose's signature minus the parameters left out, so Compose code ports by editing imports and `1f`; the deviations each have a reason: `&String` text, no overloading (one `padding` whose defaults read earlier parameters, `size(width, height = width)`, `RoundedCornerShape(size, percent)`), one `Alignment` and one `Arrangement` type for lack of nested types, no composition locals (`MaterialTheme` is a value and content colour is inherited at draw time), whole-pixel units, required `Box` content. One bundled module per Compose artifact (`ui`, `foundation`, `layout` for foundation-layout, `material3`), all in the package directory `prism/compose/` so `package` visibility shares the node layer; Compose's sub-packages fold into their artifact, since Prism imports modules, not declarations. Only `/prism/compose/runtime` was in the prelude; since `explicit-library` every module is imported, `Int.dp` and `Int.sp` included, and an unresolved toolkit name gets help naming its module. Rejected: one `/prism/ui` module, a module per Compose package, toolkit names in every file's scope.
- **`Modifier` is Compose's ordered chain in a `Copy` value** (D6, user direction, replacing `compose-architecture` D18). Up to 16 `ModifierElement`s in two blocks of eight, about 650 bytes, compared element by element, so `padding(8.dp).background(c)` and `background(c).padding(8.dp)` differ in layout, drawing and `==`, nothing allocates and a `Modifier` parameter is stable. A seventeenth element is `ui misuse`, since chains are values built across files and no limit can be checked statically. Rejected: the first design's order-insensitive property struct, an owned list (move-only, never stable), interned chains (nothing could free them), capacities of 8 or 32.
- **Modifiers are plain data; handlers live in a table** (D23, D25, user direction). No modifier composes, remembers or reads state, unlike the deprecated `Modifier.composed`; an element creates or updates state in its node. A handler given to `clickable`, `toggleable` or a text field moves into `prism-ui`'s handler table and the element holds a `Copy` `HandlerId` whose equality compares the handlers' code and captures, so `Modifier.clickable { c.value += 1 }` built on two passes is equal and its receiver skips. An entry is pending until a node claims it, owned by that node, and freed when replaced, with its node, or unclaimed at the end of its pass; a second node gets a duplicate of a keepable handler, and a non-keepable one shared is a misuse. Ids kept by skippable composables must stay live (review fix): a handler whose environment is one word owning nothing is interned, so equal ones are one id on every pass; for other handlers a node keeps its entries only when its whole new chain is equal, as the composable passing it keeps its old argument, and otherwise takes the entries the chain names. Rejected: closures inside elements (a non-`Copy` modifier), a composition slot per `clickable`, ids that never compare equal, counted sharing, forwarding released ids. (Superseded by `shareable-handlers`, below: a handler is an attached value whose handle the element holds, owned by the group that made it in the compose runtime's table; nodes name handlers, any number of them, and equal handlers rebuilt at the same position keep their handle, so claiming, duplicates, interning and the misuse of a shared non-`Copy` handler are gone.)
- **Units, colours and companion values** (D4, D7, D9). `Dp` and `TextUnit` are one-`Int` structs of whole logical pixels built by the intrinsic properties `16.dp` and `14.sp`, lowered as constructions (since `core-library-in-prism` D7, Prism extension properties with getters, which a file's own `Int.dp` shadows); integer layout keeps dumps exact. `Color` is an ARGB `Int` with Compose's named colours, `Unspecified` lying outside 32 bits. Companion values (`type-system`) give Compose's exact spellings: `Modifier.padding(16.dp)`, `modifier: Modifier = Modifier`, `Color.Red` beside `Color(0xFF336699)`, `Arrangement.spacedBy(8.dp)`, `TextStyle.Default`. The theme is Material 3's baseline light scheme as a value, until composition locals exist. Rejected: `Int` sizes, `Double` units, enum colours, lower-case values.
- **Borrowed text** (D8). `Text` and `TextField` take `&String`, so literals, templates and a state's contents pass without `.clone()`; a node copies the bytes only when they changed. Rejected: an owned `String` (`E4017` for `Text(name.value)`).
- **Scoped content lambdas** (D22, user direction). `Column`, `Row` and `Box` take `compose ColumnScope.() -> Unit` and the like, and `weight` and `align` are extensions whose context is the scope, resolved against the innermost receiver only (`receiver-lambdas`), so `Modifier.weight(1.0)` outside a row or column is `E4034`. Rejected: plain `weight` with a run-time error, an explicit scope argument.
- **Constraint layout over the chain, with incremental relayout** (D11, D12). Each node folds its chain from the first element (padding, sizes, minimum sizes, fills; weights and `align` are parent data, the first one counting), then its kind's policy measures the content with Compose's arrangements and alignments in integer pixels, remainders dropped. Relayout climbs from the recorded dirty nodes and runs a parent's policy only when a child's size changed, so a same-width text change costs O(depth); a randomized test compares incremental layouts with full ones. Text goes through a `TextMeasurer`; headless runs use fixed advances (half the font size per character, lines of 5/4 of it), so dumps are arithmetic and depend on no font file, and `desktop-window` chooses its window metrics. Rejected: `taffy`, floating-point layout, re-measuring every frame, Inter's metrics headless, measure policies in Prism.
- **A display list and content colour** (D9, D13). One walk, parents first, emits each node's drawing elements in chain order at the bounds recorded at their position, then its text runs and caret, into reused buffers; an unspecified text colour takes the nearest ancestor's content colour, set by `Surface`, so a `Button`'s label is white without composition locals. Rejected: drawing from the tree in the renderer, ASCII-art snapshots.
- **Input** (D14). Hit testing walks in reverse drawing order for `clickable` and `toggleable` elements at their chain bounds and text fields; a release over the pressed target clicks it, a disabled target absorbs input, and a press that hits no text field clears the focus. A text field shows only its `value` and calls `onValueChange` with each edit. One pass and layout follow every event, so `type "ab"` appends to the value the first character's pass produced (revising §5's batched pass). Rejected: batched passes, press-time clicks, hit testing by kind, a field-owned buffer.
- **`runApp`, hosts and headless scripts** (D15, D16, D17). `runApp` is an intrinsic, so `E4030` sees it and its content gets a root content adapter (since `compose-library-in-prism` D10, below, a Prism function annotated `@DrivesComposition` that gives its content to `prism_ui_run_app`); its loop blocks on a `Host` only when nothing is invalid or dirty, so idle apps do no work, and `desktop-window` supplies a window host. `prism run --headless[=WxH] --events <script>` parses the script before compiling, names targets by their text so scripts survive layout changes, and prints dumps through the program's output buffer, in order with `println`. UI errors have no location (`ui misuse`, `event script line <n>`): their detail names the construct. Rejected: a Prism frame loop, headless by default, PNG goldens, parsing scripts at `runApp`, ignoring missing targets.
- **Costs** (D19, D26). A toolkit composable costs a node group and a few comparing setters per pass, a steady-state frame allocates nothing (a counting-allocator test), layout and display list builds are linear (about 0.44 and 0.25 ms for 10,000 nodes, release build) and a click of a 1,000-text app costs about 0.19 ms headless. The compiler pays constant work per companion lookup, `.dp`, node call and `runApp` call; `ui-calls` checks and compiles linearly, about 0.07 ms per call in the borrow check once default generators borrow only what they read (`mir`).

Decisions from `compose-hot-reload` (planned autonomously on 2026-10-18, implemented on 2026-10-19, refined at review, and logged in `docs/decisions-for-review.md`). Which scopes a reload recomposes and which state survives are in the `compose` Design Rationale.

- **Reloads land at the top of the frame loop** (D2). `runApp` calls `reload::defer_to_reload_points(host::wake_for_reload)` before its composition and `reload::apply_at_next_call()` after it, and each iteration starts with `reload::reload_point()`: after the previous event's handlers, before the pass that shows their effect, so no pass, handler, layout or drawing sees half a reload, and a running handler finishes in its old code. A request notifies `wait reload`'s condition variable and calls the waker a host registered (`WindowHost::wake`, which becomes `HostEvent::Wake`, then a frame), so an idle window reaches the reload point at once and the frame after it shows the new code; the headless host registers none. An iteration without a reload costs one atomic load. Rejected: next-call reloads inside apps (half a pass in old code); a reload point after recomposition (a second pass); deferring only under `--watch`.
- **Handlers are replaced before the next event** (D9). A handler whose captures did not change runs its new body through its repointed slot at once; one whose captures changed keeps its old code until its author's pass registers a new entry, which never compares equal to the node's since new code has new descriptors, and that pass runs before the next event. Handlers kept in state or received from unaffected files follow `hot-reload`'s rule, and `runApp`'s own content closure keeps its captures until `main` runs again. Rejected: repointing changed-capture handlers (new code over an old environment); dropping every handler at reload.
- **Layout and drawing as after any pass** (D10). Setters mark dirty only what changed, matched nodes keep their numbers, focus and measurements, and a window presents a frame only when the display list changed; the toolkit is bundled and never reloaded. Rejected: relaying out everything.
- **Errors** (D11). A reload with errors is never requested, so the app keeps its code, composition, nodes and handlers and keeps handling events; a runtime error in reloaded code ends the program, and under `--watch` stops it, not the session. Rejected: rolling back after a panic (no unwinding, and a partial pass is not known to be consistent); per-composable error boundaries (later).
- **`edit` and `wait reload` in event scripts** (D12, D16). Under `--watch` only: consecutive `edit <target> <replacement>` lines form one reload, requested through the runtime's scripted-edit hook, which blocks while the session overlays the edits and builds, and applied at the next reload point; `wait reload` writes out the program's output, then waits up to 10 seconds for a request from the file watcher. `after line` steps stop the program as before but leave the reload pending for the reload point. Fixtures combine `// watch:` (an edit script of comments) with `// events:`. Rejected: `after line` triggers only (fixtures would count dump lines); a second script; `edit` implying a session; line-buffering all output under `--watch`.
- **A latency target** (D13). A median under 50 ms on a release build from the write of a one-line edit of the counter's body to the display list that shows it, debounce included, measured by the ignored `ui_reload_timing.rs`: 30.0 ms and 29.8 ms in two runs of twenty edits on 2026-10-19 (Apple silicon), of which about 10 ms of FSEvents delivery, 20 ms of debounce, front end and code generation, and 0.02 ms for the reload's pass and layout. `--timings` prints `timing: reload pass <ms> (<n> scopes)`, layout included. A window adds rasterization, which the target leaves out. Rejected: timing from the `edit` command (skips file events and debounce); per-stage targets.

Decisions from `reactive-app-verification` (planned autonomously on 2026-10-18 and 2026-10-19, implemented and reviewed on 2026-10-19, and logged in `docs/decisions-for-review.md`). The option is `execution`'s, the window's lines `desktop`'s, and the apps that use both `example-apps`'.

- **Script targets by kind** (D5). Checkboxes and empty text fields show no text, and coordinates break with every layout edit, so a target may be `<kind> [<n>]`: the n-th node in tree order of a dump kind (`column`, `row`, `box`, `text`, `spacer`, `textfield`) or of a role (`button`, `checkbox`, the node whose `clickable` or `toggleable` element has it), acted on at its centre. The forms do not overlap: a text target is quoted, a position two integers, a kind an identifier. An unknown word is a parse error (status 1), too few matches a script failure (status 101). Cost: one tree walk per command, as for text targets. Rejected: coordinates, node numbers (they encode the tree's history), `Modifier.testTag` (a `Copy` modifier holds no `String`), targets relative to a text.
- **Frames between presents, busy time only** (D7). A frame is the program thread's work from `runApp`'s start, or the end of the previous present, through the next present; headless, the script's `frame` command is the present and work after the last one forms a last frame. Waiting, `dump`, `edit` and `wait reload` are not measured, nor the dumps' allocations, and an event alone (a press) belongs to the frame it precedes, so a click is one frame. Rejected: a frame per loop iteration (a click would be two frames and the medians would measure presses), a periodic report or live overlay (a follow-up).
- **Fixed histograms** (D7). Each stage keeps a binary log-linear histogram, exact below 128 and 64 buckets per power of two up to 2^37 ns, held inline (2,112 `u32` counters), so the app's statistics are one allocation before its first frame and measuring allocates nothing after; percentiles are nearest-rank, within 1 %, and kept between the exact smallest and largest value, so one frame, or equal frames, read exactly (fixed at review). Off, each stage costs one branch; on, two `Instant::now()` and two thread-local reads per frame. The report is printed when `runApp` returns, after its composition is dropped. Rejected: sample vectors sorted at the end (they allocate inside frames).

Decisions from `owned-state` (review items A2′, A2‴ and L5 of A4, agreed with the user on 2026-10-20 in `docs/milestone-2-review-notes.md`: `MutableState<T>` an owning state object as in Compose, no stale-state errors in UI code, weak capture declared by the library; the rest decided while proposing, implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **The toolkit's handlers are `attached`** (D9). `onClick` of `Button` and `clickable`, `onCheckedChange`, `onValueChange` of `toggleable`, `TextField` and `BasicTextField`, `runApp`'s content and the registration externals; content lambdas stay unmarked (they borrow). With R1 and R2, a removed item's handlers are released before its states are freed, so UI code never reaches a stale state.

Decisions from `strong-skipping` (review item A1 and option (b) of review finding F4, in `docs/milestone-2-review-notes.md`; the commands decided while proposing the change and logged in `docs/decisions-for-review.md`):

- **`dump recompositions`** (D14). Proving that a toggle reruns one of 1,000 rows needs a count, not 1,000 lines of output: per composable function of the program's own files, how often its body ran and was skipped since the previous dump, as Compose's Layout Inspector counts them, sorted by declaration path. Counting is switched on only when the script holds the command, so other runs pay one predictable branch per body group; `FileSummary::composable_functions` names each body key, so hot reload's use of `composable_bodies` is unchanged. Library composables and lambdas are not counted, so snapshots stay stable while the toolkit is rewritten. Rejected: `println` in examples, counts in composition dumps, counts in `--frame-stats`.
- **`pause <milliseconds>`** (D15). A person's inputs come about 100 ms apart, and a burst after an idle wait runs on a clocked-down, cache-cold core (F4); a pause sleeps the program thread outside every frame, so a paced script measures a frame as a person's input meets it. Rejected: sleeping in the benchmark harness (the app reads its whole script at start), a `--pace` option, keeping a core busy.

Decisions from `field-visibility` (item 10b of the review round, the language prerequisite of the compose half of the review's agreed item A4, user direction 2026-10-20 for library handles written as ordinary Prism structs; planned autonomously on 2026-10-20, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Chains are built only through the modifier functions** (D7). `Modifier`'s and `ModifierElements`' fields are `private` to `/prism/compose/ui`, which alone reads them (`append`, `element`, `then`); the UI runtime reads chains by layout, which visibility does not change. `ModifierElement`'s variants stay constructible until enum variants can be hidden, a follow-up in `ROADMAP.md`.

Decisions from `compose-library-in-prism` (item 10c of the review round, the compose half of the review's agreed item A4, user direction 2026-10-20 for writing the library in Prism over one composer-access primitive with no `unsafe`; planned autonomously on 2026-10-20, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **Library handles, node functions and `runApp`** (D8 to D10). `NodeId` and `HandlerId` are structs over a `package` word, `Node` and `LeafNode` are `@ExplicitGroupsComposable` Prism functions that start node groups through the compose runtime's externals with Compose's node key 125, and `runApp` is a `@DrivesComposition` Prism function over `prism_ui_run_app`, which takes composable content. Node identity is unchanged: a node is identified by its toolkit composable's group and its position in it. The frame loop, reload points and frame statistics stay in `prism-ui`. Run-time cost per node per pass: one more call and a `NodeId` built on the stack, measured within the frame targets' variance.

Decisions from `layout-primitive` (item 11a of the review round, the first half of the layout part of the review's agreed item A4, user direction 2026-10-20 for layout in Prism following Compose's `Layout` and `MeasurePolicy`; planned autonomously on 2026-10-20, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`). It replaces the native containers that `ui-toolkit` D11 above rejected moving to Prism:

- **Compose's `Layout` in `/prism/compose/ui`** (D2, D3, D5, D16). `Layout(content, modifier, measurePolicy)` with Compose's names and order; a measure policy is the function type of Compose's `fun interface` method, `attached MeasureScope.(&List<Measurable>, Constraints) -> MeasureResult`, kept by its node as a click handler is. `Measurable`, `Placeable`, `MeasureScope`, `PlacementScope` and `MeasureResult` are `Copy` structs over `package` node words, so no program forges one; `place` needs a `PlacementScope` context, so placing outside `layout`'s block is `E4034`. `Constraints` is a public struct of four `Int`s built with all four (no struct defaults), `Constraints.Infinity` is `Int`'s maximum, with Compose's helpers. Rejected: a `MeasurePolicy` wrapper struct (no trailing-lambda form), `escaping` policies (no state captures), intrinsic handle structs.
- **One re-entrant measure-and-place walk** (D4, D6, D21). The native pass calls a policy, which calls back through entry points checked against a stack of measurement frames: a child measured at most once per measurement, by its parent's policy only, under valid constraints; `layout(w, h) { }` runs its placement block at once, and the size is clamped into the content's constraints (no Compose centring). Measurables are lent as a `&List` over a native buffer per nesting depth, so calling a policy allocates nothing and the borrow checker keeps the list from escaping. The pass's frames and buffers live in the thread's UI state and no borrow of it is held while a policy runs; every entry call borrows it once. Rejected: Compose's deferred placement pass (an owned closure per node and a second walk), a new list per call, a pointer to the running pass in a thread-local (aliasing `&mut`).
- **Unplaced children are not shown** (D7). A child its parent's policy did not place, and its subtree, is neither drawn, hit nor a script target, and dumps mark it `unplaced`, as Compose leaves an unplaced `Placeable` out. Rejected: an error, omitting it from dumps.
- **The containers are Prism over node properties** (D9, D10, D22, D25). `Column`, `Row`, `Box` and `Spacer` (and material's surfaces) are capture-free policies, interned so that a recomposed container registers and compares its policy without allocating; they read their arrangement and alignment back from their node, whose setters feed dumps, and their children's first `weight` and `align` as parent data. They keep their node kinds, so every dump and session stayed byte-identical; a user `Layout` is kind `layout`. They find a measured child again through a package entry instead of a list of placeables, and call the entry points directly, since each Tier 1 call goes through the function table. A raw node group of a layout kind without a policy, possible through `/prism/composer`, is a misuse, as Compose throws. Rejected: policies capturing their arrangement (an allocation per container per pass), one `layout` kind for all, a native fallback.
- **The cache takes policies as pure** (D11, D12). A policy's result is taken to depend only on its constraints, its children's sizes and parent data, its node's properties and its captures, whose change gives an unequal policy and a new measurement; a child the policy did not measure loses its cached constraints, so its changes run the policy again. State reads in a policy are not observed (a follow-up). After a reload every policy's node is measured again, and a frame is drawn only when something moved. Rejected: re-measuring only repointed policies (misses an edited helper in another file).
- **Policies are program code** (D13, D14, D24). They run during layout as handlers of the app's composition: a runtime error ends the program with its location, misuse of the protocol is a `ui misuse:` error, and a state a policy writes is composed and laid out again before the next event, eight layouts at most per settle, so a policy that keeps writing cannot stall the loop (found in review: writes were composed only after the next event). Rejected: no bound (a hang), an error past the bound.
- **Bounded geometry** (D23, found in review). Sizes are clamped to 2,147,483,647, Kotlin's `Int.MAX_VALUE`, and positions to that far from the parent's content, as are modifier sizes and paddings, so a policy under `Constraints.Infinity` or placing at any `Int` cannot overflow the pass, dumps, drawing or hit testing; the overflow aborted the process. Rejected: saturating arithmetic at every sum, a misuse error.
- **Costs** (D18, D25). One policy call per measured node of the five policy kinds and a few entry calls per child; no allocation in a layout of the containers; no new compile stage. On a release build (M4 Pro) the engine's 10,000-node layout with Rust policies is within 1.1× the native pass, and the full relayout of the 1,000-item app (about 7,000 nodes) takes 0.53 ms, about 2.9× the native 0.18 ms (3.45× before review), against a p99 target of 4 ms. Tier 2 inlining of the entry calls is the follow-up.

Decisions from `layout-in-prism` (item 11b of the review round, the second half of the layout part of the review's agreed item A4, user direction 2026-10-20 to follow Compose with plain-data modifiers; planned autonomously on 2026-10-20, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`). With `layout-primitive`, every layout rule of the toolkit is Prism code:

- **Layout modifiers are measurement steps** (D1, D6, D13). Each layout element (`padding`, `width`, `height`, `size`, `defaultMinSize`, `fillMax*`, `offset`, `layout`) measures the rest of its chain once under constraints it chooses and places it, as Compose's `LayoutModifierNode.measure`; other elements pass the constraints on and record the bounds of the rest at their position, summed from the steps' placements once the node is measured. A content policy places children at the content's origin from the last measurement, and the end of the measurement moves them when the steps moved the content. Rejected: native built-in steps with only `Modifier.layout` in Prism (the user's direction), steps as pure constraint transforms (no placing), positions relative to the parent's content, a second placement walk.
- **One capture-free dispatcher** (D2, D11, D15). The built-in steps are `measureElement` of `/prism/compose/ui`, beside `ModifierElement` rather than in `/prism/compose/layout` (a deviation from Compose's module split, since one function must see every variant), which `runApp` gives the runtime once; the runtime passes each element re-encoded from its decoded, bounded form, so the steps' sums cannot overflow. The arithmetic is Compose's (`Constraints.offset` for padding), and `fillMax*` truncates, which the spec states as rounding down. Rejected: a function value per element (an allocation and a registration per element per pass), one registration per element kind, the runtime calling a library function by symbol, keeping the raw element words per chain entry.
- **`Modifier.layout` and `offset`** (D3, D4, D8). `Modifier.layout { measurable, constraints -> }` keeps its step as a handler entry of kind `LayoutModifier`, compared by code and captures so an equal modifier keeps a skippable composable skipping; a reload lays its nodes out again. `offset(x, y)` places the rest at an offset without changing the node's size. Rejected: a composable that remembers its lambda (a composed modifier).
- **Positions in a chain** (D5, D14). `Measurable`, `Placeable`, `MeasureScope`, `PlacementScope` and `MeasureResult` carry a `package` element index; frames are `(node, element)`; lent measurables are two words, their buffers indexed by nested policies, not by every frame. Rust content (the engine's tests) uses Rust ports of the built-in steps.
- **A step must place its content** (D10). Not placing it is `ui misuse: a layout modifier did not place its content`, where Compose hides the rest silently; relaxable later without breaking a program.
- **Placed bounds for input and targets** (D17, found in review). A text field is hit at its `textFieldFrame` bounds (its content without a frame), where Compose's text field takes pointer input, after the caller's modifier, so an `offset` moves it; script targets act at the centre of a node's placed content, or of a role element's bounds. Rejected: the node's bounds moved by its steps' offsets, targets kept at the node's bounds (`click "go"` missed an offset label).
- **The rest of a clean chain is reused** (D18, found in review). When a step of a node with no change measures the rest of its chain under the constraints it gave it last time, the rest keeps its last size without running the later steps or the content: the node-level cache applied at a chain position, so a resize skips the policies behind a `size` or `width`. It goes beyond Compose, observable only through side effects in steps or policies. Rejected: recognizing pass-through steps natively (copying their rules into the runtime), a cache on the step's own constraints.
- **Costs** (D9, D16). One step call and a few entry calls per layout element per measurement, no allocation, no new compile stage, about 250 lines of library. The full relayout of the 1,000-item app stays within 1.5× of the native-modifier build (1.38× in review's A/B, about 0.73 ms against the 4 ms p99 target), after D18; ending a step in fewer state borrows and a constant-initialized thread state measured no gain. Tier 2 inlining of the entry points is the follow-up for the per-step cost (about 50–70 ns).

Decisions from `shareable-handlers` (review items C1 and C5, agreed with the user on 2026-10-20 in `docs/milestone-2-review-notes.md`: handler (`attached`) function values as `Copy` handles into a composition-owned handler table, owned by the group that made them, environments freed when it leaves; the rest decided while proposing, implementing and reviewing the change, and logged in `docs/decisions-for-review.md`): Superseded by `composable-arguments-outlive`, below, which made callbacks function references the composition keeps and removed `attached` values and kept lambdas; kept as history.

- **Nodes name handlers their groups own** (D10, D11). A `HandlerId` is a handle's word, compared as one, so a `Modifier`'s equality glue runs no program code; the `prism_ui_register_*` externals check that an app runs and tag the entry with its kind, and any number of nodes name one handler whatever its captures. A node given its policy or layout step again keeps its measurement. An event reaching a node that names a released handler, through a chain the program kept (a remembered modifier built from a parent's handle), is `ui misuse: stale modifier handler` (at review: it was silently dropped). Rejected: ownership by node (counting to share), environment equality of `HandlerId`s (re-entering the UI runtime).
- **Steady state and frames** (D12, D18). Equal handlers rebuilt on a pass allocate nothing, whatever their environments (keepable closures are built in the frame and duplicated only for a new entry); the todo app's 2,001 registrations per pass of its 1,000-item screen leave every `app_frame_timing` target met (paced toggle recomposition 0.047 ms, typing 0.50 ms, back-to-back toggle frames unchanged).

Decisions from `hoisted-state` (review item C8's decisions (a), (b) and (d), agreed with the user on 2026-10-21 in `docs/milestone-2-review-notes.md`, after the user's direction of 2026-10-20 for Compose's `value` plus `onValueChange` shape while keeping `MutableState`; the rest decided while proposing, implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **State hoisting is guidance, checked by tests** (D3, user decision (b)). The toolkit already took values and `attached` callbacks; a library test reads the public composables of the four toolkit modules from their ABIs and fails if any parameter, receiver or context type names `State` or `MutableState`, inside function types too, and `example-apps` checks the examples' composables the same way from their parsed declarations. No compiler error or warning: one would forbid Compose's own deferred reads, a composable taking a state to read it as late as possible, which stays accepted and recomposes alone (a fixture pins it). The tests cost nothing at compile time. Rejected: a compiler warning (the compiler has none, and it would be the rule the user declined); a text search of the sources (it reads comments and strings).

Decisions from `composable-arguments-outlive` (C9's core, agreed with the user on 2026-10-21 in `docs/milestone-2-review-notes.md`: "any `remember { }` variable or any parameter passed to your `compose fun` will/should outlive that function composable", callbacks as "lambda references like `onClick: &() -> Unit`", and no "weak ticket" for `MutableState`; the rest decided while proposing, applying and reviewing it, logged in `docs/decisions-for-review.md`):

- **Registrations refer to function references** (D10, D12 Rule C). `clickable`, `toggleable`, `Modifier.layout` and the text field's handler register a function reference with the group open at the call, matched by position and the referent's address; the node names the registration, and `ui misuse: stale modifier handler` stays as a safety net no program code can reach.

Decisions from `examples-with-model-objects` (C9's last packet, decided while applying it and logged in `docs/decisions-for-review.md`):

- **Scenarios read a state's string without a copy** (D5). "Text of a state's string", "Typing into a text field" and "A text field is hit where it is drawn" pass `name.value` itself, as Compose code does: since `library-state` a state's getter is durable and a written value is kept for the compositions that read it, so the `.clone()` those scenarios wrote is no longer needed. Rejected: keeping the copies, which would teach a workaround.
- **The user's counter sketch is a scenario** (D6). "A remembered model's methods in callbacks" (`CounterModel` with `inc` and `dec`, buttons in a `Row` calling them, the count shown through `counter.count.value`) runs headless under the allocation check, so the shape the user asked for keeps compiling; the counter app keeps `Count: <n>` and `Reset` for its sessions. Rejected: rewriting the counter app as the sketch.
