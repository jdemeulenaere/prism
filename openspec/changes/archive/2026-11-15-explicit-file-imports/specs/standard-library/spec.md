## ADDED Requirements

### Requirement: The Library's Files
The bundled library MUST be the files `core`, `system` and `composer` of `library/prism/` and the files of its directories `core`, `collections` and `compose/{runtime,ui,foundation,layout,material3}`: Compose's module split, then one file per component or concept after Compose's source files, named in lower case with `_` between words. A file's module path MUST be its path, which an import names (`import /prism/compose/material3/button`).

#### Scenario: A screen with the library's imports
- **WHEN** a file declares `import /prism/compose/layout/column`, `import /prism/compose/layout/padding`, `import /prism/compose/material3/text`, `import /prism/compose/ui/dp`, `import /prism/compose/ui/modifier`, `import /prism/compose/ui/run_app` and `fun main() { runApp { Column(modifier = Modifier.padding(8.dp)) { Text("a") } } }`, and runs with `--headless --check-allocations` and the script `dump`
- **THEN** the dump holds a `column #1` line with `padding(8)` and a `text #2` line showing `"a"`, stderr is empty and the exit status is 0

#### Scenario: The files of each directory
- **WHEN** `library_tests.rs` lists the bundled files by directory
- **THEN** `core` holds `primitives` and `equality`; `collections` holds `list`, `list_of`, `for_each`, `map`, `filter`, `any`, `all`, `none`, `count`, `index_of_first`, `fold`, `sum_of` and `join_to_string`; `compose/runtime` holds `composition`, `current_composer`, `remember`, `key`, `recompose_scope`, `observer`, `state`, `snapshot_state_list` and `effects`; `compose/ui` holds `modifier`, `handler_id`, `alignment`, `color`, `shape`, `dp`, `text_unit`, `constraints`, `text_style`, `role`, `node`, `measurable`, `placeable`, `measure_scope`, `layout`, `layout_modifier` and `run_app`; `compose/foundation` holds `background`, `border`, `clickable`, `toggleable`, `shapes`, `basic_text` and `basic_text_field`; `compose/layout` holds `arrangement`, `box`, `column`, `row`, `row_column`, `spacer`, `padding`, `size` and `offset`; and `compose/material3` holds `color_scheme`, `typography`, `material_theme`, `button`, `surface`, `text`, `checkbox` and `text_field`

#### Scenario: A former module is not a file
- **WHEN** a file declares `import /prism/collections` and `fun main() { val xs = listOf(1) }`
- **THEN** resolution fails with `FileNotFound` (`E1002`), whose help lists the files of the library directory `prism/collections` as the imports to choose from, `import /prism/collections/list_of` among them

### Requirement: Library Files Stay Small
A library file MUST hold one component or concept and MUST NOT exceed 200 lines, comments included. The library's tests MUST fail for a file over the limit, naming it, so that no file grows into a monolith.

#### Scenario: A library file over the limit fails the library's tests
- **WHEN** `cargo test -p prism-cli --test library_tests` counts the lines of each bundled file
- **THEN** no file has more than 200, and the test names every file that would

### Requirement: Library Files Import What They Use
A library file MUST NOT see any library file implicitly, the member files included: the names and members it uses from another library file come from an explicit import of that file.

#### Scenario: A library module imports the core
- **WHEN** a library test module that uses `println` declares no import
- **THEN** the type checker emits `E4001` for `println` in that module, and accepts it once the module declares `import core`

#### Scenario: A library module imports the members it reads
- **WHEN** a library test module declares `public fun width(s: &String): Int = s.length` and no import
- **THEN** the type checker emits `E4006` for `length` in that module, and accepts it once the module declares `import /prism/core/primitives`

## MODIFIED Requirements

### Requirement: The Compiler Ships the Library
The `prism` executable MUST contain the source of every library file and MUST NOT read library files from disk. The sources MUST be the `.prism` files under the top-level `library/` directory of the compiler's repository, the module `prism/<path>` being the file `library/prism/<path>.prism`, a file of the package `prism` or of a package below it ("The Library's Files").

#### Scenario: A library module is imported
- **WHEN** `app/main.prism` declares `import /prism/core`, `import /prism/system` and `fun main() { println(1); exitProcess(3) }`, in a workspace with no `prism` directory
- **THEN** `prism run app/main.prism` prints `1` and exits with status 3

#### Scenario: The composer module is not in the prelude
- **WHEN** `prism check --explain-cache main.prism` runs on a file without imports, and again after the file declares `import /prism/composer`
- **THEN** the first explanation names no `prism/composer.prism`, and the second names it

