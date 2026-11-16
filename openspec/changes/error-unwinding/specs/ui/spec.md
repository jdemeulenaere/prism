# Spec Delta: ui

## ADDED Requirements

### Requirement: An Error in an Event Handler Does Not End the App
When an event handler returns an error, `runApp` MUST report it as an uncaught error, with the line `  uncaught in an event handler` after its location, keep what the handler wrote before the error, and go on: recompose, lay out and dispatch the next event. What the handler's frames held MUST have been freed.

#### Scenario: A click that divides by zero
- **WHEN** `fun zero(): Int = 0` is declared and a headless app remembers `mutableStateOf(0)` as `count` and composes, in a `Column`, `Text("Count: ${count.value}")`, `Button(onClick = { count.value = count.value + 10 / zero() }) { Text("boom") }` and `Button(onClick = { count.value = count.value + 1 }) { Text("+") }`, under `--check-allocations` with the script `click "+"`, `click "boom"`, `click "+"` and `dump`
- **THEN** the dump holds the text node reading `Count: 2`, stderr is `panic: division by zero`, the location of `10 / zero()` and `  uncaught in an event handler`, and the exit status is 101

#### Scenario: What a handler wrote before its error stays
- **WHEN** the `boom` handler of that app is `{ count.value = 5; val s = "a" + "b"; println(s.length / zero()) }` and the script is `click "boom"` and `dump`
- **THEN** the dump holds the text node reading `Count: 5`, stderr holds the error once, and nothing is reported as leaked

#### Scenario: A text field's handler that raises
- **WHEN** a headless app composes a `TextField` whose `onValueChange` is `{ text -> println(text.length / zero()) }`, focuses it and types `ab` under `--check-allocations`
- **THEN** stderr holds the error twice, each with `  uncaught in an event handler`, and nothing is reported as leaked: each handler call freed the text it was given

#### Scenario: An override that raises through a virtual call
- **WHEN** a headless app's handler calls a function that holds a string and calls the open member `size()` of a `Step`, whose override in a subclass divides by zero, and the script clicks it between two clicks of a handler whose step does not raise, under `--check-allocations`
- **THEN** stderr holds the error once with `  uncaught in an event handler`, the count shows both other clicks, and nothing is reported as leaked

#### Scenario: A string index out of range in a handler
- **WHEN** a headless app's handler calls a function that holds two strings and reads a character at an index out of range, between two clicks of a handler whose index is in range, under `--check-allocations`
- **THEN** stderr holds the string's index error once with `  uncaught in an event handler`, the count shows both other clicks, and nothing is reported as leaked

#### Scenario: A failed cast to a class in a handler
- **WHEN** a headless app's handler casts a `Circle` held as a `Shape` to `Square` with `as`, while its function holds a string, between two clicks of a handler whose cast succeeds, under `--check-allocations`
- **THEN** stderr holds the class-cast error once with `  uncaught in an event handler`, the count shows both other clicks, and nothing is reported as leaked

### Requirement: An Error in a Composable Does Not End the App
When a pass of the app's composition raises, or one of its side effects does, `runApp` MUST report the error with the line `  uncaught in a composable`, or `  uncaught in a side effect`, and go on with the composition as the pass left it (`compose`, "A Pass Ends at the Scope That Raises"): the screen shows what was composed before the error and, where the error skipped, what it showed before.

#### Scenario: A recomposition that raises keeps the old content
- **WHEN** a headless app remembers `mutableStateOf(0)` as `n` and composes, in a `Column`, `Text("a ${n.value}")`, `Text("b ${10 / (2 - n.value)}")`, `Text("c ${n.value}")` and `Button(onClick = { n.value += 1 }) { Text("+") }`, under `--check-allocations` with the script `click "+"`, `click "+"`, `dump`, `click "+"` and `dump`
- **THEN** the first dump holds the text nodes reading `a 2`, `b 10` and `c 1`, the second `a 3`, `b -10` and `c 3`, stderr holds `panic: division by zero`, its location and `  uncaught in a composable`, once, and the exit status is 101

#### Scenario: A first composition that raises shows what it composed
- **WHEN** `fun zero(): Int = 0` is declared and a headless app composes `Column { Text("shown"); Text("${1 / zero()}"); Text("never") }` under `--check-allocations` with the script `dump`
- **THEN** the dump holds the column and the text node reading `shown` and no other text, stderr holds the error with `  uncaught in a composable`, and the exit status is 101

#### Scenario: A recomposition that raises after replacing a click handler
- **WHEN** a headless app remembers `mutableStateOf(0)` as `clicks`, sets `val label = "clicked " + clicks.value.toString()`, and composes, in a `Column`, `Text(label)` and a `Box` whose modifier is `Modifier.clickable(onClick = { println(label); clicks.value = clicks.value + 1 }).padding((10 / (2 - clicks.value)).dp)` holding `Text("go")`, under `--check-allocations` with the script `click "go"` three times and `dump`
- **THEN** stdout is `clicked 0`, `clicked 1` and `clicked 1` before the dump, whose text reads `clicked 3`, stderr holds `panic: division by zero`, its location and `  uncaught in a composable`, once, and the exit status is 101: the pass that raised registered a new handler for the box and replaced the old one, which the box's modifier of the pass before still names, so the group keeps the old handler until it next ends in a pass that does not raise, as it keeps a replaced slot

