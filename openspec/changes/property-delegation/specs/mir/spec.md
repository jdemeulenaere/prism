## ADDED Requirements

### Requirement: Delegated Declarations Lower to Delegate Calls
In MIR, a delegated local MUST initialize its hidden delegate local once, pass a static `KProperty` constant to each `getValue`/`setValue` call, and drop the hidden delegate at scope exit. A lambda reading or writing a delegated local MUST capture the hidden delegate local directly, with no mutable cell.

#### Scenario: Delegated local in MIR
- **WHEN** `prism dump-mir` runs on `fun f(): Int { var n by mutableStateOf(0); val bump = { n += 1 }; bump(); return n }`
- **THEN** the body initializes the hidden delegate local once, the closure captures that hidden delegate local directly with no cell, and reads and writes are calls to `getValue` and `setValue` passing the static property constant
