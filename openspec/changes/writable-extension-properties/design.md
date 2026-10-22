# Design: writable-extension-properties

## Context

See `proposal.md`. Fourth packet of C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21). The user's direction it serves: "I just want `MutableState` to be in a pure separate library that the compiler isn't aware of" (`library-state`). Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990`, plus `mutable-fields-through-references` (setters write `var` fields through a shared `this`; returned borrows hand their accesses to the caller). Every MODIFIED block was copied from the current main text.

**Reconciliation (apply, 2026-10-22).** Re-based on the main specs after `struct-field-defaults`, `mutable-fields-through-references` and `shared-references` were archived (`7675a3fc`): the syntax block "Extension Property Declarations Are Restricted" now names `Rc<...>` receivers beside `Heap<...>` (`shared-references`), and its misplaced-setter scenario gains two setters; the extension-functions block "An Extension Property Read Calls Its Getter" still matched its main text. The syntax requirement "Intrinsic Writable Properties" rejected every `var` property without `intrinsic`, so it is now MODIFIED: such a property declares a getter and a setter, and its scenario "Writable extension properties need intrinsic" keeps its name (fixtures are named after it) and its forms, which still lack accessors. The safe-navigation sentence of D4 was dropped: `a?.b = c` is a syntax error for every target (syntax "Pratt Expression Precedence and Associativity"), so `r?.name = v` stays `E2001`, as for a field. Checking the interplay with the run-time field guard of `mutable-fields-through-references` added requirements and fixtures the packet left implicit: a setter's value is evaluated, and its accesses ended when it holds no borrow, before the setter runs, as an assignment's value (its D6), so `b.value += "b"` on a `Box<String>` works while the getter lends the guarded field `stored`; a setter called while a getter's borrow is held fails at run time at the setter's write (`field accessed while borrowed`), the guard doing its job; compound assignments evaluate the receiver once (D7), shown by a receiver that prints; properties on `Rc` receivers are read and written through the share, as fields are; a setter edit reaches the next assignment under `--watch`; and the typed tree shows the setter call (typed-tree "Extension Property Writes Are Setter Calls", D8). A pre-existing consequence of the guard, shared by every extension with a shared receiver: a setter writing a guarded field of a receiver itself reached through a guarded `var` field (`h.box.value = x` with `var box: Box<String>`) held a shared access to `box` for the call and so failed at the write, as `h.box.put(x)` did; the review fixed it (D9). The diagnostics catalog's `E2001` and `E4003` rows are updated with the implementation.

**Dependencies.** Needs `mutable-fields-through-references`. `library-state` uses it for `MutableState<T>.value`.

Current state:

- Extension properties have a getter only (`core-library-in-prism` D6): `public val Int.dp: Dp get() = Dp(this)`, read as a call of the getter with a shared receiver (extension-functions "An Extension Property Read Calls Its Getter"); a property may have a reference type (`val <T> Pair<T>.first: &T get() = &a`), tied to its receiver by the elision rules. Assigning one is `E4003` ("has no setter"); `var` before a non-intrinsic property is `E2001` (syntax "Extension Property Declarations Are Restricted").
- `intrinsic var` declares a writable property the compiler provides (`MutableState<T>.value`), with its writability in the ABI (compilation-and-abi, "the property's writability").
- Compound assignments typecheck as `t = t op v` with `t` written once (type-system "Compound Assignment Typing").

## Goals / Non-Goals

**Goals:**
- Kotlin's writable extension properties, so a library type can expose a value that reads and writes run its own code.
- Reads, assignments and compound assignments that cost one call each and no analysis of accessor bodies at the use.

**Non-Goals:**
- Setter visibility (`private set`), backing fields, member properties, delegated properties (`by`).
- Mutable getters (`s.value.add(x)` mutating through a property): a getter's result is a value or a shared borrow; in-place mutation goes through functions of the type (`library-state`'s state lists).

## Decisions

### D1. Kotlin's `var` property with `get` and `set` (autonomous)

