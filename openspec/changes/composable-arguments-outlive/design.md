# Design: composable-arguments-outlive

## Context

See `proposal.md`. Fifth packet of C9 (`docs/milestone-2-review-notes.md`, "C9: composable arguments outlive their composable", agreed by the user on 2026-10-21), its core. The section's rule table is the source of this design:

| Argument | How it outlives the callee | Cost |
|---|---|---|
| durable: a remembered value, a top-level value, the caller's own parameter, or a `val` field of one | already lives longer (the callee's group is nested in the caller's) | free |
| inside an `Rc` (an item of `List<Rc<Todo>>`) | the composition keeps a share while the callee's group lives | a count increment |
| a temporary: a lambda literal, `"Count: $n"`, `CounterModel(...)` | moved into a composition slot of the call until the next pass replaces it | a move |
| a reference into something destroyable separately (an item of a plain `List<Todo>`, a memory-owning `var` field) | cannot be guaranteed | compile error with help (`Rc`, the containing object, or a copy) |

and: "Callbacks then capture plain pointers to what outlives them; a lambda literal is a temporary stored by the composition (today's handler table as an implementation detail); lambda parameters are copyable references, so one callback goes to several children. Skipping compares references by address; changes that must redraw go through the library's states, as in Compose." The section names two risks this design must answer: "hot reload resetting a remembered value that children still reference (they must re-run in the same pass and the old value be freed at its end), and the run-time guard's cost" (the second is `mutable-fields-through-references`'). Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990`, plus the four earlier C9 packets: `struct-field-defaults`, `mutable-fields-through-references` (its D10 made parts reached through `var` fields lose their identity; this packet replaces identities altogether), `shared-references` (`Rc<T>`, shares taken by owning closures) and `writable-extension-properties`. MODIFIED blocks were copied from the current main text; the implementer re-bases them on the landed earlier packets (`mutable-fields-through-references` modifies compose "Callers Say What They Know of Each Argument" and "A Borrowed Argument's Identity Is Its Address and Its Source's Version", which this packet modifies or removes; `shared-references` modifies ownership "Built-In Copy Types", which this packet modifies again).

**Reconciliation (apply, 2026-10-22).** Re-based on the main specs after `struct-field-defaults`, `mutable-fields-through-references`, `shared-references` and `writable-extension-properties` were archived (`27bcad37`). The MODIFIED blocks matched their main text except two: ownership "Built-In Copy Types" had lost `shared-references`' `Rc<T>` from its list of types that are not `Copy`, now restored, and compose "Callers Say What They Know of Each Argument" keeps the main wording of static borrows ("of its `val` fields"). A sweep of the main specs for `attached`, weak captures, versions and kept lambdas found requirements the packet had left out, now in its deltas: code-generation "Each Closure Has a Descriptor" (four words, no kept-lambda record), "State Handles Are One Word" (no `WeakReference`), and two requirements whose scenarios named removed constructs and so are replaced rather than modified (validation refuses a MODIFIED block that drops a scenario): "Kept Values Are Compared by Equality Glue" by "Kept Values and References Are Compared by Equality Glue" (a reference kept as one word compared by address; shares in kept closures by allocation) and "Intrinsic State Handles Travel as Words" by "State Objects Travel as Words"; compose "The Runtime Runs Program Code Only Through Function Values", "A Cell Released While Borrowed Is Freed When the Borrow Ends", "State Rules Cost Linear Compile Time" (no `weak-captures` shape), "Owned State Operations Take Constant Time", and the removal of "A Part Reached Through a Var Field Has No Identity" (`mutable-fields-through-references` D10: such a part is now `E4037`); mir "Composed MIR" (no version arguments) and "State Operations Are Calls" (no version, weak or get operations); references "Values Written Into a State Escape" (no `E5010`); standard-library "The Compose Module" and "The UI Handles and Node Functions Are Written in Prism" (content by value, a `HandlerId` naming a registration); syntax "Vararg Parameter Modifier" (no `attached`); typed-tree "State Built-Ins Are Identified" (no `weak`, `get`). The tasks already carried the revision of `daf8df5c` (Rule A of D12: a closure literal in a composable body given to a function-reference parameter of any callee is a composition temporary; the modifier factories stay plain functions; `Modifier` is `@Keeper`). Every function and file the tasks name exists as named, except `prism_compose_keep_value`, `prism_compose_keep_share` and `prism_compose_register_reference`, which this packet adds, and `crates/prism-typechecker/src/durability.rs`, which it creates.

**Dependencies.** Needs `mutable-fields-through-references` (a `var` field ends durability, because any reference may replace it) and `shared-references` (shares kept by the composition). `library-state` needs this packet (no weak captures, no state versions) and `examples-with-model-objects` needs all of them.

Current state, in short:

- **Callbacks are `attached`** (`owned-state` D9, `shareable-handlers`): a one-word `Copy` handle into the compose runtime's handler table, registered where an `attached` parameter takes a closure, owned by the innermost open group (or a `remember` slot, a statement's temporary, a composition's content), reused when an equal closure is registered again at the same position. Attached closures own their captures, copy `Copy` paths and capture states through weak generational handles (`capture fun`), so `{ todo.toggle() }` is `E5007` and rows call back into a holder with identifiers. `E5010` keeps attached values from escaping.
- **Kept borrows carry versions** (`strong-skipping`): every borrow parameter takes a version word; a kept borrow is its address plus its source's version (a state's version, permanent, the caller's, or none); a borrow with no identity runs its callee in a replaceable group. `comparable-borrowing-lambdas` keeps plain function arguments by their descriptor and captures' identities, in slot blocks named by a fifth descriptor word.
- **Remembered values** live in slots; a value computed again for changed keys has a new address while the old one exists until the end of the pass (compose, scenario "A remembered value replaced by its key is passed again by its parent").
- **The compose transform** (`crates/prism-compose-transform`) reads provenance from MIR (`identity.rs`), keeps arguments (`stability.rs`, `rewrite.rs`), and builds restart functions (`restart.rs`).

## Goals / Non-Goals

**Goals:**
- One rule, checked statically and syntactically: whatever a composable is given outlives it, so it may keep, capture and pass on its references.
- Kotlin- and Compose-shaped code: `onClick = { todo.toggle() }`, `Text("Count: ${count.value}")`, `Button(onClick = onClick)`, one `onSelect` shared by several buttons.
- No weak handles, no versions, no hidden reference counting beyond `Rc` shares the program asked for.
- No stale reference in UI code: a kept pointer always points at a live value of its type.
- Linear compile time: one classification per argument and per capture.

**Non-Goals:**
- `MutableState` as plain Prism, and the state rules that go with it (`library-state`); until then a state's value stays a compiler-known place, and it is not durable.
- Keeping composable content lambdas (`content: compose () -> Unit` stays by value, called during the call, not keepable).
- Keeping by-value parameters in the callee's group (a by-value parameter is an owned local of the body; passing it on moves it, D4).
- Comparing temporaries other than `Copy` values and lambdas by equality (a `String` temporary always reruns its callee, as a `String` parameter always does today).

## Decisions

### D1. Whatever is passed to a composable outlives it (user direction 2026-10-21)

Every reference argument of a call of a composable (a `&T` or `&F` parameter, nullable or not, the receiver and context arguments included), and every argument of a call of a composable function value, must outlive the callee's group: the callee may keep it as its kept argument, capture it in closures the composition keeps, pass it to its own children, and read it from a restart. The caller guarantees it at the call, by classifying the argument (D2 to D5); the callee assumes it for its reference parameters (D2's "parameter" root). `&mut` arguments are used during the call only and are not durable for the callee (a `&mut` parameter is not a durable root, and a composable taking one is not skippable, as today). By-value parameters are owned locals of the callee (D4).

