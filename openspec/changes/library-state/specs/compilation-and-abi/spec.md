## ADDED Requirements

### Requirement: Caller Tracking in the ABI
An exported function or property accessor annotated `@TrackCaller` MUST record it in its ABI entry, covered by the ABI hash, so that callers in other files pass the hidden location argument.

#### Scenario: Adding caller tracking changes the ABI
- **WHEN** a library test module's exported `public fun f(): Int` gains `@TrackCaller`
- **THEN** the module's ABI hash changes, and `prism abi` prints `@TrackCaller` before the declaration

## REMOVED Requirements

### Requirement: Intrinsic Structs in the ABI
**Reason**: `intrinsic struct` is removed.
**Migration**: None.
