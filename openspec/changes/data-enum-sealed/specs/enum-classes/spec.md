## Purpose

Kotlin's enum classes in Prism: how entries are declared and constructed, their properties, members and bodies, `name`, `ordinal`, `entries` and `valueOf`, their equality, hash, text and order, how an enum value is held in typed code and in a word, and what they cost.

## ADDED Requirements

### Requirement: An Enum Class Declares Its Entries
`enum class Name [(constructor)] [: Interfaces] { entries [; members] }` MUST declare a type whose only values are its entries, in order, each written as a name with optional constructor arguments and an optional body, separated by commas, with `;` before members. Its constructor MUST be private: constructing an enum class elsewhere MUST be `E4047`. Two entries of one name MUST be `E4010`.

#### Scenario: Entries with arguments and members
- **WHEN** `enum class Color(val rgb: Int) { Red(0xFF0000), Green(0x00FF00), Blue(0x0000FF); fun label(): String = "$name=$rgb" }` is declared and a `main` prints `Color.Green.name`, `Color.Green.ordinal`, `Color.Green.label()`, `Color.Red` and `Color.Blue.rgb`, with `--check-allocations`
- **THEN** stdout is `Green`, `1`, `Green=65280`, `Red` and `255`, as Kotlin 2.1 prints them, and the exit status is 0

#### Scenario: An enum class is not constructed
- **WHEN** with that `Color`, `fun f(): Color = Color(1)` is checked
- **THEN** the type checker emits `E4047`, saying that an enum class cannot be instantiated

### Requirement: Entries, valueOf, Order and Text
An enum class MUST have `entries`, a `List` of its entries in order, and `valueOf(name: String)`, which MUST raise the run-time error `IllegalArgumentException` with Kotlin's message `No enum constant <package>.<Enum>.<name>` for an unknown name. `compareTo` and `<` MUST order entries by ordinal, `compareTo` giving the difference of ordinals. `toString()` MUST give `name` unless overridden.

#### Scenario: Kotlin's members of an enum
- **WHEN** a file of `package probe` declares `enum class Plain { A, B, C }` and a `main` prints each of `Plain.entries` with `print`, `Plain.entries.size`, `Plain.valueOf("B")`, `Plain.A < Plain.C`, `Plain.A.compareTo(Plain.C)` and `Plain.valueOf("A") == Plain.A`, then calls `Plain.valueOf("D")`
- **THEN** stdout is `ABC3`, `B`, `true`, `-2` and `true`, and the program then reports `No enum constant probe.Plain.D` as an uncaught `IllegalArgumentException` (a list prints `[A, B, C]` from the collections' flag day, when `entries` becomes Kotlin's `List`)

#### Scenario: A nullable entry printed
- **WHEN** `enum class Tone { Low, Mid }` and `enum class Size(val w: Int) { Small(1), Big(2) }` are declared and a `main` prints `a`, `b` and `c` declared `val a: Tone? = null`, `val b: Tone? = Tone.Mid` and `val c: Size? = Size.Big`, then `"$a $b $c"`
- **THEN** stdout is `null`, `Mid`, `Big` and `null Mid Big`

### Requirement: Equality and Hash of Entries
Two enum values MUST be equal, by `==` and by `===`, exactly when they are the same entry; `equals` and `hashCode` MUST NOT be overridden (`E4046`). An entry's hash MUST be the hash of the text of its package, its enum class's qualified name and its own name, joined by dots, the same in every run.

#### Scenario: A fixed hash per entry
- **WHEN** a file of `package probe` declares `enum class Plain { A, B }` and a `main` prints `Plain.B.hashCode() == "probe.Plain.B".hashCode()` and `Plain.A == Plain.B`
- **THEN** stdout is `true` and `false`

### Requirement: An Enum Value Is an Ordinal or an Immediate
An enum value MUST be its ordinal in typed code and, in a word (`Any`, a type parameter, a nullable `E?`, a list, a state), a narrow immediate carrying the enum class's registered type id and the ordinal, so that no enum value is ever allocated or counted. An enum class MUST be a valid type argument, convert to `Any`, and be tested and cast with `is` and `as`.

#### Scenario: Enum values through words
- **WHEN** `enum class Plain { A, B, C }` and `class Box<T>(val value: T)` are declared and a `main` stores `Plain.C` in an `Any`, prints `x is Plain`, `x as Plain`, `Box(Plain.B).value`, `(x as? Plain)?.ordinal ?: -1` and the elements of `listOf<Any>(Plain.A, 1)`, with `--check-allocations`
- **THEN** stdout is `true`, `C`, `B`, `2`, `A` and `1`, and the exit status is 0, and no allocation was made for an enum value

