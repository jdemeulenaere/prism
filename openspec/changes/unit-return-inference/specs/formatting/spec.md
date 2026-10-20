## MODIFIED Requirements

### Requirement: Written Forms Are Preserved
Where the syntax tree does not record how something was written, the formatter MUST keep the written form: the spelling of every literal (`0xFF`, `0b1010`, `1_000`, `1e3`, `'\n'`, `"\u{1F680}"`), parentheses around an expression (nested pairs collapse to one), an explicit `private`, the shorthand or block form of a struct, whether a shorthand field wrote `val`, and whether each branch or loop body is braced. A block-bodied function's `: Unit` is likewise kept or left out as written.

#### Scenario: Literals and parentheses kept
- **WHEN** formatting `val mask = (0xFF_FF)` and `val n = ((a + b)) * c`
- **THEN** the results are `val mask = (0xFF_FF)` and `val n = (a + b) * c`

#### Scenario: Struct forms and private kept
- **WHEN** formatting `private struct Id(id:Int)` and `struct P{\nval x:Int}`
- **THEN** the results are `private struct Id(id: Int)`, keeping `private`, the shorthand form and the field without `val`, and `struct P {\n    val x: Int\n}`, keeping the block form

#### Scenario: A written Unit return type kept
- **WHEN** formatting `public fun a():Unit{ }` and `public fun b(){ }`
- **THEN** the results are `public fun a(): Unit {}` and `public fun b() {}`: the formatter neither removes a written `: Unit` nor adds one
