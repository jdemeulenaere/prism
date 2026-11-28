# rust-interop Specification

## Purpose
Defines how Prism programs import and call Rust crates in the workspace with no Prism build files: crate discovery by `Cargo.toml`, `#[prism::export]` shims and metadata records, per-item ABI hashes, umbrella library caching, zero-copy `&str` lending, panic containment as `RustPanicException`, `prism bindings`, and background rebuilds with fresh-process restarts under `--watch`.

## Requirements

### Requirement: A Crate in the Workspace Is a Module
An import whose path names a directory holding a `Cargo.toml`, and no `.prism` file of that path, MUST give the importing file every function the crate exports with `#[prism::export]`, whatever the Rust module that declares it, with no Prism build file and nothing generated among the sources. A crate's Cargo name need not match its import path, and two crates imported by one program MUST declare distinct Cargo package and library crate names.

#### Scenario: A function called
- **WHEN** `core/src/lib.rs` has `#[prism::export] pub fn greet(name: &str) -> String { format!("Hello, {name}!") }` and `ui/main.prism` has `import /core` and prints `greet("Ada")`
- **THEN** `prism run ui/main.prism` builds the crate and prints `Hello, Ada!`

#### Scenario: A file of the same name wins
- **WHEN** `core.prism` exists beside the directory `core/`
- **THEN** `import /core` is the file, and the crate is not built

#### Scenario: Two crates with the same Cargo name
- **WHEN** a program imports `/a` and `/b`, and both crates declare the same Cargo package name or library crate name
- **THEN** `prism check` reports `E1011` naming both crate directories and the colliding name

### Requirement: A Binding Is Written Once, in Rust
The signature Prism checks a call against MUST be read from the built library's records, which the attribute emits with the shim, and the library MUST NOT be loaded to check a program. `#[prism::export]` MUST accept a `pub fn` whose parameters are `i8`, `i16`, `i32`, `i64`, `isize`, `usize`, `f32`, `f64`, `bool`, `&str` or `String` and whose result is one of them but `&str`, or `()`.

#### Scenario: A wrong argument
- **WHEN** the same program calls `greet(42)`
- **THEN** `prism check` reports the type mismatch at the call, naming `String`, without running any code of the crate

#### Scenario: An unsupported type
- **WHEN** a function exported in this packet takes a `Vec<String>`
- **THEN** the crate fails to build, with an error at the type in the exported signature that names it, which `prism check` shows as cargo wrote it

### Requirement: Rust Types Become Prism Types
An exported function MUST be seen as a `public` Prism function named in `camelCase` from its `snake_case` name, with parameters named the same way: `i8` as `Byte`, `i16` as `Short`, `i32` as `Int`, `i64`, `isize` and `usize` as `Long`, `f32` as `Float`, `f64` as `Double`, `bool` as `Boolean`, `&str` and `String` as `String`, and `()` as `Unit`.

#### Scenario: What Prism sees
- **WHEN** a crate exports `pub fn add_all(first_value: i32, second: i64, scale: f64, loud: bool) -> usize` and `pub fn shout(text: String)`, and `prism bindings core` runs
- **THEN** it prints `public fun addAll(firstValue: Int, second: Long, scale: Double, loud: Boolean): Long` and `public fun shout(text: String)`, sorted by name

#### Scenario: A value out of a Rust type's range
- **WHEN** Prism passes `-1` to a `usize` parameter
- **THEN** the call raises the Rust panic error of "A Panic Does Not Cross", whose message says that `-1` is not a `usize`

### Requirement: Strings Cross Without a Copy When They Can
A `&str` parameter MUST be lent the Prism string's bytes, without a copy or an allocation, when the string holds no lone surrogate, and a copy with U+FFFD for each lone surrogate otherwise; the lent text MUST NOT outlive the call, which `rustc` enforces. A `String` parameter MUST be a copy, and a `String` result MUST become a new Prism string.

#### Scenario: Strings round-trip
- **WHEN** a crate exports `pub fn echo(text: &str) -> String { text.to_string() }` and the program prints `echo("")`, `echo("héllo ✓")` and `echo("a" + '\uD800'.toString() + "b") == "a\uFFFDb"`
- **THEN** it prints an empty line, `héllo ✓` and `true`, the lone surrogate becoming U+FFFD

### Requirement: A Rust Edit Recompiles No Prism File Unless a Signature It Names Changed
Each exported item MUST have its own hash, over its Prism name, its parameters' names and types, its result type and its shim's symbol, and a file's key MUST take the hashes of the items whose names its text contains and no other.

#### Scenario: A body edit
- **WHEN** the body of `greet` changes and the program runs again
- **THEN** the crate is rebuilt, every Prism file is reused, and the new text is printed

#### Scenario: An unrelated new function
- **WHEN** a second function is exported that no Prism file names
- **THEN** every Prism file is reused

#### Scenario: A changed signature
- **WHEN** `greet` gains a second parameter
- **THEN** the file that calls `greet` is checked again and reports the missing argument

### Requirement: Cargo Runs Only When a Crate Changed
A run or a check whose imported crates match their fingerprint in the build cache MUST NOT start cargo. The fingerprint MUST cover each file of the library's last dep-info, each crate's `Cargo.toml` and `Cargo.lock`, the record format's version and the runtime table's version. Otherwise the compiler MUST build one library for all the program's crates and show cargo's output as cargo wrote it.

#### Scenario: A second run
- **WHEN** the program runs twice without an edit
- **THEN** the second run starts no cargo process

#### Scenario: A crate that does not build
- **WHEN** `core/src/lib.rs` holds a Rust error
- **THEN** `prism check ui/main.prism` shows cargo's error and reports `E1011` at `import /core`

### Requirement: A Panic Does Not Cross
A panic in an exported function MUST be caught by its shim and raised at the Prism call as a run-time error with the panic's message, so that nothing unwinds across the boundary.

#### Scenario: A panic in main
- **WHEN** `main` calls an exported function that panics with `no such user`
- **THEN** stderr is `panic: RustPanicException: no such user` and the location of the call, and the run ends with status 101 and no other output of Rust's

#### Scenario: A panic in a click handler
- **WHEN** an event handler calls an exported function that panics with `no such user`
- **THEN** the error is reported with that message as uncaught in an event handler, and the app goes on

### Requirement: Printing a Rust Module
`prism bindings <directory>` MUST build the crate in `<directory>` if its fingerprint changed and print each exported function as the Prism declaration a file that imports the directory sees, without a body, one per line, sorted by name.

#### Scenario: The bindings of a crate
- **WHEN** `prism bindings core` runs on the crate of "A function called"
- **THEN** stdout is exactly `public fun greet(name: String): String` and a newline
