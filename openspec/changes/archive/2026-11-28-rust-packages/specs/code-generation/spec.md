## ADDED Requirements

### Requirement: A Foreign Function Is Called Through Its Shim
An item of a Rust module MUST be an external of that module whose entry is its shim in the loaded library, called directly with the external convention ("Externals Pass Numbers at Their Width"), a `String` lent as `&String`, the address of the place holding it, and the call's location last; the shim MUST give a `String` result as a new reference and MAY raise, as its last action. A program that imports no Rust module MUST NOT look for foreign entries.

#### Scenario: A call over numbers
- **WHEN** a crate exports `pub fn add(a: i32, b: i64) -> i64` and a program prints `add(2, 40L)`
- **THEN** the shim is called with a 32-bit and a 64-bit integer and a location, and `42` is printed

#### Scenario: A lent string is not copied
- **WHEN** a program calls an exported `pub fn count(text: &str) -> usize` with a string of ASCII text under `--check-allocations`
- **THEN** the call allocates nothing and the run reports no leak

### Requirement: A Library Is Refused Unless It Matches
Before any code of a program runs, `prism run` MUST load the library, hand it the runtime table, and refuse it with `E6006`, naming the reason, when its table version is newer than the runtime's, it was built with `panic = "abort"`, or the record of an item the program was checked against differs from the one the loaded library exports.

#### Scenario: A library rebuilt behind the session
- **WHEN** a Rust test loads a library whose exported record of `greet` differs from the record the program was checked against
- **THEN** loading fails with `E6006`, saying that the library does not match the records the program was checked against
