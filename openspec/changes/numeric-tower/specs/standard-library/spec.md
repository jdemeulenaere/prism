## ADDED Requirements

### Requirement: The Core Module Declares the Number Members
`/prism/core` MUST declare, for the number types: `toString()` of `Byte`, `Short`, `Long` and `Float`, in Prism; and, as public intrinsics, the conversions of type-system's "Number Conversions Are Members", the bit functions of "Bit Functions", `val Char.code: Int` and `fun Int.toChar(): Char`. As members of built-in types they MUST need no import.

#### Scenario: Number members in the ABI of the core module
- **WHEN** `prism abi` prints the ABI of `/prism/core`
- **THEN** it holds `public intrinsic fun Int.toLong(): Long`, `public intrinsic fun Double.toFloat(): Float`, `public intrinsic fun Long.shl(bitCount: Int): Long`, `public intrinsic fun Int.and(other: Int): Int`, `public intrinsic fun Long.inv(): Long`, `public intrinsic val Char.code: Int`, `public intrinsic fun Int.toChar(): Char`, `public fun Long.toString(): String` and `public fun Byte.toString(): String`

#### Scenario: Number members need no import
- **WHEN** a file without imports declares `fun f(l: Long, c: Char): Int = (l shr 3).toInt() + c.code`
- **THEN** it typechecks

## MODIFIED Requirements

### Requirement: The Compose Module
`/prism/compose/runtime` MUST declare the composables `remember`, `key` and `currentComposer` as intrinsics, and in Prism: `Composition`, a `@Keeper` struct with a private handle and a drop hook disposing it; `composition`, `setContent` and `recompose`, annotated `@DrivesComposition`, the first two taking their content by value; `dump`; `RecomposeScope : Copy` over a private word, with `invalidate`; and `currentRecomposeScope`, annotated `@ExplicitGroupsComposable`.

#### Scenario: Signatures of the compose module
- **WHEN** `prism abi` prints the ABI of `/prism/compose/runtime`
- **THEN** it holds `@Keeper public struct Composition` with the private field `handle: Long`, `@DrivesComposition public fun composition(content: compose () -> Unit): Composition`, `@DrivesComposition public fun Composition.setContent(content: compose () -> Unit): Unit`, `@DrivesComposition public fun Composition.recompose(): Bool`, `public fun Composition.dump(): String`, `public intrinsic compose fun <T> remember(calculation: () -> T): T`, `public intrinsic compose fun key(value: Int, content: compose () -> Unit)`, `public intrinsic compose fun currentComposer(): Long`, `public struct RecomposeScope : Copy` with the private field `word: Long`, `public compose fun currentRecomposeScope(): RecomposeScope` and `public fun RecomposeScope.invalidate(): Unit`

#### Scenario: Members of a composition
- **WHEN** a file declares `import /prism/compose/runtime`, `import /prism/core`, `fun Composition.recompose(): Bool = false` and `fun main() { val c = composition { }; println(c.recompose()) }`, and runs with `--check-allocations`
- **THEN** stdout is `false`: the file's own extension shadows the imported one, as for any imported extension

### Requirement: The Current Composer
`/prism/compose/runtime` MUST declare `public intrinsic compose fun currentComposer(): Long`, Compose's `currentComposer`, which gives the composer word of the body running it, the word the protocol functions of `/prism/composer` take. Its call MUST add no group and make no region need one.

#### Scenario: Protocol calls inside a composable
- **WHEN** `compose fun Cell(n: Int) { val k = currentComposer(); val v = rememberInt(k, 7) { println("computed"); 42 }; println(v) }` and `fun main() { val n = mutableStateOf(1); val c = composition { Cell(n.value) }; n.value = 2; c.recompose() }` run with `import /prism/composer`, `import /prism/compose/runtime` and `import /prism/core`, under `--check-allocations`
- **THEN** stdout is `computed`, `42` and `42`, one per line: the word slot was kept in `Cell`'s group across the passes
