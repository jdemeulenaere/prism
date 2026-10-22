# Collections Specification

## Purpose

Defines Prism's built-in collection, the growable single-owner `List<T>`: its type and markers, how a list is built, its built-in members and their precedence over extensions, its elements as places, how `for` iterates it, how its elements are compared, and how the borrow rules apply to elements and to the lists that loops iterate. Its runtime meaning is in `execution`, its representation in `code-generation`.

## Requirements

### Requirement: The List Type
`List<T>` MUST be a built-in generic type with exactly one type argument (`E4020` otherwise), which MUST be borrow-free (`E4022`). Two list types MUST be assignable only when their element types are the same type: `List<T>` is invariant. A struct or enum that reaches itself through a `List` MUST NOT be `E4023`: a list is an indirection, like `Heap<T>`. A `List<T>` in an exported signature MUST be recorded in the ABI as the built-in list type with its element type.

#### Scenario: Lists in signatures and fields
- **WHEN** `struct Todo { val title: String, var done: Bool }`, `struct Model { var todos: List<Todo> }` and `public fun count(m: &Model): Int = m.todos.size` are checked
- **THEN** the file typechecks successfully, and the ABI records the parameter type `&Model` and the field type `List<Todo>`

#### Scenario: Lists are invariant
- **WHEN** `fun take(xs: List<Int?>) {}` is declared and `fun f(xs: List<Int>) { take(xs) }` is checked
- **THEN** the type checker emits `E4004`, with help saying that list types are invariant and that `listOf<Int?>(...)` builds a list of the wider type

#### Scenario: A recursive type through a list
- **WHEN** `struct Node { val name: String, val children: List<Node> }` is checked
- **THEN** the file typechecks successfully, without `E4023`

#### Scenario: Borrows and wrong arity in the element type rejected
- **WHEN** `fun f(a: List<&Int>) {}` and `fun g(b: List<Int, Int>) {}` are checked
- **THEN** the type checker emits `E4022` for `f` and `E4020` for `g`

### Requirement: The Name List Is Built In
The name `List` MUST be built in, like `Heap`: a top-level `struct`, `enum`, `fun` or `val`, or a type parameter, named `List` MUST be rejected with `E4010`, and `List` used as a value or called MUST be rejected with `E4001`, with help naming `listOf`.

#### Scenario: The name List is built in
- **WHEN** a file declares `struct List { val n: Int }`, or declares `fun f() { val l = List }`
- **THEN** the type checker emits `E4010` for the struct, and `E4001` for `List` in `f`, with help suggesting `listOf()`

### Requirement: Lists Are Built With listOf
`listOf` MUST be the ordinary library function `public fun <T> listOf(vararg elements: T): List<T> = elements` of `/prism/collections` (standard-library), typed and run as any vararg call (vararg-parameters): explicit type arguments (`listOf<Int?>(1)`), the expected type and the joined elements give `T`, each element is consumed as a `T`, a conflicting element is `E4004`, an unsolved `T` (`val xs = listOf()`) is `E4013`, and a spread gives its list back.

#### Scenario: Element types from arguments, joins and expected types
- **WHEN** `fun f(): List<Int?> { val a = listOf(1, 2, 3); val b = listOf(1, null); val c: List<String> = listOf(); val d = listOf<Double>(); return b }` is checked
- **THEN** the file typechecks successfully: `a` is a `List<Int>`, `b` a `List<Int?>`, `c` a `List<String>` and `d` a `List<Double>`

#### Scenario: Arguments are moved into the list
- **WHEN** `fun f(s: String): List<String> { val xs = listOf(s, "b"); println(s); return xs }` is checked
- **THEN** the borrow checker emits `E5001` at `println(s)`, because `listOf` consumed `s`

#### Scenario: Conflicting or missing element types rejected
- **WHEN** `fun f() { val a = listOf(1, "a") }` and `fun g() { val b = listOf() }` are checked
- **THEN** the type checker emits `E4004` at `"a"` and `E4013` for `b`, naming the type parameter `T` and suggesting `listOf<...>()` or a type annotation

#### Scenario: Spreading a list into listOf
- **WHEN** `fun f(xs: List<Int>): List<Int> = listOf(elements = *xs)` and `fun g(xs: List<Int>): List<Int> = listOf(*xs)` are checked, and `fun h(): List<Int> = listOf(elements = 1)` is checked
- **THEN** `f` and `g` typecheck, each returning the list it was given, and `h` is rejected with `E4004`, a named vararg argument being a spread

