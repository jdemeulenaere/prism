# Generics Specification

## Purpose
The generics specification defines type parameters on functions, extensions, structs, enums, classes and interfaces: their scope and bounds, what a generic body may do with a type parameter, explicit and inferred type arguments, the rule that type arguments are borrow-free, and generic types and extensions. A generic function, struct or enum is checked once, where it is declared, and runs as an instance per list of concrete type arguments the program uses; generics that would need infinitely many instances (polymorphic recursion) are rejected. A generic class or interface is compiled once over words, whatever its arguments, with bounds that are types, declaration-site `out` and `in`, and star projections.

## Requirements

### Requirement: Generic Declarations
Functions, extension functions, structs, enums, classes and interfaces MUST accept type parameters. A function's MUST be in scope in its receiver, parameters, default values, return type and body; a struct's or enum's in its fields or payloads; a class's or interface's in its supertypes, constructor, members and their bodies. A type parameter MUST shadow a type of the same name. A duplicate type parameter, or one named like a built-in type other than `Range`, MUST be rejected with `E4010`.

#### Scenario: Generic function, struct and enum
- **WHEN** `fun <T> id(x: T): T = x`, `struct Box<T>(val v: T)` and `enum Option<T> { Some(T), None }` are declared, and `fun f(): Int = id(1)`, `fun g(b: Box<Int>): Int = b.v` and `fun h(): Option<Int> = Option.Some(2)` are checked
- **THEN** the file typechecks successfully

#### Scenario: Generic class and interface
- **WHEN** `interface Source<T> { fun next(): T }`, `class Cell<T>(var value: T) : Source<T> { override fun next(): T = value }` and `fun f(c: Cell<Int>): Int { c.value = 2; return c.next() }` are checked
- **THEN** the file typechecks successfully, `c.next()` being an `Int`

#### Scenario: A type parameter shadows a struct
- **WHEN** `struct T { val n: Int }` and `fun <T> id(x: T): T = x` are declared and `fun f(): String = id("a")` is checked
- **THEN** the file typechecks successfully, because `T` in `id` is its type parameter, not the struct

#### Scenario: Duplicate and built-in type parameter names rejected
- **WHEN** `fun <T, T> f(x: T): T = x` or `fun <Int> g(x: Int): Int = x` is declared
- **THEN** the type checker emits `E4010`

### Requirement: Generic Bodies Are Checked Once
A generic declaration MUST be type-checked and borrow-checked once, against its type parameters and their bounds alone, whether or not anything instantiates it. An instantiation MUST NOT be checked against the generic body, so a use is accepted or rejected by the generic signature alone.

#### Scenario: Error in a generic body without any instantiation
- **WHEN** `fun <T> size(x: &T): Int = x.length` is declared and nothing calls it
- **THEN** the type checker emits `E4006`, because a type parameter has no members

#### Scenario: One body for every instantiation
- **WHEN** `fun <T> keep(x: T): T { val y = x; return y }` is declared, and `fun f(): Int = keep(1)` and `fun g(s: String): String = keep(s)` are checked
- **THEN** the file passes `prism check`

### Requirement: Unbounded Type Parameters Are Move-Only
In a generic function's body, a value of a type parameter that is unbounded, or bounded by `Any` or `Any?`, MUST be neither `Copy` nor `Clone`. It MAY be moved, borrowed, dropped, passed on, returned, wrapped in `T?` or `Heap<T>` and stored in a generic struct. Calling `clone()` on it MUST be `E4018`, accessing a member `E4006`, and applying `==`, `!=`, an ordering or an arithmetic operator to it `E4002`. A class's type parameter is shared (`ownership`).

#### Scenario: Using an unbounded value twice
- **WHEN** `struct Pair<A, B>(val a: A, val b: B)` is declared and `fun <T> dup(x: T): Pair<T, T> = Pair(x, x)` is checked
- **THEN** the borrow checker emits `E5001` at the second `x`, because a type-parameter value moves

#### Scenario: Cloning and comparing an unbounded value rejected
- **WHEN** `fun <T> c(x: &T): T = x.clone()` or `fun <T> same(a: &T, b: &T): Bool = a == b` is checked
- **THEN** the type checker emits `E4018` for `c`, with help suggesting the bound `<T : Clone>`, and `E4002` for `same`

#### Scenario: Comparing type-parameter values names the operator
- **WHEN** `fun <T> same(a: &T, b: &T): Bool = a == b` and `fun <T> differ(a: &T, b: &T): Bool = a != b` are checked
- **THEN** the type checker emits `E4002` for each, saying that operator `==` (or `!=`) cannot be applied to `T` and `T`, with help saying that type parameters have no equality until traits exist

#### Scenario: Moving out of a borrowed type parameter rejected
- **WHEN** `fun <T> get(x: &T): T = x` is checked
- **THEN** the type checker emits `E4017`, because only a `Copy` value is copied out of a borrow

### Requirement: Copy and Clone Bounds
A function type parameter MAY be bounded by `Copy` or `Clone` (`<T : Copy>`). A type parameter bounded by `Copy` MUST be `Copy` and `Clone`, and one bounded by `Clone` MUST be `Clone`. A type argument that does not satisfy its parameter's bound MUST be rejected with `UnsatisfiedBound` (`E4021`), naming the argument, the parameter and the bound, including in a generic body that passes on an insufficiently bounded type parameter.

