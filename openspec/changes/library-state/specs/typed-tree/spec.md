## REMOVED Requirements

### Requirement: State Values Are Identified
**Reason**: State is library code (user direction 2026-10-21): `s.value` is a call of the library's getter or setter, typed as any property.
**Migration**: None.

### Requirement: State Built-Ins Are Identified
**Reason**: `mutableStateOf`, `value` and `update` are library functions and properties, no built-ins.
**Migration**: None.