### Requirement: List Markers
`List<T>` MUST never be `Copy`, and MUST be `Clone` exactly when `T` is `Clone`, as a generic struct declared `: Clone` with one field of type `T` is. The built-in `clone()` of a `List<T>` MUST give a list of clones of its elements, and calling it when `T` is not `Clone` MUST be rejected with `E4018`. A `: Copy` struct or enum with a list member MUST be rejected with `E4016`, and a `: Clone` one whose list's element type is not `Clone` likewise.

#### Scenario: Cloning lists
- **WHEN** `struct Todo : Clone { val title: String }` and `struct Handle { val id: Int }` are declared and `fun f(a: List<Todo>, b: List<Handle>) { val c = a.clone(); val d = b.clone() }` is checked
- **THEN** the type checker accepts `c` and emits `E4018` for `b.clone()`, naming `Handle`

#### Scenario: Markers of types holding lists
- **WHEN** `struct A : Copy { val xs: List<Int> }` and `struct B : Clone { val xs: List<String> }` are checked
- **THEN** the type checker emits `E4016` for `A` and accepts `B`

### Requirement: List Members Are Typed as Extensions
The members of a `List<T>`, read through any `&`, `&mut` and `Heap<T>` layers, MUST be the public extensions on `List<T>` that `/prism/core` declares (`public fun <T> List<T>.isEmpty(): Bool`), each typed and checked by its receiver mode and signature as an extension is (`E4004`, `xs?.add(1)`). The reading members are `isEmpty(): Bool` and `isNotEmpty(): Bool`, written in Prism over `size`, and the intrinsics `contains(element: &T): Bool` and `indexOf(element: &T): Int`.

#### Scenario: Wrong element types rejected
- **WHEN** `fun f() { var xs = listOf(1); xs.add("a"); xs.insert("b", 1) }` is checked
- **THEN** the type checker emits `E4004` for `"a"` and for the index `"b"`, while the element `1` fits

#### Scenario: Searching borrows the element
- **WHEN** `fun f(xs: &List<String>, name: String): Bool = xs.contains(name) && xs.indexOf(name) >= 0 && !xs.isEmpty()` is checked
- **THEN** the file typechecks successfully, and `name` is borrowed, not moved

### Requirement: Mutating Members
The mutating members MUST be `mut fun add(element: T)`, `mut fun insert(index: Int, element: T)`, `mut fun removeAt(index: Int): T`, `mut fun removeLast(): T`, `mut fun reverse()` and `mut fun clear()`, each returning `Unit` unless a type is given. `removeAt` and `removeLast` MUST give the removed element by move.

#### Scenario: Reading and changing a list
- **WHEN** `fun f(): Int { var xs = listOf(1, 2); xs.add(3); xs.insert(0, 0); val last = xs.removeLast(); val first = xs.removeAt(0); xs.reverse(); if (xs.isEmpty() || !xs.contains(2)) return -1; xs.clear(); return last + first + xs.indexOf(5) }` is checked
- **THEN** the file typechecks successfully, `last` and `first` have type `Int`, and each mutating call takes a mutable borrow of `xs`

#### Scenario: Mutating a list that is not a mutable place rejected
- **WHEN** `fun f(xs: &List<Int>) { xs.add(1) }` and `fun g() { val ys = listOf(1); ys.clear() }` are checked
- **THEN** the type checker emits `E4003` for each call, with help saying that a list is changed through a `var` or a `&mut`

#### Scenario: Removing gives the element by move
- **WHEN** `fun f(): String { var names = listOf("a", "b"); val first = names.removeAt(0); return first }` is checked
- **THEN** the file typechecks successfully, and `first` owns the removed `String`

### Requirement: Size and Indices Are Read Without Parentheses
A `List<T>`, read through any `&`, `&mut` and `Heap<T>` layers, MUST have the member properties `size` of type `Int`, an intrinsic, and `indices` of type `Range` (from 0, end excluded), written in Prism as `0..<size`. Both are read without parentheses with a shared borrow of the list, as `length` of a `String` is, and `xs?.size` on a nullable list MUST have type `Int?`. Calling either (`xs.size()`) MUST be rejected with `E4004`, as calling an `Int` or a `Range` is.

#### Scenario: Reading the size
- **WHEN** `fun f(a: List<Int>, b: &List<String>, c: List<Int>?): Int { var n = a.size + b.size + (c?.size ?: 0); for (i in a.indices) n += a[i]; return n }` is checked
- **THEN** the file typechecks successfully

#### Scenario: Calling the size rejected
- **WHEN** `fun f(xs: List<Int>): Int = xs.size()` is checked
- **THEN** the type checker emits `E4004`, saying that `Int` cannot be called

