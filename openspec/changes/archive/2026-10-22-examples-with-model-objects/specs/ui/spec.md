## MODIFIED Requirements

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

### Requirement: Text Takes Borrowed Text
`Text(text: &String, modifier = Modifier, color = Color.Unspecified, fontSize = TextUnit.Unspecified, style = MaterialTheme.typography.bodyLarge)` MUST show its text in one text node, through `BasicText`. The text MUST be borrowed, so literals, templates and a state's contents in a composable context pass without a clone. A specified `color` or `fontSize` MUST take precedence over the style's, and an unspecified font size MUST be 16.

#### Scenario: Text of a state's string
- **WHEN** `compose fun Name(name: &State<String>) { Text(name.value); Text("Hello ${name.value}") }` is checked (a state's value is read through its durable getter, and a written value is kept for the compositions that read it, `library-state`)
- **THEN** the file typechecks, without `E4017`

#### Scenario: An explicit colour wins over the style
- **WHEN** a headless app composes `Text("a", color = Color.Blue, style = TextStyle(Color.Red, 24.sp))` and its script is `dump`
- **THEN** the dump holds `text #1 0,0 12x30 "a" color #FF0000FF fontSize 24`

### Requirement: Text Fields
`TextField(value: &String, onValueChange, modifier = Modifier, enabled = true, textStyle = MaterialTheme.typography.bodyLarge)` MUST be a `BasicTextField` whose modifier is the caller's followed by `defaultMinSize(minWidth = 200.dp)`, a frame of `#FF79747E` and `#FF6750A4`, and `padding(8.dp)`. A text field node MUST show one unwrapped line of `value`, and only `value`: an edit calls `onValueChange` with the new text, and the field changes when the program passes a new `value`.

#### Scenario: Typing into a text field
- **WHEN** a headless app of 400 × 300 composes `compose fun Form() { val name = remember { mutableStateOf("") }; Column { TextField(value = name.value, onValueChange = { name.value = it }); Text("Hello ${name.value}") } }`, and its script is `click 100 18`, `type "ab"`, `key backspace`, `type "c"` and `dump`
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
- **WHEN** a headless app of 400 × 300 composes `TextField(name.value, { name.value = it }, modifier = Modifier.offset(x = 150.dp))` and its script is `click 50 18`, `dump`, `click 250 18`, `type "a"` and `dump`
- **THEN** the first dump holds `textfield #1 0,0 200x36 offset(150,0) defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)`, unfocused, and the second `textfield #1 0,0 200x36 "a" focused offset(150,0) defaultMinSize(200x-) textFieldFrame(#FF79747E #FF6750A4) padding(8)`
