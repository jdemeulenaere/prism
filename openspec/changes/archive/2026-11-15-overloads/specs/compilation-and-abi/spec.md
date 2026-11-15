# Spec Delta: compilation-and-abi

## ADDED Requirements

### Requirement: Overloads in the ABI
Phase 1 MUST record each exported function of an overloaded name as its own entry, identified by its name, receiver, context and written parameter types. The ABI hash MUST order the entries of one name by their parameter types, so that reordering overloads never changes it, and `prism abi` MUST print each overload. A private overload MUST NOT be in the ABI, nor change the entry or the symbol of an exported function of its name.

#### Scenario: Overloads recorded and ordered
- **WHEN** `lib/geo.prism` exports `public fun area(r: Double): Double = r` and `public fun area(w: Double, h: Double): Double = w`, and the two declarations are swapped
- **THEN** the ABI records two functions named `area`, `prism abi` prints both, and the ABI hash is the same in both orders

#### Scenario: Adding an overload changes the hash
- **WHEN** `lib/geo.prism` gains `public fun area(side: Int): Int = side`
- **THEN** its ABI hash changes, and a file that calls `area` is re-checked

#### Scenario: A private overload stays out
- **WHEN** `lib/geo.prism` exports `public fun area(r: Double): Double = r` and gains the private `fun area(s: &String): Double = 0.0`
- **THEN** its ABI hash is unchanged, and a file importing it that calls `area("x")` reports `E4004` for the one function it can see
