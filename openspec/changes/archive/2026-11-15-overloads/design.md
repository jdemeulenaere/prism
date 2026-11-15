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
- **`packages-and-imports` was implemented, then archived while this change was applied.** A file's scope has four import levels in `ScopeStack` (`ImportLevel`: package imports of the name, the package's other files, star and path imports, defaults), the file's own declarations coming after the first. D8's levels are therefore five: the file's package imports of the name, the file, its package's other files, its star and path imports, the default imports. A declaration's identity is still its file, so candidates of one level from several files are told apart by module, as D8 says. `E4014` is retired, and a file is given only the declarations of the names it mentions (`ingest_candidates`), every overload of a mentioned name among them, since the ABI indexes its symbols by name. The three MODIFIED blocks whose requirement that packet also modifies ("Ambiguous Imported Names Rejected at Use", "Extensions Resolve Through the File and Its Imports", "Context Extensions Resolve Layer by Layer") are re-based on that packet's text, which is the main spec's since its archive, and a MODIFIED block is added for its requirement "Two Files of a Package Do Not Declare One Name" (`package-resolution`): two files of a package may declare functions of one name, or extensions of one name and receiver, and equal parameter types are `E4012` at a call both accept. After the last rebase (on `main` at 0fd7e7e4, with `packages-and-imports`, `smart-casts` and `uniform-words` archived) every MODIFIED block differs from the main requirement only in the scenarios this change means to change or add, and `openspec validate overloads --strict` prints no error and no INFO line.
- **`public-by-default` is withdrawn (D-012).** Declarations stay private by default, which this change relies on nowhere: its rule for symbols is stated per visibility class (D13).
- **`smart-casts` has landed.** The three roads keep its facts in source order: an agreed or alone argument is checked where it is written, before the next one, and a deferred lambda or `null` gives no fact (a lambda's body is entered through `enter_lambda`, as for a generic call's deferred closures). `infer_declared_read` (a place lent to `&T?`) is used for an alone argument when a candidate lends it a nullable.
- **`kotlin-spellings` has landed**: `@Composable` lambdas (`Expr::is_composable_lambda`) and `Boolean`; nothing here depends on them beyond the lambda's shape test reading the candidate's function type.
- **`numeric-tower` has not landed.** The integer literal's deferred road (D3, D4, D6) is not implemented: a literal is an `Int`, typed alone. `ROADMAP.md` gets a line for `numeric-tower` to add the road, the scenario "An integer literal among overloads" and its fixture.
- **`uniform-words` reserves `E4039` and `smart-casts` took `E4040`**: `E4041` is still the next free code.
- **Extensions of member files** (`kotlin/Strings.prism` and the like) are members of their built-in receiver types (`TypeChecker::members`), one per receiver and name. They are not overloaded by this change: the library's own overloads are `stdlib-core`'s.

### Reconciliation with the restore of explicit file imports (D-013, the user's decision, relayed by the orchestrator on 2026-11-15)

The user decided to restore Prism's original imports: a file imports the files it depends on (`import /prism/compose/material3` root-anchored, `import model` for a sibling), with no implicit visibility between the files of a directory, no dotted `import a.b.C` and no default imports. A packet `explicit-file-imports` will remove the package semantics of `packages-and-imports`. This change is made compatible with it now:

