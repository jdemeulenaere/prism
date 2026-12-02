# Spec Delta: ownership

## ADDED Requirements

### Requirement: Function Values Are Shared, Not Moved
A consuming use of a value of function type MUST take a share of it, as for a class value, so the value stays usable. `E5001`, `E4017` and `E5005` MUST NOT name a function value, and `.clone()` on one MUST NOT be `E4018`: it gives the same value.

#### Scenario: A function value used after it was given away
- **WHEN** `fun store(f: () -> Int): Int = 1` is declared and `fun f(h: () -> Int): Int { store(h); val g = h; return h() + g() }` is checked
- **THEN** the file passes `prism check`

#### Scenario: A function value taken from a property
- **WHEN** `class Row(val onClick: () -> Unit)` is declared and `fun f(r: Row): () -> Unit = r.onClick` is checked
- **THEN** the file passes `prism check`, and `r.onClick` stays callable

### Requirement: A Captured Var That Is Assigned Again Is Shared
A local `var` that a closure owning its captures captures, and that is assigned after its declaration, MUST be one variable for the closure and its scope, as in Kotlin. It MUST be `E4028` only when its type has no word form (a struct, a payload enum, a `Heap<T>`), with help naming a class.

#### Scenario: A counter written by a kept lambda
- **WHEN** `fun counter(): () -> Int { var n = 0; return { n += 1; n } }` is declared and `fun main() { val next = counter(); println(next()); println(next()) }` runs with `--check-allocations`
- **THEN** it prints `1` and `2`, reports no live allocation and exits with status 0

#### Scenario: A struct variable written by a kept lambda rejected
- **WHEN** `struct P { val x: Int }` is declared and `fun f(): () -> Unit { var p = P(1); return { p = P(2) } }` is checked
- **THEN** the type checker emits `E4028` at the capture, with help naming a class

## MODIFIED Requirements

### Requirement: Built-In Copy Types
`Int`, `Double`, `Bool`, `Char`, `Unit`, `Nothing`, the built-in `Range` and shared borrows `&T` MUST be `Copy`, and `T?` MUST be `Copy` exactly when `T` is. A type parameter MUST be `Copy` exactly when it is bounded by `Copy`. `&mut T`, `String`, `Heap<T>`, `Rc<T>`, function types (composable or not), unbounded or `Clone`-bounded type parameters and type names with no declaration in scope MUST NOT be `Copy`.

#### Scenario: Copy built-ins as fields of a Copy struct
- **WHEN** `struct S : Copy { val a: Int, val b: Double, val c: Bool, val d: Char, val e: Unit, val r: Range, val n: Int? }` is declared
- **THEN** the declaration typechecks successfully

#### Scenario: String is move-only
- **WHEN** `struct User : Copy { val name: String }` is declared
- **THEN** the type checker emits `E4016` naming the field `name` and the type `String`

#### Scenario: Non-Copy built-ins rejected in a Copy declaration
- **WHEN** a `: Copy` struct declares a field of type `Heap<Int>`, `() -> Unit`, `compose () -> Unit` or `String?`
- **THEN** the type checker emits `E4016` naming that field

#### Scenario: Unknown type name is not Copy
- **WHEN** `struct Id : Copy { val v: UInt64 }` is declared and no struct or enum `UInt64` is in scope
- **THEN** the type checker emits `E4016` naming the field `v`

#### Scenario: Shared borrows are Copy
- **WHEN** a file declares `val LIMIT = 10`, `val REF: &Int = &LIMIT` and `fun f(): &Int = REF` at top level
- **THEN** the file typechecks successfully, because reading a `&Int` copies the borrow

#### Scenario: Copy-bounded type parameters are Copy
- **WHEN** `fun <T : Copy> get(x: &T): T = x` and `fun <T : Clone> take(x: &T): T = x` are checked
- **THEN** `get` typechecks successfully, copying `x` out of the borrow, and the type checker emits `E4017` for `take`

#### Scenario: Attached function values are copied, plain ones moved
- **WHEN** `fun keep(f: () -> Unit) {}` and `fun hold(f: () -> Unit) {}` are declared and `fun a(onClick: () -> Unit) { keep(onClick); keep(onClick) }` and `fun b(h: () -> Unit) { hold(h); hold(h) }` are checked
- **THEN** the borrow checker accepts `a` and `b`: a function value is not `Copy`, and giving it takes a share, so neither second use is `E5001`

### Requirement: Single-Owner Values Still Move
The move rules MUST keep applying to every type that is neither `Copy` nor shared: a struct or enum that is not `Copy`, a `List<T>` and a `Heap<T>`. A second use of such a value after a move MUST be `E5001`, taking one from a field, an element or a borrow MUST be `E4017`, and moving one while it is borrowed MUST be `E5005`, each with the notes and help its requirement gives. A function value is shared, and none of these names one.

