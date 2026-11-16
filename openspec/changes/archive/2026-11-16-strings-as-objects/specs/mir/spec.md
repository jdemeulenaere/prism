# Spec Delta: mir

## ADDED Requirements

### Requirement: Sharing a String Is One Statement
A consuming use of a place of type `String` or `String?` MUST lower to one share rvalue of that place, printed `share <place>`, which ends no block and leaves the place initialized; a temporary of string type MUST be moved. A binding of string type MUST be dropped where its scope ends on every path, with no drop flag: no path moves out of it.

#### Scenario: A string used twice
- **WHEN** `fun take(s: String): Int = s.length` and `fun f(s: String): Int { val t = s; return take(s) + take(t) }` are declared and `prism dump-mir --elaborated main.prism` runs
- **THEN** the body of `f` assigns `t` from `share s`, passes `share s` and `share t` to the two calls, and drops `t` and `s` once each before it returns, with no drop flag

### Requirement: A Borrow of a Var String Field Borrows a Temporary Share
A shared borrow of a place whose last field is a `var` field of string type MUST lower to a share of that place into a temporary and a borrow of the temporary, with no access statement; the temporary MUST be dropped where the access of a guarded field would end. A write of such a field MUST be a plain assignment followed by the drop of the old value, with no access statement.

#### Scenario: A var string field lent and written
- **WHEN** `struct Holder { var name: String }` and `fun show(text: &String) {}` are declared and `fun f(h: &Holder) { show(h.name); h.name = "new" }` is dumped with `prism dump-mir main.prism`
- **THEN** the body shares `(*h).name` into a temporary, passes a borrow of the temporary to `show`, drops the temporary after the call, and assigns `(*h).name` with no `access begin` or `access end` statement

### Requirement: A For Loop Over a String Walks Its Units by Index
A `for` loop over a string MUST lower to a share of the string into a temporary, a read of its length, and a loop over the indices from 0 to the length that reads each unit with the built-in string-character call on the temporary, which is dropped after the loop on every exit.

#### Scenario: A loop over a string
- **WHEN** `fun f(s: &String): Int { var n = 0; for (c in s) { if (c == 'a') { n += 1 } }; return n }` is dumped with `prism dump-mir main.prism`
- **THEN** the body shares `*s` into a temporary before the loop, reads the temporary's length once, calls the string-character function with the temporary and the index in the loop, and drops the temporary after it

## MODIFIED Requirements

### Requirement: Composable Calls Keep What They Pass
In composed MIR, a call of a composable MUST be preceded, for each argument moved into the composition, by an operation keeping the value in the group open at the call and giving its kept address, and, for each argument passed through a share, by an operation keeping the share and giving the contents' address; the call MUST pass those addresses, with the caller's bits saying different for a moved value the operation did not keep. A closure given to a composable MUST be kept the same way.

#### Scenario: A template and a closure kept for a call
- **WHEN** `compose fun Button(label: &String, onClick: &() -> Unit) { }` is declared and `prism dump-mir --composed` runs on `compose fun Screen(n: Int) { Button("count $n") { println(n) } }`
- **THEN** `main::Screen` builds the template into a temporary and keeps it with `composer keep_value<String>`, builds the closure and keeps it with `composer keep_value<() -> Unit>`, and calls `main::Button` with the two kept addresses and the bits of both uncertain: a kept `String` that equals the new one keeps its address, as a closure with equal captures does

### Requirement: Statements Assign Rvalues to Places
Every place MUST be a local followed by projections: dereferences, fields by index, nullable payloads, payloads of a variant by index, and indices. A consumed place MUST be a move or copy operand, and every borrow MUST be an rvalue over a place recording whether it is shared or mutable and why it exists.

#### Scenario: Field read through references
- **WHEN** `struct User { val id: Int }` is declared and `fun f(u: &&User): Int = u.id` is lowered
- **THEN** the return place is assigned a copy of field `id` of the place reached by two dereferences of the argument `u`

#### Scenario: Moves, copies and borrows
- **WHEN** `fun greet(n: &List<Int>): Int = 1` is declared and `fun f(s: List<Int>, n: Int): Int { val a = n; val b = s; return greet(b) }` is lowered
- **THEN** `a` is assigned a copy of `n`, `b` a move of `s`, and `greet` is called with a shared argument borrow of `b`

### Requirement: Values Are Dropped Where Their Scope Ends
A local or temporary whose type needs a drop (any type except `Copy` types, mutable borrows and nullables of these) MUST be dropped where its scope ends, in reverse order of creation, on every path leaving the scope; arguments MUST be dropped when the body returns, after its locals. In the MIR as lowered, a drop MUST NOT depend on whether the value was moved: drop elaboration refines it once the file passes the borrow checker.

