# Tasks

Each group is one commit or a few, green on its own, and ends with `compile_timing` and `app_frame_timing` run with `PRISM_ASSERT_TIMING=1`.

## 1. Reconciliation and the census
- [ ] 1.1 Reread `design.md` against `main`; write the MODIFIED deltas the proposal lists; verify `openspec validate sound-casts --strict`
- [ ] 1.2 Count the casts D1 would reject: in the library, the examples, the fixtures, the six study programs (`docs/design/studies/user-code-samples`) and a sample of Compose's own samples under `/Users/jdemeulenaere/Development/androidx-main`; record the table in `design.md` and stop for the owner if app code needs them more than once per thousand lines

## 2. The library's form
- [ ] 2.1 The intrinsic of D2, refused in workspace files; the 15 functions and the word helpers moved to it, each reviewed

## 3. The error
- [ ] 3.1 D1 in the checker with its two helps; `E4002`'s help corrected; the fixtures that used an unchecked cast converted, none deleted

## 4. The read
- [ ] 4.1 The unbox to a class or interface without its test in ordinary runs, with its test as an internal assertion in checked runs (D3, D4); the suite in checked mode
- [ ] 4.2 A Rust or fixture test per way in of "What a reviewer should attack", item 1

## 5. Measurements
- [ ] 5.1 D5's table; the resize frame against its record
