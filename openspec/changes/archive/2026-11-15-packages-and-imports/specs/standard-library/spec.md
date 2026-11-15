## ADDED Requirements

### Requirement: Kotlin's Packages of the Library
The library MUST declare, in the packages Kotlin gives them: in `kotlin`, the members of the number types, `Bool`, `Char` and `String`; in `kotlin.io`, `print` and `println`; in `kotlin.collections`, the members of `List<T>`, `listOf` and the list helpers; and in `kotlin.system`, `exitProcess`.

#### Scenario: Kotlin's names by their packages
- **WHEN** a file declares `import kotlin.collections.listOf`, `import kotlin.io.println`, `import kotlin.system.exitProcess` and `fun main() { println(listOf(1).size); exitProcess(3) }`, and runs
- **THEN** it prints `1` and exits with status 3: a package import of a default name is accepted

### Requirement: Compose's Packages of the Library
The library MUST declare each Compose name in Compose's package: the runtime in `androidx.compose.runtime`, `SnapshotStateList` in its `snapshots`; `Modifier` and `Alignment` in `androidx.compose.ui`, with `Color` and `Shape` in `graphics`, `Dp`, `TextUnit` and `Constraints` in `unit`, `TextStyle` in `text`, `Role` in `semantics` and `Layout` in `layout`; `androidx.compose.foundation` with its `layout`, `shape`, `text` and `selection`; and `androidx.compose.material3`.

#### Scenario: A screen with Compose's imports
- **WHEN** a file declares `import androidx.compose.foundation.layout.Column`, `import androidx.compose.foundation.layout.padding`, `import androidx.compose.material3.Text`, `import androidx.compose.ui.Modifier`, `import androidx.compose.ui.unit.dp`, `import prism.compose.ui.runApp` and `fun main() { runApp { Column(modifier = Modifier.padding(8.dp)) { Text("a") } } }`, and runs with `--headless --check-allocations` and the script `dump`
- **THEN** the dump holds a `column #1` line with `padding(8)` and a `text #2` line showing `"a"`, stderr is empty and the exit status is 0

#### Scenario: The state list in its package
- **WHEN** a file declares `import androidx.compose.runtime.mutableStateListOf`, `import androidx.compose.runtime.snapshots.*` and `fun count(xs: &SnapshotStateList<Int>): Int = xs.size`, and the same file is checked without its second import
- **THEN** the first typechecks, and the second is rejected with `E4001` for `SnapshotStateList`, with help naming `import androidx.compose.runtime.snapshots.SnapshotStateList`

### Requirement: Prism's Own Packages of the Library
What has no Kotlin or Compose name MUST be declared under `prism`: `structurallyEqual` in `prism`, the composer protocol in `prism.compose`, and `runApp` in `prism.compose.ui`. A Prism-only function on a Compose type (`composition`, `recompose`, `dump`, `update`) MUST stay in the package of its type.

#### Scenario: Prism's own names by their packages
- **WHEN** a file without imports declares `fun <T> same(a: &T, b: &T): Bool = structurallyEqual(a, b)`, and the same file then declares `import prism.structurallyEqual`
- **THEN** the first is rejected with `E4001` for `structurallyEqual`, with help naming `import prism.structurallyEqual`, and the second typechecks

### Requirement: Legacy Module Paths
Until `old-surface-removal`, `import /prism/<module>` of a module the library had before it moved (`core`, `collections`, `system`, `composer`, `compose/runtime`, `compose/ui`, `compose/foundation`, `compose/layout`, `compose/material3`) MUST bring every public declaration that module had, from the files that took it over, and MUST reach those files, as a root-anchored import of a workspace file does.

#### Scenario: A program with the former imports
- **WHEN** `import /prism/compose/layout`, `import /prism/compose/material3`, `import /prism/compose/ui` and `fun main() { runApp { Column { Text("a") } } }` run with `--headless --check-allocations` and the script `dump`
- **THEN** the dump holds a `column #1` line and a `text #2` line showing `"a"`, stderr is empty and the exit status is 0

#### Scenario: A former module gives only its own names
- **WHEN** a file declares `import /prism/compose/material3` and `fun f(): Int = 4.dp.value`
- **THEN** the type checker emits `E4006` for `dp`, which `/prism/compose/ui` declared, with help naming `import androidx.compose.ui.unit.dp`

### Requirement: Member Files
The members of the built-in types MUST be the extensions on them that the library's member files declare, `kotlin/Primitives.prism` and `kotlin/collections/List.prism`, intrinsic or written in Prism. They MUST be found by name in every file, as default imports are, and MUST take precedence over every extension, the file's own included.

