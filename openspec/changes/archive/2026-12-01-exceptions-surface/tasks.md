# Tasks

Each group is one commit or a few, green on its own (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets`, `cargo test --workspace` read from its `test result:` lines), and ends with `compile_timing`, `cold_start_timing` and `app_frame_timing` run with `PRISM_ASSERT_TIMING=1`.

## 1. Reconciliation
- [x] 1.1 Reread `design.md` against `main` (`errors.rs`, `panic.rs`, the kinds and their texts, the boundaries' reports); write the MODIFIED deltas the proposal lists, each requirement under 500 characters; verify `openspec validate exceptions-surface --strict`

## 2. The classes and `throw`
- [x] 2.1 `/prism/core/exceptions.prism` (D1), the construction location, `toString()`; cases against Kotlin twins for each class's `toString()` and `message`
- [x] 2.2 `throw` in the lexer, parser, formatter and checker (`Nothing`, the operand's type, unreachable code and its flow facts); the raise of an object (`errors.rs`); the report of an uncaught object through `toString()` behind a protected call
- [x] 2.3 What stays fatal (D6), each with its case

## 3. `try` and `catch`
- [x] 3.1 The grammar, the formatter, the type of a `try` expression, the catch parameter
- [x] 3.2 The outlined body with its exits (D3) in `prism-mir`; the protected call from generated code; the counted-MIR checker and the naive counts mode over it
- [x] 3.3 Matching and binding (D4): the runtime's table of kinds, the test by type id, the library's factory; the library file linked only where a catch names a class
- [x] 3.4 The rejection of a composable call inside a `try` (D8)

## 4. `finally`
- [x] 4.1 The second outlining, the pending exit or error, a `finally` that exits or throws

## 5. Messages and helpers
- [x] 5.1 Reports and messages in Kotlin's form (D5); the scenarios of `execution` that quote the old texts edited in place
- [x] 5.2 `/prism/core/preconditions.prism` and `use` (D7), with their flow facts

## 6. Against Kotlin
- [x] 6.1 `crates/prism-cli/tests/exception_programs.rs`: generated programs that throw, catch, rethrow and exit through `finally` at every boundary, with their Kotlin rendering; 2,000 run under Kotlin offline and compared line by line
- [x] 6.2 Error injection inside `try` bodies and handlers over the fixtures

## 7. Measurements
- [x] 7.1 D9's table in `design.md`; the shape `try-blocks`; the guide's page
