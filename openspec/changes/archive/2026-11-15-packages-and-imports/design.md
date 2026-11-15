# Design: packages-and-imports

## Context

See `proposal.md` for the motivation. What the code does today:

- **A file is a module.** Its module path is its root-relative path without extension (`a/lib`), which is its identity everywhere: symbols (`a/lib::helper`), nominal types (`NominalId { module, name }`), ABI records, group keys, slots. `package a` only places the file: the root is found by matching the path to it (`discover_root_with`, `E1001`), and `package` visibility compares packages.
- **Imports name files.** `ImportDecl { is_root, path }` is a root-anchored (`/a/b`) or sibling (`b`) file. `DependencyGraph::build` follows them from the entry file, parsing every file it reaches (`SourceStore::read`); `resolve_library_import` sends `/prism/...` to the embedded library. A file never imported is never read.
- **A checker sees whole files.** `typecheck_file` ingests the ABI of every direct import (`TypeChecker::ingest_file_abi`): all its symbols in one import layer below the file's own (`ScopeStack::imports`), two imports giving a name being `E4012` at use. The member module `/prism/core` is an input of every workspace file (`SourceNode::member_imports`, `MemberScope`).
- **A check key covers whole files.** `file_check_key` hashes the module path, the source, and the ABI hashes of the direct imports and of the member module.
- **Members need the type's module.** Reading a field of a value whose type's file is not a direct import is `E4014` (`reject_unimported_members`); the definition is in the reaching file's ABI (`AbiTypeDefinition`), but serves layout alone.
- **The library** is nine files under `library/prism/`, packages `prism` and `prism.compose`, listed in `prism_library::MODULES`. The four toolkit files share plumbing (`NodeId`, `Node`, the `prism_ui_*` externals, `Modifier.append`) through `package` visibility. The intrinsic catalog, the member module list and `COMPOSE_RUNTIME_MODULE` name modules by path, and two places decide "is a library file" by the prefix `prism/`.

Baselines assumed: `kotlin-spellings` and `kotlin-format` are landing while this is written; D-009 (generics compiled once) will later delete instance planning, which this design neither extends nor depends on. The first task reconciles.

## Reconciliation (2026-11-14, before applying)

What landed between the proposal and the apply, and what it changes here:

- **Main specs.** Each of the 37 MODIFIED blocks of the eleven delta specs was compared, requirement by requirement, with the current main text (a script printing the difference of each pair): every difference is one this change intends, every scenario of every main requirement is kept, no ADDED requirement exists in main yet, and the REMOVED one still does. `kotlin-spellings`, `kotlin-format`, `pool-allocator` and `object-headers` (applied, under review) did not touch a requirement this change modifies. `openspec validate packages-and-imports --strict` is clean.
- **The type checker was split.** `checker.rs` now holds the checker's state only; where the tasks say `checker.rs`, the code is in `checker/imports.rs` (`ingest_file_abi`, `ingest_extension`), `checker/names.rs` (`check_visibility`, `bind_type_name`, `check_annotation_names`, `is_unimported`, `unimported_type_named`, `reject_unimported_members`), `checker/declarations.rs` (Pass 1), `checker/extensions.rs` (the extension tables and `find_extension`) and `checker/structs.rs` (`FieldVisibilities`). `smart-casts` is applied at the same time in the expression and statement modules; this change edits `imports.rs`, `names.rs` and `declarations.rs` freely and everything else of the crate with small hunks.
- **`kotlin-spellings`.** Dumps, `prism abi` and the intrinsic catalog print `Boolean` and `@Composable`; the library's sources still write `Bool` and `compose fun`, and the moved files keep their text (the codemod of `old-surface-removal` respells them). `internal` is read where `const` is, as a contextual word. `++` and `--` are checked as compound assignments, so their implied names (D6) are `plus` and `minus` besides `inc` and `dec`.
- **`kotlin-format`.** Imports are sorted as one ASCII-ordered block, which is the order the delta of `formatting` states for the new forms (`/` before letters, `*` before a name).
- **`numeric-tower`** is not applied, and the library's sources have not changed since the proposal (the last commit under `library/` precedes it), so D13's table stands as written; task 5.1 checks it mechanically (every non-private name of each former module is declared by one of the files that took it over).
- **Codes.** `E1009` and `E1010` are free. `E4039` to `E4041` are taken by other packets, which does not matter here.
- **Start-up baseline.** `pool-allocator` brought the cold start to `main` from 49 ms to 38 ms, so task 7.2 measures "before" at the commit before group 5 instead of assuming a figure.

Two points the design left open are decided here, before any code:

- **Bare variant names (D20, new).** Today a file sees the variants of an imported enum by their bare names (`Red` for `Color.Red`). The outline lists names of declarations, not of variants, and D2 already says a variant is written `Shape.Rect` until nested names can be imported. So: a bare variant name is in scope in the file that declares its enum and in a file that imports that file by a root-anchored or sibling import (which is ingested whole, as today); an enum reached through the package, a package import, a star import or a default import is named, and its variants are written `Color.Red`, as in Kotlin. A `when` over a value of the enum still accepts bare variant names in its patterns, since those resolve through the subject's type. *Cost:* none. *Rejected:* listing variants in the outline as names (a variant named like a function of another file of the package would be `E1009`, although two enums may share a variant name today); defining the bare names whenever the enum happens to be ingested (whether `Red` resolves would depend on `Color` being written somewhere else in the file).
- **A declaration's origin (D14).** The checker tells the workspace from the library by a flag on each `FileAbi` (`in_library`, set by `extract_with_origin`, not hashed: a module path already determines it), and compares it with its own file's origin for `internal`.

## Goals / Non-Goals

**Goals:** Kotlin's packages, imports, default imports and resolution order; the library under Kotlin's and Compose's names; dependencies and cache keys by mentioned name, in a form a Rust package's binding record can fill; every step linear in what it reads; no existing fixture source edited except those whose outcome was the old rule.

**Non-Goals:** the default visibility and the written-type rule (`public-by-default`); removing `package` visibility or the old import forms (`old-surface-removal`); importing nested names; overload resolution across levels (packet 6); per-declaration ABI hashes; building or reading Rust packages.

## Decisions

### D1. A package is a directory of files; a declaration is still identified by its file

The files of `a.b` are the `.prism` files directly in `<root>/a/b/`. Every one of them must declare `package a.b` (`E1003`, as `prism check <dir>` already requires), since they now form one namespace. Root discovery does not change.

A declaration keeps the identity it has: its file's module path and its name. The package is how a name is *found*; it is not what the declaration *is*. So no symbol, dump, ABI record, type identity, group key or slot changes, and a private name may repeat in two files of a package.

- *Compile time:* none.
- *Rejected:* identity by package (`a.b::helper`). Private names of two files would collide, so the file would return for them; every symbol of every dump would change (hundreds of snapshots) for something no program can observe; and a code unit is a file, so the linker wants the file anyway. Kotlin on the JVM does the same (`TextKt.shout`).

### D2. Three import forms are added; the two old ones stay, told apart by their shape

`ImportDecl` becomes a kind and a path: `Package { name alias }` for `import a.b.C` and `import a.b.C as D`, `Star` for `import a.b.*`, `Root` for `import /a/b`, `Sibling` for `import b`.

- A path with dots and two or more segments is a package import: the last segment is the name and the others the package. A nested name cannot be imported yet (an enum variant is written `Shape.Rect`), so the split needs no lookup.
- One segment with no slash is a sibling import until `old-surface-removal`. Today `import doo.util` is `E1006` ("a sibling import has more than one segment"); it is now a package import.
- Mixed separators (`import /a.b`), which the parser accepts today by accident, are `E2001`. No fixture writes one.
- `as` is a word of the import grammar only.
- A declaration of the root package cannot be named by a package import (it has no package segment); files of the root package see each other, and other packages reach them with `import /name` until the removal, as Kotlin offers nothing for it either.

An import that names nothing is an error whether used or not, as in Kotlin: `UnresolvedImport` (`E1010`), reported by the resolver with what is missing (the package, the name, or that the name is private to its file). The old forms keep `E1002` and `E1006`.

- *Compile time:* one index lookup per import.
- *Rejected:* reading `import doo` as Kotlin's import of a root-package name (it would silently change every sibling import of the corpus); resolving `a.b.C` by trying each prefix as a directory (file-system probes per import, and an ambiguity when a directory and a declaration share a name).

### D3. A name resolves through four levels

For a name no local scope declares, the candidates are looked up in this order, and the first level that has a candidate of the kind wanted (a type, a value or function, an extension of the receiver) wins:

