# Design: overloads

## Context

See `proposal.md` for the motivation. What the code does today:

- **A name binds one function.** `ScopeStack::define` (`scope.rs`) rejects a second binding of a name at one level (`DuplicateSymbol`, `E4010`), and the import layer keeps one candidate per module and name (`define_import`). A call of a bare name finds its symbol with `env.lookup(name)` (`callee_declaration` in `checker/calls.rs`).
- **Extensions are keyed by receiver type constructor and name**, then by context (`ExtensionsOfName::by_context` in `checker/extensions.rs`); `insert` keeps one extension per module and context. `find_extension` answers the file's own layer, else the imports', by name alone; `find_extension_through_indirection` walks the receiver's `&`, `Heap` and `Rc` layers.
- **Arguments are bound and checked together.** `check_call_arguments_with` (`checker/arguments.rs`) binds each written argument to a parameter (positional, named, trailing lambda, `vararg` plan) and calls a checker closure for it, reporting binding errors as it goes.
- **An argument can be inferred before its parameter type is known.** A generic call infers such an argument, records it (`SynthesizedArgument`) and fits it once the type arguments are solved (`fit` in `checker/coercions.rs`); an operator infers its operands before it looks its function up and leaves them in `preinferred_arguments`, from which `check_argument` takes them instead of inferring again. Closures of generic calls are deferred to the end (`check_deferred_closure`).
- **A declaration's identity is its path**: module, receiver type, name and, for an extension with one, context (`DeclarationPath` in `prism-typed-tree`). Symbols (`prism_codegen::symbols`), slots, default generators, closures, group keys (`prism_compose_transform::keys::body_key`) and instance names derive from it.
- **The ABI lists each exported function with its parameters** (`ExportedSymbol::Function`), ordered by name, receiver and context for the hash.
- **A file's own name hides an import's** (`ScopeStack::resolve` reads the module scope first), and two imports exporting a name are `E4012` at its use, whatever their signatures.

File names: the checker is being split from `checker.rs` into files under `checker/` while this is written; the names above are those of the split, and the function names are the reference.

Constraints: one-pass inference (`surface.md` §2, "Type-argument inference"); Phase 1 reads signatures only; the ownership rules are not extended, so an argument is still fitted by `coerce` with its implicit borrows and copies.

Baselines assumed: `kotlin-spellings` and `kotlin-format` have landed. `packages-and-imports` (proposed) turns the two resolution layers into four levels and says this packet makes them "the first level with an applicable candidate"; `numeric-tower` (proposed) gives integer literals an expected-type rule and leaves built-in operators on a table; `uniform-words` takes `E4039` and `smart-casts` `E4040`, so this change takes `E4041`. The first task reconciles.

## Reconciliation (2026-11-15, before applying)

What moved since this packet was proposed, and what the apply does about it.

