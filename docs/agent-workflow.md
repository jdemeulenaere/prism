# Agent Workflow Playbook

Lessons from the autonomous run that took Prism from the borrow checker to Milestone 2 (2026-10-17 to 2026-10-19, about 500 commits, 40 changes). Read this before orchestrating several changes, or before running unattended. [`AGENTS.md`](../AGENTS.md) holds the rules; this document holds how to apply them at scale and the pitfalls already paid for.

---

## 1. The change loop

Each OpenSpec change ran as three separate agents, each starting from the files rather than from the previous agent's context:

1. **Propose** (`/opsx:propose`): proposal, design, tasks and delta specs, committed as "Propose <change>". The proposer studies the code closely enough that `tasks.md` names real files and functions.
2. **Implement** (`/opsx:apply`): one commit per task group ("Implement <change>: <group>"), each passing `cargo test --workspace`, so an interrupted agent loses at most one group.
3. **Review and archive**: a fresh agent hunts for bugs against the delta specs with small `.prism` probes, fixes what it confirms ("Fix <what> in <change>", each with a regression fixture), then archives ("Archive <change>").

**The fresh reviewer is not optional.** It found real defects in nearly every change, including memory-safety bugs (double drops, a use after free through a guard, segfaults from a borrowed temporary converted after being lent), unsound borrow-checker acceptances, wrong memoization in the compose transform and stale cache hits. Implementers' own tests rarely caught these. Brief the reviewer with the change's risk areas and ask for adversarial probes, not a reread of the diff.

**Plain fixes** (AGENTS.md §1) handled every bug where the spec already implied the answer, often found by a reviewer of an unrelated change. Give each its own commit and regression fixture.

## 2. Briefing subagents

Subagents start with no context. Every brief should contain:

- AGENTS.md first, then the relevant `.claude/skills/openspec-*/SKILL.md`. Say explicitly that the orchestrator authorises the step, because the skills tell the agent to stop and ask the user.
- The design principles in AGENTS.md §5, compile speed above all.
- How to record decisions: in the change's `design.md`, with the rejected alternatives and costs. Only a decision that changes what users write, or that is hard to reverse, gets an entry in [`docs/decision-log.md`](decision-log.md) (the per-decision table `decisions-for-review.md` is frozen since 2026-11-14). Escalate only a decision that would be almost impossible to revert.
- Which files other running agents own, so this agent stages explicit paths only (§4).
- A short final report: commits, test status, decisions (one line each), and what is left or risky.

The brief is [`docs/agent-brief.md`](agent-brief.md); start every prompt with "Read docs/agent-brief.md first and follow it." A brief kept in `/tmp` was lost twice.

**The machine comes first (2026-11-17).** At most two agents run at a time, whatever the quota allows: four at once, each building and testing on every core, took the user's machine down. The orchestrator checks `memory_pressure` and `uptime` before starting one, starts none while memory is under 40% free, and gives every agent the brief's limits. A third agent waits.

**Models (the user, 2026-11-15).** The orchestrating session runs on Fable. Start subagents with `model: "opus"` and `effort: "high"` by default; use Fable for a subagent only for deep architecture or design work. Five to seven Fable subagents in parallel exhausted the weekly quota three times in two days, and when Fable runs out the orchestrator stops too. Check the plan's usage before each batch and keep the weekly all-models figure under 90%.

## 3. Proposing ahead without drifting

Proposing two or three changes ahead of implementation kept agents busy, but every packet drifted as earlier changes archived: requirements were renamed or split, scenarios were added, codes were taken. Therefore:

- **Reconcile before applying.** The first task of every apply is to re-read the main specs and the landed code, re-base each MODIFIED block on the current main text (a MODIFIED block must keep every scenario of the main requirement), turn ADDED blocks for requirements that now exist into MODIFIED, check every function the tasks name, and get `openspec validate <change> --strict` clean with no INFO lines. Record the reconciliation in `design.md`.
- When an implementation changes a name a later packet relies on, add a short "Baseline update" note to that packet's `design.md` instead of letting the next agent discover it.
- `openspec validate --strict` rejects requirement texts over 500 characters. Split a requirement that states two rules into two, moving scenarios without renaming them, because fixtures are named after scenarios.
- A later change may correct an earlier one's design (for example, compose-hot-reload D8 corrected compose-transform D22). Route the correction to the earlier packet's implementer if it has not landed yet.