#### Scenario: A member wins over the file's own extension
- **WHEN** a file declares `fun <T> List<T>.isEmpty(): Bool = true` and `fun main() { println(listOf(1).isEmpty()) }`
- **THEN** the type checker emits `E4010` for the extension, saying that the member `isEmpty` of `List<T>` that `/kotlin/collections/List` declares always takes precedence (collections, "List Members Take Precedence Over Extensions")

### Requirement: Scenarios Written Before the Library Moved
A requirement or scenario of these specifications that names a library module by its former path (`/prism/core`, `prism/compose/ui.prism`, `prism/collections::listOf`) MUST be read with the files and packages that took over that module, a declaration being named by the file that now declares it. An `import /prism/<module>` in such a scenario stays valid as written ("Legacy Module Paths").

#### Scenario: A scenario naming a former module
- **WHEN** a scenario written before the move says that a body calls `prism/collections::listOf<Int>`, or that a diagnostic is located in `prism/collections.prism`
- **THEN** its fixture's snapshot shows `kotlin/collections/Collections::listOf<Int>`, or `kotlin/collections/Collections.prism`

## MODIFIED Requirements

### Requirement: The Compiler Ships the Library
The `prism` executable MUST contain the source of every library file and MUST NOT read library files from disk. The sources MUST be the `.prism` files under the top-level `library/` directory of the compiler's repository, laid out as a workspace: the file `library/<path>.prism` MUST declare the package its directory names, under one of the reserved roots `kotlin`, `kotlinx`, `androidx` and `prism`, and `<path>` MUST be its module path.

#### Scenario: A library module is imported
- **WHEN** `app/main.prism` declares `import /prism/core`, `import /prism/system` and `fun main() { println(1); exitProcess(3) }`, in a workspace with no `prism` directory
- **THEN** `prism run app/main.prism` prints `1` and exits with status 3

#### Scenario: The composer module is not in the prelude
- **WHEN** `prism check --explain-cache main.prism` runs on a file without imports, and again after the file declares `import /prism/composer`
- **THEN** the first explanation names no `prism/compose/Composer.prism`, the file that took over `/prism/composer`, and the second names it

### Requirement: Library Modules Compile Like Workspace Files
A library file MUST go through every stage a workspace file does: Phase 1 extracts its ABI, Phase 2 checks its bodies, its generics are instantiated per program, and its code is a unit of its own, cached like a workspace file's. A program MUST parse only the library files it reaches, by a name or by a root-anchored import, directly or transitively; the library's index MUST need no parse.

#### Scenario: Unreached modules are not parsed
- **WHEN** `prism check --explain-cache main.prism` runs on a file holding `fun main() {}`, and on a file holding `fun main() { println(1) }`
- **THEN** the first names `main.prism` alone, and the second also names `kotlin/io/Console.prism` and no file under `androidx/`

#### Scenario: An imported module is parsed
- **WHEN** `prism check --explain-cache main.prism` runs on a file that declares `import /prism/compose/runtime`
- **THEN** its file lines name `androidx/compose/runtime/Runtime.prism` and `androidx/compose/runtime/snapshots/SnapshotStateList.prism`, the files that took over that module, and `main.prism`, and no file under `androidx/compose/ui` or `androidx/compose/material3`

### Requirement: The Core Module
The library MUST declare `print` and `println` as public intrinsics of `kotlin.io`, and every member of the built-in types in its member files:
- `toString()` of `Int`, `Double`, `Bool` and `Char`, written in Prism;
- the intrinsic property `val String.length: Int`;
- the members of `List<T>` (collections).

Every extension a member file declares MUST have a built-in receiver type. Their behavior is that of the type-system, collections and execution requirements for them.

#### Scenario: Core names need no import
- **WHEN** a file without imports declares `fun f(): Int { val s = 42.toString(); return s.length }`
- **THEN** it typechecks: `toString()` and `length` are members of built-in types

#### Scenario: Core functions are imported
- **WHEN** `import /prism/core` and `fun main() { val s = 42.toString(); println(s.length) }` run, and the same `main` runs without the import
- **THEN** both print `2`: `println` is a default import, and the root-anchored import of the former module is still accepted

#### Scenario: Declarations of the core module
- **WHEN** `prism abi` prints the ABIs of the member files `kotlin/Primitives.prism` and `kotlin/collections/List.prism`
- **THEN** between them they hold `public fun Int.toString(): String`, `public intrinsic val String.length: Int`, `public intrinsic val <T> List<T>.size: Int`, `public fun <T> List<T>.isEmpty(): Bool`, `public val <T> List<T>.indices: Range` and `public intrinsic mut fun <T> List<T>.add(element: T)`, and no external

