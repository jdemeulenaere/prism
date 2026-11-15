## ADDED Requirements

### Requirement: Definitions Record Their Type's Visibility
Each reachable type definition in an ABI MUST record the visibility its type is declared with, covered by the ABI hash, so that a file reading the definition knows whether it may use the type's fields. Changing only that visibility MUST change the ABI hash of every file that reaches the type, and MUST change no layout, slot contract or type fingerprint.

#### Scenario: A reachable public type gives its fields
- **WHEN** `shop/models.prism` declares `public struct Order { val price: Int }`, `shop/api.prism` declares `public fun first(): Order = Order(1)`, and `prism abi shop/api.prism` runs
- **THEN** the reachable types hold the definition of `Order` from module `shop/models`, marked `public`, with its field `price: Int`

#### Scenario: Hiding a reached type re-checks its users
- **WHEN** `app/main.prism`, of another package, declares `import shop.first` and `fun f(): Int = first().price`, the workspace has been checked, and `Order` becomes `package struct Order`
- **THEN** the next `prism check` re-checks `shop/api` and `app/main`, and reports `E4006` for `price` in `app/main`, although it was not edited

### Requirement: Mentioned Names Include the Names Conventions Call
The names a file mentions MUST be the identifiers written after its header, the word `compose` where it stands for a name, and the names its conventions call without writing them: for each operator token the functions it may call (`plus` and `unaryPlus` for `+` and `+=`, `minus` and `unaryMinus`, `times`, `div`, `rem`, `inc` and `dec` with `plus` and `minus` for `++` and `--`, `not`, `equals` for `==` and `!=`, `compareTo` for the four comparisons, `contains` for `in` and `!in`, `get` and `set` for `[`), `invoke` for a call, written with parentheses or with a trailing lambda alone, `iterator`, `hasNext` and `next` for `for`, and `toString` for a string template and for `print` and `println`. A file MUST therefore reach the file that declares an operator function it uses, wherever its scope gives it, as it reaches the file of a name it writes.

#### Scenario: An operator declared by another file of the package
- **WHEN** `geo/vec.prism` declares `package geo` and `package struct Vec : Copy { val x: Int }`, `geo/ops.prism` declares `package operator fun Vec.plus(other: Vec): Vec = Vec(x + other.x)`, the cursor protocol of `Vec` counting from 0 below `x`, and `package fun Vec.toString(): String = "Vec"`, and `geo/main.prism`, with no import, runs `val sum = Vec(1) + Vec(2)`, prints `sum.x`, each step of `for (step in Vec(2))` and `"$sum"`
- **THEN** it prints `3`, `0`, `1` and `Vec`: `geo/ops.prism` is reached through `+`, `for` and the template, none of which writes the name of a function

#### Scenario: A trailing lambda calls invoke
- **WHEN** `geo/twice.prism` declares `package geo`, `package struct Twicer : Copy { val k: Int }`, `package operator fun Twicer.invoke(f: () -> Int): Int = f() * k` and `package val twice: Twicer = Twicer(2)`, `geo/answer.prism` holds only `package geo` and `package val answer: Int = twice { 21 }`, a file with no parenthesis, and `geo/main.prism` prints `answer`
- **THEN** it prints `42`

#### Scenario: A declaration named compose
- **WHEN** `app/names.prism` declares `package app` and `package fun compose(n: Int): Int = n + 1`, and `app/main.prism`, of the same package and with no import, prints `compose(1)`
- **THEN** it prints `2`: the outline of `app/names.prism` names the declaration as its parse does, and `app/main.prism` mentions it

## MODIFIED Requirements

### Requirement: Phase 1 Exported Surface Extraction
The compiler MUST extract each source file's exported ABI surface (`public`, `internal` and `package` structs, enums and function signatures) from its AST without typechecking function bodies.

#### Scenario: Phase 1 surface extraction
- **WHEN** the compiler extracts the ABI of a source file
- **THEN** it records the file's package and the signatures of its `public`, `internal` and `package` structs, enums and functions, without typechecking function bodies

#### Scenario: Private symbols excluded from the ABI
- **WHEN** a source file declares functions, structs or enums without a visibility modifier
- **THEN** those declarations are absent from the extracted ABI's exported symbols, and a private struct or enum is recorded only as a reachable type definition, when an export reaches it

#### Scenario: Exported function without explicit return type rejected
- **WHEN** a `public` or `package` function with an expression body omits its return type (`public fun add(a: Int, b: Int) = a + b`)
- **THEN** ABI extraction fails with a missing explicit return type error (`E3001`) naming the function and its visibility, and the type checker does not run on the file

#### Scenario: Exported block body without a return type recorded as Unit
- **WHEN** `lib/log.prism` exports `public fun log(x: Int) { println(x) }` and `package fun Int.show() { }` without return types
- **THEN** ABI extraction records both as returning `Unit`, `prism abi lib/log.prism` prints `: Unit` for each, and the file's ABI hash equals that of the same file with `: Unit` written on both