### Requirement: Library Modules Compile Like Workspace Files
A library file MUST go through every stage a workspace file does: Phase 1 extracts its ABI, Phase 2 checks its bodies, its generics are instantiated per program, and its code is a unit of its own, cached like a workspace file's. A program MUST parse only the library files it reaches: the member files, and the files imported, directly or transitively.

#### Scenario: Unreached modules are not parsed
- **WHEN** `prism check --explain-cache main.prism` runs on a file without imports
- **THEN** its file lines name `prism/core/primitives.prism`, `prism/collections/list.prism` and `main.prism`, and no other library file

#### Scenario: An imported module is parsed
- **WHEN** `prism check --explain-cache main.prism` runs on a file that declares `import /prism/compose/runtime/remember`
- **THEN** its file lines name the two member files, `prism/compose/runtime/remember.prism` and `main.prism`, and no other library file

### Requirement: The Core Module
`/prism/core` MUST declare `print` and `println` as public intrinsics, and nothing else. The member files MUST declare every member of the built-in types:
- `/prism/core/primitives`: `toString()` of `Int`, `Double`, `Bool` and `Char`, written in Prism, and the intrinsic property `val String.length: Int`;
- `/prism/collections/list`: the members of `List<T>` (collections).

Every extension a member file declares MUST have a built-in receiver type. Their behavior is that of the type-system, collections and execution requirements for them.

#### Scenario: Core names need no import
- **WHEN** a file without imports declares `fun f(): Int { val s = 42.toString(); return s.length }`
- **THEN** it typechecks: `toString()` and `length` are members of built-in types

#### Scenario: Core functions are imported
- **WHEN** `import /prism/core` and `fun main() { val s = 42.toString(); println(s.length) }` run, and the same `main` is checked without the import
- **THEN** the first prints `2`, and the second is rejected with `E4001` for `println` alone

#### Scenario: Declarations of the core module
- **WHEN** `prism abi` prints the ABIs of the member files
- **THEN** that of `/prism/core/primitives` holds `public fun Int.toString(): String` and `public intrinsic val String.length: Int`, that of `/prism/collections/list` holds `public intrinsic val <T> List<T>.size: Int`, `public fun <T> List<T>.isEmpty(): Bool`, `public val <T> List<T>.indices: Range` and `public intrinsic mut fun <T> List<T>.add(element: T)`, and neither holds an external

### Requirement: Library Names Are Imported
A file MUST see a public function, extension, struct, enum or value of a library file only through an import of that file, as for a workspace file: no library file is imported implicitly. Without the import, a use MUST be reported as for any unknown name (`E4001`) or member (`E4006`), and an annotation naming such a struct or enum MUST be `E4001`, never an opaque type, each with help naming the import (diagnostics, "Unresolved Library Names Suggest Their Import").

#### Scenario: Library functions are imported
- **WHEN** a file without imports declares `fun main() { println(1) }`, and the same file then declares `import /prism/core`
- **THEN** the first is rejected with `E4001` for `println`, with help naming `import /prism/core`, and the second runs and prints `1`

#### Scenario: Library helpers are imported
- **WHEN** a file without imports declares `fun f(xs: &List<Int>): Int = xs.sumOf { x -> x }`, and the same file then declares `import /prism/collections/sum_of`
- **THEN** the first is rejected with `E4006` for `sumOf`, with help naming `import /prism/collections/sum_of`, and the second typechecks

#### Scenario: Members of a library type are imported
- **WHEN** a file without imports declares `fun f(scope: RecomposeScope) { scope.invalidate() }`, and the same file then declares `import /prism/compose/runtime/recompose_scope`
- **THEN** the first is rejected with `E4001` for `RecomposeScope` alone, with help naming `import /prism/compose/runtime/recompose_scope`, and the second typechecks

#### Scenario: Library types are imported
- **WHEN** a file without imports declares `struct Holder { val c: Composition }` and `fun f(s: &MutableState<Int>?) {}`, the same file then declares `import /prism/compose/runtime/composition` and `import /prism/compose/runtime/state`, and a file without imports declares its own `struct Composition(val n: Int)` and `fun size(c: &Composition): Int = c.n`
- **THEN** the first is rejected with `E4001` at `Composition` and at `MutableState`, each with help naming its import, and the second and third typecheck

### Requirement: Library Names Follow the Rules of Imports
A library name a file imports MUST behave as a name of any imported file: a top-level declaration of the same name in the file MUST shadow it (type-system, "Top-level declarations shadow imports"), a name or extension exported by two of its imports MUST be `E4012` at use, and the file's own extension MUST shadow an imported one. A file that does not import a library file MUST be free to declare any of its names as its own.

