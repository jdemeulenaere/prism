## MODIFIED Requirements

### Requirement: An Any Has a Text Form
An `Any` MUST be accepted wherever a value with a text form is: as an argument of `print` and `println`, and as a part of a string template, each giving the text its `toString()` returns. An `Any?` has the text `null` for null, like any nullable of a type with a text form (`type-system`, "A Nullable Template Part Prints Null"), as a printed argument and as a template part.

#### Scenario: Printing a word
- **WHEN** `fun f(x: Any, y: &Any): String { println(x); print(y); return "x = $x" }` is checked, and then `fun g(z: Any?): String = "$z"`
- **THEN** both typecheck, and `g(null)`, `g(1)` and `g("a")` give `null`, `1` and `a`; `println(w)` of an `Any?` holding null prints `null`, as Kotlin 2.1 does

### Requirement: The Core Module
`/prism/core` MUST declare `print` and `println` as public intrinsics, and nothing else. The member files MUST declare the built-in types' members and the collection interfaces: `/prism/core/primitives` the `toString()` of `Int`, `Double`, `Bool` and `Char`, in Prism, and the intrinsic `val String.length: Int`; `/prism/collections/iterator`, `iterable`, `collection`, `list`, `set` and `maps` the interfaces of collections (collections).

#### Scenario: Core names need no import
- **WHEN** a file without imports declares `fun f(): Int { val s = 42.toString(); return s.length }`
- **THEN** it typechecks: `toString()` and `length` are members of built-in types

#### Scenario: Core functions are imported
- **WHEN** `import /prism/core` and `fun main() { val s = 42.toString(); println(s.length) }` run, and the same `main` is checked without the import
- **THEN** the first prints `2`, and the second is rejected with `E4001` for `println` alone

#### Scenario: Declarations of the core module
- **WHEN** `prism abi` prints the ABIs of the member files
- **THEN** that of `/prism/core/primitives` holds `public fun Int.toString(): String` and `public intrinsic val String.length: Int`, that of `/prism/collections/list` holds `public interface List<out E> : Collection<E>` with `public operator fun get(index: Int): E`, and none holds an external

### Requirement: Member Files
The members of the built-in types MUST be the extensions on them that `/prism/core/primitives` declares, and the collection interfaces MUST be those `/prism/collections/iterator`, `iterable`, `collection`, `list`, `set` and `maps` declare. Every workspace file MUST see them without an import, and nothing else of those files; members MUST take precedence over every extension, the file's own included. Member files MUST hold declarations only, bodies of one expression aside.

#### Scenario: A member wins over the file's own extension
- **WHEN** a file declares `fun <T> List<T>.isEmpty(): Boolean = true` and `fun main() { println(listOf(1).isEmpty()) }`
- **THEN** the program runs and prints `false`: the member `isEmpty` of `Collection<E>` declared by `/prism/collections/collection` always takes precedence over the file's own extension

#### Scenario: The interfaces need no import
- **WHEN** a file without imports declares `fun f(a: List<Int>, b: MutableMap<String, Set<Int>>, c: Iterable<String>): Int = a.size + b.size`
- **THEN** the file typechecks

### Requirement: Built-In Types and Their Members Need No Import
The built-in types `Int`, `Double`, `Bool`, `Char`, `String`, `Unit`, `Nothing`, `Heap`, `Rc` and `Range`, the collection interfaces, and their members, MUST be in scope in every workspace file without an import. A built-in type's members MUST be the compiler's built-in members (`clone()`, `unbox()`) and the extensions that the library's member files declare on it, intrinsic or written in Prism ("Member Files").

#### Scenario: Members need no import
- **WHEN** a file without imports declares `fun f(xs: MutableList<Int>, s: &String): Int { xs.add(1); if (xs.isEmpty()) return 0; return xs.size + s.length + 42.toString().length + xs.indexOf(1) }`
- **THEN** the file typechecks

#### Scenario: An extension of a built-in type from another module is imported
- **WHEN** a file without imports declares `fun f(): Int { val d = 16.dp; return 0 }`
- **THEN** the type checker emits `E4006` for `dp`, with help naming `import /prism/compose/ui/dp`

#### Scenario: A share needs no import
- **WHEN** a file without imports declares `fun f(r: &Rc<String>): Rc<String> = r.clone()` and `fun g(): Int = Rc(1)`
- **THEN** the file typechecks

### Requirement: The Library's Files
The bundled library MUST be the files `core`, `system` and `composer` of `library/prism/` and the files of its directories `core`, `text`, `collections` and `compose/{runtime,ui,foundation,layout,material3}`: Compose's module split, then one file per component or concept after Compose's and Kotlin's source files, named in lower case with `_` between words. A file's module path MUST be its path, which an import names (`import /prism/compose/material3/button`).