### Requirement: List Members Take Precedence Over Extensions
A call `xs.name(...)` or read `xs.name` on a `List<T>` MUST use its member of that name (`standard-library`, "Intrinsic Extensions Are Members"), after the built-in `clone()` and before any extension. A workspace extension on `List` named like a member could never be called and MUST be rejected with `E4010`. The members are `size`, `indices`, `isEmpty`, `isNotEmpty`, `contains`, `indexOf`, `add`, `insert`, `removeAt`, `removeLast`, `reverse` and `clear`, plus `clone` for a `Clone` element type.

#### Scenario: Extensions named like built-in members rejected
- **WHEN** a file declares `fun <T> List<T>.add(element: T) {}`, `fun List<Int>.size(): Int = 0` and `fun <T> List<T>.isEmpty(): Bool = false`
- **THEN** the type checker emits `E4010` for each, saying that the member of `/prism/core` always takes precedence

### Requirement: Extensions on Lists
Extensions with other names MUST be declarable on `List<T>`, generic or for one element type, keyed by the `List` type constructor like the extensions of a generic struct, and called through any `&`, `&mut` and `Heap<T>` layers. In their bodies, a bare name that is no local or parameter MUST resolve to the built-in member of that name on `this`, read (`size`) or called (`add(x)`), as a receiver's fields and extensions do.

#### Scenario: An extension on lists
- **WHEN** `fun List<Int>.sum(): Int { var total = 0; for (n in this) total += n; return total }` and `fun <T> List<T>.second(): &T = &this[1]` are declared and `fun f(xs: &List<Int>): Int = xs.sum() + xs.second()` is checked
- **THEN** the file typechecks successfully

#### Scenario: Members through implicit this
- **WHEN** `mut fun List<Int>.push(x: Int) { if (!contains(x)) add(x) }` and `fun List<Int>.lastIndex(): Int = size - 1` are declared and `fun main() { var xs = listOf(1); xs.push(2); xs.push(1); println(xs.lastIndex()) }` runs with `--check-allocations`
- **THEN** it prints `1`, writes nothing to stderr and exits with status 0, `add`, `contains` and `size` being the members of `this`

### Requirement: Elements Are Places
`xs[i]` on a `List<T>`, read through any `&`, `&mut` and `Heap<T>` layers, MUST take an `Int` index (`E4002` otherwise) and name element `i` of the list, a place of type `T`. A `Copy` element MUST be copied out where a value is read, and a borrow of `xs[i]`, written or implicit at an argument or receiver, MUST borrow the element where it lives. Indexing any other type MUST call its `get` operator function (`operators`), and one without it MUST be rejected with `E4002`.

#### Scenario: Reading, borrowing and writing elements
- **WHEN** `struct Todo { val title: String, var done: Bool }` and `fun show(t: &Todo) {}` are declared and `fun f(n: Int) { var xs = listOf(1, 2); xs[0] = xs[1] + n; xs[1] *= 2; var todos = listOf(Todo("a", false)); todos[0].done = true; show(todos[0]); val t: &Todo = &todos[0]; val title = todos[0].title.clone() }` is checked
- **THEN** the file typechecks successfully

#### Scenario: Nested lists
- **WHEN** `fun f(): Int { var grid = listOf(listOf(1, 2), listOf(3)); grid[1].add(4); grid[0][1] = 5; return grid[1][1] + grid.size }` is checked
- **THEN** the file typechecks successfully

#### Scenario: A non-integer index rejected
- **WHEN** `fun f(xs: List<Int>): Int = xs["a"]` is checked
- **THEN** the type checker emits `E4002`, expecting `Int`

### Requirement: Elements Are Not Moved Out
Taking a non-`Copy` element in a consuming position MUST be rejected with `E4017`, naming the element of the list, with help suggesting `.clone()` for a `Clone` type and `removeAt(i)` to take it out.

#### Scenario: Moving an element out rejected
- **WHEN** `fun f(names: List<String>): String { val first = names[0]; return first }` is checked
- **THEN** the type checker emits `E4017` naming an element of `names`, with help suggesting `names[0].clone()` or `removeAt(0)`

### Requirement: Writing Elements Needs a Mutable List
Assigning `xs[i] = v`, compound-assigning `xs[i] += v`, borrowing `&mut xs[i]` and calling a mutating member `xs[i].add(v)` MUST need a mutable place: the list must be a `var` binding, a `var` field (reached through any path), or reached through `&mut` or a writable `Heap<T>` (`E4003` otherwise). Writing a `var` field of an element (`xs[i].done = true`) MUST NOT need a mutable list, since a `var` field is writable through any path. An assignment MUST drop the old element and move the value in.

#### Scenario: Writing an element of a list that is not mutable rejected
- **WHEN** `fun f(xs: &List<Int>) { xs[0] = 1 }` and `fun g() { val ys = listOf(1); ys[0] += 1 }` are checked
- **THEN** the type checker emits `E4003` for each

