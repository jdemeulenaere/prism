# Design: mutable-fields-through-references

## Context

See `proposal.md`. Second packet of C9 (`docs/milestone-2-review-notes.md`, "C9: composable arguments outlive their composable", agreed by the user on 2026-10-21). The user's directions it implements: "anyone with a `&Todo` can mutate its fields. It just can't change the Todo we are referencing, just like Kotlin"; "an `Rc` should really just be a shared reference, mutable or not depends on the referenced struct fields"; and, from the Parts list, "`var` fields writable through any reference or share (simple fields freely; memory-owning fields with a run-time exclusivity guard, Swift's precedent, so `for (s in a.items) { b.items = listOf() }` is a located run-time error rather than a use after free)". Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990`. `struct-field-defaults` (proposed before this packet) touches none of the requirements modified here. Every MODIFIED block was copied from the current main text and keeps all of its scenarios, rewriting only those whose expected result this change reverses.

**Reconciliation (apply, 2026-10-22).** Re-based on the main specs after `struct-field-defaults` was archived (`b5adf613`): that change touched none of the requirements modified here, so every MODIFIED block still matched its main text. Reading the main specs for scenarios this change reverses without naming them found three more, now MODIFIED blocks: operators "Mutable Index Positions Call the Mutable get" (a write of a `var` field of `a[...]` no longer needs the `mut` `get`: it calls it when the indexed value is a mutable place, so a write through a `&mut` stays exclusive, and the shared one otherwise; "No mutable get" now rejects `&mut b[0]`), operators "Loop Variables Are What next Returns" (the loop bodies write `*item`, since `item.name = "x"` is now accepted through a shared `item`) and type-system "Compound Assignment Typing" (`q.y += 1` on a `val` parameter is accepted). The collections scenario no longer says that `b.items[0] = 1` holds an access: an `Int` element frees nothing when replaced (D3).

**Dependencies.** None before it. `shared-references` (an `Rc` deref is a shared layer), `writable-extension-properties` (setters writing through `&this`), `composable-arguments-outlive` (a `var` field ends durability) and `library-state` (the state's value as a guarded field, handed out by its getter) rely on this packet's rules, in particular D5 and D6.

Current state:

- **Field writes** need every hop mutable: a `var` binding or a `&mut` root, `var` fields, no shared `&` (`contents_writable` in `crates/prism-typechecker/src/checker.rs`; type-system "Static Type Inference and Assignment Compatibility", scenario "Mutability of nested field places"). `fun g(u: &User) { u.age = 3 }`, `fun f(u: User) { u.age = 3 }` and a write in `fun User.bad()` are `E4003` (probed).
- **The one precedent of run-time exclusivity is state** (`owned-state` D3, D4): outside composable contexts a borrow of a non-`Copy` state value holds the state's flag through a guard local from the borrow to the end of its statement or of its `val`'s block (mir "Flags Outside Composition End With Their Scope", lowered by `crates/prism-mir/src/build/state.rs`), a conflicting access is `panic: state accessed while borrowed`, a borrow used after its guard is `E5006`, and returning one from a plain function is `E5008`. A `Copy` read and a whole write hold the flag only during their call.
- **Closures capture paths** (references, "Closures Capture Paths"), through `val` references and boxes, stopping at indices, safe navigations, states' values and calls.
- **Compose identities** (compose, "A Borrowed Argument's Identity Is Its Address and Its Source's Version") trust parts of borrowed parameters and of remembered and top-level values to keep their data while their source's version is unchanged: true today because nothing can write through a shared borrow.

## Goals / Non-Goals

**Goals:**
- Kotlin's model for fields: anyone holding a reference may write its `var` fields; nobody but an exclusive owner replaces the whole value.
- Memory safety without a garbage collector or reference counting: replacing a field whose value owns memory while something borrows into it is a located run-time error.
- Zero run-time cost for `Copy` fields and for code that never borrows a guarded field; constant cost per guarded borrow otherwise.
- Static errors wherever one body shows the conflict; linear compile time.

**Non-Goals:**
- `MutableState`'s value: it keeps its compiler-known flags until `library-state` makes it a guarded field like any other.
- Eliding accesses statically (proving no alias exists) beyond D4's rule for writes; a later optimization.
- Thread safety: accesses are per thread; Prism programs are single-threaded today.
- Interior mutability of list elements or box contents outside `var` fields (`xs[0] = v` through `&List` stays `E4003`).

## Decisions

### D1. `var` fields are writable through any path (user direction 2026-10-21)

A `var` field is a mutable place wherever it is reached: through `&T`, `&mut T`, an owned `val` or `var` binding (a parameter included), a `val` field, a list element, a box, a top-level value or `this` in any extension. It may be assigned, compound-assigned, borrowed with `&mut`, iterated with `&mut`, and be the receiver of a `mut fun`. `val` fields are never assigned and never mutably borrowed, through any path. The value a reference points at is never replaced through a shared reference: `*r = v` needs `&mut` at every layer, `mut fun` receivers that are not `var` fields need a `var` binding, `&mut` or a temporary, and list elements are written through a mutable list (references "Writing Through a Mutable Reference", collections "Writing Elements Needs a Mutable List", unchanged except for element *fields*).

So `fun g(u: &User) { u.age = 3 }`, `fun User.bad() { this.name = "" }`, `val t = Todo(1); t.done = true` and `for (t in todos) { t.done = true }` all typecheck; `fun g(u: &User) { u.id = 3 }` (a `val` field) and `fun r(u: &User) { *u = User(...) }` stay `E4003`. The `E4003` help stops suggesting `for (x in &mut xs)` for field writes.

**Compile-time cost.** One `var` test per hop instead of a mutability walk; no new pass.

Rejected:
- **Writable fields only through `&mut`** (today): not the user's model, and it forces `&mut` through composables, which cannot be held by several children.
- **A separate `Cell`-like library type for interior mutability** (Rust): every Kotlin `var` field would need wrapping and unwrapping, against "just like Kotlin".

### D2. Simple fields are unchecked; guarded fields are `var` fields of non-`Copy` types (user direction 2026-10-21 for the split; the classification autonomous)

A `var` field whose declared type is `Copy` (by its markers; a type parameter only through a `Copy` bound) is *simple*: replacing it frees nothing, so reads, writes and borrows of it cost nothing more than today. Every other `var` field is *guarded*: `String`, `List<T>`, `Heap<T>`, structs and enums that are not `Copy`, function values, states, and unbounded type parameters. A borrow of a simple field through a shared path may see the value change under it, which is memory-safe since `Copy` values hold no pointer and own nothing (struct fields hold no references, syntax "Struct Field Borrow Prohibition").

**Compile-time cost.** One marker lookup per field access.

Rejected: **guarding every `var` field**: a check on every counter increment for no safety gain.

### D3. Accesses: what a borrow or write of a guarded field holds, and for how long (user direction 2026-10-21 for the run-time guard; the rules autonomous)

- **Borrows.** Every borrow of a guarded field, or of a place reached through one (an element of its list, a field of its struct, its box's contents), explicit or implicit (arguments, receivers, `for` iterables, `when` subjects, template parts, captures), holds an *access* to each guarded field its path crosses: shared for a shared borrow, exclusive for a mutable borrow or `mut fun` receiver at the field it ends at, and shared for the guarded fields before that one. An exclusive borrow taken through a shared layer of a place reached through a guarded field (an element `&mut a.items[0]`) also holds an exclusive access to that place's memory.
- **Duration.** An access lasts from the borrow to the end of its statement, or to the end of the block of the `val` or `var` binding it initializes when that binding's type can hold a borrow (references "Values Hold Only the Borrows Their Type Can Reach"), on every path out of that scope: the scope today's state guards use, so `for (s in a.items) { ... }` holds its access for the whole loop.
- **Writes.** An assignment or compound assignment of a guarded field is an exclusive access for the write alone.
- **Conflicts.** Two accesses conflict when their memory overlaps (the same field, or one field inside the other) and at least one is exclusive; accesses held for one borrow never conflict with each other. A new access that conflicts with a held one ends the program with the run-time error `field accessed while borrowed`, located at the new access (the write, borrow or call that failed).

So `for (s in a.items) { b.items = listOf() }` with `b` the same object as `a` fails at `b.items` on its first iteration; `val first = &a.items[0]; b.items.add(x)` fails at the call of `add`; `a.items[0].title = "x"` while another alias iterates `a.items` succeeds (the list is only read).

**Compile-time cost.** One access decision per borrow or write of a field place, from its path and the scope the MIR builder already tracks for temporaries and state guards; linear.

Rejected:
- **Per-borrow precision (accesses ending at the borrow's last use)**: it needs the borrow checker's liveness fed back into lowering, which today's state guards avoided; the statement and binding scopes are the ones Prism already uses for temporaries and guards, and D6 removes the cases where they would be too long.
- **One access per object instead of per field**: `for (s in a.items) { a.title = "x" }` would fail for no reason.

### D4. Writes through owned and `&mut` roots need no check; borrows through them still take accesses (autonomous)

A write or exclusive borrow of a guarded field whose path crosses no shared layer (no `&T`, and later no `Rc`) is checked statically, as today: the borrow checker rejects it while a borrow of an overlapping place or of a prefix is live in the body (`E5004`, `E5003`), and no other body can hold an access to memory reached only through an owned local or an exclusive borrow, since lending it shared would be a live loan. Borrows of guarded fields take accesses whatever their root, because a body may lend the owner shared while it borrows a field (`f(&a.items, &a)`), and the callee's write through its shared reference must see that access.

**Compile-time cost.** One flag per path (whether it crosses a shared layer), known while typing the place.

**Run-time cost.** Accesses for borrows rooted in locals cost the same as others (D8); a later optimization may elide those the borrow checker proves no shared loan can see (non-goal).

Rejected: **a static rule forbidding a shared borrow of an owner while one of its guarded fields is borrowed**: it would reject harmless code (`f(&a.items, &a)` where `f` only reads) and still need the run-time check for paths through shared layers.

### D5. Returned borrows hand their accesses to the caller (autonomous)

A function, extension, closure or composable whose result type can hold a borrow returns with every access it took that is still held at its `return` (including those of open `val` blocks) left in place; its caller ends them where the call's temporary scope ends: the end of the statement holding the call, or the block of the binding the call initializes when that binding can hold a borrow. A function whose result holds no borrow ends every access it took before returning. So `fun first(a: &Bag): &String = &a.items[0]` is valid and `println(first(bag))` holds `bag.items` shared while `println` runs; and a getter returning a borrow of a guarded field (`library-state`'s `MutableState<T>.value`) needs no compiler knowledge of its type.

This is the rule state values do not have today (a plain function returning a borrow of a state's value is `E5008`); `library-state` replaces that state rule with this one.

**Compile-time cost.** None per body beyond the access scopes; per call whose result can hold a borrow, one saved depth (D8).

Rejected:
- **`E5008` for returned borrows of guarded fields** (today's state rule): getters could not lend a guarded value, so `library-state` could not be ordinary Prism.
- **Access tokens returned beside the result**: an ABI change for every function returning a borrow, and the caller would end them at the borrow's last use, which lowering does not know (D3).

### D6. Copy reads and assigned values end their accesses early (autonomous)

- A borrow, or a returned borrow, used only to copy a `Copy` value out where it is read (copy-out, references "Copy-Out From References") holds its accesses only until the copy is made, as a `Copy` state read holds its flag only during its call today.
- An assignment evaluates its value, then, when the value's type holds no borrow, ends the accesses taken while evaluating it, then writes the target. So `a.items = a.items.filter { it.done }` and `count.value = count.value + 1` (with `library-state`) write after their reads' accesses ended. A value that holds a borrow keeps them, and writing the target while they are held fails as D3 says.

**Compile-time cost.** Two decisions at copy-outs and assignments, from the types alone.

### D7. The borrow checker keeps its static rules and reports uses after an access (autonomous)

- Conflicts visible in one body stay compile errors: a write or mutable borrow of a `var` field through a shared reference is a mutable loan of that place for the body's conflict checks, so `val s = &r.items; r.items = x; use(s)` is `E5004` at compile time.
- A borrow of a guarded field, or anything derived from it, used after the scope of its access ended is `E5006` ("a borrow of the field 'items' outlives its access", labelling the end of the statement or block), as for state values today (`StateFlagEnded` generalizes to `FieldAccessEnded`). Help: bind the borrow with `val`, or copy or clone the value.
- **Owning closures copy only paths of `val` fields** (ownership, "Owning Closures Copy the Paths They Can"): a `var` field of a `val` binding can now be written, so a copy made where the closure is built would not see a later write; such a path makes the closure own the whole binding, which no later code can write. The requirement is replaced by "Owning Closures Copy the Val Paths They Can", whose scenario "A var field of a val binding is not copied" replaces "A var field of a val binding is copied" (`E5001` at the later use of the binding). Rejected: keeping the copy as a snapshot, which would silently show stale values where Kotlin shows the write.
- **Captured paths stop before a guarded field reached through a shared reference** (references "Closures Capture Paths"): a closure reading `r.items` with `r: &Bag` captures `*r` and takes its access each time its body runs, as a Kotlin lambda reads the property when it runs. A closure would otherwise hold an access for its binding's whole block. Paths through owned roots keep capturing the field (the borrow checker sees those conflicts).

**Compile-time cost.** One more end condition in the capture walk (`captures.rs`); the `E5006` check reuses the state-guard path of `crates/prism-borrowck` with the guard's origin generalized.

### D8. Representation: a per-thread access stack (user direction 2026-10-21: Swift's precedent; the layout autonomous)

The runtime keeps, per thread, a stack of held accesses, each the start and size of the memory accessed, its kind and the group of the borrow that took it, as Swift's runtime keeps a per-thread set of active accesses for class properties. `prism_rt_access_begin(address, size, kind, location)` scans the stack for a conflicting entry (D3), ends the program located at `location` if one exists, and pushes the access; `prism_rt_access_depth()` gives the stack's depth and `prism_rt_access_end_to(depth)` ends every access above it. Scopes are nested and accesses end with them, so ends are always the top of the stack: a statement or binding block saves the depth where it starts and ends its accesses by restoring it; a call whose result can hold a borrow is bracketed by the caller's scope, not its own (D5). The stack lives in `crates/prism-runtime` (`access.rs`) so that every thread and the compose runtime share one mechanism. Struct layouts do not change.

**Run-time cost.** A guarded borrow: one call that scans the held accesses (rarely more than a few) and pushes one entry, and a depth restore at its scope's end. A write through a shared layer: one scan. Simple fields and code without guarded fields: nothing. A loop over a guarded field pays once per loop, not per element. Measured by a new benchmark of a 1,000-element loop that borrows a guarded field per iteration.

Rejected:
- **A flag word per guarded field** (Rust's `RefCell`): constant-time checks, but every struct with a non-`Copy` `var` field grows by a word per such field, changing the layouts and hot-reload fingerprints of most program types.
- **Deferring the drop of replaced values to a safe point** (old values stay valid while borrowed): unbounded memory in loops that write a field repeatedly, and a hidden garbage-collection-like cost the user rejected.

### D9. Top-level values (autonomous)

A top-level binding stays immutable (ownership, "No Mutable Top-Level State": a top-level `var` is `E2001`), but its value's `var` fields are writable through any path, as a top-level state's value already is. Top-level values live in the program's value table, which is writable memory (code-generation, "top-level storage in the program's value table"). Hot reload keeps their values across reloads under today's rules (hot-reload, "top-level values across reloads").

Rejected: **rejecting top-level values whose types reach a `var` field**: it would also reject today's top-level states (execution, "A top-level state").

### D10. Compose identities until `composable-arguments-outlive` (autonomous)

Kept identities assume a borrowed part does not change while its source's version does not; a `var` field written through a shared reference breaks that assumption without a version. Until `composable-arguments-outlive` replaces identities by durability: a borrow of a part of a borrowed parameter, a remembered value or a top-level value reached through a `var` field (simple or guarded) has no identity, so its callee runs in a replaceable group, and a borrow of a top-level value's `var` field is not static (compose, "Callers Say What They Know of Each Argument"). Comparable lambdas' borrowed captures follow the same rule (compose, "Lambdas Given to Plain Parameters Are Kept by Their Identity" defers to the identity requirement).

**Compile-time cost.** One `var` test per projection in `identity.rs`'s backward walk.

### D11. Costs (autonomous summary)

- **Compile time.** Linear: a marker test per field access, an access decision per borrow or write of a field, a flag per path. New shape `guarded-field-accesses` (bodies borrowing and writing guarded fields through references, in loops and nested blocks, at 256, 1,024 and 4,096) in `crates/prism-cli/tests/compile_timing.rs`.
- **Run time.** D8. The examples have no guarded `var` field today, so their frame times are unchanged; `library-state` measures the state path again.
- **Measured (apply, release build, idle machine).** `access_timing.rs`: 10 million borrows of a guarded field, one per iteration of a 1,000-element loop, take 39 ms more than the same loops over a `val` field, 3.9 ns per access begun and ended; 10 million calls returning a borrow take 20 ms more than before this change, 2.0 ns per call for the two depth reads of its bracket (a follow-up could read the depth inline). `app_frame_timing.rs` against the commit before this change: the todo app's toggle frame median 3.49 ms both, typing recomposition 2.87 ms against 2.77 ms (within run-to-run noise), resize layout 0.741 ms against 0.750 ms, first frame 46.3 ms cold and 4.4 ms warm against 45.9 ms and 4.4 ms. `compile_timing.rs`'s `guarded-field-accesses` (`n` functions, each with a `val` borrow, a mutating call, a write, a loop and a returned borrow of guarded fields) grows x4.1 to x4.2 per x4 in the borrow check and passes `PRISM_ASSERT_TIMING=1` with every other shape; one body of `n` such items grows x4.8, as `guarded-state-accesses` does.

### D12. A replaced value is dropped after the write (autonomous, found while applying)

A drop hook can reach a top-level value, whose `var` fields this change makes writable. Lowering `x.f = v` as "drop the old value, then store the new one" let a hook of the old value read `Global.inner.c.x` while `Global.inner` held a value half dropped (its sibling box already freed): a use after free with no borrow, so no access to catch it. The backend now lowers the drop that precedes a write of the same place reached through a reference as a replacement: the old value is moved to the stack, the new one stored, then the old one dropped, under the write's access. `clear()` empties its list before dropping the elements. A hook then sees the new value, or no element; one that borrows the field being written meets the write's access (references, "A Replaced Value Is Dropped After the Write"). The MIR keeps its drop-then-write shape, which the borrow checker already reads as a replacement.

**Compile-time cost.** None. **Run-time cost.** One copy of the old value's bytes per such write.

Rejected: an access on every in-place `Copy` read (a check on every read of a list element or a field); forbidding drop hooks to read top-level values (a hook may legitimately log through one).

## Implementation notes (apply, 2026-10-22)

What the implementation settled where the decisions above left room, each logged in `docs/decisions-for-review.md`:

- **Accesses per borrow (D3).** A borrow takes one access per run of guarded fields between two indirections (a dereference or an element), the run's innermost, whose memory holds every outer field of the run: an access to `a.inner` beside one to `a.inner.items` would make the borrow conflict with itself, and a write of `a.inner.name` would conflict with a borrow of `a.inner.items` for nothing. A mutable borrow through a shared layer makes the last of them exclusive, even past an indirection after it (`&mut a.items[0]` takes `a.items` exclusively), unless the borrowed place is a `Copy` value past the indirection, which owns nothing and takes an exclusive access to itself. A write takes one exclusive access, when its value owns memory and it is reached through a shared layer (a shared reference, a top-level value, a capture through a shared reference) and through a guarded field, for the write and the old value's drop (D12): to the written field, or, for an element or a box's contents, to the last guarded field before it. `b.items[0] = 1` writes an `Int` and takes none. (Review fix: an access to the element alone missed borrows reaching into it through the field's value in another body, `h(bag.items, bag)` walking `xs[0]` while the write freed it; the field is what those borrows' accesses hold.)
- **Records, not saved depths (D8).** An access is recorded in an `Int` local of the new kind `LocalKind::AccessRecord` (`prism dump-mir`: `_5 = access begin shared (*_1).items for _4`, `access end _5`), `-1` from the body's entry and again once its accesses end, without storage markers. Ending marks accesses ended and pops the ended ones at the top of the stack: restoring a saved depth would end a binding block's access taken after one of its own statement's (`val x = pick(&a.items, b)` holds the statement's access below the block's). Records let an access belong to an enclosing scope though it was taken on some paths only (a nullable view converted in a branch, an `if` choosing a borrow), ending nothing on the others. Ending costs a call, not a store.
- **Which scope holds an access.** The block of a binding whose initializer reaches the borrow through coercions, conversions, the places borrowed, branches, block tails and an accessor's call (`val first: &Item = &b[0]`); else the scope of the temporary holding the borrow, within the innermost loop iteration; else the statement's.
- **The borrow checker (D7).** `BeginAccess` and the depth after a bracketed call give their holder a loan of the record (`LoanKind::Access`); the access's end is the end of the record's storage for the conflict check, so a use after it is `E5006` (`FieldAccessEnded`). Returning through a body whose result holds a reference hands the accesses over (`access hand over`), untying their holders.
- **Returned borrows (D5).** Only calls whose result holds a reference outside a function type are bracketed: an escaping function value, which a body returns, holds no borrow. A body hands over the accesses of the scopes its returns and its value leave (body value, block tails, branches). A bracket that left nothing held makes no end call.
- **Ending early (D6).** A call whose result holds no borrow ends the accesses of its operands with itself, generalizing the state guards' rule (`b.items.add(b.items.size)`); an assignment or compound assignment through a shared layer of a guarded target evaluates its value, or its read and operator, in a scope of its own.
- **Closures (D7).** A closure's borrowed capture that crosses a guarded field (through an owned root, since paths through a shared reference stop before one) takes a shared access for as long as the closure value, extended to a binding's block like a borrow; capture modes are decided later, by the borrow checker, and a mutable capture's exclusivity is static. A capture through a shared reference is a shared layer for the closure body's writes. A stopped path records the field it stops at, so `E5007`'s help still names it (`val sRef = h.s.weak()`).
- **Guarded fields are a property of the declaration (task 2.2).** `TypeTable::is_guarded_field` answers from the field's declared type and the struct's type parameter bounds, so the typed tree records no flag; MIR asks it per field projection.
- **Indexed elements.** A write of a `var` field of `a[...]` calls the `mut` `get` when the indexed value is a mutable place, keeping writes through a `&mut` exclusive, and the shared one otherwise.
- **An internal check.** The allocation check reports field accesses still held when `main` returns, an internal error no fixture shows.

## Review (2026-10-22)

Adversarial probes under `--check-allocations` found three defects, each fixed with fixtures and logged in `docs/decisions-for-review.md`:

- **Element writes freed lists other bodies walked.** `b.items[0] = listOf()` and `b.items[0].clear()` took an exclusive access to the element only, which a callee walking `xs[0]` of a `&bag.items` argument never held: a segmentation fault. Element and box-content writes and non-`Copy` mutable borrows past a guarded field now take that field exclusively (references, "Replacing an Element Takes Its Guarded Field"); a `Copy` element keeps an access to itself, so mutating one while the list is read still works.
- **A closure replacing its own field freed itself while running.** A call of a function value in a guarded field took no access; it now takes a borrow's (references, "A Function Value Called in a Guarded Field Holds an Access").
- **Reads of a state held in a `var` field were `E5006`.** The access ended before the state guard that reads the same borrow; a scope now ends a guard's accesses right after the guard.

The bracket of calls returning a reference (2.0 ns per call, confirmed) cannot be elided by signature, since a body may hand over accesses of top-level values or of borrows its result does not derive from; a thread-local depth read without the `RefCell` saved only 0.24 ns. It is a `ROADMAP.md` follow-up (a calling convention returning the handed-over range, or inline thread-local reads). `compile_timing` passed `PRISM_ASSERT_TIMING=1` and `app_frame_timing` matched the apply-time numbers (typing recomposition median 1.3 ms, resize layout 0.741 ms, first frame 47.1 ms cold and 4.5 ms warm; the paced p99 targets missed before this change too).

## Risks / Trade-offs

- **[Precision of the access rules]** → D3's rules (one access per guarded field crossed, exclusive accesses for exclusive borrows through shared layers) are the soundness argument; the reviewer should probe paths through lists of structs, boxes in `var` fields, nested `var` fields, `when` bindings into payloads, closures and returned borrows. Any hole is a use after free.
- **[Run-time errors Kotlin would not have]** → `for (t in a.items) { a.items = listOf() }` is a run-time error in Prism and fine in Kotlin (which iterates the old list). The user chose the error. Static errors catch the cases visible in one body.
- **[Accesses scoped to statements, not last uses]** → a borrow bound to a `val` holds its access to the block's end, so a later write in the same block fails at run time even after the borrow's last use. The borrow checker reports the same pattern statically when the write goes through the same root (`E5004`); through an alias it is a run-time error. Narrowing scopes to last uses is a possible later refinement.
- **[Cost on hot paths]** → a guarded borrow per iteration of a hot loop pays two calls (3.9 ns); loops over guarded fields pay once. Every call returning a reference pays its bracket (2.0 ns), guarded fields or not.
- **[Accesses held by returned borrows]** → a callee hands over every access still held at its return, including those of `val` borrows its returned value does not derive from, so they last as long as the caller's statement or binding.

## Migration Plan

No source changes: every program that typechecks today keeps its meaning (writes that were `E4003` become valid). Fixtures expecting `E4003` for `var`-field writes through shared paths are updated (type-system, extension-functions, collections scenarios rewritten in the MODIFIED blocks).

## Open Questions

None for the user beyond the recorded decisions.
