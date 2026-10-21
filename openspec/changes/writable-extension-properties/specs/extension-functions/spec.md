## ADDED Requirements

### Requirement: Assigning an Extension Property Calls Its Setter
An assignment whose target resolves to a writable extension property (after fields and members) MUST call its setter with a shared borrow of the receiver and the value, checked against the setter's parameter type in a consuming position. A compound assignment MUST evaluate the receiver once, read through the getter, copying a `Copy` value out of a reference-typed property, and write through the setter. A safe-navigation target MUST call the setter only when the receiver is not `null`.

#### Scenario: A property written through its setter
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value) { n = value * 10 }` are declared and `fun main() { val c = Counter(0); c.count = 2; println(c.n); c.count += 1; println(c.n) }` runs
- **THEN** stdout is `20` and `210`, one per line

#### Scenario: A reference-typed property replaces its value
- **WHEN** `struct Box<T> { var stored: T }` and `var <T> Box<T>.value: &T get() = &stored set(value) { stored = value }` are declared and `fun main() { val b = Box("a"); b.value = "b" + "c"; println(b.value.length); val n = Box(1); n.value += 4; println(n.value) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `5`, one per line, and the exit status is 0

### Requirement: Setter Bodies Are Extension Bodies
A setter's body MUST be checked as the body of an extension function with a shared receiver, the property's type parameters and one parameter of the setter's type, returning `Unit`. It MUST NOT be a composable context, and a reload MUST swap an edited setter's body at its next call, as a function's.

#### Scenario: A setter writes var fields through its shared receiver
- **WHEN** `struct Named { val id: Int, var name: String }`, `var Named.title: String get() = name.clone() set(value) { name = value }` and `var Named.code: Int get() = id set(value) { id = value }` are checked
- **THEN** the type checker accepts `title` and emits `E4003` in the setter of `code`, because `id` is a `val` field

## MODIFIED Requirements

### Requirement: An Extension Property Read Calls Its Getter
A read of an extension property MUST call its getter with a shared borrow of the receiver, as a method call with a shared receiver does, and have the getter's result as its value; `value?.name` MUST have type `R?`. The getter's type parameters MUST be solved from the receiver's type arguments alone. Assigning a property without a setter MUST be `E4003` (it has no setter), assigning one with a setter MUST call the setter (extension-functions, "Assigning an Extension Property Calls Its Setter"), and calling it with parentheses MUST call the value read, as for a field.

#### Scenario: A generic extension property
- **WHEN** `struct Pair<T> { val a: T, val b: T }`, `val <T> Pair<T>.first: &T get() = &a` and `fun f(p: &Pair<String>): Int = p.first.length` are checked
- **THEN** the file typechecks, `p.first` having type `&String`, tied to `p` by the elision rules of a getter's shared receiver

#### Scenario: A property's value is the getter's result
- **WHEN** `struct Team { val members: List<String> }`, `val Team.first: String get() = members[0].clone()` and `val Team.names: List<String> get() = members.map { it.clone() }` are declared, with `import /prism/collections`, and `fun main() { val t = Team(listOf("ann", "bo")); val s = t.first; t.names.add("cy"); println(s + t.first); println(listOf(t).map { it.first }.size) }` runs with `--check-allocations`
- **THEN** stdout is `annann` then `1`, and the exit status is 0: each read is a temporary the caller owns, moved or changed without touching `t`

#### Scenario: Assigning an extension property rejected
- **WHEN** `struct Box : Copy { val w: Int }`, `val Box.twice: Int get() = w * 2` and `fun f() { var b = Box(1); b.twice = 4 }` are checked
- **THEN** the type checker emits `E4003` for the assignment, saying that `twice` has no setter

#### Scenario: Calling an extension property
- **WHEN** `struct Box : Copy { val w: Int }`, `val Box.twice: Int get() = w * 2` and `fun f(b: Box): Int = b.twice()` are checked
- **THEN** the type checker emits `E4004`, saying that `Int` cannot be called