#### Scenario: Writing a field of an element of a shared list
- **WHEN** `struct Todo { var done: Bool }` is declared and `fun f(xs: &List<Todo>) { xs[0].done = true }` and `struct Bag { var items: List<Int> }` with `fun g(b: &Bag) { b.items[0] = 1 }` are checked
- **THEN** both typecheck: `done` is a `var` field, and `b.items` is a `var` field, so its list is a mutable place

### Requirement: For Loops Over Lists
`for (x in iterable)` MUST accept an iterable of type `List<T>`, `&List<T>` or `&mut List<T>`, behind any further `&`, `&mut` and `Heap<T>` layers, as well as a `Range`. The list MUST be evaluated once and borrowed for the whole loop, mutably when the iterable has a `&mut` type (`&mut xs`) and shared otherwise. A place MUST be borrowed where it lives, and any other iterable evaluated into a temporary that lives until the loop ends. Other types follow `loops`.

#### Scenario: Iterating a list of scalars
- **WHEN** `fun f(xs: List<Int>): Int { var total = 0; for (n in xs) { total += n }; return total }` is checked
- **THEN** the file typechecks successfully, `n` has type `&Int`, and `xs` is borrowed, not moved, by the loop

#### Scenario: Iterating a temporary list
- **WHEN** `fun make(): List<String> = listOf("a")` is declared and `fun f() { for (s in make()) println(s) }` is checked
- **THEN** the file typechecks successfully, and the temporary list lives until the loop ends

### Requirement: Loop Variables Borrow Elements
In a `for` loop over a list, the loop variable MUST be a fresh immutable binding of type `&T` in each iteration, or `&mut T` when the list is borrowed mutably, whatever `T` is, in a scope enclosing the body.

#### Scenario: Iterating elements that own storage
- **WHEN** `struct Todo { val title: String, var done: Bool }` is declared and `fun f(todos: &List<Todo>) { for (t in todos) { if (!t.done) println(t.title) } }` is checked
- **THEN** the file typechecks successfully, and `t` has type `&Todo`

#### Scenario: Iterating mutably
- **WHEN** `fun f() { var xs = listOf(1, 2); for (x in &mut xs) { *x += 1 }; var todos = listOf(Todo("a", false)); for (t in &mut todos) t.done = true }` is checked with that `Todo`
- **THEN** the file typechecks successfully: `x` has type `&mut Int` and `t` has type `&mut Todo`

#### Scenario: Writing through a shared loop variable rejected
- **WHEN** `fun f() { var xs = listOf(1); for (x in xs) { *x = 2 } }` is checked
- **THEN** the type checker emits `E4003`, because `x` is a shared borrow, with help suggesting `for (x in &mut xs)`

### Requirement: Lists Are Borrowed for Their Loop
The borrow of a `for` loop's list MUST be live from the loop's start until it ends, so that using the list in the body in a way that conflicts with that borrow MUST be rejected: a mutating call, an assignment to the list or an element, a move of the list, or a mutable borrow of it while it is borrowed shared, and any use of it while it is borrowed mutably (`E5003` to `E5005`). The diagnostic MUST label the loop's borrow and the next iteration as its later use.

#### Scenario: Adding to a list while iterating it rejected
- **WHEN** `fun f() { var xs = listOf(1, 2); for (x in xs) { if (x == 1) xs.add(3) } }` is checked
- **THEN** the borrow checker emits `E5003` at `xs.add(3)`, labelling the borrow of `xs` by the loop

#### Scenario: Reading a list iterated mutably rejected
- **WHEN** `fun f() { var xs = listOf(1); for (x in &mut xs) { println(xs.size) } }` is checked
- **THEN** the borrow checker emits `E5003` at `xs.size`

#### Scenario: Changing a list by index during an indexed loop
- **WHEN** `fun f() { var xs = listOf(1, 2); for (i in xs.indices) { xs[i] *= 2; xs.add(i) } }` is checked
- **THEN** the file is accepted: the loop iterates a `Range`, so it holds no borrow of `xs`

### Requirement: Element Borrows Borrow the List
A borrow of an element MUST be a borrow of a part of its list, which owns its elements, as a box owns its contents: while it is live, a use of the list that conflicts with it (a mutating member call, which borrows the whole list mutably, an assignment, a move, a drop) MUST be rejected (`E5003` to `E5006`). A borrow of an element returned from a function MUST follow the elision rules, as a borrow of a field does.