#### Scenario: Bounded type parameters copy and clone
- **WHEN** `struct Pair<A, B>(val a: A, val b: B)` is declared and `fun <T : Copy> dup(x: T): Pair<T, T> = Pair(x, x)` and `fun <T : Clone> c(x: &T): T = x.clone()` are checked
- **THEN** the file passes `prism check`

#### Scenario: Unsatisfied bound rejected
- **WHEN** `fun <T : Copy> dup(x: T): T = x` is declared, and `fun f(s: String): String = dup(s)`, `fun g(s: String): String = dup<String>(s)` or `fun <U> h(x: U): U = dup(x)` is checked
- **THEN** the type checker emits `E4021` for each, saying that `String` (or `U`) is not `Copy`

### Requirement: Explicit Type Arguments
A call of a generic function, extension, struct constructor, payload variant or class constructor MAY give its type arguments explicitly, one per type parameter, in declaration order. An extension's type arguments MUST include the type parameters that appear in its receiver. A wrong number of type arguments, or type arguments for a callee that is not generic, MUST be rejected with `WrongTypeArgumentCount` (`E4020`).

#### Scenario: Explicit type arguments
- **WHEN** `fun <T> id(x: T): T = x` and `struct Box<T>(val v: T)` are declared and `fun f(): Int? = id<Int?>(1)` and `fun g(): Box<Int?> = Box<Int?>(null)` are checked
- **THEN** the file typechecks successfully

#### Scenario: A class constructor's explicit type arguments
- **WHEN** `class Cell<T>(var value: T)` is declared and `fun f(): Cell<Any> = Cell<Any>(1)` and `fun g(): Cell<Int> = Cell<Int, Int>(1)` are checked
- **THEN** the type checker accepts `f` and emits `E4020` in `g`

#### Scenario: Wrong number of type arguments rejected
- **WHEN** `fun <T> id(x: T): T = x` and `fun one(): Int = 1` are declared and `fun f(): Int = id<Int, Int>(1)` or `fun g(): Int = one<Int>()` is checked
- **THEN** the type checker emits `E4020` for each, naming the expected and the given number of type arguments

### Requirement: Type Argument Inference
Without explicit type arguments, a call MUST infer them from the receiver, the expected type and the arguments. The expected type MUST fix the type parameters of the return type (an expected `X?` fixes a declared `T?` only as a fallback). Arguments MUST give lower bounds, which are joined. Closure arguments MUST be checked last, and their bodies MAY solve return type parameters. An unsolved type parameter MUST be `CannotInferType` (`E4013`).

#### Scenario: Inference from arguments, joins and the expected type
- **WHEN** `fun <T> pick(a: T, b: T): T = a`, `fun <T> id(x: T): T = x` and `struct Box<T>(val v: T)` are declared and `fun f(): Int? { val n = pick(1, null); return n }` and `fun g(): Box<Int?> { val b: Box<Int?> = Box(null); return b }` are checked
- **THEN** the file typechecks successfully: `pick` is instantiated with `Int?`, the join of `Int` and `null`, and `Box` with `Int?` from the expected type

#### Scenario: Expected types reach a fallback and a borrowed argument
- **WHEN** `struct Box<T>(val v: T)` and `fun take(b: &Box<Int?>) {}` are declared and `fun f(m: Box<Int?>?): Box<Int?> { val b: Box<Int?> = m ?: Box(null); return b }` and `fun g() { take(Box(null)) }` are checked
- **THEN** the file typechecks successfully: the fallback of `?:` is checked against the type the `?:` is, and an argument passed to a borrow against the borrow's referent, so `Box` is instantiated with `Int?` in both

#### Scenario: Inference from closure results
- **WHEN** `fun <T> remember(calc: () -> T): T = calc()` and `fun <T, R> map(x: T, f: (T) -> R): R = f(x)` are declared and `fun f(): Int { val n = remember { 0 }; return n }` and `fun g(): Int { val n = map("a") { s -> 1 }; return n }` are checked
- **THEN** the file typechecks successfully, with `remember` instantiated with `Int`, and `map` with `String` and `Int`

#### Scenario: Inference from closure results, a result of a subtype
- **WHEN** `fun <T, R> Iterable<T>.expand(transform: (T) -> Iterable<R>): Int` and `fun <R> produce(make: () -> Iterable<R>): Iterable<R>` are declared and a program prints `listOf("ab", "c").expand { word -> listOf(word, word) }`, `listOf(1, 2, 3).expand { n -> setOf(n, n + 1) }` and `produce { listOf(4, 5) }` with `--check-allocations`
- **THEN** it prints `4`, `6` and `[4, 5]`, as Kotlin: a lambda's result of a subtype solves `R` through the supertype's arguments, and a function giving a `List<R>` is a function giving an `Iterable<R>`, the same word

#### Scenario: Conflicting arguments rejected
- **WHEN** `fun <T> pick(a: T, b: T): T = a` is declared and `fun f(): Int = pick(1, "a")` is checked
- **THEN** the type checker emits `E4004` at `"a"`