- **The checker is split** (`crates/prism-typechecker/README.md`). Every function the tasks name exists under the module the tasks give, except: `check_accessor_pair` and `check_operator_declaration` are in `checker/operator_declarations.rs`; `construct_struct` and `constructor_name_symbol` are in `checker/structs.rs`; the flow pass of `smart-casts` is `src/flow.rs` with `checker/smart_casts.rs`.
- **`packages-and-imports` is implemented and not yet archived.** A file's scope has four import levels in `ScopeStack` (`ImportLevel`: package imports of the name, the package's other files, star and path imports, defaults), the file's own declarations coming after the first. D8's levels are therefore five: the file's package imports of the name, the file, its package's other files, its star and path imports, the default imports. A declaration's identity is still its file, so candidates of one level from several files are told apart by module, as D8 says. `E4014` is retired, and a file is given only the declarations of the names it mentions (`ingest_candidates`), every overload of a mentioned name among them, since the ABI indexes its symbols by name. The three MODIFIED blocks whose requirement that packet also modifies ("Ambiguous Imported Names Rejected at Use", "Extensions Resolve Through the File and Its Imports", "Context Extensions Resolve Layer by Layer") are re-based on that packet's text, not on the main spec's, and a MODIFIED block is added for its new requirement "Two Files of a Package Do Not Declare One Name" (`package-resolution`): two files of a package may declare functions of one name, or extensions of one name and receiver, and equal parameter types are `E4012` at a call both accept. Until that packet is archived, `openspec validate overloads --strict` prints one INFO line for this block (its requirement is not in the main spec yet); it must be archived before this one.
- **`smart-casts` has landed.** The three roads keep its facts in source order: an agreed or alone argument is checked where it is written, before the next one, and a deferred lambda or `null` gives no fact (a lambda's body is entered through `enter_lambda`, as for a generic call's deferred closures). `infer_declared_read` (a place lent to `&T?`) is used for an alone argument when a candidate lends it a nullable.
- **`kotlin-spellings` has landed**: `@Composable` lambdas (`Expr::is_composable_lambda`) and `Boolean`; nothing here depends on them beyond the lambda's shape test reading the candidate's function type.
- **`numeric-tower` has not landed.** The integer literal's deferred road (D3, D4, D6) is not implemented: a literal is an `Int`, typed alone. `ROADMAP.md` gets a line for `numeric-tower` to add the road, the scenario "An integer literal among overloads" and its fixture.
- **`uniform-words` reserves `E4039` and `smart-casts` took `E4040`**: `E4041` is still the next free code.
- **Extensions of member files** (`kotlin/Strings.prism` and the like) are members of their built-in receiver types (`TypeChecker::members`), one per receiver and name. They are not overloaded by this change: the library's own overloads are `stdlib-core`'s.

## Goals / Non-Goals

**Goals:** Kotlin's overloading of functions, extensions and constructors, with its most-specific rule; each argument expression checked once; a call of a name declared once unchanged in cost, messages and trees; no symbol of an existing program changed; every step linear in candidates × arguments.

**Non-Goals:** a constraint system over arguments (an argument that needs an expected type and whose candidates disagree is typed alone, or asked for a type); overloads distinguished by return type, by type-parameter bounds or by the receiver's type arguments; members (packet 8); resolving by all enclosing receivers (packet 8); `@JvmName`.

## Decisions

### D1. What makes two declarations two

Two functions of one file are **the same declaration**, and the second is `E4010`, when they have the same name, the same receiver type constructor and context if they are extensions, and **equal parameter types**: the same number of parameters, each of the same type as the ABI writes it (nominal types by their module, type parameters by position), with a `vararg` parameter written `vararg E`. Parameter names, defaults, the return type, the receiver mode and a plain function's context do not tell two functions apart. Otherwise they are **overloads** of one name.

- A struct's constructor is an overload of its name, with its fields as parameters and their defaults. A function named like a struct of its file is accepted unless its parameter types are the fields' types. A function named like a `val`, an enum, or a type parameter stays `E4010`.
- Extensions keep their key: `fun Box<Int>.size()` and `fun <T> Box<T>.size()` are one declaration, as today. The `get` and `next` accessor pairs (`operator fun` and `operator mut fun`) stay two names, each of which may be overloaded on its indices.
- An extension property has no parameters, so two getters of one name and receiver stay `E4010`.

- *Compile time:* registering a function compares its parameter types with those of the earlier functions of its name: linear in a name's overloads, constant for a name declared once.
- *Rejected:* telling overloads apart by type-parameter bounds (`<T>` beside `<T : Copy>`), which Kotlin allows through erasure: bounds are markers today, and `generics-surface` owns them; telling them apart by return type (Kotlin does not).

### D2. A name binds a set

`SymbolKind::Overloads(Vec<Symbol>)` holds the functions of one name at one level, in declaration order; a name declared once keeps `SymbolKind::Function`, so every existing path that matches on it is untouched. `ScopeStack::define` appends to the set instead of reporting a duplicate when both symbols are functions and D1 says they differ. The import layer keeps every function a module exports under a name. `ExtensionsOfName::insert` does the same per context.

`ScopeStack::callables(name)` answers what a call of a bare name may mean, level by level: a local of function type alone if one is in scope (it hides everything, as today); else, per level, the functions of the name and the constructor of a struct of the name.

