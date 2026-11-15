# Spec Delta: vararg-parameters

## ADDED Requirements

### Requirement: A Vararg Candidate Comes After a Fixed One
Among overloads, a candidate's `vararg` parameter MUST accept the positional arguments from its position on as its elements, each of the element type, or one spread, as a call of that function alone does. When a candidate without a `vararg` and one with a `vararg` both accept a call and their parameter types do not decide, the one without MUST be chosen. A spread MUST be accepted only by a candidate with a `vararg`.

#### Scenario: A fixed parameter before a vararg
- **WHEN** `fun join(a: Int): Int = 1`, `fun join(vararg xs: Int): Int = 2` and a `main` that prints `join(7)`, `join(7, 8)`, `join()` and `join(*listOf(7))` run in a file importing `/prism/core` and `/prism/collections`
- **THEN** it prints `1`, `2`, `2` and `2`