#### Scenario: A file's own declaration of a library name
- **WHEN** a file without imports declares `fun listOf(n: Int): Int = n` and `fun f(): Int = listOf(3)`, and another file declares the same with `import /prism/collections/list_of`
- **THEN** both typecheck, the call resolving to `main::listOf` in each

#### Scenario: An imported extension beside the library's
- **WHEN** `lib/util.prism` exports `public fun <T> List<T>.forEach(action: (&T) -> Unit): Unit {}`, a file importing only `/lib/util` declares `fun visit(n: &Int) {}` and `fun f(xs: &List<Int>) { xs.forEach(visit) }`, and a file importing `/lib/util` and `/prism/collections/for_each` declares the same
- **THEN** the first typechecks, the call resolving to `lib/util`'s extension, and the second is rejected with `E4012` naming `lib/util` and `prism/collections/for_each`

### Requirement: Built-In Types and Their Members Need No Import
The built-in types `Int`, `Double`, `Bool`, `Char`, `String`, `Unit`, `Nothing`, `List`, `Heap`, `Rc` and `Range`, and their members, MUST be in scope in every workspace file without an import. A built-in type's members MUST be the compiler's built-in members (`clone()`, `unbox()`) and the extensions that the library's member files declare on it, intrinsic or written in Prism ("Member Files").

#### Scenario: Members need no import
- **WHEN** a file without imports declares `fun f(xs: &mut List<Int>, s: &String): Int { xs.add(1); if (xs.isEmpty()) return 0; return xs.size + s.length + 42.toString().length + xs.indexOf(1) + xs.indices.end }`
- **THEN** the file typechecks

#### Scenario: An extension of a built-in type from another module is imported
- **WHEN** a file without imports declares `fun f(): Int { val d = 16.dp; return 0 }`
- **THEN** the type checker emits `E4006` for `dp`, with help naming `import /prism/compose/ui/dp`

#### Scenario: A share needs no import
- **WHEN** a file without imports declares `fun f(r: &Rc<String>): Rc<String> = r.clone()` and `fun g(): Int = Rc(1)`
- **THEN** the file typechecks

### Requirement: Scenarios Omit Library Imports
A scenario of these specifications whose program uses a library function, extension or type without showing an import MUST be read as that program with an import of each library file declaring a name it uses, and its fixture MUST declare those imports. A scenario about imports MUST show them.

#### Scenario: A scenario's program and its fixture
- **WHEN** a scenario runs `fun main() { println(listOf(1, 2).size) }` and shows no import
- **THEN** its fixture declares `import /prism/collections/list_of` and `import /prism/core`, and prints `2`

### Requirement: The UI Modules Are Bundled
The compiler MUST ship the UI toolkit as the bundled files of `/prism/compose/ui`, `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3`, beside those of `/prism/compose/runtime`. Their files MUST be checked, formatted and compiled by the library tests like every bundled file, and their externals MUST match `prism-ui`'s and `prism-compose`'s entry points.

#### Scenario: The UI modules' externals match the entry points
- **WHEN** `library_tests.rs` checks and compiles every bundled file
- **THEN** every file of `prism/compose/ui`, `prism/compose/foundation`, `prism/compose/layout` and `prism/compose/material3` passes `prism check`, `prism fmt --check` and the backend's check of each external, with no `E6005`

#### Scenario: The UI modules are not in the prelude
- **WHEN** `prism check --explain-cache` runs on a file without imports, and then on the same file with `import /prism/compose/material3/text`
- **THEN** the first lists no file of `prism/compose/`, and the second lists `prism/compose/material3/text.prism` and the files it reaches through imports, `prism/compose/foundation/basic_text.prism` and `prism/compose/ui/modifier.prism` among them, and neither `prism/composer.prism` nor `prism/compose/material3/button.prism`

### Requirement: The UI Handles and Node Functions Are Written in Prism
The library MUST declare, in Prism and with no intrinsic: in `/prism/compose/ui/node`, `NodeId : Copy` and the composables `Node` and `LeafNode`, all `internal`, the two annotated `@ExplicitGroupsComposable`, which start node groups through the protocol; in `/prism/compose/ui/handler_id`, `HandlerId : Copy`, public, over an `internal` word, the word of a callback's registration, compared by it; and in `/prism/compose/ui/run_app`, `runApp`, annotated `@DrivesComposition`.

