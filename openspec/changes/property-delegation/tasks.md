# Tasks

Each group is one commit or a few, green on its own, and ends with `compile_timing` and `app_frame_timing` run with `PRISM_ASSERT_TIMING=1`. Prerequisite: `state-objects` is on `main`.

## 1. Reconciliation
- [x] 1.1 Reread `design.md` against `main`; write the MODIFIED deltas the proposal lists; verify `openspec validate property-delegation --strict`

## 2. The grammar
- [x] 2.1 `by` after a local or a class property in the parser and the formatter; `E2001` with its message everywhere else

## 3. Locals
- [ ] 3.1 The hidden delegate, the resolution of `getValue` and `setValue` and their errors, the property's type
- [ ] 3.2 `/prism/core/k_property.prism` and the static property object
- [ ] 3.3 No smart cast; a lambda captures the delegate (D3); cases against Kotlin twins

## 4. Class properties
- [ ] 4.1 The hidden stored property, the initialization pass, the early read, hot reload of a class that gains a delegated property

## 5. State
- [ ] 5.1 Compose's two extensions in the state library; the example apps and the guide moved to `by`; gate 1's line-difference script before and after

## 6. `lazy` (after `shared-function-values`)
- [ ] 6.1 `/prism/core/lazy.prism`; cases against Kotlin twins

## 7. Measurements
- [ ] 7.1 D6's table in `design.md`