1. the file's package imports of that name, aliases included;
2. the package: the file's own declarations, then the non-private declarations of its other files;
3. star imports, and root-anchored and sibling imports, which bring every non-private name of their file;
4. the default imports (D12).

Two candidates of one level from different files are `E4012` at the use, as today for two imports. The checker's import layer (`ScopeStack::imports`) becomes four layers, and the extension table keeps one candidate list per level for each receiver and name. Members of built-in types stay above everything (D13).

Visibility is checked where it is today, at the use (`E4007`): `private` never leaves its file, `package` is the package, `internal` the origin (D14), `public` everything.

Three points where this is a choice:

- **The old imports sit at level 3.** That is what keeps "a top-level declaration shadows an import" and "two imports giving a name are ambiguous" true for every existing fixture, and makes a sibling import redundant rather than wrong (the same declaration reached at levels 2 and 3 is one candidate).
- **A file's own declaration comes before its package's.** A private `helper` in one file and a `package` one in another are both accepted, and the file sees its own. Kotlin reports a conflict there. Prism accepts more, and nothing a Kotlin compiler accepts changes meaning.
- **Until overloads exist (packet 6), the first level that declares the name wins**; packet 6 turns that into "the first level with an applicable candidate", which is Kotlin's rule.

- *Compile time:* a hash lookup per level for each name the checker resolves; four small maps instead of one.
- *Rejected:* Kotlin's conflict error for a private name against a package one (a file would fail because another file gained a declaration, with nothing gained); putting the old imports at level 1 (existing fixtures that shadow an import would change meaning).

### D4. The outline pass

`prism_parser::outline(source) -> Outline` (a new `outline.rs`) reads a file's package declaration, its imports, and for each top-level declaration its name, kind (function, value, type, extension), the head name of an extension's receiver and context types, and its visibility. It works on the lexer's tokens:

- The header (package, imports) is parsed by the parser's own routines.
- A declaration's header is read up to its name by the parser's modifier, type-parameter and receiver-type routines; its body is skipped by matching brackets.
- An expression body, initializer or accessor list ends at the first token that is at nesting depth 0, begins a line, follows a token that can end an expression, and can begin a declaration. That is the rule by which the parser ends a statement at a newline, so a continuation line that starts with a word like `internal` used as a name is not mistaken for a declaration.

It also returns the file's **mentions**: the distinct identifiers of its tokens (template name parts included), plus the names its operators stand for (D6).

A file cannot be outlined when its top-level declarations cannot be delimited: brackets that do not balance, or text at depth 0 that begins no declaration. That is `E2001` for every program that references the package, as a file that does not compile fails a Kotlin module. A lexer error inside a body that leaves the brackets balanced is not an outline error; it is reported when the file is parsed.

For a file that is parsed anyway (a reached file), the outline's declarations come from its syntax tree and its mentions from the tokens the parser already has, so nothing is lexed twice. A corpus test holds the two paths together: for every source that parses, the outline lists exactly the parsed declarations.

- *Compile time:* one lexing pass over a file that is only outlined. Lexing runs at several times the parser's speed and builds no tree.
- *Rejected:* parsing every file of a referenced package (the cost of a package would be its bodies, which a program that uses one name from it never needs); a regular-expression scan (it cannot tell a declaration from the text of a string or a comment).

### D5. The package index, and where it is cached

A package's index maps each non-private name to its declarations (file, kind, receiver, visibility), merged from the outlines of the directory's files. Building it:

1. lists the directory once (`DirectoryListings`, which already serves the casing checks);
2. reads each `.prism` file through `SourceStore`, so a watch session's overlay and its kept content apply;
3. outlines each file, or takes the outline it already has for that content;
4. checks each file's package declaration (`E1003`) and the duplicates (D17).

It is cached at two places, both by content:

- **In the session.** `SourceStore` keeps each file's outline with its content, as it keeps syntax trees: a reload outlines only the files that changed.
- **In the build cache.** One entry per package directory (`EntryKind::Index`), keyed by the format version, the compiler's identity, and the name and BLAKE3 of each file in name order, holding the outlines. On a hit nothing is lexed for the index. A changed file misses the entry and the package is outlined again: the entry is one read instead of one per file, and reading a small entry costs about what lexing a small file does, so per-file entries would save nothing.

**The library's index** is built once per process from the embedded sources by the same pass (a `OnceLock` in `prism-library`'s caller, as the parsed library modules are today), so it cannot drift from the sources. Task 7.2 measures it against the 15 ms start target; if it costs more than 0.3 ms it becomes a generated table checked by `library_tests.rs`.

**The index of another kind of package.** The index is a map from names to *providers*: a provider says which unit declares the name and gives that unit's ABI hash. Today the only providers are Prism files and library files. A directory holding a `Cargo.toml` will provide the items of its binding record ([interop](../../../docs/design/interop.md) §5), each with its own hash, and `.kt` sources will be outlined like `.prism` ones. Nothing in D3, D6 or D8 assumes a provider is a `.prism` file.

- *Compile time:* per referenced package, one directory listing, one read and one hash per file, and one entry read (warm) or one lexing pass per file (cold).
- *Rejected:* an index file in the workspace (the zero-marker invariant: nothing is written there); keying the index by file sizes and times, as the executable's hash is recorded, to skip reading files that are only outlined (worth doing if the `package-files` shape shows reads dominating, and listed in `ROADMAP.md`; not needed for correctness, and it trusts metadata).

### D6. What a file depends on: the names it mentions

A file's **dependency set** is computed before it is checked, from its mentions and the indexes in its scope:

- for each mention, every declaration of that name at every level of D3 that the file may see is a candidate, and its file a dependency;
- the files of its root-anchored and sibling imports are dependencies whether or not a name is mentioned, which keeps today's behaviour for every existing program (an imported file is checked, compiled and watched).

The checker is then given exactly the candidates, by level, and nothing else of any file. Since it cannot see what it was not given, **the key that covers the candidates covers everything the check reads** (D8): a missed mention is a compile error ("unresolved"), never a stale result.

Mentions are syntactic, so they over-approximate: a local named `size` makes the file depend on the member file that declares `size`. That costs a dependency edge, not correctness, and library files are checked once per machine.

**Names that are not written.** An operator calls a function no identifier names. The outline adds, for each kind of token present in the file, the names its convention may call:

| Token | Names |
|---|---|
| `+` `-` `*` `/` `%` and their compound forms | `plus`, `minus`, `times`, `div`, `rem`, `unaryPlus`, `unaryMinus` |
| `==` `!=` | `equals` |
| `<` `<=` `>` `>=` | `compareTo` |
| `in` `!in` | `contains` |
| `[` | `get`, `set` |
| `(` | `invoke` |
| `for` | `iterator`, `hasNext`, `next` |
| a string template, `print`, `println` | `toString` |
| `++` `--` (from `kotlin-spellings`) | `inc`, `dec` |

A corpus test checks the table: the dependency set computed from mentions must contain the module of every declaration the typed tree of that file resolves to, for every fixture.

**What is compiled.** The graph starts at the entry file (every file of the directory for `prism check <dir>`) and follows dependency edges. A file is parsed, checked and compiled when it is reached; any other file of a referenced package is outlined and nothing more. This replaces "unimported siblings are ignored".

The graph has cycles as soon as two files of a package use each other; the existing SCC grouping and "Phase 1 for all, then Phase 2 per file against ABIs" already handle them.

