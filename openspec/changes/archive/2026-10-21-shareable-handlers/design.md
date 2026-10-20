# Design: shareable-handlers

## Context

See `proposal.md` for motivation. This change implements review items **C1** and **C5**, which the user agreed together on 2026-10-20 (`docs/milestone-2-review-notes.md`, "Candidate improvements"): "handler (`attached`) function values become `Copy` handles into the composition-owned handler table, so they can be forwarded, shared among handlers and captured in content lambdas; environments freed when their group leaves (R1–R3); non-attached function values stay move-only." The same discussion parked C7 for C8, Compose's `value` plus `onValueChange: (T) -> Unit` shape, which relies on this change. Decisions the user took are marked **(user direction 2026-10-20)**; every other decision the user might take differently is **(autonomous)** and logged in `docs/decisions-for-review.md`. Compile speed is a primary criterion (AGENTS.md §5): each decision states its compile-time cost.

**Baseline.** The main specs as of `37038902` (`unit-return-inference` archived: block-bodied functions return `Unit` without `: Unit`, so the examples and the library no longer write it). Every MODIFIED block was copied from the current main text and keeps all of its scenarios; the two ui requirements whose scenarios no longer hold ("Handlers Are Owned by the Nodes That Use Them", "Handler Misuse") are REMOVED and replaced by ADDED ones that keep their surviving scenarios under the same names. `openspec validate shareable-handlers --strict` is clean.