- *Compile time:* one hash lookup per level, as today.
- *Rejected:* making every function binding a set of one (every reader of `SymbolKind::Function` would change, for the case that is rare).

### D3. A call's shape, and binding without checking

The first filter uses no type. A call's **shape** is its number of positional arguments, its argument names, whether it ends with a trailing lambda, whether it holds a spread, and the number of explicit type arguments. `bind_arguments(candidate, shape)` is the binding half of today's `check_call_arguments_with`, made pure: it returns, for each written argument, the parameter it fills, or the first reason it cannot. A candidate **accepts the shape** when:

- every positional argument has a parameter, or is an element of the `vararg`;
- every name is a parameter's, given once;
- a trailing lambda has the last parameter free, and that parameter is of function type (through `?` and a reference) or a type parameter, and not the `vararg`;
- every parameter without a default is filled;
- a spread fills the `vararg`;
- explicit type arguments match the number of its type parameters.

Three kinds of argument are tested by shape as well, because they are typed from the parameter they meet: a lambda needs a function type of its parameter count (0 or 1 for a lambda without a header; its written parameter types, D11, must be the parameter's); `null` needs a nullable parameter; and, once `numeric-tower` has landed, an integer literal expression needs a parameter type it fits, or a type parameter.

- *Compile time:* `O(arguments)` per candidate, integer comparisons and short string comparisons.

### D4. Each argument is checked once

Let `U` be the candidates, of every level, that accept the shape. If `U` holds one candidate, the call is checked by today's path for it: same order, same messages, same tree. Otherwise the written arguments are visited once, in source order, and each takes exactly one of three roads:

| Road | When | What is done |
|---|---|---|
| **Agreed** | Every candidate of `U` gives the argument the same parameter type, which mentions none of its type parameters. | `check_argument(expr, type)`: the full bidirectional check, now. The node is final. |
| **Deferred** | The argument is a lambda, `null` or (after `numeric-tower`) an integer literal expression. | Nothing now. After the choice it is checked against the chosen parameter type, by the path that checks it today. |
| **Alone** | Anything else. | Inferred with no expected type, as a generic call infers an argument whose parameter type is not solved yet. Its type filters the candidates (D5); after the choice it is fitted to the chosen parameter type with `fit`, which adds the borrow, copy or coercion. |

After the choice (D6 to D8), the call is built by today's single-signature path (`call_with_type`, `call_extension` or `construct_struct`), which binds the arguments again, without checking, and asks for each argument's node: an **alone** argument is in `preinferred_arguments`, as an operator's operands are, and is fitted; an **agreed** one is in a new map of finished nodes and is used as it is; a **deferred** one is checked there. No path infers an expression that has a node.

So an argument expression is checked once whatever the size of `U`, and in source order except lambdas, which generic calls already check last. The agreed road is what keeps expected types flowing in the common case: every `Text` takes `modifier: Modifier`, so `modifier = Modifier.padding(8.dp)` is checked against `Modifier` before anything is chosen.

What an **alone** argument loses is its expected type: `items(emptyList())` with candidates that disagree on that parameter cannot infer `T` and is `E4013`, where Kotlin's constraint system succeeds. The message says to write the type argument. This is the one-pass rule of `surface.md` §2 applied to overloads.

- *Compile time:* each argument expression is checked once; choosing costs `O(|U| × arguments)` type comparisons. A debug counter of checked expressions makes the first claim a test.
- *Rejected:*
  - *Checking the arguments against each candidate until one fits* (the direct reading of "applicable"): `|U|` checks of every argument, with errors to discard, and exponential for nested overloaded calls.
  - *Inferring every argument alone when a name is overloaded*: no expected types for any argument of any call of `Text` or `Button`.
  - *Postponing "hungry" arguments (generic calls, branches) until the others have chosen*: arguments would be checked out of source order, which the flow facts of `smart-casts` and the evaluation-order reading of errors rely on; lambdas are the one exception Kotlin makes too.

### D5. Which candidates the argument types accept

A candidate accepts an **alone** argument of type `A` for a parameter of type `P` when:

- `P` mentions none of the candidate's type parameters and `coerce(A, P, site)` fits, which is the test `fit` applies later: assignability, and at an argument site the implicit borrow, reborrow, box contents and copy-out;
- `P` mentions type parameters and `A` has `P`'s shape: the same constructors outside the type parameters, through references as inference looks through them (`List<T>` accepts a `List<Int>`, a bare `T` accepts anything). Whether the type arguments are consistent, satisfy their bounds and hold no borrow is checked once, after the choice, by the generic call's own inference, which reports its usual errors for the chosen candidate.

Explicit type arguments are substituted before the test. The expected type of the call takes no part in the choice, as in Kotlin; it reaches the chosen candidate's inference.

- *Compile time:* `O(size of P)` per candidate and alone argument, with no allocation for a non-generic `P`.
- *Rejected:* running the generic inference per candidate (unknowns cloned and solved `|U|` times) to reject a candidate whose type arguments conflict: the shape test rejects every case the toolkit has, and a conflict is reported on the candidate chosen.

### D6. The most specific candidate

Among the candidates of the winning level (D8) that accept every argument, `c1` is **at least as specific** as `c2` when, for every written argument that is not a lambda or `null`, `c1`'s parameter type is `c2`'s, or is assignable to it, or `c2`'s is a type parameter. An integer literal prefers `Int`, then `Long`. The choice is the candidate at least as specific as every other and not equalled by another; ties are broken, in order, by:

1. a candidate that is not generic before one that is;
2. the fewest parameters left to their defaults;
3. no `vararg` before a `vararg`.

One scan finds the best candidate and a second verifies it against the others: `O(|U| × arguments)`. If none wins, lambdas may decide (D7); else it is `AmbiguousOverload` (`E4041`).

This gives Compose's `padding` its Kotlin meaning: `padding(8.dp)` is `padding(all)` over the two candidates that would default the rest, `padding(8.dp, 4.dp)` is `padding(horizontal, vertical)`, `padding(top = 4.dp)` has one candidate by shape.

- *Rejected:* Kotlin's full rule, which compares candidates by a second overload resolution of one against the other's parameter types: it gives the same answers without generic bounds and use-site variance, which Prism lacks.

### D7. Lambdas

A lambda takes no part in D5 and D6 beyond its shape. When one candidate is most specific without it, the lambda is checked against that candidate's parameter type, once.

When several candidates remain and they all give the call's first lambda the **same parameter types** (after the receiver and the arguments checked so far have fixed the type parameters those types mention), the lambda is checked once with those parameter types and no expected result. The candidates whose parameter's result type accepts the lambda's result remain, and D6 is applied once more with that result type as an argument's type. This is how `xs.sumOf { it.price }` picks the `Double` overload. The lambda's node is then an alone argument, fitted to the chosen function type, which converts in place.

In every other case the call is `E4041`, whose help says to write the lambda's parameter types (D11) or a type argument.

- *Compile time:* the lambda's body is checked once in every case. Knowing that the remaining candidates agree on its parameter types costs, for a generic candidate, one matching of its receiver and argument types against its signature, with nothing checked.
- *Rejected:* checking the lambda against each remaining candidate (a body checked `k` times, with nested lambdas `k^depth`).

### D8. Levels

Candidates are grouped by the level that declares them, in the order names resolve: today the file's own declarations, then its imports; with `packages-and-imports`, explicit imports, the package (the file's own first), star and path imports, the defaults. **The first level that has a candidate accepting the shape and the argument types gives the call its candidates**; later levels are not consulted. Arguments are still checked once: the alone arguments' types are computed before any level is tried, and the agreed road looks at `U`, which spans all levels.

