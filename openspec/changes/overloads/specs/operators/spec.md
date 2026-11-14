# Spec Delta: operators

## ADDED Requirements

### Requirement: Operator Functions Overload on Their Operand
Operator functions of one name on one receiver type MAY be overloaded on their parameter types, and an operator use MUST choose among them as the call it spells does (`type-system`, "Calls Choose by Shape, Then by Types"), its operands being checked once, before the choice. Built-in operators still come first, and a type MUST have at most one `equals` operator.

#### Scenario: An operator overloaded on its right operand
- **WHEN** `struct Offset : Copy { val x: Int }`, `operator fun Offset.times(k: Int): Offset = Offset(x * k)`, `operator fun Offset.times(o: Offset): Int = x * o.x` and `fun f(a: Offset): Int = (a * 2).x + a * a` are checked
- **THEN** the file typechecks, `a * 2` being an `Offset` and `a * a` an `Int`

#### Scenario: An index overloaded on its indices
- **WHEN** `struct Grid { val cells: List<Int>, val width: Int }`, `operator fun Grid.get(i: Int): Int = cells[i]`, `operator fun Grid.get(row: Int, column: Int): Int = cells[row * width + column]` and `fun f(g: &Grid): Int = g[3] + g[1, 1]` are checked
- **THEN** the file typechecks

#### Scenario: No overload for an operand
- **WHEN** with that `Offset`, `fun f(a: Offset): Int = a * "x"` is checked
- **THEN** the type checker emits `E4002` for `a * "x"`, listing `times(Int)` and `times(Offset)`
