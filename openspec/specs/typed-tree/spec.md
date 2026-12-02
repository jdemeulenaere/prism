# Typed Tree Specification

## Purpose

The typed tree is the type checker's output for one file: every name resolved, every node typed, every call normalized and every implicit operation explicit, so that MIR lowering, borrow checking, code generation and the `compose fun` transform never re-derive a type-checking decision.

## Requirements

### Requirement: A Typed Tree for Every Checked File
Checking a file MUST produce a typed tree holding the file's declarations and one body per function and top-level `val`; a function's body also holds its parameters' default values. Every expression node MUST carry a type and the span of the source it stands for. The tree MUST be produced even when the file has type errors.

#### Scenario: Every node has a type and a span
- **WHEN** `fun f(a: Int): Int = a + 1` is checked
- **THEN** its typed tree holds a body for `f` whose value is an addition of type `Int` over the parameter `a` and the literal `1`, each node with type `Int` and the line and column where its source starts

#### Scenario: Tree for a file with type errors
- **WHEN** `fun f(): Int = nope + 1` is checked
- **THEN** the type checker emits `E4001`, and the typed tree still holds the body of `f`, with an error node of the error type for `nope`

#### Scenario: Default values belong to their function's body
- **WHEN** `fun f(a: Int, b: Int = a + 1): Int = b` is checked
- **THEN** the body of `f` holds the default value of `b`, an addition that reads the parameter binding `a`

### Requirement: No Error Nodes Without Type Errors
Where checking fails, the typed tree MUST hold an error node of the error type that keeps the nodes of the subexpressions that were checked. A file that typechecks successfully MUST have a typed tree with no error node and no node of the error type.

#### Scenario: Error node keeps what was checked
- **WHEN** `fun g(a: Int): Int = a` is declared and `fun f(): Int = g(1, 2)` is checked
- **THEN** the type checker emits `E4004`, and the call is an error node of the error type

#### Scenario: Error-free trees
- **WHEN** a file typechecks successfully
- **THEN** its typed tree contains no error node and no node of the error type

### Requirement: Locals Are Resolved to Bindings
Every parameter, local `val` or `var`, `for` variable, closure parameter and extension receiver (`this`) MUST be a binding of its body, with its name, type and mutability, and every use of a name that resolves to one MUST refer to that binding. Two declarations with the same name MUST be distinct bindings.

#### Scenario: Shadowing declarations are distinct bindings
- **WHEN** `fun f(a: Int): Int { val a = 2; return a }` is checked
- **THEN** the body of `f` has two bindings named `a`, the parameter and the local, and `return` reads the local

### Requirement: Declarations Are Resolved to Module-Qualified Paths
Every use of a top-level function, extension or `val`, of the file or of a direct import, MUST name the declaration by its path: the defining module, the receiver type for an extension, and the name. Every field MUST be named by its index in its struct, and every enum variant by its index in its enum.

#### Scenario: Imported function named by its module
- **WHEN** `models/user.prism` declares `public struct User { val name: String }` and `public fun greet(u: &User): String`, and a file importing `/models/user` declares `fun hello(u: &User): String = greet(u)`
- **THEN** the call in `hello` names its callee `models/user::greet`

#### Scenario: Extension named by its receiver type
- **WHEN** `struct User { val name: String }` and `fun User.shout(): String = name + "!"` are declared and `fun f(u: User): String = u.shout()` is checked
- **THEN** the call names its callee by the file's module, the receiver type `User` and the name `shout`, and the body of `shout` reads field 0 (`name`) of the dereferenced `this` binding

### Requirement: Implicit Conversions Are Explicit
Where a value fits its position only through assignability, as a `T` given for a `T?`, a `Nothing` value, or a `&mut T` given for a `&T`, the typed tree MUST wrap it in a coercion node of the type the position expects. In a tree without type errors, every node's type MUST equal the type its position expects.

#### Scenario: Value wrapped into a nullable
- **WHEN** a body runs `val x: Int? = 5`
- **THEN** the initializer is a coercion to `Int?` around the literal `5` of type `Int`

#### Scenario: Branches coerced to their join
- **WHEN** a body of `fun f(c: Bool): Int` runs `val y = if (c) 1 else null` and `val z: Int = if (c) 1 else return 0`
- **THEN** the binding `y` has type `Int?`, both branches of its `if` are coercions to `Int?`, and the `else` branch of the second `if` is a coercion of the `Nothing`-typed `return` to `Int`

### Requirement: Consumed Places Are Explicit Moves or Copies
Bindings, top-level values, field paths, dereferences, indices, payloads of nullables and temporaries MUST be place nodes. A place whose value is consumed (the `ownership` spec, "Consuming Positions") MUST be wrapped in a move, or in a copy when its type is `Copy`. A place used anywhere else MUST appear unwrapped, which means it is read in place.

#### Scenario: Move and copy of locals
- **WHEN** `fun f(s: List<Int>, n: Int) { val a = s; val b = n }` is checked
- **THEN** the initializer of `a` is a move of the binding `s`, and the initializer of `b` is a copy of the binding `n`

#### Scenario: Operands are read in place
- **WHEN** `fun f(s: String): Bool = s == "a"` is checked
- **THEN** the left operand of `==` is the binding `s` itself, neither moved nor copied

#### Scenario: Copy-out is a copy of a dereference
- **WHEN** `fun f(a: &Int): Int = a` is checked
- **THEN** the body's value is a copy of the dereference of the binding `a`

#### Scenario: Field access through references dereferences explicitly
- **WHEN** `struct User { val id: Int }` is declared and `fun f(u: &&User): Int = u.id` is checked
- **THEN** the body's value is a copy of field 0 of two dereferences of the binding `u`

### Requirement: Borrows Are Explicit
Every borrow MUST be a node over a place, recording whether it is shared or mutable and whether it was written (`&x`), implied by a reference parameter, implied by a method receiver, or made by a nullable conversion. A borrowed value that is not a place MUST be held in a temporary place, which lives until the end of the enclosing statement. Passing a `&mut` binding MUST be a mutable borrow of its dereference (a reborrow).

#### Scenario: Implicit argument borrow of a place
- **WHEN** `fun greet(n: &String): Int = 1` is declared and `fun f(name: String): Int = greet(name)` is checked
- **THEN** the argument is a shared argument borrow of the binding `name`

#### Scenario: Implicit argument borrow of a temporary
- **WHEN** `fun greet(n: &String): Int = 1` and `fun make(): String = "x"` are declared and `fun f(): Int = greet(make())` is checked
- **THEN** the argument is a shared argument borrow of a temporary holding the call of `make`

#### Scenario: Passing a mutable borrow reborrows it
- **WHEN** `struct User { var name: String }` and `fun touch(u: &mut User) {}` are declared and `fun f(m: &mut User) { touch(m); touch(m) }` is checked
- **THEN** each argument is a mutable argument borrow of the dereference of the binding `m`, and neither is a move

#### Scenario: Written borrow
- **WHEN** `struct User { val name: String }` is declared and a body of `fun f(u: User)` runs `val r = &u.name`
- **THEN** the initializer of `r` is a written shared borrow of field 0 of the binding `u`

### Requirement: Nullable Conversions Are Safe-Navigation Chains
A safe navigation MUST be a chain node whose body reads the payload of a nullable and which gives `null` when the nullable is `null`. A `?.` whose target is itself a safe navigation MUST join its chain, so that the payload it reads stays a place. Reading `&(T?)` as `(&T)?`, lending a `T?` place as `(&T)?`, and reading `(&T)?` as `T?` MUST each be such a chain, marked with the conversion it makes.

#### Scenario: Safe-navigation chain over a place
- **WHEN** `struct Team { val lead: User? }`, `struct User { val name: String }` and `fun User.greet(): Int = 1` are declared and `fun f(t: Team?): Int? = t?.lead?.greet()` is checked
- **THEN** the body's value is one chain whose body is the call of `greet` with a receiver borrow of the payload of field 0 of the payload of the binding `t`

#### Scenario: Lending a nullable place as an optional borrow
- **WHEN** `struct User { val nick: String? }` and `fun show(n: (&String)?): Int = 1` are declared and `fun f(u: User): Int = show(u.nick)` is checked
- **THEN** the argument is a chain marked as lending its contents, whose body is a shared borrow of the payload of field 0 of the binding `u`

#### Scenario: Copying out of an optional borrow
- **WHEN** `fun f(r: (&Int)?): Int? = r` is checked
- **THEN** the body's value is a chain marked as a copy-out, whose body is a copy of the dereference of the payload of the binding `r`

