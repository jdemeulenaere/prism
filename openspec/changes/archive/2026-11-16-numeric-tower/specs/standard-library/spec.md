## ADDED Requirements

### Requirement: The Core Module Declares the Number Members
The member modules of `/prism/core` MUST declare, for the number types: in `/prism/core/primitives`, `toString()` of `Byte`, `Short`, `Long` and `Float`, in Prism; in `/prism/core/conversions`, as public intrinsics, the conversions of type-system's "Number Conversions Are Members", `val Char.code: Int` and `fun Int.toChar(): Char`; and in `/prism/core/bits`, as public intrinsics, the bit functions of "Bit Functions". As members of built-in types they MUST need no import.

#### Scenario: Number members in the ABI of the core module
- **WHEN** `prism abi` prints the ABIs of `/prism/core/primitives`, `/prism/core/conversions` and `/prism/core/bits`
- **THEN** they hold `public intrinsic fun Int.toLong(): Long`, `public intrinsic fun Double.toFloat(): Float`, `public intrinsic fun Long.shl(bitCount: Int): Long`, `public intrinsic fun Int.and(other: Int): Int`, `public intrinsic fun Long.inv(): Long`, `public intrinsic val Char.code: Int`, `public intrinsic fun Int.toChar(): Char`, `public fun Long.toString(): String` and `public fun Byte.toString(): String`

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

### Requirement: Values Crossing an External Call
An external's machine signature MUST be the one a Prism function of the same signature has. Number, `Bool` and `Char` parameters MUST be passed by value, each at its width (code-generation, "Externals Pass Numbers at Their Width"). Any other value, held in memory (strings, structs, enums, nullables, lists, boxes, function values), and any reference MUST be passed by address, with the ownership a Prism callee would take. A result held in memory MUST be written through an address passed first, and a `Nothing` result means the function never returns.

#### Scenario: A string result through an address
- **WHEN** a library test module declares `external fun prism_rt_int_to_string(value: Int): String` and `public fun text(n: Int): String = prism_rt_int_to_string(n)`, and its unit is compiled
- **THEN** the external is declared with an address parameter followed by a 32-bit integer and no result, which matches the runtime's entry, and `text` passes the address of its own result first

### Requirement: Externals Take Composable Content
An external MAY take a parameter of composable function type, passed by address and moved like any function value. `/prism/compose/runtime`'s `composition` and `setContent` and `/prism/compose/ui`'s `runApp` MUST give their content to the runtime this way, and the runtime MUST run such content as a composition's root (compose, "Root Content Is Called With the Force Bit").

#### Scenario: Content given to an external
- **WHEN** a library test module declares `private external fun prism_compose_start_composable(content: compose () -> Unit): Long` and `public fun start(content: compose () -> Unit): Long = prism_compose_start_composable(content)`, and its unit is compiled
- **THEN** the external is declared with one address parameter and a 64-bit result, which matches the runtime's entry, and `start` passes it the address of its content, moved

### Requirement: Converting Between Int and Double
The member module `/prism/core/conversions` MUST declare, as public intrinsics, `fun Int.toDouble(): Double` and `fun Double.toInt(): Int`, among the conversions of "The Core Module Declares the Number Members". As members of built-in types, they MUST need no import. Their behavior is that of the execution requirement "Int and Double Conversions".

#### Scenario: Conversions need no import
- **WHEN** a file without imports declares `fun half(n: Int): Double = n.toDouble() / 2.0` and `fun whole(d: Double): Int = d.toInt()`
- **THEN** it typechecks

#### Scenario: Conversions in the ABI of the core module
- **WHEN** `prism abi` prints the ABI of `/prism/core/conversions`
- **THEN** it holds `public intrinsic fun Int.toDouble(): Double` and `public intrinsic fun Double.toInt(): Int`
