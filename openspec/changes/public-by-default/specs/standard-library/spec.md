## ADDED Requirements

### Requirement: Library Declarations Write Their Visibility
Every top-level declaration of the bundled library MUST write its visibility modifier, `public`, `internal` or `private`, a drop or clone hook apart, so that nothing of the library becomes visible to programs by omission.

#### Scenario: The library's modifiers are checked
- **WHEN** `cargo test -p prism-cli --test library_tests` runs
- **THEN** it fails for any top-level declaration of a file of `library/` that has no visibility modifier and is not a hook, naming the file and the declaration

## MODIFIED Requirements

### Requirement: Values Crossing an External Call
An external's machine signature MUST be the one a Prism function of the same signature has. `Int`, `Double`, `Bool` and `Char` parameters MUST be passed by value. Any other value, held in memory (strings, structs, enums, nullables, lists, boxes, function values), and any reference MUST be passed by address, with the ownership a Prism callee would take. A result held in memory MUST be written through an address passed first, and a `Nothing` result means the function never returns.

#### Scenario: A string result through an address
- **WHEN** a library test module declares `private external fun prism_rt_int_to_string(value: Int): String` and `public fun text(n: Int): String = prism_rt_int_to_string(n)`, and its unit is compiled
- **THEN** the external is declared with an address parameter followed by a 64-bit integer and no result, which matches the runtime's entry, and `text` passes the address of its own result first

### Requirement: External Declarations Are Restricted
An external MUST NOT be `public` (which it is when it writes no modifier), generic, an extension or `compose`, MUST NOT have default values, and MUST NOT return a type holding a reference. Each such declaration MUST be rejected with `E4029` (`InvalidLibraryDeclaration`), naming the rule it breaks.

#### Scenario: Externals that cannot be declared
- **WHEN** a library test module declares `public external fun prism_rt_a(): Int`, `private external fun <T> prism_rt_b(x: T)`, `private external fun Int.prism_rt_c()`, `private external fun prism_rt_d(n: Int = 0)`, `private external fun prism_rt_e(s: &String): &Int` and `external fun prism_rt_f(): Int`
- **THEN** the type checker emits `E4029` for each of the six, naming the rule each breaks: the last, without a modifier, is public as the first is
