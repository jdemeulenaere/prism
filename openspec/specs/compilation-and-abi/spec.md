# Prism Compilation Pipeline & ABI Extraction

## Purpose
The compilation and ABI specification defines the two-phase pipeline as implemented: Phase 1 (`crates/prism-abi`) extracts each file's exported declaration surface and computes one deterministic ABI hash that ignores private symbols and every function body, Phase 2 checks each file against its direct imports' ABIs and keeps a generic record for each generic, whose canonical encoding's hash is its Monomorphization Hash, instances are planned per program from file summaries and keyed by their record and type-argument definitions, and `prism check` and `prism run` skip Phase 2 (and `prism run` code generation) for files and instances whose inputs the build cache (the `build-cache` spec) already holds. Cached `.abi` entries and Tier 2 are planned and described in [`docs/architecture.md`](../../../docs/architecture.md).

## Requirements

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

### Requirement: Deterministic ABI Hash
The compiler MUST compute a deterministic 256-bit BLAKE3 hash of each file's exported ABI that covers exported signatures, enum variant shapes, default parameter values and the definitions of reachable types, and excludes every other private declaration, every function body, generic ones included, and source positions.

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
- **WHEN** a private helper function is added, removed, or modified in a source file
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

### Requirement: Field Visibility in the ABI
Every field of an exported struct, hidden or not, MUST be in its ABI entry with its visibility (`private`, `package` or unmarked, an explicit `public` recorded as unmarked), and the ABI hash MUST cover it. `prism abi` MUST print a marked field with its modifier (`private val id: Int`). Changing only a field's visibility MUST change the ABI hash, so importers are checked again, and MUST change no layout, slot contract or type fingerprint.

#### Scenario: Hiding a field re-checks importers
- **WHEN** `lib/id.prism` exports `public struct Id : Copy { val n: Int }` and `public fun id(n: Int): Id = Id(n)`, `app/main.prism` imports `/lib/id` and declares `fun f(x: Id): Int = x.n`, both have been checked, and `n` becomes `private val n: Int`
- **THEN** the next `prism check` re-checks `app/main` and reports `E4007` at `n`, although `app/main` itself was not edited

#### Scenario: The ABI shows field modifiers
- **WHEN** `prism abi` prints the ABI of a file declaring `public struct Account { private var balance: Int, package val bank: String, public val owner: String }`
- **THEN** it shows the fields `private var balance: Int`, `package val bank: String` and `val owner: String`

### Requirement: Structured ABI Types
Phase 1 MUST record every type in an exported signature (parameter, return, struct field, enum payload, exported variable) as a structured type tree, never as source text that must be re-parsed. The ABI hash MUST cover that structure. An importer MUST obtain exactly the type the exporter declared, including nested function, nullable and reference types.

#### Scenario: Higher-order parameter type round-trips
- **WHEN** a file exports `public fun hof(f: ((Int) -> Int) -> Int): Int`
- **THEN** its ABI records a function parameter whose own parameter is the function type `(Int) -> Int` and whose return type is `Int`

#### Scenario: Nullable return of a function type distinguished
- **WHEN** one file exports `public fun pick(f: (Int) -> Int?): Int` and another exports `public fun pick(f: ((Int) -> Int)?): Int`
- **THEN** the first records a function type returning `Int?`, the second records a nullable function type, and their ABI hashes differ

### Requirement: Module-Qualified Nominal Types in the ABI
The ABI MUST record the file's module path (its root-relative path without extension). Each nominal type name in an exported signature MUST be bound to its defining module, using only the file's own declarations and the type names exported by its direct imports, never a function body. A name that is ambiguous or not found MUST be recorded unbound.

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
- **WHEN** an exported signature names a type that is neither declared in the file nor exported by a direct import
- **THEN** ABI extraction succeeds and records the name unbound

#### Scenario: A type of another file of the package is bound to its file
- **WHEN** `shop/models.prism` declares `package shop` and `public struct Order { val price: Int }`, and `shop/api.prism` declares `package shop`, `import models` and `public fun first(): Order = Order(1)`
- **THEN** the ABI of `shop/api` records the return type as `Order` from module `shop/models`, and records it unbound when the import is removed

### Requirement: Copy and Clone Markers in the ABI
The ABI MUST record each exported struct's and enum's marker (`Copy`, `Clone` or none), and the ABI hash MUST cover it. A marker is part of the type's exported contract, so adding, removing or changing it MUST change the ABI hash, as changing a field type does.

#### Scenario: Adding or changing a marker changes the ABI hash
- **WHEN** `public struct Point { val x: Int }` gains `: Clone`, then `: Clone` becomes `: Copy`, or `public enum Color { Red }` gains `: Copy`
- **THEN** the file's exported ABI hash changes at each step, and the ABI records the new marker

#### Scenario: Marker on a private type
- **WHEN** a private struct that no exported signature mentions gains or loses a marker
- **THEN** the exported ABI hash is unaffected

### Requirement: Markers of Referenced Nominal Types
Each nominal type in an exported signature MUST record the referenced struct's or enum's marker, taken from the defining file's declarations alone (its own, or a direct import's exported ones), never from a body, and covered by the ABI hash. An importer MUST learn whether a type is `Copy` or `Clone` from the signature that mentions it, without importing the type's module.

#### Scenario: Referenced type records its marker
- **WHEN** `shop/models` exports `public struct Money : Copy { val cents: Int }` and `public struct Note : Clone { val text: String }`, and `shop/api` imports it and exports `public struct Order { val price: Money, val note: Note }`
- **THEN** the ABI of `shop/api` records `Order.price` as `Money` from module `shop/models` marked `Copy`, and `Order.note` as `Note` marked `Clone`

#### Scenario: Changing a referenced type's marker
- **WHEN** `Money` in `shop/models` loses its `: Copy` marker and nothing else changes
- **THEN** the ABI hashes of both `shop/models` and `shop/api` change

#### Scenario: Built-in Range in an exported signature
- **WHEN** a file that neither declares nor imports a type named `Range` exports `public struct Span : Copy { val r: Range }`, and an importer reads `s.r` by value for `s: Span`
- **THEN** the ABI records `r` as the built-in `Range` type, and the importer's read typechecks as a copy

### Requirement: Definitions of Reachable Types in the ABI
Each file's ABI MUST record the definition (kind, type parameters, marker, and fields or variants with their bound types) of every struct and enum that a value reached through its exports can hold, transitively through fields and payloads, other than its own exported structs and enums. Private types and types of modules the file does not import MUST be included when reached; each definition MUST come from its defining file's declarations alone.

#### Scenario: A private field type is recorded
- **WHEN** `lib/a.prism` declares `struct Secret : Copy { val k: Int }`, `public struct Outer : Copy { val s: Secret, val n: Int }` and the private `struct Helper { val h: Int }`, and `prism abi lib/a.prism` runs
- **THEN** it lists `Outer` among the exported symbols, and among the reachable types the definition of `Secret` from module `lib/a` with its field `k: Int`, and does not list `Helper`

#### Scenario: A type of a module the importer does not import
- **WHEN** `geo/core.prism` exports `public struct Vec : Copy { val x: Int }`, and `geo/shapes.prism` imports `/geo/core` and exports `public struct Circle : Copy { val center: Vec, val r: Int }`
- **THEN** the ABI of `geo/shapes` records the definition of `Vec` from module `geo/core`, so a file importing only `/geo/shapes` can lay out a `Circle`

#### Scenario: Changing a reachable type changes the hashes
- **WHEN** in that workspace `Vec` gains a field `val y: Int`, or the private `Secret` of `lib/a` gains a field
- **THEN** the interface and ABI hashes of `geo/core` and `geo/shapes` change, or those of `lib/a`, while changing the private `Helper` changes no hash

### Requirement: Reachable Definitions Serve Layout Alone
A definition an importer knows only through the ABI of a file that reaches it MUST serve layout alone: its fields and variants MUST stay unknown to the importer's type checker, as if the definition were absent.

#### Scenario: A reachable private type keeps its members hidden
- **WHEN** `lib/a.prism` declares `struct Secret : Copy { val k: Int }`, `enum Mode : Copy { On, Off }`, `public struct Outer : Copy { val s: Secret, val m: Mode }` and `public fun make(): Outer = Outer(Secret(1), Mode.On)`, and `app/main.prism` imports `/lib/a` and prints `make().s.k`, or prints `when (make().m) { On -> 1; else -> 2 }`
- **THEN** `prism check app/main.prism` reports `E4006` for the field `k`, or `E4001` for the variant name `On`, as it does for any type whose definition it does not know

