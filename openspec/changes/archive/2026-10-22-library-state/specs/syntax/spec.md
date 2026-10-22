## REMOVED Requirements

### Requirement: Intrinsic Writable Properties
**Reason**: No writable intrinsic property remains once `MutableState<T>.value` is written in Prism; writable properties are `var` extension properties with setters (`writable-extension-properties`).
**Migration**: None.

### Requirement: Intrinsic Struct Declarations
**Reason**: The intrinsic-struct catalog held only `State` and `MutableState`, now library structs.
**Migration**: None.
