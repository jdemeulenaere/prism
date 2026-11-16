# Spec Delta: mir

## ADDED Requirements

### Requirement: A Call's Result Is Never Written Over a Held Value
A call whose result is held in memory MUST have a destination that holds no value when the call is made: an assignment of such a result to a place that holds one MUST call into a temporary and then assign the place from it, so that a callee that raises after writing part of its result leaves the place as it was. A result held in a register needs no temporary.

#### Scenario: Assigning a call's result over a value
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }`, `fun compute(n: Int): Point = Point(n, n)` and `fun f(): Int { var p = Point(1, 1); p = compute(2); return p.x }` are lowered
- **THEN** the MIR of `f` calls `compute` into a temporary and then assigns `p` from it

#### Scenario: A first assignment needs no temporary
- **WHEN** the same file declares `fun g(): Int { val p = compute(3); return p.y }` and is lowered
- **THEN** the MIR of `g` calls `compute` with `p` itself as the destination