### Requirement: Module-Qualified Nominal Types in the ABI
The ABI MUST record the file's module path (its root-relative path without extension). Each nominal type name in an exported signature MUST be bound to its defining module, using only the file's own declarations and the type declarations that its scope gives the name (its imports, its package and the default imports, by level), never a function body. A name that is ambiguous or not found MUST be recorded unbound.

#### Scenario: Locally declared type bound to the file's module
- **WHEN** `a/lib.prism` declares `public struct User` and `public struct Order { val user: User }`
- **THEN** the ABI of `a/lib` records the field type of `Order.user` as `User` from module `a/lib`

#### Scenario: Imported type bound to the exporting module
- **WHEN** `a/svc.prism` imports `/model/types`, which exports `public struct Item`, and declares `public fun first(): Item`
- **THEN** the ABI of `a/svc` records the return type as `Item` from module `model/types`

#### Scenario: Binding does not depend on function bodies
- **WHEN** only a function body of a direct import changes
- **THEN** the importer's ABI and ABI hash are unchanged

#### Scenario: Unknown type name recorded unbound
- **WHEN** an exported signature names a type that is neither declared in the file nor given by its scope
- **THEN** ABI extraction succeeds and records the name unbound

#### Scenario: A type of another file of the package is bound to its file
- **WHEN** `shop/models.prism` declares `package shop` and `public struct Order { val price: Int }`, and `shop/api.prism` declares `package shop` and `public fun first(): Order = Order(1)`, with no import
- **THEN** the ABI of `shop/api` records the return type as `Order` from module `shop/models`

#### Scenario: A package import of a type comes before the file's own
- **WHEN** `lib/text.prism` declares `public struct Point { val x: Int }`, `app/own.prism` declares `package app`, `import lib.Point`, its own `package struct Point { val name: String }` and `package fun make(): Point = Point(7)`, and `app/main.prism`, of the same package, prints `make().x`
- **THEN** the ABI of `app/own` records the return type as `Point` from module `lib/text`, the type the body of `make` builds, as the type checker resolves the name, and `prism run app/main.prism` prints `7`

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
- **WHEN** a private helper function of `lib/text.prism` is added, removed or modified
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

### Requirement: Members of Built-In Types Are Found by Name
Phase 2 of a file, of the workspace or of the library, MUST see the declarations that the names it mentions resolve to, from the ABIs of their files, and nothing else of any file. The members of the built-in types, which the library's member files declare (`standard-library`, "Member Files"), MUST be found by name like default imports, so a file that mentions none depends on no member file. Instances of the generic members a file calls MUST be planned for the program as those of any generic.

#### Scenario: Instances of imported library generics
- **WHEN** `import /prism/collections`, `import /prism/core` and `fun main() { println(listOf(1, 2).map { x -> x + 1 }.size) }` are run
- **THEN** the program's instances include `kotlin/collections/Collections::List.map<Int, Int>`, compiled into its own unit, and the program prints `2`

#### Scenario: Member modules give members only
- **WHEN** a file without imports declares `fun f(xs: &List<Int>): Int = xs.size` and `fun g() { exitProcess(1) }`
- **THEN** `f` typechecks, and `g` is rejected with `E4001` for `exitProcess`, which `kotlin.system` declares and no default import brings

#### Scenario: Instances of generic members
- **WHEN** a file importing `/prism/collections` and `/prism/system`, and not `/prism/core`, declares `fun main() { val xs = listOf("a"); exitProcess(if (xs.isNotEmpty()) 3 else 4) }` and runs with `prism run --explain-cache`
- **THEN** the program's instances include `kotlin/collections/List::List.isNotEmpty<String>`, and the exit status is 3

#### Scenario: A file that mentions no member depends on no member file
- **WHEN** `prism check --explain-cache main.prism` runs on a file holding `fun main() {}`
- **THEN** its file lines name `main.prism` alone

### Requirement: Reachable Definitions Serve Layout Alone
A definition a file knows only through the ABI of a file that reaches it MUST serve layout alone when its type is not visible to the file (a private type, a `package` one of another package, an `internal` one of the library): its fields and variants MUST stay unknown to the file's type checker. The definition of a type the file can see MUST also give its fields (type-system, "Members Need No Import, Names Do").

#### Scenario: A reachable private type keeps its members hidden
- **WHEN** `lib/a.prism` declares `struct Secret : Copy { val k: Int }`, `enum Mode : Copy { On, Off }`, `public struct Outer : Copy { val s: Secret, val m: Mode }` and `public fun make(): Outer = Outer(Secret(1), Mode.On)`, and `app/main.prism` imports `/lib/a` and prints `make().s.k`, or prints `when (make().m) { On -> 1; else -> 2 }`
- **THEN** `prism check app/main.prism` reports `E4006` for the field `k`, or `E4001` for the variant name `On`, as it does for any type whose definition it does not know

## RENAMED Requirements

- FROM: `### Requirement: Member Modules Are Inputs of Every Workspace File`
- TO: `### Requirement: Members of Built-In Types Are Found by Name`
