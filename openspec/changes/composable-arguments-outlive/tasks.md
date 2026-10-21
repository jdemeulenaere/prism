# Tasks

Fixtures go under `crates/prism-cli/tests/fixtures/<spec>/`, one case per scenario, named after it, as the header of `fixture_tests.rs` describes; executable cases run under `--check-allocations`. The groups are ordered so that each commit passes `cargo test --workspace`: the new rule is computed first, then the runtime keeps values, then callbacks switch, then the rule is enforced, then the old machinery goes.

## 1. Reconcile

- [ ] 1.1 Re-read `references`, `compose`, `type-system`, `ownership`, `syntax`, `typed-tree`, `mir`, `code-generation`, `standard-library`, `ui`, `compilation-and-abi`, `formatting`, `execution` and `example-apps` in `openspec/specs/` and the landed code of `mutable-fields-through-references`, `shared-references` and `writable-extension-properties`; re-base every MODIFIED block (compose "Callers Say What They Know of Each Argument" and ownership "Built-In Copy Types" were modified by earlier packets), turn REMOVED blocks for requirements an earlier packet already changed into the right form, and get `openspec validate composable-arguments-outlive --strict` clean with no INFO lines.
- [ ] 1.2 Probe on the release binary which fixtures and example sessions pass a state's value, an element of a state's list or a field of a local to a composable, and list them in `design.md` (they change in groups 4 and 5).

## 2. Durability and keep kinds (D1 to D7)

