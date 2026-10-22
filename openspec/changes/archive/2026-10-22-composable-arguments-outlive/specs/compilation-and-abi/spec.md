## MODIFIED Requirements

### Requirement: Intrinsic Structs in the ABI
An exported intrinsic struct MUST be an ABI entry with its name, type parameters and markers, marked intrinsic, covered by the ABI hash and shown by `prism abi` with its modifier (`public intrinsic struct MutableState<T>`). Its layout MUST NOT be part of the ABI: it comes from the compiler, whose version every artifact key holds.

#### Scenario: The ABI of the compose module
- **WHEN** the ABI of `/prism/compose/runtime` is extracted
- **THEN** it holds `public intrinsic struct State<T>`, `public intrinsic struct MutableState<T>` and `public intrinsic compose fun <T> remember(calculation: () -> T): T`, and removing the struct `State` changes the module's ABI hash

## REMOVED Requirements

### Requirement: Attached Parameters and Capture Functions in the ABI
**Reason**: `attached` and capture functions are removed; a function-reference parameter is a reference type in the ABI like any other.
**Migration**: None.

