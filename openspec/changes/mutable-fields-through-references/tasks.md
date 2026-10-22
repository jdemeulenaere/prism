# Tasks

Fixtures go under `crates/prism-cli/tests/fixtures/<spec>/`, one case per scenario, named after it, as the header of `fixture_tests.rs` describes; executable cases run under `--check-allocations`.

## 1. Reconcile

- [x] 1.1 Re-read `references`, `type-system`, `extension-functions`, `collections`, `ownership`, `mir`, `code-generation`, `execution` and `compose` in `openspec/specs/` and the landed code (including `struct-field-defaults` if it landed), re-base the MODIFIED blocks on the current text, and get `openspec validate mutable-fields-through-references --strict` clean with no INFO lines.

## 2. Type checking (D1, D2, D7)

- [x] 2.1 In `crates/prism-typechecker/src/checker.rs`, make a `var` field a mutable place through any path: replace the `contents_writable` walk for field targets with "the last field is `var`", keep it for `*r = v`, list elements and non-field `mut fun` receivers; drop the `for (x in &mut xs)` help for field writes; keep `E4003` texts for `val` fields.
- [x] 2.2 Classify each field place as simple or guarded (D2) and whether its path crosses a shared layer (D4), recorded on the typed tree's field places (`crates/prism-typed-tree/src/tree.rs`) for lowering.
- [x] 2.3 In `crates/prism-typechecker/src/captures.rs`, end captured paths before a guarded field reached through a shared reference (D7).
- [x] 2.4 Fixtures: "Writing fields through a shared reference", "Val fields and whole values stay immutable", "A field write is seen through every reference", the rewritten type-system, extension-functions and collections scenarios, "Mutable receiver on a var field through a shared reference", "A path stops before a guarded field reached through a reference", "A var field of a top-level value".

## 3. MIR and borrow checker (D3 to D7)

- [x] 3.1 Generalize the state guards of `crates/prism-mir/src/build/state.rs` into field accesses: `StatementKind::BeginAccess { place, kind, span }` and `StatementKind::EndAccesses { depth }` with a saved-depth local per access scope (statement temporaries, binding blocks that can hold a borrow), one access per guarded field a path crosses, exclusive accesses for mutable borrows and writes, and an extra exclusive access for mutable borrows through shared layers of places reached through guarded fields (D3); carry them through `codec.rs`, `dump.rs` (`access begin shared|exclusive`, `access end`), `validate.rs` and `instantiate.rs`.
- [x] 3.2 Bracket calls whose result can hold a borrow by the caller's scope, and leave the callee's accesses held at a return of such a result (D5); end assigned values' accesses before the write and copy-outs' after the copy (D6).
- [x] 3.3 In `crates/prism-borrowck`, treat a write or mutable borrow of a `var` field through a shared reference as a mutable loan of that place (D7), and report a use after an access ended as `E5006` (`FieldAccessEnded`, generalizing `StateFlagEnded` in `error.rs`), with labels and help.
- [x] 3.4 Fixtures: the three mir scenarios, "A borrow kept past its statement rejected", "A conflict in one body is a compile error".

## 4. Runtime and code generation (D8)

- [x] 4.1 Add `crates/prism-runtime/src/access.rs`: a thread-local stack of `{ start, size, kind, group }`, `prism_rt_access_begin(address, size, kind, group, location)`, `prism_rt_access_depth()`, `prism_rt_access_end_to(depth)`, the located panic `field accessed while borrowed`; Rust tests for "Accesses in a Rust test".
- [x] 4.2 Lower `BeginAccess`/`EndAccesses` in `crates/prism-codegen/src/lower.rs` (externals in `externals.rs`), with the field's offset and size from `layout.rs`; restore the depth on every scope exit the MIR marks.
- [x] 4.3 Fixtures for every executable references and execution scenario of this change; "A loop over a guarded field" as a MIR-count fixture; a release benchmark of a 1,000-element guarded loop in `crates/prism-cli/tests/` (ignored, like the other benchmarks).

## 5. Compose identities (D10)

- [x] 5.1 In `crates/prism-compose-transform/src/identity.rs`, give no identity to borrows whose projections cross a `var` field of a remembered value, a top-level value or a borrowed parameter, and make borrows of a top-level value's `var` fields uncertain instead of static (`rewrite.rs`).
- [x] 5.2 Fixture: "A part reached through a var field has no identity".

## 6. Records, timing and checks

- [x] 6.1 Update the `E4003` and `E5006` rows of `openspec/specs/diagnostics/spec.md`, and the run-time errors list of `execution` if it enumerates them.
- [x] 6.2 Add the `guarded-field-accesses` shape to `crates/prism-cli/tests/compile_timing.rs` and run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` on an idle machine.
- [ ] 6.3 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism` and the headless UI entries; check that the example sessions' frame timings are unchanged (no guarded field in the examples).
- [ ] 6.4 Keep `docs/decisions-for-review.md` in step with `design.md`.