## 4. Several agents in one checkout

Up to three agents worked on `main` at once (a proposer next to an implementer, or two implementers on disjoint crates). What made that safe:

- **Stage explicit paths only.** Never `git add -A` or `git add .`. Commit only your own hunks of a shared file.
- **Edit shared files with small targeted edits.** `docs/decisions-for-review.md`, `ROADMAP.md`, `AGENTS.md`, `Cargo.toml`, `Cargo.lock`. Never rewrite them from an earlier read, and never `git checkout`, `git restore` or `git stash` a file that may hold another agent's uncommitted edits.
- **One implementer in the shared checkout at a time; the others in worktrees** (`isolation: worktree`), each keeping its branch rebased on `main` for the orchestrator to merge (a worktree agent cannot run git in the shared checkout). Two implementers staging their own hunks of the same files left `main` not compiling on 2026-11-15, although the working tree built.
- Run two implementers in parallel only when their crates are disjoint. Building a new crate alongside a front-end change worked; two type-checker changes did not.
- A red `cargo test --workspace` may be another agent's half-finished edit. Test your own crates, wait and retry, and don't "fix" files you don't own.
- A worktree (`isolation: worktree`) gives full isolation, but it costs a full `target/` per worktree and a merge afterwards. On this machine disk space made it a last resort.

## 5. Measurement and timing

