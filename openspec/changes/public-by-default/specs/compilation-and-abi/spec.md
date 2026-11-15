## ADDED Requirements

### Requirement: Phase 1 Reads Types From a Declaration's Text
Phase 1 MUST take each exported declaration's type from its own text: a written return or value type; `Unit` for a block body or a library declaration without one; for a value without a type whose initializer is one literal, that literal's type. Any other declaration MUST be recorded with what is written of it and no type. Phase 1 MUST NOT fail for a type that is not written.

#### Scenario: A value initialized with a literal takes the literal's type
- **WHEN** a file declares `val retries = 3`, `const val Tag = "todo"`, `val ratio = -1.5`, `val on = true`, `val mark = 'x'` and `val greeting = "Hi $Tag"`
- **THEN** its ABI records them as `Int`, `String`, `Double`, `Boolean`, `Char` and `String`, and its ABI hash equals that of the same file with those types written

#### Scenario: An initializer that is no literal gives no type
- **WHEN** a file declares `fun twice(n: Int) = n * 2`, `val limit = twice(3)`, `val none = null` and `const val Half = 30 / 2`
- **THEN** ABI extraction succeeds, records each with no type, and `prism abi` prints `public val limit (no written type)`

#### Scenario: The literal's type is the checker's
- **WHEN** a test of the fixture corpus compares, for every case that checks, the type the ABI records for each value initialized with a literal with the type of its item in the typed tree
- **THEN** the two are equal for every value

### Requirement: Declarations Without a Written Type in the ABI Hash
The ABI hash MUST cover a declaration without a written type by what is written of it (kind, visibility, name, type parameters, receiver, context, parameters) and by the absence of its type. Changing its body or initializer MUST NOT change the hash, also when the type the body gives changes. Writing its type MUST change the hash.

#### Scenario: A body that changes the inferred type keeps the hash
- **WHEN** `lib/n.prism` declares `fun twice(n: Int) = n * 2`, and its body becomes `= n.toString()`
- **THEN** the file's ABI hash is unchanged

#### Scenario: Writing the type changes the hash
- **WHEN** the declaration becomes `fun twice(n: Int): Int = n * 2`
- **THEN** the file's ABI hash changes, and `prism abi` prints `public fun twice(n: Int): Int`

### Requirement: Inferred Types Are Kept for Diagnostics Only
When a file passes Phase 2, the compiler MUST keep the inferred type of each of its declarations that is not private and has no written type, to print in the `E4042` of a use from another file. No ABI hash and no check, unit or instance key MUST cover them. When the declaring file was not checked in the run, they MUST be read from its check entry, or else computed by type-checking that file then.

#### Scenario: The same text from a reused check
- **WHEN** `app/model.prism` declares `package app` and `fun twice(n: Int) = n * 2`, `app/main.prism` declares `package app` and `fun main() { println(twice(2)) }`, `prism check app/model.prism` has succeeded, and `prism check app/main.prism` then runs, with the cache and with `--no-cache`
- **THEN** both runs report `E4042` with the help `write its type: 'fun twice(n: Int): Int = n * 2'`

#### Scenario: A body edit changes the text and no key
- **WHEN** the body of `twice` then becomes `= n.toString()`, and `app/other.prism`, which declares `package app` and `fun main() { val twice = 2; println(twice) }` and was checked before the edit, is checked again with `--explain-cache`, then `app/main.prism`
- **THEN** the first prints `  checked app/model.prism` and `  reused app/other.prism`, the ABI hash of `app/model` being unchanged, and the second reports `E4042` with the help `write its type: 'fun twice(n: Int): String = n.toString()'`

#### Scenario: The declaring file comes later in a cycle
- **WHEN** `app/a.prism` declares `package app`, `fun ping() = 1` and `fun viaB(): Int = pong()`, `app/b.prism` declares `package app` and `fun pong(): Int = ping()`, and `prism check app` runs
- **THEN** it reports `E4042` in `app/b.prism` with the help `write its type: 'fun ping(): Int = 1'`, whichever of the two files is checked first

#### Scenario: The declaring file's own errors come first
- **WHEN** `app/a.prism` declares `package app` and `fun ping() = missing()`, `app/b.prism` declares `package app` and `fun pong(): Int = ping()`, and `prism check app/b.prism` runs
- **THEN** it reports the `E4001` of `app/a.prism`, which is checked first, and no `E4042`

## MODIFIED Requirements

