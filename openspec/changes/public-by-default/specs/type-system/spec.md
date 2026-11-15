## ADDED Requirements

### Requirement: Declarations Without a Modifier Are Public
A top-level function, value, struct, enum, extension or extension property without a visibility modifier MUST be usable from every file whose scope gives its name, in any package, exactly as one marked `public`. A declaration marked `private` MUST be usable in its own file only.

#### Scenario: An unmarked declaration used from another package
- **WHEN** `lib/text.prism` declares `package lib`, `struct Label { val text: String }`, `fun label(s: String): Label = Label(s)` and `val Dash: String = "-"`, and `app/main.prism` declares `package app`, `import lib.*` and `fun main() { println(label("a").text + Dash) }`, run with `--check-allocations`
- **THEN** the program prints `a-`, and the exit status is 0

#### Scenario: An unmarked field of an unmarked struct
- **WHEN** `app/main.prism` of that workspace declares `fun make(): Label = Label("b")` and `fun read(l: &Label): Int = l.text.length`, and `text` then becomes `private val text: String`
- **THEN** the file typechecks first, and is then rejected with `E4007` for the construction and for the read

#### Scenario: A private declaration used from another file
- **WHEN** `lib/text.prism` also declares `private fun secret(): Int = 1`, and `app/main.prism` declares `fun f(): Int = secret()`
- **THEN** the type checker emits `E4001` for `secret`

### Requirement: A Declaration Without a Written Type Is Used in Its File Only
A use, from another file, of a function, extension, operator function or value whose type is not written (`compilation-and-abi`, "Phase 1 Reads Types From a Declaration's Text") MUST be rejected with `TypeNotWritten` (`E4042`): once per declaration and file, at its first use, the expression causing no further error. The same use in the declaring file MUST be accepted, whatever the declaration's visibility.

#### Scenario: Used in its own file only
- **WHEN** `app/model.prism` declares `package app`, `fun twice(n: Int) = n * 2`, `val limit = twice(3)` and `fun total(): Int = twice(limit)`, and `app/main.prism` declares `package app` and `fun main() { println(total()) }`, run with `--check-allocations`
- **THEN** the program prints `12`, and no error is reported

#### Scenario: A call from another file
- **WHEN** `app/main.prism` of that workspace declares `fun main() { println(twice(2)) }` instead
- **THEN** the type checker emits `E4042` at `twice`, naming `twice`, and no other error

#### Scenario: A value read from another file
- **WHEN** `app/main.prism` declares `fun main() { println(limit + 1) }` instead
- **THEN** the type checker emits `E4042` at `limit`, and no error for the addition

#### Scenario: An extension and an operator from another file
- **WHEN** `app/model.prism` declares `struct V(val x: Int)`, `fun V.doubled() = V(x * 2)` and `operator fun V.plus(other: V) = V(x + other.x)`, and `app/main.prism` declares `fun a(): Int = V(1).doubled().x` and `fun b(): Int = (V(1) + V(2)).x`
- **THEN** the type checker emits `E4042` at `doubled`, naming `V.doubled`, and at `+`, naming `V.plus`

#### Scenario: Reported once per declaration
- **WHEN** `app/main.prism` declares `fun main() { println(twice(1) + twice(2) + twice(3)) }`
- **THEN** the type checker emits `E4042` once, at the first `twice`

#### Scenario: It still shadows
- **WHEN** `lib/text.prism` declares `package lib` and `fun label(): Int = 1`, `app/names.prism` declares `package app` and `fun label() = 2`, and `app/main.prism` declares `package app`, `import lib.*` and `fun main() { println(label()) }`
- **THEN** the type checker emits `E4042` for the `label` of `app/names.prism`, which the package gives before the star import: the call does not resolve to `lib/text::label`

#### Scenario: An import alone is accepted
- **WHEN** `other/use.prism` declares `package other`, `import app.twice` and `fun f(): Int = 1`
- **THEN** the file typechecks

#### Scenario: Equality through the type's operator
- **WHEN** `app/model.prism` declares `struct P(val x: Int)` and `operator fun P.equals(other: &P) = x == other.x`, and `app/main.prism` declares `fun main() { println(P(1) == P(1)) }`, run with `--check-allocations`
- **THEN** the program prints `true`: `==` goes through the type, whose file checked that `equals` returns `Boolean`

