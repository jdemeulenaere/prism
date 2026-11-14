# Brief for Subagents

Read this fully before starting. You are one step of a long, owner-led effort to make Prism production ready. The user is away: do not ask questions. Decide, and record the decision as described below.

## Orientation

- Repository: `/Users/jdemeulenaere/Development/lang`, a Rust workspace, branch `main`.
- Read, in this order: [`north-star.md`](north-star.md) (mandate, end goal, gates, phases), `AGENTS.md` (invariants in §2, design principles in §5), [`agent-workflow.md`](agent-workflow.md) (the change loop and its pitfalls). Read specs only for the area you touch.
- `openspec/specs/` describes what is implemented. [`design/`](design) describes targets being decided or migrated to. `openspec/changes/archive/` is history only.
- **The memory model is being redesigned** ([`design/memory-model.md`](design/memory-model.md)). Unless your task is that redesign, do not extend the ownership, borrowing, field-guard, keeper or outlives machinery.
- `openspec/config.yaml` holds per-operation guidance (apply checks, archive steps). The OpenSpec skills are in `.claude/skills/openspec-*/SKILL.md`; follow their steps but ignore any instruction to stop and ask the user: the orchestrator authorises the step.

## Rules

- **End goal first:** UI code that is easy to write, fast at run time, fast to build, close to Kotlin/Compose. Compile speed is a criterion for every decision: state each decision's compile-time cost, and add `compile_timing` shapes for new stages or analyses.
- **Tests:** `cargo test --workspace`. macOS has no `timeout` command: never wrap a run in it. Confirm a run really executed by reading its `test result:` lines before committing on it. Every new scenario gets a fixture running real `.prism` source; executable ones run under `--check-allocations`.
- **Commits:** directly on `main`. Subjects: "Propose <change>", "Implement <change>: <group>", "Fix <what> in <change>", "Archive <change>", or a plain descriptive subject. Wrapped prose body. Trailer: `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>` (your own model name if different). Never push, never rewrite history, leave nothing of yours uncommitted. If a `git add` fails, make a new commit; do not amend.
- **Shared checkout:** other agents may work on `main` at the same time. Stage explicit paths only (never `git add -A` or `.`). Edit shared files (`AGENTS.md`, `ROADMAP.md`, `docs/*.md`, `openspec/config.yaml`, `Cargo.toml`, `Cargo.lock`) with small targeted edits; never checkout, restore or stash files that may hold someone else's work. A red test in a crate you did not touch may be another agent's half-finished edit: retry before "fixing" it.
- **Disk and machine:** build only in the repository's `target/`; no extra worktrees or target directories. Delete stale files in `target/debug/deps` if disk gets tight. Measure timings only on an idle machine (check `top -l 1 -o cpu | head -15`); another project of the user's may load the CPU, so rerun before believing a regression.
- **Windows:** use headless runs and the opt-in window tests (`PRISM_WINDOW_TESTS=1`). Short deliberate window runs are fine; close every window you open.

## Working in a worktree

When the orchestrator starts you in your own git worktree (your prompt says so), the shared checkout at `/Users/jdemeulenaere/Development/lang` is only where finished work is merged:

- Commit on the worktree's branch and build in the worktree's own `target/`. Build only what you need (the debug tests, and a release binary when you measure).
- **Merge after each task group that is green, not only at the end**, so that others meet your changes early: `git rebase main` in the worktree (resolve conflicts, rerun `cargo test --workspace`), then `git -C /Users/jdemeulenaere/Development/lang merge --ff-only <your branch>`.
- If the merge is refused because `main` moved, rebase and test again. If it is refused because the shared checkout has local changes to the same files (another agent's uncommitted work), wait a few minutes and retry; never stash, restore or discard them.
- Rebasing your own unmerged branch is not rewriting history. Never rebase or amend what is already on `main`.
- When your last merge is in, delete your worktree's `target/` directory to free the disk.

## Decisions

- Record each decision in the change's `design.md`, with rejected alternatives and costs. At archive, promote the ones worth keeping to the spec's `rationale.md` (beside its `spec.md`; read only to research why a decision was made).
- Only a decision that changes what users write, or that would be hard to reverse, gets an entry in [`decision-log.md`](decision-log.md); say so in your report and let the orchestrator add it unless told otherwise.
- `docs/decisions-for-review.md` is frozen: do not add rows.
- Follow-ups worth doing go in `ROADMAP.md` as one line each. Do not log every non-goal.
- If you find the task's premise unsound, or a decision that would be almost impossible to reverse, stop short of it and report it with options and a recommendation.

## Final report

Under 300 words unless the task says otherwise: what you did, commits, test status (with numbers read from the output), decisions (one line each), and what is left or risky. State plainly what you did not verify.
