# Design: explicit-file-imports

## Context

`proposal.md` gives the motivation: the user's decision D-013. What the code does when this change starts (`main` at `cb1a0f31`):

- **A package is a namespace.** `DependencyGraph` (`crates/prism-resolver/src/graph.rs`) outlines every file of each directory a program references (`prism_parser::outline`, `index.rs`), builds a `FileScope` of four levels per file (`scope.rs`), looks up every name the file mentions and reaches the files that declare them.
- **A checker sees names, not files.** `typecheck_file` gives the checker the candidates of each mentioned name by level (`TypeChecker::ingest_candidates`); `ScopeStack` has an import layer per level; members need no import (`sees_type`, `E4014` retired).
- **A check key is a list of resolved names** (`CacheKeys::check_key`), and the cache holds an index entry per package and one for the library.
- **The library** is 23 files under `library/kotlin`, `library/androidx` and `library/prism`, with package imports of single names and a table from the nine former module paths to them (`LEGACY_MODULES`). Nearly every fixture still writes the former paths: 906 files import `/prism/core`, 299 `/prism/compose/runtime`, 282 `/prism/collections`.
- **A watch session** watches the directories of the referenced packages and outlines what changes in them.

`classes` and `overloads` are being implemented on `main` at the same time, told to use only the original import syntax and to build on a file's direct imports; `numeric-tower` is proposed and edits every library file.

## Reconciliation (2026-11-15, before applying)

The packet was applied by its proposer the same day, on the `main` it was written against (`cb1a0f31`): no change had landed in between, every MODIFIED block was written from the main text of that commit, and `openspec validate explicit-file-imports --strict` is clean once the sixteen package scenarios of D11 are deleted from the main specs, which task 2.9 does in the first implementation commit. `classes` and `overloads` are reconciled at each rebase; what they brought is recorded under "Implementation notes".

## Goals / Non-Goals

**Goals:** the original rule, exactly: a file's dependencies are its import lines; a file nothing imports is never read; a check key is content and direct imports' ABI hashes; the library in small files along Compose's sources, each imported explicitly; every source of the repository converted; the per-unit cost of a start measured and reduced where that is contained.

**Non-Goals:** precompiling the library with the compiler (D-009, `ROADMAP.md`); per-declaration ABI hashes; a shorter spelling for many imports of one directory (D7); respelling the library's sources to Kotlin's (`Bool`, `compose fun`), which `old-surface-removal` does; Rust packages.

## Decisions

### D1. The work starts from a revert, and what is kept is put back by hand

The sixteen commits of `packages-and-imports` and its review are reverted in reverse order (`git revert -n`, the archive commit and the documents aside), which restores the resolver, the checker's import code, the binder, the keys, the watch session and the nine library files as they were, with the fixtures the change had deleted. Two reverted commits (`36be9d3c`, `0a1491ec`) carried hunks of `smart-casts` that had been staged with them; those are restored (the `when` subject in `hash_expr_span_free`, the fact annotations in `ingest_file_abi`). What is kept (D2) is then re-applied on the restored code.