- [ ] 2.1 Add `crates/prism-typechecker/src/durability.rs`: a durability flag per local binding (remembered, top-level, shared-reference parameter, capture of a composable lambda or of a composition's content, single-assignment `val` reference, loop and pattern bindings of durable places, conditionals of durable references), and the classification of a place's projections (`val` fields, dereferences, elements, boxes durable; `var` fields, state values, call results, `&mut` and owned roots not; the last `Rc` after the last non-durable step).
- [ ] 2.2 Record keep kinds on composable call arguments (`ArgumentKeep::{Durable, Share { at }, Moved}`) and on calls of composable function values in `crates/prism-typed-tree/src/tree.rs`; lower owned-local arguments of `&T` parameters as moves into the argument's temporary (`checker.rs`); print them in `dump.rs`.
- [ ] 2.3 In `crates/prism-typechecker/src/captures.rs`, give closures given to function-reference parameters of composables the capture kinds of D7 (`CaptureMode::{Copy, Pointer, Share, Move}`), reusing `shared-references`' share rule.
- [ ] 2.4 Fixture: "A row's argument and its callback's captures" (typed tree); unit tests of the classification.

## 3. Keeping values in the composition (D8 to D11)

- [ ] 3.1 In `crates/prism-compose/src/handlers.rs`, turn the handler table into the store of kept values: entries owned by the group open at the call, matched by position, stable storage (no move while kept), equality through the descriptor's entry for closures and `==` glue for `Copy` values, deferred release in the release order (`composition.rs`, `composer.rs`); handler registrations that refer to a function value without owning it; entry points in `entry.rs`/`functions.rs` (`prism_compose_keep_value`, `prism_compose_keep_share`, `prism_compose_register_reference`), and the allocation report's handler count covering both.
- [ ] 3.2 In `crates/prism-compose-transform`, emit the keep operations of mir "Composable Calls Keep What They Pass" from the keep kinds (`rewrite.rs`), keep references by address only and stop passing version words (`stability.rs`, `restart.rs`; `identity.rs` removed); in `crates/prism-mir`, add the keep operations (`mir.rs`, `codec.rs`, `dump.rs`, `validate.rs`).
- [ ] 3.3 In `crates/prism-codegen`, drop version words from composable signatures (`unit.rs`, `lower.rs`), lower the keep operations, call function references through their address (`lower.rs`), and give remembered values computed again new storage (with `prism-compose`'s `remember` slots).
- [ ] 3.4 Rust tests: "Kept values in a Rust test", "Rebuilding equal closures allocates nothing" (`crates/prism-compose/tests/allocations.rs`), the release-order test with registrations.

## 4. Callbacks become function references (D7, D12, D13, D15)

- [ ] 4.1 In `library/prism/compose/{runtime,ui,foundation,material3,layout}.prism`, replace every `attached` parameter by a function reference (`SideEffect`, `Button`, `Checkbox`, `TextField`, `BasicTextField`, `Layout`, `LayoutNode`, the registration externals), make `clickable`, `toggleable`, `Modifier.layout` and the internal helpers that register callbacks `@ExplicitGroupsComposable compose fun`s, and give `composition`, `setContent` and `runApp` by-value content.
- [ ] 4.2 In `crates/prism-borrowck` (`escapes.rs`, `loan_flow.rs`), make a closure given to a by-value function parameter of a `@DrivesComposition` function own its environment and lend its borrows to the keeper; storing such a keeper where borrows are not tracked is `E5007`.
- [ ] 4.3 Adapt `examples/`: callbacks as references; the todo app's `Todo` items shared (`MutableState<List<Rc<Todo>>>`), `TodoScreen(list)`, `TodoRow(todo, onRemove)` toggling in place, `LeftCount(list)`, `FilterRow(selected, onSelect: &(Filter) -> Unit)`, in `examples/apps/todo/{model,screen,large}.prism` and the reload copy `sessions/editing-the-row-layout-keeps-the-list.screen.prism.v2`; the reference counter's state in an `Rc` (`examples/run/compose/counter.prism`, `examples/run/main.prism`); rename the session `adding-an-item-to-a-thousand-recomposes-every-row-once` and update its snapshot.
- [ ] 4.4 Fixtures for the ui, compose and references scenarios of this change that run apps or compositions: "A row toggles the item it was given", "One callback given to several children", "Rows given shared items of a state's list", "A template and a local given to a composable", "Root content passes what it captures", every ADDED and rewritten compose scenario, "A row's checkbox writes its item's own state", the rewritten handler and misuse scenarios of `ui`, and "Rows Rerun Only for Their Own Item".

## 5. Enforce the rule (D5)

- [ ] 5.1 Emit `E4037` (`ArgumentDoesNotOutliveComposable`) for arguments and captures the classification rejects, with labels and help (`crates/prism-typechecker/src/error.rs`); emit `E5001`'s note for moved locals used again.
- [ ] 5.2 Update the fixtures 1.2 listed; fixtures "Durable arguments", "An element of a state's list rejected", "A var field and a field of a local rejected", "What a row's callbacks capture", "A closure capturing an element of a state's list rejected", "A local used after a composable kept it", "A clickable modifier built outside composition rejected".

## 6. Remove the old machinery (D14)

- [ ] 6.1 Remove `attached`: `ParameterKind::Attached` (`crates/prism-ast/src/types.rs`), the parser and formatter cases, `Type::Fn`'s flag and `is_attached_value` (`crates/prism-typed-tree/src/types.rs`), `CoercionKind::{Attach, PlainView}`, `Rvalue::{Attach, Handle, PlainView}` and registration locals in `crates/prism-mir`, the attached rules of `crates/prism-borrowck/src/escapes.rs` and `E5010`, the ABI text (`crates/prism-abi`), and the codegen of attached handles, plain views and `#call-handler` glue.
- [ ] 6.2 Remove weak captures and capture functions: `CaptureMode::Weak`/`Capture::Weak`, the `capture` modifier, `WeakReference`, `weak`, `get` (library and intrinsic catalog in `crates/prism-typechecker/src/intrinsics.rs`), `prism_compose_state_upgrade`, and their glue and fingerprints.
- [ ] 6.3 Remove versions and comparable lambdas: `prism_compose_state_version` and state versions in `crates/prism-compose/src/state.rs`, `CaptureIdentity`, `KeepableLambda`/`KeepLambda`/`KeptLambda`, the fifth descriptor word (`crates/prism-runtime/src/function_value.rs`, `crates/prism-codegen/src/unit.rs`, `glue.rs`) and `prism_compose_lambda_keepable`/`_keep_lambda`/`_kept_lambda`.
- [ ] 6.4 Remove or rewrite every fixture of a REMOVED requirement; run `cargo test --workspace`.

## 7. Records, timing and checks

- [ ] 7.1 Update `openspec/specs/diagnostics/spec.md`: add `E4037`; retire `E5010` ("do not reuse"); update `E4017`, `E4028`, `E4029`, `E5006`, `E5007` and `E5008`; and the `E4029` rationale line.
- [ ] 7.2 Replace the shapes `borrowed-arguments`, `comparable-lambdas`, `weak-captures`, `shared-handlers` and `plain-registrations` by `durable-arguments` and `kept-callbacks` in `crates/prism-cli/tests/compile_timing.rs`, and run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` on an idle machine.
- [ ] 7.3 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism`, the headless UI entries and the example sessions; compare the 1,000-item frame benchmarks (`crates/prism-cli/tests/app_frame_timing.rs`) with the numbers before the change, and run the opt-in window tests once (`PRISM_WINDOW_TESTS=1`).
- [ ] 7.4 Update AGENTS.md §2 (invariant 6 still names generational handles until `library-state`) and §3 summaries for `references`, `compose`, `type-system`, `mir`, `code-generation`, `ui`; mark the agreed C8 (a) "toggle through the holder" as superseded by C9 in `docs/milestone-2-review-notes.md`; add follow-ups to `ROADMAP.md` (a state-based text field, keeping composable content lambdas); keep `docs/decisions-for-review.md` in step with `design.md`.
