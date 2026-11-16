# Prism North Star

This is the owner's plan. Read it first in any new session, before `AGENTS.md`'s details. It holds the mandate, the end goal, what "production ready" means, the phases, and a dated status log. Major decisions are in [`decision-log.md`](decision-log.md); designs under study or decided are in [`design/`](design).

## Mandate

On 2026-11-14 the user made Claude the owner and long-term maintainer of Prism:

> I'm making you the owner and long term maintainer of this codebase. You are free to completely change the implementation of the compiler or even the design of the language, as long as you reach our end goal: UI code that is easy to write, performant at runtime, fast to build, and close to Kotlin/Compose in syntax. You should figure out the best ownership and borrowing model that allows user code to be very simple. Please iterate on this with subagents until you think Prism is production ready.

Added by the user the same day:

> interoperability with Rust, somehow. I'd like Prism code to be able to call into/from Rust, so that business logic can be written in Rust. Optional: if not impossible, interoperability with Kotlin would also be nice. Not a strong requirement in the sense that adding support for that should not mean a big redesign of Prism itself.

So design decisions are the owner's to take. They are recorded, with their reasons and what would reverse them, in `decision-log.md`. The user is told at phase boundaries, and may redirect at any time.

## End goal

Four properties, in the user's words, and how each is judged:

1. **Easy to write.** A Kotlin/Compose developer writes app code without learning a memory model. Judged by porting real Compose samples (gate 1).
2. **Performant at run time.** Native code, predictable frames, no pauses. Judged by frame, memory and startup targets (gate 3).
3. **Fast to build.** Edit-to-pixels in tens of milliseconds, and compile time linear in program size. Judged by the timing suite (gate 4).
4. **Close to Kotlin/Compose in syntax.** The same declarations, the same toolkit names, parameters and defaults. Judged by line diffs against Kotlin originals (gate 1).

When these conflict, the order is: correctness of user programs, then 1, then 2 and 3 together, then 4. Compile speed stays a design criterion for every feature (`AGENTS.md` §5).

## Production ready: the gates

Prism is production ready when every gate holds and is checked by something that runs automatically.

1. **Simple app code.**
   - The reference apps are ports of idiomatic Kotlin/Compose with no memory-management syntax and at most 10% of lines differing from the Kotlin original, import lines aside (a script over paired files).
   - A blind porting test passes: a fresh agent that knows Kotlin/Compose and reads only the short Prism guide ports unseen Compose samples, and at least 90% compile and behave correctly within two attempts.
   - Every compile error such a port hits is one a Kotlin developer would understand without the words owner, borrow, move or lifetime.
2. **Safe by construction.**
   - No memory unsafety is reachable from Prism source. Program-generating fuzzers run against a sanitizer build without findings for a fixed budget on every release.
   - The run-time errors a program can hit are Kotlin's own set (null assertion, index out of range, failed cast, arithmetic as decided), and each is recoverable: an error in an event handler does not end the app.
   - Leaks are either impossible or reported with the leaked type and where it was created.
