# Spec Delta: compilation-and-abi

## ADDED Requirements

### Requirement: Inline Modifiers in the ABI
Phase 1 MUST record whether an exported function or member is `inline`, and whether each parameter of an exported `inline` function is `noinline` or `crossinline`, and the ABI hash MUST cover them, so an importer obtains the modifiers the exporter declared and is re-checked when one changes.

#### Scenario: Inline modifiers round-trip
- **WHEN** `lib/ops.prism` exports `public inline fun run(f: () -> Unit, noinline keep: () -> Unit, crossinline body: () -> Unit)`
- **THEN** `prism abi lib/ops.prism` prints `public inline fun run(f: () -> Unit, noinline keep: () -> Unit, crossinline body: () -> Unit)`, and adding or removing `inline`, `noinline` or `crossinline` changes the file's ABI hash

## REMOVED Requirements

### Requirement: Escaping Parameters in the ABI
**Reason**: `escaping` leaves the language (`shared-function-values` D-025): every function parameter that is not an inline parameter may be kept, so no escaping flag exists in the ABI.
**Migration**: Remove `escaping` from declarations; use `inline` / `noinline` / `crossinline` instead.