- **The rule (D8), restated.** The candidates of an overloaded name are the declarations of that name in the file and in the files it imports: two groups, the file's own first. That is the rule D8 was written with ("today the file's own declarations, then its imports"); the five levels above are what `main` has until the restore, and the delta spec states the rule without naming them ("The First Level That Accepts a Call Wins").
- **Fixtures and documents** use the original syntax only and import everything they use from another file: `import /prism/core` for `println`, `import /prism/collections` for `listOf` and the list helpers, `import /a/lib` for a file of the case, `import a` for a sibling. No fixture of this change relies on a default import, on a dotted import or on the files of a directory seeing each other; the new timing shapes and the tests' sources import `/prism/core` too.
- **Where the code touches the machinery to be removed**, each in one place, for the restore packet to replace:
  - `ScopeStack::callables` and `level_callables` (`scope.rs`) walk the import levels of `ScopeStack::imports` and number them (`Callable::level`, `OWN_LEVEL`). With one import layer they become "the file, then its imports", and `Callable::level` two values.
  - `TypeChecker::extension_layers` (`checker/extensions.rs`) lists the layers of extensions in the same order; `extension_candidates` and `overloaded_lookup` read only it.
  - `same_declaration` (`scope.rs`), `same_extension` and `imported_elsewhere` (`checker/extensions.rs`), and the `elsewhere` test of `define_import_at`, exist only because a file can reach the scope at two levels today (a path import and a default import). With one import per file they can go, with the scenario "A declaration reached at two levels is one candidate", whose fixture stays a plain positive case.
  - `abi_overloaded` (`checker/imports.rs`) asks the ABI's index of names (`FileAbi::symbols_named`) whether a function shares its name. Without that index it needs one pass over the ABI's symbols per file, kept per ingested ABI.
  - `ingest_candidates` gives a file every overload of a name it mentions, because the ABI's index is by name; `ingest_file_abi`, the path of a root-anchored or sibling import, gives every symbol and needs nothing of it.
  - The package index (`crates/prism-resolver/src/index.rs`) no longer reports `E1009` for functions of one name, or extensions of one name and receiver, in two files of a directory, with its tests in `resolver_tests.rs` and the comment of `watch_session_tests.rs`; the MODIFIED block of `package-resolution` and the fixtures `package-resolution/functions-of-one-name-in-two-files--*` go with that requirement when the restore removes it. Their programs import the two files as siblings, so they stay valid cases of "Using a name exported by two imports".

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

## As implemented (2026-11-15)

Where the code departs from the decisions above, and what was measured.

### Departures