#### Scenario: Holding an element across an add rejected
- **WHEN** `fun f() { var xs = listOf(1, 2); val first = &xs[0]; xs.add(3); println(first) }` is checked
- **THEN** the borrow checker emits `E5003` at `xs.add(3)`, labelling the borrow `&xs[0]` and its later use in `println(first)`

#### Scenario: Replacing, moving or dropping a list while an element is borrowed rejected
- **WHEN** `fun f() { var xs = listOf("a"); val first = &xs[0]; xs = listOf(); println(first) }`, `fun g() { val xs = listOf("a"); val first = &xs[0]; val ys = xs; println(first) }` or `fun h(other: &String) { var first = other; if (other.length > 0) { val xs = listOf("a"); first = &xs[0] }; println(first) }` is checked
- **THEN** the borrow checker emits `E5004`, `E5005` or `E5006` respectively, because the list owns the borrowed element

#### Scenario: Returning an element borrow
- **WHEN** `fun first(xs: &List<String>): &String = &xs[0]` and `fun bad(): &Int { val xs = listOf(1); return &xs[0] }` are checked
- **THEN** the borrow checker accepts `first` and emits `E5008` for `bad`

### Requirement: Elements of One List Overlap
Two element places of one list MUST be treated as overlapping whatever their indices, as the borrow checker does not compare indices. A mutating member call's receiver MUST be borrowed after its arguments are evaluated, as every mutable receiver is, so its arguments may read the list.

#### Scenario: Two elements borrowed mutably rejected
- **WHEN** `fun f() { var xs = listOf(1, 2); val a = &mut xs[0]; val b = &mut xs[1]; *a = b }` is checked
- **THEN** the borrow checker emits `E5003` at `&mut xs[1]`

#### Scenario: Arguments read the list before a mutating call
- **WHEN** `fun f() { var xs = listOf(1); xs.add(xs.size); xs.add(xs[0]); xs[xs.size - 1] = 0 }` is checked
- **THEN** the file is accepted

### Requirement: Lists Compare Their Elements
`==` and `!=` MUST be accepted on two lists of the same type exactly when they are accepted on two values of its element type, and `contains` and `indexOf` MUST be accepted on a list exactly when `==` is on its element type. In a generic body, comparing lists, or calling `contains` or `indexOf`, whose element type mentions a type parameter MUST be rejected with `E4002`, as comparing two values of a type parameter is.

#### Scenario: Comparing lists and searching them
- **WHEN** `fun f(a: List<String>, b: &List<String>, name: String): Bool = a == b && a.contains(name) && a.indexOf("x") < 0` is checked
- **THEN** the file typechecks successfully, and `name` is borrowed, not moved, by `contains`

#### Scenario: Comparing lists of a type parameter rejected
- **WHEN** `fun <T> same(a: &List<T>, b: &List<T>): Bool = a == b` and `fun <T> has(a: &List<T>, x: &T): Bool = a.contains(x)` are checked
- **THEN** the type checker emits `E4002` for each

### Requirement: Lists Are Matched as Values
A `when` over a list, read through any `&`, `&mut` and `Heap<T>` layers, MUST accept value patterns, compared with `==` as "Lists Compare Their Elements" says, bindings, wildcards and `else`, as for a `String`: a list has no constructor patterns, so only a binding, a wildcard or `else` covers every list. A destructuring declaration of a list MUST be rejected with `E4024`, as for any type other than a struct.

#### Scenario: Matching a list
- **WHEN** `fun f(xs: List<Int>): Int = when (xs) { listOf(1) -> 1; val other -> other.size }` and `fun g(xs: &List<Int>): Int = when (xs) { listOf() -> 0; else -> 1 }` are checked
- **THEN** the file typechecks successfully

#### Scenario: Destructuring a list rejected
- **WHEN** `fun f(xs: List<Int>) { val (a) = xs }` is checked
- **THEN** the type checker emits `E4024`

### Requirement: Elements Are Stored Values
A value given to `listOf`, `add` or `insert`, or assigned to an element, MUST be stored in the list as a value given to a parameter of a type parameter is, with the same rules for function values: a closure that may hold borrows MUST be rejected with `E5007`, and one that owns its captures (`escaping-closures`) MUST be stored. An element that is a function value MUST be callable in place (`handlers[0]()`).

#### Scenario: A list of handlers
- **WHEN** `fun f() { var handlers = listOf<() -> Unit>(); handlers.add { println("hi") }; handlers[0]() }` is checked
- **THEN** the file typechecks and borrow-checks successfully

#### Scenario: Storing a borrowing closure rejected
- **WHEN** `fun f(xs: &mut List<() -> Unit>, r: &String) { xs.add { println(r) } }` is checked
- **THEN** the borrow checker emits `E5007`, because the closure holds the borrow `r`