- *Compile time:* per file, one hash lookup per distinct mention for each package in its scope: its own, one per star or path import, and the default packages that exist (three today). A file of 500 distinct identifiers with five star imports makes about 4,500 lookups, some tens of microseconds. The shapes `mentioned-names` and `star-imports` hold it to linear growth.
- *Rejected:* dependencies found while checking, on demand (the checker would drive file loading, and a file's inputs would be known only after checking it, which is what a cache key must avoid); only the winning level's candidates (the checker decides the winner per kind of name, so the driver would have to duplicate its rules); keeping imports as the only edges (packages have no imports between their files).

### D7. Phase 1 binds type names, and Phase 2 reads members, through the same scope

**Phase 1.** A type name in a signature is bound to the first level of D3 that has a *type* of that name, using the outlines' kinds; the type's header (kind, markers) comes from its file, which is a dependency because the name is mentioned. `extract_abis`' binder takes the file's scope instead of its direct imports. A file's ABI still depends on no body.

**Phase 2.** `typecheck_file` gives the checker, for each mention, the candidate symbols of each level from their files' ABIs (`TypeChecker::ingest_candidates`, in place of `ingest_file_abi` per import), and every type definition those ABIs record.

**Members need no import.** With packages, `first().price` in a file of the same package as `Order` would still be `E4014` ("import its module"), because nothing in that file mentions `Order`. Kotlin has no such rule, and here it has no fix a user could write inside the package. So `E4014` is retired:

- A field of a value is read and written from the definition that the ABI of the declaration giving the value already records for layout, when the type is visible to the file and under each field's own visibility. `AbiTypeDefinition` gains the type's declared visibility for that (in the hash); a definition of a type the file cannot see keeps serving layout alone (`E4006` for its fields, as today for a private type).
- *Naming* a type the file does not have in scope (an annotation, a construction, a variant) is what it is in Kotlin, an unresolved name: `E4001`, with help naming the import (D17). The compiler knows the type exists, so the help is exact.

This is sound for the cache because the definition is part of the ABI of the file whose declaration was mentioned: a changed field changes that file's ABI hash, which is in the key.

An extension is still found only through the levels, so having a type in scope does not bring the extensions declared beside it: `import androidx.compose.runtime.MutableState` does not give `state.value`, which needs `import androidx.compose.runtime.value` or the star import. That is Kotlin's rule for extensions, and it stops mattering for the library's types when `classes` (packet 8) and the library's rewrite (packets 15 and 16) make these functions members. Until then new fixtures star-import the packages whose types they use.

- *Compile time:* the binder's lookup per type name in a signature, as today; member access reads a definition already in memory.
- *Rejected:* keeping `E4014` with "mention the type to use its members" (un-Kotlin, and absurd inside one package); making the declaring file of every reachable type a dependency (the transitive closure of types, which reachable definitions exist to avoid).

### D8. Check keys are a list of resolved names

The key of a file's check entry hashes: the format version; the compiler's identity; the file's module path; its source; then, for each mention that has a candidate, in name order, the name and each candidate in level and path order, as (level, provider kind, declaring unit's path, that unit's ABI hash); then the files of its root-anchored and sibling imports in order, with their ABI hashes.

- A mention with no candidate contributes nothing, so adding a declaration somewhere changes the key of exactly the files that mention its name and have it in scope.
- The member module is no longer an input of every file: a file that mentions no member depends on no member file.
- The hash of a candidate is its *file's* ABI hash today. The entry has room for a narrower one: a Rust item's own hash, and later a per-declaration hash for Prism files if rechecks prove coarse (a line in `ROADMAP.md`).
- A file's code key stays its check key and the target identity. Instance keys do not change.

What rechecks, compared with today: editing a body, nothing else (unchanged); changing a signature, the files that mention any name of that file (today: its importers, usually the same set); adding a declaration, the files that mention the new name (today: every importer of the file).

- *Compile time:* hashing some dozens of short entries per file, in place of a few hashes today: microseconds.
- *Rejected:* keeping "direct imports' ABI hashes" with the dependency set as the imports (it misses a name that starts to resolve at a higher level: the key would not change and the old result would be reused).

### D9. `--explain-cache`

The lines keep their form. What changes is which files they name:

- one line per **reached** file, library files first, as `checked`, `compiled` or `reused`; a library file is shown by its path in the library (`kotlin/io/Console.prism`);
- **no line for a file that was only outlined**, since it was neither checked nor compiled, and none for an index entry;
- a program that mentions no library name lists no library file (today every program lists `prism/core.prism`).

- *Rejected:* a line per indexed package (every explained run of every test would change for information that only matters when an index is slow, which `--timings` shows as the `resolve` stage).

### D10. A watch session watches packages

The session watches, besides the program's files and the targets of unresolved imports, the directory of every package the program references and every `.prism` file in it:

- A change to a reached file reloads as today.
- A change to a file that is only outlined, or a file created or removed in a watched directory, outlines that file again. If its outline is unchanged nothing happens. Otherwise the dependency sets are computed again (lookups only), and the reload checks the files whose keys changed: those that mention a name that appeared, disappeared or moved. Often none.
- `E1009`, `E1003` and an outline's `E2001` are errors of the reload, which keeps the previous code, as for any error.

The session keeps outlines and directory listings in `SourceStore`; a rebuild lists again only the directories that had an event.

- *Cost per reload:* one outline per changed file, and one lookup per mention of each reached file (under a millisecond for a 50,000-line program).

### D11. Directory reads

A check lists the directory of each referenced package once, and reads each of its files once (to outline it, to validate its cached outline, or to parse it). It lists nothing else: not the workspace, not a package no reached file references. A package import of a package that has no directory costs one failed listing and is `E1010`.

Compared with today, a program reads the *other* files of its packages. For a package of `n` files of which the program reaches `k`, the extra cost is `n - k` reads and hashes (warm) or lexing passes (cold); the shape `package-files` measures it.

### D12. Default imports

Kotlin's eight default packages are in scope at level 4 in every file, of the workspace and of the library: `kotlin`, `kotlin.annotation`, `kotlin.collections`, `kotlin.comparisons`, `kotlin.io`, `kotlin.ranges`, `kotlin.sequences`, `kotlin.text`. The library has three of them today; the others contribute nothing until `stdlib-core`.

So `println`, `listOf` and the list helpers need no import, and since level 4 is the lowest, no name that resolved before changes meaning: a file's own `listOf` still wins. What changes is that some names that were unresolved now resolve (8 fixtures expect the old error).

"Library files import what they use" (`explicit-library` D1) is removed: a library file gets the defaults too.

### D13. The library's packages

**Layout.** `library/` is laid out as a workspace under the four reserved roots; a file's module path is its path. The rule for placing a declaration:

1. a name Kotlin or Compose has goes in the package they give it;
2. a Prism-only function whose receiver or result is a type of the library stays in the file of that type (`composition`, `recompose`, `dump`, `update`);
3. anything else Prism-only goes under `prism`.

Each current module becomes one file per package it spreads over, 23 files in 22 packages:

| Current module | New file (module path) | Package | Declarations |
|---|---|---|---|
| `/prism/core` | `kotlin/Primitives` | `kotlin` | `toString()` of `Int`, `Double`, `Bool`, `Char`; `Int.toDouble`, `Double.toInt`; `String.length` (a member file) |
| | `kotlin/io/Console` | `kotlin.io` | `print`, `println` |
| | `kotlin/collections/List` | `kotlin.collections` | the members of `List<T>`: `size`, `indices`, `isEmpty`, `isNotEmpty`, `contains`, `indexOf`, `add`, `insert`, `removeAt`, `removeLast`, `reverse`, `clear` (a member file) |
| | `prism/Equality` | `prism` | `structurallyEqual` |
| `/prism/collections` | `kotlin/collections/Collections` | `kotlin.collections` | `listOf`, `forEach`, `forEachIndexed`, `map`, `filter`, `any`, `all`, `none`, `count`, `indexOfFirst`, `fold`, `sumOf`, `joinToString` |
| `/prism/system` | `kotlin/system/Process` | `kotlin.system` | `exitProcess` |
| `/prism/composer` | `prism/compose/Composer` | `prism.compose` | `startComposition`, `setCompositionContent`, `recomposeComposition`, `disposeComposition`, `rootScope`, `dumpComposition`, `startGroup`, `startMovableGroup`, `startRestartGroup`, `startNodeGroup`, `endGroup`, `endRestartGroup`, `skipping`, `skipToGroupEnd`, `currentScope`, `invalidate`, `rememberInt`, `changedInt` |
| `/prism/compose/runtime` | `androidx/compose/runtime/Runtime` | `androidx.compose.runtime` | `Composition`, `composition`, `setContent`, `recompose`, `dump`; `currentComposer`, `remember`, `key`; `RecomposeScope`, `currentRecomposeScope`, `invalidate`; `State`, `MutableState`, `mutableStateOf`, both `value`s, `update`, `mutableStateListOf`, `keepForReaders`; `SideEffect` |
| | `androidx/compose/runtime/snapshots/SnapshotStateList` | `androidx.compose.runtime.snapshots` | `SnapshotStateList` and `size`, `isEmpty`, `get`, `set`, `indexOfFirst`, `count`, `toList`, `iterator`, `hasNext`, `next`, `add`, `removeAt`, `remove`, `clear` |
| `/prism/compose/ui` | `androidx/compose/ui/Modifier` | `androidx.compose.ui` | `Modifier` (struct and value), `ModifierElement`, `ModifierElements`, `Modifier.then`, `HandlerId`, `Alignment`, `Alignments`; internal: `append`, `element`, `textFieldFrame` |
| | `androidx/compose/ui/node/Nodes` | `androidx.compose.ui.node` | all internal: `NodeId`, `Node`, `LeafNode`, `LayoutNode`, `LeafLayoutNode`, the seven node kinds, the `prism_ui_*` externals the toolkit shares |
| | `androidx/compose/ui/graphics/Graphics` | `androidx.compose.ui.graphics` | `Color`, `Colors`, `Shape`, `RectangleShape` |
| | `androidx/compose/ui/unit/Units` | `androidx.compose.ui.unit` | `Dp`, `Dps`, `Int.dp`, `TextUnit`, `TextUnits`, `Int.sp`, `Constraints`, `ConstraintsCompanion` and their members (`fixed`, `fixedWidth`, `fixedHeight`, the `has...` and `isZero` properties, `constrainWidth`, `constrainHeight`, `constrain`, `offset`, `copy`) |
| | `androidx/compose/ui/text/TextStyle` | `androidx.compose.ui.text` | `TextStyle`, `TextStyles` |
| | `androidx/compose/ui/semantics/Role` | `androidx.compose.ui.semantics` | `Role`, `Roles` |
| | `androidx/compose/ui/layout/Layout` | `androidx.compose.ui.layout` | `Layout`, `Measurable`, `Placeable`, `MeasureScope`, `PlacementScope`, `MeasureResult`, `measure`, `MeasureScope.layout`, `place`, `placeRelative`, `Dp.roundToPx`, `Modifier.layout`; internal: `measureElement`, `ParentData`, `parentData`, `MeasuredChild` |
| | `prism/compose/ui/App` | `prism.compose.ui` | `runApp` |
| `/prism/compose/foundation` | `androidx/compose/foundation/Foundation` | `androidx.compose.foundation` | `Modifier.background`, `border`, `clickable` |
| | `androidx/compose/foundation/selection/Toggleable` | `androidx.compose.foundation.selection` | `Modifier.toggleable` |
| | `androidx/compose/foundation/shape/Shapes` | `androidx.compose.foundation.shape` | `RoundedCornerShape`, `CircleShape` |
| | `androidx/compose/foundation/text/BasicText` | `androidx.compose.foundation.text` | `BasicText`, `BasicTextField` |
| `/prism/compose/layout` | `androidx/compose/foundation/layout/Layout` | `androidx.compose.foundation.layout` | `Box`, `Column`, `Row`, `Spacer`, `BoxScope`, `ColumnScope`, `RowScope`, `Arrangement`, `Arrangements`, `spacedBy`, `Modifier.padding`, `width`, `height`, `size`, `defaultMinSize`, `fillMaxWidth`, `fillMaxHeight`, `fillMaxSize`, `offset`, both `weight`s, the three `align`s; internal: `measureBox` |
| `/prism/compose/material3` | `androidx/compose/material3/Material3` | `androidx.compose.material3` | `MaterialTheme`, `MaterialThemeValues`, `ColorScheme`, `Typography`, `ButtonDefaults`, `ButtonDefaultsValues`, `ButtonColors`, `buttonColors`, `Surface`, `Text`, `Button`, `Checkbox`, `TextField`; internal: `SurfaceBox` |

A companion value (`Color`, `Dp`, `Modifier`, `Alignment`, `Arrangement`, `Role`, `TextUnit`, `TextStyle`, `Constraints`, `MaterialTheme`, `ButtonDefaults`) is in the file of its struct, as it must be. Private helpers and private externals move with their users; an external two files need is declared privately in each, as `prism_compose_start_node_group` is today.

**Legacy module paths.** `prism-library` holds a table from each of the nine former module paths to the files of its rows above. `import /prism/<module>` is a root-anchored import of each of those files: it brings their public names at level 3 and reaches them. So every existing fixture and example keeps its imports. What a former module brought does not grow: `import /prism/compose/material3` still does not bring `Dp`.

**Member files.** `kotlin/Primitives` and `kotlin/collections/List` are the member files (`Library::member_files`): their extensions on built-in types are members, found by name in every file through the default packages, and placed above every extension by the checker as today (`MemberScope`, built from the member files a file's mentions reach).

**Reserved roots.** `kotlin`, `kotlinx`, `androidx` and `prism` (`RESERVED_ROOTS`): a workspace file declaring a package under one is `E1008`, and an import of a package under one resolves in the library alone, whatever directory the workspace holds.

**Paths in code.** The catalog's entries name their file (`kotlin/io/Console` for `print`), `COMPOSE_RUNTIME_MODULE` becomes `androidx/compose/runtime/Runtime`, and the two tests of the prefix `prism/` (`run.rs`, `library_index.rs`) ask the node's origin instead.

- *Compile time:* a program loads the library files its mentions reach instead of whole modules: a console program that calls `println` loads `kotlin/io/Console` (two declarations) and not the list members. A UI program loads more, smaller files: the toolkit is 14 files instead of 4, each a code unit cached per machine. Task 7.2 measures cold and warm starts of the example apps before and after. Reaching library code by name is also part of the cold-start work D-010 asks for ("compiling only the library code a program reaches"): after this change a program compiles the library files it mentions a name of, not the modules it imports.
- *Rejected:*
  - *Keeping the nine files where they are and exposing them under the new names through a table.* No snapshot would change now, but the alias would sit on the side that stays, the library would no longer be laid out like a workspace (its files could not declare their packages), and its index could not be built by the pass that builds every other.
  - *One file per declaration group, as Compose's sources are split.* More files for nothing a program can see; a later packet may split further without changing a name.
  - *`runApp` in `androidx.compose.ui.window`.* It is where `application` and `Window` will be (packet 16), but the name is not Compose's, and a name under `androidx` promises Compose's API.

### D14. `internal`

The toolkit's four files reach each other's plumbing through `package` visibility, which ends when they are in five packages. Kotlin's answer is `internal`, which `public-by-default` was going to add; the library needs it now, so it is added here, with exactly Kotlin's meaning once "module" is read as the workspace:

- on a top-level declaration or a struct field, wherever `public`, `package` and `private` are accepted; a contextual word elsewhere;
- visible in every file of the same origin: the workspace for a workspace file, the bundled library for a library file (`SourceOrigin`);
- exported like `public`: in the ABI and its hash, with written types (`E3001`), allowed on an `external fun` as `package` is.

`package` visibility keeps its meaning until `old-surface-removal`.

- *Compile time:* none.
- *Rejected:* making the plumbing `public` under a `prism` package (programs could start node groups and call the UI runtime's setters); a library-only reading of `package` as "the library" (a second meaning for one keyword, deleted with it).

### D15. Shown paths and messages

A library file is shown by its library path and `.prism` everywhere a file is shown (diagnostics, `--explain-cache`, runtime error locations, leak reports): `kotlin/collections/Collections.prism`. Messages that named a module to import name the import to write: `'exitProcess' is declared in 'kotlin.system': add 'import kotlin.system.exitProcess'`. The help is computed on the error path only, from the library's index and the indexes the run already built (`library_index.rs` generalized).

### D16. What `public-by-default` needs from this change, and gets

- **Visibility in the index.** An outline records each declaration's written visibility; flipping the default is one line where "no modifier" is read.
- **Duplicates.** `E1009` then applies to unmarked declarations. Two entry points in one package (`examples/apps/todo/main.prism` and `large.prism` both declare `main`) will clash unless `main` is exempt, as Kotlin exempts it; the outline already knows a `main`.
- **Names without a type.** The written-type rule records an exported declaration whose type is not written "as a name without a type, so it still shadows and clashes". The index lists names, never types, so such a declaration is in it from the start; the ABI entry kind and the error at the use are that packet's.
- **`internal`** exists.
- **Recheck granularity.** With every unmarked declaration in the ABI, a file's ABI hash changes more often. D8's key has a hash per name, so a per-declaration hash can replace the file's without changing the key's form.
- **Old forms.** `package` visibility and the path imports stay until `old-surface-removal`; that packet deletes level 3's path imports, the legacy table, the member-module wording that remains, and rewrites the scenarios read through "Scenarios Written Before the Library Moved".

### D17. Error codes

| Code | Change |
|---|---|
| `E1009` `ConflictingPackageDeclarations` | new: two files of a package declare one non-private function, value or type, or one extension of the same name, receiver type name and context. Found when the index is built, from outlines. |
| `E1010` `UnresolvedImport` | new: a package import or a star import names no package, or a name the package does not declare, or a private one. |
| `E1002` | also the legacy `import /prism/<module>` of a module the library never had; no longer "a library file that names a module outside the library" for package imports (`E1010`). |
| `E1003` | also a file of a referenced package's directory that declares another package, outside `prism check <dir>`. |
| `E1006` | a file importing itself; "a sibling import of more than one segment" no longer exists. |
| `E1008` | the four reserved roots. |
| `E2001` | malformed imports; a file that cannot be outlined. |
| `E4007` | also an `internal` declaration or field used from the other origin. |
| `E4012` | two candidates of one level; names files. |
| `E4014` | retired by this change; do not reuse. |

Receiver types are compared by their written head name, so two extensions on one type written through an alias in one of the files are not caught by `E1009`; they are ambiguous at the use (`E4012`), as two imported extensions are today. When overloads arrive (packet 6), two functions of one name stop being a conflict unless their signatures are equal, and the check moves to where signatures are known.

### D18. Timing shapes

Three shapes in `crates/prism-cli/tests/compile_timing.rs`, which gains programs of several files (a directory per program):

- `package-files`: a package of `n` files (256, 1,024, 4,096), each declaring four functions, and an entry file that calls one function of eight of them. Measures listing, reading, outlining and the index; the time must grow near-linearly in `n` and the checked files stay nine. Reported cold, and warm from the index entry.
- `mentioned-names`: an entry file that mentions `n` distinct names, declared four per file across a package and two star-imported packages. Measures the lookups, the candidate lists, the ingestion by level and the key.
- `star-imports`: a file with `n / 16` star imports of small packages and 256 mentions. Measures the cost per mention as the scope widens, which is linear in the number of star imports and must show no worse.

The existing `library_imports_cost_per_file` benchmark is kept with the default imports in place of the two library imports.

### D19. Order

Each group is one commit with `cargo test --workspace` green.

1. **Reconcile.**
2. **The outline pass and `internal`**: both additive; the corpus test of D4.
3. **Packages, imports and keys**: the import forms, the index, scopes, dependency sets, the checker's levels, the binder, keys by name, `E1009` and `E1010`. Resolution and keys change in one commit, because a key that does not record what a name resolved to is unsound from the moment names resolve through a package. The library is untouched: its nine files are files of the packages `prism` and `prism.compose` under the new rules, and the member module stays an input of every file for one more group.
4. **Members need no import**: the definition's visibility in the ABI, the checker, `E4014` retired.
5. **The library's packages**: the 23 files, the legacy table, default imports, member files by name, reserved roots, paths in code, `internal` plumbing; 49 snapshots blessed and read; Rust tests updated.
6. **Cache entry, `--explain-cache`, watch**: the index entry, the lines, watched directories.
7. **Timing.**
8. **Documents and final checks.**

Between 3 and 6 a watch session does not see a change to a file it only outlines; that is a gap in a feature that is new in 3, closed in 6.

## Implementation notes

What the implementation decided beyond the decisions above, group by group. Each is a departure from the letter of a decision or a choice it left open.

**Group 2 (the outline pass and `internal`).**

- *Outlines carry no mentions (D4).* The design put a file's mentions in its outline. Only a file that is checked needs them, and such a file is parsed, so `prism_parser::mentions_of` reads them from the tokens of a parse (`parse_source_with_outline`, one lexing pass) and an outline holds the package, the imports and the declarations alone. A package of a thousand files a program uses nine of then collects the names of nine files, and the cached index entry (D5) holds no list of identifiers. *Rejected:* computing them for every outlined file (one hash insertion per identifier of files that are never checked).
- *Where a declaration ends (D4).* The outline ends a declaration at a token at depth 0 that follows a token able to end an expression or a type and starts a declaration, on a new line or with a keyword no expression holds (`fun`, `val`, `var`, `struct`, `enum`, `public`, `private`), so `struct A {} struct B {}` on one line is two declarations as the parser reads it. A line that starts with a name, a literal or a statement keyword after such a token also ends it, and the next declaration reports the text as `E2001`: that is the "text at top level that begins no declaration" of the spec. An accessor line (`get() = ...`, `@Composable get()`) continues its property. The corpus test compares the two roads over 3,155 sources.
- *`internal` is a word of the language only where a modifier may stand*: at a declaration's start, and in a field list directly before `val`, `var` or another modifier, so `struct Flags(internal: Int)` still declares a field named `internal`.

**Group 3 (packages, imports and keys).**

- *A package import comes before the file's own declarations (D3).* Level 1 is consulted before the module scope and levels 2 to 4 after it, for values, types, constructors and extensions alike (`ScopeStack::lookup`, `extension_layer`). So `import lib.label` beside the file's own `fun label()` means the import, as D3 states and as Kotlin resolves an explicit import against the package.
- *What an ABI gives by name (D7).* `ingest_candidates` defines only the symbols declared under the names it is given, found through an index of the ABI's symbols by name built once per ABI (`FileAbi::symbols_named`). The *types* of the ABI (the definitions its exports reach, and its own exported structs and enums with their markers, hooks, field visibilities and defaults) are recorded once per file, whatever names are taken: a value of a type of that file can reach the checker through any of its functions. That part is linear in the ABI, as ingesting a direct import was.
- *Aliases (D2).* An aliased symbol is kept under its alias and keeps its declared name, which is what its declaration path is built from; an aliased extension records the declared name beside its table key (`Extension::alias_of`). An aliased operator function is no operator under its alias.
- *A reached file other than an entry is lexed twice on a cold run* (D5): once for its package's index, before any name resolves into it, and once when it is parsed. Its content is read once (`SourceStore` keeps it). Group 6's index entry removes the first pass on a warm run. *Rejected:* keeping the tokens of every outlined file until the graph is built (the memory of a whole package's tokens for the few files that are reached).
- *The corpus check of D6 runs the checker, not a comparison of paths.* `mentions_cover_what_files_use` checks every passing case and every example a second time with its root-anchored and sibling imports giving only the names each file mentions (`CheckOptions::narrow_path_imports`, a test-only switch), and requires it to pass. That is the situation a file reached through its package is in, on 1,829 real programs; emptying five rows of the table of implied names makes 15 of them fail. *Rejected:* walking each typed tree for the declaration paths it holds (a visitor over every expression kind to maintain, and it would not notice a declaration the checker needed but did not record in the tree).
- *The library keeps its nine files for this group* (D19), and they keep resolving each other by their path imports alone: applying the package level to `prism` and `prism.compose` for one commit would make every toolkit file a dependency of the runtime through shared names like `size`, and change snapshots that group 5 changes again. The library gets its scopes when it is laid out by package.
- *Two library cases changed their import line.* `import compose/runtime`, a relative path of two segments that only a library file could write, is `E2001` like every import that mixes separators (the delta of `syntax`, "Malformed imports rejected"); the two cases of `compose/grouped-code-in-a-body-with-explicit-groups-rejected` now write `import /prism/compose/runtime`. D2 had counted no fixture writing such an import. `package-resolution/unimported-sibling-files-ignored--broken-draft-is-never-read` is replaced by `a-sibling-that-cannot-be-outlined`, as the tasks say; no other existing case changed.
- *Variants (D20) are a requirement of the delta of `type-system`*, "Variants Are Named Through Their Enum", with its three cases.
- *`E1010` carries its import's line and column*, and `E1009` is located at the second of the two files.
- *Directory listings are per build.* Each build lists a directory once (`DirectoryListings::source_files`, which also serves the casing checks); a watch session's rebuild lists the referenced directories again, a `read_dir` each, instead of keeping listings and invalidating them by event (D10): a listing that is never stale cannot miss a file created between two events.
- *A file of a referenced directory that is a symbolic link is outlined without the boundary check* that reached files get (`E1005`): the check canonicalizes a path per file, and an outline brings no code into the program. A name that resolves into such a file reaches it, and the check applies.

**Group 4 (members need no import).**

- *A definition records its fields' visibilities too, and its origin (D7).* A field that is `private` to its struct's file must stay hidden when the struct is reached without being named, so `AbiTypeDefinition` records the declared visibility of the type and of each field. The ABI hash covers both (`hash_visibility_into`); the definition's own hash, which keys instances, covers neither. `in_library`, set by the driver from the file's origin, says which side an `internal` type is on; no hash covers it, the module path determining it.
- *A type the file cannot see hides its members wherever its definition comes from.* The scenario "A field of a type the file cannot see" has the `package` type declared by the very file whose function gives the value, where it is an exported symbol and not a reachable definition; until now the fields of such a struct were readable from another package through a value. Both roads now ask one question (`sees_type`): public, `internal` of the same origin, `package` of the same package. An annotation naming a type the file may not use is `E4007` and gives the error type, so the uses of the value report nothing more.
- *`standard-library/members-of-a-library-type-are-imported--received-from-a-module` is `E4006`, not accepted.* The tasks list it as passing, but `s.invalidate()` calls an extension, and D7 keeps extensions found through the levels only; the help names the import.
- *`prism abi` shows a workspace file as a check extracts it*: type names bound through the file's scope and the definitions its exports reach in other files, each with its visibility (`public struct shop/models::Order { val price: Int }`). A source of the library, and a file whose program does not resolve, are still shown alone.
- *The help of a known type that is not in scope* is computed by the checker from the type's identity: `import <package>.<Name>`, or `import /<file>` for a type of a file of the root package, which no package import names; none when the file may not use the type. A type the checker knows nothing of, which a package the run indexed declares, gets the same `E4001` and help from the driver (the first part of 5.4, needed by `diagnostics/a-name-of-an-indexed-workspace-package`).
- *The help that named a type's module for a missing operator function* (`unimported_module_help`) is unchanged: it still says which file to import by path when no declaration of that file was given to the checker.

**Group 5 (the library's packages).**

- *No scope of members is shared between files (D13).* `MemberScope` is deleted rather than "built from the member files a file's mentions reach". A file is given the declarations its mentions resolve to, the member files' among them, and the checker treats an extension of a member file on a built-in type as a member when it ingests it (`intrinsics::MEMBER_FILES`). So a file that mentions no member has no member file among its inputs, in its key or in its program, and nothing is built per program for the files that do.
- *What `import /prism/core` costs.* A root-anchored import reaches its files whether or not a name of theirs is mentioned (D6), and a former module is now up to seven files: a program that keeps `import /prism/core` loads `kotlin/Primitives`, `kotlin/io/Console`, `kotlin/collections/List` and `prism/Equality`, the same declarations as before in four code units. A program without the import loads the files it mentions a name of. `println` stands for `toString` among the mentions (D6), so a program that prints loads `kotlin/Primitives` beside `kotlin/io/Console`; `in` stands for `contains`, so a program with a `for` loop loads `kotlin/collections/List`.
- *The imports of the library's files were written by the compiler's help.* Each file was split out with the default imports only, then given a package import for each name the checker reported with the help of D15, until the library checked: 121 imports in 23 files, none of a name the file does not use, no star import.
- *Three declarations became `internal` beyond D13's table,* each because its users are now in another package: `Observer` (the record `State` and `SnapshotStateList` share; it was private to the runtime module) and the three fields of `SnapshotStateList` (read by `mutableStateListOf`, of `androidx.compose.runtime`), and `roleCode` (of `androidx.compose.foundation`, used by `selection`). The plumbing that was `package` is `internal`, as D14 says. No program sees any of them: `type-system/the-library-s-internal-declarations-are-hidden-from-programs`.
- *`import /prism/<path>` also names one library file by its own path* when `<path>` is no former module (`import /prism/compose/Composer`, and the test modules `prism/test` that library cases add): a root-anchored import under `prism` resolved in the library before, and D13's table alone would have made every library case's import `E1002`. The other reserved roots have no root-anchored form: `import /kotlin/io/Console` is a workspace path, which no workspace can hold (`E1008`).
- *Library cases follow the library's layout.* A case's `// library: <dir>` holds files by their library path (`<dir>/prism/test.prism`, `<dir>/kotlin/collections/List.prism`), so the two cases that replaced `/prism/core` to break an intrinsic's `operator` flag now replace `kotlin/collections/List`, and `mir/a-toolkit-composable-calls-its-node-function` imports `/prism/compose/ui` where it wrote the sibling import `ui`, which named a file that is gone.
- *A member still cannot be redeclared (`E4010`).* The scenario "A member wins over the file's own extension" had the program run and print `false`; `collections`, "List Members Take Precedence Over Extensions", which this change does not modify, rejects the extension with `E4010` since it could never be called. The scenario now states that, naming the member file.
- *`E1008` names the root that is reserved* (`the root package 'kotlin' names the bundled library`), and its help lists the four.
- *Help for an operator function of an indexed package.* The help of D15 is asked for the missing operator functions of `E4002` too, as it was for the library's; with workspace packages indexed, `operators/an-imported-operator-function--import-help` gains the line `'plus' is declared in 'geometry': add 'import geometry.plus'` under the line that names the type's file.
- *What changed in the snapshots.* Of the 51 that changed without their case changing, 26 differ by library paths alone. The others also show: the line of a location in a library file; the import to write in a help line; the group keys of `composition`'s content and of a toolkit composable's, which hash a declaration path; the order of the imported definitions of a typed tree, sorted by file; and, in `ui/reloaded-code-divides-by-zero`, `reload: applied kotlin/io/Console.prism, main.prism`, the reload being the first to mention `println`.
- *The backend's unit tests build their front end from the library's files* (`prism-codegen`'s `test_support`): each test file sees the listed library files its imports name or its package holds, with the definitions its signatures reach, as a build gives them.

**Group 6 (cache entry, `--explain-cache` and watch).**

- *The resolver knows no build cache (D5).* It asks an `OutlineCache`, a trait of two methods that the build cache implements, for the outlines of a directory's files by their names and contents; the cache hashes each content for the key (`CacheKeys::index_key`) and holds the outlines in the encoding of the generic records. An import's span is part of its outline, so `E1010` is located the same from an entry as from tokens.
- *An index entry is asked for only when an outline is missing.* A package whose every file the build has already parsed when it indexes it (a package of one file, an entry alone in its directory) reads and writes no entry; `prism check <directory>` writes one for a package whose second file is outlined before it is parsed. So a workspace of one-file packages has no index entry at all.
- *The cache format is version 7.*
- *What a watch session watches (D10).* `WatchSession::watched()` is the reached files, the files of the referenced packages that are only outlined, and the targets of unresolved imports; `watched_directories()` is the directories of the referenced workspace packages, where the watcher also reports a source file it was not told of, a file created there. A build that succeeded read every file it listed, so after one the session looks once for files created between its listing and the watcher's registration, as it does for saves.
- *A hidden file is no file of a package for the session either:* an editor's lock file (`.#main.prism`) created in a watched directory is neither read nor watched, as a package's index does not list it.
- *When `main` has returned, a change that touches no reached file runs it again only if a check key changed.* The session builds the graph again, which outlines the changed files alone, runs Phase 1 again (the session keeps no ABI) and compares each reached file's key with the running plan's (`same_program`): linear in the program's declarations rather than "lookups only". While `main` runs, the reload's own build finds that no unit changed, as it does for a saved file whose content is unchanged.
- *A file the program stops reaching is read again at the next build,* since it may stay outlined and watched: "A file imported again is read again" holds whether or not the session was told of its change. A file that stays outlined is not read again without an event.
- *`hot-reload/an-edit-to-a-file-outside-the-program-does-nothing`* had its edit create `notes.prism` declaring a second `main`, a name the entry mentions; it now declares `note`, as the scenario's WHEN says. Its outcome was the same either way, the declaration being private.
- *A running `main` keeps its body,* so the test of "A file created in a referenced package is seen" has `main` reach the name that moves through a function, whose new body the reload gives it.

**Group 7 (timing).**

Measured on 2026-11-15 on release builds, the machine at a load of 1 to 2. "Before" is the commit before group 5 (`d1d89842`), built from a clean export and run back to back with the working tree, so the two differ by the library's packages, the index entry and the watched packages alone.

*The three shapes* (`packages_resolve_in_linear_time`, held to x4.6 per x4 on average under `PRISM_ASSERT_TIMING=1`, which the whole of `compile_timing` passes). "Resolve" is the dependency graph of a new process: listing, reading, parsing the reached files, outlining the others, the indexes and the lookups; "warm" takes the outlines from the index entries.

| Shape | Size | Files | Reached | Resolve cold | Resolve warm | Whole check |
|---|---|---|---|---|---|---|
| `package-files` | 256 | 257 | 9 | 3.72 ms | 3.27 ms | 4.2 ms |
| | 1,024 | 1,025 | 9 | 15.65 ms | 14.32 ms | 15.5 ms |
| | 4,096 | 4,097 | 9 | 64.53 ms | 56.61 ms | 67.5 ms |
| | per x4 | | | x4.16 | x4.16 | x4.01 |
| `mentioned-names` | 256 | 65 | 65 | 1.88 ms | 1.85 ms | 5.6 ms |
| | 1,024 | 257 | 257 | 7.32 ms | 7.11 ms | 22.2 ms |
| | 4,096 | 1,025 | 1,025 | 30.64 ms | 29.39 ms | 93.9 ms |
| | per x4 | | | x4.04 | x3.99 | x4.10 |
| `star-imports` | 256 | 17 | 17 | 1.26 ms | 1.41 ms | 4.1 ms |
| | 1,024 | 65 | 65 | 4.16 ms | 4.82 ms | 11.8 ms |
| | 4,096 | 257 | 257 | 16.28 ms | 18.94 ms | 42.3 ms |
| | per x4 | | | x3.60 | x3.67 | x3.20 |

- `package-files`: a file that is only outlined costs about 15 µs cold and 14 µs warm. Reading and hashing a file costs nearly what reading and lexing it does, so the index entry saves an eighth: reads dominate, which is the case D5 names for an index memo by file metadata (`ROADMAP.md`).
- `star-imports`: with one small file per package the warm resolution is slower than the cold one, an entry read per package costing more than lexing sixteen lines. Asking for an entry only when the files to outline are large enough is a follow-up; the requirement says every package has its entry.
- `library_imports_cost_per_file`, now the default imports: 25.6, 25.6 and 25.9 µs per file at 256, 1,024 and 4,096 files (x1.01), a file being given the declarations of the five names it mentions from four library files; the members alone 8.7 µs.

*The library's index* (`library_index_cost`): 0.030 ms for the default packages, which every program references (4 files outlined), and 0.42 ms for all 22 packages (23 files). A UI program references most of them, so it pays about 0.4 ms per process, above the 0.3 ms of D5 and task 7.2.

*Start-up*, total to `main`, before then after:

| Program | Cold | Warm |
|---|---|---|
| `examples/run/main.prism`, `run_timing` (two rounds) | 11.96 and 12.41 ms, then 12.19 and 12.17 ms | 2.53 and 2.66 ms, then 2.83 and 2.81 ms |
| `examples/run/main.prism`, a new cache per cold run (15 runs, interleaved) | 29.98 ms, then 31.69 ms (+6%) | 2.50 ms, then 2.86 ms (+14%) |
| `examples/apps/counter/main.prism --headless` | 43.47 ms, then 51.33 ms (+18%) | 3.25 ms, then 4.82 ms (+48%) |
| `examples/apps/todo/main.prism --headless` | 56.73 ms, then 62.37 ms (+10%) | 4.54 ms, then 6.00 ms (+32%) |

The 15 ms target of `examples/run/main.prism` is met as before. A UI program starts 1.5 ms later warm and 6 to 8 ms later cold. The todo app loads 20 library files and code units where it loaded 7 (25 instances, as before); its warm front end is 3.39 ms against 2.26 ms, of which the new `resolve` line shows 2.25 ms. What grew: the library's index (0.4 ms, each referenced file lexed once more than its parse); thirteen more check entries and thirteen more unit entries read, or written on a cold run; and thirteen more Phase 1 extractions and check keys. The examples still import whole former modules, so they reach every file of each; with package imports the todo app would still mention a name of most of them.

*An uncached check* (`prism check --no-cache`, wall time of the process, 15 runs interleaved): the todo app 16.82 ms then 17.87 ms (+6%), the counter app 14.33 ms then 16.16 ms (+13%), `examples/run/main.prism` 9.50 ms then 9.80 ms, the whole `examples/` directory 27.78 ms then 28.34 ms.

*Reloads*: `reload_timing` (one body edit in 100 files) 33.56 ms then 34.88 ms from write to applied (front end 7.40 then 7.77 ms); `ui_reload_timing` (the counter app, two rounds) 27.82 and 26.47 ms then 29.22 and 28.38 ms from write to frame (+6%); `ui_run_timing` 0.185 ms per click before and after.

*Not tuned away, as task 7.2 asks; the options:*

- D5's: the library's index as a table generated when the compiler is built, checked against the sources by `library_tests.rs`. The resolved names of the library's files depend on the library alone and could be generated with it. Removes about 0.4 ms from a UI program's start.
- Keeping the tokens of a library file between its outline and its parse (the second lexing pass, about 0.3 ms of the above), and memoizing per process the nodes and ABIs of library files, which a watch session computes again at every reload.
- D13's: fewer, larger entries. A package is a directory, so Compose's 22 packages are at least 22 files; what can change is the unit that is cached, one check entry and one code entry for the library files a program reaches, keyed by their set, in place of one per file. That is the entry reads (and, cold, the entry writes and per-unit work) that 13 more files cost.
- Converting the examples to package imports (`old-surface-removal`), which reaches only the files whose names a program mentions.

## Risks / Trade-offs

- [The table of implied names misses a convention, and a call stops resolving] → the failure is a compile error, never a stale cache hit, and the corpus test of D6 compares mentions with resolved declarations over every fixture.
- [The outline disagrees with the parser on some file] → the corpus test of D4, and a reached file's outline is taken from its parse.
- [A scratch directory of unrelated programs becomes one package] → `tests/benchmarks/` holds 14 root-package programs: each now outlines the others (cheap) and would see their non-private names (they declare none). After `public-by-default` their `main`s need the exemption of D16.
- [A sibling file with a different `package` now fails programs that never used it] → that is the rule ("the directory must match"), and its error names the file; the 49 multi-file fixture directories were checked: none has such a file outside the cases that test it.
- [An existing fixture imports a file with an error and uses none of its names] → path imports stay edges (D6), so it is still reported.
- [More, smaller library files slow a cold UI start] → measured in 7.2; files can be merged within a package without changing a name.
- [`numeric-tower` edits the same library files] → the two must be applied one after the other; the second reconciles.
- [194 lines of 18 specs name former module paths] → the requirements whose behaviour changes are modified; the others are read through one stated rule until the codemod. The risk is a reader missing the rule; it is in `AGENTS.md` §3's line for `standard-library`.
- [Kotlin reports a conflict for a private name against a package one; Prism lets the file's own win] → nothing Kotlin accepts changes meaning; revisit with overloads.

## Migration Plan

D19 is the plan. Groups 2 to 4 leave every existing program's meaning unchanged except the three rules they implement; group 5 is the library's flag day and reverts as one commit. No fixture or example is converted to the new imports: `old-surface-removal` does that with the rest of the codemod.

Entries worth adding to `docs/decision-log.md`, for the orchestrator: members need no import and `E4014` is retired (it changes what users write); `internal` lands here, one packet early; a declaration's identity stays its file, not its package (hard to reverse once ahead-of-time symbols exist).

## Open Questions

- Whether `main` is exempt from `E1009` once it is public by default (D16): for `public-by-default` to decide.
- Whether the library's index should be a generated table (D5): decided by the measurement of task 7.2. Decided in the review (R6): it cost 0.43 ms for a UI program, and is now one index entry found by the compiler's identity.

## Review (2026-11-15)

A fresh reviewer attacked the list of the workflow follow-up with small workspaces run through `prism check --explain-cache`, `prism run` and `prism run --watch` on real file events, then measured the start of the example apps against the commit before the library moved (`d1d89842`) and archived. Five fixes and three speed-ups came out of it, each a commit of its own with its fixture or test; the rest held.

**R1. A package import against the file's own type was unsound (fixed).** A file that declares `import lib.Point` beside its own `struct Point` had its bodies checked with the imported type, a package import coming before the file's own declarations (D3), while Phase 1 bound the `Point` of its signatures to the file's own (`own_binder`). Another file calling its `make(): Point` read a `lib/text::Point` under the layout of the other: a program printing a `String` field of a value that holds an `Int` was accepted and ended in a segmentation fault. The binder now asks the scope first for a name one of the file's package imports brings, then the file's own types, then the other levels, which is the order of the checker's `lookup_type`. `compilation-and-abi` gains the scenario "A package import of a type comes before the file's own". *Cost:* a set of the file's imported names per ABI extraction.

**R2. Two names were missing from what a file mentions (fixed), and the rule was in no spec.** A call written with a trailing lambda alone (`twice { 21 }`) calls `invoke`, which only `(` implied: a file with no parenthesis was rejected with `E4004`. And the lexer gives `compose` a token of its own that the parser also reads as an identifier: the outline rejected a declaration named `compose` (`E2001` for its whole package, unless an index entry written from a parse was found first, so the outcome depended on the cache), and a file using the name did not mention it. Both were false rejections, never stale results (D6). `compilation-and-abi` gains the requirement "Mentioned Names Include the Names Conventions Call", which states D6's table, with three cases. Not fixed: `import kotlin.io.println as say` does not imply `toString`, so `say(v)` of a struct whose `toString` another file of the package declares is `E4026` unless the file has a template or writes the name.

**R3. An entry given under another case was compiled twice (fixed).** On a file system that ignores case, `prism run app/Main.prism` opens `main.prism`, which the package's index lists under its real name: the entry's own non-private names resolved into a second copy of itself, another unit with its own top-level values (a state written by one copy and read by the other). An entry is now known by the name its directory lists it under; the listing is the one the index reads. `package-resolution` gains "An entry given under another case".

**R4. A watch session did not await the package of an unresolved import (fixed).** After `import extra.bonus` failed with `E1010`, creating `extra/bonus.prism` left the session waiting until the entry was saved again, where the target of an unresolved path import is watched. `E1010` now carries the directory that is, or would be, the import's package: when it exists a source file created in it is a change, otherwise the first missing directory on the way is watched like a file. Events only: a build that still fails is not run again and again, which a look at the directory after each failed build would do for an import whose case is wrong. `hot-reload` gains "The package of an unresolved import is awaited".

**R5. `E1003` quoted an empty package name (fixed).** Since a directory is a package, a scratch file with no package declaration beside a program now fails it: the note says `declares no package` where it said `declares package ''`.

**R6. Start-up.** Measured on release builds, the three binaries in turn, the minimum of 60 warm runs and of 15 cold ones (a new cache each), total to `main`, in ms. The machine was loaded by other agents' test runs throughout (load averages 15 to 35, 70 to 85% idle between their bursts), which the minimum of interleaved runs resists; the implementer's figures are confirmed.

| Program | Before the library moved | As implemented | After the review |
|---|---|---|---|
| `examples/apps/todo/main.prism --headless`, warm | 4.64 | 6.20 | 5.48 |
| `examples/apps/counter/main.prism --headless`, warm | 3.30 | 4.94 | 4.08 |
| `examples/run/main.prism`, warm | 2.66 | 3.00 | 2.63 |
| todo, cold | 56.9 | 62.7 | 61.9 |
| counter, cold | 43.1 | 51.1 | 51.3 |
| `examples/run/main.prism`, cold | 30.9 | 33.3 | 33.0 |

The warm start of the todo app as implemented, by a temporary trace (the minimum of each span over 60 runs; 6.1 to 6.8 ms in all):

| Part | ms |
|---|---|
| Parsing the 20 library files it reaches | 1.02 |
| Outlining the files of the 22 library packages it references | 0.43 |
| Copying the library's syntax trees out of the process's parsed files | 0.16 |
| Looking up the mentions of the 23 files | 0.13 |
| Phase 1 of the 23 files | 0.61 |
| 23 check keys | 0.12 |
| Reading 71 entries (23 check, 23 unit, 25 instance): the files 1.00, their checksums and copies 0.39 | 1.39 |
| Decoding the code of 23 units and 25 instances | 0.36 |
| Planning the instances and their keys | 0.14 |
| Linking | 0.75 |
| Outside the stages (process start, the compiler's identity, the cache) | 0.5 |

Three things were contained, and are done:

- **The library's index is one entry of the compiler** (D5's open question, decided). The outlines of the library's 23 files are one index entry keyed by the compiler's identity alone, the library being part of the compiler, so no source is hashed to find it; every cache a build uses ends up holding it. *Rejected:* a table generated when the compiler is built (a build script that depends on the parser, and generated code for outlines, to save the 25 µs of one entry read; right once the library is precompiled with the compiler, when its ABIs and code come the same way); keying the entry by the files' contents like a package's (hashing 94 KB at every run).
- **A unit entry holds its file's summary**, and a program that starts reads it before the check entry: one read per unchanged file in place of two, for workspace files as for the library's. *Rejected:* one entry for the set of library units a program uses (19 reads fewer for the todo app, but half a megabyte per distinct set of library files, and deleted the day the library is precompiled, where this stays the right shape for an app of 500 files); one image per program (0.9 MB written at every run after an edit).
- **A graph's nodes share their syntax trees** with the store or the process's parsed library that keeps them, where each tree was copied in full: 20 library files at every run, and every file of the program at every rebuild of a watch session.

What is left of the difference (0.8 ms warm for both apps) is the work of 13 more files: their Phase 1, keys, entry reads and code units. It goes when the library is precompiled with the compiler (D-009), which is the `ROADMAP.md` line; so does the cold start, which is 13 more units compiled and 111 entries written before `main` runs. The trace of a cold start of the todo app (62.7 ms): Phase 2 of the 23 files 11.2 ms, their code 17.7 ms, 25 instances 1.8 ms, and **15.3 ms writing the 111 entries**, each a temporary file and a rename (138 µs). Writing them once `main` has started is the cheapest cold win there is, and is a `ROADMAP.md` line: it needs the writes joined on every way out of the process (`exitProcess`, a runtime error), which is more than a review should add.

**R7. The index of small packages (fixed), and of large ones (confirmed).** The implementer's two notes hold. With one small file per package a warm resolution was slower than a cold one (`star-imports` at 256 packages: 22.1 ms warm, 16.6 ms cold), an entry read costing more than lexing sixteen lines, and each such package cost an entry write. A package with fewer than 8 files to outline holding less than 8 KB is now outlined directly and has no entry (17.4 ms warm, 17.6 ms cold); `build-cache` states the rule. And reads dominate `package-files`: 4,096 files outlined take 65 ms warm against 73 ms cold, 14 µs a file to read and hash whatever the index holds, which only the memo by file metadata of `ROADMAP.md` removes.

**What was attacked and held.**

- *Compilation avoidance by mentioned name.* Through `--explain-cache` and a run after each edit: a declaration added, renamed and removed in a file the program only outlines (nothing re-checked); a declaration that shadows a star-imported name, then a default-imported one (`println`), added and removed (the files that mention it re-checked, the first verdict found again on removal); a declaration moved between two files of a package; a file renamed; a declaration made private, then `internal`; an extension added in one file for a type another file calls it on through a member call; every operator, the cursor protocol, a template, `print`, a setter, a compound assignment and `in` reaching a declaration of another file that then moves to a higher level; `equals` of a type the file never names (its definition carries it). Each re-checked exactly the files whose names moved and ran the right code.
- *Visibility of reached types (`sees_type`).* Fields of a public, `internal`, `package` and private type reached without being named, each field visibility, a type and a field hidden after a check, the library's `internal` fields through a public value, the root package.
- *The watch session, on real file events:* a file created declaring a mentioned name, one declaring none, an edit of an outlined file, a rename, a deletion, private to `internal` and back, `E1009` created and removed, a sibling that stops outlining, `E1003` in an imported package. Each reloaded or kept its code as specified.
- *Resolution:* every kind imported by name and under an alias (functions, values, types, extension functions and properties, operators), an alias hiding the declared name, two package imports of one name (`E4012`), a type parameter against an import of its name, packages that import each other, a name that is both a package and a declaration (`import a.b` beside `import a.b.C`), bare variants (D20).
- *Roots:* a directory that does not match its package (`E1001`), a stray or nested-root file in a referenced directory (`E1003`), a package or directory given in another case (`E1010`, `E1001`), a symbolic link to a directory or a file outside the root (outlined, `E1005` once reached), a dangling link and a file that is not UTF-8 (`E1000` for the package), a directory named `x.prism` (ignored).
- *The library's move:* the public declarations of each of the nine former modules, read from `d1d89842`, are exactly those of the files `LEGACY_MODULES` gives it (22, 13, 1, 18, 35, 57, 8, 25 and 13), none twice and none in two files of a package; a workspace directory under each reserved root is neither read nor checkable; an import of an `internal` library name is accepted and its use is `E4007`.
- *The outline against the parser,* on twenty shapes the corpus holds few of (continuation lines, accessors, one-line declarations, templates holding keywords, generic and function types): they agree.

**Decision-log candidates.** Of the implementer's three, two deserve an entry: *members need no import* (`E4014` retired), since it changes what users write and Kotlin has no such rule; and *a declaration's identity is its file, not its package* (D1), since symbols, slots and group keys are built from it and ahead-of-time builds will fix it in object files. *`internal` one packet early* does not: it is D-007's own keyword, landed where the library needed it. One more does: *dependencies are the names a file mentions* (D6, D8), the form every later provider of names (Rust packages, `.kt` sources) fills, and what makes a missed name a compile error instead of a stale result.