### Requirement: Calls Are Normalized
Every call MUST name its callee: a declaration path, a built-in function, or a function-typed value. Its arguments MUST be in parameter order, one per parameter, with an explicit default slot for an omitted parameter, and the call MUST record the source order in which its written arguments are evaluated and whether its callee is composable. Struct and variant constructions MUST be construction nodes with their fields in declaration order.

#### Scenario: Named arguments in parameter order
- **WHEN** `fun g(): Int = 1`, `fun h(): Int = 2` and `fun f(a: Int, b: Int = 2, c: Int = 3): Int = a` are declared and `fun k(): Int = f(c = g(), a = h())` is checked
- **THEN** the call's arguments are, in order, the call of `h`, a default slot, and the call of `g`, and its evaluation order is `c` then `a`

#### Scenario: Trailing lambda in parameter order
- **WHEN** `fun f(a: Int = 1, b: Int = 2, c: Int = 3, body: () -> Unit) { body() }` is declared and `fun k() { f(c = 4, a = 5) { } }` is checked
- **THEN** the call's arguments are, in order, the literal `5`, a default slot, the literal `4` and the closure, and its evaluation order is `c`, `a`, then `body`

#### Scenario: Composable calls are marked
- **WHEN** `compose fun Label() {}`, `fun log() {}` and `compose fun Screen() { Label(); log() }` are declared
- **THEN** the call of `Label` in `Screen` is marked composable, and the call of `log` is not

#### Scenario: Constructor fields in declaration order
- **WHEN** `struct User { val id: Int, val name: List<Int> }` is declared and `fun f(n: List<Int>): User = User(name = n, id = 1)` is checked
- **THEN** the body's value is a construction of `User` whose fields are the literal `1` and a move of `n`, in that order, with the evaluation order `name` then `id`

### Requirement: Receivers Are Explicit First Arguments
An extension call MUST be a call whose first argument is the receiver, passed as its mode decides: a shared or mutable receiver borrow of the place reached through every looked-through `&`, `&mut` and `Heap<T>` layer, or of a temporary; a move of a whole receiver; or a copy of the dereferenced receiver for a `Copy` receiver of a `consuming fun` reached through borrows.

#### Scenario: Mutable receiver borrow
- **WHEN** `struct Stack { var size: Int }` and `mut fun Stack.push(n: Int) { size = size + n }` are declared and a body runs `var v = Stack(0); v.push(1)`
- **THEN** the call's first argument is a mutable receiver borrow of the binding `v`, and its second the literal `1`

#### Scenario: Receivers are dereferenced to the extension's type
- **WHEN** `struct User { val name: String }` and `fun User.greet(): Int = 1` are declared and `fun f(r: &&User): Int = r.greet()` is checked
- **THEN** the call's first argument is a shared receiver borrow of two dereferences of the binding `r`

#### Scenario: Consuming receiver moves it
- **WHEN** `struct User { val name: String }`, `struct Account { val owner: User }` and `consuming fun User.toAccount(): Account = Account(this)` are declared and `fun f(u: User): Account = u.toAccount()` is checked
- **THEN** the call's first argument is a move of the binding `u`, and the construction in `toAccount` holds a move of `this`

#### Scenario: A safe call evaluates its arguments inside the chain
- **WHEN** `struct User { val name: String }`, `fun next(): Int = 1` and `fun User.greet(n: Int): Int = n` are declared and `fun f(u: User?): Int? = u?.greet(next())` is checked
- **THEN** the body's value is a chain whose body is the call of `greet`, with a receiver borrow of the payload of `u` and the call of `next` as arguments

### Requirement: Built-In Clone and Output Are Identified
The built-in `clone()` MUST be a call of the built-in clone function with a shared receiver borrow, never a call of a declaration. A call of `print` or `println` (see `type-system`) MUST be a call of the built-in print or print-line function, its argument copied out of references and boxes when `Copy` and borrowed when a `String`.

#### Scenario: Built-in clone
- **WHEN** `struct User { val name: String }` is declared and `fun f(u: &User): String = u.name.clone()` is checked
- **THEN** the body's value is a call of the built-in clone function whose receiver is a shared receiver borrow of field 0 of the dereferenced binding `u`

#### Scenario: Built-in output calls
- **WHEN** `fun f(r: &Int, s: String) { println(r); print(s) }` is checked
- **THEN** the body calls the built-in print-line function with a copy-out of the binding `r`, then the built-in print function with a shared argument borrow of the binding `s`

### Requirement: Built-In String and Scalar Members Are Identified
A string's `length` MUST be a call of the built-in length function, and a string's character `s[i]` a call of the built-in string-character function, each with a shared receiver borrow of the string, the latter also with the index. A scalar's `toString()` MUST be a call of its declaration in `/prism/core` (`prism/core::Int.toString`) with a shared receiver borrow, as any extension call with a shared receiver.

#### Scenario: Built-in string members
- **WHEN** `fun f(s: &String, n: Int): Char = s[n + s.length]` and `fun g(n: &Int): String = n.toString()` are checked
- **THEN** the body of `f` is a call of the built-in string-character function whose receiver is a shared receiver borrow of the dereferenced binding `s` and whose index adds `n` to a call of the built-in length function with a shared receiver borrow of the same place, and the body of `g` is a call of `prism/core::Int.toString` with a shared receiver borrow of the dereferenced binding `n`

#### Scenario: Built-in members through a box
- **WHEN** `fun f(h: Heap<Int>): String = h.toString()` and `fun g(s: Heap<String>) { println(s.length) }` are checked
- **THEN** the body of `f` is a call of `prism/core::Int.toString` with a shared receiver borrow of the dereferenced binding `h`, and the body of `g` calls the built-in length function with a shared receiver borrow of the dereferenced binding `s`

### Requirement: Ranges Are Range Nodes
A range `a..b` or `a..<b` MUST be a range node of the built-in `Range` type that records whether its end is included.

#### Scenario: Half-open range
- **WHEN** a body of `fun f(n: Int)` runs `for (i in 0..<n) {}`
- **THEN** the loop binds `i` and iterates a range node of type `Range` from the literal `0` to the binding `n`, with its end excluded

### Requirement: Control Flow Stays Structured
Blocks MUST keep their statements and tail value, and a block whose value is discarded MUST hold its last expression as a statement. `if`, `when`, `&&`, `||` and `?:` MUST stay structured nodes. A `when` MUST read its subject in place, resolve each pattern to a variant or struct pattern with one sub-pattern per payload or field, a wildcard, a binding, a value, a range or a condition, keep each branch's guard, and record whether it is exhaustive.

#### Scenario: A discarded tail becomes a statement
- **WHEN** `fun g(): Int = 1` is declared and `fun f() { g() }` is checked
- **THEN** the block of `f` has the call of `g` as an expression statement and no tail, and has type `Unit`

#### Scenario: Discarded branches hold their tails as statements
- **WHEN** `fun g(): Int = 1` is declared and a body of `fun f(c: Bool)` runs `if (c) { g() }` and `when { c -> { g() }; else -> {} }` as statements
- **THEN** the `then` branch of the `if` and each branch of the `when`, whose values are discarded, is a block of type `Unit` with no tail, the first two holding the call of `g` as an expression statement

#### Scenario: When patterns resolved to variants
- **WHEN** `enum Color { Red, Green }` is declared and `fun f(c: Color): Int = when (c) { Red -> 1; Green -> 2 }` is checked
- **THEN** the `when` reads the binding `c` in place, its patterns are variants 0 and 1 of `Color` without sub-patterns, and it is exhaustive

#### Scenario: Nested patterns and guards resolved
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `enum Event { Click(Point), Key(Char) }` are declared and `fun f(e: Event): Int = when (e) { Event.Click(Point(y = 0)) -> 0; Event.Click(Point(val x, _)) if x > 1 -> x; Event.Key -> 2; _ -> 3 }` is checked
- **THEN** the first pattern is variant 0 of `Event` holding a struct pattern of `Point` whose sub-patterns are a wildcard for `x` and the value `0` for `y`; the second holds a binding of `x` and a wildcard, and its branch has the guard `x > 1`; the third is variant 1 with a wildcard sub-pattern; the fourth is a wildcard

### Requirement: Loops and Jumps Are Resolved
`while`, `do`/`while` and `for` loops MUST be statements; a `for` loop MUST bind its variable as a binding of the body, hold its iterable and record how it iterates: over a range, held by value, or over a list, held as an explicit borrow of the list (shared or mutable) whose origin is the loop. Every `break` and `continue` MUST name the loop it leaves or continues.