### Requirement: A Class a Private Field Holds Is Named, Not Recorded
A class or interface that a file's exports reach only through a private field of an exported struct, or through a field or payload of a definition its importers know for layout alone, MUST NOT have its entry, nor what only that entry reaches, among the file's reachable definitions: importers know it by name, its values words compared, hashed, dropped and traced through their descriptors. An edit of its members MUST NOT change that file's ABI hash; a field an importer can read reaches the entry.

#### Scenario: A class a private field holds is named, not recorded
- **WHEN** `lib/items.prism` declares `public open class Items(public val n: Int)` overriding `equals` and `hashCode`, `lib/holder.prism` imports it and declares `public struct Holder { private val items: Items; public val size: Int }` and `public fun holderOf(n: Int): Holder`, `app/main.prism` imports only `/lib/holder` and prints `holderOf(2).size` and `holderOf(2) == holderOf(2)`, the program runs with `prism run --explain-cache --check-allocations`, and then, one run after each edit: `Items` gains a member; its `equals` and `hashCode` overrides are removed; the field `items` is made `public`; `Items` gains another member
- **THEN** the first two runs print `2` and `true` and the three others `2` and `false`; the runs after the first two edits list `app/main.prism` as `reused`, and the runs after the last two list it as `checked`

#### Scenario: Every kind a private field holds is named, not recorded
- **WHEN** the private field of `Holder` is, in turn, an interface `Shape` (implemented by a class overriding `equals`), a `Shape?`, a `List<Shape>`, a sealed interface, an `Items?`, a `List<Items>`, a `() -> Shape`, a `Box<Shape>` of a generic data class, a private `struct Inner(val shape: Shape)` and a private `enum Slot { Empty, Full(Shape) }`; the importer compares holders, keeps one in a nullable, in a struct of its own and as the value of a `MutableState`, under `prism run --explain-cache --check-allocations`; and then every one of those types gains a member
- **THEN** each run prints what an uncached run prints, and the run after the members are added lists `app/main.prism` as `reused`: the importer knows each class and interface by name alone, its values words compared, hashed, dropped and traced through their objects' descriptors

### Requirement: Extension Functions in the ABI
Phase 1 MUST record an exported extension as a function signature together with its receiver mode and its receiver type, bound like any signature type, and the ABI hash MUST cover both. Struct and enum records MUST NOT depend on extensions. The order of exported symbols MUST take the receiver into account, so that reordering declarations never changes the hash.

#### Scenario: Exported extension recorded with its receiver
- **WHEN** `models/user.prism` declares `public struct User { var name: String }` and `public mut fun User.rename(n: String): Unit`
- **THEN** its ABI records a function `rename` with the parameter `n: String`, the return type `Unit`, the receiver type `User` from module `models/user` and the mutable receiver mode

#### Scenario: Adding an extension in another file
- **WHEN** `ui/ui.prism`, which imports `/models/user`, gains `public fun User.shout(): String`
- **THEN** the ABI hash of `models/user` is unchanged, and the ABI hash of `ui/ui` changes

#### Scenario: Adding an extension in the receiver type's file
- **WHEN** `models/user.prism` gains `public fun User.shout(): String`
- **THEN** its ABI hash changes, while its record of `User` is unchanged

#### Scenario: Changing a receiver mode or type changes the ABI hash
- **WHEN** `public fun User.reset(): Unit` becomes `public mut fun User.reset(): Unit`, or `public fun User.size(): Int` becomes `public fun Team.size(): Int`
- **THEN** the exported ABI hash changes

#### Scenario: Extensions sharing a name
- **WHEN** a file exports `public fun describe(): String`, `public fun User.describe(): String` and `public fun Team.describe(): String`, and the three declarations are reordered
- **THEN** the ABI records three distinct functions, and the exported ABI hash is the same in every order

#### Scenario: Extension body or private extension edits
- **WHEN** the body of an exported non-generic extension changes, or a private extension is added, removed or modified
- **THEN** the exported ABI hash is unchanged

### Requirement: Phase 2 Produces a Typed Tree per File
Phase 2 MUST check each file into a typed tree (the `typed-tree` spec) using only the file's own AST and the ABIs of its direct imports, never another file's bodies or typed tree, so that a file's tree is unaffected by edits to the bodies of the files it imports.

#### Scenario: Typed tree from the type checker
- **WHEN** the type checker checks a file
- **THEN** it produces a typed tree in which every node carries its type and span, names are resolved to bindings or declaration identities, calls are normalized to positional order with explicit default slots, and every implicit copy, move, borrow, copy-out and reborrow is an explicit node; the tree is produced even when the file has type errors

#### Scenario: Typed tree independent of dependency bodies
- **WHEN** `lib/text.prism` declares `public fun shout(s: &String): String = nope`, which has a type error in its body, and `app/main.prism` imports `/lib/text` and declares `fun f(s: String): String = shout(s)`
- **THEN** `prism dump-typed-tree app/main.prism` prints the tree of `app/main`, whose call names `lib/text::shout`, while `prism check app/main.prism` reports the `E4001` in `lib/text`

### Requirement: Phase 2 Lowers Each Typed File to MIR
Phase 2 MUST lower the typed tree of every file without type errors to MIR (the `mir` spec) from that tree alone, so that a file's MIR, like its typed tree, depends only on the file and the ABIs of its direct imports. A file with type errors MUST NOT be lowered.

#### Scenario: Lowering to MIR
- **WHEN** a file has no type errors
- **THEN** each function, top-level `val`, default value and closure body is lowered to a place-based control-flow graph of basic blocks: statements assign rvalues to places (a local plus projections) and mark storage, terminators branch, call, return and drop, and `&&`, `||`, `?.`, `?:`, `when` and `for` become explicit branches; `prism dump-mir <file.prism>` prints it

#### Scenario: MIR independent of dependency bodies
- **WHEN** `lib/text.prism` declares `public fun shout(s: &String): String = nope`, which has a type error in its body, and `app/main.prism` imports `/lib/text` and declares `fun f(s: String): String = shout(s)`
- **THEN** `prism dump-mir app/main.prism` prints the MIR of `app/main`, whose call names `lib/text::shout`, while `prism check app/main.prism` reports the `E4001` in `lib/text`

### Requirement: Phase 2 Borrow-Checks Each File's MIR
Phase 2 MUST borrow-check the MIR of every file that typechecks from that MIR alone, never another file's bodies, MIR or ABI, reporting `E5xxx` diagnostics, and MUST elaborate the drops of each file that passes. `prism check` MUST fail on a file with borrow-checker errors as it does on one with type errors.

#### Scenario: Borrow checking on MIR
- **WHEN** a file's MIR has been built
- **THEN** the borrow checker checks every body of it for uses of moved and uninitialized values, reporting `E5xxx` diagnostics; when it reports none, the file's drops are elaborated, and the elaborated MIR is what later stages consume

#### Scenario: Borrow checking independent of dependency bodies
- **WHEN** `lib/text.prism` declares `public fun shout(s: String): String { val t = s; return s }`, which uses `s` after moving it, and `app/main.prism` imports `/lib/text` and declares `fun f(s: String): String = shout(s)`
- **THEN** `prism dump-mir --elaborated app/main.prism` prints the elaborated MIR of `app/main`, while `prism check app/main.prism` reports the `E5001` in `lib/text`

### Requirement: Generic Signatures in the ABI
Phase 1 MUST record each exported function's, extension's, struct's, enum's, class's and interface's type parameters, in order, with their bounds and, for a class or interface, their variance. A type parameter in a signature, field, member or payload type MUST be recorded as a reference to its position, never bound to a type of the same name. The ABI hash MUST cover the number of type parameters, their bounds, their variance and these references, and MUST NOT depend on type parameter names.

#### Scenario: Type parameters recorded by position
- **WHEN** `lib/box.prism` declares `public struct T { val n: Int }`, `public struct Box<T>(val v: T)` and `public fun <A, B : Copy> pair(a: A, b: B): Box<A>`
- **THEN** the ABI records `Box` with one type parameter whose field `v` is type parameter 0, not the struct `T`, and `pair` with type parameters `A` (unbounded) and `B` (bounded by `Copy`), parameters of type parameter 0 and 1, and the return type `Box` from module `lib/box` applied to type parameter 0

#### Scenario: Changing a bound changes the ABI hash
- **WHEN** `public fun <T> keep(x: T): Int` becomes `public fun <T : Copy> keep(x: T): Int`, or `public struct Box<T>(val v: T)` gains a second type parameter
- **THEN** the exported ABI hash changes

#### Scenario: Renaming a type parameter of a struct
- **WHEN** `public struct Box<T>(val v: T)` becomes `public struct Box<U>(val v: U)`
- **THEN** the exported ABI hash is unchanged