- *Rejected:* editing the package code down to the original rule by hand (5,000 lines touched by sixteen commits, and the original is in the history, tested); reverting the archive commit too (the main specs change by delta at archive, as every change's do).
- *Compile time:* none.

### D2. What is removed and what is kept

**Removed**, each with the code that implemented it:

| Item | Where |
|---|---|
| Implicit visibility between the files of a directory | `FileScope`'s package level, `index.rs` |
| Dotted, star and aliased imports | `ImportKind`, `parse_import_decl`, `Extension::alias_of` |
| Default imports | `DEFAULT_PACKAGES`, `import_defaults` |
| The package index and the outline pass | `outline.rs`, `index.rs`, `OutlineCache`, `EntryKind::Index`, the library's index entry |
| Resolution by level | `ImportLevel`, the import layers of `ScopeStack`, `ingest_candidates`, `FileAbi::symbols_named` |
| Dependencies by mentioned name | `mentions_of`, the table of implied names, `SourceNode::{mentions, resolved, dependencies}`, mention keys, the corpus check `mentions_cover_what_files_use` |
| Members need no import | `sees_type` over reachable definitions, the visibility of `AbiTypeDefinition`; `E4014` and `reject_unimported_members` return |
| Variants named through their enum (D20 of that change) | an imported file brings its enums' bare variant names again |
| The watch of outlined files and package directories | `watched_directories`, `outlined_files` |
| The library under `kotlin.*` and `androidx.*`, the reserved roots other than `prism` | `RESERVED_ROOTS`, `is_reserved_root` |
| The legacy import table | `LEGACY_MODULES` (D6: the former paths name directories now) |
| `E1009`, `E1010` | retired in the catalog, never reused |

**Kept**, each because it does not depend on packages:

| Item | Why it stands alone |
|---|---|
| `internal` visibility | Small library files share plumbing (`NodeId`, `Node`, the `prism_ui_*` externals, `Observer`) that programs must not see; `package` visibility cannot say it across the library's directories. It means visible within one root: the workspace, or the bundled library. |
| A type the file may not name hides its fields (`E4006`) | Before `packages-and-imports`, a file read the fields of a `package` struct of another package through a value a public function gave it. The review closed that for reached types; here it is closed for an imported file's exported types, from the visibility the ABI already records for the symbol. |
| An entry given under another case is one file | On a file system that ignores case, `prism run app/Main.prism` and a file that imports `main` named two nodes for one file, each with its own top-level values. The entry is known by the name its directory lists. |
| `E1003` says `declares no package` | `prism check <dir>` still compares the packages of a directory's files. |
| A unit entry holds its file's summary | One read per unchanged file at a start instead of two; it matters more with 68 library files. |
| A graph's nodes share their syntax trees | No tree is copied out of the store or the parsed library. |
| The `resolve` line of `--timings` | It is the per-file cost this change must report. |
| The cache's format is bumped | Entries of the mention-key format are never read. |

- *Rejected:* keeping "members need no import" (it reads a type's fields from the ABI of a file the reader does not import, so the file would depend on something its text does not name; and the user asked for the original rule); keeping the outline pass for the import help (the help lists library declarations on the error path only, from the library's parsed files, as before).
- *Compile time:* the graph does one path lookup per import. Nothing is lexed twice, indexed or looked up by name.

### D3. Imports: the two original forms, and what a Kotlin habit gets

`import /a/b` and `import b`, parsed as before (`ImportDecl { is_root, path }`). The original language had no alias, so there is none.

- `import a.b.C` is a syntax error (`E2001`) at its first dot, whose message says what to write: `import /a/b` from the root, or `import b` beside the importing file (the file is what comes before a last segment that starts with a capital, a declaration by Kotlin's convention). A Kotlin developer types this form by habit, so the message is where the rule is taught. Before `packages-and-imports` the parser read dots as slashes and the resolver answered `E1006` with no location; the grammar is now exactly the two forms, so `import /a.b` and `import a/b`, which were accepted or rejected by accident, are the same error, and `E1006` is left with a file that imports itself.
- `import a.b.*` and `import x as y` are `E2001` with a message of their own (an import names one file; an import takes no alias) instead of "expected identifier".
- A root-anchored import that names a directory is `E1002`, as any missing file. When the directory is one of the library's (`import /prism/compose/material3`, `import /prism/collections`: what every source wrote before the split), the help lists that directory's files as the imports to choose from.

- *Rejected:* keeping `E1006` for a dotted path, as the original scenario had it (no location, and `prism fmt` rewrote `import a.b.C` as `import a/b/C`, one invalid import into another, since it printed what the parser had read as a path); accepting `import a.b.C` as a spelling of a file import (two spellings of one thing, and the last segment would name a declaration that the import does not select).
- *Compile time:* none; the help is built on the error path.

### D4. A file's inputs: its imports and the member files

`SourceNode` has `direct_imports` and `member_imports` again. A workspace file's Phase 2 reads the ABIs of its direct imports, then the member scope (`MemberScope`, built once per program from the member files' ABIs). Its check key is the format version, the compiler's identity, its module path, its source, its direct imports' ABI hashes in import order, and the member files' ABI hashes. A library file reads only its direct imports, the member files included ("Library Files Import What They Use").

The member files are the one input a workspace file does not name. That is what "built-in types and their members are in scope everywhere" costs, and it is the original rule: they declare members of built-in types only, and a test holds them to that.

- *Compile time:* per file, one ABI ingestion per import, linear in the imported ABIs, as before `packages-and-imports`. With small library files an import brings a few declarations instead of a module's.
- *Rejected:* member files reached only when a member is used (the key would need the names a file mentions, which is the analysis D-013 removes).

### D5. The library's files

The library is `library/prism/`, a workspace whose root package is `prism`. "Large" is defined so that a test can hold it: **a library file holds one component or concept and at most 200 lines, comments included.** 200 lines is what the largest single components need with their defaults and comments (the measurement of a row or column, the steps of the layout modifiers, the composer protocol's 18 entry points), a file that size is checked and compiled in a few hundred microseconds, and above it a file has always turned out to hold two concepts. `library_tests.rs` fails for a longer file.

File names are lower-case path segments with `_` between words (`text_field`, `material_theme`), as the repository's other multi-word Prism files are named (`tests/benchmarks/word_boxes.prism`). Declarations keep Kotlin's and Compose's names.

| Directory | File | Declarations | After |
|---|---|---|---|
| `prism` | `core` | `print`, `println` | Kotlin's `Console.kt` |
| | `system` | `exitProcess` | `Process.kt` |
| | `composer` | the composer protocol (`startGroup`, `endGroup`, ...) | Compose's `Composer` |
| `prism/core` | `primitives` | members of `Int`, `Double`, `Bool`, `Char`, `String` and `Any` (a member file) | `Primitives.kt` |
| | `equality` | `structurallyEqual` | |
| `prism/collections` | `list` | members of `List<T>` (a member file) | `List` |
| | `list_of` | `listOf` | `Collections.kt` |
| | `for_each` | `forEach`, `forEachIndexed` | |
| | `map`, `filter`, `any`, `all`, `none`, `count`, `index_of_first`, `fold`, `sum_of`, `join_to_string` | the function of that name | |
| `prism/compose/runtime` | `composition` | `Composition`, `composition`, `setContent`, `recompose`, `dump` | `Composition.kt` |
| | `current_composer` | `currentComposer` | `Composables.kt` |
| | `remember` | `remember` | `Remember.kt` |
| | `key` | `key` | `Composables.kt` |
| | `recompose_scope` | `RecomposeScope`, `currentRecomposeScope`, `invalidate` | `RecomposeScope.kt` |
| | `observer` | `Observer` and the observation entry points (internal), `keepForReaders` | the snapshot observer |
| | `state` | `State`, `MutableState`, `mutableStateOf`, `value`, `update` | `SnapshotState.kt` |
| | `snapshot_state_list` | `SnapshotStateList` and its members, `mutableStateListOf` | `SnapshotStateList.kt` |
| | `effects` | `SideEffect` | `Effects.kt` |
| `prism/compose/ui` | `modifier` | `Modifier`, `ModifierElement`, `ModifierElements`, `then`; internal `append`, `element`, `textFieldFrame` | `Modifier.kt` |
| | `handler_id` | `HandlerId` | |
| | `alignment` | `Alignment`, `Alignments` | `Alignment.kt` |
| | `color` | `Color`, `Colors` | `Color.kt` |
| | `shape` | `Shape`, `RectangleShape` | `Shape.kt`, `RectangleShape.kt` |
| | `dp` | `Dp`, `Dps`, `Int.dp` | `Dp.kt` |
| | `text_unit` | `TextUnit`, `TextUnits`, `Int.sp` | `TextUnit.kt` |
| | `constraints` | `Constraints` and its members | `Constraints.kt` |
| | `text_style` | `TextStyle`, `TextStyles` | `TextStyle.kt` |
| | `role` | `Role`, `Roles`; internal `roleCode` | `SemanticsProperties.kt` |
| | `node` | internal: `NodeId`, `Node`, `LeafNode`, `LayoutNode`, `LeafLayoutNode`, the node kinds, the UI runtime's setters | `ComposeNode`, `LayoutNode.kt` |
| | `measurable` | `Measurable`, `measure`; internal `ParentData`, `parentData`, `MeasuredChild` | `Measurable.kt` |
| | `placeable` | `Placeable`, `PlacementScope`, `place`, `placeRelative` | `Placeable.kt` |
| | `measure_scope` | `MeasureScope`, `MeasureResult`, `layout`, `Dp.roundToPx` | `MeasureScope.kt`, `MeasureResult.kt` |
| | `layout` | `Layout` | `Layout.kt` |
| | `layout_modifier` | `Modifier.layout`; internal `measureElement` | `LayoutModifier.kt` |
| | `run_app` | `runApp` | |
| `prism/compose/foundation` | `background`, `border`, `clickable`, `toggleable` | the modifier of that name | `Background.kt`, `Border.kt`, `Clickable.kt`, `Toggleable.kt` |
| | `shapes` | `RoundedCornerShape`, `CircleShape` | `RoundedCornerShape.kt` |
| | `basic_text` | `BasicText` | `BasicText.kt` |
| | `basic_text_field` | `BasicTextField` | `BasicTextField.kt` |
| `prism/compose/layout` | `arrangement` | `Arrangement`, `Arrangements`, `spacedBy` | `Arrangement.kt` |
| | `box` | `Box`, `BoxScope`, its `align`; internal `measureBox` | `Box.kt` |
| | `column` | `Column`, `ColumnScope`, its `weight` and `align` | `Column.kt` |
| | `row` | `Row`, `RowScope`, its `weight` and `align` | `Row.kt` |
| | `row_column` | internal: the measurement of a line of children | `RowColumnImpl.kt` |
| | `spacer` | `Spacer` | `Spacer.kt` |
| | `padding` | `Modifier.padding` | `Padding.kt` |
| | `size` | `width`, `height`, `size`, `defaultMinSize`, `fillMaxWidth`, `fillMaxHeight`, `fillMaxSize` | `Size.kt` |
| | `offset` | `Modifier.offset` | `Offset.kt` |
| `prism/compose/material3` | `color_scheme` | `ColorScheme` | `ColorScheme.kt` |
| | `typography` | `Typography` | `Typography.kt` |
| | `material_theme` | `MaterialTheme`, `MaterialThemeValues` | `MaterialTheme.kt` |
| | `button` | `Button`, `ButtonDefaults`, `ButtonDefaultsValues`, `ButtonColors`, `buttonColors` | `Button.kt` |
| | `surface` | `Surface`; internal `SurfaceBox` | `Surface.kt` |
| | `text` | `Text` | `Text.kt` |
| | `checkbox` | `Checkbox` | `Checkbox.kt` |
| | `text_field` | `TextField` | `TextField.kt` |

68 files. Three points where this is a choice:

- **`/prism/core` stays a file, and gives `print` and `println` alone.** It is the import nearly every program writes, it is what the original language and D-013's own wording use ("a file imports `/prism/core` for `println`"), and the file is one concept, the console. The members it used to declare move to the member files, and `structurallyEqual` to `/prism/core/equality`. A file `prism/core.prism` beside a directory `prism/core/` is two different paths: an import names a file, never a directory. *Rejected:* `/prism/core/console` (the rule "a module directory holds its files and nothing sits beside it" is tidier, but it changes the most written import of the language for no dependency it clarifies).
- **Two member files, not one per built-in type.** They are an input of every workspace file (D4), so each is a unit every program loads. `primitives` (54 lines) and `list` (40 lines) are one concept each today; `numeric-tower` will split `primitives` by type when it grows it, by which time the per-unit cost must make that free (D9).
- **One file per list helper.** `import /prism/collections/map` says which function a file uses, where a file per family (`transform`, `aggregate`) would not, and a Kotlin import names one declaration too. Variants of one operation share a file (`forEach` and `forEachIndexed`).

What crosses files inside the library is `internal`: the node layer, `Modifier.append` and `element`, `roleCode`, `measureBox`, the measurement of a line, `Observer`, `SurfaceBox`, `ParentData`. An external two files need is declared once, `internal`, in the file of its concept, instead of privately in each.

- *Compile time:* a program compiles the library files it imports, directly or transitively, instead of whole modules: a screen that uses `Text` and `Column` no longer compiles `Button`, `Checkbox` and `TextField`. It loads more units; D9 is about what each costs.
- *Rejected:* keeping the nine files (three were over 350 lines, `ui` 864: the monoliths the user named); one directory level more, as Compose's packages have (`ui/unit/dp`, `ui/graphics/color`: longer imports for the same files, and the user chose the original paths over Kotlin's package names).

### D6. Sources written before the split

`import /prism/collections`, `/prism/compose/runtime`, `/prism/compose/ui`, `/prism/compose/foundation`, `/prism/compose/layout` and `/prism/compose/material3` named files and now name directories. No table maps them: every source of the repository is converted by a script that asks the compiler which library files each file needs (the import help of `E4001`, `E4006` and `E4014`), and the 18 specs that name the former modules are read through one rule, "Scenarios Written Before the Library Was Split" (`standard-library`).

- *Rejected:* keeping the former paths as imports of every file of the directory (a directory import under another name: a file would depend on files its text does not name, and on files added later).

### D7. No shorter spelling for many imports of one directory

A screen that uses eight components writes eight import lines. No directory import, no re-exporting file, no grouped form (`import /prism/compose/material3/{button, text}`) is added: each would make a line stand for several files, and the first two would make a file depend on files it does not name. `prism fmt` keeps the lines sorted, so they read as a list. If the user finds the lists too long once real screens are ported, the grouped form is the candidate: it is pure syntax for several file imports, names every file, and costs nothing at compile time. It is reported as an option, not built.

### D8. `prism fmt`

Imports are printed with `/` between segments and sorted as one block by their text, a root-anchored path with its leading `/`, so root-anchored imports come before sibling ones, as before `packages-and-imports`. A comment among the imports keeps their written order. `internal` is printed as written.

### D9. The per-unit cost

A UI program imported 7 library files before `packages-and-imports`, reached 20 after it, and will reach 30 to 45 of the 68. What each cached unit costs at a warm start is measured in task group 4 with a trace of the stages (read and parse the source, Phase 1, the check key, the entry read, decoding, linking), against `d1d89842` built side by side, and the contained costs are removed. The candidates, in the order they will be tried:

1. *Parsing a library file whose check and unit entries are found.* A warm start parses every reached library file to extract its ABI for the keys of its importers. The ABI hash of a library file depends on its source alone when its imports' are known, so a library file's summary can be found by the compiler's identity and its path, with no parse.
2. *One read for a program's library units* instead of one per unit, keyed by the set of their code keys.
3. *Linking per unit*: symbol tables and relocations of small units.

What is done and what remains is recorded under "Implementation notes", with the figure per unit.

- *Rejected in advance:* merging files back to lower the count (it trades the principle for the measurement).

### D10. The corpus is converted by the compiler's own help

Each source is converted by a script (`scripts/` is not kept: it is a one-off, described here): the former library imports are removed, the file is checked, and each `E4001`, `E4006` or `E4014` whose help names a library import adds that import, until the file's outcome is what its header expects. Cases that expect an error are compared with their snapshot before and after, the import lines' count aside. The examples are converted the same way and read by hand.

- *Rejected:* a table from each former module's names to files applied to the identifiers a file writes (a local named `size` would import `/prism/compose/layout/size`).

### D11. Scenarios the main specs lose in place

`openspec validate --strict` refuses a MODIFIED block that drops a scenario of the main requirement. Sixteen scenarios of `packages-and-imports` state package behaviour inside requirements this change modifies and cannot be restated under their titles. They are deleted from the main specs by the implementation commit that deletes their fixtures (six specs; the list is in task 2.9), as the diagnostics catalog is edited in place. Where a title still fits, the scenario is kept with the rule of files.

## Implementation notes

What the implementation decided beyond the decisions above, group by group.

**Group 2 (the original rule).**

- *The revert left sixteen failing tests, not hundreds.* No fixture had been converted to package imports, so the corpus still wrote the path forms: after the revert, what failed was the cache's format version spelled as a literal in tests, the catalog check for `E4014`, four fixtures of a requirement the archive had removed, and one snapshot. The fixtures other changes added since (`smart-casts`, `uniform-words`) used path imports throughout.
- *One fixture came back from further away.* `package-resolution/unimported-sibling-files-ignored--broken-draft-is-never-read` had been deleted by `21e8b464`, a commit of `smart-casts` in the range where two implementers staged each other's hunks, so no revert restored it; it is restored from `8ac4fd58`.
- *Dotted imports are a syntax error, not `E1006`* (D3, revised while applying): `prism fmt` printed `import a.b.C` as `import a/b/C`, which the corpus test of the formatter refuses, and the resolver's error had no location.
- *A library test module writes `import /prism/compose/runtime`* where two cases wrote `import compose/runtime`, a relative path of two segments that only a library file could resolve and that the grammar no longer has.
- *Destructuring a struct whose members are hidden is `E4006`.* `val (total) = last()` read the fields of a struct the file could not see, the one use of a value's fields that never names a field through the checked road: it was accepted for a `package` type of another package and, before this change, for a private type an import's export reaches. Both are closed (`type-system/a-field-of-a-type-the-file-cannot-see--destructured`, `compilation-and-abi/a-reachable-private-type-keeps-its-members-hidden--destructured`).
- *An annotation naming a type the file may not use gives the error type*, as the review of `packages-and-imports` had it, so `E4007` at the annotation is not followed by an `E4006` for each use.
- *The store counts what a build reads.* `SourceStore::reads` and `directories_read` serve "Files that nothing imports are not read"; the listings stay per build.
- *The cache's format is version 8*, and the tests that spelled the version as a literal use the constant, as `packages-and-imports` had made them.
- *`overloads` landed on `main` during this group*, built on the import levels. Rebased on it, the scope keeps its overload sets over one import layer (`OWN_LEVEL`, `IMPORT_LEVEL`), the extension tables two layers, and what existed only because a declaration could reach a file at two levels is deleted (`same_declaration`, `same_extension`, `imported_elsewhere`), as that packet's design had listed for this one. `abi_overloads` finds an ABI's overloaded exports in one pass per ingested ABI, the ABI's index of names being gone. The packet of `overloads` is reconciled in place: its delta of `package-resolution` is removed, "Ambiguous Imported Names Rejected at Use" is the same block in both deltas, and a "Baseline update" in its `design.md` says what changed under it.

**Group 3 (the library's small files).**

- *The library is 68 files and 2,608 lines*, 38 lines a file on average. The largest are `compose/ui/layout_modifier` (188 lines: the steps of the layout modifiers, one concept that one function dispatches), `compose/runtime/snapshot_state_list` (144), `compose/layout/row_column` (143), `composer` (142) and `compose/ui/modifier` (123); every other file is under 125. The files hold 166 import lines between them, siblings by their plain name (`import modifier`).
- *What the examples write.* The counter imports 10 library files, the todo screen 17 and its model, `examples/run/main.prism` 12, and the toolkit tour (`examples/demo/ui/ui.prism`, which shows every component) 39. The tour is the measure of D7's question.
- *A name called with an implicit receiver gets the import of its extension.* `layout(width, height) { ... }` inside a measure policy is an extension of `MeasureScope` found through the lambda's receiver; without its import the error was a bare `E4001`. `UnresolvedSymbol` carries the innermost receiver's type and the driver adds the files that extend it with that name (`import /prism/compose/ui/measure_scope`), as it does for a member written after a dot. Without it the conversion could not finish, and neither could a user.
- *A library file's names are bound through its own imports in the tests' checkers too* (`bundled_abis` of `members.rs`, the backend's `test_support`): they had given every library file every other one, which no longer says whether a library file imports what it uses.
- *The conversion used three scripts, and the name table D10 rejects for fixtures is what converted the rest.* Fixtures and examples were converted by the compiler's help, as D10 says, with a second pass for names found through a receiver. The edit versions of sessions (`main.prism.v2`) take the imports of their converted base file. The Prism sources inside Rust tests and the formatter's layout samples, which no command checks one by one, were converted from the table of the library's public names, calls only for the names that are also words; each test then said what was missing.
- *One blessed snapshot hid a failed conversion, and a real window found it.* The todo app's edit version uses `Color`, which its base file does not, so it took the base's imports without `color`; the session's reload then failed with `E4014` and the blessed snapshot recorded the failure. The headless run passed against that snapshot; the window run (`PRISM_WINDOW_TESTS=1`, once) waited for a frame that never came. Since then every changed snapshot is compared with its committed text, line numbers and library paths aside: of 63, six differ, each read (instances listed in another order, group keys of a library body, the definitions an import now reaches, a reload line naming `prism/core.prism`).
- *Tests of the library's ABI read a directory's files together* (`abis_of` of `library_tests.rs`): "the public declarations of `/prism/compose/runtime`" is the union of nine files, still 30 declarations.
- *`/prism/collections/list` appears in the help of `import /prism/collections`*, as the file of that directory it is. Importing a member file is allowed and changes nothing for a workspace file.

**After group 3: `overloads` was archived on `main`.**

- *Its requirements are in the main specs in the words of packages*, since `main` still had them: three requirements this change modifies gained text or a scenario ("Extensions Resolve Through the File and Its Imports", "Context Extensions Resolve Layer by Layer", "Ambiguous Imported Names Rejected at Use"), and "The First Level That Accepts a Call Wins" is new. The deltas now restate each with the rule of files and every scenario `overloads` added: a call's candidates are in two groups, the file's own and its imports'. The archived packet is left as `main` has it; the edits group 2 made to the packet while it was open are dropped with it.
- *One more scenario leaves the main specs in place* (D11): "A declaration reached at two levels is one candidate" could only be stated with default imports. What remains true of "a declaration that reaches the file twice counting once" is a file imported under two spellings (`import /a/lib` and `import lib`), which the resolver makes one import: the scenario "A file imported under two spellings is one candidate" pins it with a function and an extension.
- *Its later fixtures are converted like the rest*: nine imported a former library module; none depended on a package's files seeing each other.

**Group 4 (the per-unit cost and timing).**

Three release builds side by side, run in turn so that what the machine does meanwhile reaches them all: `d1d89842` (before `packages-and-imports`, the library in 9 files), `main` at `04656d51` (packages, 23 files) and this branch (68 files). Fifteen rounds, each build run cold (`PRISM_CACHE=off`) and warm (its own filled cache) on each example, headless; medians, in milliseconds. The machine's load average was 1.8 when the runs ended (16 an hour earlier, when a first reading of three rounds gave the same order).

| | before | packages | files |
|---|---|---|---|
| library files reached: `run/main`, counter, todo | 3, 6, 7 | 7, 20, 20 | 11, 40, 49 |
| todo app, warm: to `main` / first frame after start | 5.01 / 5.17 | 5.72 / 5.92 | 5.15 / 5.34 |
| todo app, cold: to `main` / first frame after start | 40.87 / 41.01 | 42.65 / 42.86 | 42.50 / 42.71 |
| counter app, warm / cold, to `main` | 3.58 / 32.25 | 4.42 / 34.69 | 3.43 / 28.78 |
| `run/main.prism`, warm / cold, to `main` | 2.99 / 13.07 | 2.98 / 13.49 | 2.44 / 11.48 |

- *Before the fix, the split cost a millisecond warm.* With one unit entry read per file the todo app started in 6.06 ms warm, against 5.07 before the packages and 5.86 with them. A trace of that start's front end (52 files, 49 of the library): parsing the library files 0.80 ms (16 microseconds a file), their Phase 1 0.84 ms (13 a file for the ABIs, 0.07 ms for the member scope), the keys 0.21 ms (4 a file), **reading the 52 unit entries 1.30 ms (25 a file, 487 KB in all)**, decoding them 0.40 ms (8 a file). Opening, reading and closing a file of that size takes 10 microseconds on this machine: the reads were the one cost that grew with the number of units rather than with their code.
- *The library entry (candidate 2 of D9).* A program's library entry holds the bodies of the unit entries of the library files it reaches, keyed by their unit keys in check order (`EntryKind::Library`, `LibraryUnits` of `run.rs`). A start reads it in one read; one that finds none reads or compiles each unit and writes it, so the second start already has it. Its key is made of unit keys, so it is exactly as valid as they are, an edit of a workspace file never changes it, and two programs that reach the same library files share it. It costs the cache one copy of those units per distinct set of library files (0.45 MB for the todo app). With it the todo app's front end falls from 4.15 to 3.22 ms and its warm start to 5.15 ms: **49 library units instead of 7 cost 0.14 ms, 3 microseconds a unit**, and a program that uses fewer components than the monoliths held starts faster than before the split, warm and cold (the counter, `run/main`).
  - *Rejected:* a bundle of the whole program (a new 0.5 MB entry at every edit of a workspace file); one pack per compiler holding every library unit (a program of three library files would read and verify all 68).
- *What remains per library file at a warm start*, all of it in proportion to the file's code and none to the count: its parse (16 microseconds), its Phase 1 (13), its key (4), decoding its unit (8), and defining and linking it (about 30). The first two are constants of the compiler, 1.45 ms of the todo app's 5.15: candidate 1 of D9 would remove them with lazily parsed library nodes, the library's ABI hashes recorded once per compiler and each workspace file's ABI hash kept in its summary, so that a start that changes nothing never parses. It is not contained: it adds a second road through the driver, with a fallback to the first, for which every later stage that reads a node or an ABI must be checked. It is a follow-up in `ROADMAP.md`, beside the precompiled library, which removes it altogether. The 25 instance entries of the todo app are still read one by one (0.25 ms): they depend on the program, so a bundle of them would be rewritten at every edit.
- *Cold starts.* The todo app compiles the same library code in 49 units as it did in 7 and starts 1.6 ms later than before the packages (42.5 against 40.9 ms), as with the packages: the code generation of more, smaller units. The counter starts 3.5 ms sooner, since it no longer compiles `Checkbox`, `TextField` and the layouts it does not use.
- *A file's import list was quadratic.* The new shape `many-imports` grew x5.7 per x4 in resolution: each import of a file was compared with the ones before it. A set makes it linear (409 to 203 ms for a file of 4,096 import lines).
- *`compile_timing`.* The shapes of `packages-and-imports` left with its revert. Two shapes of several files go through the driver (`programs_of_many_files_compile_in_linear_time`): `many-imports`, one file with `n` import lines, and `small-files`, `n` files of three lines in a chain of directories of sixteen; each is held to x4.6 per x4 for its resolution, its check and its check with every verdict cached. Measured (release, `PRISM_ASSERT_TIMING=1`, the four benchmarks of the file running together): `many-imports` x3.94, x3.70 and x3.95 per x4 (4,096 imports resolve in 211 ms and check in 408 ms), `small-files` x4.09, x4.04 and x4.11 (4,096 files resolve in 203 ms and check in 327 ms: 78 microseconds a file, 48 of them the resolver's). `library_imports_cost_per_file` imports the four small files its sources use: 36.1, 36.0 and 32.5 microseconds a file at 256, 1,024 and 4,096 files, flat. A check with every verdict cached is no faster than one without a cache for files this small (84 against 80 ms at 1,024 files): reading a check entry costs what checking three lines does.
- *Checks* (the whole process, the same three builds in turn, fifteen rounds, load average 4.2): `prism check` of the todo app takes 19.6, 20.4 and 19.4 ms without a cache and 8.2, 9.0 and 9.3 ms with every verdict cached; of the whole `examples/` directory 31.4, 32.2 and 31.6 ms, and 12.0, 12.8 and 12.8 ms. A cached check reads one check entry per file, 49 of the library for the todo app where it read 7: the millisecond it lost is a follow-up (a library entry for summaries, as a start has for units).
- *The apps' benchmark, on the final tree* (after the rebase on `classes`; `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test app_frame_timing -- --ignored --nocapture`): 29 targets met, none missed, one undecided. Every scenario's median frame runs the instructions of its record within 0.33 % and makes the allocations of its record: the change moves no work into a frame. The todo app's first frame is ready 5.35 ms after the start warm (bound 20 ms) and 44.6 ms cold (40.5 the smallest of twenty; bound 50 ms, undecided through the runs' spread). The machine was busy then, load average 48 falling to 39, other processes using 47 % of the cores' time, which is why the side-by-side figures above, taken at a load of 1.8, are the ones to compare.
- *The benchmark's run.* `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` passed its four benchmarks in 378 s, the load average 4.4 when it started and 4.6 when it ended (three quarters of the cores idle).

**After group 5: `classes` was merged on `main`** (its packet is open and written for explicit imports; its fixtures use the path forms).

- *A class of another file reaches a checker through the one import layer.* The ingestion of an import's ABI names an exported class as a type and its constructor, and takes its members from its entry, where `main` did it once per level. The outline's entry for a class went with the outline, and its parser test with it.
- *A class reached through a signature is known for its contents alone.* `main` gave a reachable definition a visibility, which said whether the file could use the type's members; this change removed it with the packages, since the rule of files is that a type's members need the import of its file. A class a signature reaches is therefore recorded as one the file cannot see, and the import of its file then gives its members and constructors. Reading or writing a property, calling a member and constructing the class without that import are `E4014` with the import to add, as for a struct; holding the object and passing it on need nothing (type-system, "A class's members need its file's import"). `prism abi` prints a reachable class without a visibility word, as it prints reachable structs.
- *The names a receiver can have include the shared members.* `classes` looks a bare name up on the enclosing receivers only when some field, member or extension has that name, a set each checker fills as it ingests. The members of the built-in types are not ingested per file here (one scope is built per program), so the probe also asks that scope, by a set of its names: `size` in a workspace file's extension of `List<T>` reads the receiver's (fixture `calling-another-extension-on-the-implicit-receiver--members-of-built-in-types`).
- *Its sources are converted like the rest*: 22 files of 20 fixtures imported a former library module, and the generator of `class_programs.rs` one.

## Review (2026-11-15)

A fresh reviewer attacked the property the user asked for, that a file's dependencies are exactly its import lines, with small workspaces under `prism check`, `prism run` (`--explain-cache`, `--no-cache`, `--check-allocations`) and `prism run --watch` on real file events; then archived. What it found, each fixed in a commit of its own:

- **R1. The property holds.** Unimported files made unreadable (`chmod 000`) or syntactically broken, with decoys named `app/core.prism`, `prism/core.prism`, `app/model/` beside `app/model.prism` and a directory of 50 broken files, broke no check, run or uncached run, and `--explain-cache` listed only the imported files. Every route a hidden dependency could take was refused or named: an extension (`E4006`), an operator (`E4002`) and the cursor protocol of a `for` loop (`E4002`) declared in an unimported sibling; a class's property read, member call, property write and construction through a value of an imported signature (`E4014`, each with `add 'import /lib/todo'`); a field, a variant, a `?.` and a destructuring of a type named only in an imported file's signature (`E4014`). `@Composable` needs no import, since the composer's operations are runtime calls and not a library file; `remember` does (`E4001` naming `/prism/compose/runtime/remember`). Templates, `==`, `for` over a range and null tests need none. The only implicit inputs are the two member files, which the specs state ("Member Files", "Only Imported Files Are Read") and `AGENTS.md` now states in invariant 2. `==` on a type reached only through a signature is accepted: it reads no member by name, and an `equals` operator or drop hook added to the type's file reaches the importer through the reaching file's ABI hash (checked: both files rechecked, the run prints `true` and drops). Compilation avoidance held over a chain (a body edit rechecks its file, a signature edit its direct importer, a layout reached through a signature its importer's importer), and files created broken, given a clashing name, renamed and deleted beside the program rechecked nothing, under `prism check`, `prism run` and a watch session, where a file starting to be imported, edited, broken, fixed and dropped reloaded exactly then. `E4014` for members of a class reached through a signature is the right rule: Kotlin needs no import there, but the class's file would be a dependency the file's text does not name; its message names the exact import, root-anchored.
- **R2. The library entry grew with every set of library files a program ever reached** (fixed). Keyed by the set of its unit keys, it was written again whenever a program gained or lost a library import: a program growing one import at a time wrote 17 entries of 4.5 MB in 20 edits, 87% of its cache, a growth quadratic in the program's imports. The library entry is now one slot per program, named by its workspace root and entry files and checked against the unit keys it holds, rewritten in place (`a_program_keeps_one_library_entry`, which also truncates it). The same mechanism now serves `prism check`, which read its 49 library check entries one by one, the millisecond D9 left: a check reads them with one read (`a_check_reads_its_library_files_check_entries_together`). The cache format is version 10. Compile-time cost: none; one entry read in place of one per library file. Concurrent writers rename complete entries into place, and a reader that finds another program's set takes it as a miss.
- **R3. Per-file costs of resolution and reports** (fixed). A sample of a 20,000-file check: every import resolved the workspace root's real path again, and took its target's status four times; every line of a report asked the system for the current directory (about 9 µs on macOS, a fifth of a cached check of 3,000 files). The root's real path is now resolved once per resolution, the target stated once, and the current directory read once per process: 3,000 files in a chain resolve in 101 ms instead of 122, and their cached check takes 0.16 s instead of 0.21. What is left per file (opening its source and its entry, two real paths for the boundary check) is in `ROADMAP.md`.
- **R4. Documents.** The `packages-and-imports` sections of eight `rationale.md` files described the reverted rules as current; each now says what was reversed and what stands, beside this change's decisions. Two requirements still named `kotlin/Primitives.prism` (`Any`'s members), and nine requirement texts were over the validator's 500 characters; both are corrected.
- **R5. The conversion lost nothing.** Of the 1,082 error fixtures that existed before `packages-and-imports` (at `21e8b464`, the parent of its first commit), none changed its codes or, line numbers and library paths aside, its messages. The 175 added since were read for name errors: the 21 that carry a library import's help are all cases of import scenarios. No snapshot of a case expected to pass holds an error. No scenario title of the main specs at `d1d89842` is gone; the 17 deleted in place (D11) and the 46 of the removed requirements are all package behaviour. (`d1d89842` already held two commits of `packages-and-imports` staged with `smart-casts`, `0a1491ec` among them; its main specs are those before the packages, its fixtures are not, so the fixture audit used `21e8b464`.)
- **R6. Small files.** The list reads as Compose's sources. The three files that are least one concept are `compose/ui/layout_modifier` (the measurement of `padding`, the sizes and `offset`, which a Compose developer looks for in their own files), `compose/ui/modifier` (`ModifierElement` lists every modifier's element, and a text field's frame) and `compose/ui/node` (every node kind and runtime setter); all three follow from the closed `ModifierElement` (`ROADMAP.md`). The 200-line test cannot be dodged silently: `MODULES` is compared with the library directory, the limit is asserted to be 200, and `prism fmt --check` keeps code within 100 columns (only a long comment line could pack more). Import lines in `examples/`: six files have none, four have 2, one 3, one 4, the counter 10, `run/main` 12, the todo screen 18 and the tour 39 (296 lines, the one example far from small).

**Costs** (release builds, interleaved, fifteen rounds, medians in ms; `d1d89842` is the 9-file library; load average 19 to 22 from other agents' builds, the cores 77 to 85% idle):

| | before (`d1d89842`) | as merged | after the review |
|---|---|---|---|
| todo app, warm / cold, to `main` | 5.18 / 42.0 | 5.28 / 44.3 | 5.38 / 44.5 |
| counter app, warm / cold, to `main` | 3.70 / 33.0 | 3.54 / 30.1 | 3.63 / 30.1 |
| `prism check` of the todo app, cached / uncached (whole process) | 8.54 / 20.1 | 9.63 / 20.6 | 8.84 / 20.2 |

Warm starts differ by less than their spread (0.1 to 0.3 ms between rounds). Per unit, at a warm start: a workspace file of a chain costs 62 µs (72 files against 8; its resolution about 34 µs of it), and a library file 70 µs with its code (45 library units against 4). The library's parse and Phase 1 at every start (16 and 13 µs a file) stay: skipping them soundly needs the library's exported types, definitions and ABIs stored, since a workspace file's Phase 1 binds its signatures from them and every start hashes instances' definitions, and nothing serializes them; the precompiled library removes them (`ROADMAP.md`). `compile_timing` (`PRISM_ASSERT_TIMING=1`, release): `programs_of_many_files_compile_in_linear_time` passes (resolution x4.16 for `many-imports` and x4.18 for `small-files`, checks x4.10 to x4.16 per x4), and so do `library_imports_cost_per_file` and `instances_are_collected_in_linear_time`; `every_stage_compiles_in_linear_time` missed in two runs, each on a different set of stages this change does not touch (`class-members` mir, `object-descriptors` lower and clif, `arguments-clone` parse in the second), while another agent's `compile_timing` ran on the machine.

## Risks / Trade-offs

- [Import lists are long in UI files] → D7; the guide shows a screen's imports, and the help of an unresolved name gives the line to add.
- [More units make a start slower until the per-unit cost falls] → D9 measures it against `d1d89842` and fixes what is contained; the rest is the precompiled library of `ROADMAP.md`.
- [`classes` and `overloads` land fixtures while this is applied] → rebase after each group; their fixtures use the original imports, so only the library paths need the conversion script.
- [`E4014` asks for imports that feel redundant] (`MaterialTheme.colorScheme.primary` needs the file of `ColorScheme`) → it is the rule that keeps a file's dependencies in its text; its help names the import.
- [A converted fixture keeps passing for another reason] → cases that expect errors are compared with their snapshots, and every executable case still runs.

## Migration Plan

One commit per task group, each green: the semantics on the nine-file library; the library's split and the conversion of every source; the per-unit cost and timing; documents. Reverting a group reverts one commit.

Entry for `docs/decision-log.md`, for the orchestrator: none beyond D-013, which this implements. Worth a line there: `/prism/core` stays the import of `println` (D5), since it is what users write most.

## Open Questions

- Whether long import lists want the grouped form of D7: for the user, once the examples are read.