**Compile-time cost.** One classification per reference argument of a composable call (D6).

### D2. Durable places (autonomous: the precise roots and steps)

A place is **durable** when its root and every step to it are:

- **Roots**: the value `remember` lends (a local initialized by `remember` or `remember(keys)`, or anything bound from it), a top-level value, a shared-reference parameter of the enclosing composable or composable lambda (receiver and context included), and a capture of a composable lambda standing for a durable place of its author.
- **Steps**: a `val` field, an element of a list or the contents of a box reached through durable steps (the list or box is then itself reached only through `val` fields of a durable root, so nothing can change it while the root lives), a dereference of a durable reference, and a single-assignment `val` reference local, `for` loop variable, `when` or destructuring binding whose initializer or subject is durable.
- **Not durable**: a `var` field (any reference may replace it, `mutable-fields-through-references` D1), a state's value (a compiler-known `var`-like place until `library-state`, after which it is a `var` field), the result of a call that is a borrow (the callee may have lent anything), a `var` local, an owned local or by-value parameter (its frame ends with the pass; see D4), a `&mut` parameter or a part of one, and anything reached through them.

Durable roots outlive every group nested in theirs: a remembered value lives in a slot of an enclosing group, released only when that group is removed or the slot is computed again (D9); a top-level value lives for the program; a parameter is durable because its own caller made it so (D1, by induction from the root content, which has no reference parameters).