#### Scenario: The type parameters of a class
- **WHEN** `lib/source.prism` declares `public interface Source<out T> { public fun next(): T }` and `public class Cell<T : Any>(public val value: T) : Source<T> { override fun next(): T = value }`, and is edited, each edit alone: `T` renamed `E` in `Cell`; `out` removed; the bound `Any` made `Any?`
- **THEN** `prism abi lib/source.prism` prints `Source<out T>` and `Cell<T : Any>` with the supertype `Source<T>` and the property `value` of type parameter 0, the same hash after the first edit and another after each of the others

### Requirement: Marker Parameters in the ABI
Each exported generic struct or enum, and each reference to a nominal type in an exported signature, MUST record which of the type's parameters condition its marker (those occurring in its field or payload types), read from the defining file's declarations alone and covered by the ABI hash, so an importer knows whether an instantiation is `Copy` or `Clone` without importing the type's module.

#### Scenario: Marker parameters recorded
- **WHEN** `lib/state.prism` exports `public struct Handle<T> : Copy { val id: Int }` and `public struct Box<T> : Copy { val v: T }`, `app/api.prism` imports it and exports `public fun handle(): Handle<String>` and `public fun box(): Box<String>`, and `app/main.prism` imports only `/app/api` and declares `fun f(): Int { val h = handle(); val g = h; val k = h; val b = box(); val c = b; val d = b; return 1 }`
- **THEN** the ABI of `lib/state` records `Handle` with no marker parameter and `Box` with type parameter 0, the ABI of `app/api` records both return types with the same marker parameters, and `prism check app/main.prism` emits `E5001` at the second use of `b` only, because `Handle<String>` is `Copy` and `Box<String>` is not

### Requirement: Compilation Avoidance via ABI Hashes
`prism check` and `prism run` MUST skip Phase 2 (type checking, MIR lowering and borrow checking) for a file whose content, module path and direct imports' ABI hashes are those of an earlier successful check by the same compiler, recorded in the build cache (the `build-cache` spec), unless `prism run` needs the file's MIR to build an instance whose record entry is missing. They MUST run Phase 2 for every other file. The report and the exit status MUST be the same either way.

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

#### Scenario: A file that nothing imports re-checks nothing
- **WHEN** `app/main.prism` imports `/lib/text`, both have been checked, and a Rust test of `cache_tests.rs` follows each of these edits by `prism check --explain-cache app/main.prism` and a run: `app/draft.prism` is created declaring `public fun shout(s: &String): String`, the name `lib/text` exports; a declaration is added to it, then renamed; it is replaced by text that does not parse; `lib/unused.prism` is created beside `lib/text.prism`; and `app/draft.prism` is deleted
- **THEN** every check prints `reused` for `lib/text.prism` and `app/main.prism`, lists neither `app/draft.prism` nor `lib/unused.prism`, reports nothing, and every run prints what the first printed

#### Scenario: An import line is the dependency
- **WHEN** in that workspace `app/main.prism` gains the line `import draft` for a file `app/draft.prism` that declares `public fun extra(): Int = 1`, is checked, and the signature of `extra` then changes while `app/main.prism` calls nothing of it
- **THEN** adding the line re-checks `app/main.prism` and checks `app/draft.prism`, and the change of signature re-checks both: the file depends on what its import lines name, used or not

### Requirement: Reachable Type Changes Re-Check Importers
A change to a struct or enum MUST re-check every file whose direct import's ABI records that type, as a symbol or as a reachable definition, through the ABI-hash keys of the build cache, and no other file because of it.

#### Scenario: A field added to a transitively reached type
- **WHEN** `geo/core.prism` also exports `public fun origin(): Vec = Vec(0)`, `geo/shapes.prism` exports `public fun unit(): Circle = Circle(origin(), 1)`, `app/main.prism` imports only `/geo/shapes` and prints `unit().r`, all three have been checked, and then only `geo/core.prism` changes: `Vec` gains a field `val y: Int` and `origin` returns `Vec(0, 0)`
- **THEN** the next `prism check --explain-cache app/main.prism` prints `  checked geo/core.prism`, `  checked geo/shapes.prism` and `  checked app/main.prism`, and `prism run app/main.prism` prints `1` before and after the change

#### Scenario: A body change in the defining file
- **WHEN** in that workspace only the body of a function of `geo/core` changes
- **THEN** the next `prism check --explain-cache app/main.prism` checks `geo/core` again and reuses `geo/shapes` and `app/main`

### Requirement: Phase 3 Generates Each File's Code From Its Elaborated MIR
Code generation MUST run on each file only after the file passes Phase 2, and MUST generate the file's code from its elaborated MIR alone, never from another file's bodies or MIR, so that a file's code depends only on the file, the ABIs of its direct imports, the compiler and the target. A file's code MUST NOT contain any instance of a generic, its own generics' included: it calls instances by symbol.

#### Scenario: Code generation independent of dependency bodies
- **WHEN** `lib/math.prism` declares `public fun twice(n: Int): Int = n * 2`, `app/main.prism` imports `/lib/math` and declares `fun main() { println(twice(2)) }`, and the body of `twice` is then changed to `n + n`
- **THEN** `prism dump-clif app/main.prism` prints the same text before and after the change, and `prism run app/main.prism` prints `4` both times

#### Scenario: A dependency with errors stops the run
- **WHEN** `lib/text.prism` declares `public fun shout(n: Int): Int = nope`, which has a type error in its body, and `app/main.prism` imports `/lib/text` and declares `fun main() { println(shout(1)) }`
- **THEN** `prism dump-clif app/main.prism` prints the IR of `app/main`, while `prism run app/main.prism` reports the `E4001` in `lib/text`, runs nothing and exits with status 1

#### Scenario: A generic body change leaves its callers' code unchanged
- **WHEN** `lib/box.prism` declares `public fun <T> pick(a: T, b: T): T = a`, `app/main.prism` imports `/lib/box` and declares `fun main() { println(pick(1, 2)) }`, and the body of `pick` is then changed to `b`
- **THEN** `prism dump-clif app/main.prism` prints the same text before and after the change, while `prism run app/main.prism` prints `1` before it and `2` after it

### Requirement: Generic Records Carry What Instantiation Needs
For each generic function and extension of a file that passes Phase 2, private ones included, the compiler MUST keep a generic record: the elaborated polymorphic MIR of its body, its default value generators and its closures, and the definitions of the structs and enums those bodies mention. A record MUST NOT hold the body of any other declaration: the non-generic functions a generic body calls are called by symbol, and the generics it calls are instances of their own records.

