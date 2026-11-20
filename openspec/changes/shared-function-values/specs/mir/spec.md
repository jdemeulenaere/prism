# Spec Delta: mir

## ADDED Requirements

### Requirement: The Share of a Function Value Is a Promoting Share
In counted MIR, a function type MUST be counted, and a value of one MUST reach an owning position (a property, an element, a cell, an owned capture, a result, a constructor argument, a word) only through `share`, which the backend lowers to the promoting share. The local a closure value is built in MUST be lent: never dropped, never recorded. `prism dump-mir --counted` MUST print these, and the counted-MIR checker MUST reject a function-typed local stored without a share.

#### Scenario: A lambda stored by a constructor is shared where it is stored
- **WHEN** `class Holder(val f: () -> Int)` is declared and `prism dump-mir --counted main.prism` runs on a file holding `fun make(a: Int): Holder = Holder({ a + 1 })`
- **THEN** `make` builds the closure in a local printed `(lent)`, gives the constructor `share` of it, and drops nothing for it

#### Scenario: A lambda that is only passed is never shared
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `prism dump-mir --counted main.prism` runs on a file holding `fun twice(a: Int): Int { val g = { a + 1 }; return run(g) + run(g) }`
- **THEN** `twice` holds no `share` and no drop of `g`, and passes it to `run` as an uncounted copy

### Requirement: Shared Variables Are Cells
A local `var` that an owning closure captures and that is assigned after its declaration MUST be lowered as a cell: a counted object of one word made where the variable is declared, through which the body and every closure that captures it read and write. A closure MUST capture the cell by a share. Any other captured local MUST be captured by value.

#### Scenario: A written captured variable in MIR
- **WHEN** `prism dump-mir main.prism` runs on a file holding `fun counter(): () -> Int { var n = 0; return { n += 1; n } }`
- **THEN** `counter` declares `n` as a cell, its closure captures the cell, and the closure's body reads and writes `n` through its capture
