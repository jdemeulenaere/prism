# Design: public-by-default

## Context

See `proposal.md` for the motivation. What the code does today, at `4c878121`:

- **The default is private, and the tree does not say what was written.** `prism_ast::Visibility` derives `Default` as `Private`. `parse_declaration_after_annotations` (`crates/prism-parser/src/parser.rs`) and the outline (`Outliner::declaration`, `outline.rs`) start from `Private` and overwrite it when a modifier is read. A declaration's `visibility` field is the effective one; only `StructField::visibility` is an `Option` (an unmarked field is visible wherever its struct is). The formatter asks the token at the declaration's start whether `private` was written.
- **Phase 1 exports marked declarations only.** `FileAbi::extract_with_origin` (`crates/prism-abi/src/signature.rs`) skips private declarations, and fails with `AbiError::MissingExplicitReturnType` or `MissingExplicitVarType` (`E3001`) for an exported expression body without a return type or an exported value without a type. A block body, or a library declaration's missing one, returns `Unit`. The type checker repeats the rule as `TypeError::MissingReturnType` (`E4011`, `checker/declarations.rs`).
- **Private declarations without a written type are inferred on demand** in Phase 2: `check_module` (`checker/bodies.rs`) registers each as `Inference::Pending` and `ensure_inferred` checks its body at its first use, in any order; a type that depends on itself is `E4013`.
- **A check is Phase 1 for every reached file, then Phase 2 per file** in dependency order, stopping at the first file with errors (`validate_and_extract_abi`, `crates/prism-cli/src/workspace.rs`). A file's check key covers its source and, for each name it mentions, the declaring files and their ABI hashes (`file_check_key`). A file with errors is never recorded.
- **A file is reached when a name one of its reachers mentions resolves into it**, and a mention is any identifier of the file's tokens, a local's name included (`packages-and-imports` D6).
- **Three rules name the absence of a modifier.** A drop or clone hook is declared "without a visibility modifier" (`E4035`, tested as `f.visibility != Visibility::Private`); an `external fun` must not be `public` (`E4029`); a type's `equals` has the type's visibility (`E4035`).
- **The library writes its modifiers.** Of its 301 top-level declarations, 192 are `public`, 42 `internal` and 64 `private`; the 3 unmarked ones are drop hooks.

Baselines assumed: `packages-and-imports` and `smart-casts` are implemented and not archived; the MODIFIED blocks here are written against the main specs with their deltas applied. `numeric-tower`, `overloads`, `uniform-words` and `classes` are proposed; `classes` applies the written-type rule to members with this change's error and the same source for the type to print (the declaring file's check entry), and defers to this change for both. The first task reconciles.

## Goals / Non-Goals

**Goals:** Kotlin's default visibility; a rule for types that keeps Phase 1 reading one file's text and nothing else; no error for a declaration without a written type until another file uses it, and then an error that says what to write; no result that depends on another file's body; the fewest fixture edits, in groups that each stay green.

**Non-Goals:** `protected`, member visibility and `private set` (packets 8 and 9); the overridden member's type (packet 9); delegates (packet 13: a delegate is an initializer without a written type, which D4 already covers); an extension property without a written type (the parser still requires one); removing `package` (`old-surface-removal`); per-declaration ABI hashes; default arguments recorded by presence only (surface.md §4, "What the ABI holds": with the classes packets); a second syntactic source of types (D11).

## Decisions

### D1. `public` is the default, and the tree keeps the modifier as written

Every top-level declaration's `visibility` becomes `Option<Visibility>`, as a field's already is: `None` when no modifier is written. `visibility()` gives the effective one: the written modifier, else `private` for a hook (D9), else `public`. `Visibility` stops deriving `Default`, so that no construction site picks a default by accident. The parser and the outline record `None` where they wrote `Private`.

Until group 4 `visibility()` still answers `private` for `None`, so groups 2 and 3 change no behaviour through it.

- *Compile time:* none.
- *Rejected:* flipping `#[default]` and the two initial values and keeping an effective field. The hook rule could no longer tell an unmarked hook from `public operator mut fun T.drop()`, which `ownership` rejects; and the formatter would have to ask the tokens whether `public` was written, where it asks about `private` today.

### D2. The modifiers

