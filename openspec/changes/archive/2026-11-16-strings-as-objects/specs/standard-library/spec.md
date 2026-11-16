# Spec Delta: standard-library

## MODIFIED Requirements

### Requirement: Values Crossing an External Call
An external's machine signature MUST be the one a Prism function of the same signature has. Number, `Bool` and `Char` parameters MUST be passed by value, each at its width (code-generation, "Externals Pass Numbers at Their Width"), and a `String` or `String?`, parameter or result, as its reference. Any other value, held in memory (structs, enums, nullables, lists, boxes, function values), and any reference MUST be passed by address, with a Prism callee's ownership. A result held in memory MUST be written through an address passed first; a `Nothing` result never returns.

#### Scenario: A string result through an address
- **WHEN** a library test module declares `external fun prism_rt_int_to_string(value: Int): String` and `public fun text(n: Int): String = prism_rt_int_to_string(n)`, and its unit is compiled
- **THEN** the external is declared with a 32-bit integer parameter and a pointer result, which matches the runtime's entry, and `text` returns the reference it is given, with no address passed for the result

#### Scenario: A borrowed string is the address of its place
- **WHEN** a library test module declares `external fun prism_rt_string_hash(text: &String): Int` and `public fun hash(s: &String): Int = prism_rt_string_hash(s)`, and its unit is compiled
- **THEN** the external is declared with one pointer parameter and a 32-bit integer result, which matches the runtime's entry: the pointer is the address of a place that holds the string's reference, as for any reference
