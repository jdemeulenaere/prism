# Proposal: struct-field-defaults

## Why

C9, "composable arguments outlive their composable" (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21), lists struct field default values as its first part: a model object such as `struct CounterModel { val count: MutableState<Int> = mutableStateOf(0) }` is remembered with `remember { CounterModel() }`, as Kotlin's `class CounterModel { val count = mutableStateOf(0) }` is. Today every field must be given at every construction (`struct Model { val count: Int = 0 }` is `E2001`), so model objects need a factory function per struct and a library struct cannot keep a field initialized by its own file (an observation handle) while letting other files construct it.

This is the first of the ordered packets that implement C9: `struct-field-defaults`, `mutable-fields-through-references`, `shared-references`, `writable-extension-properties`, `composable-arguments-outlive`, `library-state` and `examples-with-model-objects`. It depends on none of them.

## What Changes

- **Fields may declare a default value**, Kotlin's rule for constructor parameters (user direction 2026-10-21): `val count: MutableState<Int> = mutableStateOf(0)` or `var title: String = ""` in a struct body. A construction may omit a field that has a default, positionally (trailing fields) or by naming the others; the default is evaluated at the construction, once per construction, in field order with the given arguments.
- **A default is checked and lowered exactly like a parameter default of the struct's constructor**: against the field's type in a scope holding only the earlier fields (`E4002`, `E4001`); it may read earlier fields through shared borrows and never moves them; it is not a composable context (`E4008`); it runs through a generator body of the struct's file, called by the construction.
- **A hidden field with a default may be omitted where it is not visible.** A construction still needs every field it gives or must give to be visible (`E4007`), but a `private` field with a default is initialized by its own file's code, so `CounterModel()` works in any file while `Handle(7)` stays unforgeable.
- **Generic structs** may use their type parameters in defaults (`val items: List<T> = listOf()`); the generator is generic and instantiated with the construction, as generic parameter defaults are.
- **The ABI and the formatter carry defaults**: a struct's exported definition includes its fields' defaults and what each may read, so editing a default recompiles exactly the files that construct the struct without that field, as editing a parameter default does; `prism fmt` prints `= <expression>` after the field's type.
- **Not in scope**: defaults on enum payloads; `init` blocks or secondary constructors; defaults reading later fields; computed (getter) fields.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `syntax`: a field declaration may end with `= <expression>`.
- `type-system`: constructions omitting fields with defaults; defaults checked like parameter defaults; hidden fields with defaults omitted where they are not visible.
- `compilation-and-abi`: field defaults and their inputs in a struct's exported definition and its hash.
- `typed-tree`: struct items holding their field defaults, and default slots in constructions (added at apply).
- `mir`: field defaults lowered to generator bodies called by constructions.
- `execution`: constructions run each omitted field's default once, in field order.
- `formatting`: field defaults printed after the field's type.

## Impact

- `crates/prism-ast` (`StructField::default`), `crates/prism-parser` (`parse_struct`), `crates/prism-formatter`.
- `crates/prism-typechecker` (constructor argument matching in `checker.rs`, the default scope, `E4007` for constructions), `crates/prism-typed-tree` (default slots of constructions), `crates/prism-abi` (struct definitions and default inputs in `signature.rs`, the hash).
- `crates/prism-mir` (generator bodies of field defaults, calls at constructions, generic records), `crates/prism-codegen` (generator symbols), build cache summaries.
- Fixtures under `crates/prism-cli/tests/fixtures/{syntax,type-system,execution,mir,compilation-and-abi,formatting}/`; the `struct-field-defaults` shape in `crates/prism-cli/tests/compile_timing.rs`.
- No example or library change is required; `library-state` and `examples-with-model-objects` use the feature.
