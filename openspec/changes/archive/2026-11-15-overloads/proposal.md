# Proposal: overloads

## Why

[D-007](../../../docs/decision-log.md) gives Prism Kotlin's overloading: this is packet 6 of [`docs/design/surface.md`](../../../docs/design/surface.md) §8. Today two functions of one name in a file are `E4010` whatever their parameters, so the toolkit cannot declare Compose's signatures: `Modifier.padding` has four, `Text` two, `items` four, and `Color(…)` is a class constructor beside three functions. `toolkit-as-compose` and `stdlib-core` (packets 15 and 16) need it, and every port that declares `fun render(x: Int)` beside `fun render(x: String)` fails on its first line.

It lands in stage 1 because it needs nothing from the memory model, and because it changes how every later packet declares its library.

## What Changes

- **Functions, extensions and constructors overload on their parameter types.** Several functions of one name MAY be declared in a file when their parameter types differ; a struct's constructor and the functions of its name are one overload set (`Color(0xFF00FF)` beside `fun Color(red: Int, green: Int, blue: Int)`). **BREAKING**: `E4010` now needs equal parameter types.
- **Resolution, in one pass.** The candidates of a call are filtered by its shape (argument count, names, trailing lambda), then by the types of its arguments, then by Kotlin's most-specific rule (a subtype before its supertype, no default used before defaults, a fixed parameter before a `vararg`, a non-generic before a generic). A name declared once takes the path it takes today.
- **Every argument is checked exactly once**, whatever the number of candidates: against the type every candidate agrees on, or alone before the choice and fitted after it, or, for a lambda, after the choice.
- **A lambda is checked after the choice**, except that when the remaining candidates all give it the same parameter types, its result type may choose between them (`sumOf`).
- **Lambda parameter types**: `{ x: Int -> x + 1 }`, Kotlin's syntax, which an ambiguous call is told to write.
- **The first level with an applicable candidate wins.** **BREAKING**: a file's own function no longer hides an imported one that its arguments fit and the file's own does not; two imports exporting one name are ambiguous only when both accept the call.
- **Operators overload on their operand** (`Offset * Float` beside `Offset * Int`), since an operator use is a call.
- **An overloaded name used as a value** takes the candidate its expected function type selects.
- **`AmbiguousOverload` (`E4041`)**, new: several candidates fit and none is most specific; the message lists them and asks for a type argument, a named argument or the lambda's parameter types. A call that no candidate accepts is `E4004`, listing the candidates.
- **The ABI entry of an overload is its name and written parameter types**: the hash orders the functions of one name by them, and `prism abi` prints each.
- **Symbols.** A function is still named by its file and name (`main::area`); the functions of a name declared several times are told apart by their parameter types (`main::area(Double)`, `main::area(Shape)`), in declaration paths, dumps, slots, default generators and group keys. No symbol of a name declared once changes.
- **Hot reload**: each overload has its own slot under its own symbol; changing an overload's parameter types removes one function and adds another.

Not in scope: the toolkit's and the library's own overloads (`toolkit-as-compose`, `stdlib-core`; this change tests their shapes in fixtures); member functions and secondary constructors (packets 8 and 9, which add members to the candidates before extensions); overloading on a type parameter's bounds, and overload resolution by use-site variance (packet 11); `@JvmName`; callable references `::f` (packet 10); the literal conversions of `numeric-tower` (stated here, landing with whichever of the two is applied second).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `type-system`: overload sets, resolution, the single check of each argument, lambdas, ambiguity, overloaded names as values, lambda parameter types, names of several imports, the cost.
- `extension-functions`: what makes two extensions a duplicate, overloads of one receiver, the first level with an applicable candidate, contexts before overloads.
- `operators`: operator functions overloaded on their operand.
- `generics`: generic candidates.
- `vararg-parameters`: a `vararg` candidate comes after a fixed one.
- `syntax`: lambda parameter types.
- `formatting`: lambda parameter types printed.
- `compilation-and-abi`: overloads in the ABI, its hash and `prism abi`.
- `typed-tree`: the path of a chosen overload.
- `code-generation`: symbols of overloaded functions.
- `hot-reload`: slots of overloads.
- `execution`: overloads at run time.
- `diagnostics` (catalog rows, edited in place as its changes always are): `E4010` narrowed, the new `E4041`, `E4004` and `E4012` reworded.

## Impact

Counted on 2026-11-14 over the fixture corpus: 1 fixture expects `E4010` for two extensions whose parameters differ (`extension-functions/duplicate-extension-rejected`) and 1 expects `E4012` for two imports whose functions take different types (`type-system/using-a-name-exported-by-two-imports--same-function-from-two-modules`); both follow their modified scenarios. The other 35 `E4010` fixtures keep their outcome (`twice()` declared twice, duplicate contexts, fields, variants, type parameters). Among passing fixtures, the only names a file declares twice are extensions differing by context and the `get`/`mut get` accessor pairs, which are already told apart, so no symbol, dump or snapshot of a passing fixture changes.

Code: `crates/prism-typechecker` (`scope.rs`, a new `checker/overloads.rs`, `checker/calls.rs`, `arguments.rs`, `method_calls.rs`, `extensions.rs`, `declarations.rs`, `imports.rs`, `operators.rs`, `closures.rs`, `bodies.rs`), `crates/prism-typed-tree` (`DeclarationPath`), `crates/prism-abi` (ordering, text), `crates/prism-ast`, `crates/prism-parser` and `crates/prism-formatter` (lambda parameter types), `crates/prism-codegen` (`symbols.rs`), `crates/prism-mir` and `crates/prism-compose-transform` (names through the path), `crates/prism-cli` (diagnostics, plan displays, timing shapes).

Compile time: a call of a name with one candidate costs what it costs today. A call with `k` candidates costs `k` shape tests and, per argument the candidates disagree on, `k` type tests; no argument expression is checked twice. Three `compile_timing` shapes are added (`overload-sets`, `overload-lambdas`, `overload-widths`).

It should not be applied at the same time as `smart-casts` or `packages-and-imports`: all three edit how the type checker resolves names and checks calls. The second and third reconcile.
