# Design: kotlin-spellings

## Context

See `proposal.md` for why. What the code does today, read before writing this:

- **Composable.** `compose` is a keyword token (`TokenKind::Compose`) that is also an identifier wherever one is expected. The parser sets `FunctionDecl::is_compose` and `TypeKind::Function { is_compose }`; from there one boolean travels through the ABI (`ExportedSymbol::Function::is_compose`, `AbiType::Fn { compose }`), the type checker (`Type::Fn { is_compose }`, 59 uses in `checker.rs`), the typed tree, MIR, the compose transform and code generation. A lambda has no flag: `check_closure` takes it from the expected function type, and a lambda with no expected type is never composable. A getter is the function `ExtensionPropertyDecl::getter_function` builds, always with `is_compose: false`.
- **Annotations.** The lexer reads `@Name` as one token. The parser accepts them before a top-level declaration or a struct field only, rejects arguments, and stores `Annotation { name, span }`. Phase 1 rejects every annotation of a workspace file (`E3002`, `FileAbi::extract_with_origin`); the checker's `check_annotations` knows the library's six names and rejects everything else in a library module (`E4029`).
- **Boolean.** `Bool` is matched by name in three places (`TypeChecker::lower_type`, `is_primitive_name` and the type-parameter name list in `checker.rs`; `PrimKind::from_name` in `prism-abi`) and printed by two (`Display` of the typed tree's `Type`, `PrimKind::as_str`). `Float` is already an alias of `Double` there, printed `Double`.
- **`++` and `--`** are tokens the parser rejects everywhere (`no_increment_message`). Compound assignment (`check_compound_assignment`) has three paths: a place written directly (`TreeStatementKind::CompoundAssign`, the target evaluated once by MIR), an element written through `get` and `set` (`check_indexed_set`, indices bound to `index#N` locals), and a property written through its setter (`check_property_write`, the receiver bound to `receiver#N`).
- **Top-level values** are `val` only, initialized on first read into storage keyed by symbol, type and initializer hash (`hot-reload`); other files read them through the value table.
- **The formatter** prints the syntax tree and checks that its output parses to the same tree. `kotlin-format` is reworking it at the same time.

## Goals / Non-Goals

**Goals:** the Kotlin spellings of packet 1 accepted and meaning what Kotlin means; one internal form per meaning; no new compiler stage; no source of an existing fixture changed.

**Non-Goals:** removing any old spelling; `annotation class` declarations and checking an annotation's arguments or targets against one (packets 8 and 9); qualified annotation names and imports of `Composable` (packet 4); `inc` and `dec` operator functions on user types (packet 13); the written-type rule for constants (packet 5); `@Deprecated` and `@Suppress` doing anything; Kotlin's `@[A B]` annotation lists and annotations on type parameters, enum variants and lambda parameters.

## Decisions

### D1. `@Composable` and `compose` become the same flag in the parser

The parser recognizes the annotation named `Composable`, by its simple name, in the four places where it marks something, and sets the flag the modifier sets: `FunctionDecl::is_compose`, `TypeKind::Function::is_compose`, a new `Getter::is_compose`, and for a lambda the wrapper of D6. Every later stage reads only that flag, as today, so the checker, the ABI hash, the compose transform and the dumps see one thing whichever spelling was written. The syntax tree also keeps the annotation in the node's `annotations`, as written, for the formatter alone: a `Composable` annotation in the list means "the flag was spelled as an annotation", and the formatter then prints no `compose`. `has_annotation(.., "Composable")` is read by nothing else.

Both spellings on one node, `@Composable` twice, arguments, a use-site target, and `@Composable` where it marks nothing are `E2001`, as `compose struct` is today.

- *Recognized by simple name, with no import:* Phase 1 must know from a file's own text whether a function is composable. Resolving the annotation through imports would make a declaration's kind depend on another file's ABI. Packet 4 decides whether `import androidx.compose.runtime.Composable` is then required or only accepted; the name `Composable` stays reserved either way.
- *Rejected:* keeping `@Composable` as an ordinary annotation that the ABI extraction and the checker look up by name at each use (two sources of truth, and about 200 reads of `is_compose` to revisit); replacing the boolean by a spelling enum (the same 200 reads, for the formatter's benefit only); having the formatter rewrite one spelling into the other (a port's lines would change under `prism fmt`, and gate 1 counts lines).
- *Compile-time cost:* one string comparison per annotation.

### D2. The compiler prints Kotlin's spellings

A type is printed `Boolean` and `@Composable () -> Unit` by all three printers (`Display` of the typed tree's `Type`, of `AbiType`, and of the syntax tree's `Type` for function types), so diagnostics, typed-tree, MIR and layout dumps, instance names (`keep<Boolean>`) and ABI text agree. `E4008` and the parser's messages name `@Composable`. The dumps' own keywords for the flag (`compose fun`, `call compose`, `closure compose`, and `compose fun` in `prism abi`'s declarations) are the intermediate forms' notation, not surface syntax, and stay.

- *Why now:* a fixture is written once. The fixtures that stages 1 to 6 add have snapshots; printing `Bool` until the removal packet would mean blessing all of them again then.
- *Cost of the choice:* about 90 snapshot files of existing fixtures print a type and are blessed again (no `.prism` source changes), and seven scenarios of the main specs that quote printed text are modified by this change's deltas.
- *Rejected:* a second printer for diagnostics only (two names for one type in one compiler's output); printing the spelling the source wrote (the type checker's types do not know it, and should not).
- *Compile-time cost:* none.

### D3. `Boolean` is the name, `Bool` an alias

`Boolean` is added beside `Bool` wherever the name is matched, exactly as `Float` stands beside `Double`. Both lower to `Type::Bool` and `PrimKind::Bool`, so the ABI hash cannot differ. `Boolean` joins the reserved built-in names (a type parameter named `Boolean` is `E4010`). A library extension's receiver index keys on the printed name, so the bundled library's `Bool.` receivers and a `Boolean.` receiver meet under one key.

- *Compile-time cost:* none.

### D4. One token per annotation; arguments are kept, not parsed

The lexer reads an annotation as one token holding three things: an optional use-site target (`@file:Name`, Kotlin's nine targets, recognized only when `:` and a name follow the target without a space), the name, and, when `(` directly follows the name, the text up to the matching `)`. It finds the end by lexing the tokens in between with its own rules, so strings, templates and comments inside are skipped correctly, and it counts `(`, `[` and `{` with their closers. `Annotation` gains `target: Option<String>` and `arguments: Option<String>`.

"Directly follows" is Kotlin's rule and what makes `@Composable () -> Unit` an annotation before a function type rather than an annotation with an empty argument list.

- *Why not parsed:* the arguments of the ignored annotations are Kotlin expressions Prism cannot parse yet (`ExperimentalMaterial3Api::class`, `[A::class, B::class]`, `Configuration.UI_MODE_NIGHT_YES or ...`), naming declarations that do not exist. An expression grammar for them would grow with every later packet and still check nothing. When `annotation class` arrives, arguments of declared annotations will be parsed and checked against the declaration; the text kept here is replaced then.
- *Why in the lexer:* the parser is given tokens, not the source (`Parser::new(tokens)`, also by the formatter), so only the lexer can keep text verbatim. Comments inside the arguments stay inside the token's text and are not reported to the formatter separately.
- *Rejected:* parsing arguments as expressions now (above); storing only a span and letting the formatter slice the source (the tree could no longer be compared or printed without the source).
- *Compile-time cost:* linear in the argument text, lexed once.

### D5. Where an annotation may stand, and what the tree keeps

| Place | Tree |
|---|---|
| Start of the file, `@file:` only | `SourceFile::annotations` |
| Top-level declaration, struct field | as today |
| Parameter of a `fun` | `Param::annotations` |
| Type | `Type::annotations` (a field of every type node, empty for nearly all) |
| Expression, in prefix position | `Expr::annotations` (an optional boxed slice, `None` for nearly every expression) |
| Local `val`, `var` or destructuring | `Statement::annotations` |
| `get`, `set` | `Getter::annotations`, `Setter::annotations` |

An annotated expression binds as a prefix operator does (`@A a + b` annotates `a`), as in Kotlin. Its annotations are a field of the expression, not a node around it, and its span starts after them: the checker decides many things from what an expression is (a place read in place, a name, a closure), and a wrapper node that one of those tests forgot to look through would change what an annotated expression means (an annotated argument read as a temporary and moved). Annotations before any other statement are read as annotating its first expression, so an annotated assignment (`@A x = 1`) is `E2001`; it is rare enough to wait.

The parser also lists every annotation it takes, by name and span, in `SourceFile::annotation_uses`. An annotation's name means the same wherever it stands in a file, so the checker resolves that list (D8) instead of looking for annotations in each parameter, type, statement and expression; a rewound attempt at a type-argument list takes its entries back.

The parser keeps the rule of today for the names that have a fixed place: the library's six annotations take no argument and no target and stand only before a top-level declaration or a struct field (`E2001` otherwise), so nothing about them changes.

- *Rejected:* wrapper nodes (`TypeKind::Annotated`, `ExprKind::Annotated`, the latter written first and replaced): every match on a kind would have to look through them, and one that forgot would silently misjudge an annotated type or expression; a hook in each of the checker's entry points for expressions (places are inferred without passing through `infer_expr`, so an unknown annotation on one would go unreported).
- *Compile-time cost:* an empty vector per type node and per parameter, a null pointer per expression.

### D6. A lambda marked `@Composable`

`@Composable { ... }` parses as a closure whose `annotations` hold `Composable` (`Expr::is_composable_lambda`). The checker treats it as a closure that is composable by itself: with no expected type it is inferred in a composable context and typed `@Composable () -> R`; against a composable function type it is checked as an unmarked lambda; against a plain function type it is the mismatch a composable function value gives. A lambda without the annotation is composable by its expected type, as today.

- *Rejected:* a flag on `ExprKind::Closure` (every pattern on closures changes, for a rare form).
- *Compile-time cost:* none.

### D7. Composable getters

`@Composable get()` sets `Getter::is_compose`, which `getter_function` copies to the function it builds. Everything else follows from the getter already being an extension function: its body is checked in a composable context, a read is the call `call_extension` builds and reports `E4008` for, MIR and the compose transform see a composable call that returns a value. The ABI entry of an exported property gains `compose_getter`, hashed only when set so that other entries keep their hashes, and the importer gives the getter's symbol a composable function type.

Only a `val` property may have one: Compose rejects composable `var` properties, and a setter is never composable. There is no `compose get()`: a form added by this change has Kotlin's spelling only.

- *Compile-time cost:* none.

### D8. Which annotations exist

| Names | Where | Otherwise |
|---|---|---|
| `Composable` | D1's four places, any file | `E2001` (parser) |
| The library's six | library modules, declarations and fields | `E2001` elsewhere (parser), `E3002` in a workspace file (Phase 1), `E4029` when misused in the library |
| `OptIn`, `Stable`, `Immutable`, `Preview`, `Suppress`, `Deprecated`, and `Jvm` followed by a capitalized word | anywhere, any arguments, any target | never an error |
| Anything else | | `E4001`, `unresolved annotation '@Name'`, with help listing the names above |

The ignored set is a table in `prism-ast` (`is_ignored_annotation`), read by the ABI extraction (to skip them) and the checker (to accept them). They are in no ABI and no hash. Their targets and arguments are not checked: nothing declares them yet. The `Jvm` family is matched by prefix because it grows with Kotlin and none of it can mean anything without a JVM.

`E4001` is the code of a name that resolves to nothing, which is what an unknown annotation will be once annotations are declared and imported. Phase 1's `E3002` shrinks to the library's names; an unknown name in a library module moves from `E4029` to `E4001`, so that one rule covers every file.

- *Rejected:* a new code for unknown annotations (it is the unresolved-name error); accepting unknown annotations silently (a typo of `@Composable` would compile and draw nothing); checking names in a separate walk of the tree (a pass over every node for a rare construct).
- *Compile-time cost:* one table lookup per annotation, over the list of D5.

### D9. `const val`

`const` is a contextual modifier directly before a top-level `val`; `TopLevelVarDecl` gains `is_const`. The checker requires the declared or inferred type to be `Int`, `Double`, `Boolean`, `Char` or `String`, and walks the initializer once: literals, templates of constant parts, names of constants, and unary and binary operators on constants pass; anything else is `E4038` (`NotAConstant`) at the offending part. A name is a constant when it is a `const val` of the file or of an import, so the ABI entry of an exported value gains `is_const`, hashed only when set.

Nothing else is special: the initializer runs on first read, other files read the storage, and editing the initializer recompiles no dependent (it is in no ABI hash). The compiler does not evaluate the expression, so `const val X = 1 / 0` is a run-time error at the first read where Kotlin reports it at compile time.

An exported constant still writes its type (`E3001`); the rule that takes a literal's type arrives with the written-type rule of packet 5.

- *Rejected:* inlining constants into readers (Kotlin/JVM's behaviour, which surface.md §1 declines: an edit would recompile every reader); allowing calls of built-in members (`"a".length`) as Kotlin does (a table of pure members to maintain, for a form the samples never use); a constant evaluator (nothing needs the value at compile time yet).
- *Compile-time cost:* one walk of each constant's initializer.

### D10. `++` and `--` are expressions the checker lowers to compound assignments

The parser builds `ExprKind::Increment { target, decrement, prefix }` for a target that `=` accepts. A postfix operator must be on its operand's line, Kotlin's rule, which the parser's existing newline handling gives.

The checker never passes the node on:

- **Value discarded** (a statement, the tail of a block or lambda expected to give `Unit`, a branch of a discarded `if` or `when`): `check_compound_assignment` with the operator `+` or `-` and the *unit* as its value. All three paths of compound assignment, their single evaluation of the target and their errors apply unchanged, and `i++` is in the typed tree and MIR exactly what `i += 1` is.
- **Value used:** a block. Indices that are not names or literals are bound to locals first; then, for a postfix operator, `val old#N = target`, the compound assignment, and `old#N` as the value; for a prefix operator, the compound assignment and a read of the target. A postfix operator on a target written through a setter or a `set` operator writes `old#N` plus the unit instead of the compound assignment (`check_increment_from`, added by the review), so that the getter or `get` runs once, as in Kotlin. The target is therefore evaluated twice, so it must be a variable, a field path or an element of one; a computed target is `E4003`, the error `m()[i] += 1` through `set` already gives for the same reason.

The unit is `1` for an `Int` target and `1.0` for a `Double`. The checker only learns the target's type while checking the assignment, in a different place on each path, so the unit is a synthesized expression (the name `1#`, which no source can write, like `index#N`) that the two places inferring a right operand beside a known left type (`check_compound_assignment` and `infer_operator_binary`) turn into the literal of that type. For any other target type they report `E4002` and call no operator function: `v++` must never call `plus`.

- *`inc` and `dec`:* `x++` is `x = x.inc()` in Kotlin, and the operators spec has no such convention yet. It arrives with packet 13 beside `plusAssign`; until then `++` on a user type is `E4002`. For the two numeric types `x += 1` is the same thing.
- *Rejected:* a typed-tree and MIR node for increments (every pass over the typed tree, the borrow checker's write analysis, the validators and the dumps would learn a node that says nothing a compound assignment does not); lowering in the parser (the formatter must print `x++`, and the parser does not know `Int` from `Double`); making an increment a statement only (`Message(id++, ...)` and `nextId++` as an argument are in three of the six samples).
- *Compile-time cost:* that of a compound assignment, plus one or two locals when the value is used.

### D11. The formatter prints the new forms and nothing more

`prism-formatter` learns to print what the tree now holds: annotation targets and arguments, annotations on files, parameters, types, expressions, locals and accessors, `const`, increments, and no `compose` where a `Composable` annotation spelled the flag. Its meaning check compares the new fields like any others. Layout rules are `kotlin-format`'s; the one rule added here is surface.md §6.4's: a declaration's annotations on their own lines as today, every other annotation inline.

### D12. Invariant wording

`AGENTS.md` §2, invariant 6: "`compose fun` is a native modifier" becomes "composable functions are native, declared `@Composable fun` (`compose fun` until the old surface is removed)". `openspec/config.yaml`'s context line and the `system-invariants` requirement change the same way. The substance, composables known to the compiler with no plugin, stands. No other invariant names a form this packet touches.

## Measurements

`compile_timing` has a `kotlin-spellings` shape: per unit, a constant, a composable with two annotations with arguments, an annotated parameter, `Boolean` and a `@Composable` function type, and a function with seven increments (statements and values, on a local, a field and elements). Release build, the best of at least five runs, on a machine other agents were using (2026-11-14):

| Declarations | lex | parse | type | mir | borrow | compose | lower | clif (ms) |
|---|---|---|---|---|---|---|---|---|
| 256 | 0.5 | 1.1 | 4.0 | 2.4 | 8.4 | 1.2 | 10.7 | 53.7 |
| 1,024 | 2.2 | 4.7 | 18.6 | 11.2 | 35.6 | 5.2 | 44.6 | 217.8 |
| 4,096 | 9.3 | 22.2 | 90.0 | 53.6 | 152.4 | 25.3 | 192.3 | 888.8 |

Every stage grows x4.1 to x4.8 per x4, as the shapes beside it do (`struct-field-defaults`, `extension-properties`), and the benchmark's bound is x8. A third run, taken while another build was running, doubled every time of the largest size and failed the bound on `clif`; the whole suite was not run on an idle machine, which the reviewer should do.

## Decisions for the log

One line for the orchestrator, since it changes what users read: **the compiler prints Kotlin's spellings from this packet on** (D2). Everything else here is internal or already decided by D-005 and D-007.

## Risks / Trade-offs

- [Blessing 90 snapshots hides an unrelated change] → the blessed diff is checked mechanically: every changed line differs only by `Bool` → `Boolean`, `compose (`/`compose T.(` → `@Composable `, or the `E4008` wording.
- [Other agents' fixtures written while this lands print `Bool`] → the switch of the printers and the blessing are one commit; the report tells the orchestrator.
- [An ignored annotation with a typo is still an error, a typo inside its arguments is not] → accepted: the arguments name things Prism does not have.
- [`Type::annotations` on every type node costs memory] → 24 bytes per written type; the timing suite's parse shapes guard it.
- [The unit expression of D10 reaching a place that does not know it] → it resolves as the `Int` literal `1` anywhere else, so the worst case is today's `E4002` wording for a `Double`.
- [A lexer that lexes inside itself] → bounded by the argument's length, one level deep (an annotation inside an annotation's arguments is plain text to the outer one).

## Review (2026-11-14)

A fresh reviewer probed the change with about 200 small programs before archiving it. Fixed, each with its tests:

- **The lexer overflowed its stack on nested annotations.** D4's lexer read an annotation met inside an argument list by calling itself, so the risk noted above ("one level deep") did not hold: 100,000 annotations nested in one another's arguments aborted `prism check`. An annotation inside a list is now its name alone, and its own list is counted with the outer list's brackets: a loop, and the text copied once. *Rejected:* a depth limit like the parser's 256 (a second limit to document, for text that is never parsed).
- **An error inside an argument list was reported at the annotation.** A string or a comment left open inside a list is now reported where it is; a list left open is still reported at its `@`.
- **A postfix increment read its target twice** when it was written through a setter or a `set` operator (D10). It now writes the value it read plus the unit, so the getter or `get` runs once, as in Kotlin. A prefix operator still writes and then reads its target again for its value, which is what Kotlin's first compiler did; Kotlin's specification gives the value written. The two differ only for a setter that does not store what it is given, and the question returns with `inc` in packet 13.
- **A scenario of the `standard-library` delta was stale.** The MODIFIED block of "Annotation Rules in the Library" carried an older THEN for "A default content of a function driving a composition" (`E4029`); the main spec and the fixture say the declaration typechecks. The delta was corrected before the sync.

Confirmed and left as they are:

- The 89 blessed snapshots were compared mechanically: 223 changed lines, each differing only by `Bool` to `Boolean`, a `compose` type prefix to `@Composable`, or the wording of `E4008` and `E6003`.
- The whole `compile_timing` suite ran with `PRISM_ASSERT_TIMING=1`. Two shapes failed in the full run while another build loaded the machine (`field-visibility` and `kotlin-spellings`, every stage of their largest size about twice as slow) and passed when rerun alone: `kotlin-spellings` lexes in 0.6, 2.4 and 9.5 ms and grows at most x5.8 per x4 in any stage.
- Hot reload between the two spellings keeps remembered state; a file rewritten from `compose fun` to `@Composable fun` keeps its ABI hash, and its importers are reused from the cache. Editing a constant's initializer rechecks its file only.
- An increment whose value is used binds an index only when it is not a name or a literal, so a name that is a property with a getter is read by each use of the index. Compound assignment through `set` moves an index that is not `Copy` (`m[key] += 1`), and so does an increment. Both wait for the memory model and packet 13.
- `struct Boolean`, like `struct Int`, is accepted and then hidden by the built-in type wherever a type is written. Only `Heap`, `List` and `Rc` are reserved for declarations today; the rule for the other built-in names is packet 4's.
