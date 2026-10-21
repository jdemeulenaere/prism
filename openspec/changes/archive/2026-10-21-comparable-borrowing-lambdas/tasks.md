# Tasks

Fixtures go under `crates/prism-cli/tests/fixtures/<spec>/`, one case per scenario, named after it, as the header of `fixture_tests.rs` describes; executable cases run under `--check-allocations`.

## 1. Reconcile

- [x] 1.1 Re-read `compose`, `mir` and `code-generation` in `openspec/specs/` and the landed code, re-base the MODIFIED blocks on the current text, and get `openspec validate comparable-borrowing-lambdas --strict` clean.

## 2. MIR (D9)

- [x] 2.1 In `crates/prism-mir/src/mir.rs`, add `CaptureIdentity { Address, Value, Version }` and `Body::capture_identities: Vec<CaptureIdentity>` (empty unless comparable), and the composer operations `KeepableLambda`, `KeepLambda(Type)` and `KeptLambda { index, ty }`; carry them through `codec.rs`, `dump.rs` (`comparable [...]` after a closure's header), `validate.rs` (none or one identity per capture local), `instantiate.rs` and every `Body` construction site.

## 3. Compose transform (D1 to D3, D6)

- [x] 3.1 In `stability.rs`, make a plain, non-nullable, non-composable function parameter keepable, with a helper telling plain function parameters from `escaping` ones.
- [x] 3.2 In `identity.rs`, find comparable lambdas in `HiddenCaptures::of`: closures a composable body gives, through single-assignment locals, to a plain function parameter of a composable call returning `Unit`, that borrow their captures; classify each capture (D2), give the closure hidden version captures for its reference and address captures, and record its identities.
- [x] 3.3 In `lib.rs`, append the hidden capture locals and the identities to each comparable closure's body (a closure that is not composable gets no other rewrite).
- [x] 3.4 In `rewrite.rs`, test plain function arguments with `keepable_lambda` before the restart group and keep them with `keep_lambda`; in `restart.rs`, read them with `kept_lambda`.
- [x] 3.5 Unit tests for keepability and the MIR scenarios ("A provider's captures in composed MIR", "A closure given to a plain function records no identity", "A skippable body keeping a lambda", "A plain function parameter makes a composable skippable") with `composed-mir.snap` fixtures.

## 4. Compose runtime (D7, D8, D12)

- [x] 4.1 Add `kept_lambda` to `prism_runtime::Descriptor` (null in every Rust-defined descriptor).
- [x] 4.2 In `crates/prism-compose`, add the `KeptLambda` record (a slot type and three entries), the shared fingerprint, `Composer::keep_lambda` (in-place overwrite, comparison outside the state borrow, the reload pass comparing) and `Composer::kept_lambda` (fingerprint and function type checked), and the entry points `prism_compose_lambda_keepable`, `prism_compose_keep_lambda` and `prism_compose_kept_lambda` in `entry.rs` and `functions.rs`.
- [x] 4.3 Rust tests: keeping, comparing, replacing and reading kept lambdas, the misuse of a slot of another function type, and "Kept lambdas in steady state" in `tests/allocations.rs`.

## 5. Backend (D4, D7)

- [x] 5.1 In `crates/prism-codegen/src/unit.rs`, make descriptors five words and define `<closure>#kept-lambda` for comparable closures and `<unit>#kept-lambda` for closures without captures; plain views keep a null fifth word.
- [x] 5.2 In `glue.rs`, generate `#identified-environment`, `#equals-kept-environment` and `#keep-environment` from the closure's frame environment layout and its identities.
- [x] 5.3 In `lower.rs`, lower `KeepableLambda`, `KeepLambda` and `KeptLambda` to the three entry points.
- [x] 5.4 Fixtures: code-generation "Entries of a comparable closure" and "A restarted provider reads its kept captures".

## 6. Behaviour fixtures and timing (D5, D10, D11)

- [x] 6.1 Compose fixtures for every executable scenario of "Lambdas Given to Plain Parameters Are Kept by Their Identity", "A Lambda Without Identity Runs in a Replaceable Group" and "A Scope Restarted Alone Calls Its Kept Lambda", the headless typing session with `dump recompositions`, and the watch case of "A Reload Gives Kept Lambdas Again".
- [x] 6.2 Add the `comparable-lambdas` and `lambda-captures` shapes to `crates/prism-cli/tests/compile_timing.rs` and run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` on an idle machine.

## 7. Checks and records

- [x] 7.1 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism` and the headless UI entries.
- [x] 7.2 Mark C8 (c) done in `docs/milestone-2-review-notes.md`, add the follow-ups to `ROADMAP.md`, and keep `docs/decisions-for-review.md` in step with `design.md`.
