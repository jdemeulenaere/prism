# Spec Delta: diagnostics

The catalog's rows are not requirements, so the edits this change makes to them are listed after the requirement, which is restated unchanged so that the delta has a place in the spec.

## MODIFIED Requirements

### Requirement: Stable Diagnostic Codes
Every error the compiler reports MUST carry a code from the catalog below. A code MUST keep its meaning once assigned, and a retired code MUST NOT be reused.

#### Scenario: Rendered diagnostic header
- **WHEN** `prism check` or `prism run` reports an error
- **THEN** the diagnostic starts with `error[<code>]: <title>`, followed by the source location when one is known

#### Scenario: Syntax error location and lexer message
- **WHEN** `prism check` reports an `E2xxx` error, including one in an imported file
- **THEN** the diagnostic points at the error's own line and column, and a lexer error shows the lexer's message (`Unknown escape sequence '\q'`) rather than the parser's view of an error token

#### Scenario: Code range identifies the stage
- **WHEN** a diagnostic is reported
- **THEN** its code falls in the range of the stage that produced it: `E1xxx` resolution and I/O, `E2xxx` lexing and parsing, `E3xxx` Phase 1 ABI extraction, `E4xxx` Phase 2 type checking, `E5xxx` Phase 2 borrow checking, `E6xxx` code generation and the program's entry point

#### Scenario: New error kind gets a new code
- **WHEN** a change introduces a new kind of error
- **THEN** it takes the next unused code in its stage's range, adds it to this catalog, and does not reuse a retired code

#### Scenario: Runtime errors carry no code
- **WHEN** a running program raises a runtime error (see `execution`)
- **THEN** it is reported as `<Class>: <message>` (or `panic: <message>` for fatal errors) with its location, and, where the program goes on after it, a line `  uncaught in <where>` naming what the runtime was running (`ui`), without an `error[<code>]` header, because it is not a compiler error

## Catalog rows this change edits

No code is added, retired or reassigned.

| Code | Edit |
|---|---|
| `E2001` | `inline`, `noinline` and `crossinline` leave its list of unsupported modifiers; it gains `noinline` or `crossinline` outside an `inline fun`'s function parameters, `reified`, and `&`/`&mut` before a function type. `escaping` on a vararg or non-function type leaves it with the modifier. |
| `E4002` | `IdentityOfValue` also names `===` and `!==` on operands of function type; the `Any` mismatch no longer names a function type. |
| `E4018` | "a function value" leaves its list: `.clone()` on one gives a share of the same value. |
| `E4026` | "a function value" leaves its list: function values have a text form (`toString()`). |
| `E4028` | Narrowed to a `var` captured by an owning lambda, assigned after its declaration, whose type has no word form (or a non-`Copy`, non-shared binding not owned by its builder); the help names a class. |
| `E4037` | Gains an owning lambda that captures a reference or a place a reference lends; loses the captures of closures the composition keeps, which are owning lambdas like the others. |
| `E4039` | "a function type" leaves its list of types that cannot be tested (`is`/`as`/`as?`). |
| `E4044` | A data class property of function type and a class/interface member with a function type over the declaration's type parameter (`(T) -> Unit`, `((T) -> R)?`, nested function types) leave its rules; function receivers over `T`, `(&T) -> Unit`, and `List<(T) -> Unit>` stay rejected. |
| `E4048` | "a function type" leaves its list. |
| `E4049` | Function types over a class/interface type parameter flip variance in parameter/receiver positions (`in`) and preserve it in return position (`out`). |
| `E5001`, `E4017`, `E5005` | No longer name a function value. |
| `E5006`, `E5008` | `Modifier` leaves the keeper examples (now a shared `data class`). |
| `E5007` | Reworded: an inline parameter (a function-typed parameter of an `inline fun` that is neither `noinline` nor `crossinline`) used otherwise than by calling it or passing it as the argument of an inline parameter. Kotlin's wording ("illegal usage of inline parameter"), and help naming `noinline`. Its former cases (a closure owning a reference, an unmarked parameter that escapes, a `Modifier` stored) are gone or are `E4037`. |
