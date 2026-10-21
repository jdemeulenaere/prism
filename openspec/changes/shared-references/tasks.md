# Tasks

Fixtures go under `crates/prism-cli/tests/fixtures/<spec>/`, one case per scenario, named after it, as the header of `fixture_tests.rs` describes; executable cases run under `--check-allocations`.

## 1. Reconcile

- [ ] 1.1 Re-read `type-system`, `ownership`, `references`, `code-generation` and `execution` in `openspec/specs/` and the landed code of `mutable-fields-through-references`, re-base the MODIFIED blocks on the current text, and get `openspec validate shared-references --strict` clean with no INFO lines.

## 2. Types (D1, D3)

- [ ] 2.1 Add `Type::Rc(Box<Type>)` in `crates/prism-typed-tree/src/types.rs` beside `Type::Heap` (substitution, display, qualified names, `is_copy` false, `is_clone` true, `converts_in_place` invariant, `contains_keeper`, borrow-free checks) and its ABI type text and fingerprint in `crates/prism-abi/src/abi_type.rs`.
- [ ] 2.2 In `crates/prism-typechecker/src/checker.rs`, type `Rc(value)` like `Heap(value)` (explicit, expected, value type; `E4004`, `E4022`), reserve the name (`E4010`, `E4001`), and give `Rc<T>` equality when `T` has it.
- [ ] 2.3 Fixtures: "Sharing a value", "Wrong arguments of Rc rejected", "A declaration named Rc rejected", "Rc types are invariant", "A share is Clone whatever its contents", "Equal contents of distinct shares".

## 3. Reading through shares (D2)

- [ ] 3.1 Extend every read that peels `Heap` (field access, method receivers, safe navigation, `when`, `for`, templates, copy-out, lending to `&T`/`(&T)?` parameters) to peel `Rc` as a shared layer; reject moves out (`E4017`, help), `*r = v`, `&mut` and `mut fun` receivers on the contents (`E4003`) except `var` fields, whose writes and borrows follow `mutable-fields-through-references` (an `Rc` dereference is a shared layer, so guarded fields take accesses and writes are checked).
- [ ] 3.2 Fixtures: "Reading and lending a share", "Writing a var field through a share", "Moving or replacing the contents rejected".

## 4. Captures (D4)

- [ ] 4.1 In `crates/prism-typechecker/src/captures.rs`, for closures that own their captures, find the first `Rc` on each captured path and record a share capture (`CaptureMode::Share` in `crates/prism-typed-tree`, printed by `dump-typed-tree`); the rest of the path is read through it.
- [ ] 4.2 Lower share captures in `crates/prism-mir/src/build/closure.rs` as a clone of the `Rc` place into the environment (a momentary access when the path crosses a guarded field); in `crates/prism-borrowck/src/escapes.rs`, a share capture holds no borrow.
- [ ] 4.3 Fixtures: "An escaping closure takes a share through a reference", "A stored closure leaves its share's binding usable".

## 5. Code generation (D5, D6)

- [ ] 5.1 In `crates/prism-codegen/src/layout.rs` and `glue.rs`, lay out `Rc<T>` as a pointer to `{ count, contents }`, generate `#clone(Rc<..>)` (increment), `#drop(Rc<..>)` (decrement, contents' drop glue and free at zero) and equality glue through the contents; construct shares in `lower.rs`; include `Rc` in slot contracts and fingerprints (`contract.rs`).
- [ ] 5.2 Fixtures: "Share glue in the IR dump", "Shares held by a list and a closure", "A cycle is reported as a leak".

## 6. Timing and checks

- [ ] 6.1 Add the `shared-captures` shape to `crates/prism-cli/tests/compile_timing.rs` and run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` on an idle machine.
- [ ] 6.2 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism` and the headless UI entries.
- [ ] 6.3 Add `Weak<T>`, identity comparison and unique-share operations to `ROADMAP.md` as follow-ups; keep `docs/decisions-for-review.md` in step with `design.md`.