#### Scenario: Locals dropped in reverse order
- **WHEN** `fun f() { val a = "a"; val b = "b" }` is lowered
- **THEN** at the end of the block `b` is dropped, then `a`

#### Scenario: A moved value keeps its drop
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f(s: List<Int>) { take(s) }` is lowered
- **THEN** `take` is called with a move of the argument `s`, and `s` is still dropped when `f` returns in the MIR as lowered

#### Scenario: Early return drops the live locals
- **WHEN** `fun f(c: Bool): Int { val s = "x"; if (c) return 1; return 2 }` is lowered
- **THEN** both paths to the return drop `s` before returning

#### Scenario: Copy values are not dropped
- **WHEN** `fun f(n: Int, r: &mut Int) { val m = n }` is lowered
- **THEN** the body has no drop

### Requirement: Assignments Drop the Old Value
An assignment to a place whose type needs a drop MUST evaluate the new value first, then drop the place's old value, then write the new value.

#### Scenario: Writing through a reference drops the old referent
- **WHEN** `fun f(r: &mut String) { *r = "b" }` is lowered
- **THEN** the dereference of `r` is dropped and then assigned the string `"b"`

#### Scenario: Assigning a variable to itself
- **WHEN** `fun f() { var s = listOf(1); s = s }` is lowered
- **THEN** `s` is moved into a temporary before its old value is dropped, and the temporary is then moved into `s`; in the elaborated MIR that drop is removed, because `s` has moved

### Requirement: Drops Are Elaborated After Borrow Checking
When a file passes the borrow checker, each drop of its MIR MUST be elaborated: removed where the value was moved on every path reaching it, kept where it holds a value on every path, and otherwise guarded by a drop flag: a `Bool` local without storage markers, found only in elaborated MIR, that is true exactly when the value is present. A drop flag MUST be set where its value is assigned and cleared where the value moves and where its storage starts or ends.

#### Scenario: A moved value is not dropped
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f(s: List<Int>) { take(s) }` passes the borrow checker
- **THEN** the elaborated MIR of `f` calls `take` with a move of `s` and has no drop

#### Scenario: A conditionally moved value is dropped under a flag
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f(c: Bool, s: List<Int>) { if (c) take(s) }` passes the borrow checker
- **THEN** the elaborated MIR of `f` has a drop flag for `s`, set on entry and cleared where `s` moves into `take`, and the drop of `s` before the return runs only when the flag is set

#### Scenario: Assigning over a possibly moved variable
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f(c: Bool) { var s = listOf(1); if (c) take(s); s = listOf(1) }` passes the borrow checker
- **THEN** in the elaborated MIR the drop of the old value of `s` before the second list is written runs only when the flag of `s` is set, and the drop of `s` at the end of the block has no flag

#### Scenario: Reinitialization after a move drops nothing
- **WHEN** `fun take(s: List<Int>) {}` is declared and `fun f() { var s = listOf(1); take(s); s = listOf(1) }` passes the borrow checker
- **THEN** in the elaborated MIR the second assignment drops nothing, and `s` is dropped at the end of the block without a flag

#### Scenario: Deterministic scope exit cleanup
- **WHEN** `fun g() {}` is declared and a body of `fun f(c: Bool)` declares `val a = "a"`, then runs `if (c) { val b = "b" }`, then `g()`
- **THEN** in the elaborated MIR `b` is dropped at the end of the `if` branch, before `g` is called, and `a` after `g` returns, at the end of the body, each without a flag

#### Scenario: Drop of a declaration that a continue skipped
- **WHEN** `fun f(c: Bool, d: Bool) { do { val s = "a"; if (c) continue; val t = "b" } while (d) }` passes the borrow checker
- **THEN** in the elaborated MIR `s` is dropped without a flag on both edges of the condition, and the drop of `t` is guarded by a flag that the `continue` path leaves cleared

### Requirement: Conditional Operators Become Branches
`if`, `&&`, `||` and `?:` MUST become branches that evaluate only the operands and branches their values need. `?:` MUST read the tag of its nullable operand and, when it is present, move or copy its payload out. A `?:` whose left operand is not nullable MUST evaluate only that operand, as its value, unless the operand's type is a type parameter: such an operand MUST be wrapped into a `T?` temporary, whose tag is then read as for a nullable operand.