#### Scenario: A screen with the library's imports
- **WHEN** a file declares `import /prism/compose/layout/column`, `import /prism/compose/layout/padding`, `import /prism/compose/material3/text`, `import /prism/compose/ui/dp`, `import /prism/compose/ui/modifier`, `import /prism/compose/ui/run_app` and `fun main() { runApp { Column(modifier = Modifier.padding(8.dp)) { Text("a") } } }`, and runs with `--headless --check-allocations` and the script `dump`
- **THEN** the dump holds a `column #1` line with `padding(8)` and a `text #2` line showing `"a"`, stderr is empty and the exit status is 0

#### Scenario: The files of each directory
- **WHEN** `library_tests.rs` lists the bundled files by directory
- **THEN** `core` holds `primitives`, `equality` and `pair` among its files; `collections` holds the member files `iterator`, `iterable`, `collection`, `list`, `set` and `maps`, the implementation files `array_list`, `hash_map`, `linked_hash_map`, `hash_set`, `empty` and `vararg_list`, a file per constructor family (`list_of`, `mutable_list_of`, `set_of`, `map_of`) and a file per operator or family of operators; and the `compose` directories hold the files they held before, `measurable` and `placeable` declaring interfaces and classes

#### Scenario: A former module is not a file
- **WHEN** a file declares `import /prism/collections` and `fun main() { val xs = listOf(1) }`
- **THEN** resolution fails with `FileNotFound` (`E1002`), whose help lists the files of the library directory `prism/collections` as the imports to choose from, `import /prism/collections/list_of` among them

## ADDED Requirements

### Requirement: Comparable and Comparator Are Library Interfaces
`/prism/core/comparable` MUST declare `public interface Comparable<in T> { public operator fun compareTo(other: T): Int }` and `/prism/core/comparator` `public fun interface Comparator<in T> { public fun compare(a: T, b: T): Int }`, each in a file of its own. A class MUST be able to implement either, a lambda to convert to a `Comparator`, and a `Comparable` class to be ordered with `<`.

#### Scenario: Ordering money two ways
- **WHEN** `class Money(val cents: Int) : Comparable<Money> { override fun compareTo(other: Money): Int = cents - other.cents }` is declared and `fun main() { val a = Money(3); val b = Money(5); val byDescending = Comparator<Money> { x, y -> y.cents - x.cents }; val anything = Comparator<Any> { x, y -> 0 }; val loose: Comparator<Money> = anything; println(a < b); println(byDescending.compare(a, b)); println(loose.compare(a, b)) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `2` and `0`, one per line, and the exit status is 0: a `Comparator<Any>` is a `Comparator<Money>`

### Requirement: Numbers, Characters, Booleans and Strings Are Comparable
`Int`, `Long`, `Short`, `Byte`, `Char`, `Float`, `Double`, `Boolean` and `String` MUST implement `Comparable<Self>`, so that they satisfy a bound `T : Comparable<T>` and a call of `compareTo` through `Comparable` gives Kotlin's order: `Double`'s total order (`-0.0 < 0.0`, NaN above every number), `false < true`, strings by UTF-16 units.

#### Scenario: Scalars where a Comparable is expected
- **WHEN** `fun <T : Comparable<T>> larger(a: T, b: T): T = if (a > b) a else b` is declared and `fun main() { println("${larger(1, 2)} ${larger("b", "a")} ${larger(-0.0, 0.0)} ${listOf(3, 1, 2).sorted()} ${listOf(Double.NaN, 1.0).sorted()}") }` runs with `--check-allocations`
- **THEN** stdout is `2 b 0.0 [1, 2, 3] [1.0, NaN]`, as Kotlin 2.1, and the exit status is 0

## REMOVED Requirements

### Requirement: The Collections Module Declares Lists and Their Helpers
**Reason**: The collections directory declares Kotlin's interfaces, classes, constructors and operators (collections, "The Collection Operators"; "The Library's Files").
**Migration**: Import the file of each name used, as before.

### Requirement: Intrinsic Operators
**Reason**: The one intrinsic operator was the built-in list's `contains`; the interfaces' `contains` is an ordinary operator member.
**Migration**: None.

### Requirement: Comparable and Comparator
**Reason**: Replaced by "Comparable and Comparator Are Library Interfaces", which keeps its statement and first scenario, and "Numbers, Characters, Booleans and Strings Are Comparable", which replaces the scenario "Numbers are not comparable yet" (D17).
**Migration**: None: `larger(1, 2)` is accepted.
