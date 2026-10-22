# Tasks

Fixtures go under `crates/prism-cli/tests/fixtures/<spec>/`, one case per scenario, named after it, as the header of `fixture_tests.rs` describes; executable cases run under `--check-allocations`.

## 1. Reconcile

- [x] 1.1 Re-read `syntax`, `extension-functions`, `compilation-and-abi`, `formatting` and `execution` in `openspec/specs/` and the landed code of `mutable-fields-through-references`, re-base the MODIFIED blocks, and get `openspec validate writable-extension-properties --strict` clean with no INFO lines.

## 2. Syntax and formatting (D1, D2, D5)

- [x] 2.1 In `crates/prism-ast/src/decl.rs`, give extension properties an optional setter (parameter name, optional type, body); parse it in `crates/prism-parser/src/parser.rs` after the getter, with the `E2001` cases of the syntax delta; make `set` contextual like `get`.
- [x] 2.2 Print setters in `crates/prism-formatter`. Fixtures: "Writable properties parse", "set as an identifier", the rewritten and new scenarios of "Extension Property Declarations Are Restricted", "A setter formatted".

## 3. Checking (D2 to D4)

- [x] 3.1 In `crates/prism-typechecker/src/checker.rs`, check setter bodies as extension bodies with a shared receiver and one parameter (the property's type, or `T` for `&T`), not composable; register writable properties in the extension table with their setter.
- [x] 3.2 Type assignments and compound assignments whose target is a writable property as setter calls (a normalized call marked `SpelledOperator::Assign` in `crates/prism-typed-tree/src/tree.rs`, D8), keep `E4003` with help for properties without setters.
- [x] 3.3 Fixtures: "A property written through its setter", "A reference-typed property replaces its value", "A property assigned through a share", "A setter called while a getter's borrow is held", "A compound assignment through a getter lending a guarded field", "A compound assignment evaluates its receiver once", "A setter writes var fields through its shared receiver", "A setter parameter of another type rejected", "A property write in the typed tree".

## 4. ABI, lowering and code (D3, D5)

- [x] 4.1 Export setters in `crates/prism-abi/src/signature.rs` (presence and parameter type, hashed; `prism abi` prints `var`); ingest them for importers.
- [x] 4.2 Lower setter bodies and calls in `crates/prism-mir` and give setters symbols and function-table slots in `crates/prism-codegen`, so a reload swaps them.
- [x] 4.3 Fixtures: "A setter body is not part of the ABI", "Adding a setter changes the ABI", "Setters run in order", "A setter edit reaches the next assignment".

## 5. Timing and checks

- [ ] 5.1 Add a write and a compound assignment of a property per function to the `extension-properties` shape of `crates/prism-cli/tests/compile_timing.rs` and run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` on an idle machine.
- [ ] 5.2 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism` and the headless UI entries.
- [ ] 5.3 Update the `E2001` and `E4003` rows of `openspec/specs/diagnostics/spec.md`; add `private set` and member properties to `ROADMAP.md` as follow-ups; keep `docs/decisions-for-review.md` in step with `design.md`.