#### Scenario: Logical and evaluates its right operand only when needed
- **WHEN** `fun g(): Bool = true` is declared and `fun f(a: Bool): Bool = a && g()` is lowered
- **THEN** the body branches on `a`, calls `g` only on the edge where `a` is true, and gives `false` on the other edge

#### Scenario: Elvis branches on the tag
- **WHEN** `fun f(n: List<Int>?): List<Int> = n ?: listOf(1)` is lowered
- **THEN** `n` is moved into a temporary whose discriminant is read; where it is present its payload is moved into the return place, and where it is `null` the list `listOf(1)` is

#### Scenario: Elvis on a non-nullable left side is the left side
- **WHEN** `fun g(): Int = 2` is declared and `fun f(a: Int): Int = a ?: g()` and `fun h(s: List<Int>): List<Int> = s ?: listOf(1)` are lowered
- **THEN** `a` is copied and `s` moved into the return place, no discriminant is read, and neither `g` nor the list `listOf(1)` is evaluated

#### Scenario: Elvis on a type parameter wraps its left side
- **WHEN** `fun <T> orElse(a: T, c: T): T = a ?: c` is lowered
- **THEN** `a` is wrapped into a temporary of type `T?` whose discriminant is read; where it is present its payload is moved into the return place, and where it is `null` `c` is

### Requirement: Closures Are Separate Bodies
Each closure MUST be lowered to its own body with a capture local per captured path, of the path's type, after its arguments, which a use of the path or of a place within it reads. The enclosing body MUST build the closure value from the paths in capture order: a move or copy of each owned one, the place of each other one. MIR as lowered MUST record no capture mode; elaborated MIR MUST record one per capture local, shared, mutable or owned, as the borrow checker infers it (see `references`).

#### Scenario: Captured bindings
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `fun g(a: Int, b: Int): Int = run { b + a + b }` is lowered
- **THEN** the closure's body has the capture locals `b` and `a` and adds them, and the body of `g` builds the closure value from its arguments `b` and `a` and passes it to `run`