`visibility? var <type parameters>? Receiver.name: Type get() ... set(value) ...`: the getter as today (an expression or a block), then, after a newline or on the same line, `set`, a parenthesized parameter name (optionally with its type, which must be the setter's parameter type) and a block or `=` expression. A `var` property without a setter, a `val` property with one, a setter before the getter or two setters are `E2001`. `set` is a keyword only there, as `get` is.

Rejected: **an `operator fun T.setValue(...)` convention**: not Kotlin for properties, and the assignment syntax would need to find it by name.

**Compile-time cost.** One optional clause in the property parser.

### D2. The setter's parameter type, and properties of reference type (autonomous)

The setter's parameter has the property's type, except that a property of type `&T` (or `&T?`) has a setter taking `T` (or `T?`): reading gives a borrow of the current value, and assigning gives a new value to put in its place, which is the shape a state's value needs (`var <T> MutableState<T>.value: &T`). A property of type `&mut T` cannot be `var` (`E2001`), since a setter could not be given a value of type `&mut T` meaningfully.

**Compile-time cost.** One type rule at the declaration.

Rejected: **requiring getter and setter types to match exactly** (Kotlin's rule): a reference-typed property could then only be assigned a reference, which nothing could store (struct fields hold no references).

### D3. Setter bodies are extension bodies with a shared receiver (autonomous)

A setter's body is checked as the body of an extension function with a shared receiver (`this: &R`), the property's type parameters and one parameter of the setter's type, returning `Unit`: it writes the receiver's `var` fields through `this` (`mutable-fields-through-references`), may call functions and may not be composable. A reload swaps an edited setter's body at its next call, as a function's.

Rejected: **a `mut` receiver for setters**: a property assigned through a shared reference (the common case after C9, `todo.title = x` style) could not call it, and `var` fields are writable through a shared `this` anyway.

### D4. Assignments call the setter; compound assignments read then write (autonomous)

`r.name = v`, where `name` resolves to a writable extension property of `r`'s type (fields and members first, as for reads), calls the setter with a shared borrow of `r` and `v` checked against the setter's parameter type in a consuming position. `r.name op= v` evaluates `r` once (D7), reads through the getter (copied out when the property's type is a reference to a `Copy` value), applies the operator, and calls the setter; the getter's accesses end before the setter runs when the value holds no borrow (`mutable-fields-through-references` D6), because the setter's value is evaluated in a scope of its own, as an assignment's value is. Assigning a property without a setter stays `E4003` ("has no setter"), with help naming `set(value)`. A safe-navigation target stays `E2001` (reconciliation).

**Compile-time cost.** One property lookup per assignment target that is not a field, as reads do, and only when the name has a setter somewhere in the file's tables.

### D5. ABI and formatting (autonomous)

An exported `var` property records its setter's presence and parameter type in its ABI entry, covered by the hash; a setter's body is not in the ABI, so editing it recompiles no importer. `prism abi` prints `public var Counter.count: Int`. `prism fmt` prints the setter on its own line after the getter, indented one level when the getter is: `    set(value) { n = value }` or a block broken as a function's.

### D6. Costs (autonomous summary)

Compile time: one clause per declaration, one lookup per assignment target, linear; the `extension-properties` shape gains a write and a compound assignment per function. Run time: an assignment is one call; a compound assignment two. Measured while applying (release build, `extension-properties` shape with a write and two compound assignments per function, one of them through a getter lending a guarded field): type checking 8.5, 33.9 and 149.0 ms at 256, 1,024 and 4,096 functions (×4.0 and ×4.4 per ×4), MIR 6.0, 24.1 and 110.8 ms; the compose stage's ×5.7 at the largest size was the compose transform copying the whole file, a plain fix after this packet (`fb196815`), after which the stage takes 0.1, 0.3 and 1.3 ms.

### D7. A compound assignment binds its receiver once (autonomous, apply)

`r.name op= v` is a block `{ val recv = &r; recv.name = recv.name op v }` in the typed tree, the local a shared borrow of the receiver reached through its references, boxes and shares, so the getter and the setter see one receiver and a computed one (`pick(c).count += 1`) runs once, as in Kotlin. The borrow lasts the statement, as a method call's receiver borrow does.

Rejected: **reading a variable path twice and rejecting other receivers**, as indexed compound assignments do (`a[i] += v` needs a variable or field path): simpler, but `xs[0].count += 1` would need a local, and a path through a getter would run that getter twice.

**Compile-time cost.** One local and one borrow per compound property assignment.

### D8. The setter is an extension function named `name#set` (autonomous, apply)

The setter is checked, lowered and compiled as an extension function whose name is the property's with `#set` after it (`main::Counter.count#set`), kept in the extension table under that name, as a `mut` accessor is under `get#mut` (D9 of `operator-conventions`): no source can name it, so it never clashes with a function, and it gets a symbol, a function-table slot and generic instances like any extension, so hot reload swaps it with no new mechanism. An importer derives the setter's entry from the property's ABI entry (`var`), whose module must be the getter's: a setter of another module never pairs with a getter. The call is marked as an assignment (`SpelledOperator::Assign`, printed `operator =`), which tells MIR lowering to give its value a scope of its own.

Rejected: **a `PropertyWrite` node in the typed tree**: every later stage (captures, borrow checking, the compose transform, MIR) would need a case for what is a call.

**Compile-time cost.** One more extension per writable property; none per use.

### D9. Writes inside a lent value do not conflict with its loan (autonomous, review; a plain fix after the user's "anyone with a `&Todo` can mutate its fields... just like Kotlin")

The reconciliation found that a setter, or any method with a shared receiver that writes, failed with `field accessed while borrowed` when its receiver was reached through a guarded `var` field (`h.box.value = x`, `m.sub.rename(n)`, `rename(m.sub, n)` with `var sub: Sub`, even on an owned `m`): the receiver's borrow holds a shared access to `sub` for the call, and the write of `sub.name` inside overlaps it. The review made it work, soundly:

- **Holes.** A shared access names the guarded fields its value holds by value, through fields and nullables (a static table per type, passed to `prism_rt_access_begin`). An exclusive access within one of them does not conflict with it, nor a shared access whose hole holds a held exclusive one. Why it is sound: every borrow, write and glue walk into a guarded field takes an access of its own, so the holder of the outer access reaches without one only the bytes outside the holes (its `val` and `Copy` parts and what they own); a write inside a hole replaces none of them, while replacing the lent value itself, or a part outside its guarded fields, still conflicts. A write of a value whose bytes are all holes (`Box<T> { var stored: T }`) while it is lent then succeeds; it frees only what borrowers hold accesses to. Leaving a hole out only makes accesses conflict more, so enum payloads, boxes and lists are not walked.
- **Glue holds accesses while it runs Prism code.** Equality and clone glue walked guarded fields without accesses; an `equals` operator or clone hook replacing the walked list through another reference was a use after free whenever the field was reached through a box or a share (probes: a hook freeing the key it was comparing, a segfault in clone glue), and the holes would have extended that to every field. Glue now takes a shared access to each guarded field whose comparison or clone may run Prism code (`TypeTable::equality_may_run_code`, `clone_may_run_code`, function values counted); types reaching no hook pay nothing.
- **Arguments computed from guarded fields end their accesses before the call**, as an assignment's value does (`mutable-fields-through-references` D6): `s.rename(s.name + "!")` reads `name` before `rename` writes it. Only arguments whose type holds no borrow and that borrow a guarded field get the scope.

What still fails, by design of the guard: a `mut fun` receiver (or `&mut` argument) reached through a shared layer past a guarded field holds that field exclusively for the call, so the `mut fun`'s own reads of its fields conflict with it (`fun f(m: &Model) { m.sub.shout() }` with `mut fun Sub.shout() { name = name + "!" }`). Its writes through `&mut this` take no access, so the guard cannot tell its reads from another reference's; relaxing it would let an alias's borrow survive a write the `mut fun` makes without an access. A method with a shared receiver writes the same fields, which is the Kotlin shape; a ROADMAP follow-up records the option (accesses for writes through `&mut` past such a receiver).

Rejected: **telling a call's own receiver access apart** (by frame or depth): an alias runs in a callee of the call too. **Exclusive accesses only for replacing or dropping the field itself, ranges unchanged**: a one-field value's range is its field's, so the two writes cannot be told apart by ranges alone.

**Run-time cost.** One more argument per access begin; a holes table is read only when two accesses overlap. Glue of types reaching an `equals` operator or clone hook begins and ends one access per guarded field it walks. **Compile-time cost.** One holes table per accessed type and unit, linear in its fields; one memoized test per argument.

## Risks / Trade-offs

- **[Reference-typed `var` properties are not Kotlin]** → Kotlin has no borrows; `&T` getters exist already (`val <T> Pair<T>.first: &T`), and the setter's `T` parameter is the one Prism-specific rule, stated in the syntax and extension-functions specs.

## Migration Plan

No source changes. `intrinsic var` stays until `library-state` removes its one user.

## Open Questions

None for the user beyond the recorded decisions.
