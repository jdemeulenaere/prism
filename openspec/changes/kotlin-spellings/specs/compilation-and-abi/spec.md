# Spec Delta: compilation-and-abi

## MODIFIED Requirements

### Requirement: Library Declarations in the ABI
Phase 1 MUST extract and hash a library module's ABI as a workspace file's, from its syntax tree alone. An exported function's entry MUST record whether it is ordinary, intrinsic or external. An exported extension property of any module MUST record its type parameters, receiver type, name, type, writability and whether it is intrinsic. Both MUST be covered by the ABI hash and shown by `prism abi` with their modifiers (`public val Int.dp: Dp`). A getter's body MUST NOT be part of the ABI.

#### Scenario: The ABI of a library module
- **WHEN** the ABI of `/prism/core` is extracted
- **THEN** it holds `public intrinsic mut fun <T> List<T>.add(element: T): Unit`, `public intrinsic val <T> List<T>.size: Int`, the ordinary `public fun <T> List<T>.isEmpty(): Boolean` and the property `public val <T> List<T>.indices: Range`, and changing an entry from intrinsic to ordinary changes the module's ABI hash

#### Scenario: Editing a getter recompiles nothing downstream
- **WHEN** `lib/geo.prism` exports `public struct Box : Copy { val w: Int }` and `public val Box.twice: Int get() = w * 2`, `app/main.prism` imports `/lib/geo` and prints `Box(3).twice`, the program has been run, and the getter's body becomes `w + w + 1`
- **THEN** the ABI hash of `lib/geo` is unchanged, and the next `prism run --explain-cache app/main.prism` prints `7`, `  checked lib/geo.prism` and `  reused app/main.prism`

#### Scenario: A property's type is part of the ABI
- **WHEN** the exported `public val Box.twice: Int get() = w * 2` of `lib/geo.prism` becomes `public val Box.twice: Double get() = 2.0`
- **THEN** the ABI hash of `lib/geo` changes, and a file importing it is checked again

### Requirement: Hook Instances Are Planned From Summaries
Each file's summary MUST request the drop hook instance of every generic type with a drop hook that the types its bodies drop or clone, and the type arguments of its generic calls, reach through fields, payloads, nullables, boxes, lists and function environments, and the clone hook instance of each such type that is `Clone` at its type arguments. A generic's summary MUST request them with its own type parameters left as they are, which planning substitutes as it does for calls.

#### Scenario: Hook instances of a generic type
- **WHEN** `lib/own.prism` declares `public struct Owned<T>(val v: T)` and `operator mut fun <T> Owned<T>.drop() { println("drop owned") }`, and `app/main.prism` imports `/lib/own` and declares `fun <T> hold(x: T) {}` and `fun main() { hold(Owned(1)); val xs = listOf(Owned("a")) }`
- **THEN** `prism check --explain-cache app/main.prism` lists `  instantiate lib/own::Owned.drop<Int>` and `  instantiate lib/own::Owned.drop<String>`, and `prism run --check-allocations app/main.prism` prints `drop owned` twice

#### Scenario: A hook instance requested inside a generic
- **WHEN** `app/main.prism` declares `struct Owned<T>(val v: T)`, `operator mut fun <T> Owned<T>.drop() { println("drop owned") }`, `fun <T> wrap(x: T) { val o = Owned(x) }` and `fun main() { wrap(true) }`
- **THEN** `prism check --explain-cache app/main.prism` lists `  instantiate app/main::wrap<Boolean>` and `  instantiate app/main::Owned.drop<Boolean>`, and running it prints `drop owned`

#### Scenario: Hook requests join the polymorphic recursion check
- **WHEN** `app/main.prism` declares `struct Owned<T>(val v: T)`, `operator mut fun <T> Owned<T>.drop() { val deeper = Owned(listOf<T>()) }` and `fun main() { val o = Owned(1) }`, and `prism check app/main.prism` runs
- **THEN** it reports `E6004` naming `app/main::Owned.drop`, whose instances would request `Owned.drop<List<T>>` without end, as it reports polymorphic recursion through calls across files

## ADDED Requirements

### Requirement: Spellings Stay Out of the ABI
A file's ABI and its ABI hash MUST NOT depend on which accepted spelling the file uses, `@Composable` or `compose`, `Boolean` or `Bool`, nor on the annotations the compiler ignores and their arguments (`standard-library`). An ABI's text MUST print types in Kotlin's spelling (`Boolean`, `@Composable () -> Unit`).

#### Scenario: Two spellings, one ABI hash
- **WHEN** one file exports `@Composable public fun Row(on: Boolean, content: @Composable RowScope.() -> Unit) { }` with `public struct RowScope : Copy {}`, and another the same declarations written `public compose fun Row(on: Bool, content: compose RowScope.() -> Unit) { }`
- **THEN** the two files have the same ABI hash

#### Scenario: Ignored annotations are no part of the ABI
- **WHEN** `public fun area(w: Int, h: Int): Int = w * h` gains `@Deprecated("Use size")` and `@Suppress("unused")`, and its parameter `w` gains `@Suppress("x")`
- **THEN** the file's ABI hash is unchanged

### Requirement: Constants and Composable Getters in the ABI
The entry of an exported `const val` MUST record that it is constant, and the entry of an exported extension property that its getter is composable. The ABI hash MUST cover both, and an entry that is neither MUST keep the hash it had.

#### Scenario: Constness changes the ABI hash
- **WHEN** `public val Limit: Int = 30` becomes `public const val Limit: Int = 30`
- **THEN** the file's ABI hash changes, and editing the constant's initializer afterwards does not change it

#### Scenario: A composable getter changes the ABI hash
- **WHEN** `public val Theme.accent: Int get() = base` becomes `public val Theme.accent: Int @Composable get() = base`
- **THEN** the file's ABI hash changes, and an importer reading `theme.accent` outside a composable context reports `E4008`
