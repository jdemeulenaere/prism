## ADDED Requirements

### Requirement: Property Setters in the ABI
An exported writable extension property MUST record its setter's presence and parameter type in its ABI entry, covered by the ABI hash, and `prism abi` MUST print it as `var`. A setter's body MUST NOT be part of the ABI.

#### Scenario: A setter body is not part of the ABI
- **WHEN** `lib/count.prism` exports `public struct Counter { public var n: Int }` and `public var Counter.count: Int get() = n set(value) { n = value }`, `app/main.prism` assigns `c.count = 2`, and the setter's body becomes `{ n = value + 1 }`
- **THEN** the ABI hash of `lib/count` is unchanged, `prism abi` prints `public var Counter.count: Int`, and `app/main` is reused from the cache

#### Scenario: Adding a setter changes the ABI
- **WHEN** the exported `public val Counter.count: Int get() = n` of `lib/count.prism` becomes a `var` with a setter
- **THEN** the ABI hash of `lib/count` changes, and a file importing it is checked again
