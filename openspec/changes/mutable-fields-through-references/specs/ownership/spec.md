## MODIFIED Requirements

### Requirement: No Mutable Top-Level State
Top-level declarations MUST be immutable: a top-level `var` MUST be rejected by the parser with `E2001`, whatever its visibility, with a message saying that mutable state belongs in locals and parameters (and, in UI code, in state handles). Top-level `val` declarations and local `var` declarations MUST be unaffected. The `var` fields of a top-level value MUST be writable through any path, as any value's are (references, "Var Fields Are Writable Through Any Path"): the binding is immutable, not the fields its type declares `var`.

#### Scenario: Top-level var rejected
- **WHEN** a file declares `var counter = 0`, `public var counter: Int = 0` or `package var counter: Int = 0` at top level
- **THEN** the parser rejects the declaration with `E2001`, pointing at `var`

#### Scenario: Top-level val and local var accepted
- **WHEN** a file declares `val LIMIT = 10` at top level and `fun f(): Int { var x = LIMIT; x = x + 1; return x }`
- **THEN** the file typechecks successfully

#### Scenario: A var field of a top-level value
- **WHEN** `struct Settings { var volume: Int }`, `val Global: Settings = Settings(1)` and `fun main() { Global.volume = 7; println(Global.volume) }` run with `--check-allocations`
- **THEN** stdout is `7`, and the exit status is 0

