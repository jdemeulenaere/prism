# Spec Delta: formatting

## ADDED Requirements

### Requirement: Lambda Parameter Types Are Printed
`prism fmt` MUST print a lambda parameter's written type after its name as `name: Type`, with no space before the colon and one after, parameters separated by `, ` and the header ended by ` ->`, and MUST print a parameter without a type as today.

#### Scenario: A typed lambda header is formatted
- **WHEN** `prism fmt` formats `val f = {x:Int,y :Int->x+y}`
- **THEN** it prints `val f = { x: Int, y: Int -> x + y }`, and formatting its output again changes nothing
