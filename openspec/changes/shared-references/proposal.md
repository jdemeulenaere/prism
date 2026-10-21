# Proposal: shared-references

## Why

C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21) gives data with a lifetime of its own a reference-counted owner: "an `Rc` should really just be a shared reference, mutable or not depends on the referenced struct fields", and "capturing a shared value takes a share automatically, so you don't write `.clone()` before every lambda" (SGTM). Automatic reference counting of every value (Swift's classes) is rejected: `Rc<T>` is opt-in, for values such as a todo item that a list, a row of the screen and its handlers all refer to (`List<Rc<Todo>>`). Today the only owners are single owners, so an item removed from a list while a handler still refers to it can only be handled by weak references, which C9 removes.

Third C9 packet, after `mutable-fields-through-references` (writes through a share are writes through a shared layer, guarded by its accesses). `composable-arguments-outlive` and `composable-callbacks-outlive` keep shares in the composition; `examples-with-model-objects` uses `List<Rc<Todo>>`.

## What Changes

- **`Rc<T>`, a built-in shared owner** (user direction 2026-10-21): `Rc(value)` moves a value into one allocation with a single-threaded count; `.clone()` takes another share (one increment, whatever `T` is); dropping the last share drops the contents, running their hooks, and frees the allocation. `Rc` is a built-in type name like `Heap`, never `Copy`, always `Clone`, invariant, with borrow-free type arguments.
- **A share reads like a shared reference**: fields, methods with shared receivers, `&T` parameters (an `Rc<T>` lends its contents as a `Heap<T>` does), copy-out of `Copy` contents, `when` subjects and `for` loops read through it. The contents are never moved out or replaced (`E4017`, `E4003`), and `var` fields of the contents are writable through it, as through any shared reference (guarded fields take accesses).
- **`==` compares contents**, as for `Heap<T>`.
- **Owning closures take shares automatically** (user direction 2026-10-21): a closure that owns its captures and captures a path reaching an `Rc` takes a share of the first `Rc` on the path where it is built, instead of owning the path's binding or holding a borrow, and reads the rest of the path through its share when it runs. So `fun clicker(count: &Rc<Counter>): () -> Unit = { count.n += 1 }` may escape, and the binding stays usable after `store { todo.toggle() }`.
- **Cycles leak**, as in Swift and Rust: `--check-allocations` reports them. A weak share is a follow-up.
- **Not in scope**: `Weak<T>`, identity comparison (`===`), taking the contents out of a unique share, thread-safe counts, shares kept by the composition (`composable-arguments-outlive`).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `type-system`: `Rc` construction, the built-in name, invariance.
- `ownership`: `Rc<T>` is `Clone` and never `Copy`; owning closures take shares of the paths they capture through an `Rc`.
- `references`: shares lend their contents and read through them; no moves, writes or mutable borrows of the contents but their `var` fields.
- `code-generation`: the share's layout, count glue and equality.
- `execution`: shares freed once, after their last owner; cycles reported by the allocation check.

## Impact

- `crates/prism-typed-tree` (`Type::Rc`, substitutions, markers), `crates/prism-typechecker` (construction, lending, reads through shares, the reserved name, capture shares in `captures.rs`), `crates/prism-abi` (`Rc<T>` in type text and fingerprints), `crates/prism-parser`/`prism-formatter` (none beyond the type name).
- `crates/prism-mir` (share projections, clone and drop of shares, closure share captures), `crates/prism-borrowck` (shares hold no borrow; escapes accept owned shares).
- `crates/prism-codegen` (`layout.rs`, `glue.rs`: count increment, decrement-and-free, equality through contents), `crates/prism-runtime` (allocation counter covers shares).
- Fixtures; the `shared-captures` compile-timing shape.