## MODIFIED Requirements

### Requirement: Function Signature and Invocation Typechecking
Function calls and closures MUST validate argument count, argument types, default parameter handling, and enforce composable calling context constraints across closure boundaries.

#### Scenario: Call argument type match
- **WHEN** calling `fun add(x: Int, y: Int): Int` with arguments `(1, 2)`
- **THEN** the call expression typechecks successfully with type `Int`

#### Scenario: Arity or argument type mismatch rejected
- **WHEN** calling a function with incorrect number of arguments or incompatible types
- **THEN** the type checker emits a call signature mismatch error (`E4004`)

#### Scenario: Default parameter omission succeeds
- **WHEN** calling a function omitting arguments that have default expressions
- **THEN** the call expression typechecks successfully

#### Scenario: Default parameter values are checked
- **WHEN** a parameter declares a default value (`fun f(a: Int, b: Int = "s")`)
- **THEN** the default is typechecked against the parameter type in a scope holding only the earlier parameters, so a mismatch emits `E4002` and an unknown name emits `E4001`

#### Scenario: Parameter assigned twice in one call rejected
- **WHEN** a call or struct constructor gives the same parameter or field both a positional and a named argument (`f(a = 1, 5)` or `f(5, a = 1)` for `fun f(a: Int, b: Int = 2)`)
- **THEN** the type checker emits `E4004`

#### Scenario: Closure checking against expected function type
- **WHEN** a closure `{ x -> x + 1 }` is passed to a parameter expecting `(Int) -> Int`
- **THEN** the closure parameters and body typecheck against the expected function signature

#### Scenario: Calling composable function outside composable context rejected
- **WHEN** a standard function or non-composable closure attempts to invoke a function declared with the `compose` modifier (`compose fun`)
- **THEN** the type checker rejects the call with an invalid compose context error (`E4008`)

#### Scenario: Calling composable function within composable context succeeds
- **WHEN** a function or closure declared with `compose fun` invokes another `compose fun`
- **THEN** the call expression typechecks successfully

#### Scenario: Exported function missing return type rejected with dedicated code
- **WHEN** a `public` or `package` function declaration with an expression body omits its return type annotation (e.g. `public fun twice(x: Int) = x * 2`), and a file of the same package that imports its file calls `twice(2)`
- **THEN** the declaring file typechecks, and the type checker rejects the call in the other file with the dedicated code `E4042`, naming the function, and does NOT report it as a call signature mismatch (`E4004`); no `E4011` or `E3001` is reported for the declaration

#### Scenario: A block body without a return type returns Unit at every visibility
- **WHEN** a `public`, `package`, `private` or unmarked function, extension, `operator` function or `compose fun` with a block body omits its return type (`public fun greet(name: String) { println(name) }`)
- **THEN** the type checker accepts it with return type `Unit`, the same signature as with `: Unit` written, and a call of it has type `Unit` (`val u: Unit = greet("Ada")`)

#### Scenario: A library declaration without a body or return type returns Unit
- **WHEN** a bundled library file declares a `public` intrinsic or a private `external fun` without a return type
- **THEN** its return type is `Unit`, as if it declared `: Unit`

#### Scenario: An expression body without a return type is inferred at every visibility
- **WHEN** a `public`, `package`, `internal` or unmarked function with an expression body omits its return type (e.g. `public fun twice(x: Int) = x * 2`), and its file declares `val n: Int = twice(2)` and `val s: String = twice(2)`
- **THEN** the type checker infers the return type `Int` from the body, accepts `n`, and rejects `s` with `E4002`, exactly as for a private function

### Requirement: Order-Independent Inference of Declarations Without a Written Type
The inferred type of a top-level function or value without a written type MUST be the same wherever it is used in its file, regardless of declaration order and of the declaration's visibility. A declaration whose inferred type depends on itself MUST be rejected with a cannot-infer error (`E4013`) that asks for an explicit type.

#### Scenario: Use before an inferred function declaration
- **WHEN** `fun g(): String { val s: String = h(); return s }` precedes `fun h() = 42`
- **THEN** the type checker emits `E4002`, exactly as when the declarations are swapped