#### Scenario: A generic body calls private helpers
- **WHEN** `lib/box.prism` declares `fun helper(n: Int): Int = n + 1`, `fun <T> inner(x: T): T = x` and `public fun <T> outer(x: T, n: Int): Int { val y = inner(x); return helper(n) }`, and `app/main.prism` imports `/lib/box` and declares `fun main() { println(outer("a", 1)) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `2`, the instance `lib/box::outer<String>` calling `lib/box::helper` through its slot and the instance `lib/box::inner<String>` through its own

### Requirement: Instances Depend Only on Their Record and Type Arguments
Phase 3 MUST build each instance from its generic's record and the definitions of the structs and enums its type arguments mention, never from another body of the generic's file or of the calling file, so that an instance is the same whichever file requests it first, and a file's own code never depends on a generic body.

#### Scenario: An instance of a generic from a module the caller does not import
- **WHEN** `lib/util.prism` declares `public struct Pair<A, B>(val a: A, val b: B)` and `public fun <T : Copy> twin(x: T): Pair<T, T> = Pair(x, x)`, `lib/box.prism` imports `/lib/util` and declares `public fun <T : Copy> first(x: T): T = twin(x).a`, and `app/main.prism` imports only `/lib/box` and declares `fun main() { println(first(7)) }`
- **THEN** `prism run --check-allocations app/main.prism` prints `7`, compiling the instances `lib/box::first<Int>` and `lib/util::twin<Int>`

#### Scenario: An instance over a struct holding objects
- **WHEN** a file declares an interface `Shape`, a class `Square : Shape` overriding `equals`, a data class `Items(val n: Int)`, a class `Plain(val n: Int)` and `struct Holder(val items: Items, val shape: Shape, val plain: Plain?, val size: Int)`, and its `main` compares `listOf` of holders and keeps one in `mutableStateOf`, setting its value
- **THEN** `prism run --check-allocations` prints what Kotlin prints: the instances lay out, drop and compare each object field as a reference, by its class's `equals` (`Items` and `Square` by value, `Plain` by identity)

### Requirement: Escaping Parameters in the ABI
Phase 1 MUST record whether each parameter of an exported function, and each parameter of every function type in an exported signature, is `escaping`, and the ABI hash MUST cover it, so an importer obtains the flags the exporter declared and is re-checked when one changes.

#### Scenario: Escaping parameters round-trip
- **WHEN** `lib/ui.prism` exports `public fun button(onClick: escaping () -> Unit, register: (escaping () -> Unit) -> Unit): Int` and `app/main.prism` imports `/lib/ui` and declares `fun greet(s: &String) {}` and `fun f(s: String): Int = button({ greet(s) }) { h -> h() }`
- **THEN** `prism abi lib/ui.prism` shows `onClick: escaping () -> Unit` and `register: (escaping () -> Unit) -> Unit`, and `prism check app/main.prism` passes, the first closure owning `s`

#### Scenario: Marking a parameter escaping changes the hashes
- **WHEN** an exported `public fun store(f: () -> Unit): Int` becomes `public fun store(f: escaping () -> Unit): Int`
- **THEN** the file's ABI hash changes, and an importing file is checked again

### Requirement: Monomorphization Hash of Generic Records
Each generic function and extension of a file that passes Phase 2, private ones included, MUST have a Monomorphization Hash: the BLAKE3 hash of the canonical encoding of its generic record, which covers its elaborated MIR with source positions and the definitions of the types that MIR mentions. It MUST NOT be part of the ABI, and it MUST NOT depend on the body of any other declaration.

#### Scenario: Changing a generic function body changes its hash
- **WHEN** the body of the generic function `public fun <T> keep(x: T): T` of `lib/box` changes from `= x` to the block `{ val y = x; return y }`
- **THEN** its Monomorphization Hash changes and the ABI hash of `lib/box` does not

#### Scenario: A private type held by the generic gains a field
- **WHEN** `lib/box.prism` declares the private `struct Tag(val n: Int)`, `fun makeTag(): Tag = Tag(1)` and `public fun <T> tagged(x: T): Int = makeTag().n`, and `Tag` gains a field `val m: Int`, with `makeTag` returning `Tag(1, 2)`
- **THEN** the Monomorphization Hash of `tagged` changes, while the ABI hash of `lib/box`, whose exports do not reach `Tag`, does not

#### Scenario: A callee's signature changes under an unchanged body
- **WHEN** `lib/box.prism` declares `public fun <T> outer(x: T, n: Int): Int = helper(n)` and, after it, `fun helper(n: Int): Int = n`, and only the helper changes, to `fun helper(n: &Int): Int = n`
- **THEN** the Monomorphization Hash of `outer` changes, although its body's text does not, because its call now lends `n`

#### Scenario: A non-generic helper's body change keeps the hash
- **WHEN** in the file with the first `helper` only its body changes, to `n + 0`
- **THEN** the Monomorphization Hash of `outer` is unchanged, since its instances call `helper` by symbol and `outer`'s source positions do not move

#### Scenario: An edit after the generic keeps the hash
- **WHEN** a function declared after `outer` in its file is added, removed or changed
- **THEN** the Monomorphization Hash of `outer` is unchanged, while any edit before `outer` that moves its source, such as an added line, changes it, since its instances report runtime errors at its source positions

#### Scenario: Changing a generic extension body
- **WHEN** the body of the exported extension `public fun <T> Box<T>.get(): &T` changes
- **THEN** its Monomorphization Hash changes and the file's ABI hash does not

#### Scenario: Changing a non-generic extension of a generic type
- **WHEN** the body of the exported extension `public fun Box<Int>.sum(): Int` changes
- **THEN** it has no Monomorphization Hash and the file's ABI hash is unchanged

### Requirement: Instances Are Planned per Program
`prism check` and `prism run` MUST find every instance a program needs: the calls with concrete type arguments in its non-generic bodies and, transitively, the generic calls inside each needed instance, across files and through modules a caller does not import. They MUST find them from each file's summary alone, without reading or rebuilding any file's MIR.

#### Scenario: Transitive instances through a module the caller does not import
- **WHEN** `lib/util.prism` declares `public struct Pair<A, B>(val a: A, val b: B)` and `public fun <T : Copy> twin(x: T): Pair<T, T> = Pair(x, x)`, `lib/box.prism` imports `/lib/util` and declares `public fun <T : Copy> first(x: T): T = twin(x).a`, `app/main.prism` imports only `/lib/box` and declares `fun main() { println(first(7)) }`, and `prism check --explain-cache app/main.prism` runs twice
- **THEN** both runs list `  instantiate lib/box::first<Int>` and `  instantiate lib/util::twin<Int>`, the second reusing every file

#### Scenario: Polymorphic calls are instantiated with their caller
- **WHEN** `app/a.prism` imports `/lib/box` and declares `public fun <T> wrap(x: T): T = keep(x)`, and `app/main.prism` imports `/app/a` and calls `wrap(1)`
- **THEN** `prism check --explain-cache app/main.prism` lists the instances `app/a::wrap<Int>` and `lib/box::keep<Int>`

### Requirement: Instances Are Keyed by Their Record and Type Arguments
Each instance MUST be keyed by its symbol, its generic's Monomorphization Hash and a hash of the definitions, markers included, of every struct and enum its type arguments reach. Its code MUST be generated again when one of these changes, and only then.

#### Scenario: Changing generic function body
- **WHEN** `lib/box.prism` exports `public fun <T> drop(x: T): Int` and, after it, `public fun <T> keep(x: T): T`, `app/a.prism` calls `keep(1)`, `app/b.prism` calls `drop("s")`, `app/main.prism` imports both, the program has been run, and the body of `keep` changes
- **THEN** the next `prism run --explain-cache app/main.prism` prints `  checked lib/box.prism`, `  reused app/a.prism`, `  reused app/b.prism`, `  reused app/main.prism`, `  reused instance lib/box::drop<String>` and `  instantiate lib/box::keep<Int>`: re-monomorphization happens only for the instances of that generic

#### Scenario: Changing a generic signature instantiates again
- **WHEN** `app/a.prism` calls `drop(1)` of that `lib/box`, the program has been run, then the parameter of `drop` becomes `x: &T` with its body unchanged and the call becomes `drop(&1)`
- **THEN** the next `prism run --explain-cache` checks `lib/box` and `app/a` again and lists `  instantiate lib/box::drop<Int>`

#### Scenario: A type argument gains a field
- **WHEN** `app/main.prism` imports `/lib/box`, declares the private `struct Thing(val a: Int)` and `fun main() { println(keep(Thing(1)).a); println(keep(2)) }`, the program has been run, and `Thing` becomes `struct Thing(val b: Int, val a: Int)` with the call `keep(Thing(0, 1))`
- **THEN** the next `prism run --explain-cache app/main.prism` prints `1` and `2`, lists `  instantiate lib/box::keep<app/main::Thing>` and `  reused instance lib/box::keep<Int>`, and reuses `lib/box.prism`

#### Scenario: A private helper's signature change regenerates the instances
- **WHEN** `lib/box.prism` declares `public fun <T> outer(x: T, n: Int): Int = helper(n)` and, after it, `fun helper(n: Int): Int = n + 1`, `app/main.prism` prints `outer("a", 1)`, the program has been run, and the helper becomes `fun helper(n: &Int): Int = n`
- **THEN** the next `prism run --explain-cache app/main.prism` prints `1`, checks `lib/box` again, reuses `app/main` and lists `  instantiate lib/box::outer<String>`

#### Scenario: A private helper's body change keeps the instances
- **WHEN** in the program with the first `helper` only its body changes, to `n + 2`
- **THEN** the next `prism run --explain-cache app/main.prism` prints `3`, checks `lib/box` again and lists `  reused instance lib/box::outer<String>`, whose code calls the new `helper` through its slot

### Requirement: Code Generation Avoidance
`prism run` MUST load from the build cache the code of every file and every instance whose code entry exists, without checking, lowering or compiling it again, and MUST generate code for the others alone.

#### Scenario: A body edit regenerates one file's code
- **WHEN** `lib/text.prism` exports `public fun shout(s: &String): String`, `app/main.prism` imports `/lib/text` and prints `shout("a")`, the program has been run, and the body of `shout` changes
- **THEN** the next `prism run --explain-cache app/main.prism` prints `  checked lib/text.prism` and `  reused app/main.prism`, and its output follows the new body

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

### Requirement: Receivers and Contexts in the ABI
Phase 1 MUST record whether a function type in an exported signature has a receiver, and whether that receiver is mutable, as part of its structured type, and MUST record an exported function's context type, bound like any signature type. The ABI hash MUST cover both, and the order of exported symbols MUST take the context into account, so that reordering declarations never changes the hash.

#### Scenario: A receiver function type round-trips
- **WHEN** `layout/column.prism` exports `public struct ColumnScope : Copy {}` and `public fun column(content: ColumnScope.() -> Unit): Unit { content(ColumnScope()) }`, and a file importing `/layout/column` runs `column { }`
- **THEN** the ABI of `layout/column` records the parameter type of `content` as a function type with the shared receiver `ColumnScope` from module `layout/column`, and the importer's closure is checked with that receiver

#### Scenario: Receivers and contexts change the ABI hash
- **WHEN** `public fun column(content: ColumnScope.() -> Unit): Unit` becomes `public fun column(content: (&ColumnScope) -> Unit): Unit` or `public fun column(content: mut ColumnScope.() -> Unit): Unit`, or `context(scope: RowScope) public fun Modifier.weight(w: Double): Modifier` becomes `context(scope: ColumnScope) public fun Modifier.weight(w: Double): Modifier`
- **THEN** the exported ABI hash changes

#### Scenario: Extensions differing by context in the ABI
- **WHEN** a file exports `context(scope: RowScope) public fun Modifier.weight(w: Double): Modifier` and `context(scope: ColumnScope) public fun Modifier.weight(w: Double): Modifier`, and the two declarations are reordered
- **THEN** the ABI records two distinct functions, and the exported ABI hash is the same in both orders

### Requirement: Companion Values in the ABI
A public struct and its public companion value MUST both be exported, as two symbols with one name: the struct with its definition and the value with its declared type. Adding, removing or retyping the companion value MUST change the file's ABI hash.

#### Scenario: A struct and its companion value are exported
- **WHEN** `prism abi` runs on a file declaring `public struct Gap : Copy { val size: Int }`, `public struct Gaps : Copy { val None: Gap }` and `public val Gap: Gaps = Gaps(Gap(0))`
- **THEN** it lists both `public struct Gap : Copy` and `public val Gap: Gaps`

#### Scenario: Adding a companion value changes the ABI hash
- **WHEN** `public val Gap: Gaps = Gaps(Gap(0))` is added to a file that declares `public struct Gap` and `public struct Gaps`
- **THEN** the file's ABI hash changes

### Requirement: Member Modules Are Inputs of Every Workspace File
Phase 2 of a workspace file MUST see the ABIs of its direct imports and, after them, the members of the built-in types that the member modules `/prism/core/primitives` and `/prism/collections/list` declare, and nothing else of the library. Instances of the generic members it calls MUST be planned as an import's generics are. Phase 2 of a library file MUST see only the ABIs of its direct imports.

#### Scenario: Instances of imported library generics
- **WHEN** `import /prism/collections/list_of`, `import /prism/collections/map`, `import /prism/core` and `fun main() { println(listOf(1, 2).map { x -> x + 1 }.size) }` are run
- **THEN** the program's instances include `prism/collections/map::List.map<Int, Int>`, compiled into its own unit, and the program prints `2`

#### Scenario: Member modules give members only
- **WHEN** a file without imports declares `fun f(xs: &List<Int>): Int = xs.size` and `fun g(): Int = listOf(1).size`
- **THEN** `f` typechecks, and `g` is rejected with `E4001` for `listOf`, which `/prism/collections/list_of` declares

#### Scenario: Instances of generic members
- **WHEN** a file importing `/prism/collections/list_of` and `/prism/system`, and not `/prism/core`, declares `fun main() { val xs = listOf("a"); exitProcess(if (xs.isNotEmpty()) 3 else 4) }` and runs with `prism run --explain-cache`
- **THEN** the program's instances include `prism/collections/list::List.isNotEmpty<String>`, and the exit status is 3

### Requirement: Operator Functions and Equality Operators in the ABI
Phase 1 MUST record whether an exported function is `operator`, and, in the record of an exported struct or enum and in its definition among the reachable types, whether it has an `equals` operator; the ABI hash and the structural hash of definitions MUST cover both. Editing an operator function's body MUST change neither.

#### Scenario: Marking a function operator changes the hash
- **WHEN** `public fun Vector2.plus(other: Vector2): Vector2` in `geometry/vector.prism` becomes `public operator fun Vector2.plus(other: Vector2): Vector2`
- **THEN** the exported ABI hash of `geometry/vector` changes, and importers are re-checked

#### Scenario: Adding an equality operator changes the type's definition
- **WHEN** `models/user.prism`, which exports `public struct User { val id: Int, val name: String }`, gains `public operator fun User.equals(other: &User): Bool = id == other.id`
- **THEN** its ABI records that `User` has an `equals` operator, its ABI hash changes, and the instance key of any instance whose type arguments reach `User` (`List<User>`'s glue) changes

#### Scenario: Editing an operator body recompiles nothing downstream
- **WHEN** the body of the exported `equals` or `plus` of `models/user` changes
- **THEN** the exported ABI hash is unchanged, so no importer is re-checked

### Requirement: Drop and Clone Hooks in the ABI
The ABI MUST record, for each exported struct and enum and in each reachable definition, whether the type has a drop hook and whether it has a clone hook, taken from the declaring file's declarations alone. The ABI hash and the hash of definitions that keys instances MUST cover both flags. A hook's body MUST NOT be part of the ABI.

#### Scenario: Adding a drop hook changes the hashes
- **WHEN** `lib/net.prism` declares `public struct Session(val id: Int)` and `app/main.prism` imports `/lib/net`, and `lib/net.prism` then gains `operator mut fun Session.drop() {}`
- **THEN** the ABI hash of `lib/net` changes, `prism abi lib/net.prism` shows `Session` with a drop hook, and `prism check --explain-cache app/main.prism` checks `app/main.prism` again

#### Scenario: A reachable type's hook is recorded
- **WHEN** `lib/a.prism` declares `struct Secret { val k: Int }`, `operator mut fun Secret.drop() {}` and `public struct Outer { val s: Secret }`
- **THEN** `prism abi lib/a.prism` lists among the reachable types the definition of `Secret` with a drop hook, so an importer's drop glue of `Outer` calls it

#### Scenario: Editing a hook's body recompiles nothing downstream
- **WHEN** `lib/net.prism` declares `public struct Session(val id: Int)` and `operator mut fun Session.drop() { println("closed") }`, `app/main.prism` imports `/lib/net` and declares `fun main() { val s = Session(1) }`, the program has been run, and the hook's body changes to `println("bye")`
- **THEN** the ABI hash of `lib/net` is unchanged, the next `prism run --explain-cache app/main.prism` prints `  checked lib/net.prism` and `  reused app/main.prism`, and the program prints `bye`

### Requirement: Library Annotations in the ABI
An exported struct annotated `@Keeper` MUST carry a keeper flag in its ABI entry and in every reachable definition of it, and an exported function annotated `@DrivesComposition` MUST carry its flag. The ABI hash MUST cover both, and `prism abi` MUST print them as the annotations. `@ExplicitGroupsComposable` MUST NOT be part of the ABI.

#### Scenario: A keeper reached without its module
- **WHEN** `app/screen.prism` imports `/prism/compose/runtime` and `/prism/core` and exports `public fun state(): MutableState<Int> = mutableStateOf(0)`, `public fun show(s: &MutableState<Int>): Composition = composition { println(s.value) }` and `public fun consume(s: MutableState<Int>): Unit {}`, and `app/main.prism` imports only `/app/screen` and declares `fun main() { val s = state(); val c = show(s); consume(s); val d = c }`
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`: `app/main` knows from the reachable definition of `Composition` that it is a keeper, although it does not import `/prism/compose/runtime`

