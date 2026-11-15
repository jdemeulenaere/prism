# Spec Delta: compilation-and-abi

## ADDED Requirements

### Requirement: Fact Annotations in the ABI
An exported function annotated `@Asserts` or `@TrueForNull` MUST carry that flag in its ABI entry. The ABI hash MUST cover both flags, and `prism abi` MUST print them as the annotations. No other fact about a body MUST enter the ABI: what a function's body tests is never recorded.

#### Scenario: Fact annotations change the ABI hash
- **WHEN** a library test module's `@Asserts public fun require(value: Boolean): Unit {}` loses its annotation
- **THEN** the module's ABI hash changes, `prism abi` printed `@Asserts public fun require` before the edit and `public fun require` after it, and a workspace file that relied on the fact is re-checked and reports `E4006`

#### Scenario: A body that tests its argument says nothing
- **WHEN** `lib/checks.prism` exports `public fun mustExist(s: &String?) { if (s == null) { exitProcess(1) } }`, importing `/prism/system`, and `app/main.prism` imports it and declares `fun f(s: String?): Int { mustExist(s); return s.length }`
- **THEN** the type checker emits `E4006` for `s.length`, and editing the body of `mustExist` leaves the ABI hash of `lib/checks` unchanged