#### Scenario: Break names the innermost loop
- **WHEN** a body runs `for (i in 0..<3) { while (true) { break } }`
- **THEN** the `break` names the `while` statement, not the `for` statement

#### Scenario: A loop over a list holds a borrow of it
- **WHEN** `fun f(xs: List<Int>) { var ys = listOf(1); for (x in xs) {}; for (y in &mut ys) {} }` is checked
- **THEN** the first loop iterates a list through a shared borrow of the binding `xs` whose origin is the loop and binds `x` of type `&Int`, and the second iterates through the written mutable borrow of `ys` and binds `y` of type `&mut Int`

### Requirement: Assignments Are Statements Over Places
An assignment MUST be a statement whose target is a place: a binding (re-pointing it when it is a reference), a field path, an element of a list, or a dereference for a write through a reference. Its value is consumed.

#### Scenario: Write through a reference
- **WHEN** `fun f(r: &mut Int) { *r = 5 }` is checked
- **THEN** the assignment's target is the dereference of the binding `r` and its value the literal `5`

#### Scenario: Re-pointing a reference variable
- **WHEN** a body of `fun f(a: Int, b: Int)` runs `var r = &a; r = &b`
- **THEN** the assignment's target is the binding `r` and its value a written shared borrow of the binding `b`

#### Scenario: Writing an element
- **WHEN** a body of `fun f(i: Int)` runs `var xs = listOf(1); xs[i] = 2`
- **THEN** the assignment's target is the index node of the binding `xs` by the binding `i`, and its value the literal `2`

### Requirement: Closures Record Their Captures
A closure MUST record its parameters as bindings, whether it is composable, and its captures: the paths its body uses of bindings of enclosing scopes (see `references`), each once, by binding in order of first use, each binding's in step order. Each capture MUST record whether the closure borrows, moves or copies it, and a closure owning a capture MUST record why: the position that makes it escape, or the assignment storing it outside a captured binding's block. A borrow's kind is not recorded.

#### Scenario: Captured bindings
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and a body of `fun g(a: Int, b: Int): Int` runs `return run { b + a + b }`
- **THEN** the closure captures `b` then `a`, each once, both borrowed

#### Scenario: Nested closures capture through their parent
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `fun g(a: Int): Int = run { run { a } }` is checked
- **THEN** both closures capture `a`

#### Scenario: Captures taken by value
- **WHEN** `fun greet(s: &List<Int>): Int = 1` is declared and `prism dump-typed-tree` runs on `fun f(s: List<Int>, n: Int): () -> Int { var count = 0; val h = { count += 1; greet(s) + n }; h(); return { greet(s) + n } }`
- **THEN** the closure `h` captures `count`, `s` and `n` borrowed, and the returned closure captures `s` moved and `n` copied, with the reason "returned here"

#### Scenario: Captured paths
- **WHEN** `struct Todo { val id: Int, val title: String }`, `struct P { var x: Int, var y: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(t: &Todo, r: &Int, n: Int): () -> Int { var p = P(1, 2); run { p.x += n; p.x }; return { t.id + r + n } }`
- **THEN** the first closure prints its captures as `borrow p.x` and `borrow n`, and the returned closure as `copy t.id`, `copy *r` and `copy n`, with the reason "returned here"

#### Scenario: Nested closures capture their children's paths
- **WHEN** `struct Todo { val id: Int, val title: String }`, `fun store(f: escaping () -> Int): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(t: &Todo): Int = run { store { t.id } }`
- **THEN** the outer closure captures the path `t.id` borrowed, and the inner one captures `t.id` copied, with the reason "passed to an escaping parameter here"

### Requirement: Widened Captures Record the Path They Widened
An owned capture of a whole binding that the closure uses only through paths it cannot copy (see `ownership`, "Owning Closures Copy the Paths They Can") MUST record the first such path and why it was not copied: its type is not `Copy`, its binding is a `var`, it dereferences a `&mut` reference, or it reads a `var` field through a reference. `prism dump-typed-tree` MUST print it after the capture.

#### Scenario: A capture widened for a non-Copy field
- **WHEN** `struct User { val id: Int, val name: List<Int> }` is declared and `prism dump-typed-tree` runs on `fun f(u: User): () -> Int = { u.name.size + u.id }`
- **THEN** the closure captures `u` moved, widened from the path `u.name`, whose type is not `Copy`, with the reason "returned here"

### Requirement: The Typed Tree Records Its File's Types
The typed tree MUST record every struct and enum known to its file (its own declarations, those its direct imports export, and the built-in `Range`) with its `Copy` or `Clone` marker and, when the file knows them, its fields or variants in declaration order. The text dump MUST list the imported ones.

#### Scenario: Imported types are recorded
- **WHEN** `models/user.prism` declares `public struct User : Clone { val name: String }` and a file importing `/models/user` declares `fun f(u: &User): Int = 1`
- **THEN** the file's typed tree records `models/user::User` as a `Clone` struct whose field 0 is `name` of type `String`, and `prism dump-typed-tree` lists it as an imported struct

### Requirement: Typed Tree Text Dump
`prism dump-typed-tree <file.prism>` MUST print the file's typed tree, checked against its direct imports' ABIs, as deterministic text: one node per line, children indented under their parent, each line giving the node's kind, its resolved names, its type and its line and column. With type errors it MUST print the tree, report the diagnostics, and exit with a failure status.

#### Scenario: Dumping a file
- **WHEN** `prism dump-typed-tree main.prism` runs twice on a file that typechecks successfully
- **THEN** it prints the same text both times and exits with status 0

#### Scenario: Dumping a file with type errors
- **WHEN** `prism dump-typed-tree main.prism` runs on `fun f(): Int = nope + 1`
- **THEN** it prints the typed tree, reports `E4001`, and exits with a failure status

#### Scenario: Dumping a file with a syntax error
- **WHEN** `prism dump-typed-tree main.prism` runs on a file that does not parse
- **THEN** it reports the `E2xxx` error, prints no tree, and exits with a failure status

### Requirement: Generic Declarations Record Their Type Parameters
Every generic function, extension, struct, enum, class and interface in the typed tree MUST record its type parameters, in order, with their bounds and, for a class or interface, their variance. Inside it, a type parameter MUST be a type of its own, distinct from every named type. Each generic struct and enum in the file's types MUST record its type parameters and marker parameters, and its fields or variants with the declared types.

#### Scenario: A generic function and struct in the tree
- **WHEN** `struct Box<T> : Copy { val v: T }` and `fun <T : Copy> wrap(x: T): Box<T> = Box(x)` are declared
- **THEN** the typed tree records `Box` with the type parameter `T` and the marker parameter `T`, and `wrap` with the type parameter `T` bounded by `Copy`, whose parameter `x` and construction of `Box<T>` are typed with that parameter, and `prism dump-typed-tree` prints `fun <T : Copy>` before the function's path

#### Scenario: A generic class in the tree
- **WHEN** `open class Entity(val id: Int)` and `class Repository<out T : Entity>(val first: T) { fun id(): Int = first.id }` are declared
- **THEN** the typed tree records `Repository` with the `out` type parameter `T` bounded by `Entity`, `prism dump-typed-tree` prints `class <out T : main::Entity>` before its path, and `first.id` reads `id` through a `coerce unbox` of `first` to `Entity`

### Requirement: Generic Calls Record Their Type Arguments
A call of a generic function or extension MUST record its type arguments, written or inferred, in declaration order, together with the callee's declared parameter types, so each argument's type is its declared parameter type with the type arguments substituted. A construction of a generic struct or variant MUST have the instantiated type, which gives its type arguments.

#### Scenario: Inferred type arguments are recorded
- **WHEN** `fun <T> id(x: T): T = x` and `struct Box<T>(val v: T)` are declared and `fun f(): Box<Int> = Box(id(1))` is checked
- **THEN** the call of `main::id` records the type argument `Int` and the declared parameter type `T`, its argument is the literal `1` of type `Int`, and the construction has type `Box<Int>`; `prism dump-typed-tree` prints the call as `main::id<Int>`

#### Scenario: Type arguments inside a generic body
- **WHEN** `fun <T> id(x: T): T = x` and `fun <U> twice(x: U): U = id(id(x))` are declared
- **THEN** both calls of `main::id` in `twice` record the type argument `U`, the type parameter of `twice`

### Requirement: Compound Assignments Are Statements Over Places
A compound assignment MUST be a statement recording its arithmetic operator, its target and its value. The target MUST be a place that appears once, read in place and then written; the value MUST be an operator operand of the target's type, read in place when it is a place and never consumed.

