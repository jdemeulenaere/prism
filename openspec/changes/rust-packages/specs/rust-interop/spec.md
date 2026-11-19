## ADDED Requirements

### Requirement: A Crate in the Workspace Is a Module
An import whose path names a directory holding a `Cargo.toml` MUST give the importing file every item the crate exports with `#[prism::export]`, with no Prism build file and nothing generated among the sources.

#### Scenario: A function called
- **WHEN** `core/src/lib.rs` has `#[prism::export] pub fn greet(name: &str) -> String { format!("Hello, {name}!") }` and `ui/main.prism` has `import /core` and prints `greet("Ada")`
- **THEN** `prism run ui/main.prism` builds the crate and prints `Hello, Ada!`

#### Scenario: A file of the same name wins
- **WHEN** `core.prism` exists beside the directory `core/`
- **THEN** `import /core` is the file, and the crate is not built

### Requirement: A Binding Is Written Once, in Rust
The signature Prism checks a call against MUST be read from the built library's records, which the attribute emits with the shim, and the library MUST NOT be loaded to check a program.

#### Scenario: A wrong argument
- **WHEN** the same program calls `greet(42)`
- **THEN** `prism check` reports the type mismatch at the call, naming `String`, without running any code of the crate

#### Scenario: An unsupported type
- **WHEN** a function exported in this packet takes a `Vec<String>`
- **THEN** the crate fails to build, with an error at the attribute that names the type

### Requirement: A Rust Edit Recompiles No Prism File Unless a Signature It Names Changed
Each exported item MUST have its own hash, and a file's key MUST take the hashes of the items it names and no other.

#### Scenario: A body edit
- **WHEN** the body of `greet` changes and the program runs again
- **THEN** the crate is rebuilt, every Prism file is reused, and the new text is printed

#### Scenario: An unrelated new function
- **WHEN** a second function is exported that no Prism file names
- **THEN** every Prism file is reused

### Requirement: Cargo Runs Only When a Crate Changed
A run whose imported crates match their fingerprints in the build cache MUST NOT start cargo.

#### Scenario: A second run
- **WHEN** the program runs twice without an edit
- **THEN** the second run starts no cargo process

### Requirement: A Panic Does Not Cross
A panic in an exported function MUST be caught by its shim and raised at the Prism call as a run-time error with the panic's message.

#### Scenario: A panic in a click handler
- **WHEN** an event handler calls an exported function that panics with `no such user`
- **THEN** the error is reported with that message as uncaught in an event handler, and the app goes on
