## MODIFIED Requirements

### Requirement: Diverging Code Ends Its Block
Code after an expression of type `Nothing` (`return`, `throw`, `break`, `continue`, or a call returning `Nothing`) MUST NOT be lowered, and every block of a body MUST be reachable from its entry. A call whose callee returns `Nothing` MUST have no successor block.

#### Scenario: Code after return is not lowered
- **WHEN** `fun g() {}` is declared and `fun f() { return; g() }` is lowered
- **THEN** the body of `f` has no call of `g`

#### Scenario: Code after throw is not lowered
- **WHEN** `import /prism/core/exceptions`, `fun g() {}` and `fun f() { throw IllegalStateException("x"); g() }` are lowered
- **THEN** the MIR body of `f` has no call of `g`

## ADDED Requirements

### Requirement: Throw Lowers to a Diverging Raise Call
A `throw e` expression MUST lower its operand, pass ownership of the `Throwable` object (retaining lent values or moving owned ones under counted MIR) to the built-in throw call, and terminate its block with no successor.

#### Scenario: Throwing a lent parameter retains it
- **WHEN** `import /prism/core/exceptions` and `fun rethrow(e: Throwable): Nothing { throw e }` are lowered to counted MIR
- **THEN** `e` is retained before the diverging throw call so the runtime receives an owned reference

### Requirement: Try Outlines Its Body With Exits
A `try` body MUST be outlined into a local borrowing function of its enclosing body, called through the protected call, returning whether it ended normally or by `return`, `break`, or `continue`. With `finally`, the `try` and its `catch` clauses MUST be outlined once more so `finally` runs before any pending exit or raise.

#### Scenario: Try body outlined as a local function
- **WHEN** a function containing `try { work() } catch (e: Exception) { 0 }` is lowered to MIR
- **THEN** the `try` body appears as a separate outlined body called through the protected call
