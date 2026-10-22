## MODIFIED Requirements

### Requirement: Extension Property Setters Are Printed
The formatter MUST print a writable property as `var` with its header and getter as for a getter-only property, then its setter on the next line, indented one level, as `set(` the parameter `)` followed by ` = ` and an expression or ` ` and a block broken as a function's. A block getter beside a setter MUST be printed on the line after the header, indented one level as the setter is, as Kotlin writes both accessors.

#### Scenario: A setter formatted
- **WHEN** formatting `var Counter.count:Int get()=n set( value ){n=value}`
- **THEN** the result is `var Counter.count: Int get() = n`, then `    set(value) {`, `        n = value` and `    }`, each on its own line, and formatting it again changes nothing

#### Scenario: A block getter beside a setter
- **WHEN** formatting `var Counter.count:Int get(){ return n } set( value ){n=value}`
- **THEN** the result is `var Counter.count: Int`, then `    get() {`, `        return n`, `    }`, `    set(value) {`, `        n = value` and `    }`, each on its own line, and formatting it again changes nothing

## REMOVED Requirements

### Requirement: Writable Intrinsic Properties Are Printed
**Reason**: `intrinsic var` is removed.
**Migration**: None.

### Requirement: Intrinsic Structs Are Printed
**Reason**: `intrinsic struct` is removed.
**Migration**: None.
