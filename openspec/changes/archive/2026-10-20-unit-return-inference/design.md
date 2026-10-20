# Design: unit-return-inference

## Context

See `proposal.md` for motivation. This change is the user-agreed item **C6** of the post–Milestone 2 review (`docs/milestone-2-review-notes.md`, "Unit inferred for functions without a return type", user, 2026-10-20). The user is away: every decision the user might take differently is marked **(autonomous)** and logged in `docs/decisions-for-review.md`; those taken in the review are **(user direction 2026-10-20)**. Compile speed is a primary criterion (AGENTS.md §5), so each decision states its compile-time cost.

**Baseline.** Proposed on top of `0a17325c` ("Record the C1/C5, C6, C7 and C8 discussion in the review notes"). Current state:

- **Phase 1** (`crates/prism-abi/src/signature.rs`, the function arm of export extraction) records a `public` or `package` function without a return type as returning `AbiType::Unit` when it has a block body or no body (a library declaration), and rejects an expression body with `AbiError::MissingExplicitReturnType` (`E3001`). The ABI hash covers the recorded type, so `: Unit` written or not already hashes the same.
- **The type checker** (`function_signature_symbol` in `crates/prism-typechecker/src/checker.rs`) gives a missing return type `Unit` for a private block body or bodyless declaration, infers a private expression body on demand, and reports `TypeError::MissingReturnType` (`E4011`) for every exported function without one, block bodies included. Because `prism check` runs Phase 1 first, `E4011` is what users see for an exported block body, and `E3001` for an exported expression body. The body checker (`check_function_body`) already checks a block body without a return type against `Unit`, at any visibility; operator and hook checks (`checker/operators.rs`) already read such a body as `Unit`; the intrinsic catalog comparison (`intrinsics::declaration_text`) already prints a missing result as `Unit`.
- **`return x`** in a private block body without a return type is `E4005` today (expected `Unit`), with the generic help "return a value of the declared return type, or change the declared return type".
- **`prism fmt`** prints the return type the syntax tree holds, so it keeps `: Unit` exactly when it is written.
- **The shipped code** writes `: Unit` on 44 block-bodied functions in `library/` and `examples/` (28 of them exported, which needed it).

## Goals / Non-Goals

**Goals:**
- Kotlin's rule for block bodies at every visibility, with Phase 1 and the type checker applying one rule.
- No body read by Phase 1, no new inference.

**Non-Goals:**
- Inferring exported expression bodies' types, or a `val`'s type at the top level of an export.
- A formatter rule that removes redundant `: Unit`.

## Decisions

### D1. A block body without a return type returns `Unit` at every visibility (user direction 2026-10-20)

The review agreed: "a block-bodied function without a return type returns `Unit`, `public` and `package` ones included (Kotlin's rule)". The rule covers every function declaration with a block body: plain functions, extensions, `operator` functions, drop hooks and `compose fun`s (an extension property always declares its type), since they share one signature path. The function's signature is then exactly that of the same declaration with `: Unit` written: same ABI record and hash, same typed tree.

**Compile-time cost.** None: one branch of the existing match per declaration moves ahead of the visibility test.

### D2. Exported expression bodies still declare their type; the invariant is amended for block bodies only (user direction 2026-10-20)

The single-file compilation unit invariant said that exported declarations "MUST specify explicit parameter and return types to permit independent Phase 1 ABI extraction". The user's direction relaxes it only where the type is syntactic: a block body without a return type returns `Unit` whatever the body holds, so Phase 1 still reads no body. An expression body's type is its expression's, so `public fun twice(x: Int) = x * 2` stays `E3001` (Phase 1) and `E4011` (the type checker alone). The invariant's scenario, `AGENTS.md` §2 and `openspec/config.yaml`'s summary say so, citing the user.

Rejected:
- **Inferring exported expression bodies** (Kotlin allows it): Phase 1 would have to type bodies, editing a body could change importers' ABI, and the parallel Phase 1 becomes a dependency-ordered inference, breaking the deterministic hermetic builds invariant's compilation avoidance and compile speed.

**Compile-time cost.** None.

### D3. `return value` in a block body without a return type is `E4005`, with help naming the missing type (autonomous)

