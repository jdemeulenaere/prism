# Rationale: `exceptions`

Promoted from `openspec/changes/archive/2026-12-01-exceptions-surface/design.md` (D-030, 2026-12-01).

## Core Architecture

- **Outlining behind the existing protected call (D3, D-018)**: `try` outlines its body into a local borrowing function (`BodyOwner::Try`) reading/writing enclosing locals in place with zero heap allocation, called through `prism_rt_protected_call`. It returns an exit tag (`Normal`, `Return`, `Break(depth)`, `Continue(depth)`), with `TryExitProtocol` hashed into hot-reload `slot_contract`s. When `finally` is present, `try` + `catch` are outlined once more so `finally` runs before any pending exit or raise (and a `finally` exit/throw cleanly releases any pending value or error and wins, matching Kotlin). Non-`Copy` outer locals moved inside `try` use atomic `TakeNullable` move-capture slots; borrowck tracks exact capture borrows bottom-up via `TryLoanSummary`.
- **Compact runtime errors, lazy materialization (D4)**: The runtime keeps raising `prism::RuntimeError` records without allocating library objects or linking `/prism/core/exceptions` unless a program imports it or catches a class under `Throwable`. `catch (e: T)` tests thrown `Throwable` objects by class display and `RuntimeError` records by deterministic class ID (`prism-object::exception_ids` + `PanicKind` ancestor table); user subclasses of standard exceptions never match `RuntimeError`. When a catch parameter is unused, no exception object is constructed; when bound, `internal fun materializeRuntimeError` in `/prism/core/exceptions` constructs the exact Kotlin class with Kotlin's message and the original location.
- **Explicit import (D1, Open Question 1)**: `/prism/core/exceptions` (195 lines) and `/prism/core/preconditions` (133 lines) stay explicitly imported (`import /prism/core/exceptions`, `import /prism/core/preconditions`) with `E4001`/`E4006` help suggesting the import, keeping zero-marker / zero-cost startup for programs without exceptions.
- **Kotlin messages and fatal boundaries (D5, D6)**: Every catchable runtime error reports `<Class>: <message>` matching `materializeRuntimeError(err).toString()` byte-for-byte; uncaught `Throwable` objects call `toString()` behind a protected call with simple-name fallback. Stack overflow, out-of-memory, memory ceiling, reporting recursion, drop/clone/equals hook raises, wrong-role threads, and composition/UI misuse remain fatal (`panic: <message>`) and are never seen by `catch (e: Throwable)`.
- **Compose rule (D8)**: Calling `@Composable` functions or getters inside `try` (or `catch` under `finally`) is rejected with `E4008`, matching Jetpack Compose.

## Verification & Measured Costs (D9)

- **Differential verification**: `crates/prism-cli/tests/exception_programs.rs` matched **2,200/2,200** generated programs (2,000 + 200 unseen out-of-sample seeds `5001..=5200`, 50,914 stdout lines + 550 uncaught `<Class>: <message>` reports) byte-for-byte against offline Kotlin 2.1.10 (`K2JVMCompiler` + JDK 21) with 0 leaks across default and `PRISM_COUNTS=naive`.
- **D9 bounds (release, `exception_timing.rs` & `compile_timing.rs`)**:
  - `throw` caught one frame up: **+116.2 insns** over allocation (bound 150.0 — met).
  - Unused catch of runtime error: **0 exception objects** allocated (378.6 vs 1,566.8 insns materialized — met).
  - Non-raising `try`: **+71.1 insns**, **0 extra allocations** (+15.1 insns over the 56.0 estimate due to JIT `#try0` prologue/epilogue/`prism_rt_stack_limit` + 2-pointer stack env; left documented, bound untouched).
  - `compile_timing` `try-blocks`: linear in every stage (`type` ×3.42, `mir`/`borrow`/`lower`/`clif` ×4.00 per ×4).
  - No `try`/`throw` and no `catch`: 0 instruction-growth misses; `/prism/core/exceptions` unlinked.
