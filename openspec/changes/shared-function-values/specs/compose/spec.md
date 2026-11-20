# Spec Delta: compose

## ADDED Requirements

### Requirement: A Lambda Argument Is Compared Before It Is Kept
A lambda that is an argument of a composable call or of a modifier in a composable body MUST be built in the frame and given to the composer with its slot. When the object kept there has the same descriptor and equal captures, the kept object MUST be the argument and nothing MUST be allocated; otherwise the candidate MUST be promoted and kept, and the old object released at the end of the pass.

#### Scenario: An unchanged lambda is the same object across passes
- **WHEN** `compose fun Plus(onClick: () -> Unit) { println("plus") }` and `compose fun Screen(tick: State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, the second pass allocates nothing for the lambda, and the exit status is 0

### Requirement: A Function Parameter Is Keepable
A parameter of function type, nullable or not, MUST be keepable: kept by a share and compared by its word, then as function values compare (`function-values`). A composable whose other parameters are keepable MUST be skippable whatever callbacks it takes. Composable content (`@Composable () -> Unit`) MUST be kept the same way.

#### Scenario: A callback parameter does not prevent skipping
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `R(f: () -> Int)`, `O(f: (() -> Int)?)` and `Q(n: Int, f: (Int) -> Bool)`
- **THEN** the headers of the three are marked `skippable`

#### Scenario: A row with a callback is skipped and its button still works
- **WHEN** a headless app composes `compose fun Row(onPick: () -> Unit) { println("row"); Button(onClick = { onPick() }) { Text("x") } }` under a parent that reads a state and passes one `onPick` on every pass, the state is written, and the script clicks the button
- **THEN** `row` is printed once, and the click runs `onPick`

### Requirement: A Handler Entry Owns What It Calls
A registration of a handler (a click, a toggle, a text change, a measure policy, a side effect) MUST own a share of its function value and release it with the registration. Two registrations MUST match when their function values are one word, so a node whose callback did not change keeps its registration.

#### Scenario: A handler outlives the pass that registered it
- **WHEN** a headless app composes `compose fun Screen() { val c = remember { mutableStateOf(0) }; Column { Box(modifier = Modifier.size(20.dp).clickable { c.value += 1 }) { }; Text("${c.value}") } }` under `--check-allocations`, and its script is `click 5 5`, `click 5 5` and `dump`
- **THEN** the dump holds a text node reading `2`, nothing is live at exit, and the exit status is 0

## MODIFIED Requirements

### Requirement: A State's Value Has a Word Form
The type argument of `State`, `MutableState` and `SnapshotStateList` MUST have a word form, as for any generic class: a number, a `Boolean`, a `String`, an enum class, a class, a data class, an interface, a collection or a function type, each also nullable. A struct MUST be `E4048` with help naming a data class.

#### Scenario: A struct as a state's value rejected
- **WHEN** `struct Point { val x: Int }` and `fun main() { val p = mutableStateOf(Point(1)) }` are checked
- **THEN** the type checker emits `E4048` at `mutableStateOf`, with help suggesting a data class

#### Scenario: A function as a state's value waits for shared function values
- **WHEN** `fun main() { val s = mutableStateOf({ 0 }) }` is checked
- **THEN** the file typechecks: function values are shared, so a function is a state's value like any object

#### Scenario: A function as a state's value
- **WHEN** `fun main() { val s = mutableStateOf({ 0 }); s.value = { 7 }; println(s.value()) }` runs with `--check-allocations`
- **THEN** stdout is `7`, and the exit status is 0

#### Scenario: A data class as a state's value
- **WHEN** `data class Point(val x: Int)` is declared and `fun main() { val p = mutableStateOf(Point(1)); p.value = p.value.copy(x = 2); println(p.value.x) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

#### Scenario: A replaced value's hook reads and writes its state
- **WHEN** a top-level `MutableState<Item>` holds a struct `Item` with a drop hook that reads and writes the state
- **THEN** the program is `E4048`: a state's value is an object, and a struct with a hook is none