#### Scenario: A side effect that raises
- **WHEN** `fun zero(): Int = 0` is declared and a headless app composes `SideEffect { println(1 / zero()) }` and `Text("shown")` with the script `dump`
- **THEN** the dump holds the text node, stderr holds the error with `  uncaught in a side effect`, and the exit status is 101

### Requirement: A Measurement That Raises Takes No Space
When a measure policy or a layout modifier's step returns an error, layout MUST report it with the line `  uncaught in a measurement`, measure the node or the step as 0 × 0 within its constraints with nothing placed, treat that measurement as done until the node is measured again, and lay out the rest of the tree.

#### Scenario: A child whose policy raises
- **WHEN** `fun zero(): Int = 0` is declared and a headless app of 400 × 300 composes `Column { Text("above"); Layout(content = { Text("inside") }) { measurables, constraints -> layout(constraints.maxWidth / zero(), 0) { } }; Text("below") }` under `--check-allocations` with the script `dump` and `dump`
- **THEN** both dumps hold `above` at `0,0`, the layout node with a size of `0x0`, `below` at `0,20`, and `inside` not placed; stderr holds the error with `  uncaught in a measurement` once: the second dump measured nothing again

#### Scenario: A layout modifier's step that raises
- **WHEN** a headless app composes `Text("x", modifier = Modifier.layout { measurable, constraints -> layout(constraints.maxWidth / zero(), 0) { } })` and `Text("y")` in a `Column`, with the script `dump`
- **THEN** the dump holds `y` laid out and `x` taking no space, and stderr holds the error with `  uncaught in a measurement`

### Requirement: A Reload Recomposes a Scope That Raised
After a reload that changes the body of a composable whose scope raised, the next pass MUST recompose that scope with the new code, keeping the state the scope and its children remember.

#### Scenario: Fixing a composable that raised
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"`, then an edit whose `Counter` body prints `10 / (c.value - 1)` before its `Column`, then an edit that removes that line, then `dump`
- **THEN** stderr holds `panic: division by zero` with its location and `  uncaught in a composable`, once, the dump holds the text node reading `Count: 1`, and the session exits with status 101

## RENAMED Requirements

- FROM: `### Requirement: A Runtime Error in Reloaded Code Ends the Program`
- TO: `### Requirement: A Runtime Error in Reloaded Code Is Reported`

## MODIFIED Requirements

### Requirement: Measure Policies Run as Program Code
A measure policy MUST run during layout, outside any pass, as a handler of the app's composition: states it creates belong to whatever holds them, and a runtime error in it is handled as "A Measurement That Raises Takes No Space" states. A state it writes MUST invalidate its readers, which the frame loop recomposes and lays out again before the next event, for at most eight layouts in a row. A policy's reads of states MUST NOT make its node measure again when those states change.

#### Scenario: A policy writes a state
- **WHEN** a headless app of 400 × 300 composes `Column { Text("width ${width.value}"); Layout(content = { Text("abc") }) { measurables, constraints -> val a = measurables[0].measure(constraints); width.value = a.width; layout(a.width, a.height) { a.place(0, 0) } } }`, with `val width = remember { mutableStateOf(0) }`, under `--check-allocations`, and its script is `dump`
- **THEN** the dump holds `text #2 0,0 64x20 "width 24"`, and the exit status is 0

#### Scenario: A policy that writes on every layout
- **WHEN** a headless app of 400 × 300 composes `Column { Layout(content = { Spacer(modifier = Modifier.width(count.value.dp)) }) { measurables, constraints -> count.value = count.value + 1; ... }; Text("count ${count.value}") }`, with `val count = remember { mutableStateOf(1) }`, and its script is `dump`
- **THEN** the dump holds `spacer #3 0,0 8x0 width(8)` and `text #4 0,0 56x20 "count 8"`: eight layouts ran before the event, and the exit status is 0

#### Scenario: A policy divides by zero
- **WHEN** a headless app of 400 × 300 composes `Layout(content = { }) { measurables, constraints -> val zero = constraints.minWidth; layout(constraints.maxWidth / zero, 0) { } }` and no script
- **THEN** stderr starts with `panic: division by zero`, names the division's location in `main.prism` and ends with `  uncaught in a measurement`, `runApp` returns, and the exit status is 101

### Requirement: A Runtime Error in Reloaded Code Is Reported
A runtime error raised by reloaded code, during the pass after the reload or later, MUST be handled as any runtime error of the app is: reported, with the app going on. Under `--watch` the session goes on too.

#### Scenario: Reloaded code divides by zero
- **WHEN** the counter screen, run headless under `--watch`, gets the script `click "+"`, then an edit whose `Counter` body prints `10 / (c.value - 1)`, then `dump`
- **THEN** stderr holds `panic: division by zero` with its location and `  uncaught in a composable`, the dump holds the text node reading `Count: 1`, since the scope that raised kept what it showed, and the session exits with status 101
