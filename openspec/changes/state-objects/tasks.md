# Tasks

Each group is one commit or a few, green on its own (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` read from its `test result:` lines), rebased on `main`. A group that changes generated code or the library ends with `cold_start_timing` and `app_frame_timing` under `PRISM_ASSERT_TIMING=1`; a record that moves is named in `design.md` with its cause, and no record or bound is edited to pass.

## 1. Baseline and packet

- [x] 1.1 Measure on `main` before any change: the example apps' instances, `cold_start_timing`, `app_frame_timing`, the instructions of a state read and a state write (`design.md`, Context)
- [x] 1.2 Probe the language on `main`: generic interfaces over a class, `remember`, a kept lambda, a policy object, `E4048` for a struct and a function type
- [x] 1.3 This packet; `openspec validate state-objects --strict`

## 2. The plain fix: interface-typed parameters are kept (D9)

- [x] 2.1 `prism-compose-transform/src/stability.rs`: a word is keepable and kept by a share; `prism-codegen/src/lower.rs`: a kept word is read back with the word retain
- [x] 2.2 A fixture from real source under `compose` ("Parameters That Can Be Kept"): composables taking an interface, a generic interface, `Any?` and a `List<Int>` are `skippable`, skip for the same object and run for another, under the allocation check; the scenario added to the main spec in the same commit
- [x] 2.3 What it moved: no dump; one `stdout.snap` (`vararg-parameters/elements-and-later-parameters--composable`: a composable with a vararg, a `List<String>`, now skips for equal elements), read and explained in the case

## 3. The state library (D1 to D5)

Groups 3 and 4 were started on the local branch `state-objects-wip` and finished by the second implementer (`design.md`, "The second implementer"); 3.0 is the plain fixes `Fingerprint remembered slots and slot contracts by their written types` and `Fingerprint closures' contracts by their written types`.

- [x] 3.0 A reload sees a changed type argument of a remembered value (Open Question 4), with `compose/changing-a-remembered-type-resets-that-state-only` and `hot-reload/a-changed-state-type-keeps-old-handles-with-old-code` unchanged

- [x] 3.1 `state.prism`, `snapshot_mutation_policy.prism`, `snapshot_state_list.prism`, `state_list_iterator.prism`; the two new files in `prism-library`'s table
- [x] 3.2 One program first (the counter, then the todo app, headless, under the allocation check), then the examples' sessions; the todo model imports `count` and `index_of_first`
- [x] 3.3 Compose's tests ported as fixtures under `compose` (the third implementer): 26 cases of `SnapshotStateListTests.kt` and 7 of `SnapshotTests.kt`, each named after its test (`compose-s-state-list-tests--<test>`, `compose-s-state-tests--<test>`), each expected line what the Kotlin test asserts; what they found is fixed (the state list's `set` of an equal element and its `toString` as Compose's, `ArrayList`'s iterator raising `IllegalStateException`); what is skipped and why in `design.md`, "The third implementer"
- [x] 3.4 `examples/`: models hold states as properties; `&` dropped where a state or a state list is a parameter; `example-apps` scenarios follow

## 4. Fixtures, inline sources and dumps (D8)

- [x] 4.1 Count what converts, by kind and directory, in `design.md`: `&State`/`&MutableState`/`&SnapshotStateList` parameters, ownership errors about a state that become accepted, struct values, function-typed values, `update` (the reviewer: answered by the tables of `design.md`'s "Status" and "The second implementer")
- [x] 4.2 Convert `compose`, `standard-library`, `example-apps`, `ui`; then `references`, `ownership`, `execution`, `hot-reload` and the rest; no case directory deleted
- [x] 4.3 The inline sources of the Rust tests (`prism-cli/tests/*.rs`, `prism-compose-transform`, `prism-borrowck`, `prism-typechecker`, `prism-parser`)
- [x] 4.4 Dumps blessed per spec and read; the kinds of difference written in `design.md`

## 4b. The owner's decisions on the open questions (the second implementer)

- [x] 4b.1 Open Question 4: a reload sees a changed type argument (task 3.0; two plain-fix commits before the library)
- [x] 4b.2 Open Question 2: a kept word is compared by identity, a string and a box of a number by value; a closure's captured word too (its own commit before the library)
- [x] 4b.3 Open Question 1: members track their caller (D10), the four location cases back to the program's write
- [x] 4b.4 Open Question 3: `mutableStateOf` stays two overloads (D3, unchanged)
- [x] 4b.5 Open Question 5: the loop over a state list walks its `ArrayList` (D11): built by the third implementer, with the owner's decision on its `hasNext()` read against Compose's source (Open Question 6)
- [x] 4b.6 Task 3.3: Compose's tests ported (the third implementer)

## 5. Measurements and documents

- [x] 5.1 `--explain-cache` on both apps; `cold_start_timing`, `app_frame_timing`, `compile_timing`, with `PRISM_ASSERT_TIMING=1`; the tables of `design.md` completed, each miss with its measured cause
- [x] 5.2 `docs/design/memory-model.md` (stage 4, first part done), the guide's state chapter, `AGENTS.md`'s spec summaries, `ROADMAP.md` (the item checked; follow-ups: member caller tracking, the default value of `mutableStateOf`, primitive states, `derivedStateOf`)
- [x] 5.3 Sync the deltas into the main specs and archive (the reviewer, after the fixes in `design.md`'s "The reviewer")

## 6. Follow-ups this change names and does not do

- [x] 6.1 `@TrackCaller` on members through class and interface tables, restoring "located at the program's write" (Open Question 1): done here, D10; the collections' members are not marked (D10, "What it would fix")
- [ ] 6.2 Deleting `@ObservableRead`, `@Embedded`, `keepForReaders` and the durability analysis: `shared-function-values` group 7
