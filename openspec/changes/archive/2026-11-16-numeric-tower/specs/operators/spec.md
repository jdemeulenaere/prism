

## MODIFIED Requirements

### Requirement: Built-In Operators Come First
An operator MUST use its built-in meaning whenever the built-in operator accepts its operand types after their `&`, `&mut` and `Heap<T>` layers, whatever operator functions are visible. Otherwise it MUST call the operator function of its receiver's type: the left operand of a binary operator, the right of `in`, the indexed, called or iterated value. A built-in receiver type MAY have operator functions for other operand types.

#### Scenario: An operator function on a built-in receiver
- **WHEN** `struct Dp : Copy { val value: Double }` and `operator fun Int.times(other: Dp): Dp = Dp(other.value * 2.0)` are declared and `fun f(d: Dp): Dp = 2 * d` and `fun g(): Int = 2 * 3` are checked
- **THEN** the file typechecks: `2 * d` calls `times`, and `2 * 3` is the built-in multiplication

#### Scenario: Mismatched scalars stay mismatches
- **WHEN** `fun f(): Double = 1 + true` is checked in a file declaring no operator functions
- **THEN** the type checker emits `E4002`, as before
