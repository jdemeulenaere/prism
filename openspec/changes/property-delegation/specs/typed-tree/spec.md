## ADDED Requirements

### Requirement: Delegated Locals and Properties in the Typed Tree
A delegated local MUST appear in the typed tree as a hidden local initialized by the delegate expression, with each read lowered to the resolved `getValue(null, property)` call and each write (including compound assignments and `++`/`--`) lowered to `setValue(null, property, value)` passing a static `KProperty` operand. A delegated class property MUST have a hidden stored property and synthesized getter (and setter for `var`) calling `getValue`/`setValue` with `this`.

#### Scenario: Delegated local read and write in the typed tree
- **WHEN** `prism dump-typed-tree` runs on `fun f() { var x by mutableStateOf(1); x = x + 1 }`
- **THEN** the tree declares the hidden delegate local initialized by `mutableStateOf(1)`, reads `x` via `State.getValue(null, kproperty("x"))`, and writes `x` via `MutableState.setValue(null, kproperty("x"), ...)`
