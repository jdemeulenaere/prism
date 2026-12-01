# Proposal: exceptions-surface

## Why

Prism has Kotlin's run-time errors and no way to write or handle one. An index out of range, a failed cast or a division by zero is raised, unwinds to the runtime's nearest boundary and is reported (D-018, `error-unwinding`), but `throw`, `try`, `catch` and `finally` are not in the grammar, there is no `Throwable`, and `require`, `check` and `error` do not exist. A Kotlin port stops at the first `try` or `throw IllegalStateException(...)`, and gate 2 asks that every run-time error be recoverable by the program, not only by the runtime.

The mechanism is built and measured: calls carry nothing, a frame records what it holds, a raise unwinds to the nearest protected call. D-018 already says how a `try` uses it: its body is outlined behind a protected call. This packet is the surface.

## What Changes

- **`throw`**, an expression of type `Nothing`, of any object whose class is under `Throwable`.
- **`try` / `catch` / `finally`**, as an expression, with several `catch` clauses, `return`, `break` and `continue` out of its blocks, and Kotlin's order of evaluation.
- **`Throwable`, `Exception`, `RuntimeException`, `Error` and Kotlin's standard subclasses**, as library classes in `/prism/core/exceptions`, open to subclasses.
- **Run-time errors are those classes.** `catch (e: IndexOutOfBoundsException)` catches the runtime's index error. The runtime keeps raising its compact error record; it becomes the class's object only where a handler binds it. **BREAKING** for reports: every report reads `<Class>: <Kotlin's message>`, so `division by zero` becomes `ArithmeticException: / by zero`.
- **`require`, `requireNotNull`, `check`, `checkNotNull`, `error`, `TODO`** in `/prism/core/preconditions`, and `use` for closing a resource.
- **A composable call inside a `try` is an error**, as in Compose.

## Capabilities

### New Capabilities

- `exceptions`: `throw`, `try`, the classes, how run-time errors appear as them, what stays fatal, the costs that are bounded.

### Modified Capabilities

Written as deltas by task 1.1: `syntax` (`throw`, `try`, `catch`, `finally`), `type-system` (`Nothing` from `throw`, the type of a `try`, the catch parameter), `mir` and `typed-tree` (the outlined body and its exits), `code-generation` (the protected call of a `try`, the raise of an object), `execution` (reports, messages, what an uncaught exception prints, status 101), `standard-library` (the two files), `compose` (the rejection), `diagnostics`.

## Impact

- **Order.** Independent of the memory-model packets; `use` and the lazy messages of `require` read best once `inline` exists (`shared-function-values`), and work before it.
- **Code.** `prism-lexer`, `prism-parser`, `prism-formatter`, `prism-typechecker`, `prism-mir` (outlining a `try` body with its exits), `prism-codegen` (the protected call from generated code), `prism-runtime` (`errors.rs`: raising an object, matching an error against a class, giving a handler its object), the library's two files.
- **Performance.** Nothing for code without `try` or `throw`. A `try` costs one protected call where it is written. Bounds in `design.md` D9.
