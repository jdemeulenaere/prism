# Tasks

## 1. Reconcile

- [ ] 1.1 Re-read `example-apps` and `ui` in `openspec/specs/` and the examples as the earlier C9 packets left them; re-base the MODIFIED blocks, and get `openspec validate examples-with-model-objects --strict` clean with no INFO lines.

## 2. Examples (D1 to D3)

- [ ] 2.1 Rewrite `examples/apps/counter/main.prism` with `CounterModel` (D1).
- [ ] 2.2 Rewrite `examples/apps/todo/model.prism`, `screen.prism` and `large.prism`, and the reload copies under `examples/apps/todo/sessions/`, with the model objects of D2.
- [ ] 2.3 Adapt `examples/demo/ui/ui.prism`, `examples/run/compose/counter.prism` and `examples/run/main.prism` (D3).
- [ ] 2.4 Add the test "The examples' models" beside the examples' composable test in `crates/prism-cli/tests/fixture_tests.rs`; run every example session and update snapshots whose lines moved, reading each diff.

## 3. Documents (D4)

- [ ] 3.1 Update README.md, AGENTS.md §3 (`example-apps`, `ui`), `ROADMAP.md` (tick the C9 item and its packets; follow-ups), `docs/milestone-2-review-notes.md` (C9 done) and the review summary of `docs/decisions-for-review.md` (C9's decisions under "Decisions taken on the user's direction" and the medium and high rows).

## 4. Checks

- [ ] 4.1 Run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace`, `prism check` and `prism fmt --check` on `examples/`, `prism run --check-allocations examples/run/main.prism`, the headless UI entries, and the frame benchmarks against the numbers after `library-state`; run the counter and the todo app once in a window (`PRISM_WINDOW_TESTS=1` app tests), closing every window.