- **D2: the set is beside the binding, not a `SymbolKind`.** The first function of a name is its binding, as for a name declared once, and the others are in `ScopeStack::more_functions`; an import level keeps every function a file gives under a name. `ScopeStack::overloaded` holds the names with several callables over every level, and one test of it, which hashes nothing while it is empty, is all a call of any other name pays. *Rejected:* `SymbolKind::Overloads`, which every exhaustive match on `SymbolKind` would have had to learn. Extensions have the same shape: `ExtensionsOfName` keeps several per file and context, `TypeChecker::overloaded_extensions` holds the receivers and names with several over every layer, and `ExtensionLookup::Overloaded` sends their calls to `overloads::choose_extension`.
- **D3 and task 4.1: a second binder.** `overloads::bind_arguments` binds a call's shape to a candidate without checking; `check_call_arguments_with` is untouched, so that no message of a name declared once could change. `a_call_binds_among_overloads_as_it_binds_alone` holds the two to the same answers over 144 pairs of signature and call. Merging them is in `ROADMAP.md`.
- **D4: the candidates narrow as the arguments are checked.** The design computed the candidates of the call's shape once and looked for a type they all agree on. The implementation drops, after each argument typed alone, the candidates its type does not fit, so the agreed road looks at the candidates left: in `Icon(Icons.Default.Info, contentDescription = null)` the second argument is checked against the one candidate the first left, and `log(1, missing)` reports `missing` once, against `String`. The order stays the source's, and the cost the same (one type test per candidate and alone argument). *Compile time:* the candidates are listed again from the scopes after each argument instead of being cloned per call; once one is left its parameter types are kept and nothing is listed again.
- **D4: one candidate of the call's shape.** It is called by the path of a name declared once, as designed. What that path then refuses (an argument's type, a binding error) is turned into the error that lists the overloads (`E4004`, D16), on the error path, so that `area("x")` lists `area(Double)` and `area(Double, Double)` as the scenario asks.
- **D5: generic candidates by shape.** `has_shape` looks through references on both sides, through a nullable pattern, and into `List`, `Heap`, `Rc`, struct and enum arguments; a function type is accepted by its parameter count. Explicit type arguments filter by their number only.
- **D7.** The lambda's parameter types are compared after replacing the type parameters that an extension's receiver fixes; type parameters fixed only by other arguments leave the call ambiguous (`E4041`).
- **D8.** Five levels (see Reconciliation). A level that binds the name to a value or an enum ends the list of candidates. A declaration that several levels give is one candidate, at the first of them: a library file imported by its path is also a default import, and counting `listOf` twice made every call of it an overloaded one, whose arguments lost their expected type (`val xs: List<Option<Int>> = listOf(Option.None)` was `E4013`). The corpus had no such case; `type-system/a-declaration-reached-at-two-levels-is-one-candidate` is the regression fixture.
- **D9: an operator use chooses among the functions declared `operator` only.** A function of the convention's name that is not marked is no candidate of `a * b`, and is one of `a.times(b)`. With one operator function among them the use calls it; with none it is the `E4002` that says to mark one.
- **D10.** An overloaded name is selected by its expected function type where it is checked against one; passed to a reference parameter of function type it is `E4041`.
- **D13: a function named like a struct of its file always carries its parameter types**, because the constructor's path `<module>::<Struct>` names the generators of the field defaults (`#default(field)`), which a function's own (`#default(parameter)`) would collide with. An importer knows it from the exported struct, so a function that other files see must not share its name with a private struct (`E4010`, `MoreVisibleThanStruct`).
- **D14: the pairing is by contract.** The linker pairs `m::step` with `m::step(Int)` when the new symbol has no code yet, the old one is no longer defined by the reload and their slot contracts (parameter and result fingerprints) are equal. A name that goes back to one declaration after its plain symbol already had code in the session repoints that slot and says nothing.
- **Hot reload and state.** A composable whose name becomes overloaded gets new group keys once, at that reload, and its state is reset there; the reloads after it keep it (`hot-reload/a-name-that-becomes-overloaded--a-composable-s-state-is-reset-once`). One more consequence of D13 to know: while a composable's name *is* overloaded, editing its parameter types renames it again, so its state is reset at each such edit, where a composable of a name declared once keeps its state when its parameter list changes.
- **`E1009`.** The package index no longer reports two files declaring functions of one name, or extensions of one name, receiver and context: an outline holds no parameter type, so equal parameter types are found where a call fits both (`E4012`). An extension function and an extension property of one name in two files are found the same way.
- **Not done:** the integer literal's road (`numeric-tower` has not landed); overloads of the members that member files declare on built-in types; `invoke` operators overloaded on their parameters are resolved as any extension, with no fixture.
- **Commits.** Groups 3 and 4 are one commit: between them a call of a set with several shape candidates would have been rejected, and the corpus could not have been kept green without writing the intermediate rule's fixtures.

### How often an argument typed alone needs its type (D4)

The six Kotlin samples of the user-code study (`docs/design/studies/user-code-samples/*.kt`, 1,269 lines) call names that Compose or the Kotlin library overloads about 110 times: `Text` 39, `padding` 15, `Icon` 5, `IconButton` 5, `listOf` 4, `TopAppBar`, `Scaffold`, `Button` 4 each, `items` 3, `OutlinedTextField` 3, and a dozen others. Their arguments are string literals and templates, names and field paths, `N.dp`, `MaterialTheme` values, `Icons` values and lambdas. None is a call that needs its expected type (`emptyList()`, a payload-free generic variant) where the overloads disagree, so none would be `E4013`. The shapes are fixtures: `execution/compose-s-overload-shapes` and `execution/compose-s-overload-shapes--text-items-and-icons`.

`items(emptyList())` is not a cost of overloading: with `items(items: List<T>, …)` declared alone, one-pass inference already cannot solve `T` from the argument (`surface.md` §2). The cases overloading adds are a non-generic parameter that would have given the argument its type, beside an overload that gives it another (`take(Option.None)`), and the one-element form of a `vararg` family whose element is a generic call or a lambda (`mapOf("k" to { … })` beside `mapOf(vararg pairs)`).

