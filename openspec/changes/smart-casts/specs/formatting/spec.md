# Spec Delta: formatting

## ADDED Requirements

### Requirement: When Subject Declarations Are Printed
`prism fmt` MUST print a declared `when` subject as `when (val name = expression)` or `when (val name: Type = expression)`, with one space around `=` and after `:`, inside the parentheses of the `when`, and break a long initializer as it breaks a local's.

#### Scenario: A declared subject is formatted
- **WHEN** `prism fmt` formats `fun f(): Int = when(val  s=find()){ null->0; else->s.length }`
- **THEN** it prints `when (val s = find()) {` followed by one branch per line, and formatting its output again changes nothing
