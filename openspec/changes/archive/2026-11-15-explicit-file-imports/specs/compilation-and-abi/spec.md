## MODIFIED Requirements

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

### Requirement: Member Modules Are Inputs of Every Workspace File
Phase 2 of a workspace file MUST see the ABIs of its direct imports and, after them, the members of the built-in types that the member modules `/prism/core/primitives` and `/prism/collections/list` declare (`standard-library`, "Built-In Types and Their Members Need No Import"), and nothing else of the library. Instances of the generic members it calls MUST be planned for the program as those of an import's generics, whether or not the file imports a member module. Phase 2 of a library file MUST see only the ABIs of its direct imports.

#### Scenario: Instances of imported library generics
- **WHEN** `import /prism/collections/list_of`, `import /prism/collections/map`, `import /prism/core` and `fun main() { println(listOf(1, 2).map { x -> x + 1 }.size) }` are run
- **THEN** the program's instances include `prism/collections/map::List.map<Int, Int>`, compiled into its own unit, and the program prints `2`

#### Scenario: Member modules give members only
- **WHEN** a file without imports declares `fun f(xs: &List<Int>): Int = xs.size` and `fun g(): Int = listOf(1).size`
- **THEN** `f` typechecks, and `g` is rejected with `E4001` for `listOf`, which `/prism/collections/list_of` declares

#### Scenario: Instances of generic members
- **WHEN** a file importing `/prism/collections/list_of` and `/prism/system`, and not `/prism/core`, declares `fun main() { val xs = listOf("a"); exitProcess(if (xs.isNotEmpty()) 3 else 4) }` and runs with `prism run --explain-cache`
- **THEN** the program's instances include `prism/collections/list::List.isNotEmpty<String>`, and the exit status is 3

### Requirement: Reachable Definitions Serve Layout Alone
A definition an importer knows only through the ABI of a file that reaches it MUST serve layout alone: its fields and variants MUST stay unknown to the importer's type checker, as if the definition were absent.

#### Scenario: A reachable private type keeps its members hidden
- **WHEN** `lib/a.prism` declares `struct Secret : Copy { val k: Int }`, `enum Mode : Copy { On, Off }`, `public struct Outer : Copy { val s: Secret, val m: Mode }` and `public fun make(): Outer = Outer(Secret(1), Mode.On)`, and `app/main.prism` imports `/lib/a` and prints `make().s.k`, or prints `when (make().m) { On -> 1; else -> 2 }`
- **THEN** `prism check app/main.prism` reports `E4006` for the field `k`, or `E4001` for the variant name `On`, as it does for any type whose definition it does not know

## REMOVED Requirements

### Requirement: Definitions Record Their Type's Visibility
**Reason**: A file reads the fields of a type only from the ABI of the file that declares it, which it imports and which records the type's visibility as an exported symbol ("Members of a Type Require Importing Its Module" of `type-system`). A reachable definition serves layout alone again and needs no visibility.
**Migration**: None.

### Requirement: Mentioned Names Include the Names Conventions Call
**Reason**: A file depends on the files its import lines name, not on the names it mentions (D-013): the table of names that conventions call is deleted with the analysis that needed it.
**Migration**: None.

## RENAMED Requirements

- FROM: `### Requirement: Members of Built-In Types Are Found by Name`
- TO: `### Requirement: Member Modules Are Inputs of Every Workspace File`
