# Operators Specification

## Purpose
Defines Kotlin-style operator conventions: the `operator` modifier, which functions arithmetic, unary, ordering, equality, membership, indexing, call and `for` syntax reach on types other than the built-in ones, how such a use resolves (built-in operators first, then the receiver's operator function through the file and its imports), the shape each convention requires (`E4035`), equality operators as part of their type, indexed places through shared and mutable accessors, `set`, `invoke`, the cursor protocol of `for` loops, compound assignment through operator functions, and the cost of an operator use.

## Requirements

### Requirement: Operator Functions Are Marked
Operator syntax MUST call only extensions declared with the `operator` modifier. An extension named like a convention without it MUST stay an ordinary extension that no operator reaches, and an operator function MUST stay callable by name (`a.plus(b)`). A use that finds only an unmarked function MUST be rejected as when none exists, with help saying to declare it `operator`.

#### Scenario: A marked function serves its operator
- **WHEN** `struct Vector2 : Copy { val x: Int, val y: Int }` and `operator fun Vector2.plus(other: Vector2): Vector2 = Vector2(x + other.x, y + other.y)` are declared and `fun f(a: Vector2, b: Vector2): Vector2 = a + b` and `fun g(a: Vector2, b: Vector2): Vector2 = a.plus(b)` are checked
- **THEN** the file typechecks, and both bodies call `plus`

#### Scenario: An unmarked function is not an operator
- **WHEN** `struct Vector2 : Copy { val x: Int, val y: Int }` and `fun Vector2.plus(other: Vector2): Vector2 = other` are declared and `fun f(a: Vector2, b: Vector2): Vector2 = a + b` is checked
- **THEN** the type checker emits `E4002` at `a + b`, with help saying that `plus` must be declared `operator fun Vector2.plus` to serve `+`

### Requirement: Arithmetic and Unary Operators Call Their Functions
`a + b`, `a - b`, `a * b`, `a / b` and `a % b` MUST call `a.plus(b)`, `a.minus(b)`, `a.times(b)`, `a.div(b)` and `a.rem(b)`, and `-a` and `!a` MUST call `a.unaryMinus()` and `a.not()`, when the built-in operator does not apply ("Built-In Operators Come First"). The expression MUST have the function's result type.

#### Scenario: Vector arithmetic
- **WHEN** `struct Vector2 : Copy { val x: Int, val y: Int }` is declared with `operator` functions `plus(other: Vector2): Vector2`, `minus(other: Vector2): Vector2`, `times(k: Int): Vector2` and `unaryMinus(): Vector2` on `Vector2`, and `fun f(a: Vector2, b: Vector2): Vector2 = -(a + b * 2) - a` is checked
- **THEN** the file typechecks, with the usual precedence: `minus` of `unaryMinus` of `plus` of `a` and `times` of `b` and `2`, then `a`

#### Scenario: A result of another type
- **WHEN** `struct Dp : Copy { val value: Double }`, `struct Ratio : Copy { val value: Double }` and `operator fun Dp.div(other: Dp): Ratio = Ratio(value / other.value)` are declared and `fun f(a: Dp, b: Dp): Ratio = a / b` is checked
- **THEN** the file typechecks, and `a / b` has type `Ratio`

#### Scenario: Negation through not
- **WHEN** `struct Flags : Copy { val bits: Int }` and `operator fun Flags.not(): Flags = Flags(-1 - bits)` are declared and `fun f(a: Flags): Flags = !a` is checked
- **THEN** the file typechecks, and `!a` calls `not`

### Requirement: Built-In Operators Come First
An operator MUST use its built-in meaning whenever the built-in operator accepts its operand types after their `&`, `&mut` and `Heap<T>` layers, whatever operator functions are visible. Otherwise it MUST call the operator function of its receiver's type: the left operand of a binary operator, the right of `in`, the indexed, called or iterated value. A built-in receiver type MAY have operator functions for other operand types.

#### Scenario: An operator function on a built-in receiver
- **WHEN** `struct Dp : Copy { val value: Double }` and `operator fun Int.times(other: Dp): Dp = Dp(other.value * 2.0)` are declared and `fun f(d: Dp): Dp = 2 * d` and `fun g(): Int = 2 * 3` are checked
- **THEN** the file typechecks: `2 * d` calls `times`, and `2 * 3` is the built-in multiplication

#### Scenario: Mismatched scalars stay mismatches
- **WHEN** `fun f(): Double = 1 + true` is checked in a file declaring no operator functions
- **THEN** the type checker emits `E4002`, as before

### Requirement: Operator Functions a Built-In Operator Covers Are Rejected
An operator function the built-in operator always serves could never be called and MUST be rejected with `E4010`, saying that the built-in operator takes precedence: an arithmetic, unary or ordering function on `Int`, `Double`, `Char`, `Bool` or `String` whose operand types the built-in operator accepts, and `get`, `set`, `iterator`, `hasNext`, `next` or `contains` on `List` or `Range`, or `get` or `set` on `String`.

#### Scenario: Redefining a built-in operator rejected
- **WHEN** a file declares `operator fun Int.plus(other: Int): Int = 0`, `operator fun Double.compareTo(other: &Double): Int = 0`, `operator fun Bool.not(): Bool = true` and `operator fun <T> List<T>.get(index: Int): &T = &this[0]`
- **THEN** the type checker emits `E4010` for each, saying that the built-in operator always takes precedence

#### Scenario: Operand types the built-in operator rejects
- **WHEN** a file declares `operator fun String.times(count: Int): String = this.clone()` and `operator fun Bool.compareTo(other: Bool): Int = (if (this) 1 else 0) - (if (other) 1 else 0)`
- **THEN** the file typechecks, and `"a" * 3` and `false < true` call them (a `compareTo` of `String` is the member of `String`, `strings`)

### Requirement: Operator Functions Resolve Like Extensions
An operator use MUST find its function as a call of that name on the receiver finds an extension: members, then the file's own extensions, then its imports' (`extension-functions`), so another module's operator function is used only where that module is imported. Several imported matches MUST be `E4012`. None MUST be `E4002`, with help naming the function to declare (`operator fun Vector2.plus(other: Vector2)`), and first the import of the receiver type's module if missing.

#### Scenario: An imported operator function
- **WHEN** `geometry/vector.prism` exports `public struct Vector2 : Copy { val x: Int, val y: Int }` and `public operator fun Vector2.plus(other: Vector2): Vector2`, and `app/main.prism` imports `/geometry/vector` and declares `fun f(a: Vector2, b: Vector2): Vector2 = a + b`
- **THEN** `prism check app/main.prism` succeeds, while the same body in a file that receives `Vector2` values from another module without importing `/geometry/vector` reports `E4002` with help saying to add `import /geometry/vector` or naming `operator fun Vector2.plus`

#### Scenario: No operator function
- **WHEN** `struct Point : Copy { val x: Int }` is declared and `fun f(a: Point, b: Point): Point = a * b` is checked
- **THEN** the type checker emits `E4002` at `a * b`, whose message names `*`, `Point` and `Point`, and whose help suggests `operator fun Point.times(other: Point)`

### Requirement: An Operator Use Is a Call
An operator use MUST be typed, borrowed and evaluated as the call it spells: the receiver passed by the function's receiver mode as a method receiver is, each other operand as an argument of its parameter (borrowed for `&T`, moved or copied otherwise), and the result tied to its inputs by the elision rules. Operands MUST be evaluated left to right. A nullable receiver MUST be `E4002`, with help suggesting `?.` and the call.

#### Scenario: Operands borrowed or moved as parameters say
- **WHEN** `struct Name { val text: String }`, `operator fun Name.plus(other: &Name): Name = Name(text + other.text)` and `fun take(n: Name) {}` are declared and `fun f(a: Name, b: Name) { val c = a + b; take(a); take(b); take(c) }` is checked
- **THEN** the file passes `prism check`: `a` is borrowed as the receiver and `b` as a `&Name` argument, so neither is moved by `+`

#### Scenario: A consuming operator moves its receiver
- **WHEN** `struct Name { val text: String }`, `operator consuming fun Name.plus(other: &Name): Name = Name(text + other.text)` and `fun take(n: Name) {}` are declared and `fun f(a: Name, b: Name) { val c = a + b; take(a) }` is checked
- **THEN** the borrow checker emits `E5001` at `a` in `take(a)`, labelling `a + b` as the move

#### Scenario: A nullable operand
- **WHEN** `struct Vector2 : Copy { val x: Int }` and `operator fun Vector2.plus(other: Vector2): Vector2 = other` are declared and `fun f(a: Vector2?, b: Vector2): Vector2? = a + b` is checked
- **THEN** the type checker emits `E4002`, with help suggesting `a?.plus(b)`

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

### Requirement: Ordering Operators Call compareTo
`a < b`, `a <= b`, `a > b` and `a >= b` MUST call `a.compareTo(b)` when the built-in comparison does not apply, and compare its `Int` result with `0` by the same operator. Comparisons MUST stay non-associative, and `==` and `!=` MUST never call `compareTo`.

#### Scenario: Comparing versions
- **WHEN** `struct Version : Copy { val major: Int, val minor: Int }` and `operator fun Version.compareTo(other: &Version): Int = if (major != other.major) major - other.major else minor - other.minor` are declared and `fun f(a: Version, b: Version): Bool = a < b || a >= b` is checked
- **THEN** the file typechecks, each comparison calling `compareTo` and comparing its result with `0`

### Requirement: Membership Operators Call contains
`a in b` MUST call `b.contains(a)` and `a !in b` MUST be its negation, with type `Bool`, `a` evaluated before `b`. On a `Range` both MUST be built in, testing `start <= a` and `a` below or at the end as the range says; on a `List`, `contains` is its intrinsic member (`collections`).

#### Scenario: Membership of a custom set, a list and a range
- **WHEN** `struct Tags { val names: List<String> }` and `operator fun Tags.contains(name: &String): Bool = names.contains(name)` are declared and `fun f(t: &Tags, xs: &List<Int>, n: Int): Bool = "a" in t && n !in xs && n in 0..<10` is checked
- **THEN** the file typechecks: the first operand calls `contains` of `Tags`, the second negates the `contains` member of `List`, and the third is the built-in range test

### Requirement: Equality Operators Belong to Their Type
`equals` MUST be declared as `operator fun T.equals(other: &T): Bool`, in the file declaring `T`, a non-generic struct or enum, with `T`'s visibility; anything else is `E4035`, and a second one a duplicate declaration (`E4010`). It MUST be part of `T`'s definition: `==` on `T` uses it in every file, whatever that file imports, and a built-in type cannot have one.

#### Scenario: Equality operators outside their type's file rejected
- **WHEN** `models/user.prism` exports `public struct User { val id: Int, val name: String }`, and `app/main.prism` imports `/models/user` and declares `operator fun User.equals(other: &User): Bool = id == other.id` and `operator fun Int.equals(other: &Int): Bool = true`
- **THEN** `prism check app/main.prism` emits `E4035` for each, saying that a type's `equals` is declared in the type's own file

#### Scenario: Equality operator shapes rejected
- **WHEN** a file declares `public struct P { val x: Int }`, `struct Box<T> { val v: T }`, `operator fun P.equals(other: &P): Bool = true`, `operator fun <T> Box<T>.equals(other: &Box<T>): Bool = true` and `struct Q { val x: Int }` with `operator fun Q.equals(other: Q): Bool = true`
- **THEN** the type checker emits `E4035` for `P`'s (private for a public type), `Box`'s (a generic type) and `Q`'s (the parameter is `&Q`)

### Requirement: A Type's Equality Operator Replaces Structural Equality
Wherever `==` or `!=` compares two values of a type with an `equals` operator, it MUST call that function instead of comparing fields or payloads: directly, as a field or payload of another type, inside nullables and boxes, as elements of lists (`==`, `contains`, `indexOf`), in `when` value patterns, and where compose compares kept arguments or written state values. `!=` MUST negate it.

#### Scenario: Equality by identity field
- **WHEN** `struct User { val id: Int, val name: String }` and `operator fun User.equals(other: &User): Bool = id == other.id` are declared and `fun f(a: &User, b: &User): Bool = a == b` is checked
- **THEN** the file typechecks, and comparing `User(1, "a")` with `User(1, "b")` gives `true` (`execution`)

### Requirement: Indexing Calls get
`a[i1, ..., in]` on a type other than `List` and `String` MUST call `a.get(i1, ..., in)`, which takes one or more parameters. A `get` returning `&E` MUST make `a[...]` a place of type `E` behind that borrow: read by copying a `Copy` value out, borrowed where it lives (`&a[i]` is the borrow `get` returned), and a method receiver. A `get` returning a value MUST make `a[...]` that value, a temporary.

#### Scenario: Reading elements through a borrowing get
- **WHEN** `struct Item { val name: String, var count: Int }`, `struct Bag { var items: List<Item> }`, `operator fun Bag.get(index: Int): &Item = &items[index]` and `fun show(s: &String) {}` are declared and `fun f(b: &Bag): Int { show(b[0].name); val first: &Item = &b[0]; return b[1].count + first.count }` is checked
- **THEN** the file typechecks, `b[0].name` is borrowed where it lives and `first` borrows the element `get`'s borrow points at

#### Scenario: A computed element
- **WHEN** `struct Matrix { val columns: Int, var cells: List<Double> }` and `operator fun Matrix.get(row: Int, column: Int): Double = cells[row * columns + column]` are declared and `fun f(m: &Matrix): Double = m[1, 2] + m[0, 0]` is checked
- **THEN** the file typechecks, each index calling `get` with two arguments

#### Scenario: An element borrow outlives the accessor's temporary
- **WHEN** `struct Bag { var items: List<String> }` and `operator fun Bag.get(index: Int): &String = &items[index]` are declared and `fun first(b: &Bag): &String = &b[0]` and `fun f(b: Bag) { val s = &b[0]; println(s) }` are checked
- **THEN** the file passes `prism check`: each borrow derives from `b` through `get`, tied to its receiver by elision rule 2

#### Scenario: Holding an element across a change rejected
- **WHEN** `struct Bag { var items: List<String> }`, `operator fun Bag.get(index: Int): &String = &items[index]` and `mut fun Bag.add(s: String) { items.add(s) }` are declared and `fun f() { var b = Bag(listOf("a")); val s = &b[0]; b.add("c"); println(s) }` is checked
- **THEN** the borrow checker emits `E5003` at `b.add("c")`, labelling the borrow `&b[0]`

### Requirement: Mutable Index Positions Call the Mutable get
A type MAY declare two `get` functions of one receiver type constructor and context, a shared one and a `mut` one returning `&mut E`, the only extensions besides `next` that may differ by receiver mode alone. Where a `List` element would need a mutable list (`&mut a[i]`, a `mut fun` receiver, an assignment without `set`), `a[...]` MUST call the `mut` one; with none, it MUST be `E4003`, naming it.

#### Scenario: Writing through the mutable get
- **WHEN** `struct Item { val name: String, var count: Int }`, `struct Bag { var items: List<Item> }`, `operator fun Bag.get(index: Int): &Item = &items[index]`, `operator mut fun Bag.get(index: Int): &mut Item = &mut items[index]` and `mut fun Item.reset() { count = 0 }` are declared and `fun f(b: &mut Bag) { b[0].count += 1; b[1].reset(); val m: &mut Item = &mut b[0]; m.count = 2; b[0] = Item("z", 0) }` is checked
- **THEN** the file typechecks: each statement calls the `mut` `get`, and the assignment drops the old element and moves the new one in

#### Scenario: No mutable get
- **WHEN** `struct Bag { var items: List<Item> }` and only `operator fun Bag.get(index: Int): &Item = &items[index]` are declared and `fun f(b: &mut Bag) { b[0].count = 1; val m: &mut Item = &mut b[0] }` is checked
- **THEN** the type checker accepts the write of the `var` field `count`, through the shared `get`, and emits `E4003` for `&mut b[0]`, with help suggesting `operator mut fun Bag.get(index: Int): &mut Item`

#### Scenario: Mutable get shapes
- **WHEN** a file declares `operator mut fun Bag.get(index: Int): &Item` and `operator consuming fun Bag.get(index: Int): Item`
- **THEN** the type checker emits `E4035` for each: a `mut` `get` returns `&mut E`, and `get` has a shared or `mut` receiver

### Requirement: A Var Field of an Indexed Element Is Written Through the get Its Place Allows
A write or mutable borrow of a `var` field of `a[...]` MUST call the `mut` `get` when the indexed value is a mutable place, so that a write through `&mut` stays exclusive, and the shared one otherwise, since a `var` field is writable through any path (references, "Var Fields Are Writable Through Any Path").

#### Scenario: A var field of an element written through a shared get
- **WHEN** `struct Item { val name: String, var count: Int }`, `struct Bag { var items: List<Item> }` and `operator fun Bag.get(index: Int): &Item = &items[index]` are declared and `fun f(b: &Bag) { b[0].count = 1; b[0].count += 1 }` and `fun main() { val bag = Bag(listOf(Item("a", 0))); f(bag); println(bag.items[0].count) }` run with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0: each write calls the shared `get`

### Requirement: Writing an Indexed Element Calls set
`a[...] = v` MUST call `a.set(..., v)` when `set` is declared, a shared or `mut` function whose last parameter takes the value, and otherwise write through the `mut` `get`. A shared `set` serves types that change through their `var` fields, as a state list does, so `a` may be a `val` or any reference. `a[...] op= v` MUST call `set` with `get`'s element (copied out of a borrow) and `v` combined by `op`, each index evaluated once, or else update through the `mut` `get` in place.

#### Scenario: A matrix written through set
- **WHEN** `struct Matrix { val columns: Int, var cells: List<Double> }`, `operator fun Matrix.get(row: Int, column: Int): Double = cells[row * columns + column]` and `operator mut fun Matrix.set(row: Int, column: Int, value: Double) { cells[row * columns + column] = value }` are declared and `fun f(m: &mut Matrix, k: Int) { m[0, 1] = 2.0; m[k, k] += 1.5 }` is checked
- **THEN** the file typechecks: the first statement calls `set`, and the second evaluates `k` once for each index, calls `get`, adds `1.5` and calls `set`

#### Scenario: A shared set writes through a val
- **WHEN** `struct Row { var cells: List<Int> }`, `operator fun Row.get(index: Int): Int = cells[index]` and `operator fun Row.set(index: Int, value: Int) { cells[index] = value }` are declared and `fun main() { val row = Row(listOf(1, 2, 3)); row[0] = 10; row[2] += 5; println("${row[0]} ${row[1]} ${row[2]}") }` runs with `--check-allocations`
- **THEN** stdout is `10 2 8`, and the exit status is 0

#### Scenario: set does not consume its receiver
- **WHEN** `operator consuming fun Matrix.set(row: Int, column: Int, value: Double) {}` is declared
- **THEN** the type checker emits `E4035`, saying that `set` has a shared or `mut` receiver

### Requirement: Calling a Value Calls invoke
A call whose callee is a value whose type, after its `&`, `&mut` and `Heap<T>` layers, is not a function type (a local, a parameter, a field, a top-level `val` or any expression) MUST call that type's `invoke` with the call's arguments, named arguments and defaults included. `invoke` MAY have any receiver mode and parameters.

#### Scenario: A callable counter
- **WHEN** `struct Counter { var count: Int }` and `operator mut fun Counter.invoke(step: Int = 1): Int { count += step; return count }` are declared and `fun f(): Int { var c = Counter(0); c(); c(step = 2); return c() }` and `fun g(c: &Counter): Int = c()` are checked
- **THEN** the type checker accepts `f`, each call borrowing `c` mutably, and emits `E4003` for `g`, whose receiver is a shared borrow

### Requirement: For Loops Over a Cursor
`for (x in y)` over a type other than `Range` and `List` MUST use the cursor protocol: `iterator()` (shared) returns a cursor of a type `K` holding no reference outside function types; the loop runs while `hasNext(cursor: &K): Bool` (shared) is true, binding `next(cursor: &mut K)`'s result to `x` each time. `y` MUST be evaluated once and borrowed for the whole loop, as a list is.

#### Scenario: Iterating a custom collection
- **WHEN** `struct Item { val name: String }`, `struct Bag { var items: List<Item> }`, `operator fun Bag.iterator(): Int = 0`, `operator fun Bag.hasNext(cursor: &Int): Bool = cursor < items.size` and `operator fun Bag.next(cursor: &mut Int): &Item { val i: Int = cursor; *cursor = i + 1; return &items[i] }` are declared and `fun f(b: &Bag) { for (item in b) { if (item.name == "stop") break; println(item.name) } }` is checked
- **THEN** the file typechecks, `item` has type `&Item`, and `b` is borrowed for the loop

#### Scenario: Changing a collection while iterating it rejected
- **WHEN** the same `Bag` protocol and `mut fun Bag.add(item: Item) { items.add(item) }` are declared and `fun f() { var b = Bag(listOf()); for (item in b) { b.add(Item("x")) } }` is checked
- **THEN** the borrow checker emits `E5003` at `b.add(...)`, labelling the loop's borrow of `b`

#### Scenario: Cursor protocol shapes rejected
- **WHEN** a file declares `operator fun Bag.iterator(): &Item`, `operator fun Bag.hasNext(cursor: Int): Bool`, `operator mut fun Bag.iterator(): Int` and `operator fun Bag.next(cursor: &Int): &Item`
- **THEN** the type checker emits `E4035` for each

#### Scenario: A missing part of the protocol
- **WHEN** `struct Bag { var items: List<Int> }` and `operator fun Bag.iterator(): Int = 0` are declared and `fun f(b: &Bag) { for (x in b) {} }` is checked
- **THEN** the type checker emits `E4002` at `b`, saying that iterating a `Bag` needs `operator fun Bag.hasNext(cursor: &Int): Boolean` and `operator fun Bag.next(cursor: &mut Int)`

### Requirement: Loop Variables Are What next Returns
The loop variable MUST be a fresh immutable binding of `next`'s result type in each iteration: a `&E` borrows an element, a value is owned and dropped at the end of the iteration. Iterating a `&mut` iterable (`for (x in &mut y)`, or `y` of a `&mut` type, as for lists) MUST call a `mut` `next` returning `&mut E`, a second `next` of the receiver; with none, a written `&mut y` MUST be `E4003`, naming it, and a `y` of a `&mut` type iterates shared. The cursor MUST be dropped when the loop ends.

#### Scenario: Iterating mutably through a mutable next
- **WHEN** the `Bag` protocol above also declares `operator mut fun Bag.next(cursor: &mut Int): &mut Item { val i: Int = cursor; *cursor = i + 1; return &mut items[i] }` with `struct Item { var name: String }`, and `fun f(b: &mut Bag) { for (item in b) { *item = Item("x") } }`, `fun g() { var b = Bag(listOf()); for (item in b) { *item = Item("x") } }` and `fun h() { var b = Bag(listOf()); for (item in &mut b) { *item = Item("x") } }` are checked
- **THEN** the type checker accepts `f` and `h`, which iterate a `&mut Bag` as a list loop iterates a `&mut List<T>`, so `item` has type `&mut Item`, and emits `E4003` for `g`, whose `item` is a shared borrow, with help suggesting `for (item in &mut b)`; writing the `var` field `item.name` would be accepted in all three, through any reference

#### Scenario: Values produced by next
- **WHEN** `struct Countdown : Copy { val from: Int }`, `operator fun Countdown.iterator(): Int = from`, `operator fun Countdown.hasNext(cursor: &Int): Bool = cursor > 0` and `operator fun Countdown.next(cursor: &mut Int): String { val n: Int = cursor; *cursor = n - 1; return n.toString() }` are declared and `fun f() { for (s in Countdown(3)) println(s) }` is checked
- **THEN** the file typechecks, `s` has type `String`, and each `s` is dropped at the end of its iteration

### Requirement: Compound Assignment Through Operator Functions
`a op= b`, where the built-in operator does not apply to `a`'s and `b`'s types, MUST be `a = a op b` with the target place evaluated once: the operator function receives the target as its receiver (borrowed, or moved for a consuming receiver), and its result, of the target's type (`E4002` otherwise), is assigned to the target. The target MUST be writable (`E4003`), and for a consuming receiver a whole binding, which a move may take (`E4017` otherwise).

#### Scenario: Accumulating vectors
- **WHEN** `struct Vector2 : Copy { val x: Int, val y: Int }` and `operator fun Vector2.plus(other: Vector2): Vector2 = Vector2(x + other.x, y + other.y)` are declared and `fun f(vs: &List<Vector2>): Vector2 { var total = Vector2(0, 0); for (v in vs) { total += v }; return total }` and `fun g(a: Vector2) { a += a }` are checked
- **THEN** the type checker accepts `f` and emits `E4003` for `g`

#### Scenario: A consuming operator in a compound assignment
- **WHEN** `struct Text { val s: String }` and `operator consuming fun Text.plus(other: &Text): Text = Text(s + other.s)` are declared and `fun f(t: Text): Text { var a = Text("x"); a += t; return a }` is checked
- **THEN** the file passes `prism check`: `a` is moved into `plus` and the result assigned back to it

#### Scenario: A consuming operator on a list element rejected
- **WHEN** the same `Text` and `plus` are declared and `fun f(xs: &mut List<Text>, i: Int, t: &Text) { xs[i] += t }` is checked
- **THEN** the type checker emits `E4017`: the consuming `plus` would move the element out of the list

### Requirement: Operator Uses Cost a Lookup Each
Typing an operator use MUST cost at most a constant number of extension table lookups (one per function a convention calls, two for an index place), with no search over overloads or candidate types, so checking a file stays linear in its operator uses.

#### Scenario: Many operator uses check in linear time
- **WHEN** `compile_timing`'s `operator-uses` shape generates files of 256, 1,024 and 4,096 functions, each using `+`, `<`, `in`, `==` on a type with `equals`, an index place and a cursor loop on user types, and runs under `PRISM_ASSERT_TIMING=1`
- **THEN** checking time grows by at most 4.6 times per fourfold growth

### Requirement: Operator Functions Overload on Their Operand
Operator functions of one name on one receiver type MAY be overloaded on their parameter types, and an operator use MUST choose among them as the call it spells does (`type-system`, "Calls Choose by Shape, Then by Types"), its operands being checked once, before the choice. Built-in operators still come first, and a type MUST have at most one `equals` operator.

#### Scenario: An operator overloaded on its right operand
- **WHEN** `struct Offset : Copy { val x: Int }`, `operator fun Offset.times(k: Int): Offset = Offset(x * k)`, `operator fun Offset.times(o: Offset): Int = x * o.x` and `fun f(a: Offset): Int = (a * 2).x + a * a` are checked
- **THEN** the file typechecks, `a * 2` being an `Offset` and `a * a` an `Int`

#### Scenario: An index overloaded on its indices
- **WHEN** `struct Grid { val cells: List<Int>, val width: Int }`, `operator fun Grid.get(i: Int): Int = cells[i]`, `operator fun Grid.get(row: Int, column: Int): Int = cells[row * width + column]` and `fun f(g: &Grid): Int = g[3] + g[1, 1]` are checked
- **THEN** the file typechecks

#### Scenario: No overload for an operand
- **WHEN** with that `Offset`, `fun f(a: Offset): Int = a * "x"` is checked
- **THEN** the type checker emits `E4002` for `a * "x"`, listing `times(Int)` and `times(Offset)`

#### Scenario: Set and invoke overloaded on their parameters
- **WHEN** a file importing `/prism/core` and `/prism/collections` declares `struct Grid { var cells: List<Int>, val width: Int }` with the `get` functions above, `operator mut fun Grid.set(i: Int, value: Int) { cells[i] = value }`, `operator mut fun Grid.set(row: Int, column: Int, value: Int) { cells[row * width + column] = value }`, `struct Counter { val base: Int }`, `operator fun Counter.invoke(): Int = base`, `operator fun Counter.invoke(n: Int): Int = base + n` and `operator fun Counter.invoke(n: Int, f: (Int) -> Int): Int = f(base + n)`, and a `main` that runs `var g = Grid(listOf(1, 2, 3, 4), 2); g[0] = 10; g[1, 1] = 40; g[1] += 5; g[1, 0] += 7`, prints `g[0] + g[1] + g[1, 0] + g[3]`, then prints `c() + c(1) + c(2) { n -> n * 2 }` for `val c = Counter(10)`
- **THEN** it prints `67` and `45`: each assignment calls the `set` of its indices, a compound one after the `get` of the same indices, and each call the `invoke` its arguments fit

### Requirement: Overloaded Accessors Pair by Their Indices
When the `get` functions of a type are overloaded on their indices, a `mut` `get` MUST pair with the shared `get` of equal parameter types and reach its element type, whatever the order of the declarations, and a mutable index position MUST call the `mut` `get` of the indices it is given. A `mut` `get` that no shared `get` of its type pairs with, when the type declares shared ones, or that reaches another element type, MUST be `E4035`. A shared `get` needs no `mut` one.

#### Scenario: A mutable get pairs with the shared get of its indices
- **WHEN** a file importing `/prism/core` and `/prism/collections` declares `struct Cell { var n: Int }`, `struct Table { var cells: List<Cell>, val width: Int }`, `operator fun Table.get(i: Int): &Cell = &cells[i]`, `operator mut fun Table.get(row: Int, column: Int): &mut Cell = &mut cells[row * width + column]`, `operator fun Table.get(row: Int, column: Int): &Cell = &cells[row * width + column]`, `operator mut fun Table.get(i: Int): &mut Cell = &mut cells[i]`, `operator fun Table.get(name: &String): Int = name.length` and `mut fun Cell.bump() { n += 100 }`, and a `main` that runs `var t = Table(listOf(Cell(1), Cell(2), Cell(3), Cell(4)), 2); t[0].bump(); t[1, 1].bump(); val m: &mut Cell = &mut t[1, 0]; m.n += 10; t[1] = Cell(20)` and prints `t[0].n + t[1].n + t[1, 0].n + t[3].n + t["abc"]`
- **THEN** it prints `241`, and reports no live allocation

#### Scenario: A mutable get without a shared get of its indices
- **WHEN** with those structs a file declares `operator mut fun Table.get(row: Int, column: Int): &mut Cell = &mut cells[row * width + column]` before `operator fun Table.get(i: Int): &Cell = &cells[i]` and `operator fun Table.get(name: &String): Int = name.length`; or declares the shared `get` of one index and of two, and `operator mut fun Table.get(row: Int, column: Int): &mut Int = &mut cells[row * width + column].n`
- **THEN** the type checker emits `E4035` for the `mut` `get` in each, once

### Requirement: Ordering and Membership Operators May Be Members
A class or an interface MAY declare `operator fun compareTo(other: T): Int` and `operator fun contains(element: T): Boolean` as members, called on the object as any member is. `a < b`, `a <= b`, `a > b`, `a >= b`, `x in c` and `x !in c` MUST call such a member, the class's own or inherited, before an extension. An override of an operator member MUST be an operator whether or not it writes `operator`.

#### Scenario: Money ordered through Comparable and a bag that contains
- **WHEN** `class Money(val cents: Int) : Comparable<Money> { override fun compareTo(other: Money): Int = cents - other.cents }` and `class Bag(val limit: Int) { operator fun contains(m: Money): Boolean = m.cents <= limit }` are declared and `fun main() { val a = Money(3); val b = Money(5); println(a < b); println(a >= b); println(Money(4) in Bag(4)); println(b !in Bag(4)) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `false`, `true` and `true`, one per line, and the exit status is 0

### Requirement: Indexing and Iteration Operators May Be Members
`get`, `set` and `iterator` MAY be `operator` members of classes and interfaces, as `compareTo` and `contains` may: `a[i, ...]` MUST call a member `get` before any extension, `a[...] = v` a member `set`, `a[...] op= v` `get` then `set` with `a` and each index evaluated once. The result of `a[...]` MUST be a value. An override of an operator member MUST be an operator without writing it.

#### Scenario: A grid indexed by members
- **WHEN** `class Grid(val width: Int) { private val cells = mutableListOf(0, 0, 0, 0); operator fun get(x: Int, y: Int): Int = cells[y * width + x]; operator fun set(x: Int, y: Int, v: Int) { cells[y * width + x] = v } }` is declared and `fun main() { val g = Grid(2); g[1, 0] = 5; g[1, 0] += 2; println(g[1, 0]) }` runs with `--check-allocations`
- **THEN** stdout is `7`, and the exit status is 0

#### Scenario: A member get of another shape
- **WHEN** a class declares `operator fun get(): Int = 0`
- **THEN** the type checker emits `E4035`, saying that `get` takes at least one index

### Requirement: For Loops Over Kotlin's Iteration Protocol
`for (x in y)` MUST call `y.iterator()`, an `operator` member or extension, once, then `hasNext()` before each iteration and `next()` for each element, each an `operator` member or extension of the iterator's type; the variable MUST be `next()`'s result. A type with both this protocol and the cursor protocol MUST be iterated by this one. A missing or non-`operator` part MUST be `E4002` naming it.

#### Scenario: A class that counts down
- **WHEN** `class Countdown(val from: Int) { operator fun iterator(): Iterator<Int> = Down(from) }` and `class Down(var n: Int) : Iterator<Int> { override fun hasNext(): Boolean = n > 0; override fun next(): Int { n -= 1; return n + 1 } }` are declared and `fun main() { for (i in Countdown(3)) print(i); println() }` runs with `--check-allocations`
- **THEN** stdout is `321`, and the exit status is 0

#### Scenario: An iterator without operator rejected
- **WHEN** `class Bag { fun iterator(): Iterator<Int> = listOf(1).iterator() }` is declared and `fun f(b: Bag) { for (x in b) {} }` is checked
- **THEN** the type checker emits `E4002` at `b`, saying that `iterator` must be marked `operator`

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