### Requirement: Phase 1 Exported Surface Extraction
The compiler MUST extract each source file's exported ABI surface, its structs, enums, functions, values and extension properties that are not `private`, from its AST without typechecking function bodies. The entry point (a function `main` without a receiver) and drop and clone hooks MUST be no part of it.

#### Scenario: Phase 1 surface extraction
- **WHEN** the compiler extracts the ABI of a source file
- **THEN** it records the file's package and the signatures of its unmarked, `public`, `internal` and `package` structs, enums and functions, without typechecking function bodies

#### Scenario: Private symbols excluded from the ABI
- **WHEN** a source file declares functions, structs or enums marked `private`
- **THEN** those declarations are absent from the extracted ABI's exported symbols, and a private struct or enum is recorded only as a reachable type definition, when an export reaches it

#### Scenario: Exported function without explicit return type rejected
- **WHEN** a function that is not private, with an expression body, omits its return type (`public fun add(a: Int, b: Int) = a + b`, or the same without `public`), and another file calls it
- **THEN** ABI extraction succeeds and records the function with its parameters and no type, the type checker runs on the file and accepts it, and what is rejected is the call from the other file (`E4042`): Phase 1 reports no error for a missing type

#### Scenario: Exported block body without a return type recorded as Unit
- **WHEN** `lib/log.prism` exports `public fun log(x: Int) { println(x) }`, `package fun Int.show() { }` and `fun trace(x: Int) { }` without return types
- **THEN** ABI extraction records the three as returning `Unit`, `prism abi lib/log.prism` prints `: Unit` for each, and the file's ABI hash equals that of the same file with `: Unit` written on each

#### Scenario: The entry point and hooks are not exported
- **WHEN** `prism abi` runs on a file declaring `struct Session(val id: Int)`, `operator mut fun Session.drop() { }`, `fun helper(): Int = 1` and `fun main() { }`
- **THEN** its exported symbols are `Session`, shown with a drop hook, and `helper`: neither `main` nor `drop` is listed, and editing the signature of `main` does not change the ABI hash

### Requirement: Deterministic ABI Hash
The compiler MUST compute a deterministic 256-bit BLAKE3 hash of each file's exported ABI that covers exported signatures, enum variant shapes, default parameter values and the definitions of reachable types, and excludes every other declaration marked `private`, every function body, generic ones included, every initializer, and source positions.

#### Scenario: Modifying non-generic function body
- **WHEN** a developer modifies the internal implementation of a public function without changing its signature
- **THEN** the file's exported ABI hash remains unchanged

#### Scenario: Modifying a generic function body keeps the ABI hash
- **WHEN** a developer modifies the body of the exported generic function `public fun <T> keep(x: T): T` without changing its signature
- **THEN** the file's exported ABI hash remains unchanged

#### Scenario: Modifying public function signature
- **WHEN** a developer changes the parameter types or return type of a public function
- **THEN** the file's exported ABI hash changes

#### Scenario: Modifying private helper function
- **WHEN** a helper function marked `private` is added, removed, or modified in a source file
- **THEN** the exported ABI hash is unaffected

#### Scenario: Changing a default parameter value
- **WHEN** the default value of a parameter of an exported function changes
- **THEN** the exported ABI hash changes

#### Scenario: Distinct enum variant shapes
- **WHEN** two exported enums with the same name have different variant payload shapes
- **THEN** their ABI hashes differ

#### Scenario: Reordering exported declarations
- **WHEN** exported declarations are reordered within a file without other changes
- **THEN** the exported ABI hash remains unchanged

#### Scenario: Hashes printed in full
- **WHEN** a developer runs `prism abi` on a source file, or `prism check` on a workspace
- **THEN** each ABI hash is printed as `0x` followed by 64 lowercase hexadecimal digits, and `prism abi` prints no other hash

#### Scenario: Modifying an unmarked helper function
- **WHEN** a source file declares `fun pad(s: &String): String = s.clone()` without a modifier, and its body changes, or it gains a parameter
- **THEN** the exported ABI hash is unchanged by the body, and changes with the parameter

### Requirement: Compilation Avoidance via ABI Hashes
`prism check` and `prism run` MUST skip Phase 2 (type checking, MIR lowering and borrow checking) for a file whose content, module path and resolved names (`build-cache`) are those of an earlier successful check by the same compiler, recorded in the build cache (the `build-cache` spec), unless `prism run` needs the file's MIR to build an instance whose record entry is missing. They MUST run Phase 2 for every other file. The report and the exit status MUST be the same either way.

