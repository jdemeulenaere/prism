# Proposal: count-optimizer

## Why

Classes, strings, words, arrays and Kotlin's collections are counted objects today, with naive counts: every argument read from a place is shared by the caller and released by the callee, every parameter that holds a reference is recorded in the callee's shadow frame, and every temporary share is released where its statement ends. The costs are measured: an `ArrayList.add` runs 184 instructions of which about 68 are what this packet removes, `xs[i]` 28 of 71, a class value passed down five calls 140 instructions where a borrow costs none, a call in the generic form 41 instructions over its typed twin (missed target 0.9 ns), a two-level construction 114 (missed 2.5 ns). This is stage 5 of the memory-model migration ([`memory-model.md`](../../../docs/design/memory-model.md), "What the compiler does"; [migration study](../../../docs/design/studies/migration.md), "Counts in the MIR"): ownership and borrowing stay inside the compiler as the analysis that removes counting, by fixed conventions and local, linear rules, each checked against naive insertion by differential runs. It comes now because every later packet (shared function values, the collection switch's frames, data classes, the toolkit's model objects) is measured against these counts.

## What Changes

- **A count pass over composed MIR** (a new phase, *counted*), run on every body the backend lowers, instances included, after the borrow checker and the compose transform. It owns every retain and release of counted references (shares of objects and class values, strings, arrays, words, and their nullables); drop elaboration keeps the old model's single-owner values (structs, the built-in list, function values, boxes) until stage 7. `prism dump-mir --counted` prints it (design D1, D2).
- **BREAKING (generated code, not source), the convention flag day**: a counted parameter of a Prism function, member, extension, accessor, operator, closure, composable, override or thunk, and every receiver, is **lent**: the caller guarantees the object for the call, the callee neither releases nor records it and retains only to keep it. Results stay owned; the value parameters of constructors and class initializers are owned, as they are stored. Nothing is inferred across functions, so no ABI hash covers a body; a convention is part of the compiler's identity, which every cache key and the precompiled library already carry (D3, D4).
- **Naive insertion under the new convention is the reference**: with every removal off, the caller retains each counted argument for its call and releases it after; this mode is ABI-identical to the optimized one, so the two can be compared body by body (D4, D9).
- **The rule for what a caller must retain anyway**: an argument may be lent without a count only when read from a *stable place*: a lent parameter, `this`, an owned capture, or a local that no closure or `&mut` can reach and that nothing writes before the call, followed only by `val` properties, `val` fields and payloads. An argument read from a `var` property, an element, a captured cell, through a reference, or from a local written before the call, is retained for the call. Proved without alias analysis (D5).
- **Four local, linear removals**, each a precise rule over one run of blocks: lent arguments and lent locals from stable places; fusion of a share with its release when no code can run between them (a `var` property or an element read and used at once), with known immediates owning nothing; last-use moves within a run (a local's last use that stores, returns or passes it to an owned parameter takes its count) (D6).
- **Records follow counts**: a lent value has no record; a frame links only when an owned value crosses a raise site, which the existing rule already says. After the pass `ArrayList.add`, a member call and a generic-form call link no frame (D7).
- **A plain fix first**: reading a `var` property of class type takes a run-time access of the old field guard around its share, about 150 of the 190 instructions of `h.child.id`; a read that shares out needs none, as a string's does (D8).
- **The differential check**: `PRISM_COUNTS=naive|all|<rules>`, the mode in the build cache's key, a bisection over removal decisions that names the rule, the body and the statement that changes a program's behaviour, a checker of counted MIR run over every fixture, the corpus in both modes with injection in the nightly workflow, and a generator of aliasing hazards (D9).
- **Bounds in instructions** for the collection, class, dispatch, generic and data rows, and the missed targets of earlier packets this closes and those it does not (D11).
- Specs: when a local's reference is released (scope end, or a last use that hands it on); parameters lent; records only for owned values; the counted phase and its dump; the differential modes; the benchmark rows.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `ownership`: a parameter and `this` are lent by the caller; a binding's reference ends at its scope's end or at a last use that hands it on.
- `mir`: the counted phase, its vocabulary (lent locals, uncounted copies), the pass's removals, `prism dump-mir --counted`.
- `code-generation`: lent parameters are not released or recorded; which owned arguments are recorded; counted MIR's lowering.
- `execution`: when objects are released; the counting modes and the bisection; the count benchmark's rows and bounds.
- `classes`: reading a `var` property of class type holds no access.

## Impact

- `crates/prism-mir`: `src/counts.rs` (new: the pass), `src/mir.rs` (phase `Counted`, a body's lent locals), `src/validate.rs`, `src/dump.rs`; `src/build/access.rs` (D8).
- `crates/prism-codegen`: `lower.rs` (`plan_shadow`, operands of lent locals, the call's lent arguments), `unit.rs` and `instances.rs` (the pass before lowering), `adapters.rs`, the thunks of `generic-classes`, `data_classes.rs`; `crates/prism-runtime` (`data_class.rs`'s owned entries, `function_value.rs` `call_with_string`), `crates/prism-ui` (`runtime.rs`, `input.rs`); `crates/prism-pipeline` and `crates/prism-cli` (`cache.rs` key, `--counted` dump, `PRISM_COUNTS`).
- `library/prism/collections/array_list.prism` (`add` reads `storage` twice).
- Tests: `crates/prism-cli/tests/count_programs.rs` (new generator), `fixture_tests.rs` (both modes, bisection, the counted-MIR checker), `count_timing.rs` (new) or rows in the existing benchmarks, `compile_timing.rs` shapes `counted-calls`, `last-use-moves`, `fused-reads`; CLIF and MIR snapshots of records re-blessed; `app_frame_timing.rs` records re-recorded with reasons.
- No source program changes meaning; destruction order changes only where a last use hands a reference on, which only library hooks and old-model drop hooks can observe.
- Decision-log candidate for the orchestrator: the fixed lent convention and its flag day (D3), and naive insertion under the new convention as the reference (D4).
