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
- **A gate is a ceiling, not a budget.** "It still meets the gate" is never a reason to accept a cost (the user, 2026-11-16): judge a change by what it adds to the instruction and allocation records and to the timing suite, and say so in your report.
- **Installing** a tool or a target the task needs is allowed when it is reasonable (the user, 2026-11-16): say what you installed and why. Never push; never accept a licence or change system settings: report that it is needed instead.
- **Toolkit code is ported from Compose's own sources**, with their tests (`/Users/jdemeulenaere/Development/androidx-main/frameworks/support/compose`; D-022): read the Compose file before writing its Prism counterpart, keep its structure, names and algorithms, port its tests as close as possible to their current AndroidX implementation, and state each deviation with its reason. Port Compose toolkit libraries one by one in dependency order, starting with leaf libraries that have no dependencies on other Compose libraries (user, 2026-11-28).
- **Compile time is tested like behaviour.** If you touched a compiler crate, run `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` before your final report and name every shape over a bound: growth is judged in instructions, which a busy machine does not move, so "the machine was loaded" is no reason to skip it. On 2026-11-16 a merged and reviewed change had made a stage quadratic, and nobody had run it. Its `constructs_compile_at_their_recorded_cost` holds what one loop, small function, class, composable or lambda costs to compile within 2 % of its record, heavier or lighter: lower a record in the commit that makes a construct lighter, and never raise one to pass.
- **Open misses on `main`** (the orchestrator keeps this list; 2026-11-29). These fail under `PRISM_ASSERT_TIMING=1` today, with measured causes in `docs/north-star.md`, and are not yours unless your task names them: the todo app's cold start, 207.4 M instructions to `main` (bound 207 M, `cold_start_timing`); the todo resize frame's instructions, +9.03 % over the record of 17,814,261 (`app_frame_timing`). In `count_timing`, the count optimizer's 5 documented misses: `add` 130.0 for 125, `xs[i]` 55.0 for 48, a map's `get` 441.2 for 400 (755.1 for 705 with `String` keys), two-level construction 72.0 for 55. In `compile_timing`, the count stage's share of `lower` is > 3.0 % on only 5 of 125 shapes (up to 4.68 % on `string-shares-4096`; 0 `count` misses in time or instructions). Report any other miss, and any of these that your change moved, with the figure. A bound or a record is never edited to pass.
- **Commits:** directly on `main`. Subjects: "Propose <change>", "Implement <change>: <group>", "Fix <what> in <change>", "Archive <change>", or a plain descriptive subject. Wrapped prose body. Trailer: `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>` (your own model name if different). Never push, never rewrite history, leave nothing of yours uncommitted. If a `git add` fails, make a new commit; do not amend.
- **Every commit must build from its own snapshot.** When another agent has uncommitted edits in the tree, the working tree building proves nothing about what you commit: after staging, write the index out with `git checkout-index --all --prefix=<scratch>/export/` (it touches nothing in the working tree) and run `cargo test --workspace` there before `git commit`. On 2026-11-15 two implementers staging their own hunks of one file left `main` not compiling.
- **Shared checkout:** other agents may work on `main` at the same time. Stage explicit paths only (never `git add -A` or `.`). Edit shared files (`AGENTS.md`, `ROADMAP.md`, `docs/*.md`, `openspec/config.yaml`, `Cargo.toml`, `Cargo.lock`) with small targeted edits; never checkout, restore or stash files that may hold someone else's work. A red test in a crate you did not touch may be another agent's half-finished edit: retry before "fixing" it.
- **Scratch files:** use a directory of your own named after your task (for example `/private/tmp/claude-501/<task-name>-<random suffix>/`), never a shared name such as `export`: on 2026-11-15 two agents' exports overwrote each other in one directory.
- **Disk and machine:** build only in the repository's `target/`; no extra worktrees or target directories. Delete stale files in `target/debug/deps` if disk gets tight. Measure timings only on an idle machine (check `top -l 1 -o cpu | head -15`); another project of the user's may load the CPU, so rerun before believing a regression.
- **This machine is the user's, and on 2026-11-16 this work crashed it.** Four agents were building and testing on all fourteen cores at once, and one test run's fourteen `prism` children each grew past 1.4 GB on a bug in unfinished code: 24 GB of memory and the swap were gone, and the machine had to be restarted. The rules since, none of which you may relax:
  - **Limits stay on.** `.cargo/config.toml` builds with at most six `rustc` processes and runs at most four tests at a time; every `prism` process stops itself above 1,024 MB (`PRISM_MEMORY_LIMIT_MB`). Never pass `-j`, `--test-threads` or the variable to raise them, and never set the limit to `0`. A test or a benchmark that truly needs more memory says so in your report instead of running.
  - **One heavy command at a time**: one `cargo` build or test, or one benchmark, or one generator run. No second one in the background beside it. Start long runs with `nice -n 10`.
  - **Look before a long run** (`memory_pressure | tail -1`, `uptime`): if less than 40% of memory is free or the load average is above 12, wait; if your own run is the cause, stop it.
  - **A program you just changed can run away.** After editing the runtimes, the toolkit, the allocator or the library's collections, run one case first, not the whole corpus; run the suite only when a single program behaves.
  - **Nothing of yours outlives you**: every process you start is stopped before your final report (a Miri run was once left for seventeen hours). Give long tools a time budget when you start them.
- **Processes:** other agents run builds, tests and benchmarks on this machine from their own worktrees. Stop only processes you started, by their process id; never `pkill -f` or `killall` by name (on 2026-11-16 a `pkill -f compile_timing` ended another agent's measurement).
- **Never run a UI program without `--headless` in a script or a sweep.** A fixture or example that calls `runApp` opens a real window on the user's screen unless `prism run` is given `--headless` (the test harness passes it; your own loops over `crates/prism-cli/tests/fixtures/` or `examples/` must too). On 2026-11-16 a probe that swept the corpus without it opened about forty windows, one of which stayed up for four minutes.
- **Windows:** use headless runs and the opt-in window tests (`PRISM_WINDOW_TESTS=1`). Short deliberate window runs are fine; close every window you open.

## Working in a worktree

When the orchestrator starts you in your own git worktree (your prompt says so), you work only there. The harness does not let a worktree agent run git in the shared checkout, and you must not work around that: the orchestrator merges.

- Commit on the worktree's branch and build in the worktree's own `target/`. Build only what you need (the debug tests, and a release binary when you measure).
- After each task group that is green, `git rebase main` in the worktree (resolve conflicts, rerun `cargo test --workspace`), so that your branch is always a fast-forward of `main`. Rebasing your own unmerged branch is not rewriting history.
- Tell the orchestrator when a group is ready to merge if others are waiting on it; otherwise say in your final report which commit is the tested head of the branch.
- When you are done, delete your worktree's `target/` directory to free the disk.

## Decisions

- Record each decision in the change's `design.md`, with rejected alternatives and costs. At archive, promote the ones worth keeping to the spec's `rationale.md` (beside its `spec.md`; read only to research why a decision was made).
- Only a decision that changes what users write, or that would be hard to reverse, gets an entry in [`decision-log.md`](decision-log.md); say so in your report and let the orchestrator add it unless told otherwise.
- `docs/decisions-for-review.md` is frozen: do not add rows.
- Follow-ups worth doing go in `ROADMAP.md` as one line each. Do not log every non-goal.
- If you find the task's premise unsound, or a decision that would be almost impossible to reverse, stop short of it and report it with options and a recommendation.

## Final report

Under 300 words unless the task says otherwise: what you did, commits, test status (with numbers read from the output), decisions (one line each), and what is left or risky. State plainly what you did not verify.
