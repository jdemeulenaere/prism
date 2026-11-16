# Spec Delta: ownership

## ADDED Requirements

### Requirement: Consuming a String Takes a Share
A consuming position ("Consuming Positions") whose value is a place of type `String` or `String?` MUST take another reference to the string and leave the place initialized and usable: a local, a parameter, `this`, a field, a property, a list element, a top-level value, the referent of a reference, a pattern binding and a capture alike. A string that is not a place MUST be moved, as any temporary. `E5001`, `E4017` and `E5005` MUST NOT be reported for a value of type `String` or `String?`.

#### Scenario: Every consuming use leaves the string usable
- **WHEN** `struct Tag { val text: String }` and `fun take(s: String): Int = s.length` are declared and `fun main() { val s = 12.toString(); val t = s; var u = s; u = s; val g = Tag(s); val xs = listOf(s, s); println(take(s) + take(s) + t.length + u.length + g.text.length + xs[1].length) }` runs with `--check-allocations`
- **THEN** stdout is `12`, the exit status is 0, and one allocation holds the text for all of them

#### Scenario: A string taken from a field, an element, a reference and a top-level value
- **WHEN** `struct User { val name: String, val nick: String? }`, `val Greeting: String = "hi " + 1.toString()` and `fun pick(u: &User, r: &String, xs: &List<String>): String { val a = u.name; val b: String = r; val c = xs[0]; val d = u.nick ?: "none"; return a + b + c + d + Greeting }` are declared and `fun main() { val u = User("a", null); val xs = listOf("c"); println(pick(u, "b", xs)); println(u.name) }` runs with `--check-allocations`
- **THEN** stdout is `abcnonehi 1` and `a`, one per line, and the exit status is 0: none of the reads is a move out of where the string lives

#### Scenario: A string moved while borrowed is shared instead
- **WHEN** `fun take(s: String): Int = s.length` and `fun show(s: &String): Int = s.length` are declared and `fun main() { val s = 5.toString(); val r = &s; println(take(s) + show(r) + take(s)) }` runs with `--check-allocations`
- **THEN** stdout is `3`, and the exit status is 0

### Requirement: Cloning a String Is a Share
`s.clone()` on a `String` or a `String?` MUST be accepted and MUST give another reference to the same string, without allocating. A `String` MUST stay `Clone` and MUST NOT be `Copy`: a struct or enum holding one MUST NOT be declared `Copy` (`E4016`), and a string MUST satisfy a `Clone` bound and not a `Copy` bound.

#### Scenario: A clone allocates nothing
- **WHEN** `fun main() { val s = 1234.toString(); val t = s.clone(); val u = t.clone(); println("$s$t$u") }` runs under the allocation check
- **THEN** it prints `123412341234` and makes two allocations, the text of `s` and the template's result, and none is live afterwards

#### Scenario: A string under marker bounds
- **WHEN** `struct Pair : Copy { val name: String }`, `fun <T : Clone> twice(x: &T): T = x.clone()` and `fun <T : Copy> same(x: T): T = x` are declared and `fun a(s: String): String = twice(s)` and `fun b(s: String): String = same(s)` are checked
- **THEN** the type checker emits `E4016` for `Pair`, accepts `a`, and rejects `b`, saying that `String` is not `Copy`

### Requirement: Closures That Own Their Captures Share Strings
A closure that owns its captures (`references`) MUST take a captured string as it copies a `Copy` value: a string reached from a `val` binding through `val` fields, or read through a shared reference, MUST be shared where the closure is built, and the binding MUST stay usable. `E4028` and `E5007` MUST NOT be reported for a capture because it is a string the builder does not own or reads through a reference. A captured `var` local MUST still be `E4028`.

#### Scenario: A stored closure keeps its string
- **WHEN** `struct Button { val onClick: () -> Int }`, `struct User { val name: String }` and `fun make(u: &User, r: &String, s: String): Button { val b = Button({ u.name.length + r.length + s.length }); println(s); return b }` are declared and `fun main() { val u = User(10.toString()); val b = make(u, 200.toString(), 3000.toString()); println(b.onClick()) }` runs with `--check-allocations`
- **THEN** stdout is `3000` and `9`, one per line, and the exit status is 0: the closure holds a reference to each of the three strings, and `s` stays usable after it is built

#### Scenario: An object expression shares a captured string
- **WHEN** `interface Greeter { fun greet(): String }` and `fun make(name: String): Greeter { val g = object : Greeter { override fun greet(): String = "hi " + name }; println(name); return g }` are declared and `fun main() { val n = 7.toString(); val g = make(n); println(g.greet()); println(n) }` runs with `--check-allocations`
- **THEN** stdout is `7`, `hi 7` and `7`, one per line, and the exit status is 0: the object holds a share of `name`, which stays usable, as an owning closure's capture does

#### Scenario: A var string is still not captured by value
- **WHEN** `struct Button { val onClick: () -> Int }` is declared and `fun f(): Button { var s = "a"; val b = Button({ s.length }); s = "bb"; return b }` is checked
- **THEN** the type checker emits `E4028` for `s`, saying that the variable `s` cannot be captured by value, with help suggesting a `val`

#### Scenario: A string of an enclosing closure and of a default value
- **WHEN** `fun store(f: escaping () -> Int): Int = f()`, `fun run(f: () -> Int): Int = f()` and `fun greet(s: &String): Int = s.length` are declared and `fun f(s: String): Int = run { store { greet(s) } }` and `fun g(a: String, p: () -> Int = { greet(a) }): Int = p()` are called by `fun main() { println(f("ab") + g("abc")) }` under `--check-allocations`
- **THEN** stdout is `5`, and the exit status is 0: each closure takes its own reference to the string, where it was `E4028`

