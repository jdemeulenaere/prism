# Proposal: mutable-fields-through-references

## Why

C9 (`docs/milestone-2-review-notes.md`, agreed by the user on 2026-10-21) rests on Kotlin's view of references: "`&Todo` is really just a reference to a `Todo`, and if that `Todo` has mutable fields (whether normal `var` or a `MutableState`), then anyone with a `&Todo` can mutate its fields. It just can't change the Todo we are referencing, just like Kotlin." Today a `var` field is writable only through a `var` binding or `&mut` (`fun g(u: &User) { u.age = 3 }` is `E4003`, probed on the release binary), so a model object passed by reference to a composable or captured by a handler cannot be changed, and `library-state` cannot write a state's value through `&MutableState<T>`.

Writing through shared references breaks the guarantee Rust-style borrowing relies on: a field whose value owns memory could be replaced while something borrows into it. The user chose Swift's answer: "memory-owning fields with a run-time exclusivity guard, Swift's precedent, so `for (s in a.items) { b.items = listOf() }` is a located run-time error rather than a use after free."

This is the second C9 packet (after `struct-field-defaults`, independent of it); `shared-references`, `writable-extension-properties`, `composable-arguments-outlive` and `library-state` build on it.

## What Changes

- **`var` fields are writable through any path** (user direction 2026-10-21): through `&T`, `&mut T`, an owned `val` or `var` binding, a `val` field, a list element or a box, as an assignment, a compound assignment, a `mut fun` receiver or an explicit `&mut`. A `val` field is never assigned, and replacing a whole value (`*r = v`, `mut fun` on a non-field place, writing a list element) still needs `&mut` or an owned `var`, as in Kotlin, where a reference cannot be re-pointed by its holder.
- **Simple fields cost nothing.** A `var` field of a `Copy` type is read, written and borrowed with no run-time check: replacing it frees nothing.
- **Guarded fields are checked at run time** (user direction 2026-10-21, Swift's dynamic exclusivity enforcement). A `var` field of a type that is not `Copy` is *guarded*: a borrow of it, or of anything reached through it, holds an *access* from the borrow to the end of its statement, or to the end of the block of the `val`/`var` it initializes when that binding can hold a borrow; a write or exclusive borrow of it while a conflicting access is held ends the program with `panic: field accessed while borrowed` at the access. `for (s in a.items) { b.items = listOf() }` with `a` and `b` the same object is that error, never a use after free.
- **Returned borrows hand their accesses to the caller.** A function returning a borrow of a guarded field (or of anything reached through one) keeps its accesses taken; they end with the caller's statement, or its binding's block, as if the caller had borrowed the field itself. A borrow read only to copy a `Copy` value out holds its access only for the read, and the accesses an assigned value takes end before its target is written when the value holds no borrow, so `a.items = a.items.filter { ... }` and `n.value = n.value + 1` work.
- **The borrow checker keeps its static rules.** Conflicts it can see in one body stay compile errors (`E5003`, `E5004`, `E5005`); a borrow of a guarded field used after its access ended is `E5006`. A closure's captured path stops before a guarded field reached through a shared reference, so a closure reading `r.items` captures `r` and takes its access when it runs, as a Kotlin lambda reads the property each time.
- **Top-level values** keep their immutable binding, and their `var` fields are writable like any value's, as top-level states already are.
- **Compose identities stay sound until `composable-arguments-outlive` replaces them**: a borrow reaching a part of a value through a `var` field has no identity (its callee runs in a replaceable group), and a borrow of a top-level value's `var` field is not static.
- **No new error codes**; one new run-time error, `field accessed while borrowed`. `E4003`, `E5006` and the diagnostics catalog's texts are updated.
- **Not in scope**: `MutableState`'s value (still a compiler-known state place with its own flags until `library-state`), `Rc` (`shared-references`), static elision of accesses beyond the rule that writes through owned and `&mut` roots need no check.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `references`: writable `var` fields through any path; accesses of guarded fields, their scope, their conflicts and their hand-over to callers; `mut fun` receivers on `var` fields; captured paths stopping at guarded fields.
- `type-system`: field mutability no longer depends on the path; receiver lambdas writing `var` fields.
- `extension-functions`: `this.field = v` in a shared-receiver extension body.
- `collections`: element fields written through shared lists.
- `ownership`: top-level values' `var` fields.
- `mir`: access calls around borrows and writes of guarded fields.
- `code-generation`: the per-thread access stack and its calling convention.
- `execution`: conflicting accesses end the program, located.
- `compose`: parts reached through `var` fields have no identity and are not static.

## Impact

- `crates/prism-typechecker` (`contents_writable` and the field-assignment checks in `checker.rs`, `mut fun` receiver checks, `captures.rs` path ends), `crates/prism-typed-tree` (guarded-field flags on field places).
- `crates/prism-mir` (access scopes generalizing `build/state.rs`'s state guards: `StatementKind::BeginAccess`/`EndAccesses`, a saved depth around calls returning borrows), `crates/prism-borrowck` (`E5006` for uses after an access ends, loans of `var` fields through shared references).
- `crates/prism-runtime` (new `access.rs`: the access stack, `prism_rt_access_begin`, `prism_rt_access_depth`, `prism_rt_access_end_to`), `crates/prism-codegen` (lowering, located calls).
- `crates/prism-compose-transform` (`identity.rs`: no identity through `var` fields).
- `openspec/specs/diagnostics/spec.md` rows of `E4003` and `E5006`; fixtures; the `guarded-field-accesses` compile-timing shape and a run-time benchmark of guarded loops.