*Using the common shape of the candidates' parameter types as the expected type* does not help the first kind (`Option<Int>` and `Int` share nothing), and would help the second (both candidates give `Pair<K, V>`), at the price of an expected type with holes, which the inference has no notion of (`Unknowns::match_exact` takes whole types). It was not built: the narrowing above removes the common cases at no cost, and the library can avoid the second kind by declaring only the `vararg` form (a Kotlin one-element overload exists to avoid an array on the JVM). Both are in `ROADMAP.md`, with the count to take in the blind porting test.

### Measurements

Release build, the reference machine under load from other agents' builds (load average 7 to 30), best of at least five runs per program; the `type` stage in ms at 256, 1,024 and 4,096. "Before" is `main` at the commit this branch is rebased on (0fd7e7e4 and its documents-only successor), two runs; "after" is the head of this change.

| Shape | Before (two runs) | After |
|---|---|---|
| `many-functions` | 0.8, 3.1, 14.2 and 0.9, 3.1, 14.8 | 0.8, 3.2, 14.7 |
| `generic-call-sites` | 0.6, 2.2, 8.8 and 0.6, 2.2, 9.1 | 0.6, 2.1, 8.7 |
| `operator-uses` | 11.0, 45.1, 198.4 and 11.3, 45.9, 198.0 | 10.4, 41.2, 179.2 |
| `ui-calls` | 4.7, 18.3, 76.4 and 4.6, 18.5, 75.4 | 4.7, 18.3, 77.7 |
| `context-overloads` | 3.9, 19.3, 116.5 (before the last rebase) | 4.0, 19.2, 120.0 |

Programs with no overloads are within the noise of two runs (`ui-calls` at 4,096 is 2% above the mean of the two, with its other stages moving as much between runs). `operator-uses` is about 10% faster: a call of the file's own extension no longer looks the extension up again when no declaration of the file waits for inference. `context-overloads`, whose extensions share a receiver and a name, grows faster than its size before and after (x5 to x6 per x4), which is not this change's.

What measuring found and removed, each a cost that the shapes without overloads would have paid: a pass over every pair of extension and context of a name (`context-overloads` 4.6, 34.4, 577.8); a list built and a struct looked up for every function declaration (`many-functions` +20% in one run); a hash of the receiver and name for every method call once any extension name was overloaded, which the toolkit's context extensions make true of every UI program; a lookup for every identifier read once any name was overloaded; and, for overloaded calls, the candidates listed again for each argument after one was left, the key of an intrinsic built per candidate, and every candidate compared with every other for a declaration given twice.