#### Scenario: Use before an inferred top-level value
- **WHEN** `fun g(): String = top` precedes `val top = 42`
- **THEN** the type checker emits `E4005`

#### Scenario: Recursive inferred function
- **WHEN** `fun fact(n: Int) = if (n < 1) 1 else n * fact(n - 1)` is checked
- **THEN** the type checker emits `E4013` for `fact`

#### Scenario: Errors in an inferred body reported once
- **WHEN** `fun h() = undefinedThing` is used by a function declared before it
- **THEN** the type checker emits `E4001` exactly once

#### Scenario: Use before an inferred declaration that is not private
- **WHEN** `fun g(): String { val s: String = h(); return s }` precedes `public fun h() = 42`, or `internal fun h() = 42`
- **THEN** the type checker emits `E4002`, exactly as when `h` is private

### Requirement: Internal Visibility
A declaration or field marked `internal` MUST be visible in every file of the workspace when a workspace file declares it, and in every file of the bundled library when a library file does, whatever their packages; a use from the other side MUST be `E4007`. It MUST be exported as a `public` one is: in the ABI and its hash, and usable from another file only when its type is written (`E4042`).

#### Scenario: An internal declaration across packages of a workspace
- **WHEN** `lib/ids.prism` declares `package lib` and `internal fun next(): Int = 1`, and `app/main.prism` declares `package app`, `import lib.next` and `fun f(): Int = next()`
- **THEN** the file typechecks

#### Scenario: The library's internal declarations are hidden from programs
- **WHEN** a file declares `import androidx.compose.ui.node.NodeId` and `fun f(n: NodeId) {}`
- **THEN** the type checker emits `E4007` at `NodeId`, saying that it is internal to the library

#### Scenario: An internal declaration needs its types written
- **WHEN** `lib/ids.prism` declares `package lib`, `internal fun twice(n: Int) = n * 2` and `fun four(): Int = twice(2)`, and `app/main.prism` declares `package app`, `import lib.twice` and `fun f(): Int = twice(3)`
- **THEN** `lib/ids.prism` typechecks, and the type checker emits `E4042` for `twice` in `app/main.prism`, whose help quotes `internal fun twice(n: Int): Int = n * 2`

### Requirement: Top-Level Names Resolve by Level
A name that no local scope declares MUST resolve in the first of these levels that has a declaration of the kind wanted (a type, a value or function, an extension of the receiver): the file's package imports of that name; its package, the file's own declarations before its other files'; its star imports and its root-anchored and sibling imports; the default imports. Two declarations of one level in different files MUST be `E4012` at the use.

#### Scenario: A package import wins over the package
- **WHEN** `lib/text.prism` declares `public fun label(): Int = 1`, `app/names.prism` declares `package app` and `package fun label(): Int = 2`, and `app/main.prism` declares `package app`, `import lib.label` and `fun main() { println(label()) }`
- **THEN** `prism run app/main.prism` prints `1`

#### Scenario: The file's own declaration wins over its package's
- **WHEN** `app/names.prism` declares `package app` and `package fun label(): Int = 2`, and `app/main.prism` declares `package app`, its own `private fun label(): Int = 3` and `fun main() { println(label()) }`
- **THEN** `prism run app/main.prism` prints `3`, and no error is reported for the two declarations, the private one clashing with nothing

#### Scenario: A file's declaration wins over a default import
- **WHEN** a file without imports declares `fun listOf(n: Int): Int = n` and `fun f(): Int = listOf(3)`
- **THEN** it typechecks, the call resolving to the file's own `listOf`

#### Scenario: Two star imports of one name
- **WHEN** `a/lib.prism` and `b/lib.prism` each declare `public fun helper(): Int = 1`, and a file declares `import a.*`, `import b.*` and `fun f(): Int = helper()`
- **THEN** the type checker emits `E4012` naming `a/lib` and `b/lib`, and the file typechecks when `helper` is never used

## RENAMED Requirements

- FROM: `### Requirement: Order-Independent Inference of Private Declarations`
- TO: `### Requirement: Order-Independent Inference of Declarations Without a Written Type`
