## ADDED Requirements

### Requirement: Type Tests and Casts Are Printed
`prism fmt` MUST print a type test or a cast with one space on each side of its operator, `!is` and `as?` each written without a space inside, and its type as types are printed. It MUST NOT break the line between the operand and the operator, where a break would end the expression, nor between the operator and its type, and MUST keep the parentheses that precedence needs.

#### Scenario: Type tests and casts formatted
- **WHEN** `prism fmt` formats `fun f(x:Any,y:Any?):Boolean=x  is  Double&&y !is Char?||(x as?Char)==null` and `fun g(x:Any):Double=-(x as Double)*(x as Any as Double)`
- **THEN** it prints `fun f(x: Any, y: Any?): Boolean = x is Double && y !is Char? || (x as? Char) == null` and `fun g(x: Any): Double = -(x as Double) * (x as Any as Double)`, and formatting the result again changes nothing

#### Scenario: A long line is never broken before a cast
- **WHEN** `prism fmt` formats a declaration `val total = first as Double + second as Double + ...` of twelve such terms, longer than the line width
- **THEN** every break it adds is after a `+`, and each `as Double` stays on the line of its operand