#### Scenario: The public UI declarations
- **WHEN** `prism abi` prints the ABIs of `/prism/compose/ui/run_app` and `/prism/compose/ui/handler_id`
- **THEN** the first holds `@DrivesComposition public fun runApp` with the parameters `title: &String`, `width: Int` and `height: Int`, each with a default, and `content: compose () -> Unit`, and the second the public struct `HandlerId : Copy` with its `internal` field `word` and no `equals` operator

#### Scenario: Calling runApp with its defaults
- **WHEN** `fun main() { runApp { } }` runs with `import /prism/compose/ui/run_app` under `prism run --headless` with the script `dump`
- **THEN** stdout is `window 800x600`: `width` and `height` took their defaults

#### Scenario: A handler id cannot be made by a program
- **WHEN** a file importing `/prism/compose/ui/handler_id` declares `fun forge(): HandlerId = HandlerId(1)` and `fun word(h: HandlerId): Int = h.word`
- **THEN** the type checker emits `E4007` for the construction and for `word`, each naming the `internal` field `word` of `prism/compose/ui/handler_id`

### Requirement: The Library Passes Its Own Checks
Every library file MUST pass `prism check` with no diagnostic and `prism fmt --check`, and every external MUST match the runtime's function table. The files the executable contains MUST be exactly the `.prism` files of the top-level `library/` directory.

#### Scenario: The library is checked by the compiler's tests
- **WHEN** `cargo test -p prism-cli --test library_tests` runs
- **THEN** it checks and formats every embedded file, compares every external with the runtime table, and compares the embedded file list with the files of `library/prism/`, failing on any difference

### Requirement: Member Files
The members of the built-in types MUST be the extensions on them that the library's member files declare, `/prism/core/primitives` and `/prism/collections/list`, intrinsic or written in Prism. Every workspace file MUST see them without an import, and nothing else of those files; they MUST take precedence over every extension, the file's own included.

#### Scenario: A member wins over the file's own extension
- **WHEN** a file declares `fun <T> List<T>.isEmpty(): Bool = true` and `fun main() { println(listOf(1).isEmpty()) }`
- **THEN** the type checker emits `E4010` for the extension, saying that the member `isEmpty` of `List<T>` that `/prism/collections/list` declares always takes precedence (collections, "List Members Take Precedence Over Extensions")

### Requirement: Scenarios Written Before the Library Was Split
A requirement or scenario of these specifications that names a library module by its path before the library was split into small files (`/prism/collections`, `prism/compose/ui.prism`, `prism/compose/runtime::remember`) MUST be read with the files that took over that module: a declaration is named by the file that now declares it, and an import of such a module stands for the imports of the files that declare the names the scenario uses.

#### Scenario: A scenario naming a former module
- **WHEN** a scenario written before the split says that a body calls `prism/collections::listOf<Int>`, or that a file imports `/prism/compose/runtime` and calls `remember`
- **THEN** its fixture's snapshot shows `prism/collections/list_of::listOf<Int>`, and its fixture declares `import /prism/compose/runtime/remember`

## REMOVED Requirements

### Requirement: Kotlin's Packages of the Library
**Reason**: The library is under the reserved root `prism` again, in small files imported by their paths (D-013); no declaration is under a `kotlin` package.
**Migration**: `import kotlin.io.println` becomes `import /prism/core`, `import kotlin.collections.listOf` `import /prism/collections/list_of`, and `import kotlin.system.exitProcess` `import /prism/system`.

### Requirement: Compose's Packages of the Library
**Reason**: As above: Compose's module split stays, as directories of `/prism/compose`, and Compose's source files give the file names ("The Library's Files").
**Migration**: `import androidx.compose.material3.Text` becomes `import /prism/compose/material3/text`; the help of an unresolved name gives each import.

### Requirement: Prism's Own Packages of the Library
**Reason**: Every library file is under `prism`, so nothing separates Prism's own names from Kotlin's or Compose's.
**Migration**: `import prism.structurallyEqual` becomes `import /prism/core/equality`.

### Requirement: Legacy Module Paths
**Reason**: An import names one file (D-013). The former modules were split, and a path that named one names no file.
**Migration**: `import /prism/compose/ui` becomes one import per file of `/prism/compose/ui/` whose names the file uses; `import /prism/core`, `/prism/system` and `/prism/composer` stay valid, `/prism/core` giving `print` and `println` alone.

## RENAMED Requirements

- FROM: `### Requirement: Scenarios Written Before the Library Moved`
- TO: `### Requirement: Scenarios Written Before the Library Was Split`
