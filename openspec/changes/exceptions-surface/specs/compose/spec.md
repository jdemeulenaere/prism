## ADDED Requirements

### Requirement: Composable Calls Inside Try Are Rejected
A call to a `@Composable` function or read of a `@Composable` getter inside the `try` block of a `try` expression MUST be rejected with `E4008`, with help saying to compute the value outside or catch in a non-composable function.

#### Scenario: Composable call in try block rejected
- **WHEN** `@Composable fun Screen() { try { Text("x") } catch (e: Exception) { } }` is checked
- **THEN** the type checker emits `E4008` at the call of `Text` with help advising to catch outside composable code
