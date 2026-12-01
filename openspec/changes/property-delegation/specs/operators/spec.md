## MODIFIED Requirements

### Requirement: Operator Signatures Are Checked
An `operator` function MUST be an extension or class/interface member named by a convention of this spec, without `compose`, a context parameter or default values (except `invoke`), with the parameters, receiver modes and result its convention states. Any other `operator` declaration MUST be rejected with `E4035`, whose message names the convention and the rule broken.

#### Scenario: Wrong shapes rejected
- **WHEN** a file declares `struct P : Copy { val x: Int }` and `operator fun P.plus(): P = this`, `operator fun P.compareTo(other: &P): Bool = true`, `operator fun P.size(): Int = 0`, `operator fun double(p: P): P = p`, `operator mut fun P.minus(other: P): P = other` and `operator fun P.times(k: Int = 2): P = this`
- **THEN** the type checker emits `E4035` for each: `plus` takes one parameter, `compareTo` returns `Int`, `size` is no operator convention, an operator function needs a receiver, arithmetic receivers are shared or consuming, and only `invoke` may have default values

#### Scenario: Wrong delegation operator shapes rejected
- **WHEN** a file declares `class D { operator fun getValue(thisRef: Any?): Int = 0; operator fun getValue(thisRef: Any?, prop: Int): Int = 0; operator fun setValue(thisRef: Any?, prop: KProperty<*>): Unit {} }`
- **THEN** the type checker emits `E4035` for each: `getValue` takes two parameters, `setValue` takes three, and the second parameter must be `KProperty<*>` or a supertype

### Requirement: The Shapes of the Conventions
Each convention MUST have this shape: `plus`, `minus`, `times`, `div`, `rem` one parameter, `unaryMinus` and `not` none, shared or consuming receiver; `compareTo` shared receiver, one parameter, result `Int`; `contains` shared receiver, one parameter, result `Bool`; `getValue` two parameters and `setValue` three, shared receiver or class/interface member, second parameter `KProperty<*>` or a supertype; `equals`, indexing, `invoke` and cursors as their requirements say.

#### Scenario: Accepted shapes
- **WHEN** a file declares `struct Money : Copy { val cents: Int }`, `struct Bag { val items: List<Money> }`, `operator fun Money.plus(other: Money): Money`, `operator consuming fun Bag.plus(other: Bag): Bag`, `operator fun Money.unaryMinus(): Money`, `operator fun Money.compareTo(other: &Money): Int` and `operator fun Bag.contains(m: &Money): Bool`, each with a body
- **THEN** the file typechecks without `E4035`

#### Scenario: Accepted delegation operator shapes
- **WHEN** a file declares `class Box(var v: Int) { operator fun getValue(thisRef: Any?, property: KProperty<*>): Int = v; operator fun setValue(thisRef: Any?, property: Any?, value: Int): String { v = value; return "ok" } }`
- **THEN** the file typechecks without `E4035`

## ADDED Requirements

### Requirement: A Property or a Local May Be Delegated
`val x by e` and `var x by e`, as a local declaration or a class property, MUST evaluate `e` once and keep it; a read of `x` MUST call the delegate's `getValue` and a write its `setValue`, found as operator functions are (members before extensions), with Kotlin's parameters.

#### Scenario: A state behind a local
- **WHEN** a composable declares `var count by remember { mutableStateOf(0) }`, shows `Text("$count")` and a button whose `onClick` is `{ count += 1 }`, and the button is clicked twice
- **THEN** the text shows `2`

#### Scenario: A delegate of the program's own
- **WHEN** `class Doubled(var raw: Int) { operator fun getValue(thisRef: Any?, property: KProperty<*>): Int = raw * 2; operator fun setValue(thisRef: Any?, property: KProperty<*>, value: Int) { raw = value } }` is declared and `var x by Doubled(1); x = 5; println(x)` runs
- **THEN** it prints `10`

#### Scenario: No operator
- **WHEN** `val x by 3` is checked
- **THEN** it is an error at the `by` that names `getValue` and the signature it looked for

#### Scenario: Member operator wins over extension
- **WHEN** a class declares `operator fun getValue(thisRef: Any?, property: KProperty<*>): Int = 1` and the file also declares an extension `operator fun D.getValue(thisRef: Any?, property: KProperty<*>): Int = 2`, and `val x by D()` runs
- **THEN** `x` evaluates to `1`

### Requirement: A Delegate Receives the Property's Name
The `property` argument of `getValue` and `setValue` MUST be an object whose `name` is the name of the delegated declaration, and passing it MUST allocate nothing.

#### Scenario: The name read
- **WHEN** a delegate's `getValue` returns `property.name` and `val title by it` is printed
- **THEN** it prints `title`

### Requirement: A Delegated Property Is Not a Stable Value
A test of a delegated property or local MUST NOT narrow its type, and a lambda that uses a delegated local MUST share the delegate with its scope.

#### Scenario: Shared through the delegate
- **WHEN** `var n by mutableStateOf(0); val bump = { n += 1 }; bump(); bump(); println(n)` runs
- **THEN** it prints `2`