#### Scenario: Type argument that cannot be inferred
- **WHEN** `enum Option<T> { Some(T), None }`, `fun <T> none(): Option<T> = Option.None` and `fun <T> keep(x: T): T = x` are declared, and `fun f() { val o = none() }`, `fun g() { val o = Option.None }` or `fun h() { val k = keep }` is checked
- **THEN** the type checker emits `E4013` for each, naming the type parameter `T` and suggesting explicit type arguments or a type annotation, while `fun k() { val o: Option<Int> = none() }` typechecks successfully

### Requirement: Type Arguments Are Borrow-Free
A type argument, written or inferred, MUST NOT contain a reference outside a function type, wherever it appears: in a call, an annotation, a generic struct or enum type, or `Heap<T>`. Such an argument MUST be rejected with `BorrowInTypeArgument` (`E4022`). Inference MUST NOT infer a reference for a by-value type parameter, and MUST take the referent instead, which is then copied out or rejected as a move out of a borrow.

#### Scenario: Borrows as type arguments rejected
- **WHEN** `fun <T> id(x: T): T = x`, `fun <T> apply(f: (T) -> Unit) {}` and `struct Box<T>(val v: T)` are declared, and `fun f(a: Int): Int { val r = id<&Int>(&a); return 1 }`, `fun g(b: Box<&Int>) {}`, `fun h(b: Heap<&Int>) {}` or `fun k(s: (&Int) -> Unit) { apply(s) }` is checked
- **THEN** the type checker emits `E4022` for each, with help suggesting `&T` in the generic signature

#### Scenario: A borrowed argument instantiates its referent
- **WHEN** `fun <T> id(x: T): T = x` is declared, and `fun f(a: Int): Int = id(&a)` and `fun g(s: String): String = id(&s)` are checked
- **THEN** `f` typechecks successfully, with `id` instantiated with `Int` and `a` copied out of the borrow, and the type checker emits `E4017` for `g`

#### Scenario: A closure's borrowed result instantiates its referent
- **WHEN** `fun <T> first(a: &T): &T = a` is declared, and `fun main() { println(listOf(1, 2).map { it }.sumOf { it }) }`, `fun main() { println(listOf(listOf(1, 2), listOf(3)).map { row -> row.map { first(it) }.sumOf { it } }.sumOf { it }) }` and `fun g(): List<String> = listOf("a").map { it }` are checked
- **THEN** both `main`s run, printing `3` and `6`: `map`'s result type parameter is instantiated with `Int`, the referent of each closure's `&Int` result, which is copied out of the borrow without checking the closure body again; and the type checker emits `E4017` for `g`, with help suggesting `it.clone()`

#### Scenario: Borrows in a generic signature accepted
- **WHEN** `fun <T> first(a: &T, b: &T): &T = a` is declared and `fun f(x: String, y: String): Int { val r = first(&x, &y); return 1 }` is checked
- **THEN** the file passes `prism check`

### Requirement: Generic Types Are Distinct and Invariant
A generic struct or enum MUST be written with exactly one type argument per type parameter in annotations, else `E4020`. Its instantiations MUST be distinct types, equal only with equal type arguments, and invariant in each one. Its fields and payloads MUST have the declared types with the type arguments substituted. A nullable type parameter instantiated with a nullable type MUST be that type (`T?` with `T = String?` is `String?`).

#### Scenario: Instantiations are distinct and invariant
- **WHEN** `struct Box<T>(val v: T)` is declared and `fun f(b: Box<Int>): Box<String> = b` or `fun g(b: Box<Int>): Box<Int?> = b` is checked
- **THEN** the type checker emits `E4005` for each

#### Scenario: Fields are substituted
- **WHEN** `struct Box<T>(val v: T)` is declared and `fun f(b: &Box<Int>): Int = b.v + 1` is checked
- **THEN** the file typechecks successfully, `b.v` being an `Int`

#### Scenario: Missing or extra type arguments in an annotation rejected
- **WHEN** `struct Box<T>(val v: T)` is declared and `fun f(b: Box) {}`, `fun g(b: Box<Int, Int>) {}`, `fun h(b: Heap<Int, Int>) {}` or `fun <T> k(x: T<Int>) {}` is checked
- **THEN** the type checker emits `E4020` for each

#### Scenario: Nullable type parameters flatten
- **WHEN** `fun <T> orNull(x: T, keep: Bool): T? = if (keep) x else null` is declared and `fun f(s: String?): String? = orNull(s, true)` is checked
- **THEN** the file typechecks successfully, `orNull` returning `String?`

#### Scenario: A when over a generic enum
- **WHEN** `enum Option<T> { Some(T), None }` is declared and `fun f(o: Option<Int>): Int = when (o) { Option.None -> 0, else -> 1 }` is checked
- **THEN** the file typechecks successfully

### Requirement: Generic Extension Functions
An extension's receiver MAY carry type arguments, written with the extension's type parameters or concrete types. Extensions MUST be keyed by the receiver's type constructor and name, so one file declaring two extensions with the same name on one constructor MUST be `E4010`. A call MUST match the receiver against the declared receiver type, and a receiver that does not match MUST be `E4006`.

