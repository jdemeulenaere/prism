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

### Requirement: Parameters That Can Be Kept
A parameter, receiver and context ones included, MUST be keepable when its type is `Copy` without borrows by declared markers (a type parameter only if bounded by `Copy`), a `String`, an enum class, a class, interface, object or data class type, a function type (composable or not; non-inline parameters), each kept as a reference to it, or a shared reference `&T` to any non-function type, each also nullable. A `&mut` reference, an inline parameter of an `inline fun`, and any other single-owner struct or enum MUST NOT be keepable. A kept value of an interface type, `Any` or `Any?`, and a closure's captured value of one, MUST be compared by identity, except that a string, a function value, and a box of a number compare by value.

#### Scenario: Which composables are skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring `struct Point : Copy { val x: Int }`, `class Model(val n: Int)`, `enum class Mode { On, Off }` and the composables `A(n: Int, p: Point)`, `B(s: String)`, `C(r: &Int)`, `D(content: compose () -> Unit)`, `<T> E(x: T)`, `<T : Copy> F(x: T)`, `G(onClick: () -> Unit)`, `H(): Int`, `I(s: State<Int>, m: MutableState<String>)`, `J(onClick: () -> Unit)`, `K(s: MutableState<Int>)`, `L(s: (&String)?, p: &Point)`, `M(r: &mut Int)` and `N(m: Model, mode: Mode?)`
- **THEN** the headers of `A`, `B`, `C`, `D`, `F`, `G`, `I`, `J`, `K`, `L`, `N` are marked `skippable`, and those of `E`, `H` and `M` are not: function values and composable content are keepable by share

#### Scenario: An interface parameter is kept and compared by its object
- **WHEN** `interface Named { val name: String }`, `interface Holder<out T> { val item: T }`, classes implementing them and the composables `ShowNamed(x: Named)`, `ShowHolder(x: Holder<Int>)`, `ShowAny(x: Any?)` and `ShowList(x: List<Int>)`, each printing its argument, are called by a `Screen` that reads a state, first with one object each, then again after the state is written, then with other objects, with `--check-allocations`
- **THEN** the four run on the first pass, skip on the second, where only `Screen` runs, and run on the third; the exit status is 0: a value of an interface type is a word, kept by a share of its object and compared by identity

#### Scenario: A kept word is compared by identity
- **WHEN** a composition reads a state `t` and calls `ShowList(x: List<Int>)` with one list while `t < 2` and a new `listOf(1, 2)` on every later pass, `ShowAny(x: Any?)` with `"ab"`, then `"a" + "b"`, then a `Long` of the same value on the third and fourth passes, and `ShowAny(t > 0)`, each printing its argument
- **THEN** the second pass runs only `ShowAny(true)`, the third runs `ShowList` and `ShowAny` with the `Long`, and the fourth runs only `ShowList`: a kept value of an interface type, `Any` or `Any?` is compared by identity, as Compose's strong skipping compares a value of an unstable type, except a string and a box of a number, compared by value; an immediate is its value

#### Scenario: A handler owning a String kept by its handle
- **WHEN** `compose fun Plus(onClick: () -> Unit) { println("plus") }` and `compose fun Screen(tick: State<Int>) { println("screen ${tick.value}"); val s = "a" + "b"; Plus(onClick = { println(s) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0: the rebuilt closure holds a string equal to the kept one's, so it is equal to the kept closure, which stays, and `Plus` is skipped

#### Scenario: A plain function parameter makes a composable skippable
- **WHEN** `prism dump-mir --composed` runs on a file declaring the composables `N(f: () -> Int)`, `O(f: (() -> Int)?)`, `P(f: compose () -> Int)`, `Q(n: Int, f: (Int) -> Bool)` and `R(f: () -> Int)`
- **THEN** the headers of `N`, `O`, `P`, `Q` and `R` are all marked `skippable`, since every function value is kept by a share and compared by its word and captures

#### Scenario: A string parameter is kept and compared with ==
- **WHEN** `compose fun Label(text: String) { println("label $text") }` and `compose fun Screen(n: MutableState<Int>) { println("screen"); Label("n is ${n.value / 10}") }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose(); n.value = 10; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `screen`, `label n is 0`, `screen`, `screen` and `label n is 1`, one per line, and the exit status is 0: the second pass gives an equal string and `Label` is skipped

### Requirement: Kept Arguments Are Compared by Address
A skippable composable MUST keep each reference argument as its address, with no version, each `Copy` argument by value, and each `String` or function value by share, and a call MUST skip when each argument is the same as the kept one: equal by `==` for a `Copy` value, a string, or a function value (after an identity word fast path), and equal by address for a reference unless the caller says it is different, which it MUST say for a temporary or owned local, other than a string, that it moved into the composition and did not keep.

#### Scenario: A forwarded callback skips
- **WHEN** `compose fun Plus(onClick: () -> Unit) { println("plus") }` and `compose fun Screen(tick: MutableState<Int>, onClick: () -> Unit) { println("screen ${tick.value}"); Plus(onClick) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) { println("x") } }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1` and `true`, one per line, and the exit status is 0

#### Scenario: A lambda rebuilt with equal captures skips its callee
- **WHEN** `compose fun Plus(onClick: () -> Unit) { println("plus") }` and `compose fun Screen(tick: MutableState<Int>) { println("screen ${tick.value}"); val n = tick.value / 10; Plus(onClick = { println(n) }) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()); tick.value = 10; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `plus`, `screen 1`, `true`, `screen 10`, `plus` and `true`, one per line, and the exit status is 0: the equal closure keeps its kept object, and the one with another capture replaces it

#### Scenario: A moved temporary always reruns its callee
- **WHEN** `struct Tag { val n: Int }`, `compose fun Label(t: &Tag) { println("label ${t.n}") }` and `compose fun Screen(tick: MutableState<Int>) { println("screen ${tick.value}"); Label(Tag(1)) }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label 1`, `screen 1`, `label 1` and `true`, one per line, and the exit status is 0

#### Scenario: An equal string temporary skips its callee
- **WHEN** `compose fun Label(s: &String) { println("label $s") }` and `compose fun Screen(tick: MutableState<Int>) { println("screen ${tick.value}"); Label("a" + "b") }` are declared and `fun main() { val tick = mutableStateOf(0); val c = composition { Screen(tick) }; tick.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `screen 0`, `label ab`, `screen 1` and `true`, one per line, and the exit status is 0: the new string equals the kept one, which keeps its place, and the new one is released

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
