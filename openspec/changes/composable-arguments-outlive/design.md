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

A composable takes a callback as `onClick: &() -> Unit` (any function type behind `&`, nullable or not). A reference is `Copy`, so a composable calls it, forwards it to children (`Button(onClick = onClick)`), shares it among handlers (`for (f in Filters) { Button(onClick = { onSelect(f) }) }`) and captures it, with no registration. A closure literal, function name or variant constructor given to a function-reference parameter of a composable is a temporary the composition keeps (D4); an owned function value (an `escaping` parameter, a call's result, a moved local) is moved likewise.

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

**Handler registrations.** `prism_ui_register_click`, `_toggle`, `_text`, `_measure_policy` and `_layout_modifier` take a function reference and give a `HandlerId` naming an entry, owned by the group open at the call, that refers to the function value without owning it (the referent outlives the group, D1, since only composables call them, D12). The UI calls a handler through its entry; a node naming a released entry is still `ui misuse: stale modifier handler`, reachable only through plain data a program kept itself (a `Modifier` written into a state).

### D11. No stale pointer in UI code (autonomous: the argument)

**Claim.** A pointer the composition keeps (a kept argument, a pointer capture of a kept closure, a registration's referent) points at a live value of its type whenever the program can use it.

**Argument.** A kept pointer is created only by D2 to D4 at a call in some body B whose group is G, and is held only by G's descendants (kept arguments and kept closures of calls in B and below; registrations of their nodes), since references can be stored nowhere else (struct fields hold no references, type arguments hold no borrows, and closures holding them escape only to the composition). Its referent is (a) durable for B, (b) the contents of a share G keeps, or (c) a value G keeps. (b) and (c) live until G's call runs again or G is removed, and are released at the end of that pass. (a) is a remembered value of an ancestor group A of G (or of G), a top-level value, or reached from one through `val` fields, elements and boxes of durable steps; nothing writes those steps (a `val` field of a value reached through a shared reference is never written, and the lists and boxes reached through them are never mutated), so the referent changes only when A's slot computes its value again (D9) or A is removed. In each case the event happens during a pass in which A's or G's body runs, or A or G is removed; every holder is a descendant, reached again in that pass (it is then given the new address and compares different, D8, rebuilding its kept closures and node registrations) or removed in that pass; and the old referent is released at the end of that pass, after them. A restart of a descendant alone happens only when its ancestors did not run, so its kept pointers are those of the last pass, all live. Hot reload follows the same rules: a reset value is computed again in its group's pass (D9), and a reloaded closure keeps its descriptor, whose code slot is repointed.

**What remains run-time checked.** Plain data naming a registration (`HandlerId` in a `Modifier` written into a state) and the accesses of guarded fields (`mutable-fields-through-references`).

### D12. Functions that keep a callback are composables (autonomous)

A plain function cannot keep a function reference past its call: its argument may be a statement temporary of its caller. So the toolkit functions that register a callback for a node become composables with explicit groups (`@ExplicitGroupsComposable compose fun Modifier.clickable(...)`, `toggleable`, `Modifier.layout`, and the internal text-field and policy helpers), whose arguments the composable rule guarantees (D1). `Button`, `Checkbox`, `TextField`, `Layout` and the containers already are composables. A modifier with a callback is therefore built only in composable code: `Modifier.clickable { }` in `main` or in a handler is a compile error (a composable call outside a composable context) instead of today's run-time misuse, and `remember { Modifier.clickable { } }` is rejected the same way. These factories start no group, remember nothing and compose nothing (compose, "Composables With Explicit Groups"), so the principle "no composed modifiers" holds: modifiers stay plain data, and only the factory's calling convention is composable. The `ui` spec records the deviation from Compose, where `Modifier.clickable` is a plain function.

Rejected:
- **Keeping lambdas given to any function-reference parameter in composable bodies** (Compose memoizes every lambda in a composable body): a plain function receiving the reference could wrap it in a closure of its own (`fun Modifier.selectable(onSelect: &() -> Unit) = clickable { onSelect() }`), which is a statement temporary of the plain function, and register that: a dangling pointer, unless a type-level marker said "kept by the composition", which is `attached` again.
- **A parameter marker on plain functions** (a renamed `attached`): the user asked for its removal, and the composable calling convention already carries the guarantee.

### D13. Compositions hold their content (autonomous)

`composition(content: compose () -> Unit)`, `Composition.setContent(content: compose () -> Unit)` and `runApp(..., content: compose () -> Unit)` take their content by value. A closure given to a by-value function parameter of a `@DrivesComposition` function owns its environment (one allocation, or inline in a word) and may hold borrows; the composition owns the closure until it is disposed or its content replaced (after the pass that replaces it). The borrows the content holds are held by the keeper the call returns (`@Keeper`, a `Composition`), or by the `&mut Composition` that `setContent` writes through, as attached content's weak captures were: using a borrowed value against them is `E5005`/`E5003`, outliving them `E5006`, returning them `E5008` unless tied to inputs, and storing a keeper that holds borrows where borrows are not tracked (a field, a list, a box, a state) `E5007`, which replaces `E5010` there. So `val c = composition { Screen(tick) }` keeps `tick` borrowed while `c` is used, and `fun show(s: &MutableState<Int>): Composition = composition { println(s.value) }` returns a composition tied to `s`.

Rejected: **`content: &compose () -> Unit`** (a reference to a closure in the caller's frame): `c.setContent(screen(2))` would keep a statement temporary, and every scenario passing a function value would need a `val`.

### D14. Removals (user direction 2026-10-21 for `attached`, weak captures and the replaced machinery; the list autonomous)

Removed: the `attached` modifier and function-type flag, `CoercionKind::{Attach, PlainView}`, `Rvalue::{Attach, Handle, PlainView}`, registration temporaries and their loans, `E5010` (retired, never reused); weak captures (`CaptureMode::Weak`, `Capture::Weak`), `capture fun`, `WeakReference<T>`, `State<T>.weak()`, `MutableState<T>.weak()` and `WeakReference<T>.get()` (the user's "weak ticket"), and with them `E4029`'s capture-function clauses; version words of composable signatures, `state version`, `VersionSource` and every requirement about versions; `comparable-borrowing-lambdas`' capture identities, kept-lambda records, the fifth descriptor word and the `KeepableLambda`/`KeepLambda`/`KeptLambda` operations; handlers registered outside composition and owned by temporaries, and the misuse `content kept by another composition` (content is owned by value). A state object is kept by address when passed (`&MutableState<T>`), not as a weak handle. State cells and their generational handles stay until `library-state`.

### D15. The examples keep running (autonomous)

- `attached` becomes `&` in every callback parameter (library and examples).
- The todo app: `Todo` items are shared, `items: MutableState<List<Rc<Todo>>>`; `TodoScreen` takes its holder (`list: &TodoList`), since a state's value is not durable, and reads `list.items.value` itself; rows get `todo` through its share and toggle in place (`onCheckedChange = { todo.toggle() }`, with `fun Todo.toggle()` writing `done.value`), and `onRemove = { list.remove(todo.id) }`; `FilterRow(selected, onSelect: &(Filter) -> Unit)` shares `onSelect`. The 1,000-item sessions keep their recomposition counts (one row and the count per toggle; no row while typing; each existing row skips when an item is added, since rows keep their shares).
- The reference counter shares its state: `val clicks = Rc(mutableStateOf(0))`, `fun clicker(count: &Rc<MutableState<Int>>): () -> Unit = { count.value += 1 }` (a share, `shared-references` D4), output unchanged.
- The tour: its `Modifier.layout { }` and `clickable` calls are already in composables.

`examples-with-model-objects` rewrites them in their final style.

### D16. Costs (autonomous summary)

- **Compile time.** Linear: D2's flags and walks, D7's capture rules; less work in the compose transform (no provenance walk, no version locals, no hidden captures). Shapes as D6.
- **Run time.** Calls pass fewer words (no versions) and read no state version; a callback call is a direct indirect call (no table lookup, about 13 ns less per call than an attached handle); kept temporaries move instead of dropping; shares cost an increment only when they change. Equal closures rebuilt each pass compare their environments, as registrations do today. Measured on the 1,000-item app's sessions and frame benchmarks against today's numbers.

## Risks / Trade-offs

- **[Soundness of D2 and D11]** → the argument rests on `val` steps never changing, `var` fields ending durability, and every holder being a descendant reached or removed in the pass that releases a referent. The reviewer should probe: remembered values with keys and reloads, `for` over a durable list and over a state's list, `when` bindings into durable payloads, content lambdas forwarding captures, closures capturing closures, `Rc` shares replaced in a list, restarts after a removal, `setContent` while children are kept.
- **[`TextField(value = draft.value)` needs a copy]** → a state's value is not durable, so the canonical Compose text field is written `TextField(value = draft.value.clone(), ...)` until a state-based text field (Compose's `TextFieldState`) exists. This follows from the table's last row; see the report and `decisions-for-review.md`.
- **[Owned locals moved into calls]** → `A(m); B(m)` for a local `m` is `E5001` at the second use; the help suggests `remember`.
- **[Composable modifier factories]** → a deviation from Compose's signatures (D12), recorded in `ui`.
- **[Breadth]** → the packet touches most of the compiler's compose path. Task groups are ordered so that each commit passes `cargo test --workspace`: the new rule and keep kinds first (with `attached` still present), then the switch of callbacks, then the removals.

## Migration Plan

**BREAKING** for programs: `attached` parameters become `&` function references; `weak()`/`get()` go (an escaping closure that used them takes a share of an `Rc` instead); passing a state's value, an element of a state's list or a field of a local to a composable by reference is `E4037` (pass the state or the containing object, share items with `Rc`, or pass a copy); a local passed to a composable is moved; `Modifier.clickable` and friends are composables. Every example and library file is migrated in this packet.

## Open Questions

- **`TextField(value: &String)` against a state's value** (see Risks): keep Compose's classic API with an explicit `.clone()` at the call, or add Compose's newer state-based text field later. The packet keeps the classic API and the clone.