| New shape | `type` in ms | Growth |
|---|---|---|
| `overload-sets` (256, 1,024, 4,096 calls of a name with 16 overloads) | 2.8, 10.4, 43.0 | x3.98 per x4 |
| `overload-lambdas` (calls nested in trailing lambdas, a quarter chosen by the lambda's result) | 4.3, 16.8, 69.3 | x4.04 per x4 |
| `overload-widths` (1,024 calls of a name with 16, 64, 256 overloads) | 11.6, 30.5, 100.6 | x2.94 per x4 |

The whole suite under `PRISM_ASSERT_TIMING=1`, on the same loaded machine, at the commit before the last two rebases: the three new shapes within their bound; five other shapes (`composable-lambdas`, `library-state-uses`, `durable-arguments`, `kept-callbacks`, `kotlin-spellings`) failed in the full run, on stages this change does not touch among others (`lex` x9.8, `clif` x30.5), and passed when run again alone. The shapes of the tables above were run again at the head.

An overloaded call with 16 candidates costs about 10 µs in the type checker, three times a call of `many-functions`. Each argument is checked once: the debug counter of `overloads::counted` panics otherwise, over the fixture corpus and the tests of `crates/prism-typechecker/tests/overload_tests.rs`.

## Review (2026-11-15)

A fresh reviewer probed the change with about fifty small programs, a generator and watch sessions, before archiving it. What it found and fixed, each with a fixture:

- **R1. Accessors overloaded on their indices could not have their `mut` forms.** `check_accessor_pair` took the first accessor of the other mode, not the one of equal parameter types (task 3.2), so `get(i)` beside `get(row, column)`, each with its `mut` accessor, was `E4035`, and so was a shared `get` of other indices that needs no `mut` one. A `mut` accessor now pairs with the shared one of its parameter types, and one that no shared accessor pairs with is `E4035` when the type has shared ones, found once every extension of the file is registered (`check_unpaired_accessors`), so that the order of the declarations does not matter. Overloaded `set` and `invoke` had no fixture and were right. *Compile time:* one pass over the file's `mut` accessors.
- **R2. The parameters of lambdas and of `null` took no part in the most-specific rule** (D6 said so), which chose silently where Kotlin reports an ambiguity: `on(1) { 3 }` for `on(x: Int, f: (Int) -> Int)` beside `on(x: Int?, f: (&String) -> Int)` called the first, the lambda getting an `Int`. Every written argument's parameter now counts: `null`'s by its type (`top(null)` chooses `top(Int?)` over `top(Any?)`, which was `E4041`), and a lambda's by the parameter types its function type gives it, more specific when they accept the other's, as Kotlin's function subtyping reads. The result of the function type is still left to the lambda's own result (D7), which Kotlin does only for functions it annotates. *Rejected:* comparing whole function types, results included, which would choose `twice(f: () -> Int)` over `twice(f: () -> Int?)` before the lambda is seen. *Compile time:* the same comparisons, over all the arguments.
- **R3. A generic candidate made a call ambiguous that the `generics` delta, and Kotlin, give to the function that is not generic.** D6 preferred a function that is not generic only between candidates equally specific. When no candidate is most specific and some are not generic, the most specific of those is now chosen whatever the generic ones take (Kotlin's second pass): `deep(Box(listOf(1)), 1)` for `<T> deep(Box<List<T>>, Int)` beside `deep(Box<List<Int>>, Int?)`. *Compile time:* a second scan of the candidates, only for a call that would have been `E4041`.
- **R4. An inner call's error was shown as the outer call's.** `finish_overloaded_call` took the first `E4004` at an argument's span for the call's own, and an argument passed by position that is itself a call reports its binding at that span: `area(inner())`, with `inner` missing an argument, said that no overload of `area` accepts these arguments. Only an error of the call itself is rewritten now. The help of an argument typed alone is likewise kept for the argument's own `E4013`.
- **R5. An argument stayed in the table of watched arguments** when a compound assignment chose an overloaded operator function and then did not call it (a consuming one whose target cannot be moved, one that is not visible): the key is an address on the stack, so the next expression checked twice there would have panicked in a debug build. `forget_arguments` empties the three tables on those paths, and a debug assertion at the end of `check_module` holds them empty, over every fixture, erroneous ones included.

What the review checked and found right:

- **The two binders agree.** `generated_calls_bind_among_overloads_as_they_bind_alone` generates signatures and calls (named arguments in any order and among the positional ones, defaults, a `vararg`'s elements and spreads, trailing lambdas, then one change in two calls of five) and checks each call against the function alone and beside a twin with the same shape and other types: 40,000 seeds, 107,161 calls accepted alike with the same nodes and each argument checked once, 53,194 rejected alike. Breaking one comparison of `bind_arguments` fails it at seed 1.
- **Moves and borrows.** An argument moved or lent on each road is moved or lent once (`execution/arguments-are-evaluated-once--moves-borrows-and-boxes`, under the allocation check), a use after the move is `E5001` and a move of a lent argument `E5005`, as for a name declared once.
- **`has_shape`.** A generic candidate accepted by shape never beats a function that is not generic and accepts the call; when it is the only one left and its type arguments conflict, the error is the generic call's own (`E4004` at the argument).
- **The debug counter** is compiled in every debug build, which the fixtures and the tests run, and wraps every entry by which an argument is checked (`check_expr`, `infer_expr_expecting`, `infer_declared_read`, the deferred closure of a generic call and the lambda that decides); spreads and `vararg` elements are arguments of their own, and a default is no argument: its generator is checked once, with its declaration.
- **Composables.** Each overload has its own groups, remembered values and skipping (`execution/compose-s-overload-shapes--composables`).
- **Hot reload.** As the implementer reported: a composable whose name becomes overloaded has its state made again once; while overloaded, editing its parameter types makes it another function, whose state is made again, the other overloads keeping theirs (`hot-reload/editing-an-overload-s-parameter-types`); a body edit of one overload resets nothing (`hot-reload/editing-one-overload-s-body--a-composable-keeps-its-state`). A reload with an erroneous overloaded call is not applied and the fix after it is.
- **The cache.** A private overload added to an imported file re-checks that file alone, the importer's cached code still calling the exported function's slot; exporting it re-checks the importer; reordering the overloads re-checks nothing else; each earlier state is found again in the cache.

Differences from Kotlin that stay, each an error or more lenient, none a silent other choice:

- An argument typed alone loses its expected type (D4). It also covers a name of several functions passed to an overloaded call whose candidates give it different function types (`apply(twice, 5)` is `E4041`, where Kotlin resolves `::twice` against each candidate): with callable references (packet 10).
- A function of the file named like `print`, `println` or `remember` hides the library's instead of overloading it, since those are typed by a rule: until `stdlib-core` writes them in Prism.
- A lambda's result chooses between candidates that give it the same parameter types (D7); Kotlin does so only under `@OverloadResolutionByLambdaReturnType` and reports the rest as ambiguous.
- The file's own functions come before the imports' (D8).

One risk outside this change: `is` gives no fact yet, so `if (x is Int) show(x)` for an `x: Any` calls `show(Any)` where Kotlin calls `show(Int)`. Without overloading that program did not compile; with it, it runs the other function. `ROADMAP.md` puts type facts before the first port that relies on them.

### Measurements of the review

Release builds of `compile_timing` at the commit before the change (cb1a0f31) and at the reviewed head, run in turn three times on the reference machine while other agents built (load average 9 to 22); the `type` stage in ms at 256, 1,024 and 4,096, the fastest of the three rounds.

| Shape | Before | After |
|---|---|---|
| `many-functions` | 0.8, 3.1, 13.7 | 0.8, 3.1, 14.3 |
| `generic-call-sites` | 0.6, 2.1, 8.7 | 0.6, 2.1, 8.6 |
| `operator-uses` | 11.3, 46.3, 195.6 | 10.0, 40.8, 176.8 |
| `ui-calls` | 4.6, 18.5, 77.0 | 4.7, 18.3, 76.0 |
| `context-overloads` | 3.8, 18.9, 117.4 | 3.9, 18.7, 113.0 |

Programs with no overloads cost what they cost: `many-functions` at 4,096 ran 13.7 to 15.5 before and 14.3 to 15.3 after over the rounds, and `operator-uses` is 10% faster, as the implementer measured.

The whole suite under `PRISM_ASSERT_TIMING=1` at the reviewed head, load average 7 rising to 20 during the run: the three shapes of the change hold their bound (`overload-sets` 2.8, 11.1, 43.3 ms, x3.96 per x4; `overload-lambdas` 4.3, 16.9, 69.1 ms, x4.02 per x4; `overload-widths` 11.6, 30.1, 100.3 ms for 16, 64 and 256 overloads, x2.94 per x4), and four of the five tests pass. `every_stage_compiles_in_linear_time` failed in that run on two shapes this change does not touch, in stages after the type checker (`when-patterns`: `borrow` x7.25 per x4; `word-coercions`: `borrow`, `lower` and `clif`), and both passed when run again alone (`when-patterns` `borrow` x4.72, `word-coercions` at most x4.48).

## Open Questions

- Whether a function may share its name with an enum or a `val` (Kotlin allows a property and a function of one name): for `classes`, with companion objects.
- Whether `receiver_matches` should let overloads differ by the receiver's type arguments (`Box<Int>.sum()` beside `Box<Double>.sum()`): for `generics-surface`.