### Requirement: Library Names Are Imported
A file MUST see a public function, extension, struct, enum or value of the library only through its scope, as for a workspace package: an import of the name or of its package, or a default import. Otherwise a use MUST be reported as for any unknown name (`E4001`) or member (`E4006`), and an annotation naming such a struct or enum MUST be `E4001`, never an opaque type, each with help naming the import (diagnostics, "Unresolved Library Names Suggest Their Import").

#### Scenario: Library functions are imported
- **WHEN** a file without imports declares `fun main() { exitProcess(3) }`, and the same file then declares `import kotlin.system.exitProcess`
- **THEN** the first is rejected with `E4001` for `exitProcess`, with help naming `import kotlin.system.exitProcess`, and the second exits with status 3

#### Scenario: Library helpers are imported
- **WHEN** a file without imports declares `fun f(n: Int): Int = n.dp.value`, and the same file then declares `import androidx.compose.ui.unit.dp`
- **THEN** the first is rejected with `E4006` for `dp`, with help naming `import androidx.compose.ui.unit.dp`, and the second typechecks

#### Scenario: Members of a library type are imported
- **WHEN** a file without imports declares `fun f(scope: RecomposeScope) { scope.invalidate() }`, and the same file then declares `import androidx.compose.runtime.*`
- **THEN** the first is rejected with `E4001` for `RecomposeScope` alone, with help naming `import androidx.compose.runtime.RecomposeScope`, and the second typechecks

#### Scenario: Library types are imported
- **WHEN** a file without imports declares `struct Holder { val c: Composition }` and `fun f(s: &MutableState<Int>?) {}`, the same file then declares `import androidx.compose.runtime.Composition` and `import androidx.compose.runtime.MutableState`, and a file without imports declares its own `struct Composition(val n: Int)` and `fun size(c: &Composition): Int = c.n`
- **THEN** the first is rejected with `E4001` at `Composition` and at `MutableState`, each with help naming its import, and the second and third typecheck

### Requirement: Library Names Follow the Rules of Imports
A library name MUST resolve like a name of any package (type-system, "Top-Level Names Resolve by Level"): a declaration of the file or of its package MUST shadow a star-imported, path-imported or default one, a name or extension that two imports of one level give MUST be `E4012` at use, and a path-imported one MUST shadow a default one. A file MUST be free to declare any name of the default imports as its own.

#### Scenario: A file's own declaration of a library name
- **WHEN** a file without imports declares `fun listOf(n: Int): Int = n` and `fun f(): Int = listOf(3)`, and another file declares the same with `import /prism/collections`
- **THEN** both typecheck, the call resolving to `main::listOf` in each

#### Scenario: An imported extension beside the library's
- **WHEN** `lib/util.prism` exports `public fun <T> List<T>.forEach(action: (&T) -> Unit): Unit {}`, a file importing only `/lib/util` declares `fun visit(n: &Int) {}` and `fun f(xs: &List<Int>) { xs.forEach(visit) }`, and a file importing `/lib/util` and `/prism/collections` declares the same
- **THEN** the first typechecks, the call resolving to `lib/util`'s extension, which shadows the default import's, and the second is rejected with `E4012` naming `lib/util` and `kotlin/collections/Collections`, two imports of one level

### Requirement: Built-In Types and Their Members Need No Import
The built-in types `Int`, `Double`, `Bool`, `Char`, `String`, `Unit`, `Nothing`, `List`, `Heap`, `Rc` and `Range`, and their members, MUST be in scope in every workspace file without an import. A built-in type's members MUST be the compiler's built-in members (`clone()`, `unbox()`) and the extensions that the library's member files declare on it, intrinsic or written in Prism ("Member Files").

#### Scenario: Members need no import
- **WHEN** a file without imports declares `fun f(xs: &mut List<Int>, s: &String): Int { xs.add(1); if (xs.isEmpty()) return 0; return xs.size + s.length + 42.toString().length + xs.indexOf(1) + xs.indices.end }`
- **THEN** the file typechecks

#### Scenario: An extension of a built-in type from another module is imported
- **WHEN** a file without imports declares `fun f(): Int { val d = 16.dp; return 0 }`
- **THEN** the type checker emits `E4006` for `dp`, with help naming `import androidx.compose.ui.unit.dp`

#### Scenario: A share needs no import
- **WHEN** a file without imports declares `fun f(r: &Rc<String>): Rc<String> = r.clone()` and `fun g(): Int = Rc(1)`
- **THEN** the file typechecks

