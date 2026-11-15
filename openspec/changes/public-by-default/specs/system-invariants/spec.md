## ADDED Requirements

### Requirement: Single File as Compilation Unit With Its Interface Read From Its Text
Any `.prism` source file MUST compile independently into native machine code. A declaration without a visibility modifier MUST be `public`, as in Kotlin. Phase 1 MUST read each declaration's type from the declaration's own text alone, and a declaration whose type is not written MUST be usable in its own file only.

#### Scenario: Default public visibility
- **WHEN** a declaration omits a visibility modifier
- **THEN** it is visible in every file of every package, as one marked `public` is; a declaration marked `private` is visible only within its declaring source file

#### Scenario: Types read from a declaration's text
- **WHEN** a declaration is used from another file
- **THEN** its parameter types are written, and its type is one that Phase 1 read from its text: a written return or value type, `Unit` for a function with a block body and no return type (user direction 2026-10-20), or the literal's type for a value initialized with a literal; a declaration with none of these is rejected at that use (`E4042`), and accepted while only its own file uses it

#### Scenario: Block-bodied functions return Unit
- **WHEN** `lib/greet.prism` declares `fun greet(name: String) { println(name) }` without a return type, and `app/main.prism` declares `import lib.greet` and calls `greet("Ada")`
- **THEN** both files check, Phase 1 records `greet` as returning `Unit` without reading its body, and the program prints `Ada`; `fun twice(x: Int) = x * 2` in `lib/greet.prism` checks too, and a call of it in `app/main.prism` is rejected with `E4042`, since its type would come from its body

## REMOVED Requirements

### Requirement: Single File as Compilation Unit and Explicit Export Boundaries
**Reason**: Its name and its scenario "Default private visibility" state the default that this change reverses, and "Explicit types on exported signatures" a rule that is now applied at the use from another file, not at the declaration (D-007).
**Migration**: Replaced by "Single File as Compilation Unit With Its Interface Read From Its Text". Its scenarios take over the fixtures, renamed: "Default public visibility" those of "Default private visibility", with `private` written where a case shows a hidden declaration; "Types read from a declaration's text" those of "Explicit types on exported signatures"; "Block-bodied functions return Unit" those of "Block-bodied exports return Unit". A program writes `private` on what it hid by omitting a modifier, and no longer needs a type on a declaration that only its own file uses.
