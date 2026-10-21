# Design: shared-references

## Context

See `proposal.md`. Third packet of C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21). The user's directions: "an `Rc` should really just be a shared reference, mutable or not depends on the referenced struct fields"; "Capturing a shared value takes a share automatically, so you don't write `.clone()` before every lambda": SGTM; "`Rc<T>` exists for data with its own lifetime. Automatic reference counting of every value (Swift's classes) is rejected." Decisions the user took are marked **(user direction 2026-10-21)**; the others are **(autonomous)** and logged in `docs/decisions-for-review.md`.

**Baseline.** The main specs as of `b2bf7990`, plus the deltas of `mutable-fields-through-references` (D1, D3, D7 of that packet: `var` fields writable through shared layers, accesses, captured paths stopping before guarded fields). Every MODIFIED block was copied from the current main text; the implementer re-bases them once `mutable-fields-through-references` has landed.

**Dependencies.** Needs `mutable-fields-through-references` (writes through a share). `composable-arguments-outlive` and `composable-callbacks-outlive` keep shares in the composition; `examples-with-model-objects` uses them. A note for `composable-callbacks-outlive`: this packet modifies ownership "Built-In Copy Types", which that packet modifies again (removing `attached`).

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

So `fun clicker(count: &Rc<Counter>): () -> Unit = { count.n += 1 }` is valid (today `E5007`, a closure owning a reference), `store { todo.toggle() }` leaves `todo: Rc<Todo>` usable, and `fun watch(b: &Board): () -> String = { b.current.title.clone() }` with `val current: Rc<Todo>` takes a share of `b.current`. A path that reaches an `Rc` only after a guarded field reads that field once, under a momentary access, to take the share. Borrowing closures (not owning) keep borrowing as today.

**Compile-time cost.** One test per captured path in `captures.rs` (does it reach an `Rc`, and where first); new shape `shared-captures`.

**Run-time cost.** One increment per share a closure takes when it is built, one decrement when it is dropped.

Rejected:
- **The last `Rc` on the path**: the prefix up to it would have to be read and kept at build time, and a later write of a `var` field on the way would not be seen; Kotlin's lambdas read through their captured object when they run.
- **Explicit `.clone()` before the closure** (Rust): the user approved the automatic share.

### D5. Representation and glue (autonomous)

An `Rc<T>` value is one non-null pointer to an allocation holding a count word followed by the contents, aligned for both; `Rc<T>?` stays one pointer, `null` being 0. Construction evaluates its argument, allocates through the runtime and sets the count to 1. Clone glue increments the count. Drop glue decrements it and, at zero, runs `T`'s drop glue on the contents (hooks included) and frees the allocation, exactly once. Each `Rc` type a unit drops or clones has its own glue, named after it (`main#drop(Rc<main::Todo>)`), as box glue is. Equality glue compares contents. Slot contracts and type fingerprints include `Rc<T>` and `T`'s fingerprint.

**Run-time cost.** Construction: one allocation. Clone: one increment. Drop: one decrement and a branch. A read: one pointer hop, as a box.

### D6. Cycles leak (autonomous)

A share stored, directly or not, in a `var` field of its own contents forms a cycle whose count never reaches zero. As in Swift and Rust, nothing collects it: the allocation check reports it as a leak with the others. A weak share (`Weak<T>`) is the follow-up that breaks cycles.

### D7. Costs (autonomous summary)

- **Compile time.** Linear: one type constructor in existing paths, one capture test per path. Shape `shared-captures` (closures capturing paths through shares, at 256, 1,024 and 4,096) in `crates/prism-cli/tests/compile_timing.rs`.
- **Run time.** D4, D5. Values not in an `Rc` pay nothing.

## Risks / Trade-offs

- **[Hidden counting in closures]** → an owning closure increments a count without a visible `.clone()`; agreed by the user, and limited to closures that own their captures and reach an `Rc`.
- **[Cycles]** → leaks rather than errors; reported under `--check-allocations`.
- **[`.clone()` means a share]** → `rc.clone()` shares, while `h.clone()` on a `Heap` copies the contents; documented in the ownership spec, as Rust's `Rc::clone`.

## Migration Plan

No source changes: `Rc` is a new name, reserved (`E4010` for a declaration named `Rc`; none exists in `examples/` or `library/`, checked at proposal time).

## Open Questions

None for the user beyond the recorded decisions.