#### Scenario: Annotations change the ABI hash
- **WHEN** a library test module's struct `@Keeper public struct H(private val n: Int)` loses its annotation
- **THEN** the module's ABI hash changes, and `prism abi` printed `@Keeper public struct H` before the edit and `public struct H` after it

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

### Requirement: Vararg Parameters in the ABI
Phase 1 MUST record whether each parameter of an exported function is a vararg, with its type recorded as the `List<E>` its body sees, and the ABI hash MUST cover the flag, so an importer packs the elements of its calls and is checked again when the flag changes. `prism abi` MUST print such a parameter as `vararg name: E`.

#### Scenario: Vararg parameters round-trip
- **WHEN** `lib/math.prism` exports `public fun sum(vararg xs: Int): Int = xs.size` and `app/main.prism` imports `/lib/math` and declares `fun f(): Int = sum(1, 2, 3)`
- **THEN** `prism abi lib/math.prism` shows `vararg xs: Int`, and `prism check app/main.prism` passes

#### Scenario: Making a parameter vararg changes the hash
- **WHEN** the exported `public fun sum(xs: List<Int>): Int` of `lib/math` becomes `public fun sum(vararg xs: Int): Int` while an importer calls `sum(listOf(1))`
- **THEN** the file's ABI hash changes, and the importer is checked again and rejected with `E4004`, since `listOf(1)` is not an `Int`

