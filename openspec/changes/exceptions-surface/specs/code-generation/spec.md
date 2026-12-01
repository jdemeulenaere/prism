## MODIFIED Requirements

### Requirement: An Error Is an Object of the Runtime
An error word MUST refer either to a `prism::RuntimeError` object allocated by the runtime or directly to a thrown `Throwable` object. Whoever handles the error MUST release it. Under the allocation check either MUST be counted like any object and reported with its creation site if leaked.

#### Scenario: An error that is never released
- **WHEN** a Rust test of the runtime makes the error of a division by zero at `main.prism:3:9` under the allocation check, keeps it and finishes the run
- **THEN** the leak report lists `  prism::RuntimeError, created at main.prism:3:9: 1`

#### Scenario: An error reported at a boundary is freed
- **WHEN** the same test hands the error to the function that reports an uncaught error
- **THEN** stderr holds `ArithmeticException: / by zero` and `  at main.prism:3:9`, and the run reports no leak

#### Scenario: A thrown error reported at a boundary is freed
- **WHEN** `import /prism/core/exceptions` and `fun main() { val s = "a" + "b"; throw IllegalStateException(s) }` run with `--check-allocations`
- **THEN** stderr holds `IllegalStateException: ab` and the location of `IllegalStateException(s)`, and no leak is reported

## ADDED Requirements

### Requirement: Throwing an Object Raises It Directly
`throw` MUST call `prism_rt_throw` with the owned `Throwable` object reference, unwinding directly with that reference as the error word without allocating a wrapper record. Allocating any class under `Throwable` MUST store its constructor's creation site at `Throwable`'s location offset.

#### Scenario: Thrown object is raised without a wrapper
- **WHEN** `prism dump-clif` runs on `import /prism/core/exceptions` and `fun f(e: Throwable): Nothing { throw e }`
- **THEN** `f` calls `prism_rt_throw` with the retained `Throwable` reference and allocates no `RuntimeError`

### Requirement: Try Calls Its Outlined Body Behind a Protected Call
A `try` MUST call its outlined body through the protected call. On a non-zero error word, each `catch` clause MUST test a thrown object by its class display and a `RuntimeError` record by the runtime's kind table, materializing the library exception object only when a clause binds the error.

#### Scenario: Protected call in try IR
- **WHEN** `prism dump-clif` runs on a function containing `try { work() } catch (e: Exception) { 0 }`
- **THEN** the function calls its outlined `try` body through `prism_rt_protected_call`
