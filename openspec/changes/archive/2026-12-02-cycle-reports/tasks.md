# Tasks

Each group is one commit or a few, green on its own, and ends with `app_frame_timing` and `cold_start_timing` run with `PRISM_ASSERT_TIMING=1` without the flag (D5's first row).

## 1. Reconciliation and the measurement
- [x] 1.1 Reread `design.md` against `main`; write the MODIFIED deltas the proposal lists; verify `openspec validate cycle-reports --strict`
- [x] 1.2 Measure the registry of live objects in a `--watch` session of the todo app (instructions per frame with and without); record it and D5's decision in `design.md`

## 2. The pass
- [x] 2.1 The side-table analysis of D1 in `prism-runtime/src/object.rs`, replacing the exit report's cycle search; the existing `execution` scenarios pass unchanged
- [x] 2.2 Rust tests for what must look like an outside holder: a frame's value, a slot of the composition, a handler entry, a static, an untraced environment

## 3. Names and lines
- [x] 3.1 Property names beside descriptors in runs with the report on (D4); the code key's switch
- [x] 3.2 The lines of D3, the help's choice of property, each cycle once

## 4. The session
- [x] 4.1 The idle trigger and the on-demand line (D2) in `prism run --watch` and checked runs of apps; no pass without activity

## 5. The study's shapes
- [x] 5.1 A parent link, a callback in a state held by its owner, two models that name each other: session fixtures that print the cycle after the screen closes, and print nothing once broken (cleared-link control fixtures now; `@Weak` negative assertions follow when `weak-references` lands)
- [x] 5.2 D5's table in `design.md`; the guide's page on cycles (`docs/guide/cycles.md`, linked from `docs/guide/prism-for-kotlin-developers.md`)