### Requirement: Field Defaults in the ABI
A struct's exported definition MUST record, for each field, whether it has a default value and which earlier fields that default may read, and the ABI hash MUST cover each default's syntax, so that editing a field's default recompiles the files that import the struct, as editing a parameter's default does, and editing anything else of the struct's file does not.

#### Scenario: Changing a field default
- **WHEN** `lib/model.prism` exports `public struct Model { public val count: Int = 0 }`, `app/main.prism` imports it and constructs `Model()`, and the default changes to `1`
- **THEN** the ABI hash of `lib/model` changes, `app/main` is checked and compiled again, and running it reads `1`

#### Scenario: A body edit beside a field default
- **WHEN** a private function body of `lib/model.prism` changes and its struct's field defaults do not
- **THEN** the ABI hash of `lib/model` is unchanged and `app/main` is reused from the cache

### Requirement: Property Setters in the ABI
An exported writable extension property MUST record its setter's presence and parameter type in its ABI entry, covered by the ABI hash, and `prism abi` MUST print it as `var`. A setter's body MUST NOT be part of the ABI.

#### Scenario: A setter body is not part of the ABI
- **WHEN** `lib/count.prism` exports `public struct Counter { public var n: Int }` and `public var Counter.count: Int get() = n set(value) { n = value }`, `app/main.prism` assigns `c.count = 2`, and the setter's body becomes `{ n = value + 1 }`
- **THEN** the ABI hash of `lib/count` is unchanged, `prism abi` prints `public var Counter.count: Int`, and `app/main` is reused from the cache

#### Scenario: Adding a setter changes the ABI
- **WHEN** the exported `public val Counter.count: Int get() = n` of `lib/count.prism` becomes a `var` with a setter
- **THEN** the ABI hash of `lib/count` changes, and a file importing it is checked again

### Requirement: Caller Tracking in the ABI
An exported function or property accessor annotated `@TrackCaller` MUST record it in its ABI entry, covered by the ABI hash, so that callers in other files pass the hidden location argument.

#### Scenario: Adding caller tracking changes the ABI
- **WHEN** a library test module's exported `public fun f(): Int` gains `@TrackCaller`
- **THEN** the module's ABI hash changes, and `prism abi` prints `@TrackCaller` before the declaration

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

### Requirement: Any Is a Built-In Type of the ABI
A signature that mentions `Any` MUST record it as a built-in type of the ABI, printed `Any`, and the ABI hash MUST cover it as it covers every built-in type. The ABI and its hash MUST hold nothing of how a word is encoded: no type id, no tag and no descriptor, so that they are the same in every process and for every order in which units are linked.

#### Scenario: A signature over words in the ABI
- **WHEN** `public fun describe(value: Any?): Any = value ?: false` is declared and `prism abi main.prism` runs
- **THEN** it prints `public fun describe(value: Any?): Any`

#### Scenario: Any and its nullable differ in the hash, bodies do not
- **WHEN** `public fun pick(value: Any): Boolean = value is Double` has its parameter changed to `value: Any?`, and separately its body changed to `value is Char`
- **THEN** the first edit changes the file's ABI hash and the second does not

### Requirement: Fact Annotations in the ABI
An exported function annotated `@Asserts` or `@TrueForNull` MUST carry that flag in its ABI entry. The ABI hash MUST cover both flags, and `prism abi` MUST print them as the annotations. No other fact about a body MUST enter the ABI: what a function's body tests is never recorded.

#### Scenario: Fact annotations change the ABI hash
- **WHEN** a library test module's `@Asserts public fun require(value: Boolean): Unit {}` loses its annotation
- **THEN** the module's ABI hash changes, `prism abi` printed `@Asserts public fun require` before the edit and `public fun require` after it, and a workspace file that relied on the fact is re-checked and reports `E4006`

#### Scenario: A body that tests its argument says nothing
- **WHEN** `lib/checks.prism` exports `public fun mustExist(s: &String?) { if (s == null) { exitProcess(1) } }`, importing `/prism/system`, and `app/main.prism` imports it and declares `fun f(s: String?): Int { mustExist(s); return s.length }`
- **THEN** the type checker emits `E4006` for `s.length`, and editing the body of `mustExist` leaves the ABI hash of `lib/checks` unchanged

### Requirement: Overloads in the ABI
Phase 1 MUST record each exported function of an overloaded name as its own entry, identified by its name, receiver, context and written parameter types. The ABI hash MUST order the entries of one name by their parameter types, so that reordering overloads never changes it, and `prism abi` MUST print each overload. A private overload MUST NOT be in the ABI, nor change the entry or the symbol of an exported function of its name.

#### Scenario: Overloads recorded and ordered
- **WHEN** `lib/geo.prism` exports `public fun area(r: Double): Double = r` and `public fun area(w: Double, h: Double): Double = w`, and the two declarations are swapped
- **THEN** the ABI records two functions named `area`, `prism abi` prints both, and the ABI hash is the same in both orders

#### Scenario: Adding an overload changes the hash
- **WHEN** `lib/geo.prism` gains `public fun area(side: Int): Int = side`
- **THEN** its ABI hash changes, and a file that calls `area` is re-checked

#### Scenario: A private overload stays out
- **WHEN** `lib/geo.prism` exports `public fun area(r: Double): Double = r` and gains the private `fun area(s: &String): Double = 0.0`
- **THEN** its ABI hash is unchanged, and a file importing it that calls `area("x")` reports `E4004` for the one function it can see

### Requirement: A Class Has an ABI Entry of Its Header and Member Signatures
Phase 1 MUST record, for each class that is not private, from its syntax alone: its name and visibility; each constructor that is not private, with its visibility, its parameters and whether each has a default; each member function that is not private, as a function's entry; and its nested classes that are not private, each with an entry of its own under the name `Outer.Inner`. A class type in a signature MUST be recorded by its module and name.

#### Scenario: The printed entry of a class
- **WHEN** `prism abi lib/todo.prism` runs on a file declaring `public class Todo(val id: Int, private val secret: Int, title: String = "x") { var done: Boolean = false`, on the next line `private set`, then `val label: String get() = "t"`, `private var cache: Int = 0`, `fun toggle() { done = !done }` and `private fun reset() { } }`
- **THEN** it prints the class `Todo` with the constructor `(id: Int, secret: Int, title: String = ...)`, the properties `val id: Int`, `var done: Boolean` with a private setter and `val label: String` with a getter, and the function `toggle(): Unit`, and neither `secret` as a property, `cache`, `reset` nor any body or initializer

### Requirement: A Class's ABI Entry Lists Its Properties and Their Accessors
A class's entry MUST list each property that is not private with its name, whether it is a `val` or a `var`, its type when written, its setter's visibility when it differs from the property's, and whether its getter and its setter are the default ones. `prism abi` MUST print a class entry as a class header followed by its members' signatures, without bodies, initializers or private members.

#### Scenario: The printed properties of a class
- **WHEN** `prism abi` runs on a file declaring a public class `Model` with `var filter: Int = 0` followed on the next line by `private set`, `val left: Int get() = 1`, `val id: Int = 3` and `private val cache: Int = 0`
- **THEN** it prints `var filter: Int` with a private setter, `val left: Int` with a written getter and `val id: Int` with default accessors, and nothing for `cache`

### Requirement: A Class's ABI Hash Covers No Private Member, Initializer or Body
The ABI hash MUST cover exactly a class's entry. It MUST NOT change when a private member is added, removed, renamed or retyped, when members are reordered, or when an initializer, an `init` block, a default's text or a body changes. It MUST change when a signature that is not private changes, when such a property changes its type, its mutability, its setter's visibility or whether an accessor is the default one, and when a default is added or removed.