#### Scenario: Storing a closure that copies through a borrow
- **WHEN** `fun main() { var handlers = listOf<() -> Unit>(); val n = 7; val r = &n; handlers.add { println(r) }; handlers[0]() }` runs with `--check-allocations`
- **THEN** stdout is `7`, and the exit status is 0: the stored closure owns a copy of the `Int` that `r` refers to

### Requirement: Higher-Order Helpers
`/prism/collections` MUST declare public extensions on `List<T>` written in Prism over the members, which a file calls after importing that module, like any imported extension (`standard-library`, "Library Names Are Imported"). Their function arguments MUST NOT be composable contexts and MUST NOT escape. Each MUST borrow its list, except `filter`, which consumes it.

#### Scenario: Helpers over a list of structs
- **WHEN** `struct Todo { val title: String, var done: Bool }` is declared and `fun f(todos: &List<Todo>): String = todos.joinToString { t -> t.title.clone() }` and `fun g(todos: &List<Todo>): Int = todos.count { t -> t.done }` are checked
- **THEN** the file typechecks, and each helper borrows the list

### Requirement: Visiting Helpers
`forEach` and `forEachIndexed` MUST call their action on each element in order, with its index for `forEachIndexed`:

| Helper | Signature |
|---|---|
| `forEach` | `fun <T> List<T>.forEach(action: (&T) -> Unit)` |
| `forEachIndexed` | `fun <T> List<T>.forEachIndexed(action: (Int, &T) -> Unit)` |

#### Scenario: Visiting with indices
- **WHEN** `fun main() { val xs = listOf(3, 1, 4, 1, 5); xs.forEachIndexed { i, x -> print(i * x) }; println() }` runs
- **THEN** it prints `018320` and a newline

### Requirement: Testing Helpers
`any`, `all` and `none` (`fun <T> List<T>.any(predicate: (&T) -> Bool): Bool`) MUST say whether some, every or no element satisfies `predicate`, calling it in order and stopping at the first element that decides. `count` MUST give the number of satisfying elements, and `indexOfFirst` the index of the first one, or `-1`; both take a `predicate: (&T) -> Bool` and return `Int`.

#### Scenario: any stops early
- **WHEN** `fun main() { val xs = listOf(1, 5, 9); println(xs.any { x -> print(x); x > 4 }) }` runs
- **THEN** it prints `15true`

#### Scenario: Counting and finding
- **WHEN** `fun main() { val xs = listOf(3, 1, 4, 1, 5); println(xs.count { x -> x == 1 }); println(xs.indexOfFirst { x -> x == 1 }); println(xs.all { x -> x > 0 }); println(xs.none { x -> x > 5 }) }` runs
- **THEN** it prints `2`, `1`, `true` and `true`, each on its own line

### Requirement: Mapping and Folding Helpers
These helpers MUST visit the elements in order:

| Helper | Signature |
|---|---|
| `map` | `fun <T, R> List<T>.map(transform: (&T) -> R): List<R>` |
| `fold` | `fun <T, R> List<T>.fold(initial: R, operation: (R, &T) -> R): R` |
| `sumOf` | `fun <T> List<T>.sumOf(selector: (&T) -> Int): Int` |
| `joinToString` | `fun <T> List<T>.joinToString(separator: &String = ", ", transform: (&T) -> String): String` |

`sumOf` overflowing an `Int` MUST be a runtime error.

#### Scenario: Running the mapping helpers
- **WHEN** `fun main() { val xs = listOf(3, 1, 4, 1, 5); println(xs.map { x -> x * 10 }.joinToString(separator = "-") { x -> x.toString() }); println(xs.fold(0) { a, x -> a * 10 + x }); println(xs.sumOf { x -> x }) }` runs with `--check-allocations`
- **THEN** it prints `30-10-40-10-50`, `31415` and `14`, each on its own line, and frees every allocation

### Requirement: Filtering Consumes the List
`consuming fun <T> List<T>.filter(predicate: (&T) -> Bool): List<T>` MUST give the elements that satisfy `predicate`, in order, moved out of the consumed list without being cloned, and MUST drop the others.

#### Scenario: filter consumes its list
- **WHEN** `fun f(): List<String> { val names = listOf("a", "bb", "c"); val short = names.filter { n -> n.length == 1 }; println(names.size); return short }` is checked
- **THEN** the borrow checker emits `E5001` at `names.size`, since `filter` consumed `names`

#### Scenario: Filtering strings frees the rest
- **WHEN** `fun main() { val names = listOf("a" + "", "bb" + "", "c" + ""); val short = names.filter { n -> n.length == 1 }; println(short.joinToString { n -> n.clone() }) }` runs with `--check-allocations`
- **THEN** it prints `a, c`, and every string, kept or dropped, is freed exactly once

