# Exceptions in Prism

Prism implements Kotlin's `throw`, `try`, `catch`, and `finally`, Kotlin's standard exception hierarchy, and Kotlin's precondition helpers (`require`, `check`, `error`, `TODO`, `Closeable.use`). Runtime errors — division by zero, out-of-range indexing, failed casts, empty-collection reads, concurrent collection mutations — are raised as Kotlin exceptions and can be caught by class.

## Quick start

Import `/prism/core/exceptions` for the standard exception classes and `/prism/core/preconditions` for `require`, `check`, `error`, `TODO`, and `Closeable.use`:

```kotlin
import /prism/core
import /prism/core/exceptions
import /prism/core/preconditions
import /prism/text/to_number

class ConfigError(message: String, cause: Throwable? = null) :
    IllegalStateException(message, cause)

fun parsePort(raw: String?): Int {
    require(raw != null) { "port is missing" }
    // `raw` is smart-cast to `String` here.
    val port = try {
        raw.toInt()
    } catch (e: NumberFormatException) {
        throw ConfigError("invalid port: $raw", e)
    }
    check(port in 1..65535) { "port out of range: $port" }
    return port
}

fun main() {
    val port = try {
        parsePort("abc")
    } catch (e: ConfigError) {
        println("caught: $e (cause=${e.cause})")
        8080
    } finally {
        println("config loaded")
    }
    println("using port $port")
}
```

## The exception hierarchy (`/prism/core/exceptions`)

`/prism/core/exceptions` defines `open class Throwable(open val message: String?, open val cause: Throwable?)` with secondary constructors `()`, `(message: String?)`, and `(cause: Throwable?)`, Kotlin's `toString()` (`<SimpleName>: <message>`, or `<SimpleName>` when `message == null`), and construction-site tracking, together with Kotlin's standard hierarchy:

```text
Throwable
├── Error
│   ├── AssertionError
│   └── NotImplementedError
└── Exception
    └── RuntimeException
        ├── ArithmeticException
        ├── ClassCastException
        ├── ConcurrentModificationException
        ├── IllegalArgumentException
        │   └── NumberFormatException
        ├── IllegalStateException
        ├── IndexOutOfBoundsException
        ├── NoSuchElementException
        ├── NullPointerException
        ├── UninitializedPropertyAccessException
        └── UnsupportedOperationException
```

- Every standard class is `open` and accepts Kotlin's constructors (no-arg, `message`, `message` + `cause`, and `cause` where Kotlin defines them). Declare your own subclasses under any of them.
- `/prism/core/exceptions` is imported explicitly — a program that does not import it never links the exception classes and pays zero cold-start cost. Naming an unimported standard exception class produces `E4001` with `import /prism/core/exceptions` in its help.

## `throw`

`throw e` is an expression of type `Nothing`. Its operand must have a non-null subtype of `Throwable` (otherwise `E4050`). Because its type is `Nothing`, it composes with Elvis, `if`, and `when`, and narrows flow facts for subsequent code:

```kotlin
val name: String = input ?: throw IllegalArgumentException("name required")
```

A `Throwable` records the source location of its outermost constructor call, which uncaught reports display on the second line.

## `try`, `catch`, and `finally`

- **`try` is an expression.** Its type joins the type of its `try` block and each `catch` clause. `finally` does not contribute to the value of the `try` expression.
- **`catch` matches in order.** The first clause whose parameter type is the thrown exception's class or an ancestor handles it; otherwise the exception continues unwinding unchanged. Catch parameters must be non-null concrete subtypes of `Throwable` (`E4050`).
- **`finally` always runs** after the `try` and its `catch` clauses complete — normally, via `return`, `break`, or `continue`, or via a raised exception. If `finally` itself exits (`return`, `break`, `continue`) or throws, that exit or exception replaces the pending one, matching Kotlin.
- **Zero-allocation normal path.** Entering and leaving a `try` that does not raise allocates nothing on the heap.

## Runtime errors as Kotlin exceptions

Errors raised by the runtime are matched against `catch` clauses by Kotlin's class hierarchy without constructing an exception object unless the handler actually reads its catch parameter:

