## ADDED Requirements

### Requirement: Type Aliases Are Expanded Where They Are Used
A type alias MUST stand for its expansion, with its type arguments substituted, wherever a type is written, in its file and in the files importing it when it is exported. An alias of a class type MUST also name the class's constructor. A wrong number of type arguments MUST be `E4020`.

#### Scenario: Aliases of a function type and of a generic class
- **WHEN** `typealias Handler = (Int) -> Int`, `class Box<T>(val value: T)`, `typealias IntBox = Box<Int>` and `fun apply(h: Handler, b: IntBox): Int = h(b.value)` are declared and a `main` prints `apply({ it + 1 }, IntBox(2))`
- **THEN** stdout is `3`

#### Scenario: An alias given the wrong number of arguments
- **WHEN** `typealias Grid<T> = Box<Box<T>>` is declared and `fun f(g: Grid<Int, Int>) {}` is checked
- **THEN** the type checker emits `E4020`

### Requirement: A Type Alias Is Checked at Its Declaration
A type alias whose expansion reaches the alias itself, or one more visible than a type its expansion names, MUST be `InvalidTypeAlias` (`E4050`), reported at the alias, with Kotlin's words ("recursive type alias", "exposes its expansion").

#### Scenario: Recursive and exposing aliases
- **WHEN** `typealias A = Box<B>`, `typealias B = Box<A>`, `class Hidden` and `public typealias Shown = Hidden` are checked in one file with `class Box<T>(val value: T)`
- **THEN** the type checker emits `E4050` for `A` and `B`, each naming the cycle, and for `Shown`, naming `Hidden`