#### Scenario: A struct holding a string still moves
- **WHEN** `struct User { val name: String }`, `struct Team { val lead: User }` and `fun take(u: User): Int = u.name.length` are declared, and `fun a(u: User): Int { val v = u; return take(u) }`, `fun b(t: &Team): User = t.lead` and `fun c(u: User): Int { val r = &u; val n = take(u); return n + r.name.length }` are checked
- **THEN** `a` is rejected with `E5001`, noting that `u` has type `User`, `b` with `E4017` for `t.lead`, and `c` with `E5005` for `u`

#### Scenario: A list of strings still moves
- **WHEN** `fun count(xs: List<String>): Int = xs.size` is declared and `fun f(): Int { val xs = listOf("a", "b"); val n = count(xs); return n + xs.size }` is checked
- **THEN** the borrow checker emits `E5001` for `xs`, noting that it has type `List<String>`

### Requirement: Closures That Own Their Captures Share Strings
A closure that owns its captures (`references`) MUST take a captured string as it copies a `Copy` value: a string reached from a `val` binding through `val` fields, or read through a shared reference, MUST be shared where the closure is built, and the binding MUST stay usable. `E4028` and `E5007` MUST NOT be reported for a capture because it is a string the builder does not own or reads through a reference. A reassigned `var` of type `String` lives in a shared cell.

#### Scenario: A stored closure keeps its string
- **WHEN** `struct Button { val onClick: () -> Int }`, `struct User { val name: String }` and `fun make(u: &User, r: &String, s: String): Button { val b = Button({ u.name.length + r.length + s.length }); println(s); return b }` are declared and `fun main() { val u = User(10.toString()); val b = make(u, 200.toString(), 3000.toString()); println(b.onClick()) }` runs with `--check-allocations`
- **THEN** stdout is `3000` and `9`, one per line, and the exit status is 0: the closure holds a reference to each of the three strings, and `s` stays usable after it is built

#### Scenario: An object expression shares a captured string
- **WHEN** `interface Greeter { fun greet(): String }` and `fun make(name: String): Greeter { val g = object : Greeter { override fun greet(): String = "hi " + name }; println(name); return g }` are declared and `fun main() { val n = 7.toString(); val g = make(n); println(g.greet()); println(n) }` runs with `--check-allocations`
- **THEN** stdout is `7`, `hi 7` and `7`, one per line, and the exit status is 0: the object holds a share of `name`, which stays usable, as an owning closure's capture does

#### Scenario: A var string is still not captured by value
- **WHEN** `struct Button { val onClick: () -> Int }` is declared and `fun f(): Button { var s = "a" + "!"; val b = Button({ s.length }); s = "bb" + "!"; return b }` runs with `fun main() { println(f().onClick()) }` under `--check-allocations`
- **THEN** stdout is `3` and the exit status is 0: `s` lives in a shared cell, so the closure sees the reassigned string and the overwritten string is released cleanly

#### Scenario: A string of an enclosing closure and of a default value
- **WHEN** `fun store(f: () -> Int): Int = f()`, `inline fun run(f: () -> Int): Int = f()` and `fun greet(s: &String): Int = s.length` are declared and `fun f(s: String): Int = run { store { greet(s) } }` and `fun g(a: String, p: () -> Int = { greet(a) }): Int = p()` are called by `fun main() { println(f("ab") + g("abc")) }` under `--check-allocations`
- **THEN** stdout is `5`, and the exit status is 0: each closure takes its own reference to the string, where it was `E4028`

### Requirement: Capturing by Value Moves the Binding
A closure that owns a capture (see `references`) MUST copy a `Copy` binding, take a share of an object (a class value, a string, a collection, a function value), and move any other binding into itself where the closure is built. A later use of a moved binding MUST be rejected with `UseAfterMove` (`E5001`), labelling the closure as where the value moved. A copied or shared binding MUST stay usable.

#### Scenario: Using a binding a closure took
- **WHEN** `struct Label { val text: String }`, `class Button(val onClick: () -> Int)` and `fun take(l: Label) {}` are declared and `fun f(l: Label): Button { val b = Button({ l.text.length }); take(l); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `l` in `take(l)`, with a related location at the closure labelled "value moved into closure here"

#### Scenario: A copied capture stays usable
- **WHEN** `class Button(val onClick: () -> Int)` is declared and `fun f(n: Int): Button { val b = Button({ n + 1 }); val m = n * 2; return b }` is checked
- **THEN** the file passes `prism check`

#### Scenario: Passing an owned function value moves it
- **WHEN** `fun store(f: () -> Int): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared, and `fun f(h: () -> Int): Int { store(h); return h() }`, `fun g(h: () -> Int): Int { run(h); return run(h) }` and `fun k(h: () -> Int): Int { val a = run { h() }; return a + run { h() } }` are checked
- **THEN** the borrow checker accepts the three: passing a function value shares it, and `k`'s closures share `h`

## REMOVED Requirements

### Requirement: Captures by Value Are Values the Closure Can Take
**Reason**: A closure that owns its captures shares a captured `var` through a cell and shares every object, so capturing a `var` or an enclosing closure's object is no longer an error; what is left of `E4028` is "A Captured Var That Is Assigned Again Is Shared".
**Migration**: Programs that copied a `var` into a `val` before a lambda may capture the `var` itself.