#### Scenario: Capture modes in elaborated MIR
- **WHEN** `struct User { var name: String }` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(n: Int) { var u = User("a"); run { u.name = "z"; n } }` passes the borrow checker
- **THEN** the elaborated MIR of `f` builds the closure value from a mutable borrow of `u.name` and a shared borrow of `n`, while the MIR as lowered records no mode

#### Scenario: Mixed capture modes in elaborated MIR
- **WHEN** `fun greet(s: &List<Int>): Int = 1` is declared and `fun f(): Int { var count = 0; var h: () -> Int = { 0 }; if (count == 0) { val s = listOf(1); h = { count += 1; greet(s) } }; h(); return count }` passes the borrow checker
- **THEN** the elaborated MIR of `f` builds the closure `{ count += 1; greet(s) }` from a mutable borrow of `count` and a move of `s`, and its body records the modes mutable and owned

#### Scenario: Captured paths are capture locals
- **WHEN** `struct P { var x: Int, var y: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(): Int { var p = P(1, 2); return run { p.x += 1; p.x + p.y } }` passes the borrow checker
- **THEN** the closure's body has the capture locals `p.x` and `p.y`, each of type `Int`, and the elaborated MIR of `f` builds the closure value from a mutable borrow of the place `p.x` and a shared borrow of the place `p.y`

### Requirement: Generic Bodies Are Lowered Once
A generic declaration's body, and its default values and closures, MUST be lowered once, recording the declaration's type parameters, with locals typed by them. A call of a generic callee MUST record its type arguments and the callee's declared parameter types. A value of a type parameter that is not `Copy` MUST be dropped like any value that needs a drop, and one bounded by `Copy` MUST NOT be dropped.

#### Scenario: Dropping a type-parameter value
- **WHEN** `fun <T> discard(x: T) {}` and `fun <T : Copy> keep(x: T): Int = 1` are lowered
- **THEN** the body of `discard` records the type parameter `T` and drops its argument when it returns, and the body of `keep` has no drop

#### Scenario: A call with type arguments
- **WHEN** `fun <T> id(x: T): T = x` is declared and `fun f(s: List<Int>): List<Int> = id(s)` is lowered
- **THEN** the MIR of `f` calls `main::id` with the type argument `List<Int>`, the declared parameter type `T` and a move of `s`, and `prism dump-mir` prints the callee as `main::id<List<Int>>`

#### Scenario: A default value of a generic function
- **WHEN** `fun <T : Copy> f(x: T, y: T = x): T = y` is declared and `fun g(): Int = f(1)` is lowered
- **THEN** the generator of `y` records the type parameter `T : Copy`, and the MIR of `g` calls it with the type argument `Int`, which `prism dump-mir` prints as `default main::f<Int> y`

#### Scenario: Elaborated drops of a generic body
- **WHEN** `fun <T> pass(x: T): T = x` and `fun <T> pick(a: T, b: T, c: Bool): T = if (c) a else b` are lowered and elaborated
- **THEN** `pass` drops nothing, since `x` is moved into the return place, and `pick` drops the argument it did not return, under a drop flag or on each branch

### Requirement: Owned Captures Are Operands of the Closure Value
A closure value MUST be built from a move of each non-`Copy` capture it owns and a copy of each `Copy` capture it owns, a copied path read from its place, as the typed tree records them, already in MIR as lowered, and, in elaborated MIR, a borrow of each capture it borrows, in capture order. The enclosing body MUST NOT drop a binding a closure moved, and `prism dump-mir` MUST print owned captures as operands (`[move _1, copy _2, _3]` as lowered, `[move _1, copy _2, &_3]` elaborated).

#### Scenario: Owned captures in elaborated MIR
- **WHEN** `fun greet(s: &List<Int>): Int = 1` is declared and `fun f(s: List<Int>, n: Int): () -> Int = { greet(s) + n }` passes the borrow checker
- **THEN** the MIR of `f`, as lowered and elaborated, builds the closure value from a move of `s` and a copy of `n`, and the elaborated MIR has no drop of `s`

#### Scenario: Copied paths in MIR
- **WHEN** `struct Todo { val id: Int, val title: String }` is declared and `prism dump-mir` runs on `fun f(t: &Todo): () -> Int = { t.id }` and `fun g(u: Todo): () -> Int = { u.id }`
- **THEN** it prints the closure value of `f` as built from `[copy (*_1).id]` and that of `g` from `[copy _1.id]`, and the body of `g` still drops `u`

### Requirement: Smart Casts Lower to Payload Projections
A smart cast of a nullable place MUST lower to that place projected by its payload, `(place as payload)`, with no test of the nullable and no block of its own: the type checker proved the value is there. Moves, copies and borrows of the node are those of the projected place, and a closure that reads a narrowed capture projects its capture local.

#### Scenario: A narrowed read without a test
- **WHEN** `prism dump-mir` runs on `fun f(s: String?): Int { if (s == null) return 0; return s.length }`
- **THEN** the body tests the tag of `s` once, for the `if`, and the call of `length` borrows `(s as payload)` in the block after it

#### Scenario: A narrowed value moved
- **WHEN** `prism dump-mir` runs on `fun f(s: List<Int>?): List<Int> { if (s == null) return listOf(1); return s }`
- **THEN** the returned value is a move of `(s as payload)`, which the borrow checker records as a move of `s`, so `s` is not dropped on that path

#### Scenario: A narrowed capture
- **WHEN** `prism dump-mir` runs on `fun run(f: () -> Int): Int = f()` and `fun f(s: String?): Int { if (s == null) return 0; return run { s.length } }`
- **THEN** the closure captures `s` as a shared borrow of the nullable, and its body borrows the payload of what its capture local refers to

### Requirement: Initializing Writes Drop Nothing
A write the initialization pass marked as initializing MUST be an assignment that drops nothing; every other write of a property MUST be an ordinary assignment, which drops the replaced value after the write. A checked property MUST be written as its value wrapped in its nullable.

#### Scenario: A constructor without early uses
- **WHEN** `prism dump-mir` runs on `class Todo(val id: Int, var title: List<Int>) { var done: Boolean = false }`
- **THEN** the body `main::Todo` assigns its `this` local from `call builtin object(Todo)`, then assigns `(*this).id`, `(*this).title` with the wrapped parameter moved in, and `(*this).done`, with no drop of a replaced value, and assigns the return place `move` of `this`

### Requirement: Paths Through Var Properties Read a Temporary Share
Where the typed tree holds a temporary share for a path through a `var` property, list element or top-level value of class type, MIR MUST assign a temporary `share` of that place and build the rest of the path on the temporary, which MUST be dropped where the statement's temporaries are, or with the block of a `val` that binds a borrow of the path.

#### Scenario: A borrow through a var property
- **WHEN** `class Todo(var title: String)`, `class Holder(var current: Todo)` and `fun show(s: &String) {}` are declared and `prism dump-mir` runs on `fun f(h: Holder) { show(h.current.title) }`
- **THEN** a temporary is assigned `share (*_1).current`, a second one a `share` of that temporary's `title`, a `var` string property lending a share (`references`, "A Shared Borrow of a Var String Field Lends a Share"), the argument borrows the second's payload, and both are dropped after the call
