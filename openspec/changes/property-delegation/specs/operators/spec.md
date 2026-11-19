## ADDED Requirements

### Requirement: A Property or a Local May Be Delegated
`val x by e` and `var x by e`, as a local declaration or a class property, MUST evaluate `e` once and keep it; a read of `x` MUST call the delegate's `getValue` and a write its `setValue`, found as operator functions are, with Kotlin's parameters.

#### Scenario: A state behind a local
- **WHEN** a composable declares `var count by remember { mutableStateOf(0) }`, shows `Text("$count")` and a button whose `onClick` is `{ count += 1 }`, and the button is clicked twice
- **THEN** the text shows `2`

#### Scenario: A delegate of the program's own
- **WHEN** `class Doubled(var raw: Int) { operator fun getValue(thisRef: Any?, property: KProperty<*>): Int = raw * 2; operator fun setValue(thisRef: Any?, property: KProperty<*>, value: Int) { raw = value } }` is declared and `var x by Doubled(1); x = 5; println(x)` runs
- **THEN** it prints `10`

#### Scenario: No operator
- **WHEN** `val x by 3` is checked
- **THEN** it is an error at the `by` that names `getValue` and the signature it looked for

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