#### Scenario: Generic and concrete receivers
- **WHEN** `struct Box<T>(var v: T)` is declared with `fun <T> Box<T>.get(): &T = &v`, `mut fun <T> Box<T>.put(x: T) { v = x }` and `fun Box<Int>.inc(): Int = v + 1`, and `fun f(b: Box<Int>): Int { var c = b; c.put(2); val n: Int = c.get(); return c.inc() + n }` is checked
- **THEN** the file passes `prism check`

#### Scenario: Receiver that does not match rejected
- **WHEN** `struct Box<T>(val v: T)` and `fun Box<Int>.inc(): Int = v + 1` are declared and `fun f(b: Box<String>): Int = b.inc()` is checked
- **THEN** the type checker emits `E4006`, with help naming the declared receiver `Box<Int>`

#### Scenario: Two extensions on one constructor rejected
- **WHEN** `struct Box<T>(val v: T)`, `fun Box<Int>.size(): Int = 1` and `fun <T> Box<T>.size(): Int = 2` are declared in one file
- **THEN** the type checker emits `E4010`

### Requirement: Imported Generic Declarations
A file MUST be able to call an imported generic function or extension, and construct, annotate and match an imported generic struct or enum, with the type parameters, bounds and markers recorded in the import's ABI, inferring type arguments as for its own declarations.

#### Scenario: Using an imported generic API
- **WHEN** `lib/box.prism` declares `public struct Box<T> : Copy { val v: T }`, `public fun <T : Copy> twice(x: T): Box<T> = Box(x)` and `public fun <T> Box<T>.get(): &T = &v`, and `app/main.prism` imports `/lib/box` and declares `fun f(): Int { val b = twice(3); val c = b; return b.get() + c.v }` and `fun g(s: String): Box<String> = twice(s)`
- **THEN** `prism check app/main.prism` accepts `f`, where `Box<Int>` is copied, and emits `E4021` for `g`

### Requirement: Generic Code Runs as Instances
A call of a generic function, extension or default value with concrete type arguments MUST run the generic's checked body with those arguments substituted for its type parameters, whichever file declares the generic and whichever file calls it. An instance MUST NOT be type-checked or borrow-checked again, and MUST behave as the body would for a non-generic declaration of the substituted types.

#### Scenario: One generic body run at several types
- **WHEN** `struct Point : Copy { val x: Int }` and `fun <T> pick(a: T, b: T, first: Bool): T = if (first) a else b` are declared and `fun main() { println(pick(1, 2, false)); println(pick("a", "b", true)); println(pick(Point(3), Point(4), true).x) }` runs
- **THEN** the program prints `2`, `a` and `3`, and `prism run --check-allocations` reports no live allocation

#### Scenario: One generic body run at several types, nullable type arguments
- **WHEN** `fun <T : Any?> wrap(value: T): Any? = value` is declared and a program prints `wrap` of an `Int?` holding `null` and `3`, of `null`, of `"text"` and of a `String?` holding `null`, then `"a" to null` and a `Pair` of the two nullables, with `--check-allocations`
- **THEN** it prints `null`, `3`, `null`, `text`, `null`, `(a, null)` and `(null, null)`, as Kotlin: a type parameter that may stand for a nullable is boxed to `Any?` as it is, and its instance at `null`'s type `Nothing?` boxes the null word