#### Scenario: Modifying non-generic function body
- **WHEN** `lib/text.prism` exports `public fun shout(s: &String): String`, `app/main.prism` imports `/lib/text`, both have been checked, and the body of `shout` changes
- **THEN** the next `prism check` re-checks `lib/text` only, and reuses `app/main`: zero downstream files that import it are recompiled

#### Scenario: Modifying a generic function body re-checks no importer
- **WHEN** `lib/box.prism` exports `public fun <T> keep(x: T): T`, `app/main.prism` imports `/lib/box` and calls `keep(1)`, both have been checked, and the body of `keep` changes
- **THEN** the next `prism check` re-checks `lib/box` only, and reuses `app/main`, whose direct import's ABI hash is unchanged

#### Scenario: Modifying public function signature
- **WHEN** in the workspace of `lib/text` `shout` gains a parameter with a default value, `n: Int = 1`, and `app/main`, whose exported signatures do not mention `lib/text`, is itself imported by `app/cli`
- **THEN** the next `prism check` re-checks `lib/text` and its direct importer `app/main`, and reuses `app/cli`, whose direct import's ABI hash is unchanged

#### Scenario: An incompatible signature change is reported in the importer
- **WHEN** in that workspace the parameter of `shout` becomes `s: Int`, and nothing else changes
- **THEN** the next `prism check` re-checks `app/main` and reports its `E4004`, although `app/main` itself was not edited

#### Scenario: Modifying private helper function
- **WHEN** a helper function of `lib/text.prism` marked `private` is added, removed or modified
- **THEN** the next `prism check` re-checks `lib/text` only, and downstream files remain cached

#### Scenario: A failing file is checked again
- **WHEN** a file has type or borrow errors, and `prism check` runs again with no edit
- **THEN** the file is checked again and reports the same diagnostics, because a file with errors is never recorded

#### Scenario: Cached and uncached checks agree
- **WHEN** a workspace is checked once with the cache disabled and once from a warm cache
- **THEN** both runs print the same report and exit with the same status

#### Scenario: A declaration added to a package re-checks the files that mention its name
- **WHEN** `lib/text.prism` declares `public fun shout(): Int = 1`; `app/a.prism` and `app/b.prism`, of the package `app`, both declare `import lib.*`, the first `package fun f(): Int = shout()` and the second `package fun g(): Int = 2`; `app/main.prism` declares `fun main() { println(f() + g()) }`; all have been checked; and `app/c.prism` is then added, declaring `package fun shout(): Int = 3`
- **THEN** the next `prism check --explain-cache app/main.prism` prints `  checked app/c.prism` and `  checked app/a.prism`, whose `shout` now resolves in its package, and `  reused app/b.prism` and `  reused app/main.prism`, and `prism run app/main.prism` prints `5`

#### Scenario: A new file that declares nothing mentioned re-checks nothing
- **WHEN** in that workspace `app/d.prism` is added, declaring `package fun unused(): Int = 0`
- **THEN** the next `prism check --explain-cache app/main.prism` reuses every file, and does not list `app/d.prism`

#### Scenario: An unmarked helper's signature re-checks the files that mention its file's names
- **WHEN** `lib/text.prism` declares `package lib`, `fun shout(s: &String): String = pad(s)` and `fun pad(s: &String): String = s.clone()`, `app/main.prism` declares `import lib.shout` and calls `shout("a")`, both have been checked, and `pad` gains a parameter with a default value, `n: Int = 1`
- **THEN** the next `prism check --explain-cache app/main.prism` prints `  checked lib/text.prism` and `  checked app/main.prism`; with `pad` marked `private` it prints `  reused app/main.prism`, and so it does in both when only the body of `pad` changes

### Requirement: Reachable Definitions Serve Layout Alone
A definition a file knows only through the ABI of a file that reaches it MUST serve layout alone when its type is not visible to the file (a private type, a `package` one of another package, an `internal` one of the library): its fields and variants MUST stay unknown to the file's type checker. The definition of a type the file can see MUST also give its fields (type-system, "Members Need No Import, Names Do").

#### Scenario: A reachable private type keeps its members hidden
- **WHEN** `lib/a.prism` declares `private struct Secret : Copy { val k: Int }`, `private enum Mode : Copy { On, Off }`, `public struct Outer : Copy { val s: Secret, val m: Mode }` and `public fun make(): Outer = Outer(Secret(1), Mode.On)`, and `app/main.prism` imports `/lib/a` and prints `make().s.k`, or prints `when (make().m) { On -> 1; else -> 2 }`
- **THEN** `prism check app/main.prism` reports `E4006` for the field `k`, or `E4001` for the variant name `On`, as it does for any type whose definition it does not know
