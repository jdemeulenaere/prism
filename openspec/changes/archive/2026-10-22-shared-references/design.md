# Design: shared-references

## Context

See `proposal.md`. Third packet of C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21). The user's directions: "an `Rc` should really just be a shared reference, mutable or not depends on the referenced struct fields"; "Capturing a shared value takes a share automatically, so you don't write `.clone()` before every lambda": SGTM; "`Rc<T>` exists for data with its own lifetime. Automatic reference counting of every value (Swift's classes) is rejected." Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990`, plus the deltas of `mutable-fields-through-references` (D1, D3, D7 of that packet: `var` fields writable through shared layers, accesses, captured paths stopping before guarded fields). Every MODIFIED block was copied from the current main text; the implementer re-bases them once `mutable-fields-through-references` has landed.

**Reconciliation (apply, 2026-10-22).** Re-based on the main specs after `struct-field-defaults` and `mutable-fields-through-references` were archived (`ab830996`): the two MODIFIED ownership blocks ("Built-In Copy Types", "Built-In Clone Types") still matched their main text. Reading the main specs for rules this change touches found five more, now MODIFIED blocks: ownership "Owning Closures Copy the Val Paths They Can" (a path through an `Rc` is shared rather than widened to its binding), references "Closures Capture Paths" and "A Captured Path Stops Before a Guarded Field Reached Through a Reference" (paths go through shares as through boxes, and a share is a shared layer), standard-library "Built-In Types and Their Members Need No Import" (`Rc` joins the list) and mir "Calls Name Their Callee" (the `Rc` built-in). Applying added two code-generation blocks (inline environments that need a drop, below) and ADDED requirements with real-source fixtures for what the packet left implicit: aliasing shares under the run-time guard (references), share captures in the typed tree and MIR, shares across a reload (hot-reload), shares in generic bodies, nullables and top-level values. The scenario "Rc types are invariant" now expects `E4005`, as its `Heap` twin does for an expression body. For `composable-arguments-outlive` and `library-state`: a share's dereference is a shared layer in `place_accesses` and `writes_through_shared_layer` (`crates/prism-mir/src/build/access.rs`), and the compose identities treat it as a box (`place_root` in `identity.rs`), which is sound only because a share's contents change through `var` fields alone, which already have no identity. The diagnostics catalog's `E4001` and `E4010` rows should name `Rc` beside `Heap` when this change is archived.

**Interaction with the run-time field guard (packet 2), checked while applying.** A write of a `var` field through a share is a write through a shared layer: a guarded field takes its exclusive access, so two shares of one value guard its fields together (`for (s in a.items) { b.items.add("z") }` with `b = a.clone()` is `field accessed while borrowed` at `b.items`). A share held in a guarded field is replaced under that field's exclusive access, so a share dropped while another body borrows into its contents through it fails at the write (`show(h.current, h)` replacing `h.current`). A share's own count needs no access: dropping the last share of a value runs its hooks when no other share, and so no borrow through one, exists, and every borrow of the contents through a local or field share keeps that share borrowed statically (a share's dereference is owned by the share for the borrow checker, as a box's is). Drop hooks of the shared value run exactly once, after the last share, through the contents' drop glue.

**Dependencies.** Needs `mutable-fields-through-references` (writes through a share). `composable-arguments-outlive` keeps shares in the composition; `examples-with-model-objects` uses them. A note for `composable-arguments-outlive`: this packet modifies ownership "Built-In Copy Types", which that packet modifies again (removing `attached`).

Current state:

- `Heap<T>` is the one built-in owning indirection (`Type::Heap` in `crates/prism-typed-tree/src/types.rs`): constructed by `Heap(value)` (type-system "Heap Construction"), a reserved name (`E4010`), invariant, lending its contents to `&T` parameters (references "A Box Lends Its Contents to Reference Parameters"), read through by field reads and method calls, `Clone` when `T` is, a pointer to an exactly sized allocation with drop glue (code-generation "A Box Is a Pointer to an Exactly Sized Allocation", "Box Glue Drops the Contents Before Freeing").
- Owning closures (escaping, stored, returned) copy the `Copy` paths of `val` fields and otherwise own the whole binding (ownership "Owning Closures Copy the Val Paths They Can" after `mutable-fields-through-references`); an owning closure holding a reference is `E5007`.
- `--check-allocations` reports allocations not freed at exit.

## Goals / Non-Goals

**Goals:**
- An opt-in shared owner whose contents behave as a shared reference, with the mutability of their fields.
- Closures that need a shared value take a share without `.clone()`.
- Constant cost per operation; no hidden counting of values that are not in an `Rc`.

**Non-Goals:**
- `Weak<T>` and cycle collection (cycles leak, reported by the allocation check); a follow-up.
- Identity comparison (`===`) and unique-share operations (`Rc.unwrap`, `get_mut`); follow-ups.
- Atomic counts; Prism programs are single-threaded.
- Shares kept by the composition: `composable-arguments-outlive`.

## Decisions

### D1. `Rc<T>` is a built-in type like `Heap<T>` (user direction 2026-10-21 for `Rc<T>`; the built-in form autonomous)

`Rc<T>` is a built-in type (`Type::Rc`), in scope everywhere like `Heap`, `List` and `String` (`explicit-library` keeps built-in type names unimported). `Rc(value)` constructs one, with the type argument from an explicit `Rc<T>(...)`, the expected type or the value, in a consuming position, exactly one argument (`E4004` otherwise). A declaration named `Rc` is `E4010` and `Rc` named without a call `E4001`, as for `Heap`. The type is invariant and its argument borrow-free (`E4022`). `Rc<T>` is never `Copy` and always `Clone`, whatever `T` is: `.clone()` on an `Rc` takes a share, never a clone of the contents.

Rejected:
- **A library `struct Rc<T>` in Prism**: it would need an `unsafe` layer to allocate and count (the user deferred `unsafe`, A4), as `List`, `String` and `Heap` stay Rust-backed for the same reason.
- **Naming it `Shared<T>`**: the user wrote `Rc<T>` and `List<Rc<Todo>>`; Rust's name is the precedent Prism already follows for `Heap` semantics.

**Compile-time cost.** One type constructor through the existing `Heap` paths (substitution, markers, layouts, fingerprints).

### D2. A share reads like a shared reference (user direction 2026-10-21)

Every read that looks through a `Heap<T>` looks through an `Rc<T>` (field reads, method calls with shared receivers, safe navigation, `when` subjects, `for` iterables, copy-out of `Copy` contents, template parts), and an `Rc<T>` lends its contents to `&T` and `(&T)?` parameters as a box does. Unlike a box, a share never gives its contents away or replaces them: moving the contents out is `E4017` (help: borrow them, or clone them through a borrow, `val t: &Todo = rc; t.clone()`), and `*rc = v`, `&mut` of the contents and a `mut fun` call on them are `E4003`, except that the contents' `var` fields are writable as through any shared reference: an `Rc` dereference is a shared layer for `mutable-fields-through-references` (guarded fields take accesses, and writes through it are checked).

So `rc.title`, `rc.toggle()` (a shared-receiver extension writing `var done`), `show(rc)` for `fun show(t: &Todo)` and `for (t in todos)` over `List<Rc<Todo>>` with `t.done = true` all work.

**Compile-time cost.** The `Heap` read paths gain one more constructor; one more case in the writability test.

Rejected: **`&mut` access to the contents of a unique share** (Rust's `get_mut`): it needs a run-time uniqueness check and is not needed for Kotlin's model, where shared objects change through their `var` fields.

### D3. Equality compares contents (autonomous)

`==` and `!=` on `Rc<T>` compare the contents with `T`'s equality, as for `Heap<T>` (and as Kotlin's `==` calls `equals`); a type without equality has none for its shares either. Identity comparison is a follow-up.

### D4. Owning closures take shares automatically (user direction 2026-10-21; the rule's form autonomous)

A closure that owns its captures (because it escapes, or is stored outside a captured binding's block) and captures a path that reaches an `Rc` takes, where it is built, a share of the first `Rc` on the path (the binding itself when it is an `Rc`, a field holding one, or the referent of a reference to one), instead of owning the path's binding or holding a borrow of it. The rest of the path is read through the share when the closure runs. The binding stays usable and holds no borrow for the closure.

So `fun clicker(count: &Rc<Counter>): () -> Unit = { count.n += 1 }` is valid (today `E5007`, a closure owning a reference), `store { todo.toggle() }` leaves `todo: Rc<Todo>` usable, and `fun watch(b: &Board): () -> String = { b.current.title.clone() }` with `val current: Rc<Todo>` takes a share of `b.current`. Borrowing closures (not owning) keep borrowing as today.

**Revised in review (orchestrator decision 2026-10-22, following the user's "just like Kotlin"):** a share is never taken of an `Rc` reached past a `var` field. The share is of the last stable point before the path's first `var` field (an `Rc` before it), and the closure reads that field, and the rest of the path, through it when it runs, as a Kotlin lambda reads a property of the object it captured: `fun watch(s: &Rc<Board>)` reading `s.next.title` with `var next: Rc<Todo>` sees a later `s.next = Rc(Todo("c"))`. A path with no `Rc` before its first `var` field has no stable owner the closure could keep, so it is taken by the rules for paths through no share: an owned binding is owned whole (a later `board.next = ...` is `E5001`), a reference is `E5007`, whose note says to keep the value in an `Rc`. The implementation first shared the `Rc` past the field, reading the field once where the closure was built, so a later write was not seen (`aba7` where Kotlin prints `aca7`). That silent divergence from Kotlin is what the revision removes; the cost is that code relying on it is now rejected with help (an explicit `val next = b.next.clone()` keeps the snapshot). It is sound (the walk at run time is any read through a share, under the field guard) and costs nothing more: one fewer test per path at compile time, and the same one share.

**Compile-time cost.** One test per captured path in `captures.rs` (does it reach an `Rc`, and where first); new shape `shared-captures`.

**Run-time cost.** One increment per share a closure takes when it is built, one decrement when it is dropped.

Rejected:
- **The last `Rc` on the path**: the prefix up to it would have to be read and kept at build time, and a later write of a `var` field on the way would not be seen; Kotlin's lambdas read through their captured object when they run.
- **Explicit `.clone()` before the closure** (Rust): the user approved the automatic share.
- **A share of an `Rc` past a `var` field, the field read once where the closure is built** (the first implementation): a later write of the field is silently not seen, unlike Kotlin.
- **Keeping a borrow of a plain value reached before the `var` field** (the reference `b` itself): an owning closure cannot hold a borrow (`E5007`); only an `Rc` keeps the holder alive.

### D5. Representation and glue (autonomous)

An `Rc<T>` value is one non-null pointer to the contents of an allocation that holds a count word right before them, the word padded to the contents' alignment; `Rc<T>?` stays one pointer, `null` being 0. (Revised while applying: the packet first pointed at the count; pointing at the contents makes every read through a share exactly a box's, so the backend's dereference, equality and pattern paths needed no new case.) Construction evaluates its argument, allocates through the runtime and sets the count to 1. Clone glue increments the count. Drop glue decrements it and, at zero, runs `T`'s drop glue on the contents (hooks included) and frees the allocation, exactly once. Each `Rc` type a unit drops or clones has its own glue, named after it (`main#drop(Rc<main::Todo>)`), as box glue is. Equality glue compares contents. Slot contracts and type fingerprints include `Rc<T>` and `T`'s fingerprint.

**Run-time cost.** Construction: one allocation. Clone: one increment. Drop: one decrement and a branch. A read: one pointer hop, as a box.

### D6. Cycles leak (autonomous)

A share stored, directly or not, in a `var` field of its own contents forms a cycle whose count never reaches zero. As in Swift and Rust, nothing collects it: the allocation check reports it as a leak with the others. A weak share (`Weak<T>`) is the follow-up that breaks cycles.

### D7. Costs (autonomous summary)

- **Compile time.** Linear: one type constructor in existing paths, one capture test per path. Shape `shared-captures` (closures capturing paths through shares, at 256, 1,024 and 4,096) in `crates/prism-cli/tests/compile_timing.rs`.
- **Run time.** D4, D5. Values not in an `Rc` pay nothing.

## Implementation notes (apply, 2026-10-22)

What the implementation settled where the decisions above left room, each logged in `docs/decisions-for-review.md`:

- **Paths through shares (D4).** A captured path goes through a share's dereference as through a box's, and a share's dereference is a shared layer: a guarded field past it stops the path, as one past a shared reference does. Before an owning closure's paths are merged, each path that reads through an `Rc` becomes the share of the first one on it, so the paths through one `Rc` take one share and a path that reaches none keeps today's rules (copied, or widened to its binding, which then covers the shares too). A share is never taken past a `var` field (revised in review, D4 above): a path stopped before a guarded field shares only an `Rc` before it. A whole `val` binding of an `Rc` is shared. A `var` binding is never shared, keeping `E4028`: a share would not see the binding re-pointed.
- **Taking a share in MIR (D4).** The enclosing body borrows the `Rc` place shared, calls the built-in `clone` into a temporary and moves it into the closure value, so the borrow's accesses are those of any borrow. Since a share is never taken past a `var` field (D4), that borrow crosses no guarded field and takes no access.
- **One-word environments that need a drop are inline (D5).** A closure owning a single share used to allocate its environment, since inline environments had no drop entry: measured 16.6 ns per closure built and dropped. An environment that fits a word is now inline whatever it holds, and its descriptor's drop entry, when a capture needs one, drops the word in place and frees nothing. This also holds for a single `Heap<T>` capture. It changes two code-generation requirements, MODIFIED above, and the environment kind in slot contracts of such closures.
- **Lending and conversions.** An owned share lends its contents to `&T` and `(&T)?` parameters only, as an owned box does; a borrowed share converts anywhere to a borrow of its contents (`val s: &Counter = &r`). `when` matches a share's contents as a shared reference's referent, so bindings borrow. Moving the contents out is `E4017` naming "the contents of 'Rc' 'r'", with help cloning through a borrow when the contents are `Clone`; `*r = v` and a `mut fun` on the contents are `E4003` with messages naming the share.
- **Nested owning closures.** A share a nested owning closure takes is passed to its parent as a path to share, so a parent that owns its captures shares it too rather than widening to the binding (a reference, `E5007`).
- **Receivers.** An `Rc<...>` extension, extension property or function type receiver, or context parameter type, is `E2001`, as a `Heap<...>` one is (three syntax requirements MODIFIED): calls look through shares.
- **Construction.** `Rc(value)` shares the checking of `Heap(value)` (`infer_heap_construction` with the built-in to build) and is the built-in `RcAllocate` (`builtin Rc<T>` in MIR, codec tag 45). Its argument is an owning position named "stored in a share here".

**Measured (release build, idle machine).** `share_timing.rs`: a share taken and dropped costs 1.7 ns over reading through a borrow (one call of the clone glue, one of the drop glue with its test); an owning closure taking one share costs 3.5 ns over one copying an `Int` once its environment is inline (16.6 ns before, the allocation). `compile_timing.rs`'s `shared-captures` shape (`n` functions, each with two owning closures sharing a reference's `Rc`, a whole binding, a `val` field's and one past a guarded field, beside a copied path) grows x4.2 to x4.3 per x4 in typing and MIR and x4.2 in the borrow check, and passes `PRISM_ASSERT_TIMING=1` with every other shape; its compose stage grows x5.2 to x5.5, as `guarded-field-accesses` does (x5.8), a property of the compose stage on large files rather than of share captures.

## Review (2026-10-22)

An adversarial review ran real `.prism` probes under `--check-allocations` with drop hooks counting every free: shares taken and dropped on early returns from loops, `break` and `continue`, moves under drop flags in one branch, `when` arms, generic instances (`Rc<T>` captured in a generic body, `Rc<Rc<T>>`, `Rc<T>?` set to `null`, shares inside enum payloads), closures dropped unrun, lists of shares removed, cleared and cloned, lists of share-holding closures with elements replaced, drop hooks taking new shares into another shared value, a cycle broken by a write whose dropped value's hook reads the written field (it sees the new value), closures replacing themselves through a share (`field accessed while borrowed`), shares in composable parameters and handlers headless, and reloads that turn a one-share inline environment into an allocated two-share one and back. Every count balanced; no fix was needed there.

One semantic change, decided by the orchestrator following the user's "just like Kotlin": a share was taken of an `Rc` reached past a `var` field, read once where the closure was built, so a later write of the field was missed (`aba7` where Kotlin prints `aca7`). D4 now takes the share before the path's first `var` field and walks the rest when the closure runs; a path with no `Rc` before its first `var` field owns its binding or is `E5007`, with a note to keep the value in an `Rc` ("Fix shares taken past var fields in shared-references"). A follow-up was recorded: destructuring declarations through a box or a share (`E4024`), which `when` patterns and destructuring through a reference already allow.

## Risks / Trade-offs

- **[Hidden counting in closures]** → an owning closure increments a count without a visible `.clone()`; agreed by the user, and limited to closures that own their captures and reach an `Rc`.
- **[Cycles]** → leaks rather than errors; reported under `--check-allocations`.
- **[`.clone()` means a share]** → `rc.clone()` shares, while `h.clone()` on a `Heap` copies the contents; documented in the ownership spec, as Rust's `Rc::clone`.

## Migration Plan

No source changes: `Rc` is a new name, reserved (`E4010` for a declaration named `Rc`; none exists in `examples/` or `library/`, checked at proposal time).

## Open Questions

None for the user beyond the recorded decisions.
