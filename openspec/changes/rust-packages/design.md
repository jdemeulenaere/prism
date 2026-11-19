# Design: rust-packages

## Context

**Baseline.** `main` at `4d3cc64c` (2026-11-20). The design is `docs/design/interop.md` (sections 1, 2, 5 and 6 are this packet's; read them first). What it needs is built: `prism-object` with the object header and `RUNTIME_TABLE_VERSION` 2 (`string_from_utf8`, `string_utf8` that lends a string's bytes or says it holds a lone surrogate, `string_to_utf8`), the `hold`/`unhold` entries of the leak report, function slots filled at link. `syn`, `quote`, `proc-macro2`, `object` and `libloading` are in the local cargo registry, so nothing is downloaded.

What changed since the design was written, which this packet settles: imports name files by path (`import /core/fmt`), not Kotlin packages, and a file imports each file it depends on (D-013, the user's choice of 2026-11-15).

## Goals / Non-Goals

**Goals.** `prism run` on a workspace with a Rust crate calls `greet(name)` in it. A Rust body edit recompiles no Prism file. No Prism build file. No `unsafe` and no binding written by the user. Nothing paid by a program without a Rust import.

**Non-Goals.** Everything beyond functions over numbers, `bool` and strings (packets 4 to 9 of the design). Targets other than the one the compiler runs on. Publishing the crates.

## Decisions

### D1. A Rust module is a directory with a `Cargo.toml`

An import whose path names a directory that holds a `Cargo.toml` (`import /core` with `core/Cargo.toml`) is a **Rust module**: one module per crate, holding every exported item whatever its Rust module. A `core.prism` beside `core/` wins and the directory is not looked at, as today. The crate's Cargo name is irrelevant. The zero-marker invariant holds: the `Cargo.toml` is Rust's own file and Prism adds none; `system-invariants` gains the scenario. A crate from crates.io is used through a workspace crate that depends on it.

*Compile time:* one `stat` for an import that is not a file.

### D2. The attribute is the only source of a binding

`#[prism::export]` on a `pub fn` emits a shim (`unsafe extern "C" fn`: converts the arguments, calls the function inside `catch_unwind`, writes the result through a pointer passed first, returns null or the error) and a **metadata record**, a static byte string in a section of the library, assembled by constant evaluation from trait constants so that `rustc` resolves aliases and paths. The record holds the item's Prism name (`snake_case` to `camelCase`), its signature in Prism's types, and the shim's symbol. A type the packet does not support is an error at the attribute, in cargo's output.

Types in this packet: `i8`, `i16`, `i32`, `i64`, `isize` and `usize` (as `Long`), `f32`, `f64`, `bool`, `&str` and `String` as parameters, `String` as a result, `()`.

### D3. The binding record is the module's ABI

The compiler reads the records from the built library with an object-file reader and never loads it to check. Sorted and canonical, they are the module's **binding record**. Each item has a hash of its name and signature; an importing file's check key takes the hashes of the items it names, so a body edit in Rust changes no key, a changed signature rechecks the files that name the function, and a new function rechecks none.

*Compile time:* a hash per item when a record is read; a foreign call is checked and lowered as any call.

### D4. One umbrella library, built only when a crate changed

When a program imports Rust modules, the session computes each crate's fingerprint (the files of its last dep-info, `Cargo.toml`, `Cargo.lock`, the toolchain's version, the runtime table's version). When all match the build cache, cargo is not started. Otherwise it writes a generated crate in the cache that depends by path on every Rust module of the program and builds one `cdylib` with `cargo build --offline` first and without it when that fails for a missing dependency, shows cargo's output as it is, and keeps the library under the fingerprints. A crate that does not build is an error at the import that names it.

### D5. Loading and calling

`prism run` loads the library, gives it the runtime table (the library never links the runtime), checks the record's hash against the one the Prism files were checked with, and fills each foreign function's slot with its shim. A call from Prism passes numbers by value, a string as a pointer to the Prism string that the shim lends as `&str` when its bytes are UTF-8 as stored and copies otherwise, and reads the result the shim wrote. A returned `String` becomes a new Prism string, one copy.

### D6. A panic becomes a run-time error

The shim returns the panic's message; the call site raises a run-time error of a new kind with it, at the call's location, which unwinds and is reported like any other (D-018). `rust-data-and-errors` turns it into an exception class. A crate built with `panic = "abort"` is refused at load, with the reason.

### D7. A Rust edit restarts the program

A `--watch` session watches the files of each crate's dep-info. On an edit it rebuilds in the background while the program runs; if the Prism files check against the new record it restarts the program in a fresh process with compiled Prism code from the cache, and says so; if not, it reports the errors and keeps the old program. A library is never swapped in place.

### D8. Bounds

| What | Bound |
|---|---|
| A program that imports no Rust module | no instruction added to its cold start; no `stat` beyond D1's |
| A program whose crates did not change | no cargo process; the fingerprint check under 1 ms; the library loaded and its slots filled under 2 ms |
| Reading a binding record | 2 µs an item |
| A foreign call over numbers | 12 instructions over a call of a Prism function, plus the shim |
| A `&str` argument of an ordinary string | no copy, no allocation |
| A Rust body edit | no Prism file rechecked or recompiled (a cache test) |

### D9. Tests that build Rust

The suite builds two small fixture crates once per run, into one shared target directory under `target/`, with `--offline` and the job limit of `.cargo/config.toml`, behind a lock so that parallel tests wait instead of building twice. A test that needs a compiled crate says so in its name; the rest of the suite does not start cargo.

### D10. Staging

1. Deltas. 2. `prism-rust` and `prism-rust-macros`: the attribute for D2's types, the record, a Rust test that reads its own records. 3. `prism-bindings`: the reader, the canonical record, the hashes; `prism bindings`. 4. The Rust module in the resolver and the pipeline; checking against a record (the library built by hand in the test). 5. The umbrella build and its cache (D4). 6. Loading, slots, calls, panics (D5, D6); the example `examples/rust/greet`. 7. The restart under `--watch` (D7). 8. Measurements; the guide's page.

## Risks / Trade-offs

- **The first run after a Rust edit waits for cargo.** It is Rust's cost; the fingerprint keeps every other run free of it.
- **A proc-macro adds to the user's Rust build.** `syn` is what every binding generator pays; the macro stays small.
- **Tests that start cargo are slow and heavy.** D9 bounds them; the machine's limits apply to the nested build.

## What a reviewer should attack

1. A record that disagrees with its shim: can any edit produce one that loads? (The hash check, a stale library in the cache, a crate rebuilt behind the session's back.)
2. Strings: a lone surrogate, an empty string, a string kept by Rust past the call (must not compile), non-UTF-8 never reaching `&str`.
3. A panic with a payload that is not a string; a panic while unwinding; `panic = "abort"`.
4. The cache through renames, a crate added and removed, two programs sharing a crate.
5. That a program without a Rust import does nothing new.

## Open Questions

1. Where the two crates live until they are published. Recommended: `crates/prism-rust` and `crates/prism-rust-macros` in this workspace, named `prism` and `prism-macros` in their manifests.