| Runtime error | Caught as (and ancestors) |
|---|---|
| Integer division / remainder by zero | `ArithmeticException` |
| Collection / string index or range out of bounds | `IndexOutOfBoundsException` |
| Failed `as` cast to non-null type from non-null value | `ClassCastException` |
| Failed `as` cast from `null` to non-null type | `NullPointerException` |
| Reading a class property before initialization | `UninitializedPropertyAccessException` |
| `first()` / `last()` / `next()` on empty collection | `NoSuchElementException` |
| Structural collection mutation during iteration | `ConcurrentModificationException` |
| Invalid argument (e.g. negative `repeat`, bad `valueOf`) | `IllegalArgumentException` |
| Failed numeric parse (`toInt()`, `toDouble()`, ...) | `NumberFormatException` |
| Unsupported operation (e.g. mutating an immutable view) | `UnsupportedOperationException` |
| State written/created during composition; object init cycle | `IllegalStateException` |
| Rust `#[prism::export]` panic (`RustPanicException`) | `RuntimeException` |

When a catch clause reads its parameter (`e.message`, `e.toString()`, passing or rethrowing `e`), the runtime materializes an instance of the matching `/prism/core/exceptions` class carrying the error's message and raising location. When the parameter is unused (for example, `catch (e: ArithmeticException) { 0 }`), no exception object or message string is allocated.

## Preconditions and `Closeable.use` (`/prism/core/preconditions`)

`/prism/core/preconditions` provides Kotlin's precondition helpers and resource-closing `use`:

- `require(value: Boolean)` / `require(value: Boolean, lazyMessage: () -> Any)` — throws `IllegalArgumentException` (default: `"Failed requirement."`).
- `requireNotNull(value: T?)` / `requireNotNull(value: T?, lazyMessage: () -> Any)` — returns `T` or throws `IllegalArgumentException` (default: `"Required value was null."`).
- `check(value: Boolean)` / `check(value: Boolean, lazyMessage: () -> Any)` — throws `IllegalStateException` (default: `"Check failed."`).
- `checkNotNull(value: T?)` / `checkNotNull(value: T?, lazyMessage: () -> Any)` — returns `T` or throws `IllegalStateException` (default: `"Required value was null."`).
- `error(message: Any): Nothing` — throws `IllegalStateException(message.toString())`.
- `TODO(): Nothing` / `TODO(reason: String): Nothing` — throws `NotImplementedError`.
- `interface Closeable { fun close() }` and `resource.use { r -> ... }` — runs the block and calls `close()` in `finally` (a `null` receiver closes nothing and passes `null` to the block). If both the block and `close()` throw, the block's exception propagates.

`require`, `requireNotNull`, `check`, and `checkNotNull` are `inline` (lazy-message lambdas do not run or allocate when the check passes), carry `@TrackCaller` so reports point to the call site, and carry `@Asserts` so `require(x != null)`, `check(x is Sub)`, and `require(a != null && b != null)` smart-cast subsequent code. `error` and `TODO` are `@TrackCaller` functions returning `Nothing` (non-inline, with no `@Asserts`).

## Uncaught reports and app boundaries

- **At `main`:** stdout flushes, stderr prints `<Class>: <message>` (from the thrown object's `toString()`, falling back to its simple class name if `toString()` itself throws) followed by `  at <file>:<line>:<column>`, every unwound frame releases what it held, and the process exits with status 101.
- **Under `runApp`:** an uncaught exception in an event handler, a composable, a side effect, or a measurement prints the same two lines plus a third boundary line (`  uncaught in an event handler`, `a composable`, `a side effect`, or `a measurement`) and keeps the app running (a composable that raised retains its prior composition). When `main` returns, the process still exits with status 101.

## Differences from Kotlin on the JVM

- **Explicit imports.** Standard exceptions live in `/prism/core/exceptions` and preconditions in `/prism/core/preconditions`; neither is implicitly imported.
- **Some failures stay fatal.** Stack overflow, passing the memory ceiling (`PRISM_MEMORY_LIMIT_MB`, exit 137), `OutOfMemory`, reporting recursion, raises escaping a legacy `struct` drop/clone/`equals` hook, and runtime/composition misuse end the program immediately with `panic: <message>` and cannot be caught by any `catch`, including `catch (e: Throwable)`.
- **No stack traces or suppressed exceptions.** Uncaught reports show the construction/raise site and the boundary that caught them; `stackTraceToString()`, `printStackTrace()`, `addSuppressed()`, and `Result`/`runCatching` are not implemented.
- **No `@Composable` calls inside `try`.** Calling a `@Composable` function inside a `try` block (or inside a `catch` clause governed by a `finally`) is rejected with `E4008`, matching Compose's compiler rule: compute fallible values outside the composable call or catch inside a regular helper function.
