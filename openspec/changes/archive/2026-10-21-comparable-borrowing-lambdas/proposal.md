# Proposal: comparable-borrowing-lambdas

## Why

A composable parameter of a plain function type, Compose's `() -> T` provider for deferred reads, is not keepable today (compose, "Parameters That Can Be Kept"): `compose fun LeftCount(left: () -> Int) { Text("${left()} left") }` is never skippable, so `LeftCount(left = { todos.count { !it.done.value } })` reruns on every pass of its caller, every keystroke in a text field included, and a state the lambda reads registers the caller's scope rather than `LeftCount`'s. The C8 probe found the gap (`docs/milestone-2-review-notes.md`, "C8 plan", decision (c)). Compose's strong skipping memoizes such lambdas by their captures: stable captures by `equals`, the others by reference. `attached` does not fit, since a deferred-read lambda borrows the caller's data (`E5007`).

**User direction (2026-10-21, C8 (c)):** "the callee keeps a borrowing lambda's identity (its descriptor plus each borrowed capture's address and source version, as borrowed arguments are kept) and skips when they are the same; Compose's strong-skipping memoization, compared at the receiving site." No allocation, no deep comparison.

## What Changes

- **Plain function parameters can be kept.** A composable parameter of a non-composable, non-nullable function type without `escaping` or `attached` counts as keepable, so a composable taking `left: () -> Int` is skippable and a restart scope.
- **Comparable lambdas.** A closure that a composable body builds and gives to such a parameter of a composable call is *comparable*: it gets the hidden version captures composable closures already get (strong-skipping D6) for its borrowed captures of non-`Copy` data, and each capture is identified as its address with that version (a non-`Copy` place reached through a reference), as its value compared by `==` (a `Copy` value without borrows, a state object by its handle, a reference by its address with its version), or as a version. A closure that captures nothing, a function name included, is comparable by its descriptor alone.
- **The callee keeps the identity.** On each pass the callee compares the lambda it is given with the one it kept: the same closure (descriptor) with the same captures skips, as equal arguments do; a different one runs the body and is kept in place of the old one. The kept lambda lives in one slot of the callee's restart group as a block that is itself a valid environment for the closure, so a scope restarted alone calls the kept lambda without allocating and without reading its caller's frame.
- **No identity, no restart.** A lambda one of whose captures has no identity (a non-`Copy` local of the caller, a mutable capture, a function value, a borrow with version `0`) is not comparable, and the call runs the callee in a replaceable group of the same key, as a borrow without identity does today (strong-skipping D8): never skipped, keeping nothing, not a restart scope.
- **Descriptors grow a fifth word**, naming the closure's kept-lambda record (its slot type and three generated entries: whether every version is non-zero, comparing a kept block with an environment, filling a block), null for closures that are not comparable.
- **Not in scope:** nullable plain function parameters, owning closures (an `escaping` value lent to a plain parameter) and plain views of attached values given to plain parameters, which stay unkeepable at run time (follow-ups); memoizing lambdas at the call site, as Compose's compiler does (the user chose the receiving site); per-element versions of lists.

## Capabilities

### New Capabilities
<!-- none -->

### Modified Capabilities
- `compose`: plain function parameters among the keepable ones, comparable lambdas kept by identity and compared at the receiving site, the replaceable path for lambdas without identity, restarts calling the kept lambda, the runtime's kept-lambda entries.
- `mir`: hidden version captures and capture identities of comparable lambdas in composed MIR, and the `keepable_lambda`, `keep_lambda` and `kept_lambda` composer operations.
- `code-generation`: five-word descriptors, kept-lambda records and their entries.

## Impact

- `crates/prism-compose-transform` (`stability.rs`: plain function parameters keepable; `identity.rs`: comparable lambdas and their hidden captures; `rewrite.rs`, `restart.rs`, `lib.rs`: keeping, the replaceable path, restarts, capture locals of comparable lambdas).
- `crates/prism-mir` (`Body::capture_identities`, `CaptureIdentity`, three composer operations; codec, dump, validator, instances).
- `crates/prism-codegen` (`unit.rs` descriptors and kept-lambda records, `glue.rs` the three entries, `lower.rs` the operations), `crates/prism-runtime` (`Descriptor::kept_lambda`), `crates/prism-compose` (`KeptLambda` records, `prism_compose_lambda_keepable`, `prism_compose_keep_lambda`, `prism_compose_kept_lambda`).
- Fixtures under `crates/prism-cli/tests/fixtures/{compose,mir,code-generation}/`, compile-timing shapes, `docs/decisions-for-review.md`, `docs/milestone-2-review-notes.md` (C8 (c) done), `ROADMAP.md`.