Such a body returns `Unit`, so `return x` with a non-`Unit` `x` is a return type mismatch (`E4005`, expected `Unit`), exactly as in a private function today; the type checker never infers a return type from `return` statements (neither does Kotlin). The help changes for this case only: "a block body without a return type returns 'Unit'; declare the type it returns, as in ': Int'" (the found type), instead of "change the declared return type", which names nothing written. The checker knows the case by a flag set and restored with the function's expected return, which on-demand inference of another body therefore also restores, and read only outside closures, whose `return` has its own expected type.

Rejected:
- **Inferring the type from `return` statements**: needs reading bodies for exported functions (D2), and Kotlin rejects it too.
- **A new error code**: it is a mismatch with the `Unit` the rule gives; a code of its own would split one rule's errors.

**Compile-time cost.** A flag saved and restored with the expected return type.

### D4. `E4011` stays, narrowed to expression bodies; `E3001` is unchanged (autonomous)

Both stages now apply one rule, which settles the `ROADMAP.md` item "Unify the missing-return-type rule". The type checker keeps `E4011` for an exported expression body without a type, since it runs without Phase 1 in its unit tests and in a future LSP (the reason it was added, `diagnostics` rationale); `prism check` reports Phase 1's `E3001` first, so the type checker never runs on such a file there. `E4011`'s help names both fixes: declare the type (`': Int'`), or write a block body, which returns `Unit`. `E3001`'s help says the same for functions.

Rejected:
- **Retiring `E4011`**: the type checker alone would then accept an exported expression body, inferring a type no ABI could carry.
- **One code for both stages**: codes name their stage (`diagnostics`, "Code range identifies the stage").

**Compile-time cost.** None.

### D5. Library declarations without a body return `Unit` at every visibility (autonomous)

An `intrinsic` or `external` declaration has no body to infer from, and Phase 1 and the intrinsic catalog comparison already read a missing result as `Unit`; the type checker now does too for exported ones (`public intrinsic fun ...`), as it did for private ones (every `external fun` is private, `E4029`). The library keeps writing `: Unit` on its intrinsics, which this change does not touch (D7 removes it from block bodies only).

Rejected:
- **Requiring a result on library declarations**: the rule would differ between Phase 1 and the type checker again, for code only the library writes.

**Compile-time cost.** None.

### D6. `prism fmt` keeps `: Unit` as written (autonomous)

The formatter neither removes a redundant `: Unit` nor adds one, as it keeps other written forms (`formatting`, "Written Forms Are Preserved"). Removing it is a style rule (ktlint's optional "no Unit return type" rule), which would rewrite every program that wrote it, against the formatter's rule of changing layout only.

Rejected:
- **Removing `: Unit` from block bodies**: a style decision for the user; possible later as an opt-in lint.
- **Adding `: Unit`**: undoes the point of the change.

**Compile-time cost.** None.

### D7. The library and the examples drop their redundant `: Unit` (autonomous)

The shipped code is what users copy, so the 44 block-bodied functions of `library/` and `examples/` that write `: Unit` (28 exported, which needed it, and 16 private ones, for the same style) drop it, including the hot-reload session's edited copy of the todo screen (`examples/apps/todo/sessions/*.prism.v2`), which must stay the screen with one edit. Function types (`() -> Unit`), intrinsic declarations (D5) and expression bodies keep their `Unit`. Group keys come from declaration paths, not positions (`compose`), so no dump or session output changes; the ABI hash of each file is unchanged (D1).

Rejected:
- **Keeping them**: the library would keep teaching the old rule.
- **Only the exported ones**: two styles in one file.

**Compile-time cost.** None.

## Risks / Trade-offs

- [A tool or test pins the old `E4011` for a block body] → the three fixtures and two tests that did are rewritten to the new rule (tasks 2.x), and `cargo test --workspace` covers the rest.
- [A reader may expect `return x` to infer the type, as some languages do] → D3's help names the type to declare.

## Migration Plan

No user code breaks: every program that compiled still compiles, with the same ABI hashes. Programs that wrote `: Unit` only to satisfy `E4011` may drop it.