Within a level, candidates of several files compete by D6. Two of them with equal parameter types that both accept the call are `E4012`, naming the files, as two imports of one name are today.

This changes two existing answers, both towards Kotlin: `helper(1)` in a file that declares `fun helper(x: String)` and imports `fun helper(x: Int)` now calls the import; and two imports exporting `helper(x: Int)` and `helper(x: String)` are no longer ambiguous for `helper("s")`.

- *Compile time:* one lookup per level; the type tests of one level at a time.
- *Rejected:* one flat candidate set across levels (a new library function could silently capture a call of the file's own function).

### D9. Extensions, contexts and operators

- **Receiver.** The receiver is read once, as today, and the first of its `&`, `Heap` and `Rc` layers whose type constructor has an extension of the name gives the candidates; that rule uses no argument and does not change. An intrinsic member still comes before every extension.
- **Context.** Within a level, the existing rule picks the context first (the one a candidate of the call's context matches, else none; `E4034` if neither exists), and the overloads of that context are the level's candidates. A context is not a parameter type.
- **`receiver_matches`** is tested per candidate, as part of the shape, so `Box<Int>.inc` is not a candidate for a `Box<String>`.
- **Operators.** An operator use is a call (`operators`), whose operands are already inferred when the function is looked up: they are alone arguments. `a * 2` and `a * 2.0` pick `times(Int)` and `times(Double)`. Built-in operators still come first, and `equals` stays one function per type.
- **Implicit `this`.** `name(…)` in an extension body is still a call on `this` when `this` has a field or an extension of the name, by name, as today; packet 8 replaces that rule with Kotlin's.

### D10. An overloaded name as a value

A name that binds a set, read as a value, is the candidate whose function type is the expected type or converts to it in place (`type-system`, "Function Values Convert Only Without Changing Representation"). With no expected function type, or with several or no such candidates, it is `E4041`, whose help says to write the function type. A name bound once is read as today.

### D11. Lambda parameter types

`{ x: Int, name: String -> … }`: a lambda parameter may write its type, as in Kotlin, each parameter on its own (`{ a: Int, b -> … }`). `ClosureParameter` gains an optional type. The parser recognizes a header when the names after `{` are followed by `->`, as today, or by `:`; no statement begins with a name and a colon.

- With an expected function type, a written type must be the expected parameter's type (`E4002` at the type otherwise).
- Without one, a lambda whose parameters are all typed has a type, where it was `E4013`.
- In an overloaded call, written types are part of the lambda's shape (D3), so they choose between candidates that differ in the lambda's parameters: this is what `E4041` asks for.

- *Compile time:* one token of lookahead; a type lowered per written parameter.
- *Rejected:* leaving the error's advice to "write a type argument" alone: for two non-generic candidates taking `(Int) -> Unit` and `(String) -> Unit` there is no type argument to write.

### D12. The ABI

An exported function is already recorded with its name, receiver, context and parameters. What changes:

- the hash orders the functions of one name, receiver and context by their parameter types, so that reordering overloads never changes it;
- `prism abi` prints every overload, in that order;
- nothing else: no flag says "overloaded", because an importer sees every exported function of the name and D13's rule is a function of that list.

A private overload is not in the ABI, as any private function.

- *Compile time:* a sort key a few types longer for names declared several times.

### D13. Paths and symbols

`DeclarationPath` gains `signature: Option<Signature>`, the parameter types of D1. It is set by one rule:

> A function that other files can see carries its signature when another function they can see shares its name, receiver constructor and context in its file. A private function carries it when any other function of its file does.

So `main::area` stays `main::area` while `area` is declared once, and the two overloads of a name are `main::area(Double)` and `main::area(Shape)`: `Display` writes the types as it writes a receiver, and `prism_codegen::symbols::function_symbol` as the ABI writes them, nominal types with their module (`main::area(main::Shape)`), a `vararg` parameter as `vararg E`. Everything derived from a path follows without a rule of its own: `#default(p)` generators, `#closure<i>`, `#restart`, `#slot`, instance names, group keys, `--explain-cache` and plan displays.

The rule is stated per visibility class so that the symbol of an exported function depends on exported declarations only: adding a private `area(String)` beside a public `area(Double)` gives the private one a signature and leaves the public symbol, and the ABI hash, alone. An importer computes the same answer from the ABI.

A struct's constructor has no code of its own; its path (`<module>::<Struct>`, which names the generators of its field defaults) carries no signature, and a function named like the struct always does.

- *Compile time:* a counter per name while declarations are registered; a few more bytes per symbol of an overloaded name.
- *Rejected:*
  - *The signature in every path* (`main::area(Double)` for every function). Uniform, but every symbol, slot and group key of every program would change, and so would hot reload's best property: today a composable keeps its slot and its groups when its parameter list is edited, and with the signature in the key, adding a parameter to any composable would reset the state under it.
  - *An ordinal* (`main::area#1`): reordering declarations would swap slots and keys.
  - *A hash of the types*: unreadable in dumps and reload messages, for no saving.

### D14. Hot reload

A slot belongs to a symbol and records the contract of its code (`hot-reload`); neither rule changes. For an overload:

- editing its body repoints its slot;
- changing its result type gives its symbol a new slot, reported as a changed signature, as today;
- changing a parameter type removes one symbol and adds another: the old slot keeps its code for running frames, as a removed declaration's does, and the files that call it are re-checked and call the new one.

When a reload makes a name overloaded, or leaves a single declaration of a name that was, the symbols of that name change (`main::step` to `main::step(Int)`). The reload reports it once (`reload: main::step is now main::step(Int); code already running keeps calling its previous version`), and a composable of that name gets new group keys, so its state is reset at that reload, as for a renamed composable.

- *Rejected:* carrying a slot over when the parameter types did not change across such a rename: a rule in the linker for an edit made once per name, whose effect (one state reset) is what renaming costs.

### D15. Inference on demand

An unannotated private function's return type is inferred the first time it is used (`InferenceKey::Declaration`). The key gains the overload's index in its set. Choosing an overload never needs a return type, because parameter types are always written, so inference order stays independent of declaration order; the chosen overload's type is then inferred as today. The polymorphic-recursion check names generics by their path, which now tells overloads apart.

### D16. Errors

| Code | Change |
|---|---|
| `E4010` `DuplicateSymbol` | Two functions of one file are duplicates only with equal parameter types (D1); the message shows both signatures. Unchanged for values, types, fields, variants, type parameters, and a function against a value or an enum. |
| `E4041` `AmbiguousOverload` | New. A call that several candidates accept, none most specific (D6, D7), or an overloaded name read as a value that its expected type does not select (D10). Lists the candidates left, at most four, and says what to write: a named argument, a type argument, the lambda's parameter types, or the function type. |
| `E4004` | Also a call that no candidate of an overloaded name accepts: `none of the 4 overloads of 'padding' accepts these arguments`, with one note per candidate (at most four) giving its signature and the first argument or shape that it refuses. Computed on the error path. A name declared once keeps its messages. |
| `E4012` `AmbiguousImport` | Two files of one level declare functions of equal parameter types that the call fits. No longer reported for two imports whose functions differ in the types the call gives. |
| `E4013` | Also an alone argument that needs its expected type (a generic call, a payload-free generic variant) in an overloaded call whose candidates disagree on it; help says to write the type argument. |

No message uses the words candidate set, applicable or specificity without saying what the user wrote: they name the functions.

### D17. The toolkit as the test

The toolkit keeps its signatures until `toolkit-as-compose`. This change proves the shapes in fixtures that declare them locally:

| Compose | What it exercises |
|---|---|
| `Modifier.padding(all)`, `(horizontal, vertical)`, `(start, top, end, bottom)`, `(paddingValues)` | defaults, named arguments, the fewest-defaults rule, a different type |
| `Text(text: String, …)`, `Text(text: AnnotatedString, …)` | one differing parameter among agreed ones |
| `items(count: Int, itemContent)`, `items(items: List<T>, itemContent)` | a generic candidate, a lambda checked after the choice |
| `Color(value)` (constructor), `Color(red, green, blue)`, `Color(red, green, blue, alpha)` | a constructor among functions, count |
| `sumOf { }` over `Int` and `Double` | the lambda's result type |
| `Offset * Float`, `Offset * Int` | operators |

### D18. Timing shapes

Three shapes in `crates/prism-cli/tests/compile_timing.rs`:

- `overload-sets` (256, 1,024, 4,096 calls): one name with 16 overloads, over 12 struct types and 4 counts, with defaults; each call has an agreed argument, an alone argument that selects the overload, and a named argument. The `type` stage must grow near-linearly with the calls, and the debug counter must show each argument checked once.
- `overload-lambdas` (256, 1,024, 4,096 calls): an extension with 16 overloads, each taking a trailing lambda, a quarter of the calls choosing between two candidates by the lambda's result. Each lambda body nests one more overloaded call, so a lambda checked per candidate would show as `2^depth`.
- `overload-widths` (16, 64, 256 overloads, 1,024 calls each): the cost of a call in the number of candidates, which must grow no faster than the candidates.

`many-functions`, `generic-call-sites` and `operator-uses` are measured before and after: a name declared once must cost what it cost.

### D19. Order

Each group is one commit with `cargo test --workspace` green.

1. **Reconcile.**
2. **Paths and symbols**: `Signature` on `DeclarationPath`, its display, symbols, the ABI's ordering and text. Nothing sets a signature yet; no behaviour changes.
3. **Declarations**: D1, D2 and D15: sets in scopes, extension tables and imports; `E4010` narrowed; signatures set by D13's rule. Calls of a set resolve only when one candidate accepts the shape; any other call of a set is `E4041` for one group.
4. **Resolution**: `bind_arguments`, the three roads, D5 and D6, levels, extensions, operators, `E4041`, `E4004`'s list.
5. **Lambdas**: D7 and D11 (syntax, formatter, checker).
6. **Values, constructors and the toolkit's shapes**: D10, a struct's constructor as a candidate, the fixtures of D17.
7. **Hot reload**: D14's report, the watch fixtures.
8. **Timing.**
9. **Documents and final checks.**

## Risks / Trade-offs

- [A call that worked resolves elsewhere] → only through D8's two changes, both listed with their scenarios; a file with one candidate per name takes today's path, which the unchanged corpus verifies.
- [An argument is checked twice on some path] → the debug counter test, and the roads are states of one enum, so a node cannot be both alone and agreed.
- [Alone arguments lose expected types where Kotlin infers] → the agreed road covers parameters the candidates share; the error says what to write; the blind porting test (`porting-test`) will count how often it is hit.
- [`smart-casts` relies on arguments being checked in source order] → they are, lambdas aside, as for generic calls today.
- [`packages-and-imports` changes levels and `E1009` under this packet, or the reverse] → D8 is written for both; the second applied reconciles: with packages, two files of a package declaring functions of one name are no longer `E1009` unless their parameter types are equal, which is found where both are candidates (`E4012`).
- [`numeric-tower` changes literal typing] → D3 and D6 state the literal rules; whichever lands second adds the literal's deferred road and its fixture.
- [Symbols of a name change when it becomes overloaded] → D14; cache keys already cover it, since the file's ABI hash or source changed.
- [The single-candidate path and the overloaded path drift apart] → the overloaded path ends in the single-candidate path for the chosen candidate, with nodes handed over; there is one place that builds a call.

## Migration Plan

D19 is the plan. Group 3 is where `E4010` is narrowed; between groups 3 and 4 a call of an overloaded name with several shape candidates is rejected, never mis-resolved. A group reverts as one commit.

Entries worth adding to `docs/decision-log.md`, for the orchestrator: a function's symbol holds its parameter types only when its name is overloaded (hard to reverse once ahead-of-time symbols and saved compositions exist); an argument whose candidates disagree is typed without its expected type (it changes what users write, in the cases D4 names).

## Open Questions

- Whether a function may share its name with an enum or a `val` (Kotlin allows a property and a function of one name): for `classes`, with companion objects.
- Whether `receiver_matches` should let overloads differ by the receiver's type arguments (`Box<Int>.sum()` beside `Box<Double>.sum()`): for `generics-surface`.