#### Scenario: Edits that keep the hash
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { private var cache: Int = 0; var done: Boolean = false; fun toggle() { done = !done } }` and is edited, one edit at a time, to add `private val extra: String = "x"`, to remove `cache`, to initialize `done` with `id > 3`, to add `init { println(id) }`, to move `toggle` before `done`, and to change the body of `toggle`
- **THEN** `prism abi lib/todo.prism` prints the same ABI hash after each edit, and `prism check --explain-cache` on a file that imports it lists that file as `reused` after each

#### Scenario: Edits that change the hash
- **WHEN** the same class is edited, one edit at a time, to make `done` a `val`, to give it the setter visibility `private`, to give it a written getter, to add a parameter with a default to the constructor, and to remove `private` from a member
- **THEN** the ABI hash differs after each edit

### Requirement: A Member Without a Written Type Is Recorded by Name
A member that is not private and whose declaration does not give its type (`classes`, "A Member Without a Written Type Is Used in Its File Only") MUST be in its class's entry with its name and kind and without a type, so that it takes part in resolving names in other files and the ABI hash covers its presence and not its inferred type. `prism abi` MUST print it with `: <inferred>` in place of its type.

#### Scenario: Changing an inferred member's initializer
- **WHEN** `lib/model.prism` declares `public class Model { val items = listOf(1) }` and the initializer becomes `listOf("a")`
- **THEN** `prism abi` prints `val items: <inferred>` and the same ABI hash before and after

### Requirement: No File's Code Holds Another File's Class Layout
The order, sizes and positions of a class's stored properties MUST NOT be part of its ABI, and the artifact of a unit MUST NOT depend on them for a class another file declares: it MUST depend only on what the hermetic-builds invariant lists. So a change to a class's private stored properties MUST neither check nor compile any other file again.

#### Scenario: A private property added to an imported class
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { var done: Boolean = false }`, `app/main.prism` imports it and declares `fun main() { val t = Todo(4); t.done = true; println(t.id); println(t.done) }`, the program runs with `prism run --explain-cache app/main.prism`, `private val pad: String = "x"` is added as the first member of `Todo`, and the program runs again
- **THEN** both runs print `4` and `true`, and the second lists `app/main.prism` as `reused` and `lib/todo.prism` as `checked`

### Requirement: An Interface Has an ABI Entry
Phase 1 MUST record, for each interface that is not private, from its syntax alone: its name, visibility and type parameters, whether it is a `fun interface`, its super-interfaces as written, and each member that is not private as a function's or a property's entry, with whether it has a body. An interface type in a signature MUST be recorded by its module, name and type arguments. No body's text MUST be part of the entry.

#### Scenario: The printed entry of an interface
- **WHEN** `prism abi lib/shapes.prism` runs on a file declaring `public fun interface Mapper<T> : Named { fun apply(value: T): T; fun twice(value: T): T = apply(apply(value)); private fun helper(): Int = 1 }` and `public interface Named { val name: Int }`
- **THEN** it prints the fun interface `Mapper<T>` with the supertype `Named`, the abstract function `apply(value: T): T` and the function `twice(value: T): T` with a body, and the interface `Named` with the abstract property `val name: Int`, and neither `helper` nor any body

### Requirement: A Class's ABI Entry Records Its Supertypes and Modifiers
A class's entry MUST also hold: whether the class is `open` or `abstract`; its supertypes as written, the superclass first, with their type arguments and without constructor arguments; for each member that is not private, whether it is `open`, `abstract`, an `override` and `final`, with `protected` among its visibilities; and for each property whether it is open. An `override` without a written type MUST be recorded without one.

#### Scenario: The printed entry of a subclass
- **WHEN** `prism abi app/vm.prism` runs on a file importing `lib/lifecycle` and declaring `public abstract class Screen(val id: Int) : ViewModel(), Named { protected abstract fun title(): Int; final override fun toString(): String = "s"; open val depth: Int = 0; override fun onCleared() { } }`
- **THEN** it prints the abstract class `Screen` with the supertypes `lib/lifecycle::ViewModel` and `Named`, the protected abstract function `title(): Int`, the final override `toString(): String`, the open property `val depth: Int`, the override `onCleared` and the property `val id: Int`

### Requirement: A File's ABI Records the Supertypes Its Exports Reach
A file's ABI MUST record, among its reachable definitions, the entry of every class and interface that one of its exported classes or interfaces has as a supertype, directly or through others, each taken from its defining file's declarations alone. The ABI hash MUST cover them, so a change to a supertype's entry changes the hash of every file that exports a subtype of it.

#### Scenario: A changed base rechecks subclasses and their users
- **WHEN** `lib/base.prism` declares `public open class Base { open fun step(n: Int): Int = n }`; `app/model.prism` imports it and declares `public class Model : Base() { override fun step(n: Int): Int = n + 1 }`; `app/main.prism` imports only `app/model` and prints `Model().step(1)`; `app/other.prism` declares `public fun other(): Int = 1` and `app/side.prism` imports only it; all are checked; and `Base` then gains `open fun reset(): Int = 0`
- **THEN** the next `prism check --explain-cache` over the five files lists `lib/base.prism`, `app/model.prism` and `app/main.prism` as `checked` and `app/other.prism` and `app/side.prism` as `reused`; and when instead only the body of `step` in `Base` changes, it lists `lib/base.prism` as `checked` and the four others as `reused`

### Requirement: The ABI Hash of a Hierarchy Covers Signatures and Modifiers Only
The ABI hash MUST change when a supertype is added, removed or reordered, when a class or a member becomes `open`, `abstract` or final, when an override is added or removed, and when an interface member gains or loses its body. It MUST NOT change when a body, a default body, an initializer, a supertype's constructor arguments or a private member changes, nor when members are reordered.

#### Scenario: Edits that keep and that change the hash
- **WHEN** `lib/shape.prism` declares `public open class Shape(val sides: Int) { open fun area(): Int = 0; private fun helper(): Int = 1 }` and `public class Square : Shape(4) { override fun area(): Int = 16 }` and is edited, each edit made alone to that text: the body of `Square.area` changes; `Shape(4)` becomes `Shape(2 + 2)`; `helper` is removed; `helper` is declared before `area`; and then: `area` in `Shape` loses `open` and `Square` its override; `Square` loses its override alone; `Square` becomes `open`
- **THEN** `prism abi lib/shape.prism` prints the hash of the original after each of the first four edits, and another after each of the last three

### Requirement: Table Positions Follow From ABI Entries
The position of an overridable member in a class's table and in an interface's table MUST be a function of the entries of the type and of its supertypes alone, in an order that does not depend on the order of declarations and gives a private member no position. So a private member added to a class or an interface, and members reordered, MUST neither check nor compile any other file again, and every unit MUST still call the member it resolved.

#### Scenario: A private member and a reordering under a dependent
- **WHEN** `lib/base.prism` declares `public open class Base { open fun a(): Int = 1; open fun b(): Int = 2 }`, `app/main.prism` imports it and declares `class Sub : Base() { override fun b(): Int = 20 }` and `fun main() { val x: Base = Sub(); println(x.a() + x.b()) }`, the program runs with `prism run --explain-cache app/main.prism`, `Base` is edited to declare `b` before `a` and to gain `private fun c(): Int = 3` between them, and the program runs again
- **THEN** both runs print `21`, and the second lists `app/main.prism` as `reused`

### Requirement: Generic Classes Need No Instances
A use of a generic class or interface of another file at any type arguments MUST need no instance, no generic record and no cache entry of its own: the class's unit MUST compile its bodies once, and an edit of one of its bodies MUST check and compile no other file again.

#### Scenario: A body edit under two users
- **WHEN** `lib/box.prism` declares `public class Box<T>(public val value: T) { public fun get(): T = value }`, `app/a.prism` and `app/b.prism` import it and use `Box<Int>` and `Box<Long>`, `app/main.prism` imports both, the program runs with `prism run --explain-cache app/main.prism`, the body of `get` is changed to `return value`, and the program runs again
- **THEN** the second run lists `lib/box.prism` as `checked` and `app/a.prism`, `app/b.prism` and `app/main.prism` as `reused`, and lists no instance entry for `Box`

### Requirement: An Override's Form Is Covered by Its Importers' Keys
Each file MUST give every override it knows the form (a word or a typed value at each parameter and the result) its own file gives it, whatever order it meets the classes in. An edit of a supertype that changes an override's form MUST change the check key of every file that calls the override, imported or not.

