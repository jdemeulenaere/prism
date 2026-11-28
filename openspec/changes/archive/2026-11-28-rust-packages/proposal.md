# Proposal: rust-packages

## Why

The owner's mandate requires that a Prism app can use Rust. The design is written (`docs/design/interop.md`, with its prior art and its ten packets) and its two prerequisites are built: the object header and runtime table (`prism-object`, `prism_rt_runtime_table`, version 2) and strings as UTF-8 objects that a `&str` can be lent from. Nothing of the Rust side exists yet. This is the design's packet 3, the first that a developer can use: call a Rust function from Prism.

It is independent of the memory-model packets in flight (it adds crates and a kind of import; it changes no convention), so it can be built beside them.

## What Changes

- **A directory with a `Cargo.toml` is a Prism module.** `import /core` in a workspace whose `core/` is a Rust crate gives the file the crate's exported items. No build file, nothing generated in the source tree.
- **`#[prism::export]` on a Rust function** over numbers, `bool`, `&str` and `String` makes it callable from Prism: the attribute emits a C shim and a metadata record that `rustc` itself type-checks. Two new crates: `prism` (what a crate depends on) and `prism-macros`.
- **The compiler reads the records from the built library** as the module's ABI, without loading it; each item has its own hash, so a Rust body edit recompiles no Prism file and a changed signature rechecks only the files that name it.
- **`prism run` builds the crates a program imports** through one generated umbrella crate in the build cache, only when the crate's fingerprint changed, loads the library, hands it the runtime table and fills the functions' slots. Cargo's errors are shown as they are.
- **Under `--watch`, a Rust edit rebuilds in the background and restarts the program** when the Prism files still check against the new records.
- **A panic in Rust does not cross**: the shim catches it and it is raised as a run-time error at the Prism call.
- **`prism bindings <directory>`** prints what Prism sees of a crate.

Not in this packet (the design's packets 4 to 9): structs, enums, collections, `Result` as exceptions, Rust objects, callbacks, traits, `async`, Rust-hosted apps, release builds.

## Capabilities

### New Capabilities

- `rust-interop`: what a Rust module is, what may be exported in this packet and how each value crosses, the binding record and its hashes, the build and its cache, the restart, what a panic becomes.

### Modified Capabilities

Written as deltas by task 1.1: `package-resolution` (a directory with a `Cargo.toml` as an import's target), `compilation-and-abi` and `build-cache` (binding records as ABIs, per-item hashes, the umbrella library's entry), `hot-reload` (a Rust edit restarts), `code-generation` (a foreign function's slot and call), `execution` (the panic's report), `system-invariants` (the zero-marker scenario: a `Cargo.toml` is Rust's file), `diagnostics`.

## Impact

- **Order.** After nothing in flight. `rust-data-and-errors` (packet 4) needs `exceptions-surface`.
- **Code.** New: `crates/prism-rust` (published as `prism`), `crates/prism-rust-macros`, `crates/prism-bindings` (the record's format, reader and hashes; the umbrella build). Changed: `prism-resolver`, `prism-pipeline`, `prism-cli` (`run`, `watch`, `bindings`), `prism-codegen` (foreign slots). New dependencies of the compiler, both already in the local registry: `object` (reading a section) and `libloading`.
- **Performance.** Nothing for a program that imports no Rust module. Bounds in `design.md` D8.
