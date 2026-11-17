# Tasks

Each group is one commit or a few, green on its own (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` read from its `test result:` lines), rebased on `main`, and ends with `compile_timing`, `cold_start_timing` and `app_frame_timing` run with `PRISM_ASSERT_TIMING=1`; what moves is named in `design.md` with its cause.

## 1. Reconciliation and baselines

- [ ] 1.1 Reread `design.md` against `main` as it stands; write the MODIFIED and REMOVED deltas the proposal lists, each requirement under 500 characters; verify `openspec validate generic-functions-once --strict`
- [ ] 1.2 Baselines in `design.md`: the instances of each example app (`--explain-cache`), `collection_timing`'s per-element figures, the generic-form call's instructions, the image's size

## 2. Phase 1a: functions without a lambda over a type parameter

- [ ] 2.1 The predicate of D1, one function used by the declaring checker and by importers (`checker/declarations.rs`, `types.rs`); `--explain-cache` says which generics of a program are still instantiated
- [ ] 2.2 The body lowered over words (D2) and emitted in its file's unit; no record written for it; planning skips it (`prism-mir`, `prism-codegen/src/instances.rs`, `prism-pipeline/src/phases.rs`)
- [ ] 2.3 The coercions at calls (D3), `generic_members.rs` generalized; cases: receivers, defaults, varargs, named arguments, nested generic calls, a call from a generic class's body
- [ ] 2.4 The five hand-written word helpers folded back (`set_of`, `map_of`, `mutable_list_of`, `sort`, `vararg_list`) where the compiler now does their work
- [ ] 2.5 Both modes run against each other while both exist: an environment switch that instantiates everything, the generators and the collection cases compared line by line
- [ ] 2.6 The library image holds these functions in their units; verify a program that calls none is unchanged in instructions to `main`, and the cache test of a generic body's edit (one unit, no importer, no instance)

## 3. Phase 1b: the higher-order functions (after `shared-function-values` group 8)

- [ ] 3.1 D1's rule admits a function type over a type parameter; lambdas at such calls are compiled in word form
- [ ] 3.2 `collection_timing` against 1.2's baselines; the boxes of `Long` and `Double` measured and stated in the guide

## 4. What a body may do with `T`

- [ ] 4.1 `E4039` for `is T` and `as? T` on every type parameter, its help; `as T` unchecked in a function compiled once; the 15 library casts reviewed one by one
- [ ] 4.2 `Unit`'s word form (D4); cases: `run { }`, a generic function returning its lambda's `Unit`
- [ ] 4.3 Polymorphic recursion accepted in functions compiled once

## 5. Measurements

- [ ] 5.1 D9's table completed on a quiet machine; the example apps' instance counts; the cold-start table
- [ ] 5.2 Documents: `docs/design/generics.md` (what was built), the guide, `AGENTS.md` §2 item 3 and §3

## 6. Phase 2 (when stage 7 allows; its own review)

- [ ] 6.1 Every type parameter a word; `E4048` for a struct, a box, a borrow as a function's type argument; the 17 fixture cases converted
- [ ] 6.2 The deletion of D7; `E4027` and `E6004` leave the catalog; the instance shapes leave `compile_timing`
