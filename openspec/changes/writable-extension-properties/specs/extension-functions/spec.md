## ADDED Requirements

### Requirement: Assigning an Extension Property Calls Its Setter
An assignment whose target resolves to a writable extension property (after fields and members) MUST call its setter with a shared borrow of the receiver and the value, checked against the setter's parameter type in a consuming position. As for any assignment, the value MUST be evaluated, and its accesses ended when its type holds no borrow, before the setter runs. A safe-navigation target (`r?.name = v`) MUST stay `E2001`, as for a field.

#### Scenario: A property written through its setter
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value) { n = value * 10 }` are declared and `fun main() { val c = Counter(0); c.count = 2; println(c.n); c.count += 1; println(c.n) }` runs
- **THEN** stdout is `20` and `210`, one per line

#### Scenario: A reference-typed property replaces its value
- **WHEN** `struct Box<T> { var stored: T }` and `var <T> Box<T>.value: &T get() = &stored set(value) { stored = value }` are declared and `fun main() { val b = Box("a"); b.value = "b" + "c"; println(b.value.length); val n = Box(1); n.value += 4; println(n.value) }` runs with `--check-allocations`
- **THEN** stdout is `2` and `5`, one per line, and the exit status is 0

#### Scenario: A property assigned through a share
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value) { n = value }` are declared and `fun main() { val a = Rc(Counter(0)); val b = a.clone(); b.count = 4; a.count += 1; println(b.count) }` runs with `--check-allocations`
- **THEN** stdout is `5`, and the exit status is 0

#### Scenario: A setter called while a getter's borrow is held
- **WHEN** the `Box<T>` and `value` above are declared and `fun main() { val b = Box("a"); val held = b.value; b.value = "b"; println(held) }` runs
- **THEN** stderr is `panic: field accessed while borrowed` and the location of the write in the setter, and the exit status is 101: the setter would free the string `held` borrows

### Requirement: Compound Assignments of Properties Read Then Write
A compound assignment of a writable extension property MUST evaluate its receiver once, call the getter, copying a `Copy` value out of a reference-typed property, apply the operator, and call the setter with the result. The getter's accesses MUST end before the setter runs when the result holds no borrow.

#### Scenario: A compound assignment through a getter lending a guarded field
- **WHEN** the `Box<T>` and `value` above are declared and `fun main() { val b = Box("a"); b.value += "b"; b.value += b.value; println(b.value) }` runs with `--check-allocations`
- **THEN** stdout is `abab`, and the exit status is 0

#### Scenario: A compound assignment evaluates its receiver once
- **WHEN** `struct Counter { var n: Int }`, `var Counter.count: Int get() = n set(value) { n = value }` and `fun pick(c: &Counter): &Counter { println("pick"); return c }` are declared and `fun main() { val c = Counter(1); pick(c).count += 2; println(c.n) }` runs
- **THEN** stdout is `pick` and `3`, one per line

### Requirement: Setter Bodies Are Extension Bodies
A setter's body MUST be checked as the body of an extension function with a shared receiver, the property's type parameters and one parameter of the setter's type, returning `Unit`; a parameter type written in `set(value: T)` other than that type MUST be `E4002`. A setter is not a composable context, and a reload MUST swap an edited setter's body at its next call, as a function's.

#### Scenario: A setter writes var fields through its shared receiver
- **WHEN** `struct Named { val id: Int, var name: String }`, `var Named.title: String get() = name.clone() set(value) { name = value }` and `var Named.code: Int get() = id set(value) { id = value }` are checked
- **THEN** the type checker accepts `title` and emits `E4003` in the setter of `code`, because `id` is a `val` field

#### Scenario: A setter parameter of another type rejected
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value: String) { }` are checked
- **THEN** the type checker emits `E4002` for the parameter's type, saying that the setter of `count` takes an `Int`

#### Scenario: A setter edit reaches the next assignment
- **WHEN** `struct Counter { var n: Int }`, `var Counter.count: Int get() = n set(value) { n = value }` and `fun main() { val c = Counter(0); var i = 0; while (i < 4) { c.count = i; println(c.n); i += 1 } }` run under the script `after line 2: edit main.prism main.prism.v2`, where `main.prism.v2` declares the setter `set(value) { n = value * 10 }` and the same `main`
- **THEN** stdout holds `0`, `1`, `20` and `30`, and the exit status is 0: a setter is a function with a slot, swapped at its next call

## MODIFIED Requirements

### Requirement: An Extension Property Read Calls Its Getter
A read of an extension property MUST call its getter with a shared borrow of the receiver, as a method call with a shared receiver does, and have the getter's result as its value; `value?.name` MUST have type `R?`. The getter's type parameters MUST be solved from the receiver's type arguments alone. Assigning a property without a setter MUST be `E4003` (it has no setter, with help naming `set(value)`), assigning one with a setter MUST call the setter (extension-functions, "Assigning an Extension Property Calls Its Setter"), and calling it with parentheses MUST call the value read, as for a field.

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

