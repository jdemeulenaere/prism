# Spec Delta: typed-tree

## ADDED Requirements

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

## MODIFIED Requirements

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