### Requirement: Lists Answer Membership Tests
`x in xs` and `x !in xs` on a `List<T>`, read through any `&`, `&mut` and `Heap<T>` layers, MUST call its `contains` member, declared `intrinsic operator` by `/prism/core`, borrowing `x`; they MUST be accepted exactly when `contains` is (`==` on `T`).

#### Scenario: Membership in a list
- **WHEN** `fun f(names: &List<String>, n: String): Bool = n in names && "x" !in names` is checked
- **THEN** the file typechecks, each test calling the `contains` member with `n` and `"x"` borrowed, and `n` is not moved

#### Scenario: Membership in a list of a type parameter rejected
- **WHEN** `fun <T> has(xs: &List<T>, x: &T): Bool = x in xs` is checked
- **THEN** the type checker emits `E4002`, as for `xs.contains(x)`

## Design Rationale
Decisions from `collections` (planned autonomously on 2026-10-18, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **A built-in type now, shaped for the bundled library** (D1). A list needs raw, uninitialized, growable memory and element moves by address, which Prism cannot express without an unsafe layer, so its storage operations are lowered by the compiler wherever its declaration lives; and `state-handles`, the todo app and the compose runtime need it before `standard-library`. Its members are extension records with receiver modes and generic signatures, the data `intrinsic` declarations in a bundled file would produce, and `standard-library` moved them into `/prism/collections` as `intrinsic` declarations unchanged. Rejected: waiting for `standard-library`; a library type over an unsafe layer; a fixed-capacity array first.
- **`Type::List`, a structural built-in with a reserved name** (D2). Like `Heap<T>`, so every exhaustive match over types must decide what a list is, where a nominal built-in struct (as `Range` is) would enter every struct path as a fieldless struct with unforced special cases. `List` is reserved (`E4010` for a declaration or type parameter, `E4001` as a value, keeping `List(size) { init }` addable); a shadowable name would let `List<Int>` mean different things in different files. Extensions on lists share `ReceiverKey::List`. A list is an indirection for `E4023`, but `E4027` looks through it as through `Heap`. Rejected: a nominal struct, a shadowable name, `Vec`/`ArrayList`.
- **One list type; mutability comes from the place** (D3). With single ownership and exclusive `&mut`, `&List<T>` already is the read-only view, so Kotlin's `List`/`MutableList` split, which exists because its lists are shared references, would double the API for nothing. The cost is `var xs = listOf<Int>()` where Kotlin writes `val xs = mutableListOf<Int>()`; `E4003` on a `val` list says how to change it.
- **`listOf` is the one variadic built-in** (D4), typed at each call as a generic function of exactly `n` parameters of `T`, so explicit arguments, expected types, joins, `E4004` and `E4013` come from generic call checking unchanged, linear in `n`. It is a rule-typed intrinsic of the prelude module `/prism/collections` (`standard-library`), so a declaration shadows it, and becomes an ordinary library function once `vararg` exists. Since `explicit-library` there is no prelude: `listOf` and the helpers are imported with `/prism/collections`, while the list members stay everywhere through the member modules (`standard-library`). A trailing lambda is an ordinary argument, bound like any call's to the last parameter, so it is the last element (`listOf { 1 }` holds one function value, D22): rejecting it would special-case one built-in. Rejected: `mutableListOf`, constructors, `emptyList()`, adding `vararg` here. Superseded by `vararg` D6 and D10, below.
- **Kotlin's member names, with Prism's ownership** (D5). `insert(index, element)` replaces Kotlin's `add(index, element)`, since Prism has no overloading; `contains`/`indexOf` borrow their argument; `add` returns `Unit`; `removeLast` and `reverse` are the building blocks of an O(n) consuming `filter` in Prism. There is no `get`/`set`: indexing is the way. Deferred: `remove(element)` (ambiguous beside `removeAt` on an `Int` list), `first()`, `last()`, `getOrNull`.
- **Members are built-in extension records that win over extensions** (D6), consulted after fields, `clone()` and `toString()` and before user extensions, then run through the ordinary extension path (receiver modes, layers, safe calls, generic inference, receivers borrowed after arguments). A same-named extension on `List` could never be called, so it is `E4010`. In an extension on a list, a bare `add(x)` is `this.add(x)`, as a receiver's extensions are (found at review). Rejected: a special case per member; members as imported extensions a file could shadow. Since `standard-library` the records come from the `intrinsic` declarations of `/prism/collections`, and `E4010` names that module.
- **Elements are places** (D7): `xs[i]` is the index place the typed tree reserved, so copy-out, `E4017` (with `clone()` and `removeAt` help), in-place borrows, assignments dropping the old element, compound assignments and writes through field and receiver paths need no new rule. Rejected: Kotlin's `get`/`set` operator calls, under which `xs[i].done = true` would write a temporary.
- **Bounds are checked at every access** (D8), as an unsigned compare, after the access's operands are evaluated and before the list changes; a failure is a located runtime error (status 101), as string indexing is. Rejected: unchecked indexing (against the zero-cost memory safety invariant), a location-free error.
- **`for (x in list)` borrows the list and binds `&T`** (D9), shared unless the iterable's type is `&mut`, so the variable's type never depends on `T` and nothing is copied; operators, conditions and value positions read through references, so `for (n in numbers) total += n` reads as in Kotlin, and iterator invalidation is the existing `E5003`. Rejected: copying `Copy` elements, consuming iteration by default (Rust's `for x in v`), iterating a snapshot (needs shared ownership).
- **No iteration protocol yet** (D10). `Range` and `List` are the two built-in iterables, lowered through one loop shape. Kotlin's `iterator()` protocol needs an iterator holding a borrow (struct fields of reference type, i.e. lifetimes) and a lending `next()`; internal iteration cannot carry `break`, `continue` or `return`; a cursor convention would be replaced once traits define the protocol properly.
- **Element borrows use the existing rules** (D11). An index projection is owned by its list, as a box's contents are, and two indices of one list always overlap: the borrow checker never compares indices, so it does not depend on constant folding. Swapping or borrowing two elements waits for a `swap(i, j)` member.
- **Equality where the element type has it** (D12): `==`, `contains` and `indexOf` follow the rule for `==` on a type parameter (`E4002` when the element type mentions one), so no bound is invented before traits.
- **Higher-order helpers belong to the bundled library** (D17). `forEach`, `map`, `filter`, `any`, `joinToString` and their relatives are a few lines of Prism over these members, so they are generic Prism code in `/prism/collections` (`standard-library`) rather than MIR expansions; `filter` consumes its list instead of cloning what it keeps. A closure passed to `forEach` is not a composable context, so composables are emitted from `for` loops.
- **A `collections` capability, plus stage deltas** (D18). The language rules live here; runtime meaning in `execution`, representation in `code-generation`, tree and MIR shapes in `typed-tree` and `mir`, and the diagnostics catalog rows were widened directly.
- **Compile-time cost** (audited 2026-10-19). `listOf` is one generic call, linear in its arguments; members are one table lookup; elements, loops and borrows reuse places, the loop lowering and the conflict test, and add no analysis. Code is per list type and unit, not per site.

Decisions from `operator-conventions` (planned autonomously on 2026-10-20 for part L1 of the review's agreed item A4, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`; the conventions themselves are in `operators`):

- **Lists answer `in`; other types are indexed and iterated through operators** (D8, D9, D11). `x in xs` calls the intrinsic `contains`, now declared `intrinsic operator`; indexing or iterating any other type calls its `get` or cursor operators, so `List` keeps its built-in places and loops and an operator function on `List` that they would shadow is `E4010`.

Decisions from `vararg` (part L4 of the review's agreed item A4, user direction 2026-10-20; planned autonomously on 2026-10-20, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`; the rules themselves are in `vararg-parameters`):

- **`listOf` is an ordinary vararg function** (D6, D10; supersedes D4's rule-typed `listOf` and D22's trailing lambda as its last element). `public fun <T> listOf(vararg elements: T): List<T> = elements`, typed as any vararg call with the same inference as before and taking a spread (`listOf(elements = *xs)` gives `xs` back); a trailing lambda never binds to a vararg, so `listOf({ 1 }) { 2 }` is `E4004`, as in Kotlin. The compiler keeps only the list construction (`builtin varargList<E>`), which a Rust-backed `List` needs; each element type adds one small instance of `listOf` and each list one call.

Decisions from `core-library-in-prism` (the core half of the review's agreed item A4, user direction 2026-10-20 for writing the library in Prism over the smallest intrinsic core with no `unsafe`; planned autonomously on 2026-10-20, refined while implementing and reviewing the change, and logged in `docs/decisions-for-review.md`):

- **The list members belong to `/prism/core`** (D3, D4). The members of `List<T>` moved from `/prism/collections` to `/prism/core`, the one member module, which `/prism/collections` imports for its helpers. `isEmpty()`, `isNotEmpty()` (over `size`) and `indices` (`0..<size`, an extension property) are written in Prism, one small instance per element type; `size`, `contains`, `indexOf` and the mutating members stay intrinsics, since they read or move a Rust-backed buffer or need `==` on `T`.