| Written | Visible in | Notes |
|---|---|---|
| nothing, or `public` | every file | `public` is redundant and accepted, as in Kotlin |
| `internal` | the workspace for a workspace file's declaration, the library for a library file's | unchanged (`packages-and-imports` D14) |
| `private` | the declaring file | to the class too, with packet 8 |
| `package` | the files of its package directory | not Kotlin's; kept until `old-surface-removal` |

**`package` meanwhile.** It keeps exactly the meaning it has: a fifth level between `private` and `internal`, exported and under the written-type rule like any declaration that is not private. Nothing new is written with it: the guide does not mention it, and new fixtures use Kotlin's three. `old-surface-removal` rewrites it to `internal`, the narrowest of Kotlin's levels under which every program that compiles today still compiles, and deletes the scenarios whose point is the package boundary.

`protected` stays an identifier until classes exist.

- *Compile time:* none.
- *Rejected:* making `package` a synonym of `internal` now (9 cases expect `E4007` at the package boundary and would be edited now and deleted later; 53 cases and 4 example files use the keyword); a synonym of `public` (it silently exports what was package-private); rejecting it now (the same 53 cases, and the examples, before the codemod exists).

### D3. Fields

Nothing changes in the rule: a field marked `private`, `package` or `internal` is hidden as its modifier says, and an unmarked or `public` field is visible wherever its struct is. The consequence is new: an unmarked field of an unmarked struct is visible in every file. A handle is unforgeable through its `private` field, which the library's handles already write. Members of classes take the same default with packet 8.

### D4. The written-type rule

Phase 1 reads each declaration's type from the declaration's own text:

1. parameter, receiver and context types, always written;
2. a written return type or value type;
3. `Unit` for a block body, and for a library declaration without a body or a return type (as today);
4. for a `val` without a type whose initializer is one literal, the literal's type: an integer or floating-point literal with an optional `-` before it, `true`, `false`, a character, a string (a template included, which is a `String` whatever its parts). `const` changes nothing. `null` is no such literal;
5. for an `override`, the overridden member's type, which other files find through the supertype: stated here for packet 9, which implements it.

Any other declaration has **no written type**: a function, extension or operator function with an expression body and no return type, and a value with another initializer and no type. It is inferred in Phase 2, at every visibility, by the machinery that infers private ones today: `check_module` registers it as pending whatever its visibility, and `E4013` still reports a type that depends on itself. `E3001` and `E4011` are retired (D17): Phase 1 no longer rejects anything but `E3002`. Inference never crosses a file: a body that uses another file's declaration without a written type is `E4042` (D6), so no inferred type depends on another file's body, in a cycle of files or not.

The literal's type is computed by one function that Phase 1 and the checker's literal inference both call, so the two cannot disagree; a corpus check compares, for every value of every case that checks, the type in the ABI with the type of the typed item. When `numeric-tower` lands, that function is where a literal too large for `Int` becomes a `Long`.

What the rule forces a type onto, counted (D11 has the same table with the variants):

- **The six Kotlin samples** (`docs/design/studies/user-code-samples/*.kt`, 940 body lines): of 67 top-level or member declarations that are not private, 20 write their type, 38 have a block body and 9 have no written type: five `fun main() = application { … }` and four `var x by mutableStateOf(…)`. As written, one file each, the rule forces **no line**. Split the usual way, the model in one file and the composables in another, it forces the **4** delegated properties (0.4% of the lines), which the composables read.
- **`examples/`** (83 declarations): none lacks a written type.
- **The fixtures** (7,313 declarations): 29 unmarked ones have no written type and 28 are initialized with a literal; none is mentioned by another file of its case.

