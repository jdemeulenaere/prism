# Tasks

Each group is one commit or a few, green on its own, and ends with `compile_timing` and `app_frame_timing` run with `PRISM_ASSERT_TIMING=1`. Prerequisites: `shared-function-values` and `generic-functions-once` (phase 1) are on `main`.

## 1. Reconciliation
- [ ] 1.1 Reread `design.md` against `main`; write the MODIFIED deltas the proposal lists; verify `openspec validate inline-functions --strict`

## 2. Exits
- [ ] 2.1 The checker: which lambdas have exits, which exits are allowed (D2), the help of the remaining error
- [ ] 2.2 The call with exits as a protected call with its slot; the exit's store and marked unwind (`prism-mir`, `prism-codegen`, `prism-runtime/src/unwind`); a protected call in between lets the mark pass and runs its `finally`
- [ ] 2.3 Cases against Kotlin twins: `forEach` with `return`, `break` and `continue` out of nested lambdas, an exit carrying an object, an exit past a `try`

## 3. `reified`
- [ ] 3.1 The modifier, its hidden argument, the tests by id, `T::class.simpleName`; `E4039` narrowed to parameters that are not reified
- [ ] 3.2 `filterIsInstance`, `firstNotNullOf` and the other library functions that wait for it

## 4. Anonymous functions
- [ ] 4.1 The grammar, their `return`, their closures

## 5. Against Kotlin
- [ ] 5.1 A generator of nested exits with its Kotlin rendering, run offline; error injection through an exit

## 6. Measurements
- [ ] 6.1 D6's table in `design.md`; the shape `exits-from-lambdas`
