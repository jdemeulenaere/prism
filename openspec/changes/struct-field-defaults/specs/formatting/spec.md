## ADDED Requirements

### Requirement: Field Defaults Are Printed
`prism fmt` MUST print a field's default after its type, as `= ` followed by the formatted expression, and keep a struct body with defaults on one line when it was written on one line, has no comments and fits.

#### Scenario: Field defaults formatted
- **WHEN** formatting `struct P { val x: Int=0,val y:Int = x+1 }`
- **THEN** the result is `struct P { val x: Int = 0, val y: Int = x + 1 }`, and formatting it again changes nothing
