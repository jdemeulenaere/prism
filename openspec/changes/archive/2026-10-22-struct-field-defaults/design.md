# Design: struct-field-defaults

## Context

See `proposal.md`. This is the first packet of C9 ("composable arguments outlive their composable", `docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21: "let's go with this one. Please plan for it, implement it and adapt the examples accordingly"). Its "Parts" list starts with "struct field default values (`val count: MutableState<Int> = mutableStateOf(0)`, so `CounterModel()` works)". Decisions the user took are marked **(user direction 2026-10-21)**; every other decision the user might take differently is **(autonomous)** and logged in `docs/decisions-for-review.md`. Compile speed is a primary criterion (AGENTS.md §5): each decision states its compile-time cost.

**Baseline.** The main specs as of `b2bf7990` (C9 recorded in the review notes). Every MODIFIED block was copied from the current main text and keeps all of its scenarios.

**Reconciliation (apply, 2026-10-22).** Re-read against main at `b0750ad3`: no main spec changed since the baseline, the MODIFIED block of "Constructing a Struct Needs Every Field Visible" still matches the main text and keeps its scenario, every function the tasks name exists, and `openspec validate struct-field-defaults --strict` is clean.

**Order of the C9 packets.** `struct-field-defaults` (this) → `mutable-fields-through-references` → `shared-references` → `writable-extension-properties` → `composable-arguments-outlive` → `library-state` → `examples-with-model-objects`. This packet depends on none of the others and none of them changes what it specifies; `library-state` (a hidden observation field with a default) and `examples-with-model-objects` (`CounterModel()`) rely on it.

Current state:

- A struct field is `visibility? (val|var) name: Type` (`StructField` in `crates/prism-ast/src/decl.rs`, `parse_struct` in `crates/prism-parser/src/parser.rs`); `= ...` after a field's type is `E2001` ("Expected a newline, ',' or ';' between struct fields, found '='", probed on the release binary).
- A construction `User(...)` is checked by `construct_struct`/`construct_struct_with` in `crates/prism-typechecker/src/checker.rs` and produces `ExpressionKind::Construct { kind, fields }` with one `ConstructField` per field in declaration order; every field must be given (`E4004` otherwise).
- Function parameters already have defaults: checked in a scope holding only the earlier parameters (type-system, "Function Signature and Invocation Typechecking"), not a composable context (`E4008`), lowered to a generator body per parameter (`BodyOwner::Default`, mir "Default Values Are Generator Bodies") taking shared borrows of exactly the inputs the default may read (`DefaultInputs`, recorded in the ABI by `crates/prism-abi/src/signature.rs`), with generic generators instantiated per call.
- A construction needs every field visible (`E4007`, type-system "Constructing a Struct Needs Every Field Visible", `field-visibility` D4), which keeps library handles unforgeable.

## Goals / Non-Goals

**Goals:**
- Kotlin's constructor defaults for struct fields, so model objects are constructed as `CounterModel()`.
- One mechanism for parameter and field defaults: the same checks, generator bodies, ABI inputs and instantiation.
- Library structs keep fields that only their file initializes, without a factory function.
- Linear compile time: one generator per field default.

**Non-Goals:**
- Defaults on enum payloads (Kotlin has no positional payload defaults either); a follow-up if wanted.
- `init` blocks, secondary constructors, computed fields.
- Defaults reading later fields, `this`, or the struct's other defaults out of order.

## Decisions

### D1. A field may declare a default, omitted at constructions as a parameter's is (user direction 2026-10-21)

`val name: Type = expression` and `var name: Type = expression` are accepted in struct bodies, on one line with the others (`struct P { val x: Int = 0, val y: Int = 0 }`) or each on its own line. A construction binds its arguments to fields exactly as a call binds them to parameters: positional arguments first, in field order, then named ones, then a trailing lambda to the last field (type-system, "Trailing Lambdas Bind to the Last Parameter"); a field left unset takes its default, and one without a default is `E4004` as today. So `CounterModel()`, `Todo(1, "Buy milk")` with `done` defaulted, and `Todo(id = 1, title = "x", done = mutableStateOf(true))` all work.

**Compile-time cost.** None beyond argument matching, which already handles defaults for calls.

### D2. A field default is checked and lowered as a parameter default of the constructor (autonomous)

The struct's fields act as the constructor's parameters: a default is type-checked against the field's type in a scope holding only the earlier fields (by name, as shared borrows; an unknown or later name is `E4001`, a mismatch `E4002`), with the struct's type parameters in scope; it is a consuming position for its own value, never moves an earlier field (ownership, "A Default Value Does Not Move Earlier Parameters"), and is not a composable context (`E4008`, so `val n: Int = remember { 0 }` is rejected). Each default is lowered to a generator body owned by the struct's file, `BodyOwner::FieldDefault { structure, field, name }`, that takes shared borrows of the earlier field values its `DefaultInputs` say it may read and returns the field's value; a construction omitting the field evaluates the given arguments in source order into temporaries, then calls the generators of the omitted fields in field order, then builds the struct.

Rejected:
- **Evaluating the default inside the constructor** (a constructor function per struct): Prism constructs structs in place, with no constructor body; a function per struct would add a call to every construction, defaults or not.
- **Copying the default expression into each construction** (C++ default member initializers): every importer would type-check and lower the expression against the exporter's imports, which it may not have (the same reason parameter defaults are generators).

**Compile-time cost.** One generator body per field default, checked and lowered once in its own file; one call per omitted field. Linear.

### D3. A hidden field with a default may be omitted where it is not visible (autonomous)

"Constructing a Struct Needs Every Field Visible" becomes: a construction is rejected with `E4007` when a field it gives, or a field without a default it omits, is not visible. A hidden field with a default is initialized by its own file's generator, never by the constructing file, so nothing is forged: `public struct Handle : Copy { private val word: Int }` still cannot be constructed outside its file, while `public struct Model { private val id: Int = nextId(), val title: String }` can be constructed anywhere as `Model(title = "a")`, and `Model(id = 1, title = "a")` outside its file is `E4007`. Positional arguments bind visible and hidden fields alike in field order, so a positional argument landing on a hidden field is `E4007` (name the visible fields after it instead).

Rejected: **keeping the rule as is**, so a struct with any hidden field is constructed only in its file: `library-state`'s `MutableState` (a hidden observation word initialized by its default) would need a factory function for every construction, and so would every model object with private state.

**Compile-time cost.** One visibility and default test per field of a construction, as today.

### D4. Field defaults are part of the struct's exported definition (autonomous)

A struct's definition in the ABI gains, per field, whether it has a default and its default's inputs (`DefaultInputs`), and its ABI hash covers the default's syntax, as it covers parameter defaults (compilation-and-abi, "Changing a default parameter value"). So editing a field's default changes the exporter's hash and recompiles its importers, exactly as editing a parameter default does; the generator itself is a body of the exporter, called by symbol, so its code is the exporter's alone. Generic structs keep their generators in the generic record (compilation-and-abi, "generic records"), instantiated with the construction's type arguments as generic parameter defaults are.

Rejected: **hashing only whether a default exists** (recompiling nothing when it changes): importers' MIR calls the generator by path with inputs the ABI records, so a default whose inputs change must recompile them; distinguishing the two cases is a later optimization shared with parameter defaults.

**Compile-time cost.** A few bytes per field default in the ABI; no new pass.

### D5. Formatting prints the default after the type (autonomous)

`prism fmt` prints `val name: Type = expression` with the expression formatted as an initializer, on the field's line; a struct body on one line stays on one line when it fits (formatting, "Struct and Enum Bodies"). Comments before a field stay with it.

### D6. Costs (autonomous summary)

- **Compile time.** Parsing: one optional expression per field. Checking: one default check per field with a default, in its own small scope. Lowering: one generator per default. ABI: one input set per field default. All linear; the new shape `struct-field-defaults` in `crates/prism-cli/tests/compile_timing.rs` grows the number of structs with defaulted fields and of constructions omitting them (256, 1,024, 4,096).
- **Measured** (release build, `PRISM_ASSERT_TIMING=1`, 2026-10-22): every stage of `struct-field-defaults` grows x3.9 to x4.8 per x4 from 256 to 4,096 structs (type checking 4.1, 18.0 and 78.5 ms; instance planning, one instance per struct, x4.8 and x4.7), and the shapes that construct structs without defaults (`struct-fields`, `field-visibility`) keep their growth.
- **Run time.** A construction omitting a field calls its generator (one direct call, borrows of the earlier fields it reads), as a call omitting an argument does. Constructions giving every field are unchanged.

### D7. Field defaults reuse the parameter-default machinery under the constructor's path (autonomous, apply)

Implementation note from applying the packet. Rather than new `BodyOwner::FieldDefault` and `Callee::FieldDefault` variants (as `tasks.md` 5.1 first named them), a struct's field defaults are the parameter defaults of its **constructor path** `<module>::<Struct>` (`DeclarationPath::constructor`), whose declared parameters are the fields: each generator is a `BodyOwner::Default { function: <module>::<Struct>, parameter: <field index>, name: <field> }` body called as `Callee::Default`. The typed tree's `StructItem` gains `defaults: Option<FieldDefaults>` (the constructor path, a body with one parameter local and one default slot per field and no value, and each field's `DefaultInputs`), which `StructItem::defaults_function` presents to MIR lowering and validation as a function item without a value; a construction's omitted field is `Argument::Default(inputs)` in its `ConstructField`. So symbols (`<module>::<Struct>#default(<field>)`), slots, hot-reload contracts, instance requests and planning, and the borrow checker's default rule are shared with parameter defaults unchanged. The one extension is that a generic record may have no function body (`GenericRecord::function: Option<Body>`): a generic struct's record holds only its field defaults' generators, keyed by its constructor path. No function can share that path, since a file declares one top-level declaration per name, and a companion `val` of the same name is a `BodyOwner::Value`, named differently.

Rejected: **new owner and callee variants**, which would duplicate every match over defaults (codec tags, dumps, symbols, records, summaries, instance requests, elision) for no difference in behaviour; a future field-specific behaviour can split them then.

**Compile-time cost.** None beyond D2.

### D8. Field defaults in both struct forms, and the `E4007` messages (autonomous, apply)

The shorthand form accepts defaults too (`struct Point(val x: Int = 0, val y: Int = x)`), as Kotlin's primary constructors do; the syntax requirement names no form. `E4007` for a construction keeps its message for structs without defaults ("a construction gives every field") and says, for a struct with defaults, either that a construction gives every field without a default value, or that a hidden field with a default was given and should be left out, naming the fields after it. The `E4017` of a default moving an earlier field calls it a field rather than a parameter.

**Review (2026-10-22).** Probed with real `.prism` under `--check-allocations`: evaluation order against written, named, positional and moved arguments; early exits in written arguments; owned defaults with drop hooks; a runtime error in a default; generic defaults through generic functions, across files and as instances (`E4027`, `E6004`); the build cache (editing a default, a private body beside it, a generic default, an importer alone); hidden fields given positionally, by name and by a trailing lambda; destructuring and patterns; `Copy` structs; closures in defaults; composables constructing structs with defaults (in and outside `remember`, composable lambdas as defaults); hot reload of plain and generic defaults; and `prism fmt` round trips. No soundness issue was found. The `E4008` and `E4028` notes spoke of calls and parameters only and now name constructions and fields; three fixtures from the probes were added. Inherited from parameter defaults and left as follow-ups: a `return` in a default returns from its generator, and a default's owning closure is said to be "returned".

## Risks / Trade-offs

- **[Positional arguments and hidden fields]** → a positional construction across files cannot skip a hidden field in the middle; the error names the field and suggests naming the later ones. Kotlin has the same constraint for private constructor parameters only through overloads.
- **[A default with side effects runs at every construction]** → as in Kotlin; `val id: Int = nextId()` is the intended use.

## Migration Plan

No source changes: every existing construction gives every field.

## Open Questions

None for the user beyond the recorded decisions.
