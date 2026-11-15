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

#### Scenario: Set and invoke overloaded on their parameters
- **WHEN** a file importing `/prism/core` and `/prism/collections` declares `struct Grid { var cells: List<Int>, val width: Int }` with the `get` functions above, `operator mut fun Grid.set(i: Int, value: Int) { cells[i] = value }`, `operator mut fun Grid.set(row: Int, column: Int, value: Int) { cells[row * width + column] = value }`, `struct Counter { val base: Int }`, `operator fun Counter.invoke(): Int = base`, `operator fun Counter.invoke(n: Int): Int = base + n` and `operator fun Counter.invoke(n: Int, f: (Int) -> Int): Int = f(base + n)`, and a `main` that runs `var g = Grid(listOf(1, 2, 3, 4), 2); g[0] = 10; g[1, 1] = 40; g[1] += 5; g[1, 0] += 7`, prints `g[0] + g[1] + g[1, 0] + g[3]`, then prints `c() + c(1) + c(2) { n -> n * 2 }` for `val c = Counter(10)`
- **THEN** it prints `67` and `45`: each assignment calls the `set` of its indices, a compound one after the `get` of the same indices, and each call the `invoke` its arguments fit

### Requirement: Overloaded Accessors Pair by Their Indices
When the `get` functions of a type are overloaded on their indices, a `mut` `get` MUST pair with the shared `get` of equal parameter types and reach its element type, whatever the order of the declarations, and a mutable index position MUST call the `mut` `get` of the indices it is given. A `mut` `get` that no shared `get` of its type pairs with, when the type declares shared ones, or that reaches another element type, MUST be `E4035`. A shared `get` needs no `mut` one.

#### Scenario: A mutable get pairs with the shared get of its indices
- **WHEN** a file importing `/prism/core` and `/prism/collections` declares `struct Cell { var n: Int }`, `struct Table { var cells: List<Cell>, val width: Int }`, `operator fun Table.get(i: Int): &Cell = &cells[i]`, `operator mut fun Table.get(row: Int, column: Int): &mut Cell = &mut cells[row * width + column]`, `operator fun Table.get(row: Int, column: Int): &Cell = &cells[row * width + column]`, `operator mut fun Table.get(i: Int): &mut Cell = &mut cells[i]`, `operator fun Table.get(name: &String): Int = name.length` and `mut fun Cell.bump() { n += 100 }`, and a `main` that runs `var t = Table(listOf(Cell(1), Cell(2), Cell(3), Cell(4)), 2); t[0].bump(); t[1, 1].bump(); val m: &mut Cell = &mut t[1, 0]; m.n += 10; t[1] = Cell(20)` and prints `t[0].n + t[1].n + t[1, 0].n + t[3].n + t["abc"]`
- **THEN** it prints `241`, and reports no live allocation

#### Scenario: A mutable get without a shared get of its indices
- **WHEN** with those structs a file declares `operator mut fun Table.get(row: Int, column: Int): &mut Cell = &mut cells[row * width + column]` before `operator fun Table.get(i: Int): &Cell = &cells[i]` and `operator fun Table.get(name: &String): Int = name.length`; or declares the shared `get` of one index and of two, and `operator mut fun Table.get(row: Int, column: Int): &mut Int = &mut cells[row * width + column].n`
- **THEN** the type checker emits `E4035` for the `mut` `get` in each, once