### Requirement: Scenarios Omit Library Imports
A scenario of these specifications whose program uses a library function, extension or type without showing an import MUST be read as that program with an import of each library name it uses that no default import brings, and its fixture MUST declare those imports, as package imports or, until `old-surface-removal`, as root-anchored imports of the former modules. A scenario about imports MUST show them.

#### Scenario: A scenario's program and its fixture
- **WHEN** a scenario runs `fun main() { println(listOf(1, 2).size) }` and shows no import
- **THEN** its fixture needs no import, `println` and `listOf` being default imports, and prints `2`; a fixture written before the move MAY keep `import /prism/collections` and `import /prism/core`

### Requirement: The UI Modules Are Bundled
The compiler MUST ship the UI toolkit as bundled files of Compose's packages ("Compose's Packages of the Library"): `androidx.compose.ui`, `androidx.compose.foundation`, the packages below them, and `androidx.compose.material3`. Their files MUST be checked, formatted and compiled by the library tests like every bundled file, and their externals MUST match `prism-ui`'s and `prism-compose`'s entry points.

#### Scenario: The UI modules' externals match the entry points
- **WHEN** `library_tests.rs` checks and compiles every bundled module
- **THEN** every file under `library/androidx/compose/` passes `prism check`, `prism fmt --check` and the backend's check of each external, with no `E6005`

#### Scenario: The UI modules are not in the prelude
- **WHEN** `prism check --explain-cache` runs on a file holding `fun main() {}`, and then on the same file with `import /prism/compose/material3`
- **THEN** the first lists no file under `androidx/`, and the second lists `androidx/compose/material3/Material3.prism` and the toolkit and runtime files it reaches, `androidx/compose/ui/node/Nodes.prism` and `androidx/compose/runtime/Runtime.prism` among them, and not `prism/compose/Composer.prism`

### Requirement: The UI Handles and Node Functions Are Written in Prism
The library MUST declare, in Prism and with no intrinsic: in `androidx.compose.ui.node`, `NodeId : Copy` and the composables `Node` and `LeafNode`, all `internal`, the two annotated `@ExplicitGroupsComposable`, which start node groups through the protocol; in `androidx.compose.ui`, `HandlerId : Copy`, public, over an `internal` word, the word of a callback's registration, compared by it; and in `prism.compose.ui`, `runApp`, annotated `@DrivesComposition`.

#### Scenario: The public UI declarations
- **WHEN** `prism abi` prints the ABIs of `prism/compose/ui/App.prism`, `androidx/compose/ui/Modifier.prism` and `androidx/compose/ui/node/Nodes.prism`
- **THEN** between them they hold `@DrivesComposition public fun runApp` with the parameters `title: &String`, `width: Int` and `height: Int`, each with a default, and `content: compose () -> Unit`, and the public struct `HandlerId : Copy` with its `internal` field `word`, no `equals` operator of `HandlerId`, and `NodeId`, `Node` and `LeafNode` as `internal` declarations

#### Scenario: Calling runApp with its defaults
- **WHEN** `fun main() { runApp { } }` runs with `import /prism/compose/ui` under `prism run --headless` with the script `dump`
- **THEN** stdout is `window 800x600`: `width` and `height` took their defaults

#### Scenario: A handler id cannot be made by a program
- **WHEN** a file importing `/prism/compose/ui` declares `fun forge(): HandlerId = HandlerId(1)` and `fun word(h: HandlerId): Int = h.word`
- **THEN** the type checker emits `E4007` for the construction and for `word`, each naming the `internal` field `word` of `androidx/compose/ui/Modifier`

### Requirement: The Library Passes Its Own Checks
Every library module MUST pass `prism check` with no diagnostic and `prism fmt --check`, and every external MUST match the runtime's function table. The modules the executable contains MUST be exactly the `.prism` files of the top-level `library/` directory.

#### Scenario: The library is checked by the compiler's tests
- **WHEN** `cargo test -p prism-cli --test library_tests` runs
- **THEN** it checks and formats every embedded module, compares every external with the runtime table, and compares the embedded file list with the files of `library/` and each file's package with its directory, failing on any difference

## REMOVED Requirements

### Requirement: Library Files Import What They Use
**Reason**: Kotlin's packages and default imports apply to library files as to any file: a library file sees its package's other files and the default imports without an import, and imports every other name it uses. The rule that no library module is implicit (`explicit-library` D1) is superseded by D-007.
**Migration**: Library files import the names of other packages they use with package imports; `library_tests.rs` still checks every file. The fixtures of its two scenarios are deleted.