**Reconciliation before applying (task 1.1, 2026-10-20).** Since `37038902` the main specs changed once: `714e71a9` (borrowing zero-sized values) added the code-generation requirement "Borrowing a Value Without a Representation Needs No Storage", which this change does not modify, and `19e2987c` (the `E3001` note's span) changed no spec. Every MODIFIED block was compared with the current main requirement: each keeps all of the main requirement's scenarios, and every main line it leaves out is one this change rewrites on purpose; no ADDED requirement exists in the main specs and every REMOVED one does. Every file and function `tasks.md` names exists. `openspec validate shareable-handlers --strict` is clean with no INFO lines.

Current state (main specs and code):

- **Function values** are 16 bytes, a descriptor and an environment word (code-generation, "Function Values Are a Descriptor and an Environment"), neither `Copy` nor `Clone` (`escaping-closures` D11). A closure never moves its captures (ownership, "A Closure Does Not Move Its Captures").
- **`attached`** (`owned-state` D9) is a parameter kind (`ParameterKind::Attached` in `crates/prism-ast/src/types.rs`, carried in `Type::Fn { kinds }` of `crates/prism-typed-tree/src/types.rs`): the value of an `attached` parameter is an ordinary 16-byte function value with an attached binding, which the borrow checker keeps from escaping (`E5010`, `crates/prism-borrowck/src/escapes.rs`), and closures given to such parameters capture states weakly (D10). Function types convert contravariantly between plain, `attached` and `escaping` parameters in place.
- **The handler table** lives in `prism-ui` (`crates/prism-ui/src/handlers.rs`): `prism_ui_register_*` moves a function value into a *pending* entry; the node whose chain names it *claims* it; a second node gets a duplicate when the environment is keepable, else the misuse `a handler that owns captures that are not Copy was given to two nodes`; unclaimed entries are dropped at the end of the pass; one-word environments are interned so equal handlers built on two passes are one id; `HandlerId.equals` runs `prism_ui_handlers_equal`, which compares environments through their equality entries. Composition contents and side effects are function values moved into `prism-compose` (`RootContent`, `Composer::side_effect`).
- **Kept arguments.** A composable keeps an `escaping` or `attached` argument as a keepable copy (duplicate entry), compared by descriptor and environment equality; one whose closure owns a non-`Copy` capture is not kept and runs its callee in a replaceable group (`crates/prism-compose-transform/src/stability.rs`, `is_keepable`).
- **The gap (C5, `owned-state` Implementation Notes).** `compose fun TodoRow(onRemove: attached () -> Unit) { Row { Button(onClick = onRemove) { } } }` is `E4017`, and `onClick = { onRemove() }` is `E4028`: the content lambda borrows `onRemove` and may run more than once, so it cannot move it out, and an owning closure cannot take a value it does not own. `FilterRow` cannot hand one `onSelect` to three buttons for the same reason (C1). The todo app works around both by passing state objects down (`TodoRow(todo, todos)`, `FilterRow(filter)`).

## Goals / Non-Goals

**Goals:**
- Compose's stateless composables: `TodoRow(todo, onRemove)` forwarding `onRemove` from inside its row's content, `FilterRow(selected, onSelect)` sharing `onSelect` among buttons made in a loop.
- Attached values that copy as freely as `Int`, with no hidden reference counting and no garbage collector: each environment has exactly one owner, a group, a `remember` slot, a temporary or a composition, and is freed exactly once.
- No stale-handler errors in UI code, argued as for state (R1, R2): whoever holds a handle is replaced or removed in the pass that releases it.
- Strong skipping keeps working, and gets cheaper: a callback rebuilt with equal captures is the same handle, compared by one word.
- Zero allocations in steady-state passes that rebuild equal handlers, whatever their environments' sizes.
- Constant compile-time work per attached value and per call; no new analysis pass.

**Non-Goals:**
- Attached values in fields, enum payloads, lists, boxes, states or top-level values (Compose's `data class Action(val label: String, val onClick: () -> Unit)`): a stored handle would outlive its group's knowledge of it. Possible later through a keeper-like owner; a follow-up.
- `attached` written on local declarations (`val onToggle: attached (Bool) -> Unit = { ... }`): locals of attached type exist, but only as copies of attached values (D2).
- Plain function-typed parameters of composables defaulting to `attached` (D1).
- Composable `attached` content (`content: attached compose () -> Unit`) as a keepable parameter of skippable composables; it stays non-keepable as today.
- Forwarding plain content lambdas from inside other content lambdas (`Row(content = content)` inside `Surface { }`, a follow-up of `owned-state` in `ROADMAP.md`): plain function values stay move-only.
- Attached values as `remember` keys (`remember(onClick) { Modifier.clickable(onClick) }`), Compose's way to refresh a remembered value built from a callback; a follow-up (D7).
- C8's toolkit API changes and C7.

## Decisions

### D1. `attached` is part of the function type, and attached function types are `Copy` handles (user direction 2026-10-20 for `Copy` handles; the type-level form autonomous)

`attached` moves from the parameter kind to the function type: `Type::Fn` gains an `attached` flag, and `attached () -> Unit` is a type of its own, rendered as written. A value of it is one word naming a handler-table entry (D12); the type is `Copy` (ownership, "Built-In Copy Types"), so copying a parameter, capturing it in any number of closures and passing it to any number of handlers copies the word. `escaping` stays a parameter kind and plain and `escaping` function values stay move-only, as agreed. The surface syntax does not change: `attached` is still written before a parameter's type, in declarations and in function types (`onRemove: attached () -> Unit`, `r: (attached () -> Unit) -> Unit`, `f: attached (() -> Unit)? = null`, whose type is `(attached () -> Unit)?`); locals and captures get the type by inference. The ABI and formatter print `attached` where they print it today; the ABI hash already covers it (compilation-and-abi, "Attached Parameters and Capture Functions in the ABI").

A composable declares a callback it may forward or share as `onRemove: attached () -> Unit`. This is one word more than Kotlin's `onRemove: () -> Unit`, and the toolkit already writes it (`Button(onClick: attached () -> Unit)`).

**Compile-time cost.** A flag on function types, compared with the other flags; one marker answer more in `TypeTable::is_copy`. No new pass.

Rejected:
- **`attached` as a binding mode only** (the parameter keeps type `() -> Unit` and the binding says "handle"): every copy, capture, local and kept slot would have to carry the mode beside the type, and layouts, contracts and fingerprints are keyed by type.
- **`Copy` function values whose environments are `Copy`** (the option `ROADMAP.md` listed for C1): it would copy environments (a `String` capture cannot be shared at all), duplicate allocations on every copy, and leave every copy's lifetime to its holder, which is the reference-counting question in another form.
- **Plain function-typed parameters of composables attached by default** (closer to Kotlin's spelling): `remember`'s calculation, `Node`'s `update` and layout callbacks are plain lambdas called during the pass, which may borrow locals; making them attached would register them on every pass and forbid borrowing captures, so the toolkit would need the opposite marker. A plain function type would also mean different things in composables and elsewhere. A possible later sugar, for the user to decide (see `decisions-for-review.md`).

### D2. Attached values are made only where an `attached` parameter takes a function value (autonomous)

A closure literal, a named function or variant constructor (its adapter closure), or an owned function value (an `escaping` parameter, a call's result such as `screen(1)`, a moved local) given to an `attached` parameter is *attached* there: the typed tree wraps it in an `attach` coercion (D13) and the value is registered (D4, D8). A function value that may hold a borrow (a plain parameter, a borrowing closure) stays `E5007`, as today. Since `attached` is written only on parameters, these argument positions are the only places a registration happens: a local of attached type is always a copy of an existing attached value (`val again = onClick`), never a new registration. The default value of an `attached` parameter is evaluated by its generator as an owned function value of the plain type and attached at the call, as an argument written there would be, so its registration belongs to the caller's group or statement (scenario "A default value attached at the call").

Closures given to `attached` parameters keep `owned-state` D10: they own their captures, capture state paths through weak handles, and copy `Copy` paths. An attached value they capture is a `Copy` path, copied into the environment as a word.

**Compile-time cost.** One coercion classification per argument at an `attached` parameter, in the existing coercion step (`checker.rs`, `coerce`); the capture pass is unchanged.

Rejected: **`attached` on local declarations** (`val f: attached () -> Unit = { ... }`): outside composable code such a local would need an owner of its own (a scope-bound registration with a loan the borrow checker follows through the whole block); not needed for forwarding or sharing, and addable later without breaking anything.

### D3. Conversions: attached values are lent to plain parameters; function types with attached parameters convert only through adapters (autonomous)

- **Attached to plain.** An attached value given to a plain function parameter (neither `escaping` nor `attached`) is lent as a value of the plain type, a `plain view`: a function value whose descriptor is per-type glue `<module>#call-handler(<type>)`, whose code looks the handle up and calls it, and whose environment word is the handle itself, with no drop entry (code-generation, "Attached Values Lent to Plain Parameters Call Their Handler"). It allocates nothing and owns nothing, so `runNow(onClick)` and `repeat(3, onClick)` work as before.
- **Attached to escaping** stays `E5010`: an `escaping` callee may keep the value anywhere, past its group.
- **Function types.** A function type whose parameter is `attached` no longer converts in place to one whose parameter is plain or `escaping`, nor the reverse, because the parameter's representation differs (one word against sixteen bytes). A named function or variant constructor still converts: its adapter closure receives the handle and lends it to the plain parameter (`register(runNow)` with `register(r: (attached () -> Unit) -> Unit)`). A function *value* of `(() -> Unit) -> Unit` given for `(attached () -> Unit) -> Unit` is `E4004`, with the existing help suggesting a calling closure (`{ x -> g(x) }`), whose body lends `x`. **BREAKING** for the one conversion `owned-state` D9 allowed in place.

**Compile-time cost.** One flag comparison in `converts_in_place`; one coercion kind more.

Rejected:
- **Adapter closures for function values in general**: an adapter for an `(escaping () -> Unit) -> Unit` value given as `(attached () -> Unit) -> Unit` would have to register what it receives, hiding a registration and an allocation in a conversion.
- **Attached values given to `escaping` parameters as an implicit copy of the environment**: there may be no way to copy it (a `String` capture), and the copy's owner would be the callee, outside the composition.

### D4. A handler belongs to the group open where it is registered, or to the `remember` slot being computed (user direction 2026-10-20 for "the group that created the lambda"; the rest autonomous)

During a pass, a registration belongs to the **innermost group open at the call**: for `TodoRow(todo, onRemove = { removeTodo(todos, todo.id) })` in a keyed row of a loop, that is the row's `if` branch group inside its `key` group, so the handler lives exactly as long as the row. A registration made while a `remember` calculation runs (the runtime's `begin_remember`/`end_remember` window) belongs to the slot that calculation fills, so `val m = remember { Modifier.clickable { c.value += 1 } }` keeps its handler as long as the remembered modifier. The owner is decided by the runtime from the composer's state, so registrations made in plain functions that run during a pass (`fun Modifier.selectable(onSelect: attached () -> Unit): Modifier = clickable { onSelect() }`) belong to the group of the composable that called them, with no compiler involvement. A skipped group keeps its handlers.

A group's handlers are released at the end of the pass that removes the group, in R1's order (D6); a `remember` slot's with the slot (when its group is removed, its keys change or its composition is disposed).

**Compile-time cost.** None: owners are decided at run time.

Rejected:
- **The composable's body group** (the restart or replaceable group of the function whose code made the closure) rather than the innermost group: a loop iteration's handler would live until the whole body's group leaves, so removing an item would leak its handler until the screen leaves, and positional matching (D5) would mix iterations.
- **The node that uses the handler** (today): a handle shared by several nodes would need several owners, so either duplicates (impossible for non-`Copy` captures) or counting (hidden ARC, which the user rejected in A2‴).
- **A slot of the group** for each registration, in the compose transform's slot order: registrations made in plain helpers and in branches without composable code would shift the slot sequence, and a shifted sequence resets remembered state. Handlers keep their own order (D5) and cannot disturb slots.

### D5. A group that makes an equal handler again at the same position keeps its handle (autonomous)

When a group runs again, its registrations are matched in order with those of its previous run (the n-th registration of this run with the n-th of the last). A registration whose match has the same descriptor and whose environment equality entry finds the two environments equal (closures owning only `Copy` captures and weak handles, `code-generation`, "Keepable Closures Compare and Duplicate Their Environments") gives the matched handle and discards the new value, which owns nothing to drop. Any other registration makes a new entry and gives a new handle; the replaced entry, and every entry of the last run left unmatched when the group ends, is released at the end of the pass (D6).

So a callback rebuilt on every pass with equal captures is the same handle across passes, and a child that keeps it compares one word and skips (strong skipping is unchanged in effect). This is what Compose's strong skipping does by wrapping each lambda in `remember(captures) { lambda }`. A closure owning a non-`Copy` capture (`{ println(label) }` over a `String`) has no equality entry, so it gets a new handle on every run and its children run, exactly as such a handler is never kept today.

Positions are per group, so a registration added or removed by a condition in one group only shifts the matches after it in that group; a shifted match compares unequal and costs one new entry and one rerun of the children given it, never correctness.

**Compile-time cost.** None. **Run-time cost.** Per registration: one runtime call, a pointer compare of descriptors and one environment comparison, proportional to the captures (two words for the todo row's handler).

Rejected:
- **Interning equal handlers across the whole table** (today, for one-word environments): one entry would then have several creating positions and so several owners; releasing it when one of them changes would need counting.
- **Comparing kept arguments by environment instead of by handle**: a child given an equal handler made at another position would skip and keep the old handle, whose position may then replace and release it at the end of the pass, while the skipped child, its nodes and its kept slots still name it. Identity is exactly as precise as positional reuse makes it, and costs one word compare.
- **Matching by closure code and occurrence** (the n-th registration of closure X in the group): robust to conditional registrations of other closures in the same group, at the cost of a search per registration. Branches with composable code already run in groups of their own, so the simple order is kept; a follow-up if measurements show churn.

### D6. Handlers are released at the end of the pass, after their group's node (user direction 2026-10-20: R1; the order autonomous)

Handlers follow compose-runtime D7 (removals deferred to the end of the pass) and `owned-state` D8 (R1). Within a removed group, the release order becomes: its node, then the handlers the group owns, in registration order, then its restart function, then its slots last to first, each slot with the handlers it owns (compose, "Release Order at the End of a Pass"). Replaced and unmatched entries are released in the order they were replaced, with the rest of the pass's releases, before its side effects run and before retired states are freed (`owned-state` D7), so a handler capturing a state weakly is released before the state can be freed. Disposing a composition releases every group with its handlers, then its root content (D8), then its applier.

Nothing runs program handlers during the release, so the order is a guarantee for the runtime's own invariant (at no point does a live node name a released handler, and no live handler names a freed state cell), as in `owned-state` D8.

**Compile-time cost.** None. **Run-time cost.** Releasing a handler is constant time plus its environment's drop entry.

### D7. No stale handler in UI code (user direction 2026-10-20: "stale-handle impossibility argued as for state"; argument autonomous)

**Claim.** After every pass, no live node, kept slot, queued effect, root content or live handler environment of a composition names a released handler entry, except through plain data that names a handler (a `HandlerId` in a `Modifier`) and that the program kept itself.

**Argument.** Let `h` be registered during pass P0 in group G, while the body of a composable or composable lambda whose group is F (F is G or an ancestor of it) runs; `h` lives in F's frame. By D2 and "Attached Function Values Stay Attached", `h` and every value derived from it (a closure capturing it, a handle registered from such a closure) can reach only: F's frame and the frames it calls (gone when the pass ends); kept-argument slots and nodes of groups started while F's body ran, all descendants of F; the side-effect queue (drained after the pass). Not a field, list, state, top-level value, return value or `remember` slot (`E5010`).

`h` is released only (a) in a pass P in which G is removed, or (b) in a pass P in which G runs again and makes another value at `h`'s position (D5). G is removed or runs again only when F's body runs in P (G is F, a restart scope recomposed alone, or a group inside F's body, which is not a restart scope of its own), or when F is removed, which removes every descendant. When F's body runs in P, it computes every value it passes again, and each holder of `h` is either reached again in P or not:
- a holder reached again gets a value that is not `h` (`h` was replaced or its group not run), and values derived from it differ too, since closures capturing it compare their captured words (D5) and kept arguments compare handles (D10): a kept slot compares unequal and its composable runs and keeps the new value; a node's `update` runs with its composable and names the new handle; a content lambda capturing `h` is not keepable, so its callee runs it again;
- a holder not reached again belongs to a group that F's body did not start in P, which is removed in P.

All of this happens during P, and `h` is released at P's end (D6), so no holder survives P naming `h`. Root content belongs to its composition (D8), which releases it only when disposed or after the pass that replaced it, whose root runs the new content. A registration made outside a pass belongs to a temporary the borrow checker keeps alive while any keeper uses it (D8), so no composition names it after it ends.

**What remains.** Plain data naming a handler: a `Modifier` built outside a pass and stored in a state (its handler ends with its statement), or a remembered modifier built from a parameter's handle (`remember { Modifier.clickable(onClick) }`, which keeps the parent's handle after the parent replaced it: Compose's stale-lambda bug class, which Compose fixes with `rememberUpdatedState` or a key). The type checker cannot follow a handle through a plain `Int`, so these stay run-time checked: a node given a chain naming a released handler is `ui misuse: stale modifier handler` (ui, "Toolkit Handler Misuse"), and a call of a released handle is `stale handler`. Both are deterministic and memory-safe (generational handles). Attached values as `remember` keys, which would let the second case be written correctly, are a follow-up (non-goal).

**Freed while running.** An entry is freed only at the end of a pass, at the end of its temporary's scope, or when its composition is disposed. A pass and a disposal of a composition cannot run inside that composition's own pass or handlers (compose, "One Pass at a Time"; a content or handler cannot capture its own composition, which is not `Copy` and has no capture function), and a temporary outlives every call made in its statement, so no environment is freed while its handler runs.

**Compile-time cost.** None beyond `E5010`'s existing positions.

### D8. Outside a pass, a registration lasts until the end of its statement, unless a composition takes it (autonomous)

Program code (`main`, handlers, side effects, measure policies, plain functions called from them) registers too: `composition { ... }`, `c.setContent { ... }`, `runApp { ... }`, a plain `fun deliver(f: attached (Int) -> Unit)`, a handler building a modifier. Such a registration has no group, so it belongs to a **temporary**, a registration local in the MIR of every body that is not composable (D13), which ends with the call's statement, or with the block of the `val`/`var` the call initializes, exactly as borrowed initializer temporaries do (mir, "Borrowed Initializer Temporaries Live as Long as Their Binding"). Its end releases the entry, unless the entry is owned by something else by then: at run time, a registration made by a plain function while a pass runs belongs to the group (D4), and the temporary's end does nothing.

Statically, outside composable contexts the attached value is a **borrow of its registration local**, a loan with an origin of its own (`registration`), held by everything that holds the value. Nothing but a keeper can hold an attached value past the call it is given to (`E5010` elsewhere), and a keeper result or a keeper reference holds the borrows of its `attached` arguments (`owned-state` D24), so a composition that outlives its content's or its content's captured handlers' registrations is `E5006` ("the handler made for this call is released at the end of its statement", help: bind the call's result with `val`), and returning one is `E5008` with the same note. In composable contexts a registration holds no loan, as borrows given by `remember` hold none.

**Compositions take their content.** At an `attached` parameter of a `@DrivesComposition` function (`composition`, `setContent`, `runApp`), the attached value is marked *taken* in the typed tree, has no registration local and borrows nothing; the composition result then holds only the borrows its content's captures hold (weak captures, captured handles), as today. A taken registration is made like any other and is owned by no temporary until the composition takes it: at run time the externals these library functions give their content to (`prism_compose_start_composable`, `prism_compose_set_composable`, `prism_ui_run_app`) **take** the entry, which every `@DrivesComposition` function with an `attached` parameter must do (they are library-only, `standard-library`): an entry owned by a temporary becomes the composition's, released when it is disposed or after the pass that replaces it; setting the same content again keeps it; an entry another composition owns is the misuse `content kept by another composition` (compose, "Compositions Own Their Content"). A group-owned entry cannot reach them, since driving a composition during a pass is already the misuse `composition operation during a pass`. Taking at run time also covers content forwarded through a plain function (`fun wrap(content: attached compose () -> Unit): Composition = composition(content)`): the caller's registration for `wrap` is a temporary of the caller, the composition takes the entry from it, and the temporary's end finds it taken. Statically that caller still borrows its temporary (bound by `val c = wrap { ... }`), which is conservative.

So `fun show(s: &MutableState<Int>): Composition = composition { println(s.value) }` stays valid and keeps returning a composition tied to `s` (references, "A composition returned with its state's borrow"), and `fun start(onDone: attached () -> Unit): Composition = composition { onDone() }` gives a composition tied to its caller's registration for `onDone`.

**Compile-time cost.** One registration local and one loan per attached argument in a body that is not composable, in the existing loan flow; one flag read on the callee per attached argument.

Rejected:
- **The call as owner** (released when the call returns): `val c = start { println("done") }` would be stale at once, and the borrow checker could not tell `start` from `composition` without reading bodies.
- **The function frame as owner** (released when the creating function returns): handlers made in a loop of `main` or of a long-running handler would accumulate.
- **A thread-level owner released at the end of the next pass** (today's pending entries): a handler captured into content that a composition keeps (`start`'s `onDone`) would be freed under it.
- **Inferring which parameters a composition takes** from callee bodies: whole-program, against the compile-speed principle; `@DrivesComposition` is already the declared fact.

### D9. Attached values may be called anywhere (autonomous)

Calling an attached value runs its closure in any context: handlers, side effects, measure policies, plain code, and composables during a pass, where what it does follows the pass's rules (a state write is the run-time error `state written during composition`; compose, "State Writes During a Pass End the Program"). Compose allows calling lambdas during composition (`onSizeChanged`-style callbacks), so Prism does too. A call validates the handle; a released one is the run-time error `stale handler`, at the call (D7 says when it can happen).

**Compile-time cost.** None. **Run-time cost.** One validated lookup per call before the indirect call (D12).

Rejected: **`E4031`-like rejection of calls of attached values in composable contexts**: it would forbid legitimate reads (a callback computing a label), and the run-time check already catches writes.

### D10. Handles compare by identity; kept attached arguments are words (autonomous)

`==` and `!=` over attached values compare handles (type-system, "Attached Function Types Are Copy Handles"), as Kotlin compares lambdas by reference. A composable keeps an attached argument as its handle, always (it is `Copy`; compose, "Parameters That Can Be Kept"), and compares it with the kept one by word, with no environment equality, duplicate entry or run-time keepability test; the restart function passes the kept word. Its slot type record is 8 bytes, with no drop entry and equality comparing words.

`HandlerId` becomes the handle's word itself. Its `equals` operator and `prism_ui_handlers_equal` go: a modifier element compares its `HandlerId` field by word like any `Int`, so the equality glue of a `Modifier` runs no program code and never re-enters the UI runtime (the re-entrancy `ui-toolkit` D2 had to guard against). The ui scenarios of equal modifiers hold through D5: the same closure at the same position with equal captures is the same handle.

**Compile-time cost.** Less than today: no keepability test emitted for attached arguments.

Rejected: **environment equality for `==`**: it runs program code and makes two handles equal whose lifetimes differ (D5's second rejected alternative).

### D11. One handler table, in the compose runtime; nodes name handlers (user direction 2026-10-20: "the composition-owned handler table"; the split autonomous)

The table moves from `prism-ui` to `prism-compose` (`crates/prism-compose/src/handlers.rs`), per thread like state cells: entries hold the function value, its owner (a group of a composition, a `remember` slot, a temporary or a composition's content), the next entry of its owner in registration order, and one tag the UI may set. Owners are not reference counts: each entry has exactly one.

`prism-ui` keeps no table. A node names handles (`HandlerId` words in its modifier elements, its text field's edit handler, its measure policy) without owning them, so:
- any number of nodes may name one handler, whatever its captures (ui, "Nodes Name Handlers Their Groups Own"); duplicates, claiming and the misuse `a handler that owns captures that are not Copy was given to two nodes` go;
- `prism_ui_register_click`, `_toggle`, `_text`, `_measure_policy` and `_layout_modifier` keep their names and signatures but no longer move anything: each checks that an app runs (`modifier handlers are made only while runApp runs`), sets the entry's UI tag to its kind (a handle tagged with another kind is the existing misuse `a handler of another type was given to a modifier`), and returns the handle's word;
- setting a node's chain, edit handler or policy checks that each handle it names is live (`stale modifier handler`), and the UI calls a handler by copying its function value out of the compose table, as it copies it out of its own table today;
- a node whose measure policy or layout step is the same handle keeps its measurement (ui, "Measure Policies Are Kept by Their Nodes", "The Layout Modifier"), which is the word compare that replaces today's code-and-captures compare.

The allocation check reports live handlers between state cells and nodes (execution, "Live Runtime Objects Are Reported"). Composition dumps do not list handlers: their lines would change most existing dump snapshots for no scenario that needs them.

**Compile-time cost.** None.

Rejected:
- **Keeping the table in `prism-ui`** and adding ownership by group there: compositions without an app (`composition { }`, `SideEffect`) have attached values too, and owners are groups and slots of `prism-compose`.
- **One table per composition**: a call of an attached value only has the handle, not its composition.

### D12. Representation and code generation (autonomous)

- **Layout.** An attached value is one 8-byte word, a 32-bit index and a 32-bit generation as compositions and state cells are, never zero; an index whose generation reaches its maximum is retired. It travels as a word (as "Intrinsic State Handles Travel as Words"); it has no drop or clone glue; its equality glue compares words. A nullable attached value has a tag, as other nullables of word types do (a zero-word niche is possible later).
- **Registration.** Building an attached closure that owns only `Copy` captures and weak handles builds its environment in the creating frame's stack storage, as borrowing closures' environments are, and calls `prism_compose_register_handler` with the descriptor and the environment's address: an equal match (D5) allocates nothing; a new entry copies the environment through the descriptor's duplicate entry (an inline one-word environment is copied as the word). Any other function value (an environment owning a `String`, an owned value given to the parameter) is built or moved as today and moved into the registration, which drops it when it matches an equal entry. The environment comparison is program code (an equality entry may call `equals` operators), so the runtime copies the matched entry's function value out and runs the comparison with no thread state borrowed, as `prism-ui` does today (`ui-toolkit` D2).
- **Release.** The end of a registration local's scope calls `prism_compose_release_handler`, which releases an entry its temporary still owns and does nothing otherwise.
- **Calls.** A call of an attached value calls `prism_compose_handler`, which validates the handle and copies the descriptor and environment word out (so a registration made by the callee that grows the table moves nothing the call uses), or records `stale handler`, which the generated code raises at the call's location; then it calls through the descriptor's slot as for any function value, so a repointed slot is followed.
- **Plain views** are per-type glue `<module>#call-handler(<type>)` with the handle as an inline environment word (D3).
- **Kept slots** of attached arguments have an 8-byte slot type record comparing words.
- **Contracts.** A closure capturing an attached value records the attached function type's fingerprint in its slot contract, as any capture's type; type fingerprints distinguish attached from plain function types.

**Compile-time cost.** Per attached closure, one runtime call and, for keepable closures, stack storage instead of an allocation call; per attached function type used as a plain view, one glue function (as drop glue is per type).

**Run-time cost.** Registration: one call, a positional lookup and an environment comparison; no allocation when equal. Call: one call before the indirect call (about the 13–15 ns of a state read). Kept arguments: one word compare instead of an environment comparison and a duplicate. Memory: one entry (about 40 bytes) plus the environment per live registration.

### D13. Typed tree, MIR and borrow checker (autonomous)

- **Typed tree.** Two coercions join `CoercionKind`: `Attach { taken }` around a function value given to an `attached` parameter, `taken` when the callee is `@DrivesComposition` (D8), and `PlainView` around an attached value given to a plain function parameter. `prism dump-typed-tree` prints them as `attach` (with `taken`) and `plain view`.
- **MIR.** `Rvalue::Attach(Operand)` moves the function value into a registration and gives the handle; in a body that is not composable and an argument not taken, its result is assigned to a registration local of an internal type whose end calls the release entry, and the argument is a copy of the handle read from that local (an `Rvalue::Handle(Place)` the borrow checker sees as a shared borrow of the local held by the result); `Rvalue::PlainView(Operand)` makes the plain view. A call of an attached value stays `Callee::Value`; the backend selects the table path from the callee's type. Composable bodies hold no registration local (mir, "Attached Values Are Made by Registration").
- **Borrow checker.** Attached values are `Copy`, so forwarding and sharing raise no move errors: `E4017` and `E4028` no longer apply to them. `E5010` keeps its positions (returned, stored, given to an `escaping` or generic parameter, `remember` included, captured by an escaping closure) and now allows locals; the items it partitions as attached (`is_attached_item`: weak captures, attached inputs) also cover registration loans, so a keeper storing one where loans are not tracked is `E5010`, and one used after its statement is `E5006` (D8) with its own note and help, through the new `registration` origin, as the `state guard` origin of `owned-state` gives its own message.

**Compile-time cost.** Constant per attached argument (one coercion, one local and one loan outside composables, one rvalue); no new pass; the loan flow is unchanged. Shapes in `compile_timing.rs` (D18).

### D14. The compose transform keeps attached arguments as words (autonomous)

`is_keepable` (`crates/prism-compose-transform/src/stability.rs`) returns `true` for an attached non-composable function type without a run-time keepability test, and `kept_type` is the attached type itself; `rewrite.rs` keeps and compares it as a word slot and the restart function passes the kept word. Callers forwarding an attached parameter still tell the callee it is the same (compose, "Callers Say What They Know of Each Argument"). `escaping` arguments are unchanged: kept as a keepable copy when their descriptor says so, else run in a replaceable group.

**Compile-time cost.** None new: one type test per parameter, as today.

### D15. Side effects and root content hold handles (autonomous)

`SideEffect`'s `effect` is registered by its caller like any handler, so it belongs to the caller's group; the queue keeps handles and drains after the pass's releases, keeping nothing (compose, "Side Effects Run After Their Pass"). A queued handle is live when it runs, since its group ran in that pass. Root content is a handle the composition owns (D8), or, for the raw protocol of `/prism/composer` (`startComposition` with `escaping` word closures), an owned function value as today: `RootContent` keeps both forms.

### D16. Hot reload needs no new rule (autonomous)

Entries hold function values whose descriptors name function-table slots, so a reload that repoints a closure's slot (a body edit, same contract) is followed by every entry made before it, and the next pass's registration at the same position compares equal only if its descriptor is the old one; a closure whose captures changed gets a new slot (`compose-hot-reload` D8) and so a new descriptor, a new handle and a rerun of the children given it. The pass after a reload re-runs every affected body, so handlers written by reloaded code are replaced before the next event, as ui "Handlers Written by Reloaded Code Are Replaced Before the Next Event" requires; kept attached arguments are compared after a reload by word, as every kept argument is (compose, "Recomposition After a Reload Skips Unchanged Children"). A one-time cost: handlers of affected bodies whose unit was recompiled get new handles once, since their descriptors are new data.

### D17. The todo app follows Compose (user direction 2026-10-20 for stateless value-and-callback composables, C8; the row's two callbacks per the orchestrator's brief of 2026-10-21; the code autonomous)

`examples/apps/todo/model.prism` adds `package val Filters: List<Filter> = listOf(Filter.All, Filter.Active, Filter.Done)` and `package fun Filter.label(): String`. `screen.prism`:

```
package compose fun TodoScreen(todos: &MutableState<List<Todo>>) {
    val draft = remember { mutableStateOf("") }
    val filter = remember { mutableStateOf(Filter.All) }
    val nextId = remember { mutableStateOf(todos.value.size + 1) }
    Column(modifier = Modifier.padding(16.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) { /* TextField and Add, unchanged */ }
        FilterRow(selected = filter.value, onSelect = { filter.value = it })
        for (todo in todos.value) {
            key(todo.id) {
                if (filter.value.shows(todo)) {
                    TodoRow(
                        todo,
                        onToggle = { todo.done.value = it },
                        onRemove = { removeTodo(todos, todo.id) },
                    )
                }
            }
        }
        LeftCount(todos)
    }
}

package compose fun FilterRow(selected: Filter, onSelect: attached (Filter) -> Unit) {
    Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        for (filter in Filters) {
            Button(onClick = { onSelect(filter) }, enabled = filter != selected) {
                Text(filter.label())
            }
        }
    }
}

package compose fun TodoRow(
    todo: &Todo,
    onToggle: attached (Bool) -> Unit,
    onRemove: attached () -> Unit,
) {
    Row(verticalAlignment = Alignment.CenterVertically) {
        Checkbox(checked = todo.done.value, onCheckedChange = onToggle)
        Spacer(Modifier.width(8.dp))
        Text(todo.title, modifier = Modifier.weight(1.0))
        Button(onClick = onRemove) { Text("Remove") }
    }
}
```

`TodoRow` forwards `onToggle` and `onRemove` from inside `Row`'s content (C5); `FilterRow` shares `onSelect` among three buttons made in a loop, each handler capturing a copy of it and of its filter (C1). Both are skippable: when typing recomposes `TodoScreen`, each row's callbacks are rebuilt with equal captures (a weak handle of the item's state for `onToggle`; a weak handle of `todos` and the `Int` id for `onRemove`) and keep their handles, so every row still skips, and `FilterRow` skips for its unchanged `selected` and handle. The checkbox still writes only the item's own state, through the callback the screen makes. The comments drop the workarounds they explain. `sessions/editing-the-row-layout-keeps-the-list.screen.prism.v2` follows the new `TodoRow`. Two sessions are added (example-apps, "Removing a row after the screen recomposed", "Filtering after the screen recomposed"), and the existing `dump recompositions` sessions keep their output (`FilterRow` skipping while typing, one row and the count per toggle, every row once per added item).

The proposal kept the checkbox writing the item's state directly (`TodoRow(todo, onRemove)`, leaving `onToggle` to C8); the orchestrator's brief for this change asked for `TodoRow(todo, onToggle, onRemove)`, which needs nothing beyond this change and is Compose's shape, so the row takes both callbacks.

### D18. Costs (autonomous summary)

- **Compile time.** A flag on function types; one coercion per attached argument; in bodies that are not composable, one registration local and one loan per attached argument; one glue function per attached function type lent to a plain parameter. No new pass. New shapes in `crates/prism-cli/tests/compile_timing.rs`: `shared-handlers` (n composables each forwarding an attached parameter from a content lambda and sharing it among three handlers made in a loop) and `plain-registrations` (one plain function making n registrations for calls, through the borrow checker's loan flow), both asserted near-linear (`LINEAR_BORROW` for the borrow stage).
- **Run time.** Per registration: one runtime call, a positional match and an environment comparison, no allocation when equal; per call: one validated lookup; per kept attached argument: one word compare (cheaper than today's environment comparison and duplicate). The 1,000-item list makes 1,000 registrations per pass of `TodoScreen` (typing, adding), estimated under 50 µs; `app_frame_timing` measures it against `strong-skipping`'s numbers (typing recomposition 2.2 ms median paced).
- **Memory.** One entry per live registration, about 40 bytes plus its environment; entries and owner lists reuse their storage, so steady-state passes allocate nothing (compose, "Handler Operations Take Constant Time"; ui, "Steady-State Frames Allocate Nothing").

### D19. Diagnostics (autonomous)

No new code. Rows updated in `openspec/specs/diagnostics/spec.md`: `E5010` (locals allowed; `remember` and generic parameters; captures by escaping closures; a keeper holding a registration stored where loans are not tracked), `E5006` (a keeper used after the registration of its call's handler ended), `E5008` (a keeper holding a registration returned), and `E4017`/`E4028` no longer mention function values that are `attached`.

## Implementation Notes

Decisions refined while implementing, beside the decision each refines:

- **D1: the flag and the kind** (autonomous). `Type::Fn` gains `attached`, and a parameter declared `attached` keeps `ParameterKind::Attached` in `kinds` too, derived from the same declaration: the passes that ask where a value goes (captures, the escape check, the compose transform) read the kind, those that ask what a value is read the type. `Type::of_parameter`, `attached` and `unattached` convert. A parameter's `attached` is printed once, as its type's (`f: attached (Bool) -> Unit`). Assignability requires equal flags, except that a function type whose parameter is plain accepts one whose parameter is attached, which only a named function's adapter can convert (it lends the handle through a plain view); any other value is `E4004` with the calling-closure help, as before.
- **D3: plain views wherever a plain function value is expected** (autonomous). The type checker lends an attached value as a plain view at any value position of a plain function type, not only at plain parameters, and leaves where the value goes to the escape check, which follows the handle's items through the view: given to an `escaping` parameter or stored in a field it is `E5010`, as "Keeping an attached handler elsewhere rejected" requires of the borrow checker (`Button(onClick)` must type-check for the borrow checker to report it). Rejected: a type error at those positions (a second code for one rule).
- **D8: registration locals** (autonomous). A registration local has the attached type itself; the end of its scope calls the MIR-only built-in `releaseHandler` with a copy of it, then ends its storage, as a state guard's end calls its end operation. The borrow checker reports a handle's keeper used after that storage ends as `E5006` with the registration note, through the loan `Rvalue::Handle` makes (origin `registration`). Rejected: an internal type with drop glue (no such type exists in the type table every file shares). Registration loans, and the inputs of captures of attached values, are attached items, so `E5010` names them; the escape check follows a closure through `attach` and `handle` to find its weak captures.
- **D11: the UI's tags** (autonomous). `prism_ui_register_*` set the entry's tag (`HandlerKind`) and give the same word; the toolkit's element measurer is a handler too, registered by `runApp`'s body for its call of `prism_ui_run_app`. `HandlerKind::ElementMeasurer` tags it.
- **D12: framed environments** (autonomous). The backend builds a closure's allocated environment in the frame when the closure is keepable and its temporary is moved by a registration alone, and passes `framed = 1`; the runtime duplicates it only for a new entry. A registration made in the window of a scope recomposed alone, before its group starts, is released at the end of the pass (generated code never registers there).
- **Layout dump.** `prism dump-layout` lists attached function types as `handle` entries (`handle attached () -> Unit (size 8, align 8)`).
- **D8: no default content for a composition** (autonomous, at review). A default value of an `attached` parameter is attached by MIR at the call (`default_argument`), which sees no `@DrivesComposition` and so never marks it taken: the caller would hold a registration loan the composition does not need (a conservative `E5006`/`E5008`; at run time the composition still takes the entry from the temporary). No library function has such a default, so the library rule is that a `@DrivesComposition` function gives none to an `attached` parameter (`E4029`, standard-library "Annotation Rules in the Library"). Rejected: recording on every typed-tree `Call` whether its callee drives a composition (a field at about 70 construction sites for a case nothing uses).
- **D4: a remember calculated again** (at review). A `Copy` value remembered again for new keys is written over its slot in place, so the slot kept the handlers of every earlier calculation chained behind the new ones until it was forgotten. `end_remember` now releases the last calculation's handlers at the end of the pass, as a forgotten slot's (compose, "A remember calculated again releases its last calculation's handlers").
- **D7: events reaching a released handler** (at review). The UI dispatched an event to a node naming a released handler (a remembered modifier built from a parent's handle) by doing nothing; it is now `ui misuse: stale modifier handler`, as a node given such a chain is (ui, "A remembered modifier kept past its parent's handler").
- **Spec correction.** "Disposing a composition frees the handlers of its groups" captured the `String` of `main` in a handler made inside the content lambda, which is `E4028` (the content lambda may run again, so it cannot give the string away); the scenario now makes the string inside the content.

## Measurements

**Compile time (task 11.1, 2026-10-21, release build, M4 Pro, idle).** The new shapes grow near-linearly: `shared-handlers` (n composables forwarding and sharing an attached parameter) `borrow` ×4.21 per ×4 on average, 4096 items in 63 ms `type`, 321 ms `borrow`, 1.0 s `clif`; `plain-registrations` (one function making n registrations) `borrow` ×4.44 per ×4, 4096 registrations in 60 ms `borrow`. The existing closure and handler shapes stay within their bounds (`many-closures` ×4.34, `weak-captures` ×4.18, `handlers-kept-to-end` ×4.44, `live-handlers` ×4.42). Every shape passes `PRISM_ASSERT_TIMING=1` except `when-patterns` (`borrow` ×4.70–4.76 per ×4), which has no function value and which `layout-in-prism` already recorded over the bound (×4.64–4.69) before this change. At review, profiling found no super-linear step in its borrow check (every function keeps its share from 16,384 to 65,536 variants), so it moved to the heavy shapes' ×4.8 bound with that justification, and a full asserted run passes (`when-patterns` ×4.70).

**Registration (task 11.2).** `re_registering_equal_handlers` in `crates/prism-compose/tests/runtime_timing.rs`: re-registering 1,000, 10,000 and 100,000 handlers equal to their positions' (two `Copy` words built in the frame) takes 7 ns per registration at every size (growth ×1.00).

**Frames (task 11.3, release build, headless, five runs of 100 inputs).** The todo app now registers two callbacks per row and one for the filter row on every pass of `TodoScreen` (2,001 registrations for the 1,000-item screen), each equal to its position's and kept. Against `strong-skipping`'s numbers, measured before this change on the same machine model:

| `large.prism` | recomposition median | frame median / p99 | allocations per frame |
|---|---|---|---|
| toggle, paced 100 ms | 0.047 ms (was 0.239 ms) | 0.461 / 0.676 ms (was 3.031 / 5.997 ms) | 11 |
| typing, paced 100 ms | 0.502 ms (was 2.245 ms) | 0.774 / 1.532 ms (was 3.457 / 5.865 ms) | 3 |
| toggle, back to back | 0.010 ms (was 0.010 ms) | 0.187 / 0.322 ms (was 0.171 / 0.305 ms) | 11 |

Every target of `app_frame_timing` is met, including those `strong-skipping` missed (toggle and typing frame p99 under 4 ms, typing recomposition under 2 ms): the paced numbers depend on how far the core clocks down while the program sleeps, which differed between the two runs, so the comparison that isolates this change is the back-to-back toggle, unchanged. Frames that change nothing allocate nothing, live allocations stay constant over clicks and toggles, resize frames after the first allocate nothing, and the first frame takes 48.2 ms cold and 4.8 ms warm (targets 50 and 20 ms). Registration churn does not show, so D5's reuse needs no further fast path (the open question below is closed).

## Risks / Trade-offs

- [The 1,000-item list makes 1,000 registrations on every pass of `TodoScreen`, each with an environment comparison] → no allocation when equal, an estimated 20–50 µs per pass; measured by `app_frame_timing` (task 11.3). If it shows, rows can take `todos` again or the registration can skip its comparison when the descriptor and environment words are bitwise equal.
- [Positional matching churns when a group's registrations change order] → only reuse is lost (one new entry, one rerun of the children given it); groups for branches and loops with composable code keep most matches stable; keying by closure code is the follow-up (D5).
- [A modifier made in a handler and stored, or a remembered modifier built from a parameter's handle, names a released handler] → `ui misuse: stale modifier handler`, deterministic and memory-safe; today the first case works until the next pass, so it is a narrow regression (D7). Attached `remember` keys are the follow-up that lets the second be written correctly.
- [Programs keeping a composition past the handler made for its call are rejected (`E5006`)] → bind the call's result with `val`, or let a `@DrivesComposition` function take the content; the help says so.
- [Giving one content to two compositions is a run-time misuse] → only reachable by forwarding a content parameter twice in plain code; the message names it.
- [Function values of types with attached parameters no longer convert in place] → write a calling closure, as the help suggests; no example or library code does it.
- [The handler table moves between crates] → `prism-ui`'s handler tests move to `prism-compose`, and the UI keeps its misuses through the entry's tag.
- [Every handler call goes through the runtime] → handlers run per event and policies per measurement; the lookup is a few nanoseconds against the indirect call.

## Migration Plan

Unreleased language: no compatibility layer. Programs keep compiling except the in-place conversions of function types differing by `attached` (D3), which get a calling closure. Composables that took state objects to work around C1 and C5 can take callbacks instead. Build-cache entries are keyed by the compiler's hash, so nothing cached is reused. Rollback is a revert of the change's commits.

## Open Questions

- ~~Whether the registration entry should skip the environment comparison when the descriptor and the environment's bytes are identical (a bitwise fast path), if `app_frame_timing` shows the comparisons.~~ It does not show (see Measurements).
- The exact wording of the `E5006` registration note and help, and of `content kept by another composition`, may be tuned during implementation.
