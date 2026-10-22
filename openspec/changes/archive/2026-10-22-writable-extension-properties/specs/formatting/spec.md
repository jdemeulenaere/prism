## ADDED Requirements

### Requirement: Extension Property Setters Are Printed
The formatter MUST print a writable property as `var` with its header and getter as for a getter-only property, then its setter on the next line, indented one level, as `set(` the parameter `)` followed by ` = ` and an expression or ` ` and a block broken as a function's.

#### Scenario: A setter formatted
- **WHEN** formatting `var Counter.count:Int get()=n set( value ){n=value}`
- **THEN** the result is `var Counter.count: Int get() = n`, then `    set(value) {`, `        n = value` and `    }`, each on its own line, and formatting it again changes nothing