- *Compile time:* none in Phase 1 (one match on the initializer's node). Phase 2 infers what it inferred before, and the exported expression bodies that were `E3001`.
- *Rejected:*
  - *`E3001` at the declaration, under the public default.* It would report all 9 declarations of the samples, `fun main() = application { … }` among them, 57 fixture declarations in 43 cases (29 in 22 with the literal rule), and it would be the first error of every port, for declarations no other file uses.
  - *Kotlin's inference of exported types* (a completion step between the phases, surface.md §9.1): rejected by D-007, since a file's ABI would depend on bodies, its own and other files'.
  - *A constant expression as a source for `const val`* (`const val Half = Max / 2`): it needs the types of other constants, which may be in other files. The error at the use covers it.

### D5. A declaration without a written type in the ABI

The ABI entry of such a declaration holds everything that is written (kind, visibility, name, type parameters, receiver, context, parameters with their defaults) and no type: `ExportedSymbol::Function::return_type` and `ExportedSymbol::Var::ty` become `Option<AbiType>`. The ABI hash covers the entry with a marker in place of the type, so:

- editing the body or the initializer never changes the hash, also when it changes the inferred type;
- writing the type changes the hash, as any signature change does.

The package index already lists the declaration, since outlines list names and never types. So it clashes (`E1009`) and shadows as in Kotlin: a use resolves to it at its level and stops there, and does not fall through to a declaration of a lower level.

`prism abi` prints the entry without a type, followed by `(no written type)`.

- *Compile time:* none.
- *Rejected:* recording the name and kind alone. `overloads` chooses among candidates by their parameter types, and an extension is found by its receiver, so an entry without them could not be chosen, and therefore could not shadow.

### D6. A use from another file is `TypeNotWritten` (`E4042`)

When a file's check resolves a read, a call, a function reference, an extension call or an operator convention to a declaration of **another file** whose ABI entry has no type, it reports `E4042` at the use and gives the expression the error type, so nothing follows from it. It reports each declaration once per file, at its first use, as `E4013` is reported once per declaration: one error is one line to fix.

Not a use: an import of the name (accepted, as an unused import is); a mention that a local or a nearer declaration shadows; `==` on a type whose `equals` has no written type, which goes through the type's equality flag, the declaring file having checked that the operator returns `Boolean` (`E4035`).

The check sits where visibility is checked today, at the use (`check_visibility` and the extension lookup), on a set of the untyped declarations the file was given.

The diagnostic, for `app/helper.prism` holding `package fun help() = 1` and `app/main.prism` calling it:

```text
error[E4042]: 'help' has no written type, so only its own file can use it
  --> app/main.prism:3:19
    3 | fun main(): Int = help()
      |                   ^ used here
  --> app/helper.prism:2:13
    2 | package fun help() = 1
      |             ^ declared here without a type
   = help: write its type: 'package fun help(): Int = 1'
```

The help quotes the line of the declaration that takes the type, with the type inserted after the parameter list or the value's name. The type is printed as the declaring file writes types, which is Kotlin's spelling (`Boolean`, `List<Int>`, `(Int) -> Unit`, `@Composable () -> Unit`); a name that file does not have in scope gets `E4001`'s import help at the next check. The insertion point is found by lexing the declaration, on the error path only. No message uses the words of the memory model.

- *Compile time:* a set lookup per resolved name that comes from another file.
- *Rejected:* reusing `E3001` (its range is Phase 1's, and a code keeps its meaning); `E4013` (that code says the compiler could not infer; here it can and must not); `E4007` (the declaration is visible); an error at every use (a declaration used thirty times is still one line to fix).

### D7. Where the inferred type comes from

The using file's check must print a type that only the declaring file's body gives, without depending on it.

**The record.** When a file passes Phase 2, the driver takes from its typed tree the type of each declaration that is not private and has no written type, as text. These **inferred types** are kept in the run's memory and written in the file's check entry beside its summary (cache format 8). They are an output of the file's check, a function of exactly what its check key covers.

**What each hash and key covers.**

| Hash or key | Covers | Never covers |
|---|---|---|
| A file's ABI hash | D5's entries: what is written, and a marker for a type that is not | a body, an initializer, an inferred type |
| The declaring file's check key | as today: its module path, its source, the declaring units and ABI hashes of the names it mentions | |
| The using file's check key | as today; for the name that resolves to the untyped declaration: its level, the declaring unit and that unit's ABI hash | the declaring file's source, check key or inferred types |
| Unit and instance keys | as today (a unit's key is its check key and the target) | |

**Why no result depends on a body.** `E4042` makes the using file fail, and a file with errors is never recorded. So no recorded result ever read an inferred type: the types reach diagnostics only, which are computed again by every run that reports them. A cached and an uncached run print the same text, because the record of a reused file is read from the entry its key names, and that key covers everything the types were inferred from.

**Where the driver looks**, on the error path, in this order:

1. the run's memory: the declaring file was checked earlier in this run, which dependency order guarantees outside a cycle of files;
2. the declaring file's check entry, when its check was reused;
3. otherwise the declaring file is type-checked then, for its types alone, against the ABIs the run already has: at most once per file and run. This happens when the declaring file comes after the using file in a cycle, and for the commands that check one file (`prism dump-typed-tree`).

**When the declaring file has errors.** Outside a cycle the run stops at that file, before the using file is checked. In a cycle, or in step 3, the declaration's type is used when it came out without the error type; otherwise the help says to write the type in that file, and that it could not be inferred there because the file has errors.

- *Compile time:* per passing file, printing one type per declaration without a written type, and that many short strings in its entry. On the error path, a map lookup, and at most one type check of the declaring file.
- *Rejected:*
  - *The inferred type in the ABI, outside its hash.* An ABI would no longer be what Phase 1 extracts, a reused file would need the cache to complete it, and one field read by mistake would make results depend on bodies.
  - *The using file's checker reading the other file's syntax tree.* It is the dependency the invariant forbids, error path or not.
  - *No type in the message.* Gate 1 asks that a Kotlin developer fix the error without knowing the rule; D-007 keeps the rule only if the error gives the text.

### D8. The entry point is not a name of its package

A top-level function named `main` without a receiver is its file's entry point and nothing else: the package index does not list it, and Phase 1 leaves it out of the ABI, whatever its modifier. So:

- two programs of one directory do not clash (`examples/apps/todo` holds `main.prism` and `large.prism`);
- a file that declares `main` does not reach the other entry files of its package through the mention of its own name;
- `fun main() = application { … }` never needs a type;
- a call of another file's `main` is `E4001`.

Kotlin also lets several files of a package declare `main`. It lets another file call one; Prism does not, which no program of the studies does.

- *Compile time:* none. An entry file's ABI is as empty as it is today.
- *Rejected:* exempting `main` from `E1009` and leaving it visible. Every entry file mentions `main`, so each would reach, check and compile every other entry file of its package, and fail on their errors. Also rejected: no rule (the todo app's two entry files fail with `E1009`, as would any folder holding two programs).

### D9. Declarations whose rules name a modifier

- **Hooks.** A drop or clone hook is an `operator` extension named `drop` or `clone`, which is one or is rejected (`E4035`). It still takes no modifier, and it is private to its file: `visibility()` answers `private` for it and the outline lists it as private, so it is in no ABI and no index, as today. Its type's flag is what other files see.
- **Externals.** `E4029` rejects a `public` external, and an external without a modifier is now `public`: it writes `private` or `internal`. The library's all do; two library cases declare five without one.
- **Equality operators.** The rule compares effective visibilities and does not change: an unmarked `equals` of an unmarked type is accepted, `private` for a `public` or unmarked type is `E4035`. The message says `public (no modifier)` where it said `private (no modifier)`.

### D10. Dumps and listings

- `prism dump-typed-tree` prints a declaration's visibility only when it is not the default, as it does today: after the flip `private` is printed and `public` is not. None of the 111 `typed-tree.snap` files changes: none holds an item marked `public` or `private`, or a hook.
- `prism abi` keeps printing every symbol's visibility in full, `public` included.
- The `exported:` count of `prism check` grows with the ABI.
- `prism fmt` prints the modifier from the tree and no longer reads a token. Its output is unchanged for every input: an explicit `public` and an explicit `private` are kept, and nothing is added.

- *Rejected:* keeping the dump's "nothing for private" (all 111 snapshots would gain `public` on every item, for no information).

### D11. A second syntactic source of types: evaluated, left out

The owner is considering, if the blind porting test shows that the rule hurts: *an initializer that is a call of a non-generic function or constructor whose overloads all declare one return type takes that type, resolved from the package index without checking arguments.* It would type `val Purple80 = Color(0xFFD0BCFF)`; it would not type `var done by mutableStateOf(false)`.

**What each variant forces a type onto.** "No written type" counts the declarations that are not private; "forced" counts those another file uses.

| Corpus | Declarations | No written type: the rule (D4) | with constructors of non-generic types only | with the extension | Forced, as written |
|---|---|---|---|---|---|
| Six Kotlin samples, 940 body lines | 67 | 9 | 9 | 9 | 0 (4 if each is split into a model file and a UI file, in every variant) |
| `examples/`, 920 lines | 83 | 0 | 0 | 0 | 0 |
| Fixtures, 25,705 lines | 6,737 unmarked | 29 | 23 | 22 | 0 |

The samples' nine are five `main`s, which no file uses, and four `by mutableStateOf(…)`, which is generic. The extension types none of them. Of the samples' seven private declarations without a type it would type one (`Regex(…)`), which needs none. What it would cover is a theme file: Android Studio's new-project template has seven such lines (six colours and a `Typography`), which is from memory, since no theme file is among the repository's samples.

**Its cost in Phase 1.** The outline lists names and kinds, not return types, so the type of `Color(…)` is in the ABI of the file that declares `Color`. Phase 1 would become two rounds: extract every ABI, then give each call-initialized value the return type its callee's candidates share. That is not a cycle: the second round reads only written return types, never a type the second round produced, and a callee without a written type gives none. Its compile-time cost is one lookup per such value.

Its other costs are what weigh:

- **A file's ABI would depend on other files' ABIs.** Changing the return type of `Color` would change the ABI hash of every theme file, and recheck their users: one more hop than a signature change travels today.
- **Without checking arguments it must look at every level.** With `overloads`, Kotlin resolves a call in the first level that has an *applicable* candidate. A rule that reads the first level that has the name can disagree with what Phase 2 then chooses. To be sound it must require one return type across the candidates of every level of the file's scope, and Phase 2 must verify the agreement.
- **It would be specified against two packets that have not landed.** What a call of a name means is settled by `overloads` (packet 6) and by `classes` (packet 8: constructors, companions, `invoke`).
- **Adding an overload elsewhere could remove a type here**: a second `Color` returning another type makes every theme constant untyped, and `E4042` appears in files nobody edited.

**Recommendation: out of this packet.** It covers none of the lines the evidence shows, the line that hurts is `by mutableStateOf`, which only inference would type, and it is additive: adding a source of types later turns errors into accepted programs and changes no program's meaning. Decide with the blind porting test's data (packet 19); a line in `ROADMAP.md` keeps it.

The variant limited to constructors of non-generic types needs nothing new, since Phase 1 already binds type names through the file's scope. It is left out too: in Compose `Color(…)` is a function, so it would miss the very line it is for.

### D12. ABI hashes, compilation avoidance and what a program reaches

- **More of a file is its ABI.** In the fixtures 563 of 7,313 declarations are exported today, and after the flip all but the 13 marked `private`, the entry points and the hooks; in the examples 56 of 83, then all but the entry points.
- **A helper is out of the ABI only when it is marked `private`.** Editing the *signature* of an unmarked helper, or adding or removing one, changes its file's ABI hash and rechecks the files that mention a name of that file. Editing a *body* still rechecks nothing, at any visibility. The scenarios that say "a private helper" keep their outcome with `private` written.
- **Rechecks are per file, as before.** A check key holds the whole-file ABI hash of each declaring file (`packages-and-imports` D8), and has room for a hash per declaration. That follow-up is already in `ROADMAP.md`; the public default raises its value and does not need it.
- **A program reaches more.** A mention is any identifier, so a file whose local is named like an unmarked declaration of another file of its package now reaches that file: it is parsed, checked and compiled, and its errors fail the program. A probe shows it today with `package fun helper()` beside a `val helper = 1` local. It is Kotlin's behaviour for a file of the module, and it is the price of computing a file's inputs before checking it. No fixture's reach changes (135 cases of several files reach the same 292 files in the simulation).

- *Compile time:* measured with today's release compiler, on a machine under load (minimum of 9 runs, to be measured again idle in group 6), an uncached check with every declaration written `public` against the same program unmarked:

| Program | Unmarked | `public` | |
|---|---|---|---|
| One file of 1,024 functions | 14.6 ms | 15.0 ms | +3% |
| One file of 4,096 functions | 46.8 ms | 50.0 ms | +7% |
| 256 files of 16 functions and 2 structs | 108.1 ms | 114.3 ms | +6% |
| 1,024 such files | 414.1 ms | 449.0 ms | +8% |

  About 1 to 2 µs per declaration: Phase 1 lowers its types, hashes it, and the files that take a name of it ingest it. Growth stays linear.

### D13. The library

No declaration of the library changes visibility: every one but the three hooks writes its modifier, and its handles hide their words behind `private` and `internal` fields. What the flip adds is a risk: a declaration added without a modifier would be exported to programs. So `library_tests.rs` checks that every top-level declaration of `library/` writes its visibility, hooks apart. Library files follow the written-type rule like any file.

### D14. What flips, and how it was counted

**Method.** A script lists the top-level declarations of every `.prism` file with what is written of each. A copy of the corpus is rewritten with `public` on every unmarked declaration whose type Phase 1 reads today (externals and hooks left alone), and today's compiler runs on it: `prism check` on each of the 3,045 cases that are not library cases, `prism run` on each executable case, and each dump a case has a snapshot of. Outputs are compared with columns masked and the inserted word removed, which the rewrite shifts. On the unmodified copy the same harness reports no difference. The 25 library cases, which the command line cannot run, were read.

**Result: 26 cases of 3,070.**

| What | Cases | Their outcome today | After |
|---|---|---|---|
| An unmarked declaration expected to be hidden | 12 | `E4001` in 8, `E4006` in 2, `E1010` in 1, one `E4035` among three in 1 | The scenario stands with `private` written (7 cases); or it states the old default and is replaced by its opposite (5 cases: `syntax` 3, `system-invariants` 2) |
| One unmarked name in two files of a package | 2 | accepted | `E1009`; `private` is written, which is what the scenarios are about |
| A declaration expected to need its type | 10 | `E3001` | accepted in its file, `E4042` at a use from another file |
| A library case's unmarked externals | 2 | accepted, or `E4029` for another rule | `private` is written on the five |

No run and no snapshot changes otherwise. The one case whose codes survive while an error disappears, `operators/equality-operator-shapes-rejected`, was found by comparing each error's code and line.

**What the simulation does not cover.** Declarations without a written type stayed private in it; a scan shows that none is mentioned by another file of its case. Rust tests with sources of their own were not run: about 20 are named after the private default. `crates/prism-cli/tests/benchmarks/` is one directory of 15 programs of the root package that share 8 names: their 25 helpers are marked `private`, which also keeps their ABIs empty and the timings comparable. `examples/` needs no edit.

**Scenarios that call an unmarked declaration private.** Some thirty lines of other specs, most in `compilation-and-abi`, show an unmarked declaration and call it private, with an outcome that only needs the word written. Rather than modify each, one requirement of `syntax` says how they are read, as `standard-library` did for the library's move; their fixtures and Rust tests write `private`. `old-surface-removal` rewrites the texts.

### D15. Timing shapes

Three shapes in `crates/prism-cli/tests/compile_timing.rs`:

- `exported-declarations` (a program of several files): `n / 16` files of one package, each declaring 16 functions with written types and two structs, the first function of each file calling the one of the file before. Run unmarked and with the 15 helpers and the structs marked `private`: resolution, Phase 1 and the whole check must grow near-linearly (`PACKAGE_GROWTH`), and the unmarked program may take at most 1.25 times the private one.
- `inferred-declarations`: one file of `n` functions with expression bodies and no return type, each calling the one declared before it, and `n` values initialized by calls. Inference on demand and the inferred types of the entry must stay linear.
- `untyped-uses`: a file of `n` such functions and a second file that calls each once. The failing check, `n` errors completed from one file's types, must stay linear, with the declaring file checked once.

### D16. Order

Each group is one commit with `cargo test --workspace` green.

1. **Reconcile.**
2. **The modifier as written**: D1, with `None` still meaning `private`. No output changes.
3. **Types read from a declaration's text**: D4 and D5, and D6 with its message and its two locations but no type in the help. The default is still private, so only declarations marked `public`, `internal` or `package` are concerned: the 10 cases that expect `E3001` are the ones this group edits, and they exercise `E4042` from its first commit.
4. **The public default**: `None` means `public`; D8, D9, D10, D13; the 16 other cases, the Rust tests and the benchmarks of D14; the fixtures of the scenarios that show unmarked declarations used across files.
5. **The inferred type in the diagnostic**: D7, the help of D6, cache format 8. Its fixtures are written once, with unmarked declarations.
6. **Timing**: D15, and D12's table measured idle.
7. **Documents and final checks**: D18.

The rule comes before the flip because the flip alone would turn the 29 unmarked declarations without a written type into `E3001`. Group 4 reverts as one commit. Between groups 4 and 5 `E4042` says where to write the type and not which.

### D17. Error codes

| Code | Change |
|---|---|
| `E4042` `TypeNotWritten` | New: a use, from another file, of a declaration whose type is not written. `E4039` is `uniform-words`', `E4040` `smart-casts`', `E4041` `overloads`'. `classes`, proposed the same day, lists `E4042` to `E4044`, its `E4043` being this same error for members: this packet lands first (stage 1) and takes the next free code, and `classes` renumbers its two other codes and reuses this one, as its tasks 1.1 and 1.2 say. The first task checks which code is free. |
| `E3001` | Retired by this change; do not reuse. |
| `E4011` | Retired by this change; do not reuse. Its exemption in `UNFIXTURED_CODES` goes. |
| `E1009` | "not private" now includes unmarked declarations; the entry point is exempt. |
| `E1010` | "private to its file" now means marked `private`. |
| `E4007` | Wording: a declaration without a modifier is public. |
| `E4013` | "an unannotated private declaration" becomes "a declaration without a written type". |
| `E4029` | An external without a modifier is `public`. |
| `E4035` | The equality operator's message names `public (no modifier)`. |

### D18. The invariant's wording

`AGENTS.md` §2, item 1, becomes:

> **Single-file compilation units whose interface is read from their own text**: each `.prism` file compiles independently. Visibility is Kotlin's: `public` by default, `internal` within the workspace, `private` within the file (`package`, within the package directory, stays accepted until the old surface is removed). Phase 1 reads a declaration's type from its text: written parameter types, a written return or value type, `Unit` for a block body (user, 2026-10-20), the literal's type for a value initialized with a literal. A declaration whose type is not written is inferred in Phase 2 and usable in its file only.

The same change goes in the first line of `openspec/config.yaml`'s context, in `README.md` ("Default Visibility is `private`", "Modifying private symbols …"), in the lines of `AGENTS.md` §3 for `compilation-and-abi`, `type-system` and `diagnostics`, and in packet 5's row of surface.md §8. The guide for Kotlin developers already describes the target.

In the `system-invariants` spec the requirement is replaced, not modified: a MODIFIED block must keep every scenario's name, and "Default private visibility" cannot stay. "Single File as Compilation Unit and Explicit Export Boundaries" is removed and "Single File as Compilation Unit With Its Interface Read From Its Text" added, and the ten fixtures of the old scenarios are renamed after the new ones. Elsewhere scenario names are kept and their text changed: "Exported function without explicit return type rejected" now says where it is rejected, at the use.

## Risks / Trade-offs

- [The rule hurts ports more than the samples suggest: view-model properties read by another file each need a type] → the error gives the line to write; D-007 names the blind porting test as what would reverse the rule, and D11's extension stays available. Both are additive.
- [A draft file fails a program that merely has a local named like one of its declarations] → D12; the diagnostic is in the draft, and `private` or a fix resolves it. Kotlin fails the module for any broken file.
- [A folder of small programs that share helper names now fails with `E1009`] → Kotlin's rule; the help says to rename one or make it `private`; `main` is exempt (D8).
- [Phase 1's literal type and the checker's disagree] → one function serves both, and a corpus check compares them (D4).
- [The inferred type printed is stale] → it cannot be: it is read from an entry whose key covers what it was inferred from, or computed in the run (D7).
- [A new library declaration without a modifier is exported] → the library check of D13.
- [`overloads` lands in between and changes how candidates are chosen] → the two are not applied together; the untyped check is on the declaration that resolution chose, whatever chose it.
- [Signature edits of helpers recheck more files] → D12: per file as before, body edits unaffected, `private` restores today's behaviour, per-declaration hashes are the follow-up.
- [Rust tests with sources of their own fail in numbers the simulation did not count] → they fail loudly, in group 4, and the fix is one word; the group lists the files to start from.

## Migration Plan

D16 is the plan. Groups 2 and 3 change no program's meaning except that declarations marked `public`, `internal` or `package` may omit their type; group 4 is the flip and reverts as one commit. No fixture is converted beyond the 26 cases: `old-surface-removal` rewrites `package` and the scenario texts of D14.

For the orchestrator: no new entry of `docs/decision-log.md` is needed, since D-007 holds the default and the rule. Worth a line under it: `E3001` and `E4011` are retired; the entry point is not a name of its package (the one thing a Kotlin file may do that this change refuses: calling another file's `main`); D11's extension is left out pending the porting test.

## Open Questions

- Whether per-declaration ABI hashes are worth doing before stage 2 adds its fixtures: decided by group 6's measurement of `exported-declarations` and by the first real app, not here.
- Whether `prism fix`, or a code action of the language server, should write the type that `E4042` quotes: with phase 5.
