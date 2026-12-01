## MODIFIED Requirements

### Requirement: Runtime Errors End the Program
An uncaught exception or runtime error reaching `main` MUST flush stdout, write `<Class>: <message>` (or the thrown object's `toString()`) and `  at <path>:<line>:<column>` to stderr, and exit with status 101. Fatal errors keep `panic: <message>` (omitting the location line for out of memory, stack overflow in glue, and composition misuse).

#### Scenario: Runtime error location
- **WHEN** `app/main.prism` declares `fun zero(): Int = 0` on line 2 and `fun main() { val a = 1; println(a / zero()) }` on line 3, with `a / zero()` starting at column 33
- **THEN** stderr is exactly `ArithmeticException: / by zero` and `  at app/main.prism:3:33`, each followed by a newline

#### Scenario: A composition misuse has no location
- **WHEN** `import /prism/composer` and `fun main() { val c = startComposition { k -> endGroup(k) } }` run
- **THEN** stderr is exactly `panic: composition misuse: end of a group that was not started` and a newline, with no location line

### Requirement: Fatal Errors End the Program Without Cleanup
Fatal errors MUST end the program immediately with no cleanup and no allocation check: out of memory, the memory ceiling, stack overflow in glue, a raise in a drop/clone/equals hook, reporting-error recursion, wrong-role threads, and composition/UI/script/display misuse. Fatal failures MUST NOT be seen by any `catch`.

#### Scenario: An equals operator that raises inside a list search
- **WHEN** `fun zero(): Int = 0`, `struct Key { val k: Int }` and `operator fun Key.equals(other: &Key): Bool = k / zero() == other.k` are declared and `fun main() { val s = "a" + "b"; val xs = listOf(Key(1)); val key = Key(1); println(xs.contains(key)); println("lost") }` runs with `--check-allocations`
- **THEN** stdout is empty, stderr holds only `ArithmeticException: / by zero` and the location of `k / zero()`, and the exit status is 101: `s` and `xs` are never freed and no leak is reported

#### Scenario: A clone hook that raises
- **WHEN** `fun zero(): Int = 0`, `struct Tag : Clone { val n: Int }` and `operator fun Tag.clone(): Tag = Tag(n / zero())` are declared and `fun main() { val t = Tag(1); val u = t.clone(); println("lost") }` runs
- **THEN** stderr holds `ArithmeticException: / by zero` located in the hook, and the exit status is 101

#### Scenario: Reporting error recursion stays fatal
- **WHEN** an error is raised while the runtime is already reporting an uncaught error
- **THEN** the runtime ends the program fatally with status 101 without recursing

## ADDED Requirements

### Requirement: Uncaught Thrown Exceptions Report Through toString
An uncaught `Throwable` reaching a boundary MUST format its first line by calling its `toString()` behind a protected call, write `  at <path>:<line>:<column>` from its construction location as its second line, write the boundary line when not at `main`, release the object, and exit with status 101. If `toString()` raises, the first line MUST fall back to its simple class name without leaking.

#### Scenario: Uncaught thrown exception whose toString raises
- **WHEN** a subclass of `Exception` overrides `toString()` to throw another exception and is thrown uncaught from `main` under `--check-allocations`
- **THEN** stderr's first line is the subclass's simple name, its second is the construction location, no leak is reported, and exit status is 101

#### Scenario: Uncaught thrown exception in an event handler
- **WHEN** a headless app's click handler throws `IllegalStateException("clicked")` under `--check-allocations`
- **THEN** stderr holds `IllegalStateException: clicked`, the constructor's location, and `  uncaught in an event handler`, the app continues, and exit status is 101