**Compile-time cost.** Each local binding records its durability when it is declared (one test of its initializer); each place is classified by one walk over its projections. Linear.

Rejected:
- **Treating `var` fields of durable values as durable** (the field's address lives as long as its owner): a pointer into what the field owns (a list's element, a string's text through a borrow) dangles when the field is replaced, and a pointer to the field itself, re-lent by a restart without an access, could be read while a write frees its contents (`mutable-fields-through-references` D3).
- **Treating borrows returned by calls as durable when their inputs are**: the callee may return a borrow of a `var` field of its input (a state's value getter does, after `library-state`).

### D3. Places reached through an `Rc` keep a share (user direction 2026-10-21; the rule's form autonomous)

A place that is not durable, but whose path dereferences an `Rc` after its last non-durable step and is durable from there on, is passed through a share: at the call, the composition keeps a share of that `Rc` in the group open at the call, at the call's position, and the argument is the share's contents (or a durable place below them). When the call runs again with a share of the same allocation, the kept share stays (no increment); with another, the new share is kept and the old one released at the end of the pass. So `for (todo in list.items.value) { TodoRow(todo) }` with `items: MutableState<List<Rc<Todo>>>` keeps each row's `Todo` alive whatever the list becomes, and a row skips while it is given the same item.

**Run-time cost.** Per such argument and pass: one pointer comparison; one increment (and a later decrement) when the share changes.

### D4. Temporaries and owned locals are moved into the composition (user direction 2026-10-21 for temporaries; owned locals autonomous)

An argument that is not a place (a call returning a value, a construction, a template, an arithmetic result, a closure literal, a function name, a variant constructor), or that is a whole owned local or by-value parameter of the caller (a `val` or `var` binding of a non-reference type), is moved (copied when `Copy`) into the composition at the call: kept by the group open at the call, at the call's position, until that call runs again, and the replaced value released at the end of that pass. A moved local is used up: a later use is `E5001`, with a note that a composable keeps what it is given and help suggesting `remember` (to share one value between children) or `.clone()`.

Kept temporaries compare as follows (D8): a `Copy` temporary by `==` with the kept one, kept when equal; a closure by its code and captures (D7), kept when equal; any other temporary never compares equal, so its callee always runs (as a `String` parameter always reruns today).

**Run-time cost.** One move into the kept place per temporary and pass (instead of a drop at the end of the statement); the replaced value's drop at the end of the pass.

Rejected:
- **An error for owned locals** (only temporaries written at the call would be kept): `val label = "Count: $n"; Text(label)`, Kotlin's everyday code, would need the template inlined.
- **Moving an owned local only at its last use**: the meaning of a call would depend on later code, decided by liveness after borrow checking.
- **Keeping by-value parameters in the callee's group**, so that the callee's own parameters are durable: it changes the calling convention of every composable with a by-value non-`Copy` parameter (the body would read it from its slot) for a case D4 already covers by moving the parameter on.

### D5. Anything else is `E4037` (autonomous)

A reference argument of a composable call that is not durable (D2), not reached through an `Rc` (D3) and not moved (D4) is rejected with `E4037` (`ArgumentDoesNotOutliveComposable`): "the argument for `todo` may not outlive the composable `TodoRow`", labelling the step that is not durable ("an element of the list in the `var` field `items`", "the value of the state `list.items`", "a borrow returned by `first`"), with help naming the fixes that apply: share the item (`List<Rc<Todo>>`), pass the containing object (`list`) and read the part in the callee, pass a copy or a clone (a temporary), or `remember` the value. The code is the next free one of the type checker's range, which decides captures and argument coercions (diagnostics: "a change adding an error takes the next unused code in its stage's range").

Rejected: **a borrow-checker code (`E5011`)**: the classification is syntactic and shares the type checker's capture walk (D7); the borrow checker sees MIR, where single-assignment provenance must be rebuilt (as `identity.rs` does today).

### D6. Where the classification lives (autonomous)

The type checker classifies each argument of a composable call (`crates/prism-typechecker/src/durability.rs`) and records it on the typed tree as the argument's keep kind (`Durable`, `Share { at }`, `Moved`), next to the capture kinds of D7, so the compose transform reads it instead of rebuilding provenance from MIR (`identity.rs` goes). MIR carries the keep kinds into composed bodies, where the transform emits the keep operations (D10).

**Compile-time cost.** Linear: per binding one durability flag, per argument and capture one walk of its place's projections; new shapes `durable-arguments` and `kept-callbacks` replace `borrowed-arguments`, `comparable-lambdas`, `weak-captures`, `shared-handlers` and `plain-registrations` in `crates/prism-cli/tests/compile_timing.rs`.

### D7. Callbacks are function references, and the closures the composition keeps capture what outlives them (user direction 2026-10-21 for `&() -> Unit` and plain pointers; the capture rules autonomous)

A composable takes a callback as `onClick: &() -> Unit` (any function type behind `&`, nullable or not). A reference is `Copy`, so a composable calls it, forwards it to children (`Button(onClick = onClick)`), shares it among handlers (`for (f in Filters) { Button(onClick = { onSelect(f) }) }`) and captures it, with no registration. A closure literal, function name or variant constructor given to a function-reference parameter of a composable, or of a plain function called in a composable body (D12, Rule A), is a temporary the composition keeps (D4); an owned function value (an `escaping` parameter, a call's result, a moved local) given to a composable is moved likewise.

A closure kept by the composition takes each captured path by the first rule that applies: a `Copy` path whose fields are all `val` fields is copied; a durable place (D2) is captured as a plain pointer (references, `Copy`, are copied, which is the same); a path reaching an `Rc` after its last non-durable step takes a share (D3, `shared-references` D4); an owned local of the composable is moved in (the closure owns it, as attached closures own their captures today); a `var` local is `E4028`, as today; anything else is `E4037`, at the capture. So `{ todo.toggle() }` in a row captures a pointer to the row's `todo`, `{ count.value += 1 }` a pointer to the remembered state, and `{ list.remove(todo.id) }` a pointer to `list` and a copy of `todo.id`.

The spelling follows the user's sketch: a callback is a reference to a closure the composition owns, which `&` says, as `&Todo` says that `todo` is a reference; a plain function type in a composable's signature keeps meaning an owned function value, used during the call and not kept (the composable is then not skippable), the same as anywhere else.

Rejected:
- **Compose's spelling `onClick: () -> Unit` meaning a reference in composables only**: one type with two meanings depending on the declaration it appears in (`shareable-handlers` D1 rejected the same for `attached`).
- **Keeping `attached` as the callback type**: the user asked for its removal, and it needs registration, a handle table on every call and weak captures for states.
- **Comparing kept lambdas at the receiving site** (`comparable-borrowing-lambdas`, C8 (c)): with captures that are durable pointers, copies and shares, the caller's group compares a rebuilt closure with the one it kept at that position (D8), which is what the user's "today's handler table as an implementation detail" keeps, and the callee compares one address.

**Compile-time cost.** One rule per captured path, in the capture walk the type checker already does (`captures.rs`).

### D8. Skipping compares references by address (user direction 2026-10-21)

A composable keeps each reference argument as its address and each `Copy` argument by value (no version words). A call skips when every kept argument is the same: a `Copy` value equal by `==`; a reference whose address is equal, unless the caller said it is different. The caller says *different* for a moved temporary it did not keep (D4), *static* for a constant or a durable place of a top-level value reached through `val` fields, *forwarded* for its own parameters (as today), and *uncertain* otherwise, which the callee compares. A rebuilt closure equal to the kept one keeps its address, so its callee skips; a kept share of the same allocation keeps the contents' address.

Changes that must redraw go through states, as in Compose: writing a `var` field of a durable value that a skipped child shows does not rerun it; a state's write invalidates its readers.

**Run-time cost.** One word comparison per kept reference instead of two; no `state version` call before reads; composables lose one argument per reference parameter.

### D9. A remembered value computed again gets new storage (autonomous)

When a `remember` with keys computes its value again, or its value is reset by a reload because its type changed, the new value is put in new storage, and the old value is released at the end of the pass, after the nodes and registrations of the groups that may still name it (D11). Every reference to the old value then differs by address from the new one, so every child given it reruns in the same pass. This holds today for keys (scenario "A remembered value replaced by its key is passed again by its parent") and becomes a requirement for resets.

### D10. What the composition keeps, and when it releases it (autonomous)

Kept temporaries, kept closures and kept shares belong to the group open at the call, in the order the group's calls run, and are matched with those of the group's previous run by position, as handler registrations are today (`shareable-handlers` D4, D5): the compose runtime's handler table becomes the store of kept values (`crates/prism-compose/src/handlers.rs`), with stable storage so that a kept value's address never changes while it is kept. A group that is skipped keeps them. A group removed releases them in the release order (compose, "Release Order at the End of a Pass"), where kept values take the place of handlers: the group's node, then its handler registrations, then its restart function, then its slots and kept values together, last to first, so a child group (a later slot) is released before the values it was given. A replaced or unmatched kept value is released at the end of the pass, with the pass's other releases and before its side effects run.

**Handler registrations.** `prism_ui_register_click`, `_toggle`, `_text`, `_measure_policy` and `_layout_modifier` take a function reference and give a `HandlerId` naming an entry, owned by the group open at the call, that refers to the function value without owning it (D12, Rule C). The UI calls a handler through its entry; a node naming a released entry is still `ui misuse: stale modifier handler`, reachable only through plain data a program kept itself (a `Modifier` written into a state).

### D11. No stale pointer in UI code (autonomous: the argument)

**Claim.** A pointer the composition keeps (a kept argument, a pointer capture of a kept closure, a registration's referent) points at a live value of its type whenever the program can use it.

**Argument.** A kept pointer is created only by D2 to D4 at a call in some body B whose group is G, and is held only by G's descendants (kept arguments and kept closures of calls in B and below; registrations of their nodes), since references can be stored nowhere else (struct fields hold no references, type arguments hold no borrows, and closures holding them escape only to the composition). Its referent is (a) durable for B, (b) the contents of a share G keeps, or (c) a value G keeps. (b) and (c) live until G's call runs again or G is removed, and are released at the end of that pass. (a) is a remembered value of an ancestor group A of G (or of G), a top-level value, or reached from one through `val` fields, elements and boxes of durable steps; nothing writes those steps (a `val` field of a value reached through a shared reference is never written, and the lists and boxes reached through them are never mutated), so the referent changes only when A's slot computes its value again (D9) or A is removed. In each case the event happens during a pass in which A's or G's body runs, or A or G is removed; every holder is a descendant, reached again in that pass (it is then given the new address and compares different, D8, rebuilding its kept closures and node registrations) or removed in that pass; and the old referent is released at the end of that pass, after them. A restart of a descendant alone happens only when its ancestors did not run, so its kept pointers are those of the last pass, all live. Hot reload follows the same rules: a reset value is computed again in its group's pass (D9), and a reloaded closure keeps its descriptor, whose code slot is repointed.

**What remains run-time checked.** Plain data naming a registration (`HandlerId` in a `Modifier` written into a state) and the accesses of guarded fields (`mutable-fields-through-references`).

### D12. Lambdas written in composable bodies are composition temporaries, and modifiers hold the callbacks they name (revised 2026-10-22 at the orchestrator's request, following AGENTS.md §5; the typing autonomous)

*Revision.* The first version of this packet made `clickable`, `toggleable` and `Modifier.layout` composables with explicit groups. That is rejected: it goes against "no composed modifiers" and "follow Compose", where these are plain functions (and Compose's own lint warns against composable modifier factories). The factories stay plain functions, and the guarantee moves to where the lambda is written.

**Rule A: where a lambda lives.** In a composable body (a composable function or composable lambda, not inside a nested closure that is not composable), a closure literal, function name or variant constructor given to a function-reference parameter of any callee, composable or plain (`Button(onClick = { ... })`, `Modifier.clickable { model.inc() }`), is a composition temporary: kept by the group open at the call, at its position, matched in order with the group's previous run, an equal rebuilt one keeping its storage, released in the order of D10 (today's handler registrations, as the user's "the handler table as an implementation detail"). Its captures follow D7. Everywhere else (a plain function's body, a handler, a `remember` calculation, `main`), a closure given to a reference parameter is a temporary of its statement, or of the block of the binding its call initializes, as every implicitly borrowed argument is.

**Rule B: values built from a callback hold it.** `Modifier` is a keeper (`@Keeper public struct Modifier : Copy`), and the keeper rule is generalized: the result of a call returning a keeper holds the borrows of every reference argument and of every argument holding borrows, receiver included, decided from the callee's signature as the elision rules are. So `Modifier.clickable { model.inc() }` holds a borrow of its closure and `m.padding(4.dp)` holds `m`'s. A keeper holding borrows is checked as any value holding borrows: used after them `E5006`, returned past them `E5008`, stored where borrows are not tracked (a field, payload, box, list, state, top-level value, or a generic or `escaping` parameter, `remember`'s calculation result included) `E5007`; given by value to a composable, the borrows it holds must be durable (D1, `E4037` otherwise), which composition temporaries are for the descendants of their group.

So:
- `Box(modifier = Modifier.size(20.dp).clickable { model.inc() })` in a composable works, the closure kept by the composable's group;
- `remember { Modifier.clickable { c.value += 1 } }` is `E5008` (the calculation returns a borrow of its own statement temporary) and `remember { Modifier.clickable(onClick = onClick) }` is `E5007` (a value holding a borrow given to `remember`'s generic result);
- a handler writing `saved.value = Modifier.clickable { }` into a state, or a `SideEffect` writing a modifier built in the body, is `E5007`;
- a plain helper `fun Modifier.selectable(onSelect: &() -> Unit): Modifier = clickable { onSelect() }` is `E5008` (it returns a borrow of its own temporary), while `clickable(onClick = onSelect)` forwards the caller's reference and is tied to it by the keeper rule;
- `fun main() { val m = Modifier.clickable { } }` compiles and is today's run-time misuse `modifier handlers are made only while runApp runs`, since only a pass gives a registration its owner.

**Rule C: registrations.** `prism_ui_register_click`, `_toggle`, `_text`, `_measure_policy` and `_layout_modifier` (library-private externals, called by the plain factories) register the function reference with the group open at the call during a pass: an entry owned by that group, referring to the function value without owning it, matched by position and by the referent's address alone (the old referent is never read), and released in the order of D10. Outside a pass they are the misuse above.

**Soundness.** A node names a registration through a `Modifier` (or a text field's or layout's own registration), which reached the node only as an argument of composable calls, so every borrow the `Modifier` holds is durable for the node's group (Rule B, D1): its referent is a composition temporary of an ancestor group G (Rule A), released only in a pass that runs G's call position again or removes G, or a durable place of D2. In the first case the registration was made in the same pass and group as its referent was kept and is matched with it: an equal closure keeps its storage, so the referent's address, the registration and the `HandlerId` are unchanged and the children holding the `Modifier` may skip; an unequal one gets new storage, so the registration and the `Modifier` differ, every child given it compares different and runs again in that pass (or is removed with its group), and the old referent and registration are released at the end of that pass. A restart alone happens only when its ancestors did not run, so the registrations its kept `Modifier` names are those of the last pass. A registration made in a plain function during a pass for one of its own temporaries is never named by a node (Rule B rejects every way out of the function) and is never dereferenced (matching reads only its address). Hot reload keeps closures' descriptors, whose slots are repointed, and resets remembered values into new storage (D9), so rebuilt closures capturing them compare unequal. The run-time check `ui misuse: stale modifier handler` stays as a safety net; no program code can reach it.

**Compile-time cost.** One flag (whether the closure literal is in a composable body) per closure argument, and one signature test per call returning a keeper, in the existing loan flow.

**Restriction.** A closure literal in a composable body given to a reference parameter of a plain function that only calls it is kept too, so it follows D7's capture rules (it cannot borrow a frame local; it moves owned locals). A plain function that only calls its callback takes it by value (`f: () -> Unit`), as the collection helpers do.

Rejected:
- **Modifier factories as composables** (this packet's first version): against AGENTS.md §5.
- **A marker on plain functions' parameters meaning "kept by the composition"** (a renamed `attached`, the fallback had Rule B been unsound): the user asked for `attached` to go, and Rule B carries the guarantee in types the borrow checker already tracks.
- **Keeping every lambda of a composable body, whatever the parameter** (Compose's memoization): by-value function parameters (`map`, `filter`, content lambdas) are called during the call and may borrow frame locals.

### D13. Compositions hold their content (autonomous)

`composition(content: compose () -> Unit)`, `Composition.setContent(content: compose () -> Unit)` and `runApp(..., content: compose () -> Unit)` take their content by value. A closure given to a by-value function parameter of a `@DrivesComposition` function owns its environment (one allocation, or inline in a word) and may hold borrows; the composition owns the closure until it is disposed or its content replaced (after the pass that replaces it). The borrows the content holds are held by the keeper the call returns (`@Keeper`, a `Composition`), or by the `&mut Composition` that `setContent` writes through, as attached content's weak captures were: using a borrowed value against them is `E5005`/`E5003`, outliving them `E5006`, returning them `E5008` unless tied to inputs, and storing a keeper that holds borrows where borrows are not tracked (a field, a list, a box, a state) `E5007`, which replaces `E5010` there. So `val c = composition { Screen(tick) }` keeps `tick` borrowed while `c` is used, and `fun show(s: &MutableState<Int>): Composition = composition { println(s.value) }` returns a composition tied to `s`.

Rejected: **`content: &compose () -> Unit`** (a reference to a closure in the caller's frame): `c.setContent(screen(2))` would keep a statement temporary, and every scenario passing a function value would need a `val`.

### D14. Removals (user direction 2026-10-21 for `attached`, weak captures and the replaced machinery; the list autonomous)

Removed: the `attached` modifier and function-type flag, `CoercionKind::{Attach, PlainView}`, `Rvalue::{Attach, Handle, PlainView}`, registration temporaries and their loans, `E5010` (retired, never reused); weak captures (`CaptureMode::Weak`, `Capture::Weak`), `capture fun`, `WeakReference<T>`, `State<T>.weak()`, `MutableState<T>.weak()` and `WeakReference<T>.get()` (the user's "weak ticket"), and with them `E4029`'s capture-function clauses; version words of composable signatures, `state version`, `VersionSource` and every requirement about versions; `comparable-borrowing-lambdas`' capture identities, kept-lambda records, the fifth descriptor word and the `KeepableLambda`/`KeepLambda`/`KeptLambda` operations; handlers registered outside composition and owned by temporaries, and the misuse `content kept by another composition` (content is owned by value). A state object is kept by address when passed (`&MutableState<T>`), not as a weak handle. State cells and their generational handles stay until `library-state`.

### D15. The examples keep running (autonomous)

- `attached` becomes `&` in every callback parameter (library and examples).
- The todo app: `Todo` items are shared, `items: MutableState<List<Rc<Todo>>>`; `TodoScreen` takes its holder (`list: &TodoList`), since a state's value is not durable, and reads `list.items.value` itself; rows get `todo` through its share and toggle in place (`onCheckedChange = { todo.toggle() }`, with `fun Todo.toggle()` writing `done.value`), and `onRemove = { list.remove(todo.id) }`; `FilterRow(selected, onSelect: &(Filter) -> Unit)` shares `onSelect`. The 1,000-item sessions keep their recomposition counts (one row and the count per toggle; no row while typing; each existing row skips when an item is added, since rows keep their shares).
- The reference counter shares its state: `val clicks = Rc(mutableStateOf(0))`, `fun clicker(count: &Rc<MutableState<Int>>): () -> Unit = { count.value += 1 }` (a share, `shared-references` D4), output unchanged.
- The tour: its `Modifier.layout { }` and `clickable` calls are in composable bodies, so their closures are kept (D12); `TextField(value = text.value.clone(), ...)` until `library-state`.

`examples-with-model-objects` rewrites them in their final style.

### D16. Costs (autonomous summary)

- **Compile time.** Linear: D2's flags and walks, D7's capture rules; less work in the compose transform (no provenance walk, no version locals, no hidden captures). Shapes as D6.
- **Run time.** Calls pass fewer words (no versions) and read no state version; a callback call is a direct indirect call (no table lookup, about 13 ns less per call than an attached handle); kept temporaries move instead of dropping; shares cost an increment only when they change. Equal closures rebuilt each pass compare their environments, as registrations do today. Measured on the 1,000-item app's sessions and frame benchmarks against today's numbers.

## Risks / Trade-offs

- **[Soundness of D2 and D11]** → the argument rests on `val` steps never changing, `var` fields ending durability, and every holder being a descendant reached or removed in the pass that releases a referent. The reviewer should probe: remembered values with keys and reloads, `for` over a durable list and over a state's list, `when` bindings into durable payloads, content lambdas forwarding captures, closures capturing closures, `Rc` shares replaced in a list, restarts after a removal, `setContent` while children are kept.
- **[`TextField(value = draft.value)` needs a copy until `library-state`]** → an intrinsic state's value is not durable, so this packet's examples write `draft.value.clone()`; `library-state` makes the state's getter `@ObservableRead` (a durable result), and the clones go.
- **[Owned locals moved into calls]** → `A(m); B(m)` for a local `m` is `E5001` at the second use; the help suggests `remember`.
- **[Lambdas in composable bodies are kept]** → a closure literal given to a plain function's reference parameter in a composable body follows the kept-closure capture rules (D12, Restriction); the help of `E4037` says to take the callback by value when the callee only calls it.
- **[Breadth]** → the packet touches most of the compiler's compose path. Task groups are ordered so that each commit passes `cargo test --workspace`: the new rule and keep kinds first (with `attached` still present), then the switch of callbacks, then the removals.

## Migration Plan

**BREAKING** for programs: `attached` parameters become `&` function references; `weak()`/`get()` go (an escaping closure that used them takes a share of an `Rc` instead); passing a state's value, an element of a state's list or a field of a local to a composable by reference is `E4037` (pass the state or the containing object, share items with `Rc`, or pass a copy); a local passed to a composable is moved; a `Modifier` holds the borrows of the callbacks it names, so it cannot be remembered or stored in a state. Every example and library file is migrated in this packet.

## Open Questions

None: the text-field question is answered by `library-state` (D13 there, `@ObservableRead`).
