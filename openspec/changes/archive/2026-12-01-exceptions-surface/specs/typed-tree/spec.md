## ADDED Requirements

### Requirement: Throw Nodes
A `throw e` expression MUST appear in the typed tree as a `Throw` node of type `Nothing` holding its checked operand expression and source span.

#### Scenario: Throw node in the typed tree
- **WHEN** `prism dump-typed-tree` runs on `import /prism/core/exceptions` and `fun main() { throw IllegalStateException("boom") }`
- **THEN** the dump shows a `throw` expression of type `Nothing` over the constructor call

### Requirement: Try Nodes
A `try`/`catch`/`finally` expression MUST appear in the typed tree as a `Try` node holding its body block, its `catch` clauses (each with its bound local, target class type, and block), and its optional `finally` block.

#### Scenario: Try node in the typed tree
- **WHEN** `prism dump-typed-tree` runs on a function containing `try { 1 } catch (e: Exception) { 0 } finally { }`
- **THEN** the dump shows the `try` body, the `catch` clause binding `e` of type `Exception`, and the `finally` block