### Requirement: Single-Owner Values Still Move
The move rules MUST keep applying to every type that is neither `Copy` nor shared: a struct or enum that is not `Copy`, a `List<T>`, a `Heap<T>` and a function value. A second use of such a value after a move MUST be `E5001`, taking one from a field, an element or a borrow MUST be `E4017`, and moving one while it is borrowed MUST be `E5005`, each with the notes and help its requirement gives.

#### Scenario: A struct holding a string still moves
- **WHEN** `struct User { val name: String }`, `struct Team { val lead: User }` and `fun take(u: User): Int = u.name.length` are declared, and `fun a(u: User): Int { val v = u; return take(u) }`, `fun b(t: &Team): User = t.lead` and `fun c(u: User): Int { val r = &u; val n = take(u); return n + r.name.length }` are checked
- **THEN** `a` is rejected with `E5001`, noting that `u` has type `User`, `b` with `E4017` for `t.lead`, and `c` with `E5005` for `u`

#### Scenario: A list of strings still moves
- **WHEN** `fun count(xs: List<String>): Int = xs.size` is declared and `fun f(): Int { val xs = listOf("a", "b"); val n = count(xs); return n + xs.size }` is checked
- **THEN** the borrow checker emits `E5001` for `xs`, noting that it has type `List<String>`

## MODIFIED Requirements

### Requirement: Owning Closures Copy the Val Paths They Can
A closure that owns its captures MUST copy each captured path that has projections, where the closure is built, when its type is `Copy`, its binding is a `val`, it dereferences no `&mut` reference, and it reads only `val` fields, since any path may write a `var` field. Under the same conditions a string path MUST be shared there; a path read through an `Rc` before any `var` field MUST be shared instead. Otherwise the closure MUST own the path's whole binding, merged with its other paths.

#### Scenario: Copying a field leaves its binding usable
- **WHEN** `struct User { val id: Int, val name: String }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User) {}` are declared and `fun f(u: User): Button { val b = Button({ u.id + 1 }); take(u); return b }` is checked
- **THEN** the file passes `prism check`: the closure copies `u.id`, and `u` is moved only by `take(u)`

#### Scenario: A non-Copy field takes the whole binding
- **WHEN** `struct User { val id: Int, val tags: List<Int> }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User) {}` are declared and `fun f(u: User): Button { val b = Button({ u.tags.size + u.id }); take(u); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `u` in `take(u)`, with a related location at the closure labelled "value moved into closure here", because the closure owns the whole binding `u` for its path `u.tags`, and `u.id` with it

#### Scenario: A var field of a val binding is not copied
- **WHEN** `struct Counter { var n: Int, val label: String }` and `struct Button { val onClick: () -> Int }` are declared and `fun f(c: Counter): Button { val b = Button({ c.n }); println(c.label); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `c` in `c.label`: `c.n` is a `var` field, which a later write through `c` could change, so the closure owns the whole binding `c` rather than a copy that would not see the write

#### Scenario: A string field is shared and leaves its binding usable
- **WHEN** `struct User { val id: Int, val name: String }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User): Int = u.id` are declared and `fun f(u: User): Button { val b = Button({ u.name.length + u.id }); println(take(u)); return b }` is called by `fun main() { println(f(User(7, "abc")).onClick()) }` under `--check-allocations`
- **THEN** stdout is `7` and `10`, one per line, and the exit status is 0: the closure shares `u.name` and copies `u.id`, and `u` is moved only by `take(u)`

### Requirement: Consuming a Class Value Takes a Share
A consuming position ("Consuming Positions") whose value is a place of class type MUST take another reference to the object and leave the place initialized and usable: a local, a parameter, `this`, a property, a list element, a top-level value, the referent of a reference and a capture alike. A value of class type that is not a place MUST be moved, as any temporary. `E5001` and `E4017` MUST NOT be reported for a value of class type.

#### Scenario: Every consuming use leaves the binding usable
- **WHEN** `class Todo(val id: Int)`, `struct Row { val todo: Todo }`, `fun take(t: Todo): Int = t.id` and `fun main() { val t = Todo(1); val u = t; var v = t; v = t; val r = Row(t); val xs = listOf(t, t); println(take(t) + take(t) + u.id + v.id + r.todo.id + xs[1].id) }` run with `--check-allocations`
- **THEN** stdout is `6`, and the exit status is 0

#### Scenario: A class value taken from a field, an element, a reference and a top-level value
- **WHEN** `class Todo(val id: Int)`, `struct Row { val todo: Todo }`, `val First: Todo = Todo(1)` and `fun main() { val r = Row(Todo(2)); val xs = listOf(Todo(3)); val a = r.todo; val b = xs[0]; val ref: &Todo = &a; val c: Todo = ref; val d = First; println(a.id + b.id + c.id + d.id) }` run with `--check-allocations`
- **THEN** stdout is `8`, and the exit status is 0: none of the four is a move out of where the value lives

#### Scenario: A list of objects is still moved, and named as written
- **WHEN** `class Todo(val id: Int)`, `fun eat(todos: List<Todo>): Int = todos.size` and `fun main() { val todos = listOf(Todo(1)); println(eat(todos)); println(eat(todos)) }` are checked
- **THEN** the borrow checker emits `E5001` for `todos`, with the note `'todos' has type 'List<Todo>', which is not 'Copy'`: a diagnostic of any stage names a class as the program wrote it, never as the share it is lowered to

#### Scenario: The same uses of a string are still moves
- **WHEN** `struct Row { val name: String }` and `fun f(r: &Row): String = r.name` and `fun g(s: String): Int { val a = s; return s.length }` are checked
- **THEN** the file passes `prism check`: `r.name` and `s` are shared like class values (`Consuming a String Takes a Share`), and `s` stays usable after `val a = s`