#### Scenario: An override's form follows its supertypes' edits
- **WHEN** `lib/base.prism` declares `public open class G<T>(val seed: T)` with `public open fun pick(x: T, flag: Boolean): T` and `public interface Src<T>`, `app/middle.prism` declares `public open class M : G<Double>(1.5)`, `app/model.prism` declares `public class C : M()` overriding `pick` at `Double` and `public class LongSrc(val n: Long) : Src<Long>`, `app/main.prism` imports `model` alone and calls both, and the program runs with `prism run --explain-cache --check-allocations` after each of these edits in turn: `pick` made `Double` in `G`; made `T` again; a second type parameter added to `G` (and `M`'s supertype given it); `G`'s bound made `Any`; `Src`'s parameter made `out`; an override of `pick` added to `M`; `pick` removed from `G` and introduced by `M`
- **THEN** each run lists `app/main.prism` as `checked`, except the run after `T` is restored, which lists it as `reused` (the cache holds the first run's entry for that content), and each prints what a run without the cache prints

### Requirement: Overloaded Members Have Keys of Their Parameter Types
A member function's table key MUST be its name alone unless the type that introduces it sees several member functions of its name that are not private; then it MUST be its name with its parameter types as that type writes them. An override MUST take the key of what it overrides. Positions are sorted by key. A key MUST follow from the ABI entries of the type and its supertypes alone, and a private member MUST change none.

#### Scenario: A name overloaded in a sub-interface
- **WHEN** `lib/bags.prism` declares `public interface Bag<E> { fun add(element: E): Boolean }` and `public interface Line<E> : Bag<E> { fun add(index: Int, element: E) }`, and `app/main.prism`, importing it, declares `class Store : Line<String>` overriding both and a `main` that calls each through `Line<String>` and `Bag<String>` and prints what they recorded, with `--check-allocations`
- **THEN** each call runs the override of its parameter types, the program prints what the same program in one file prints, and the exit status is 0

#### Scenario: A private overload changes no other file
- **WHEN** `lib/base.prism` declares `public open class Base { open fun f(x: Int): Int = 1 }`, `app/main.prism` imports it, declares `class Sub : Base() { override fun f(x: Int): Int = 2 }` and prints `Base().f(1) + Sub().f(1)`, the program runs with `prism run --explain-cache app/main.prism`, `Base` gains `private fun f(s: String): Int = 3`, and the program runs again
- **THEN** both runs print `3`, and the second lists `app/main.prism` as `reused`

#### Scenario: An interface that gains an overload rechecks its implementers
- **WHEN** `lib/i.prism` declares `public interface I { fun f(x: Int): Int }`, `lib/mid.prism` a `public open class Mid : I` overriding `f` and declaring `public open fun g(): Int = 7`, `app/leaf.prism` a `public class Leaf : Mid()` overriding both, and `app/main.prism` calls `f` through `I` and `Mid` and `g` through `Mid`, the program runs with `prism run --explain-cache`, `I` gains `fun f(s: String): Int = 5`, the program runs again, and then `main` also calls `f("ab")` through `I` and `f("c")` on a `Leaf`
- **THEN** the first two runs print the same lines, the second lists every file as `checked`, since the key of `f(Int)` carries its parameter types now, and the third prints a fourth line `10` and lists `app/leaf.prism` as `reused`

### Requirement: A Precompiled Library File Serves Only Its Own Inputs
A program MUST take a library file from the precompiled library only when the file's source is exactly the source its entry was built from, each of its direct imports has the ABI hash the entry was built against, and the program's target identity (`build-cache`) is the one the entry was built for: the inputs of its check and code keys, the compiler aside. Otherwise the file MUST be compiled from its source like any file.

#### Scenario: A replaced module with a new ABI recompiles its importers
- **WHEN** a Rust test runs a program importing `/prism/collections/map_of` with the bundled library in which `prism/core/pair` is replaced by its source with one more public function
- **THEN** `--explain-cache` lists `prism/core/pair.prism` and every library file the program reaches that imports it directly as `checked`, and every other library file as `precompiled`

#### Scenario: A replaced module with the same ABI is compiled alone
- **WHEN** the same test replaces `prism/core/pair` by its source with one more private function instead
- **THEN** `--explain-cache` lists `prism/core/pair.prism` as `checked` and every other library file, its importers included, as `precompiled`, and the program prints what it prints with the bundled library

#### Scenario: Another target compiles the library
- **WHEN** a Rust test runs the todo app headless with a precompiled library whose recorded target identity differs from the process's
- **THEN** `--explain-cache` lists every library file as `checked`, and the dump of the app's first frame is the one the shipped library gives

### Requirement: A Library Unit Is Linked When Something of It Is
A unit the precompiled library serves MUST be decoded and defined only when a defined unit needs something of it, transitively: a function's slot or a class's layout. Each entry MUST record what its unit needs of other units. A unit nothing needs runs no code, so its initializers and type-id claims MUST not happen, and every other unit's MUST happen as before. A reload MUST define a served unit that a reloaded unit first needs, without reporting it as reloaded.

#### Scenario: A library unit is linked when something of it is
- **WHEN** a Rust test compiles a program importing `/prism/core` and `/prism/text/get_or_null` whose `main` prints `"ab"`, and one whose `main` prints `"ab".last()`
- **THEN** both take `prism/text/get_or_null.prism` from the precompiled library; the first program has no slot for `prism/text/get_or_null::String.last` and prints `ab`, and the second has one and prints `b`

### Requirement: A Data Class's Members Are Derived From Its Entry
A data class's ABI entry MUST record that it is a data class, and its generated members' signatures (`copy` with its parameters, defaults and visibility, each `componentK`, and which of `equals`, `hashCode` and `toString` are generated) MUST be derived from that entry and its supertypes' entries alone, by the declaring file and by every importer alike.

#### Scenario: The ABI of a data class
- **WHEN** `prism abi model.prism` runs on a file declaring `public data class Post(val id: Int, private val body: String) { override fun toString(): String = "post" }`
- **THEN** it prints the data class with `copy(id: Int = ..., body: String = ...): Post`, `component1(): Int`, a private `component2(): String`, generated `equals` and `hashCode`, and the declared `toString`

#### Scenario: A body edit rechecks no importer
- **WHEN** a file importing `model` calls `post.copy(id = 2)`, and `model.prism` then changes a member function's body and later adds a constructor property
- **THEN** the first edit leaves the importer's check key unchanged, and the second changes it

### Requirement: Enum, Object and Sealed Entries
An enum class's entry MUST list its entries in order with its constructor and members; an object's entry MUST mark it an object without constructors; a sealed type's entry MUST list its direct subtypes, those another file cannot name counted, so that exhaustiveness in any file reads entries only. A type alias's entry MUST hold its written expansion.

#### Scenario: Adding a subtype rechecks the files that match the type
- **WHEN** `app/main.prism` imports `model` and matches `model`'s `sealed interface State` exhaustively, and `model.prism` adds a private subclass of `State`
- **THEN** `model`'s ABI hash changes, `app/main.prism` is checked again, and it reports `E4009` asking for `else`

### Requirement: Data, Enum and Sealed Declarations Cost Linear Compile Time
The `compile_timing` shapes `data-classes`, `data-class-properties`, `enum-entries`, `sealed-whens` and `objects` MUST grow at most x4.6 per x4 in instructions in every stage, at 256, 1,024 and 4,096 declarations, properties, entries, or subtypes.

#### Scenario: The shapes
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` runs
- **THEN** each of the five shapes stays within its bound

### Requirement: A Rust Module's ABI Is Its Binding Record
A Rust module MUST be checked and compiled as the Prism declarations its binding record gives, one `@TrackCaller` function per item that calls the item's shim, generated by the compiler and never written to disk. Its records MUST be read from the built library's `prism_meta` section, without loading it, and sorted by name; two items of one Prism name, or a name that is a keyword, MUST be `E1011`.

#### Scenario: The record is read without loading the library
- **WHEN** a Rust test reads the records of a library built from a crate that exports `greet`
- **THEN** it gets the item `greet(name: String): String` with its shim's symbol and its hash, from the file alone

#### Scenario: A malformed record
- **WHEN** a Rust test gives the reader a section whose record has an unknown format version or ends early
- **THEN** the reader returns an error naming the library and the reason, and no item

### Requirement: Constructs Have a Recorded Compile Cost
`compile_timing` MUST record what one item of each of a set of constructs costs to compile: the instructions of its stages from lexing to Cranelift (the count pass counted once), at 64 and at 256 items, fewest of five runs, their difference over 192. The set MUST cover a function of three statements, each form of loop over a list, a class with members, a skippable composable and a lambda.

#### Scenario: The constructs and their stages
- **WHEN** `cargo test --release -p prism-cli --test compile_timing constructs_compile_at_their_recorded_cost -- --ignored --nocapture` runs
- **THEN** it prints, for a function of three statements over a `List<Int>`, a `while` and a range loop over its indices, a `for` loop over an `ArrayList<Int>`, a `List<Int>`, a `List` of a class and a `List<String>`, `class-objects`, `many-composables` and `many-closures`, the instructions one item adds to each stage and in all, against its record

### Requirement: A Construct's Compile Cost Is Held to Its Record
With `PRISM_ASSERT_TIMING=1`, on arm64 macOS, a construct whose cost per item is more than 2 % from its record, heavier or lighter, MUST fail the benchmark. A record MUST move only in a commit that says why: down when a change makes the construct lighter, never up to pass.

#### Scenario: Every construct within 2 % of its record
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing constructs_compile_at_their_recorded_cost -- --ignored --nocapture` runs on an arm64 Mac
- **THEN** it fails if any construct is heavier or lighter than its record by more than 2 %

#### Scenario: A constant cost is seen
- **WHEN** a change adds 3 % to the compilation of every loop over a `List<Int>`, every stage still growing linearly with the number of loops
- **THEN** the construct `list-loop` misses its record, though no growth bound of `compile_timing` does
