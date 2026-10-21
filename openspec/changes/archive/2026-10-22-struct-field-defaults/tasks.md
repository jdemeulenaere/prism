# Tasks

Fixtures go under `crates/prism-cli/tests/fixtures/<spec>/`, one case per scenario, named after it, as the header of `fixture_tests.rs` describes; executable cases run under `--check-allocations`.

## 1. Reconcile

- [x] 1.1 Re-read `syntax`, `type-system`, `compilation-and-abi`, `mir`, `execution` and `formatting` in `openspec/specs/` and the landed code, re-base the MODIFIED block on the current text, and get `openspec validate struct-field-defaults --strict` clean with no INFO lines.

## 2. Syntax and formatting (D1, D5)

- [x] 2.1 Add `default: Option<Expr>` to `StructField` in `crates/prism-ast/src/decl.rs` and parse `= <expression>` after a field's type in `parse_struct` (`crates/prism-parser/src/parser.rs`); keep `E2001` for payload defaults and untyped fields, with messages.
- [x] 2.2 Print defaults in `crates/prism-formatter`, keeping one-line bodies; fixtures "Field defaults parse", "Defaults on payloads and untyped fields rejected", "Field defaults formatted".

## 3. Type checking (D1 to D3)

- [x] 3.1 In `crates/prism-typechecker/src/checker.rs`, check each field default in a scope of the struct's type parameters and the earlier fields as shared borrows, reusing the parameter-default path (not composable, `E4008`; no moves, `E4017`), and compute its `DefaultInputs` with `prism_ast::default_inputs`.
- [x] 3.2 In `construct_struct`/`construct_struct_with`, bind arguments to fields with the call matcher (positional, named, trailing lambda), fill omitted fields from their defaults as explicit default slots of the `Construct` node (`crates/prism-typed-tree/src/tree.rs`), and apply D3's `E4007` rule.
- [x] 3.3 Fixtures: "Omitting defaulted fields", "A default reading an earlier field", "Invalid defaults rejected", "A handle cannot be forged", "A hidden field with a default is omitted".

## 4. ABI (D4)

- [x] 4.1 Record per-field `has_default` and `DefaultInputs` in struct definitions (`crates/prism-abi/src/signature.rs`, `abi_type.rs`) and hash each default's syntax; import them so other files' constructions match arguments the same way.
- [x] 4.2 Fixtures: "Changing a field default", "A body edit beside a field default" (build-cache style, as the parameter-default case).

## 5. Lowering and code (D2)

- [x] 5.1 Lower each default to a generator in `crates/prism-mir/src/build/`, and lower constructions with default slots to calls of the generators in field order; keep generic generators in generic records and instantiate them like parameter defaults (`summary.rs` requests). Applied as D7: the generators are the parameter-default generators (`BodyOwner::Default`, `Callee::Default`) of the constructor path `<module>::<Struct>`, so no new variants, and a generic struct's record has no function body.
- [x] 5.2 Give the generators symbols and slots in `crates/prism-codegen` as parameter-default generators have.
- [x] 5.3 Fixtures: "A construction calling a field default", "Defaults run once per construction", "A generic field default".

## 6. Timing and checks

- [x] 6.1 Add the `struct-field-defaults` shape to `crates/prism-cli/tests/compile_timing.rs` and run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` on an idle machine.
- [x] 6.2 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism` and the headless UI entries.
- [x] 6.3 Keep `docs/decisions-for-review.md` in step with `design.md`.