- **Measure on an idle machine.** Concurrent `cargo` builds inflated a warm-start measurement from 1.5 ms to 6.3 ms and nearly triggered a needless fix. Rerun before believing a regression.
- Timing tests are ignored benchmarks that assert only under `PRISM_ASSERT_TIMING=1`, take the best of several runs, and assert growth ratios (×4.6 per ×4 for near-linear stages) rather than absolute times. `crates/prism-cli/tests/compile_timing.rs` covers every compiler stage. Add shapes there for any new stage or analysis (openspec/config.yaml).
- **Compile growth: read the instructions first.** `compile_timing.rs` judges every growth on two measures. The instructions each stage's thread ran (the kernel's per-thread counters, macOS) are the compiler's work: a busy machine does not move them, so a growth over its bound in instructions is an algorithmic cost, and fails at any load; the suite can be judged on this shared machine (only the programs of many files, whose counts hold the kernel's file-system work, move under a heavy load: x4.07 to x4.57 per x4 against x4.6 at load averages up to 90). A growth over its bound in time alone fails only when other processes used at most a third of the cores while that shape was measured, and prints `UNDECIDED` otherwise. A growth over in time and not in instructions is the working set (caches, the allocator), not the algorithm: judging it, and any absolute time, still needs an idle machine.
- **Frame times: read the records first.** `crates/prism-cli/tests/app_frame_timing.rs` (`PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test app_frame_timing -- --ignored --nocapture`, four minutes; with `PRISM_FRAME_RUNS=1`, half a minute, enough for the records) prints its targets in three groups, and fails on a missed one:
  - **Records**, the only ones the machine does not move: each session's `frame instructions` within 2 % of the count written in the file (they move by 0.02 % between runs and between a quiet and a loaded machine), and the allocations of its median frame, exact. A miss is a change of the frames' work, never noise: remove what the change added, or write the new count in the file in the commit that explains it (lighter counts too). Run this after any change to generated code, the runtimes or the toolkit: a recomposition made 0.3 ms slower missed no timed target, and missed its record by 20 %.
  - **Processor time** of the back-to-back toggle, typing and resize frames (`frame cpu on performance cores`, gate 3's 1 ms): judged at any load through the spread of ten runs, where "undecided" means that the bound lies between the runs. The figure itself moves by a factor of two with the machine (typing: 0.32 ms quiet, 0.64 ms loaded).
  - **Wall clock** (the paced frames against 8 ms, the counter's frame, the first frame): never missed while other processes use more than a third of the cores, which the benchmark measures and prints; "undecided" there means run it again on a quieter machine, not that it passed.

  In a session's lines, each statistic is the median over the runs with the smallest and largest run. `frames on efficiency cores k of n` says which machine a paced run met: on a quiet one about half to four fifths of the frames, at 1 GHz, where a toggle takes 4.0 ms and typing 4.9 ms at the 99th percentile for the instructions that take 0.2 and 0.3 ms back to back; on a busy one fewer, and faster. `frame` above `frame cpu` means the frames waited for a core.
- Super-linear compile time hid in places no one expected: scoped name lookup, symbol building per closure, the borrow checker's loan flow (cubic with handlers kept to the end of a body), inline structural equality, Cranelift's egraph and register allocation on deep dominator trees, and directory re-reads in the resolver. Generated inputs at 256, 1024 and 4096 found each of them.

## 6. The environment

- **`target/` grows without bound.** `target/debug/deps` reached about 600,000 files and tens of GiB of stale `*.rcgu.o` objects. Besides filling the disk, this made macOS's app check-in list the folder, so a debug test binary took 12–15 s to create its window event loop. Clean stale artifacts regularly (`cargo clean -p <crate>`, or delete `deps` entries older than a few hours), and don't create extra `CARGO_TARGET_DIR`s or scratch Cargo projects. Tests pay for it too: with 190,000 files in `deps`, the first launch of each newly linked test binary took 0.5 to 1.5 s instead of 0.05 s, so the first `cargo test --workspace` after a compiler change took 51 s instead of 31 s. `find target/debug/deps -maxdepth 1 -name '*.o' -mmin +720 -delete` removes the objects older than twelve hours: cargo rebuilds nothing for it, and the binaries built before then only lose the line numbers of their backtraces until they are rebuilt.
- **Test in real windows when it adds coverage, deliberately.** Headless runs (`--headless --events`) cover composition, layout, input semantics and draw lists. Only a real window covers:
  - the launch path (`prism run` → the main-thread window server → winit/AppKit), where a run that returned at once with status 0 was seen and never explained;
  - the window's Inter metrics and HiDPI scaling;
  - rasterized pixels (`--screenshot`);
  - platform focus, occlusion, resize and close events;
  - input-to-present timing.

  `prism run` without `--headless` opens a window on the user's real screen, so if the user is around, say so in one line first. Batch the runs, keep them short, close every window you open, and prefer the opt-in tests (`PRISM_WINDOW_TESTS=1 cargo test -p prism-cli --test window_input`, `--test app_windows`) over ad-hoc launches. Unannounced relaunches, eight in two minutes on 2026-10-19, look to the user like a misbehaving app.
- **Real OS input needs a permission.** The window tests feed input through the window's own event handling, which covers the mapping code but not the OS's event delivery. Posting real mouse and keyboard events (CGEventPost) needs the Accessibility permission for the process running the tests. That is the user's security setting to grant: ask, never work around it.
- **The display may be locked** during unattended runs. The window tests above still run, and checks that need a person and real hardware go to the user under a "Needs the user" item in `ROADMAP.md`.
- **Watch tests spawn `prism run --watch`.** Their helpers must kill and reap the child on drop, or a failed test leaves the program spinning forever.
- **macOS has no `timeout` command.** An agent wrapped its test runs in it, the runs silently never happened, and a commit landed on a false pass. Read the `test result:` lines before trusting a run.
- **Rate limits and crashes** interrupted agents several times. A per-group commit plus resuming the same agent (SendMessage with its id) lost no work. A long silence from a fresh agent was usually a slow start, not a hang: ask for a status line before restarting it.

## 7. Working with the user

- Since 2026-11-14 the owner decides (see [`north-star.md`](north-star.md)). Record major decisions in [`decision-log.md`](decision-log.md), keep the status log of `north-star.md` current, and tell the user at phase boundaries.
- User directions given mid-run (compile speed first; Compose's APIs and module split; no `Modifier.composed`) became design principles (AGENTS.md §5). Save new ones there too, not only in a decisions row.
- Relay a user direction to running agents verbatim, and have them record it as "(user direction <date>)".

## 8. Running the tests, and CI

- **The whole suite** is `cargo test --workspace`: 93 `test result:` lines and about 4,400 tests, in about 25 s on the 14-core machine, or 30 to 40 s right after a change relinked the test binaries (105 s until 2026-11-14, when every fixture ran in one test, one after another).
- **The library is compiled when `prism` is built** (`precompiled-library`). `crates/prism-library-image/build.rs` runs the compiler over `library/prism` during `cargo build` and `prism` embeds the result, so an edit of a library file or of a compiler crate reruns that build script (about half a second in debug, plus a link) and a release rebuild after a compiler-crate edit takes about twice as long, the build script waiting for the compiler crates. A library file that does not compile is a `cargo:warning` naming it, never a failed build; `library_tests.rs`' `the_shipped_library_is_the_library` then fails, as it does for any entry that differs from a fresh compilation. A test that replaces a library module (`Library::with_modules`) compiles that module and the files whose inputs it changes, and takes every other file from the image. A cold start is measured in instructions: `PRISM_CACHE=off PRISM_INSTRUCTION_STATS=1 prism run --timings --headless <entry>` (the line `timing: instructions to main` prints only with `--timings`), or `cold_start_timing.rs` for the bounded figures.
- **Each fixture is a test.** `crates/prism-cli/tests/fixture_tests.rs` has its own `main` (`harness = false`, libtest-mimic) and lists a test per fixture case (`<spec>/<case>`), per app session (`example_app_sessions/<session>`) and per check over the whole corpus (`fixture_names_match_spec_scenarios`, `fixture_codes_match_the_diagnostics_catalog`, ...). A new case directory is a new test, with nothing to register.
  - One case: `cargo test -p prism-cli --test fixture_tests -- --exact execution/<case>`.
  - The cases of a spec, or those a name matches: `cargo test -p prism-cli --test fixture_tests execution/`.
  - Every name: `cargo test -p prism-cli --test fixture_tests -- --list`.
  - Snapshots of the cases you changed only: `PRISM_BLESS=1 cargo test -p prism-cli --test fixture_tests <filter>`.
- **Tests run at the same time, so they share nothing.** A test that sets something process-wide (a sink, a hook, a host configuration) fails once in dozens of runs when another test of its binary touches it: `prism-ui`'s final-frame sink did, in 4 runs of 150. Each executable case and each session runs `prism` on a build cache directory of its own (`PRISM_CACHE`), and no case writes into its directory. A new test that spawns `prism` does the same, and names its temporary directory after itself.
- **A walk over the corpus uses every core.** One thread over every passing fixture took 12 s per test in `record_tests.rs`; shared out between threads (`sum_over_passing_entries`) it takes 3 s.
- **Wait for output, not for time.** A test of a child process waits, under a deadline generous for a loaded machine, for the line that says the child got there (`WatchedProgram::start_running`, `wait_for`, `wait_for_exit` in `run_cli_tests.rs`). A fixed sleep wastes time on an idle machine and fails on a loaded one. The sleeps that remain wait for nothing to happen, or cover a race in the product that `ROADMAP.md` lists.
- **CI** is `.github/workflows/ci.yml`. On every push and pull request a macOS job runs `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` and `bash .github/scripts/check-examples.sh`, the examples checks of `openspec/config.yaml`; run the script the same way before committing a change to `examples/` or to what they use. A Linux job builds and tests `prism` without its `window` feature (`cargo test --workspace --exclude prism-desktop --no-default-features`); it does not fail the workflow until it has been seen green. `.github/workflows/nightly.yml` runs `compile_timing`, `app_frame_timing` and `runtime_timing` on a release build with `PRISM_ASSERT_TIMING=1`. Both files pin the Rust toolchain (`RUST_TOOLCHAIN`): change it there when the local toolchain changes.