#### Scenario: Two enum classes' entries of one ordinal
- **WHEN** `enum class Color { Red, Green }` and `enum class Size { Small, Large }` are declared and a `main` stores `Color.Red` and `Size.Small`, both of ordinal 0, in `Any`s and compares and tests them, then casts the second to `Color`
- **THEN** the words are not equal, `Color.Red is Size` and `Size.Small is Color` are `false`, their hashes and texts differ, and the cast reports a class-cast error naming both types

### Requirement: Properties of Entries Are Initialized on First Access
An enum class whose entries pass constructor arguments or whose body declares stored properties MUST construct all its entries' properties together on the first access to one of them, in entry order, as a top-level value is initialized on its first read: a read during that initialization MUST raise the top-level value's error, and an initializer that raises MUST leave them uninitialized. `name`, `ordinal`, `toString()` and `hashCode()` MUST need no initialization.

#### Scenario: Entries constructed on first access
- **WHEN** `fun loud(n: Int): Int { println("make $n"); return n }` and `enum class E(val v: Int) { A(loud(1)), B(loud(2)) }` are declared and `fun main() { println(E.B.name); println(E.B.v); println(E.A.v) }` runs
- **THEN** stdout is `B`, `make 1`, `make 2`, `2` and `1`, one per line

### Requirement: Entries May Override Members
An entry MAY have a body that overrides the enum class's abstract or open members and declares private functions; an enum class with an abstract member MUST have every entry override it (`E4047`). A stored property declared in an entry's body MUST be `E4044`, not supported yet. A call of an overridden member MUST run the entry's override.

#### Scenario: Operators as entries
- **WHEN** `enum class Op { Plus { override fun apply(a: Int, b: Int): Int = a + b }, Times { override fun apply(a: Int, b: Int): Int = a * b }; abstract fun apply(a: Int, b: Int): Int }` is declared and a `main` prints `Op.Plus.apply(2, 3)`, `Op.Times.apply(2, 3)` and `Op.Times`
- **THEN** stdout is `5`, `6` and `Times`

#### Scenario: A property in an entry's body
- **WHEN** `enum class R { A { val inner: Int = 1 }, B }` is checked
- **THEN** the type checker emits `E4044`, saying that properties in an entry's body are not supported yet

### Requirement: Enum Classes Implement Interfaces
An enum class MUST implement `Comparable` of itself, and MAY list interfaces it implements; an interface call on an enum value held as a word MUST run the member of its entry.

#### Scenario: Enums sorted and called through an interface
- **WHEN** `interface Labelled { fun label(): String }`, `enum class Size : Labelled { Big, Small; override fun label(): String = "size " + ordinal }` and `fun <T : Comparable<T>> larger(a: T, b: T): T = if (a < b) b else a` are declared and a `main` prints `larger(Size.Big, Size.Small)` and `(Size.Small as Labelled).label()`
- **THEN** stdout is `Small` and `size 1`

### Requirement: A When Over an Enum Class
A `when` whose subject is an enum class MUST accept its entries as conditions, qualified or by their bare names, MUST be exhaustive when its branches name every entry, and a bare entry name MUST also resolve inside the enum class's own body.

#### Scenario: The todo filter
- **WHEN** `class TodoItem(val done: Boolean)` and `enum class TodoFilter(val label: String) { All("All"), Active("Active"), Done("Done"); fun shows(item: TodoItem): Boolean = when (this) { All -> true; Active -> !item.done; Done -> item.done } }` are declared and a `main` prints, for each of `TodoFilter.entries`, its `label` and `shows(TodoItem(true))`
- **THEN** stdout is `All true`, `Active false` and `Done true`, one per line

### Requirement: Enum Classes Are Measured Against Targets
`data_timing.rs` MUST report, on a release build, a `when` over an enum class of three entries (target 0.3 ns), a read of an entry's `String` property (1.5 ns) and an enum value stored in an `Any?` (0.1 ns), each over its baseline loop, and MUST fail on a missed target only with `PRISM_ASSERT_TIMING=1`.

#### Scenario: The enum figures
- **WHEN** `cargo test --release -p prism-cli --test data_timing -- --ignored --nocapture` runs
- **THEN** it prints the three enum figures beside their targets