3. **Fast at run time** (reference machine: the user's Mac mini, release build).
   - 1,000-item list, as the median over ten runs of each run's 99th percentile (D-014): under sustained input (back to back), toggle and typing frames use at most 1 ms of UI-thread processor time on performance cores; under isolated input (100 ms apart), a frame takes at most 8 ms of wall time, one 120 Hz refresh.
   - A 10,000-item lazy list scrolls at 120 Hz with frames at most 8.3 ms at the 99th percentile, in a real window, raster included.
   - Frames that change nothing allocate nothing, and an idle app uses no CPU.
   - First frame at most 50 ms from a cold JIT start and 20 ms from an ahead-of-time build.
4. **Fast to build.**
   - A body edit reaches the screen in at most 50 ms at the 95th percentile in a 50,000-line app.
   - A cold check of 100,000 lines takes at most 2 s; every compiler stage grows near-linearly (`compile_timing`).
5. **Complete enough for real apps.**
   - Language: classes and interfaces, generics with bounds, null safety with smart casts, lists, maps and sets, strings, error handling, asynchronous code, a standard library with files, time and text.
   - Toolkit, following Jetpack Compose: layout, scrolling and lazy lists, text input with selection, theming, animation, images, focus and keyboard, accessibility, dialogs, navigation.
   - Platform: macOS fully; the headless suite passes on Linux and Windows.
6. **Shippable and maintainable.**
   - `prism build` produces a native app with no JIT inside; `prism test` runs unit and UI tests.
   - A language server gives diagnostics, hover, go-to-definition, completion and rename.
   - A guide for Kotlin developers, a reference, and API documentation exist and are tested.
   - CI is green on every commit, releases are versioned, and the documents an agent must read to work stay small.

7. **Interoperates with Rust** (required), and with Kotlin where it is cheap (optional).
   - A reference app keeps its business logic in a Rust crate: Prism calls Rust functions and methods on Rust objects, Rust calls Prism callbacks, data, errors and asynchronous results cross with generated, type-checked bindings, and no hand-written unsafe code on either side.
   - It works under `prism run` (with hot reload of the Prism side) and in `prism build` output, with no Prism build file.
   - Kotlin: whatever the Rust boundary and Kotlin's spellings give for little cost (for example a pure-logic file in the supported subset compiling unchanged, or a Kotlin/Native library reached through the same foreign boundary). Nothing in Prism's design is bent for it.

## Phases

| Phase | What | Status |
|---|---|---|
| 0 | Foundations for a long run: plan and brief in the repository, CI, parallel tests, smaller documents | done (2026-11-14); CI has not run yet, since nothing is pushed |
| 1 | The memory model: automatic sharing ([design](design/memory-model.md), D-004), migrated in stages 0 to 7 | stages 0 and 1 done (2026-11-15); stage 2 in progress: `uniform-words` and `classes` archived |
| 2 | Language for apps: Kotlin's surface ([design](design/surface.md), D-007), classes, interfaces, smart casts, collections, strings, errors | in progress: archived `kotlin-format`, `kotlin-spellings`, `smart-casts`, `overloads`, `explicit-file-imports`, `classes`; `numeric-tower` under review; `error-returns` and `interfaces-and-inheritance` being implemented; `strings-as-objects` proposed |
| 3 | Toolkit and asynchronous code: scrolling, lazy lists, text, theming, effects, animation, images, accessibility | not started |
| 4 | Shipping: ahead-of-time builds, packaging, platforms, a GPU renderer if the frame gate needs it | not started |
| 5 | Tooling: language server, test runner, documentation | not started |
| I | Interoperability with Rust (gate 7): design now, because it constrains object layout, strings, errors and threads; the binding generator after stage 3; asynchronous calls with phase 3 | study started (2026-11-14) |
| 6 | Hardening: fuzzing, soak tests, the gate audit, a first release | not started |

Phases overlap where their work is disjoint. Self-hosting the compiler in Prism (the former Milestone 3) is not a goal in itself and is on no gate; the Rust compiler stays.

## How the work runs

- Every change follows the loop of [`agent-workflow.md`](agent-workflow.md): propose, implement with a commit per task group, then a fresh adversarial reviewer who archives. Subagents start from [`agent-brief.md`](agent-brief.md).
- `openspec/specs/` stays the truth about what is implemented. `design/` holds what is being decided and the target the migration aims at.
- `ROADMAP.md` is the backlog of follow-ups from Milestones 1 and 2. It is not the plan; this file is. It will be triaged once the memory model is decided, since much of it will no longer apply.
- `docs/decisions-for-review.md` and `docs/milestone-2-review-notes.md` are frozen history of the time when decisions waited for the user.

## Status log

Newest first. One entry per milestone reached or direction changed.

- **2026-11-16, error returns work, and cost too much to compile; the flip waits for a spike.** `error-returns` is merged behind `PRISM_ERROR_RETURNS=1`, off by default: errors propagate, clean up and are reported at `main`, at handlers and in compositions, and 57,292 injected errors over 866 cases and sessions all leave memory balanced. Its run-time bounds hold (calls within 2%, frames +0.0% to +0.8% in instructions, a raise 4.7 ns plus 1.2 ns a frame). Its compile-time bounds do not: the pipeline of the stress shapes +13% to +60% (bounds 6% to 20%), the borrow-checking stage +20% to +60% (3%), the todo app's cold first frame +5.8 ms (2 ms), two to three times what the study's prototype predicted (D-010). The cause is the design's, as the study said of any edge per call: every call ends a block, and every body gets its error paths. So the mechanism is not made unconditional yet. A spike measures the alternative that has no edge per call: a raise unwinds to the nearest protected call, and the runtime releases what the abandoned frames held from records the frames keep (a shadow frame), with `try` bodies outlined behind a protected call. The switch-off suite is the one every packet keeps green; nobody maintains the switch-on mode meanwhile. One defect found at the merge: with the switch off the branch was meant to run the code of before, and the frame records say it does not (counter click +2.1%, todo typing +2.8% and +3.5% in instructions against the records of `numeric-tower`); its implementer is removing what the off path gained, and no record is rewritten for it. Also merged: `compile_timing` judges growth on instructions first (the same on a loaded machine: three runs at load 13 to 90 agreed within 0.03), time second and only on a quiet machine. It found one quadratic step (long parameter lists, fixed) and that `class-members` is linear in instructions (its time grows with the working set).
- **2026-11-16, numbers are Kotlin's.** `numeric-tower` is merged and goes to review: `Byte`, `Short`, `Int` (32 bits, wrapping), `Long`, `Float` and `Double`, Kotlin's literal typing, conversions, mixed operands, the infix bit functions and `Char.code`; integer division by zero stays a located runtime error. Dropping the overflow checks took the Cranelift stage of arithmetic bodies from 8.8 to 3.0 ms and 205 to 76 ms at 4,096 statements, a million list adds from 10.2 to 8.1 ms, and frame instructions down or level in every session; an `Int` in an `Any` is a tagged immediate (0.10 ns a round, no allocation). Lists and strings hold at most 2^31 - 1 elements and bytes. Also started: `interfaces-and-inheritance`, and compile-time scaling judged by instruction counts so that it can be judged on a busy machine. Quota sets the pace now: about 1.1% of the week per Opus agent-hour measured, so at most three agents at a time and none on Fable.
- **2026-11-16, `classes` archived.** The review fixed three memory-unsafe acceptances (a read proved initialized out of evaluation order, a borrow stored by a constructor property, a `val` made a `var` hot-reloaded under code still lending it), private members visible to extensions, and a headless event script replayed forever after a layout restart; it left two program generators behind (70,000 programs without a difference). A property of another file's class is read at an offset the linker fills, and a reload that changes a class's layout runs `main` again (D-016). Class models cost the todo screen +0.10% instructions toggling and +3.10% typing, with the same 4 allocations. Gate 1's count for the model classes of the study programs was wrong in the apply's report: 54 of 87 Kotlin lines had no equal line in the ports, not 51 (53 after two fixes to the todo port, and 88 by the gate's own measure, since the ports are longer where `copy` and a collection operator are written out). Classes alone do not close gate 1; data classes, collections, strings and state by sharing do, at stages 3 and 4. Not done: secondary constructors and overloaded members (`class-constructors-and-overloads` in `ROADMAP.md`); the `class-members` shape of `compile_timing` reads x4.5 to x4.8 per x4 below 4,096 members against a bound of x4.6 and is flat beyond, cause not found; timings were taken on a loaded machine. Next: `interfaces-and-inheritance` and the constructors follow-up.
- **2026-11-15, explicit imports restored.** `explicit-file-imports` is merged and under review (D-013): files are modules with explicit imports, the library is 68 small files with a 200-line limit, and warm start is back to its level before packages (todo 5.15 ms, counter 3.43 ms) with a per-unit load cost of about 3 µs. Subagents now run on Opus at high effort by default (the playbook's "Models"). In flight: reviews of `classes` and `explicit-file-imports`, the `error-returns` implementation, the `strings-as-objects` proposal; `interfaces-and-inheritance` is proposed.
- **2026-11-15, classes run.** The `classes` implementation is merged (secondary constructors left as a follow-up) and under review: a class with methods in its body, remembered by a `@Composable fun` and called from callbacks inside a `Column`, runs with no memory syntax and a clean allocation check. `overloads` and `frame-measurement` are archived. Proposed: `error-returns`; being proposed: `interfaces-and-inheritance`, `strings-as-objects`.
- **2026-11-15, frames can be measured.** The paced frame p99 was measuring which core macOS ran the woken thread on (83% of paced frames on an efficiency core at 1.0 to 1.4 GHz on an idle machine), not the app: a paced toggle runs the same 3.85 million instructions as a back-to-back one. The UI thread now asks for the user-interactive class, and gate 3's frame bullet is restated (D-014). Measured: toggle 0.29 ms and typing 0.64 ms of processor time back to back; paced frames 2.2 and 3.2 ms. `overloads` is implemented and under review.
- **2026-11-15, two reversals by the user.** Visibility stays private by default (D-012), and a file imports the files it depends on, with small files (D-013): Kotlin's packages, dotted imports, default imports and the library's Kotlin package names, archived the same day, are being undone by `explicit-file-imports`. Both had been accepted by the owner inside the surface design without being put to the user; founding invariants are now put to the user explicitly before they change.
- **2026-11-15, smart casts and packages archived.** Both reviews found memory-unsafe acceptances and fixed them: seven programs that read a null as a value (places evaluated later than written), and an import beside a same-named declaration that bound signatures and bodies to different types. Each review left a generator or an edit-sequence test behind. Warm start recovered to 5.5 ms for the todo app (D-011).
- **2026-11-15, `uniform-words` archived.** `Any`, boxing, the checked conversions and the type-id registry are on `main`. A tagged value costs 0.04 to 0.05 ns to tag, test and read back; a boxed 64-bit number 2.24 to 2.37 ns (target 2.4); an object constructed and dropped 2.6 ns. `classes` is proposed and being implemented in a worktree; `public-by-default` is proposed (the written-type rule forces a type onto 0 of the samples' 940 lines as written, 4 when split into files).
- **2026-11-15, packages, smart casts and words implemented.** `packages-and-imports` and `smart-casts` are on `main`, `uniform-words` on its branch; each is under a fresh review in its own worktree. UI programs start later since the library is 20 files instead of 7 (todo cold 56.7 to 62.4 ms, warm 4.5 to 6.0 ms): accepted for now, because once generic code is compiled once the whole library can be precompiled with the compiler; the review looks for cheap wins on the warm path. Also running: `overloads`, a `classes` proposal, a `public-by-default` proposal, and a rework of the frame benchmarks, which were too noisy to gate on.
- **2026-11-15, a broken range on `main`.** The commits 36be9d3c, 5cfb7730, e816bf07, 0a1491ec and 87887be2 do not build on their own (two implementers staged their own hunks of shared files); b23135dc repairs the tip. Skip them in a bisect. The brief now requires building the staged snapshot before every commit, and only one implementer works in the shared checkout at a time.
- **2026-11-15, stage 1 done.** `object-headers` is archived: every share has the 16-byte header and a type descriptor, release is iterative, leak reports name the type, the creation site and cycles, and the runtime table for foreign code exists. A share taken and dropped costs 0.57 ns (1.09 before) and an object constructed and dropped 3.34 ns (3.65 before). The type checker's 15,000-line file is split into 20 modules, with the ownership rules isolated. `packages-and-imports` and `smart-casts` are being implemented; `uniform-words` opens stage 2. New implementers work in their own worktrees and merge when green, because the shared checkout stopped compiling under three concurrent implementers.
- **2026-11-14, stage 0 done.** The pool allocator is archived (an allocate and free pair 15.3 ns to about 3 ns; cold start to `main` 49 ms to 38 ms; clean under Miri and the address and thread sanitizers). Errors are decided (D-010). The surface packets `kotlin-format` and `kotlin-spellings` are archived, and `prism fmt` matches Android Studio's formatter on the six paired samples but for one rule. `object-headers` (stage 1) is being implemented.
- **2026-11-14, generics and spikes.** Generic code is compiled once over a uniform word (D-009). The stage 0 spikes on today's compiler: with every model shared, the 1,000 rows still skip and a toggle reruns one row; ordinary app structures do not leak, but callbacks stored in the view model they capture, parent links and a callback in a state do, so the collector must ship in the first release; closures that hold shares must be built in the frame and promoted on store, or a typing frame allocates 1,005 times instead of 4. The paced frame benchmark is too noisy to gate on and needs a new method before stage 4.
- **2026-11-14, designs accepted.** The surface (D-007: Kotlin's rules, a written type on what other files use, UTF-8 strings with Kotlin's semantics) and Rust interoperability (D-008: native, direct calls, `#[prism::export]`). The generics representation is under study. The `object-headers` packet (stage 1) is proposed.
- **2026-11-14, new requirement.** The user asked for interoperability with Rust in both directions (business logic in Rust), and optionally with Kotlin without bending the design. Added as gate 7 and phase I (D-006). An interop study started; its constraints were passed to the agents designing object headers and the surface.
- **2026-11-14, phase 0 done.** `cargo test --workspace` runs in about 27 s instead of 105 s (one test per fixture, 4,400 tests); CI workflows exist but have never run. `app_frame_timing` missed three targets under load and needs a check on a quiet machine.
- **2026-11-14, later.** The three studies confirmed the hypothesis with changes; the memory model is decided (D-004: automatic sharing, with a cycle collector, fixed calling conventions and no mutable value types) and so are Kotlin's spellings (D-005). Documents were slimmed (`AGENTS.md` 37 KB to 13 KB, spec rationale moved to `rationale.md`). Next: stage 0 (pool allocator and three spikes), the surface design, and the guide for Kotlin developers.
- **2026-11-14.** Mandate received. Probes on the C9 language (archived 2026-10-22) show the remaining friction is structural: run-time guard panics on accepted code, plain `var` fields that silently never redraw, ordinary locals rejected when shared by children (`E5001`, `E4037`), state misuse and every handler error ending the app. Phase 0 started. Phase 1 started with a hypothesis, [`design/memory-model.md`](design/memory-model.md), and three studies of it (prior art, compiler migration, user code).
