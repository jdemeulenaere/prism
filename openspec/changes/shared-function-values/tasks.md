# Tasks

Each group is one commit or a few, green on its own (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` read from its `test result:` lines), rebased on `main`. Every group that touches a compiler crate ends with `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture`, and every group that changes generated code with `app_frame_timing` and `cold_start_timing` run the same way; a shape or a record that moves is named in `design.md` with its cause. Prerequisites: `count-optimizer` group 4 and `state-objects` are on `main`.

## 1. Reconciliation and the plain fix

- [x] 1.1 Reread `design.md` against `main` as it stands (the survey's references are of `b01b1884`); write the MODIFIED and REMOVED deltas the proposal lists (`ownership`, `references`, `type-system`, `syntax`, `mir`, `typed-tree`, `code-generation`, `compose`, `ui`, `hot-reload`, `diagnostics`, `execution`), each requirement under 500 characters; verify `openspec validate shared-function-values --strict`
- [x] 1.2 Count what group 7 will rewrite: fixtures, examples and library files that write `escaping` or `&F`, by directory, in `design.md`
- [x] 1.3 D12 as a plain fix: a `return` without a label inside a lambda is an error whose help names the labelled form; a case from real source for `forEach`, a nested lambda and a lambda in a composable; the main `syntax` or `type-system` scenario added in the same commit (on `main` before the apply started, `80dde436`; checked against D12 in `design.md`, "Reconciliation with `main`")
- [x] 1.4 `crates/prism-cli/tests/function_value_timing.rs`: D14's rows measured on `main` before any change, as the baseline table of `design.md`

## 2. The representation, behind today's rules

- [x] 2.1 `prism-object`: the closure descriptor (an object descriptor with the code slot at a fixed place, a flag for borrowing closures, the capture table of D9) and the count word's "in a frame" flag; the runtime's release ignores it as it ignores a static object
- [x] 2.1b What a checked run catches of a frame closure kept without a share (D3 as adjusted in "Reconciliation with `main`"): `prism_rt_object_retain` (covering word retain, array sets, `keep_share`, foreign retains) stops loudly on `FRAME_BIT`; every non-keeper runtime entry that keeps a function value (`prism_compose_start`, `_set_content`, `_end_restart_group`, `keep_value`, `store`, `store_new`, `prism_compose_keep_for_readers`) asserts `!is_in_frame()` (while Group-2 `@Keeper` composable-content entries `prism_compose_start_composable`, `_set_composable`, `prism_ui_run_app` take content lent via `FunctionValue::share_for_keeper`, promoting described frame closures and preserving Group-2 borrowing closures); the static guard is `check_function_values` in `verify_counted` and `MirFile::validate` (exit-trace stack-pointer probing stays deferred per open question 3)
- [x] 2.2 `prism-codegen`: `Type::Fn` is one word (`layout.rs`); a lambda's descriptor and table as data (`unit.rs`); static objects for lambdas without captures and for named functions used as values; frame objects; the call as three loads (`lower.rs`); nullable function values as the zero word
- [x] 2.3 `prism-runtime/src/function_value.rs`: release, trace, equality, hash and promotion from the table; the generated entries kept only for a closure holding a single-owner value
- [x] 2.4 The promoting share (D3): `share` as an rvalue of counted MIR for a function-typed local (`prism-mir/src/counts.rs`, `validate.rs`, `prism-codegen/src/lower.rs`), `is_counted` over function types (making function parameters and receivers lent and results / constructor parameters owned), `FrameClosureKind` single-pass classification replacing `lower.rs`'s per-body scans, `check_function_values` in `verify_counted` and `MirFile::validate`; `escaping` and `&F` lowered onto the new representation with their rules unchanged
- [x] 2.5 `prism-compose` and `prism-ui`: `keep_value`, the handler entries and every runtime entry that takes a function value, over one word
- [x] 2.6 The fixtures' error injection (`PRISM_INJECT=all`: 4,366/4,366 passed) and the naive counts mode (`PRISM_COUNTS_SAMPLE=all`: 4,366/4,366 passed) over all fixtures; full workspace tests, examples, D14 (5/7 rows met; rows 2–3 stay at open question 2's aarch64 materialization cost), `app_frame_timing`, `cold_start_timing`, and `compile_timing` recorded in `design.md`

## 3. The rules

- [x] 3.1 Function values are shared (D3, D7): an owning closure captures a state and a class value by a share where it captures a pointer into a slot today (`CaptureMode::Pointer`; the reconciliation's first finding); a use after `val g = f`, a value passed twice, a property of function type without `escaping`, a data class property, a result; `E5001`, `E4018` and `E4044` no longer name a function value; cases from Kotlin twins
- [x] 3.2 Cells (D6): the two runtime descriptors, a captured and reassigned `var` declared as a cell, reads and writes through it, `E4028` narrowed to types without a word form; cases for loops, recursion, nested lambdas, and a variable seen after its function returned, each against Kotlin's output
- [x] 3.3 Word form (D1): `has_word_form`, the coercion to `Any` and to a type parameter's word as a share, `List<() -> Unit>`, `MutableState<(() -> Unit)?>`, a map of functions; `E4048` and `E4002` no longer name a function type
- [x] 3.4 Equality, hash and text (D8); `===` on function types rejected with help naming `==`

## 4. `inline`

- [x] 4.1 `inline`, `noinline` and `crossinline` parsed, formatted, in the ABI entry and its hash; `reified` still `E2001`
- [x] 4.2 The inline-parameter check (D4) in place of the escape analysis of unmarked parameters; `E5007` reworded, its catalog row edited
- [x] 4.3 A lambda's kind from its position (D5); a borrowing closure refused by promotion
- [x] 4.4 The library marked where Kotlin's and Compose's are (the collection operators, the scope functions, `repeat`, `remember`); each composable whose content parameter stays keep-able listed in the `ui` delta with its reason
- [x] 4.5 Every unmarked function parameter may be kept; cases: a class storing its constructor's lambda, a function returning its parameter, a registry of callbacks

## 5. Compose

- [x] 5.1 Memoized lambdas (D10) in `prism-compose-transform` and `keep_value`: compared in the frame, promoted on a change
- [x] 5.2 Function-typed parameters keepable (`stability.rs`); a composable with a callback parameter skips; recomposition counts of the example apps before and after in `design.md`
- [x] 5.3 Handler entries own a share and are matched by word (`handlers.rs`, `prism-ui/src/setters.rs`, `entry.rs`)
- [x] 5.4 The toolkit's signatures are Compose's (`onClick: () -> Unit`, `onValueChange: (String) -> Unit`, ...), read from the Compose sources file by file
- [x] 5.5 The fifteen `references/a-callback-parameter-kept-by-the-composition-rejected*` fixtures and the generator `callback_parameter_programs.rs` expect running programs; verify each against its expected output and under error injection

## 6. Part closures

- [ ] 6.1 The part closure (D11): recognized where it is written, its uncounted owner, its share and release, the property paths' check
- [ ] 6.2 Cases under `--check-allocations`, each freeing everything: an initializer, an assignment in `init` and in a member, an overwrite, a copy between two properties, a subclass's property, the lambda held by another object that outlives the first reference to its owner; and one case that is not a part (a lambda in a list the object holds) whose cycle the exit report names

## 7. Deletion

- [ ] 7.1 The codemod: `escaping` removed and `&F` rewritten to `F` in the library, the examples and the fixtures counted by 1.2; no case directory deleted
- [ ] 7.2 `escaping` and the function reference type leave the parser, the checker, the ABI and the specs; the inline and allocated environment kinds, the duplicate entry, `CaptureMode::Pointer` and the durability analysis for function values, the keepers of callbacks leave the compiler; the diagnostics catalog's rows follow
- [ ] 7.3 `compile_timing`, the frames and the cold start; verify D14

## 8. Function types over type parameters

- [ ] 8.1 A lambda compiled in the form its expected type calls (D13); `class Button<T>(val onClick: (T) -> Unit)` accepted (`generic-classes` D5's rejection removed)
- [ ] 8.2 The adapter closure for a typed function value in a generic position, one body per function type
- [ ] 8.3 Cases against Kotlin twins: `Int`, `Long`, `String` and class type arguments, a function stored typed and passed generic

## 9. Measurements and documents

- [ ] 9.1 D14's table completed in `design.md` on a quiet machine; each miss with its cause
- [ ] 9.2 `docs/design/memory-model.md` (function values are one word), the guide's section on lambdas, `AGENTS.md` §3's index lines, `ROADMAP.md`'s entries that this packet closes
- [ ] 9.3 A fresh reviewer attacks the seven points of `design.md`; then archive
