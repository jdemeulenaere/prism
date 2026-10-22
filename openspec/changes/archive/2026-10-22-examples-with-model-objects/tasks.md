# Tasks

## 1. Reconcile

- [x] 1.1 Re-read `example-apps` and `ui` in `openspec/specs/` and the examples as the earlier C9 packets left them; re-base the MODIFIED blocks, and get `openspec validate examples-with-model-objects --strict` clean with no INFO lines.

## 2. Examples (D1 to D3, D5, D6)

- [x] 2.1 Rewrite `examples/apps/counter/main.prism` and its reload copy with `CounterModel` (D1).
- [x] 2.2 Give the todo model field defaults, `nextId` as a plain `var` field, and `remember { TodoList() }` in `TodoApp`, in `model.prism`, `screen.prism` and the reload copy under `examples/apps/todo/sessions/` (D2; the rest landed with `composable-arguments-outlive` and `library-state`).
- [x] 2.3 Write the reference program's handler as `count.value += 1`; keep the tour's single-value states (D3).
- [x] 2.4 Add the test "The examples' models" beside the examples' composable test in `crates/prism-cli/tests/fixture_tests.rs`; run every example session (no snapshot moved).
- [x] 2.5 Drop the `.clone()` of a state's string from the `ui` scenarios and their fixtures (D5), and add the fixture "A remembered model's methods in callbacks" for the user's counter sketch (D6).

## 3. Documents (D4)

- [x] 3.1 Update README.md (the vision bullets on state, the language and compose lines, the allocation check, the examples list, the known limits), AGENTS.md §3 (`example-apps`), `docs/milestone-2-review-notes.md` (C9 implemented) and `docs/decisions-for-review.md` (D5, D6). `ROADMAP.md`'s C9 item is ticked at archive.

## 4. Checks

- [x] 4.1 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism`, the headless UI entries, and the frame benchmarks against the numbers after `library-state`; run the counter and the todo app once in a window (`PRISM_WINDOW_TESTS=1` app tests), closing every window.