#### Scenario: An imported generic API runs
- **WHEN** `lib/box.prism` declares `public struct Box<T>(val v: T)`, `public fun <T> boxed(x: T): Box<T> = Box(x)` and `public fun <T> Box<T>.get(): &T = &v`, and `app/main.prism` imports `/lib/box` and declares `fun main() { val b = boxed("hi"); println(b.get()); println(boxed(2).v) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `hi` and `2` and exits with status 0

### Requirement: Elvis on a Type Parameter Tests for Null
A `?:` whose left operand's type is a type parameter `T` MUST evaluate its fallback exactly when an instance's argument for `T` is nullable and the left operand is `null`, as it does for a `T?` left operand. In an instance whose argument for `T` is not nullable, the fallback MUST NOT be evaluated.

#### Scenario: Elvis on a nullable instantiation
- **WHEN** `fun <T> orElse(a: T, c: T): T = a ?: c` is declared and `fun main() { println(orElse<Int?>(null, 3) ?: 0); println(orElse<Int?>(4, 3) ?: 0); println(orElse(1, 2)) }` runs
- **THEN** the program prints `3`, `4` and `1`

### Requirement: Polymorphic Recursion Is Rejected
A generic function MUST NOT reach a call of itself, directly or through other generic functions of its file, in which a type argument holds its own type parameter nested in another type, since that needs infinitely many instances. Such a call MUST be `PolymorphicRecursion` (`E4027`), whether or not anything instantiates the function. Wrapping a type parameter in `?` alone does not grow it, since nullable types flatten.

#### Scenario: A function instantiating itself with a growing argument
- **WHEN** `struct Box<T>(val v: T)` is declared and `fun <T> nest(x: T, n: Int): Int = if (n == 0) 0 else nest(Box(x), n - 1)` is checked
- **THEN** the type checker emits `E4027` at `nest(Box(x), n - 1)`, saying that `nest` instantiates itself with `Box<T>` for `T`

#### Scenario: Growth through another generic function
- **WHEN** `struct Box<T>(val v: T)`, `fun <T> ping(x: T, n: Int): Int = if (n == 0) 0 else pong(Box(x), n - 1)` and `fun <T> pong(x: T, n: Int): Int = ping(x, n)` are checked
- **THEN** the type checker emits `E4027` at `pong(Box(x), n - 1)`, naming the cycle through `ping` and `pong`

#### Scenario: Recursion without growth accepted
- **WHEN** `fun <T> count(x: &T, n: Int): Int = if (n == 0) 0 else count(x, n - 1)` and `fun <T> deep(x: T?, n: Int): Int = if (n == 0) 0 else deep<T?>(x, n - 1)` are checked
- **THEN** the file passes `prism check`

### Requirement: Non-Regular Generic Types Are Rejected
A generic struct or enum MUST NOT reach itself through its fields or payloads, `Heap<T>` and `List<T>` included, with a type argument that holds one of its own type parameters nested in another type, since its layout, drop glue and equality would then need infinitely many types. Such a field or payload MUST be `PolymorphicRecursion` (`E4027`) at the declaration. A type that `E4023` already rejects is not reported again.

#### Scenario: A generic type reaching itself through a box with a growing argument
- **WHEN** `struct Box<T>(val v: T)` and `struct Nest<T>(val v: T, val next: Heap<Nest<Box<T>>>?)` are checked
- **THEN** the type checker emits `E4027` at the field `next`, saying that `Nest` contains `Nest<Box<T>>`

#### Scenario: A generic type reaching itself through a list with a growing argument
- **WHEN** `struct Box<T>(val v: T)` and `struct Nest<T>(val v: T, val more: List<Nest<Box<T>>>)` are checked
- **THEN** the type checker emits `E4027` at the field `more`, saying that `Nest` contains `Nest<Box<T>>`

#### Scenario: A regular recursive generic type accepted
- **WHEN** `enum Chain<T> { Cons(T, Heap<Chain<T>>), Nil }`, `struct Tree<T>(val v: T, val kids: Heap<Chain<Tree<T>>>?)` and `struct Forest<T>(val v: T, val trees: List<Forest<T>>)` are checked
- **THEN** the file passes `prism check`

### Requirement: Polymorphic Recursion Across Files Is Rejected
A cycle of generic function calls with a growing type argument that passes through generics of several files, which only files importing each other can form, MUST be reported as `PolymorphicRecursionAcrossFiles` (`E6004`) by `prism check` and `prism run` of any program holding the files of the cycle, whether or not anything instantiates them and whether or not their verdicts are reused, naming each generic on the cycle. The program MUST NOT run.

#### Scenario: Polymorphic recursion through two files
- **WHEN** `a/x.prism` imports `/a/y` and declares `public struct Box<T>(val v: T)` and `public fun <T> ping(x: T, n: Int): Int = if (n == 0) 0 else pong(Box(x), n - 1)`, `a/y.prism` imports `/a/x` and declares `public fun <T> pong(x: T, n: Int): Int = ping(x, n)`, and `a/main.prism` imports `/a/x` and declares `fun main() { println(ping(1, 3)) }`
- **THEN** `prism check a/main.prism` and `prism run a/main.prism` both report `E6004` at `pong(Box(x), n - 1)`, naming `a/x::ping` and `a/y::pong`, and exit with status 1, and the run runs nothing

#### Scenario: Polymorphic recursion found from reused verdicts
- **WHEN** `prism check a/x.prism` runs twice with the cache enabled on the files `a/x.prism` and `a/y.prism` of that scenario
- **THEN** both runs report the same `E6004` and exit with status 1, and the second writes no entry, since each file alone passes Phase 2 and both verdicts are reused

### Requirement: Generic Candidates
A generic function MAY be an overload. It MUST accept an argument for a parameter whose type mentions its type parameters when the argument's type has that type's shape outside them (`List<T>` accepts a `List<Int>`, `T` anything). Its type arguments MUST be inferred once, after it is chosen, with the errors of any generic call. A candidate that is not generic MUST be preferred to a generic one that accepts the same call.

#### Scenario: A generic overload beside a plain one
- **WHEN** a file importing `/prism/collections` declares `fun items(count: Int, content: (Int) -> Int): Int = content(count)`, `fun <T> items(list: &List<T>, content: (&T) -> Int): Int = content(list[0])` and `fun f(names: &List<String>): Int = items(3) { i -> i } + items(names) { name -> name.length }`
- **THEN** the file typechecks, the second call being instantiated with `String` and its lambda checked once, with `name` a `&String`

#### Scenario: A conflict is reported on the chosen candidate
- **WHEN** `fun <T> same(a: &T, b: &T): Int = 1` and `fun same(a: &String, b: Int): Int = 2` are declared and `fun f(): Int = same("a", "b") + same("a", 1)` and `fun g(): Int = same(1, "b")` are checked
- **THEN** `f` typechecks, its calls resolving to the first and the second function, and the type checker emits `E4004` at `"b"` in `g`, as it does for the generic function declared alone

#### Scenario: A generic overload beside a plain one, what the receiver fixes
- **WHEN** `fun <T> Iterable<T>.with(element: T): String = "one element"` and `fun <T> Iterable<T>.with(elements: Iterable<T>): String = "elements"` are declared and a program prints `xs.with(4)`, `xs.with(4 + 1)` and `xs.with(listOf(5, 6))` for `val xs = listOf(1, 2)`
- **THEN** it prints `one element` twice and `elements`, as Kotlin chooses `plus`: a parameter that is a bare type parameter the receiver fixes (`T` is `Int`) takes only that type, and an integer literal never fits a type built around a type parameter; on a `List<List<Int>>`, where Kotlin widens `T` in `Iterable<T>`, the same call is `E4041`

### Requirement: Generic Classes and Interfaces Are Compiled Once
A generic class or interface MUST have one layout, one descriptor, one set of tables and one compiled body per member, accessor, constructor and initializer, whatever type arguments the program uses, and its type arguments MUST NOT exist at run time. Using it at another type argument MUST compile nothing but the use.

#### Scenario: One box at five type arguments
- **WHEN** `class Box<T>(val value: T) { fun get(): T = value }` and `class Pet(val id: Int)` are declared and `fun main() { println(Box(4).get() + 1); println(Box(5L).value * 2L); val n: Box<Int?> = Box(null); println(n.value ?: 7); println(Box(Pet(3)).get().id); println(Box("hi").value.length) }` runs with `--check-allocations`
- **THEN** stdout is `5`, `10`, `7`, `3` and `2`, one per line, and the exit status is 0

#### Scenario: No instance of a generic class
- **WHEN** `prism dump-clif --instances main.prism` runs on that program
- **THEN** it prints no function whose symbol names `Box`, and `prism dump-clif main.prism` prints `main::Box.get` once

### Requirement: A Type Argument of a Class or Interface Has a Word Form
A type argument of a class or interface, written or inferred, MUST have a word form: a number type, `Char`, `Boolean`, `String`, a class (a data class or an object included), an interface (the collection interfaces among them), an enum class, a function type, `Any`, `Rc<T>`, `Nothing`, a type parameter that is a word, or the nullable of one. A struct, an enum, a `Heap`, `Unit` or a reference MUST be `TypeArgumentNotAnObject` (`E4048`), with help saying that its values are not objects yet.

#### Scenario: Types that are not objects yet
- **WHEN** `class Box<T>(val value: T)` and `struct Point(val x: Int)` are declared and `fun f(p: Point): Box<Point> = Box(p)` and `fun k(b: Box<Unit>) {}` are checked, alongside `fun h(b: Box<() -> Unit>) {}`
- **THEN** the type checker emits `E4048` for `Point` (with help saying that a struct is not an object yet and suggesting a data class) and `Unit`, and accepts `Box<() -> Unit>`

#### Scenario: Data classes and enum classes as type arguments
- **WHEN** `class Box<T>(val value: T)`, `data class Point(val x: Int)` and `enum class Mode { On, Off }` are declared and a `main` prints `Box(Point(1)).value` and `Box(Mode.Off).value`, with `--check-allocations`
- **THEN** stdout is `Point(x=1)` and `Off`, and the exit status is 0

#### Scenario: A collection is a type argument
- **WHEN** `class Box<T>(val value: T)` is declared and `fun g(b: Box<List<Int>>): Int = b.value.size` is checked
- **THEN** the type checker accepts it

### Requirement: A Function's Type Parameter Given to a Class Has a Word Form
A type parameter of a function MUST be a word, and so a valid type argument of a class or interface, when it is bounded by a class, an interface, `Any` or `Any?`, or when the function's signature gives it to a class or interface. Otherwise giving it to one in the function's body MUST be `E4048`, with help suggesting the bound `Any?`. A call MUST be checked against the signature alone.

#### Scenario: A signature that gives the parameter to a class
- **WHEN** `class Box<T>(val value: T)` and `class Pet(val id: Int)` are declared with `fun <T> wrap(x: T): Box<T> = Box(x)` and `fun <T> unwrap(b: Box<T>): T = b.value`, and `fun main() { println(unwrap(wrap(2)) + 1); println(unwrap(wrap(3L))); println(unwrap(wrap(Pet(4))).id) }` runs with `--check-allocations`
- **THEN** stdout is `3`, `3` and `4`, one per line, and the exit status is 0

#### Scenario: A body that gives an unbounded parameter to a class
- **WHEN** `class Box<T>(val value: T)` is declared and `fun <T> count(x: T): Int { val b = Box(x); return 1 }` and `fun <T : Any?> counted(x: T): Int { val b = Box(x); return 1 }` are checked
- **THEN** the type checker emits `E4048` at `Box(x)` in `count`, with help suggesting `<T : Any?>`, and accepts `counted`

#### Scenario: A struct given where the signature asks for a word
- **WHEN** with those declarations `struct Point(val x: Int)` is declared and `fun f(p: Point): Int = unwrap(wrap(p)).x` is checked
- **THEN** the type checker emits `E4048` at the call of `wrap`, naming `Point`

### Requirement: Type Parameters Have One Upper Bound
A type parameter of a class, an interface or a function MAY have one upper bound: a class, an interface, `Any` or `Any?`, which may mention the declaration's type parameters (`T : Comparable<T>`); a function's MAY instead be bounded by `Copy` or `Clone`. A type argument, written or inferred, that is not assignable to its parameter's bound with the arguments substituted MUST be `E4021`.

#### Scenario: A repository of entities
- **WHEN** `open class Entity(val id: Int)`, `class Post(id: Int) : Entity(id)` and `class Repository<T : Entity> { var last: T? = null; fun save(item: T): Int { last = item; return item.id } }` are declared and `fun main() { val r = Repository<Post>(); println(r.save(Post(7))); println(r.last?.id ?: 0) }` runs with `--check-allocations`, and then `fun f(r: Repository<Int>) {}` is checked
- **THEN** stdout is `7` and `7`, one per line, and the type checker emits `E4021` in `f`, saying that `Int` is not an `Entity`

### Requirement: Members of a Bound Are Called on a Type Parameter
A member of a type parameter's bound, and an operator its bound declares, MUST be callable on a value of the type parameter, through the bound with the type arguments substituted. A value converted to a class bound MUST be checked as an unbox is; one converted to an interface bound MUST be checked by the call.

#### Scenario: The larger of two through Comparable
- **WHEN** `class Money(val cents: Int) : Comparable<Money> { override fun compareTo(other: Money): Int = cents - other.cents }`, `fun <T : Comparable<T>> larger(a: T, b: T): T = if (a > b) a else b` and `class Best<T : Comparable<T>>(var best: T) { fun offer(x: T) { if (x.compareTo(best) > 0) best = x } }` are declared and `fun main() { println(larger(Money(3), Money(5)).cents); val b = Best(Money(1)); b.offer(Money(4)); b.offer(Money(2)); println(b.best.cents) }` runs with `--check-allocations`
- **THEN** stdout is `5` and `4`, one per line, and the exit status is 0

### Requirement: Declaration-Site Variance
A type parameter of a class or interface MAY be declared `out` or `in`. `C<A>` MUST be a subtype of `C<B>` when, for each parameter, the arguments are equal, or the parameter is `out` and `A`'s argument a subtype of `B`'s, or `in` and a supertype. Through a supertype, the arguments it is given by the class's own MUST be compared.

#### Scenario: A source of numbers as a source of words
- **WHEN** `interface Source<out T> { fun next(): T }`, `class Numbers : Source<Int> { override fun next(): Int = 7 }`, `interface Sink<in T> { fun put(x: T): Int }` and `class Counter : Sink<Any> { override fun put(x: Any): Int = 1 }` are declared and `fun take(s: Source<Any>): Any = s.next()`, `fun give(s: Sink<Int>): Int = s.put(3)` and `fun main() { println(take(Numbers())); println(give(Counter())) }` run with `--check-allocations`, and then `fun bad(s: Source<Any>): Source<Int> = s` is checked
- **THEN** stdout is `7` and `1`, one per line, and the type checker emits `E4005` in `bad`

### Requirement: Variance Is Checked Where a Parameter Occurs
An `out` type parameter MUST NOT occur in an in-position and an `in` one in an out-position: parameter types are in-positions, results, `val` types and supertypes out-positions, `var` types both, and an argument of an `in` parameter flips. A violation MUST be `VarianceConflict` (`E4049`) at the occurrence. Private members and occurrences annotated `@UnsafeVariance` MUST NOT be checked; a private member that would violate MUST be used on `this` only, any other receiver being `E4007`.

#### Scenario: Out and in where they cannot be
- **WHEN** `class Producer<out T>(var held: T)`, `class Consumer<in T> { fun give(): T? = null }`, `interface In<in T>`, `interface Mixed<out T> : In<T>`, `class Held<out T>(private var held: T) { fun get(): T = held }` and `interface Reader<out E> { fun contains(element: @UnsafeVariance E): Boolean }` are checked
- **THEN** the type checker emits `E4049` at `T` in `Producer` (an `out` parameter in a `var`), in `Consumer` (an `in` parameter in a result) and in `Mixed` (an `out` parameter given to an `in` one), and accepts `Held` and `Reader`

#### Scenario: A private member through another reference
- **WHEN** `class Holder<out T>(first: T) { private var held: T = first; fun get(): T = held; fun replace(other: Holder<Any?>, value: Any?) { other.held = value } }` is checked, and then the same class with `replace` writing `this.held` and a lambda writing `held`, and `class Reader<out T>(first: T) { private val kept: T = first; fun keptBy(other: Reader<Any?>): Any? = other.kept }`
- **THEN** the type checker emits `E4007` at `other.held`, as Kotlin's "private to this", and accepts the second form and `Reader`, whose private member keeps to the variance

### Requirement: Star Projections
`C<*>` MUST be a type for every class and interface `C`: every `C<A>` is assignable to it. On a value of type `C<*>`, a member MUST be typed with each `*` parameter read as its bound (or `Any?`) where it occurs in an out-position, and as `Nothing` where it occurs in an in-position.

#### Scenario: Reading and writing through a star
- **WHEN** `class Box<T>(var value: T)` is declared and `fun show(b: Box<*>): Any = b.value ?: 0` and `fun main() { println(show(Box(3))); println(show(Box(Box(1))) is Box<*>) }` run with `--check-allocations`, and then `fun bad(b: Box<*>) { b.value = 1 }` is checked
- **THEN** stdout is `3` and `true`, one per line, and the type checker emits `E4002` in `bad`, the property's type there being `Nothing`

### Requirement: Type Parameters in Members' Declared Types Are Words
In the declared types of a generic class's or interface's constructor parameters, properties and member functions, its type parameters MUST occur only as themselves, as their nullables, within the type arguments of a class or interface type (not nested inside a function type that is itself a class/interface type argument), or in parameter and return positions of a function type (or nullable or nested function type, not under a borrow). An occurrence within a struct, an enum, a `Heap`, an `Rc`, under a reference (`&T`, `T.() -> Unit`), or inside a function type given as a type argument of a class or interface (`List<(T) -> Unit>`) MUST be `E4044`, saying that it is not supported yet.

#### Scenario: A list and a callback of the element type
- **WHEN** `class Box<T>(val value: T)`, `class Holder<T>(val items: List<T>)`, `class Button<T>(val onClick: (T) -> Unit)` and `class Pair2<A, B>(val first: Box<A>, val second: B?)` are checked and run
- **THEN** the type checker accepts all four declarations, and unsupported occurrences (`Struct<T>`, `(&T) -> Unit`, `T.() -> Unit`, `List<(T) -> Unit>`) still emit `E4044`

### Requirement: A Constructor's Type Arguments Are Inferred
A call of a generic class's constructor without type arguments MUST infer them in one pass, as a generic function's: from the expected type, then from the arguments left to right, lambdas last. A `fun interface` written with a lambda MUST take its type arguments from the expected type, else from the lambda's written parameter types. Anything else MUST be `E4013`.

#### Scenario: Arguments, the expected type and a lambda's parameters
- **WHEN** `class Box<T>(val value: T)` is declared and `fun main() { val a = Box(1); val b: Box<Any> = Box(2); val c = Comparator { x: Int, y: Int -> x - y }; println(a.value + (b.value as Int) + c.compare(5, 2)) }` runs, and then `fun f() { val c = Comparator { x, y -> 0 } }` is checked
- **THEN** stdout is `6`, and the type checker emits `E4013` in `f`, naming the type parameter `T` of `Comparator` and suggesting `Comparator<Int> { ... }`

### Requirement: Generic Classes May Reach Themselves With Growing Arguments
A generic class or interface MAY hold, extend or take itself with a type argument that nests its own type parameter, since it has one body whatever its arguments: neither `E4027` nor `E6004` MUST be reported for it. A generic function that reaches itself with such an argument MUST still be `E4027`.

#### Scenario: A nest of boxes
- **WHEN** `class Box<T>(val value: T)` and `class Nest<T>(val value: T, val next: Nest<Box<T>>?)` are declared and `fun main() { val n = Nest(1, Nest(Box(2), null)); println(n.next?.value?.value ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: Generic Classes Cost Linear Compile Time
Checking and compiling generic classes MUST take time linear in their declarations and their uses, with a constant cost per use whatever type argument it names, and MUST add no stage and no instance.

#### Scenario: The generic shapes
- **WHEN** the `compile_timing` shapes `generic-classes`, `generic-uses`, `generic-hierarchies`, `variance-checks` and `generic-overrides` are compiled at 256, 1,024 and 4,096 declarations or uses
- **THEN** each of the stages `type`, `mir`, `borrow`, `lower` and `clif` grows at most x4.6 per x4 in instructions on average, and the `inst` stage of `generic-uses` takes no more at 4,096 than at 256

### Requirement: Generic Functions Over Collections Need No Word Bound
A generic function whose body gives its type parameter to a collection (`fun <T> twice(x: T): List<T> = listOf(x, x)`) MUST need no `<T : Any?>` bound when its signature names a collection of `T`, as for any class; one whose body alone does keeps `generic-classes`' rule.

#### Scenario: A generic helper building a list
- **WHEN** `fun <T> twice(x: T): List<T> = listOf(x, x)` is declared and `fun main() { println(twice(1)); println(twice("a")) }` runs
- **THEN** stdout is `[1, 1]` and `[a, a]`

### Requirement: Collections Are Type Arguments
A collection type (any of the collection interfaces or classes, with any arguments) MUST have a word form: it MAY be a type argument of a class or an interface, an `Any`, a state's value and a property's type, and a member of a generic class MAY declare `List<T>`, `Map<K, V>` or any collection over its own type parameters.

#### Scenario: A list in a generic class and in Any
- **WHEN** `class Page<T>(val items: List<T>) { fun first(): T = items[0] }` is declared and `fun main() { val p = Page(listOf("a", "b")); val any: Any = p.items; println("${p.first()} ${any is List<*>} ${Page(listOf(listOf(1))).first()}") }` runs with `--check-allocations`
- **THEN** stdout is `a true [1]`, and the exit status is 0