#### Scenario: Compound assignment of a local
- **WHEN** a body of `fun f(k: &Int)` runs `var n = 1; n += k`
- **THEN** the second statement is a compound assignment `+` whose target is the binding `n` and whose value is the dereference of the binding `k`, read in place

#### Scenario: Compound assignment through a reference
- **WHEN** `struct Counter { var count: Int }` is declared and `fun f(c: &mut Counter) { c.count *= 2 }` is checked
- **THEN** the statement is a compound assignment `*` whose target is field 0 of the dereference of the binding `c`, and whose value is the literal `2`

#### Scenario: String compound assignment reads its value in place
- **WHEN** `fun f(t: String) { var s = "a"; s += t }` is checked
- **THEN** the compound assignment `+` has the binding `s` as its target and the binding `t` itself as its value, neither moved nor copied

### Requirement: Pattern Bindings Record Their Mode
Each binding of a pattern MUST be a binding of the body, of kind pattern binding, recording its mode: a copy or a move of the part (the binding having the part's type), or a shared or mutable borrow of it (`&T` or `&mut T`). The patterns of one branch MUST share one binding per name.

#### Scenario: Binding modes in the tree
- **WHEN** `enum Msg { Text(String), Count(Int) }` is declared and `fun a(m: Msg): Int = when (m) { Msg.Text(val s) -> 1; Msg.Count(val n) -> n }` and `fun b(m: &Msg): Int = when (m) { Msg.Text(val s) -> 1; Msg.Count(val n) -> n }` are checked
- **THEN** in `a`, `s` is a moving binding of type `String` and `n` a copying binding of type `Int`; in `b`, `s` is a shared-borrow binding of type `&String` and `n` a copying binding of type `Int`

#### Scenario: Alternatives share a binding
- **WHEN** `enum Shape { Circle(Double), Square(Double) }` is declared and `fun f(s: Shape): Double = when (s) { Shape.Circle(val d), Shape.Square(val d) -> d }` is checked
- **THEN** both patterns bind the same binding `d`, which the branch body reads

### Requirement: Destructuring Declarations Are Statements
A destructuring declaration MUST be a statement of its block holding its value, read in place, and a struct pattern of the value's struct, whose sub-patterns are a binding for each named field and a wildcard for each other field, in declaration order.

#### Scenario: A destructuring statement
- **WHEN** `struct User { val name: String, val id: Int }` is declared and `fun f(u: User): Int { val (id as n, name) = u; return n }` is checked
- **THEN** the block of `f` starts with a destructuring statement reading `u` in place, whose struct pattern of `User` binds `name` by move and `n` by copy, in field order

### Requirement: Boxes Are Read Through Dereferences
Every implicit read through a `Heap<T>` MUST be explicit in the typed tree as a dereference of the box: a copy-out is a copy of a dereference, a box lending its contents to a reference parameter is a borrow of a dereference with origin argument, and a borrowed box converted to borrowed contents is a borrow of a dereference with origin conversion. No coercion node MUST convert one `Heap` type to another.

#### Scenario: Lending a box's contents
- **WHEN** `fun eval(e: &Int): Int = e` is declared and `fun f(h: Heap<Int>, r: &Heap<Int>): Int = eval(h) + eval(r)` is checked
- **THEN** the first argument is a shared argument borrow of the dereferenced binding `h`, and the second a shared argument borrow of the dereference of the dereferenced binding `r`

#### Scenario: Copying a box's contents out
- **WHEN** `fun f(h: Heap<Int>): Int = h` is checked
- **THEN** the body's value is a copy of the dereferenced binding `h`

### Requirement: Built-In Box Operations Are Identified
`Heap(value)` MUST be a call of the built-in heap-allocate function, with the contents' type as its type argument and the value consumed, and `h.unbox()` a call of the built-in unbox function with the box moved as its receiver. A `consuming fun` receiver reached through boxes MUST be wrapped in one unbox call per box.

#### Scenario: Built-in box operations
- **WHEN** `struct User { val name: String }` and `consuming fun User.close(): Int = 1` are declared, and `fun f(u: User): User = Heap(u).unbox()` and `fun g(h: Heap<User>): Int = h.close()` are checked
- **THEN** the body of `f` is a call of the built-in unbox function whose receiver is a call of the built-in heap-allocate function with type argument `User` and a move of the binding `u`, and the body of `g` calls `close` with a call of the built-in unbox function on a move of the binding `h` as its receiver

### Requirement: Templates Are Nodes Over Their Parts
A string template MUST be a template node of type `String` holding its parts in source order: each text run as its decoded text, and each other part as a value of type `String`, `Int`, `Double`, `Bool` or `Char` read in place, as an operand of an operator is. A part that is a place (a binding, a field, the referent of a reference or a box) MUST be that place, with no move or copy. `prism dump-typed-tree` MUST print the node as `template`, with its parts in order.

#### Scenario: A template over places
- **WHEN** `fun f(n: &Int, s: String): String = "n=$n, s=$s"` is checked
- **THEN** the body's value is a template node whose parts are the text `n=`, the dereferenced binding `n`, the text `, s=` and the binding `s`, with no move, copy or borrow node around either binding

### Requirement: Computed Template Parts Are Temporaries
A computed `String` part, including the result of the `toString()` call that gives a part its text form, MUST be a temporary. A part of type `Nothing` MUST be converted to `String`.

#### Scenario: A toString part is a call in a temporary
- **WHEN** `struct Point : Copy { val x: Int }`, `fun Point.toString(): String = "p"` and `fun f(p: Point, a: String, b: String): String = "$p ${a + b}"` are checked
- **THEN** the template's first value part is a temporary holding a call of `Point.toString` with a shared receiver borrow of the binding `p`, and its second a temporary holding the concatenation of `a` and `b`

### Requirement: Implicit Closure Parameters Are Locals
A closure's implicit `it` MUST be recorded as the closure's one parameter: a binding named `it`, of the expected parameter's type, marked as an implicit closure parameter, declared at the closure's `{`. Its uses MUST be ordinary uses of that binding, and nothing else in the tree MUST differ from the closure `{ it -> ... }`.

#### Scenario: Implicit parameter in the tree
- **WHEN** `fun apply(f: (Int) -> Int): Int = f(1)` is declared and `prism dump-typed-tree` runs on a file adding `fun g(k: Int): Int = apply { it + k }`
- **THEN** the closure lists the parameter `it`, the body's locals list `it` of type `Int` as an implicit closure parameter, the closure captures `k` only, and `it` in the body is a use of that local

### Requirement: Lambdas With a Receiver Bind It as Their First Parameter
A lambda with a receiver MUST record its receiver as its first parameter: a binding named `this`, of the receiver's parameter type (`&T` or `&mut T`), marked as a closure receiver, declared at the lambda's `{`, followed by its declared or implicit parameters. Uses of `this`, written or implicit, MUST be uses of that binding, and a closure nested in the lambda that uses it MUST capture it.

#### Scenario: A receiver lambda in the tree
- **WHEN** `struct Scope : Copy { val depth: Int }` and `fun nest(f: Scope.(Int) -> Int): Int = f(Scope(1), 2)` are declared and `prism dump-typed-tree` runs on a file adding `fun g(k: Int): Int = nest { depth + it + k }`
- **THEN** the closure lists the parameters `this` and `it`, the body's locals list `this` of type `&Scope` as a closure receiver and `it` of type `Int` as an implicit closure parameter, `depth` is field 0 of the dereferenced `this`, and the closure captures `k` only

### Requirement: Calls of Receiver Function Values Are Normalized
A call of a value of a receiver function type MUST be a call of that value whose first argument is the receiver, in each of its three forms: the written first argument of `f(r, a)`, the receiver borrow of `r.f(a)`, or a reborrow of the innermost `this` in `f(a)`.

#### Scenario: Receiver value calls in the tree
- **WHEN** `struct Scope : Copy { val depth: Int }` is declared and `prism dump-typed-tree` runs on a file adding `fun Scope.run(f: Scope.(Int) -> Int): Int { val s = Scope(2); return f(s, 1) + s.f(2) + f(3) }`
- **THEN** each of the three calls is a call of the parameter `f` with two arguments: a shared borrow of `s`, a shared receiver borrow of `s`, and a reborrow of the extension's `this`, each followed by the literal

### Requirement: Context Arguments Lead a Call's Arguments
A call of a function with a context parameter MUST start its arguments with the context argument, a shared borrow of its candidate's referent marked as the context, before the receiver and the other arguments. An extension with a context MUST be named by its module, receiver type, name and context type, dumped `<module>::<receiver>.<name>#context(<type>)`.

#### Scenario: A context call in the tree
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct RowScope : Copy {}`, `fun row(f: RowScope.() -> Modifier): Modifier = f(RowScope())` and `context(scope: RowScope) fun Modifier.weight(w: Double): Modifier = Modifier(w)` are declared and `prism dump-typed-tree` runs on a file adding `fun g(): Modifier = row { Modifier(0.0).weight(1.0) }`
- **THEN** the call names its callee `main::Modifier.weight#context(RowScope)`, with three arguments: the context, a shared borrow of the lambda's `this` referent; a shared receiver borrow of the temporary `Modifier(0.0)`; and the literal `1.0`

### Requirement: The Current Composer Is a Built-In Call
A call of `currentComposer()` of `/prism/compose/runtime` MUST be a call of its built-in, of type `Int`, with no argument.

#### Scenario: The current composer in the tree
- **WHEN** `compose fun C(): Int = currentComposer()` is checked with `import /prism/compose/runtime` and its typed tree dumped
- **THEN** the body is a call of the built-in `currentComposer` of type `Int`

### Requirement: Operator Uses Are Marked Calls
An operator use that calls an operator function MUST be a call of that function, normalized as an extension call (its receiver an explicit first argument, borrowed, moved or copied by its mode), marked with the operator it spells, which the dump shows (`call operator + main::Vector2.plus`). An ordering use MUST be the built-in comparison of that call with `0`, `!in` the negation of the `contains` call, and the call MUST record `a` as evaluated before the receiver for `in`.

#### Scenario: A marked operator call
- **WHEN** `struct Vector2 : Copy { val x: Int }` and `operator fun Vector2.plus(other: Vector2): Vector2 = other` are declared and `fun f(a: Vector2, b: Vector2): Vector2 = a + b` is checked
- **THEN** the body's value is a call of `plus` marked with the operator `+`, whose arguments are a shared receiver borrow of the binding `a` and a copy of the binding `b`

#### Scenario: An ordering use compares the call with zero
- **WHEN** `struct Version : Copy { val major: Int }` and `operator fun Version.compareTo(other: &Version): Int = major - other.major` are declared and `fun f(a: Version, b: Version): Bool = a < b` is checked
- **THEN** the body's value is the built-in `<` of a call of `compareTo` marked with `<` and the literal `0`

### Requirement: Equality Stays an Equality Node
`==` and `!=` MUST stay binary equality nodes over operands read in place whether or not the compared type has an `equals` operator: which comparison runs is the code generator's (`code-generation`), so a type's `equals` reaches nested and element comparisons through one rule.

#### Scenario: Equality of a type with equals
- **WHEN** `struct User { val id: Int }` and `operator fun User.equals(other: &User): Bool = id == other.id` are declared and `fun f(a: &User, b: &User): Bool = a == b` is checked
- **THEN** the body's value is a binary `==` whose operands are the dereferences of the bindings `a` and `b`, read in place

### Requirement: Index Places Through Accessors
An index of a type with index operators MUST be a call of the chosen `get` (shared or `mut`) with the target as its receiver and the indices in order. When `get` returns a borrow, the element MUST be the dereference of a temporary holding that call, a place, which a borrow of the element (whole or a part) reborrows. A write through `set` MUST be a call statement.

#### Scenario: Index places in the tree
- **WHEN** `struct Item { var count: Int }`, `struct Bag { var items: List<Item> }`, `operator fun Bag.get(index: Int): &Item = &items[index]` and `operator mut fun Bag.get(index: Int): &mut Item = &mut items[index]` are declared and `fun f(b: &mut Bag): Int { b[0].count = 1; val r: &Item = &b[1]; return b[2].count }` is checked
- **THEN** the assignment's target is field 0 of the dereference of a temporary holding a call of the `mut` `get` with a mutable receiver borrow of the dereferenced `b`; `r`'s initializer is a shared borrow of the dereference of a temporary holding a call of the shared `get`; and the result copies field 0 of the dereference of a temporary holding a call of the shared `get`

### Requirement: Compound Assignments Through Operator Functions
A compound assignment through an operator function MUST be a compound assignment statement recording the function as well as its operator, with the target appearing once. One through `get` and `set` MUST be a block of statements: a temporary per index, then the call of `set` whose value argument is the operator applied to `get`'s element and the value.

#### Scenario: A compound assignment recording its function
- **WHEN** `struct Vector2 : Copy { val x: Int }` and `operator fun Vector2.plus(other: Vector2): Vector2 = other` are declared and a body of `fun f(v: Vector2)` runs `var t = v; t += v`
- **THEN** the second statement is a compound assignment `+` through `plus` whose target is the binding `t` and whose value is a copy of `v`

### Requirement: Cursor Loops Record Their Protocol
A `for` loop over a cursor MUST record the iteration as a cursor loop naming its `iterator`, `hasNext` and `next` functions (the `mut` `next` when iterating `&mut`), the cursor's type and the element type, and MUST hold its iterable as a borrow whose origin is the loop, shared or mutable.

#### Scenario: A cursor loop in the tree
- **WHEN** the `Bag` cursor protocol of `operators` is declared and `fun f(b: &Bag) { for (item in b) {} }` is checked
- **THEN** the loop iterates by cursor through a shared borrow of the dereferenced binding `b` whose origin is the loop, naming `iterator`, `hasNext` and `next` of `Bag`, the cursor type `Int`, and binds `item` of type `&Item`

### Requirement: Extension Property Reads Are Calls
A read of an extension property written in Prism MUST be a call of its getter's declaration path, which names the receiver type and the property (`main::Box.area`), with the getter's type arguments solved from the receiver and one argument, the receiver borrowed shared as a method receiver is. `prism dump-typed-tree` MUST print it as any extension call.

#### Scenario: An extension property read in the typed tree
- **WHEN** `struct Box : Copy { val w: Int, val h: Int }` and `val Box.area: Int get() = w * h` are declared and `prism dump-typed-tree` runs on `fun f(b: &Box): Int = b.area`
- **THEN** the body of `f` is a call of `main::Box.area` whose receiver is a shared receiver borrow of the dereferenced binding `b`, and the body of the getter `main::Box.area` multiplies the fields `w` and `h` of `this`

### Requirement: Field Defaults in the Typed Tree
A struct item with field defaults MUST hold them as the defaults of its constructor: one parameter binding per field and one default slot per field, each default typed over the bindings of the earlier fields. A construction leaving out a field MUST hold an explicit default slot for it in its place among the fields, in declaration order, and its evaluation order MUST list only the written fields.

#### Scenario: A construction's default slot
- **WHEN** `prism dump-typed-tree` runs on a file declaring `struct Range2 { val start: Int, val end: Int = start + 10 }` and `fun f(): Range2 = Range2(1)`
- **THEN** the struct item prints the default of `end` as an addition of the binding `start` and `10`, and the construction in `f` prints the literal `1` for `start` and a default slot for `end`

### Requirement: Share Captures Are Recorded
A capture that an owning closure takes as a share MUST be recorded with the mode share and the path of the `Rc` it shares, and `prism dump-typed-tree` MUST print it as `share` followed by that path.

#### Scenario: A share capture in the tree
- **WHEN** `struct Todo { val title: String, var done: Bool }` and `struct Button { val onClick: () -> Unit }` are declared and `prism dump-typed-tree` runs on `fun f(t: Rc<Todo>, c: &Rc<Todo>): Button = Button({ t.done = c.done })`
- **THEN** the closure's captures print as `share t` and `share *c`, with the reason "stored in a field here"

### Requirement: Extension Property Writes Are Setter Calls
An assignment of a writable extension property MUST be a call of its setter's path, the property's with `#set` after its name (`main::Counter.count#set`), marked as an assignment, whose arguments are the receiver borrowed shared and the value. A compound assignment MUST be a block binding a shared borrow of the receiver to a local, then that call on the local with the getter's read of it combined with the value. `prism dump-typed-tree` MUST print the mark as `operator =`.

#### Scenario: A property write in the typed tree
- **WHEN** `struct Counter { var n: Int }` and `var Counter.count: Int get() = n set(value) { n = value }` are declared and `prism dump-typed-tree` runs on `fun f(c: &Counter) { c.count = 2; c.count += 1 }`
- **THEN** the first statement is `call operator = main::Counter.count#set` with a shared receiver borrow of the dereferenced `c` and the literal `2`, the second a block binding a borrow of the dereferenced `c` whose call of `main::Counter.count#set` adds `1` to a call of `main::Counter.count`, and the body of `main::Counter.count#set` assigns the parameter `value` to the field `n` of `this`

### Requirement: Kept Arguments and Captures Are Recorded
The typed tree MUST record, for each reference argument of a composable call, whether it is durable, passed through a share (with the `Rc` place shared) or moved into the composition, and for each capture of an owning lambda, whether it is copied, a share, a cell or moved. `prism dump-typed-tree` MUST print them (`durable`, `share`, `moved`; `copy`, `share`, `cell`, `move`). No capture of a lambda MUST be recorded as a pointer into the composition.

#### Scenario: A row's argument and its callback's captures
- **WHEN** `prism dump-typed-tree` runs on a file declaring `struct Todo { val id: Int, var done: Bool }`, `compose fun Row(t: &Todo, onClick: () -> Unit) { }` and `compose fun Rows(items: &SnapshotStateList<Rc<Todo>>) { for (t in items) { Row(t, onClick = { t.done = true; println(t.id) }) } }`
- **THEN** the first argument of `Row` is printed as `share`, and the closure's capture of `t` as `share`

#### Scenario: A callback captured by a callback
- **WHEN** `class Item(val id: Int)` is declared and `prism dump-typed-tree main.prism` runs on a file holding `compose fun Row(item: Item, onPick: (Int) -> Unit) { Button(onClick = { onPick(item.id) }) { Text("x") } }`
- **THEN** the lambda given to `onClick` records `share onPick` and `copy item.id`

### Requirement: Increments Are Compound Assignments
An increment whose value is discarded MUST be the compound assignment statement that `x += 1` or `x -= 1` is, with the literal `1`, or `1.0` for a `Double`, as its value. One whose value is used MUST be a block: for a postfix operator a binding of the target's value, the compound assignment, and a read of the binding as the block's value; for a prefix operator the compound assignment and a read of the target. Indices of the target are bound first, once each.

#### Scenario: A discarded increment
- **WHEN** `prism dump-typed-tree` runs on `fun f(xs: &mut List<Int>, i: Int) { var n = 0; n++; --n; xs[i]++ }` and on `fun g(xs: &mut List<Int>, i: Int) { var n = 0; n += 1; n -= 1; xs[i] += 1 }`
- **THEN** the body of `f` prints as the body of `g` does: three compound assignments of the literal `1`

#### Scenario: An increment used for its value
- **WHEN** `prism dump-typed-tree` runs on `fun f(xs: &mut List<Int>, i: Int): Int { var n = 0; val a = n++; val b = ++n; return a + b + xs[i + 1]-- }`
- **THEN** `n++` is a block binding `n`, adding `1` to `n` and giving the binding; `++n` a block adding `1` and reading `n`; and `xs[i + 1]--` a block that binds `i + 1` first and uses the binding as the index of both the read and the compound assignment

### Requirement: A Postfix Increment Through a Setter Writes the Value It Read
A postfix increment or decrement whose value is used and whose target is written through a setter or a `set` operator MUST be a block binding the target's value, calling the setter or `set` with the binding plus or minus the literal, and reading the binding, so that the getter or `get` is called once. A prefix one MUST stay the compound assignment and a read of the target.

#### Scenario: A postfix increment through a setter
- **WHEN** `prism dump-typed-tree` runs on `struct Counter { var count: Int }`, `var Counter.twice: Int get() = count * 2 set(value) { count = value / 2 }` and `fun f(c: &Counter): Int = c.twice++`
- **THEN** the body of `f` is a block binding the result of the getter's call, calling the setter with the binding plus `1`, and giving the binding: the getter is called once

### Requirement: Conversions to Any Are Box Coercions
Where a value of a type with a word form is given for an `Any` or an `Any?`, the typed tree MUST wrap it in a coercion node of kind box, printed `coerce box`, whose type is the expected one and whose value is consumed: a place is wrapped in a copy when its type is `Copy` and in a move otherwise. A `T` given for an `Any?` MUST be a box to `Any` inside a coercion to the nullable.

#### Scenario: A number and a share boxed
- **WHEN** `struct Todo { val id: Int }` and `fun show(x: Any) {}` are declared and `prism dump-typed-tree` runs on `fun f(d: Double, t: Rc<Todo>) { show(d); show(t) }`
- **THEN** the first argument is a `coerce box` of type `Any` around a copy of the binding `d`, and the second a `coerce box` of type `Any` around a move of the binding `t`

#### Scenario: A value boxed into a nullable word
- **WHEN** `prism dump-typed-tree` runs on `fun f(c: Char, n: Double?) { val a: Any? = c; val b: Any? = n }`
- **THEN** the initializer of `a` is a coercion to `Any?` around a `coerce box` of type `Any` around a copy of `c`, and the initializer of `b` is one `coerce box` of type `Any?` around a copy of `n`

### Requirement: Casts Are Unbox Coercions
`e as T` that is not a plain conversion MUST be a coercion node of kind unbox, printed `coerce unbox`, of type `T`, and `e as? T` one of kind unbox-or-null, printed `coerce unbox or null`, of type `T?`. Its operand MUST be read in place when the node's type is `Copy`, and consumed otherwise, a word place by a share. An `as` whose operand is assignable to `T` MUST be the node of that conversion alone.

#### Scenario: Casts in the dump
- **WHEN** `struct Todo { val id: Int }` is declared and `prism dump-typed-tree` runs on `fun f(x: Any, y: Any): Double? { val t = y as Rc<Todo>; val up = 1.5 as Any; return x as? Double }`
- **THEN** the initializer of `t` is a `coerce unbox` of type `Rc<main::Todo>` around a share of the binding `y`, the initializer of `up` is a `coerce box` around the literal, and the returned value is a `coerce unbox or null` of type `Double?` around the binding `x`, read in place

### Requirement: Type Tests Are Test Nodes
`e is T` MUST be a type-test node of type `Boolean`, printed `is` followed by the tested type, over the operand read in place, and `e !is T` the same node marked negated, printed `is not`. The tested type MUST be recorded resolved, with its nominal types qualified by their modules.

#### Scenario: Type tests in the dump
- **WHEN** `struct Todo { val id: Int }` is declared and `prism dump-typed-tree` runs on `fun f(x: Any, y: &Any?): Boolean = x is Rc<Todo> && y !is Char?`
- **THEN** the body is a conjunction of an `is Rc<main::Todo>` node over the binding `x` and an `is not Char?` node over the dereference of the binding `y`, both of type `Boolean` and both reading their operand in place

### Requirement: Smart Casts Are Place Nodes
A read that a fact narrows MUST be a smart cast node over the place it reads, with the narrowed type: for a null fact, a place of type `T?` read as `T`. The node MUST be a place when its operand is, so that a move, a copy or a borrow wraps it as any place, and it MUST appear only where the checker proved the fact. The place an assignment replaces and the operand of `&mut` MUST NOT be smart casts. The dump prints it as `smart cast`.

#### Scenario: A narrowed read in the tree
- **WHEN** `prism dump-typed-tree` runs on `struct User { val nick: String? }` and `fun f(u: User?): Int { if (u == null || u.nick == null) return 0; return u.nick.length }`
- **THEN** the operand of the second `==` is field 0 of a smart cast of the binding `u`, of type `User`, and the receiver of `length` is a smart cast, of type `String`, of field 0 of a smart cast of `u`

#### Scenario: A narrowed value consumed and lent
- **WHEN** `prism dump-typed-tree` runs on `fun size(s: &List<Int>): Int = s.size` and `fun f(s: List<Int>?): List<Int> { if (s == null) return listOf(1); val n = size(s); return s }`
- **THEN** the argument of `size` is a shared borrow of a smart cast of the binding `s`, and the returned value is a move of a smart cast of `s`

#### Scenario: An assignment target is not a smart cast
- **WHEN** `prism dump-typed-tree` runs on `fun f(a: String?) { var s = a; if (s != null) { s = null } }`
- **THEN** the assignment's target is the binding `s`, of type `String?`

#### Scenario: A tree without tests has no smart cast
- **WHEN** the typed tree of any fixture whose sources name neither `null` nor a nullable type is built
- **THEN** it holds no smart cast node, and it is the tree built before this requirement

### Requirement: Calls Name the Overload They Chose
A call of an overloaded function MUST name the chosen declaration by its path, which carries the function's parameter types when its name is overloaded (`main::area(Double)`), and MUST otherwise be the node a call of a name declared once is: normalized arguments, each written argument's node built once. A read of an overloaded name as a value MUST be a function reference of the chosen path. The path of a function whose name is declared once MUST NOT change.

#### Scenario: Overloads in the tree
- **WHEN** `prism dump-typed-tree` runs on `struct Shape { val side: Double }`, `fun area(r: Double): Double = r * r`, `fun area(s: &Shape): Double = s.side`, `fun one(): Int = 1` and `fun f(s: Shape): Double = area(2.0) + area(s)`
- **THEN** the items are `main::area(Double)`, `main::area(&Shape)`, `main::one` and `main::f`, the first call names `main::area(Double)`, and the second names `main::area(&Shape)` with a shared borrow of the binding `s` as its argument

#### Scenario: A constructor chosen among functions
- **WHEN** `prism dump-typed-tree` runs on `struct Color : Copy { val value: Int }`, `fun Color(red: Int, green: Int, blue: Int): Color = Color(red)` and `fun f(): Color = Color(1, 2, 3)`
- **THEN** the body of the function `main::Color(Int, Int, Int)` is a construction of `Color`, and the body of `f` a call of `main::Color(Int, Int, Int)`

### Requirement: The Typed Tree Records Classes
The typed tree MUST record each class its file declares or uses: its identity and its stored properties in declaration order, each with its name, mutability, declared type and whether it is stored in checked form (`classes`, "A Property Read Before Its Initialization"). A class type MUST be a type of its own in every node, printed as the class's name.

#### Scenario: A class type in a node
- **WHEN** `class Todo(val id: Int)` is declared and `prism dump-typed-tree` runs on `fun f(t: Todo?): Todo = t ?: Todo(0)`
- **THEN** the parameter local prints as `t: Todo?` and the function's result type as `Todo`, never as a share of a struct

### Requirement: Classes Are Dumped With Their Stored Properties
`prism dump-typed-tree` MUST print a class as `class <module>::<Name>` followed by one line per stored property, `property <index> val|var <name>: <type>`, with `checked` after a checked one, and no line for a computed property.

#### Scenario: Dumping a class
- **WHEN** `prism dump-typed-tree` runs on `class Todo(val id: Int, var title: String) { var done: Boolean = false; val next: Todo? = null; val label: Int get() = id }`
- **THEN** the dump holds `class main::Todo`, `property 0 val id: Int`, `property 1 var title: String checked`, `property 2 var done: Boolean` and `property 3 val next: Todo?`, and no property line for `label`

### Requirement: Shared Class Values Are Explicit
A consumed place of class type MUST be a share node over the place, of the class type, where a consumed place of another type is a move or a copy. A consumed temporary of class type MUST stay unwrapped. `prism dump-typed-tree` MUST print the node as `share`.

#### Scenario: A local consumed twice
- **WHEN** `class Todo(val id: Int)` and `fun take(t: Todo): Int = t.id` are declared and `prism dump-typed-tree` runs on `fun f(t: Todo): Int = take(t) + take(Todo(2))`
- **THEN** the first argument is a `share` of the local `t`, the second is the constructor call itself, and the dump holds no `move` of `t`

### Requirement: Property Accesses Are Fields of the Object
A read or write of a property with a default accessor MUST be a field node, by the property's index, over a dereference of the class value. A read of a checked property MUST be marked as checked unless the initialization pass proved it. A read of a property with a written getter MUST be a call of the getter, and an assignment to one with a written setter a call of the setter, each with the object as its first argument.

#### Scenario: Checked, proved and computed reads
- **WHEN** `prism dump-typed-tree` runs on `class Label(val text: String) { val size: Int = text.length; val twice: Int get() = size * 2; fun show(): Int = text.length + twice }`
- **THEN** the read of `text` in the initializer of `size` is a field of `this` without a check, the read of `text` in `show` is a checked field, and `twice` in `show` is a call of `main::Label.twice` with `this` shared as its argument

### Requirement: Paths Through Var Properties Hold a Temporary Share
A path that continues through a `var` property, a list element or a top-level value of class type MUST be a temporary holding a share of that value, on which the rest of the path is built (`references`, "Reading a Var Property of Class Type Holds No Access"). A path through a `val` property MUST be built in place.

#### Scenario: A path through a var property
- **WHEN** `class Todo(var title: String)` and `class Holder(var current: Todo, val first: Todo)` are declared and `prism dump-typed-tree` runs on `fun f(h: Holder): Int = h.current.title.length + h.first.title.length`
- **THEN** `h.current.title` reads `title` from a temporary holding a `share` of the field `current`, and `h.first.title` reads it through the field `first` in place

### Requirement: Constructors, Members and Accessors Are Bodies
Each constructor, member function, written getter and written setter of a class MUST be a body of the typed file, with the declaration path that names it: the constructor's is the class's own name, a member's has the class as its receiver, and a setter's is its property's with `#set`. A member's and an accessor's first parameter MUST be `this`, of the class type. A construction MUST be a call of the constructor.

#### Scenario: The bodies of a class
- **WHEN** `prism dump-typed-tree` runs on `class Counter(val step: Int) { var count: Int = 0; init { count = step }; fun inc() { count += step } }` and `fun make(): Counter = Counter(2)`
- **THEN** the dump holds the bodies `fun main::Counter(step: Int): Counter`, whose block creates the object, initializes `step` from its parameter and `count` with `0`, then assigns `count` in the `init` block and ends with `this`, and `fun main::Counter.inc(this: Counter)`, and `make` is a call of `main::Counter`

### Requirement: A Constructor's Body Follows Construction Order
A primary constructor's body MUST hold, in order: the creation of the object, bound to `this`; one write per constructor property; the property initializers as writes and the `init` blocks, in declaration order; and `this` as its result. A write the initialization pass proved to be a property's first MUST be marked as initializing.

#### Scenario: Initializing writes are marked
- **WHEN** `prism dump-typed-tree` runs on `class A(val x: Int) { var y: Int = 0; init { y = x; if (x > 0) { y = 2 } } }`
- **THEN** the writes of `x` and of `y` with `0` are marked as initializing, and the two assignments in the `init` block are not

### Requirement: Number Literals and Conversions in the Typed Tree
Every number literal node MUST have its number type, and an `Int` literal-only expression widened to an expected `Long` a number coercion around it. An operand converted for a mixed operation MUST be wrapped in a number coercion (`coerce number`) whose node has the type it is converted to, and a written conversion (`n.toLong()`) MUST be a call of the built-in `convertNumber` of the target type; both lower to one conversion (mir, "Number Conversions Are Rvalues").

#### Scenario: Literals and a converted operand
- **WHEN** `prism dump-typed-tree` runs on `fun f(n: Int): Long { val day: Long = 24 * 60; return n + day }`
- **THEN** both literals and their product have type `Int`, the product is wrapped in `coerce number` of type `Long`, and the sum has type `Long` with `n` wrapped in `coerce number` of type `Long`

#### Scenario: A written conversion is the same built-in
- **WHEN** `prism dump-typed-tree` runs on `fun f(n: Int): Long = n.toLong()`
- **THEN** the body is a call of `builtin convertNumber` of type `Long` on the binding `n`

### Requirement: The Typed Tree Records Hierarchies
A typed file MUST record, for each class it declares or uses, its superclass and the interfaces it implements, and for each interface its super-interfaces and members. A value of interface type MUST have that interface as its type on every node. `prism dump-typed-tree` MUST print a class's supertypes after its name, `class <module>::<Name> : <supertypes>`, an interface as `interface <module>::<Name>` followed by one line per member, and an interface type by its name.

#### Scenario: Dumping a small hierarchy
- **WHEN** `prism dump-typed-tree` runs on `interface Named { fun id(): Int }`, `open class Shape(val sides: Int)` and `class Circle : Shape(0), Named { override fun id(): Int = 1 }`
- **THEN** the dump holds `interface main::Named` with a line for `id(): Int`, `class main::Shape` and `class main::Circle : main::Shape, main::Named`, whose stored properties list is empty: `sides` belongs to `Shape`

### Requirement: Dispatched Calls Are Explicit
A call MUST name how its callee is found: a direct call names a declaration, as today; a call of an open member through a class type MUST be a virtual call naming the class, the member's position in its table and its declaration; a call through an interface type MUST be an interface call naming the interface, the position and the declaration. Reads and writes of open properties MUST be such calls of their accessors. The dump MUST print them `call virtual <path>` and `call interface <path>`.

#### Scenario: The three calls in a dump
- **WHEN** `interface Named { fun id(): Int }`, `open class Shape { open fun area(): Int = 0; open val sides: Int = 0; fun fixed(): Int = 1 }` and `fun f(s: Shape, n: Named): Int = s.area() + s.sides + s.fixed() + n.id()` are declared and `prism dump-typed-tree` runs
- **THEN** the body of `f` holds `call virtual main::Shape.area`, `call virtual main::Shape.sides`, `call main::Shape.fixed` and `call interface main::Named.id`

### Requirement: Conversions Between Class and Interface Types Are Nodes
A value of class type used as a superclass MUST be under an upcast coercion to that class, printed `upcast`; used as an interface or as `Any`, under the box coercion; and a member found in a supertype MUST be accessed on the receiver converted to that supertype. A read narrowed by a type fact MUST be the smart cast node over its place, typed with the narrowed type.

#### Scenario: An inherited property and a narrowed read
- **WHEN** `open class Shape(val sides: Int)`, `class Circle(val r: Int) : Shape(0)` and `fun f(c: Circle, s: Shape): Int = c.sides + (if (s is Circle) s.r else 0)` are declared and `prism dump-typed-tree` runs
- **THEN** `c.sides` is the field `sides` of the dereference of an `upcast` of `c` to `Shape`, and `s.r` the field `r` of the dereference of a `smart cast` of `s` to `Circle`

### Requirement: Object Expressions Are Classes With Capture Properties
An object expression MUST be recorded as a final class named `<enclosing body's path>#object<index>`, in order of appearance in that body, with its supertypes, its members as bodies, and one hidden `val` property per capture, in capture order, each with the mode of a capture of a closure that owns its captures. The expression MUST be a construction of that class whose arguments are the captured values. The dump MUST print each capture property as `capture <index> <path>: <type>` with its mode.

#### Scenario: Dumping an object expression
- **WHEN** `interface Listener { fun fire(): Int }`, `class Counter { var n: Int = 0 }` and `fun make(c: Counter, step: Int): Listener = object : Listener { override fun fire(): Int { c.n += step; return c.n } }` are declared and `prism dump-typed-tree` runs
- **THEN** the dump holds `class main::make#object0 : main::Listener` with `capture 0 c: Counter shared` and `capture 1 step: Int copied`, the body `main::make#object0.fire`, and in `make` a construction of that class boxed to `Listener`

### Requirement: Shared Strings Are Explicit
A place of type `String` or `String?` whose value is consumed ("Consumed Places Are Explicit Moves or Copies") MUST be wrapped in a share node, never in a move or a copy, and the dump MUST print it as `share`. A string read through a reference where a `String` is expected MUST be a share of the dereferenced place. A consumed string that is not a place MUST appear unwrapped.

#### Scenario: Shares of string places
- **WHEN** `struct User { val name: String }` and `fun f(u: &User, r: &String, s: String): String { val a = u.name; val b: String = r; val c = s; return a + b + c + "!" }` are dumped with `prism dump-typed-tree main.prism`
- **THEN** the initializers of `a`, `b` and `c` are `share` nodes over `(*u).name`, `*r` and `s`, the operands of `+` are places read in place, and no node is a `move` of a string

### Requirement: A For Loop Over a String Is Marked
A `for` statement over a string MUST record that it iterates a string, as it records a range, a list or a cursor, with its loop variable a local of type `Char`; the dump MUST print the kind.

#### Scenario: The iteration kind of a string loop
- **WHEN** `fun f(s: String) { for (c in s) { } }` is dumped with `prism dump-typed-tree main.prism`
- **THEN** the `for` statement is printed as iterating a string, and `c` has type `Char`

### Requirement: Type-Parameter Positions Are Crossed by Coercions
Where a value is given to a parameter, property or result that a member of a class or interface declares with one of its type parameters, the typed tree MUST wrap it in a box coercion to the word, and where such a position is read into one of another type, in an unbox coercion to that type. A call MUST keep the member's declared types; a word given to a word needs none.

#### Scenario: A box of a number in the tree
- **WHEN** `class Box<T>(var value: T)` is declared and `fun f(b: Box<Int>): Int { b.value = 2; return b.value + 1 }` and `fun <U> g(b: Box<U>): U = b.value` are checked
- **THEN** in `f` the assigned value is a `coerce box` of type `Any?` around the literal `2` and the read a `coerce unbox` of type `Int` around the property `value` of `b`, and in `g` the read is a `coerce unbox` of type `U`, which each instance of `g` resolves

### Requirement: Overrides Take Their Parameters in the Overridden Member's Form
An override of a member whose introducing declaration gives a parameter or the result a type parameter MUST take that parameter, and give that result, as a word, and MUST bind each written parameter to a local of its written type, unboxed on entry; a call of the override through its own class MUST box as a call through the supertype does.

#### Scenario: An override of a generic member
- **WHEN** `class Descending : Comparator<Int> { override fun compare(a: Int, b: Int): Int = b - a }` and `fun f(d: Descending): Int = d.compare(1, 2)` are checked and `prism dump-typed-tree` runs
- **THEN** the function `main::Descending.compare` takes two parameters of type `Any?` and binds `a` and `b` as `Int` locals initialized by `coerce unbox`, and the call in `f` gives `coerce box` of `1` and of `2`

### Requirement: For Loops Record Their Protocol
A `for` loop over a type with Kotlin's iteration protocol MUST record the `iterator`, `hasNext` and `next` calls it makes and the variable's type, and whether its iterable's static type admits the `ArrayList` form; `prism dump-typed-tree` MUST print them on the loop.

#### Scenario: A loop over a list in the dump
- **WHEN** `prism dump-typed-tree` runs on `fun f(xs: List<Int>) { for (x in xs) println(x) }`
- **THEN** the loop prints its protocol calls of `Iterable.iterator`, `Iterator.hasNext` and `Iterator.next`, the variable of type `Int` and the `ArrayList` form

### Requirement: Vararg Arguments Build a List
A call's argument for a vararg parameter MUST be a call of the built-in `varargList` whose arguments are the elements' words (box coercions to `Any?`) in source order, of type `List<E>`, or the built-in `varargSpread` of a spread's collection (as a `Collection<E>`); its evaluation order MUST place the vararg at its first element's position, or, with no element, after the written arguments before it.

#### Scenario: A vararg argument in the dump
- **WHEN** `prism dump-typed-tree` runs on `fun f(vararg xs: Int) {}` and `fun g() { f(1, 2) }`
- **THEN** `f`'s argument is a call of the built-in `varargList` with the literals `1` and `2` boxed to `Any?`, of type `List<Int>`

### Requirement: Throw Nodes
A `throw e` expression MUST appear in the typed tree as a `Throw` node of type `Nothing` holding its checked operand expression and source span.

#### Scenario: Throw node in the typed tree
- **WHEN** `prism dump-typed-tree` runs on `import /prism/core/exceptions` and `fun main() { throw IllegalStateException("boom") }`
- **THEN** the dump shows a `throw` expression of type `Nothing` over the constructor call

### Requirement: Try Nodes
A `try`/`catch`/`finally` expression MUST appear in the typed tree as a `Try` node holding its body block, its `catch` clauses (each with its bound local, target class type, and block), and its optional `finally` block.

#### Scenario: Try node in the typed tree
- **WHEN** `prism dump-typed-tree` runs on a function containing `try { 1 } catch (e: Exception) { 0 } finally { }`
- **THEN** the dump shows the `try` body, the `catch` clause binding `e` of type `Exception`, and the `finally` block

### Requirement: Delegated Locals and Properties in the Typed Tree
A delegated local MUST appear in the typed tree as a hidden local initialized by the delegate expression, with each read lowered to the resolved `getValue(null, property)` call and each write (including compound assignments and `++`/`--`) lowered to `setValue(null, property, value)` passing a static `KProperty` operand. A delegated class property MUST have a hidden stored property and synthesized getter (and setter for `var`) calling `getValue`/`setValue` with `this`.

#### Scenario: Delegated local read and write in the typed tree
- **WHEN** `prism dump-typed-tree` runs on `fun f() { var x by mutableStateOf(1); x = x + 1 }`
- **THEN** the tree declares the hidden delegate local initialized by `mutableStateOf(1)`, reads `x` via `State.getValue(null, kproperty("x"))`, and writes `x` via `MutableState.setValue(null, kproperty("x"), ...)`

### Requirement: Lambdas Record Their Kind and Their Cells
The typed tree MUST record whether each lambda borrows its captures (the argument of an inline parameter) or owns them, and, for each local `var` an owning lambda captures and that is assigned after its declaration, that the variable is a cell. `prism dump-typed-tree` MUST print the kind (`borrowing`, `owning`) and `cell` on such a variable and on its captures.

#### Scenario: A counter's variable is a cell
- **WHEN** `prism dump-typed-tree main.prism` runs on a file holding `fun counter(): () -> Int { var n = 0; return { n += 1; n } }`
- **THEN** it prints `n` as a `cell`, and the lambda as `owning` with the capture `cell n`
