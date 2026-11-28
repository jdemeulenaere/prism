# Design: rust-packages

## Context

**Baseline.** `main` at `4d3cc64c` (2026-11-20). The design is `docs/design/interop.md` (sections 1, 2, 5 and 6 are this packet's; read them first). What it needs is built: `prism-object` with the object header and `RUNTIME_TABLE_VERSION` 2 (`string_from_utf8`, `string_utf8` that lends a string's bytes or says it holds a lone surrogate, `string_to_utf8`), the `hold`/`unhold` entries of the leak report, function slots filled at link. `syn`, `quote`, `proc-macro2`, `object` and `libloading` are in the local cargo registry, so nothing is downloaded.

What changed since the design was written, which this packet settles: imports name files by path (`import /core/fmt`), not Kotlin packages, and a file imports each file it depends on (D-013, the user's choice of 2026-11-15).

## Goals / Non-Goals

**Goals.** `prism run` on a workspace with a Rust crate calls `greet(name)` in it. A Rust body edit recompiles no Prism file. No Prism build file. No `unsafe` and no binding written by the user. Nothing paid by a program without a Rust import.

**Non-Goals.** Everything beyond functions over numbers, `bool` and strings (packets 4 to 9 of the design). Targets other than the one the compiler runs on. Publishing the crates.

## Decisions

### D1. A Rust module is a directory with a `Cargo.toml`

An import whose path names a directory that holds a `Cargo.toml` (`import /core` with `core/Cargo.toml`) is a **Rust module**: one module per crate, holding every exported item whatever its Rust module. A `core.prism` beside `core/` wins and the directory is not looked at, as today. A crate's Cargo name need not match its import path, though two crates imported by one program must declare distinct Cargo names (D23). The zero-marker invariant holds: the `Cargo.toml` is Rust's own file and Prism adds none; `system-invariants` gains the scenario. A crate from crates.io is used through a workspace crate that depends on it.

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
| A program that imports no Rust module | no instruction added; no `stat` beyond D1's | no new code runs. After D20 and the registry's flag: `prism --version` 35.97 to 36.20 M against main's 36.00 to 36.05 M (fewest of five, the two binaries interleaved); todo run directly, 222.10 to 222.11 M against main's 222.03 to 222.21 M. The benchmark run back to back on `main` and on the head: println 41.6 and 41.7 M, todo 216.7 and 217.0 M (an open miss either way), list 220.4 and 220.7 M, map-set 242.4 and 242.6 M: within 0.15 %, which the direct comparisons put in the noise |
| A program whose crates did not change | no cargo process; the fingerprint check under 1 ms; the library loaded and its slots filled under 2 ms |
| Reading a binding record | 2 µs an item |
| A foreign call over numbers | 12 instructions over a Prism call, plus the shim | 16.0 instructions over a call of the same function in Prism (24 a call), of which the shim is 8 (two counts, the add, the return; the catch costs nothing on the way out): about 8 for the wrapper and the location (`a_foreign_call_costs_little_more_than_a_prism_call_with_a_compiled_crate`, ignored, release). Before D21: about 500 a call |
| A `&str` argument of an ordinary string | no copy, no allocation |
| A Rust body edit | no Prism file rechecked or recompiled (a cache test) |

### D9. Tests that build Rust

The suite builds two small fixture crates once per run, into one shared target directory under `target/`, with `--offline` and the job limit of `.cargo/config.toml`, behind a lock so that parallel tests wait instead of building twice. A test that needs a compiled crate says so in its name; the rest of the suite does not start cargo.

### D10. Staging

1. Deltas. 2. `prism-rust` and `prism-rust-macros`: the attribute for D2's types, the record, a Rust test that reads its own records. 3. `prism-bindings`: the reader, the canonical record, the hashes; `prism bindings`. 4. The Rust module in the resolver and the pipeline; checking against a record (the library built by hand in the test). 5. The umbrella build and its cache (D4). 6. Loading, slots, calls, panics (D5, D6); the example `examples/rust/greet`. 7. The restart under `--watch` (D7). 8. Measurements; the guide's page.

### Decisions of the apply

The design left these open; each was decided by its principles during the apply.

**D11. A Rust module is a generated Prism file.** The resolver gives the module a node of a new origin (`SourceOrigin::Rust`) whose source is generated from the binding record: per item, `@TrackCaller private external fun <shim>(…): R` and `@TrackCaller public fun <name>(…): R = <shim>(…)`. It is checked, hashed, cached and compiled as any file, with the library's permissions for `external` and annotations (it is the compiler's text, never the user's), and is never written to disk. The wrapper gives the item a slot like any function (function values, reloads), and `@TrackCaller` gives the shim the location of the Prism call. *Cost:* one small unit per crate, checked and compiled once and then cached; per call, the wrapper's frame (measured in D8's table). *Rejected:* a `FileAbi` built from the record without source (a second path through Phase 1, Phase 2 and the cache for one kind of module); calling the shim from the importer (an external would have to be public across files, a rule the library relies on, and a call site would need its own raise path).

**D12. The shim follows the external convention and raises as its last action.** The shim's C signature is the one an `external fun` of its Prism signature has: numbers at their width, `Boolean` as a byte, a `String` parameter lent by the address of the place holding it (D18), a `String` result as a new reference, the call's location last. A panic is caught by `catch_unwind`, its message made a Prism string, every Rust value of the shim dropped, and then the shim calls the runtime table's new `raise_foreign_panic` (version 3), which unwinds like any runtime entry that raises last (D9 of `error-unwinding`): no Rust frame that holds anything is left by the raise. So a foreign function is an entry the backend looks up like a runtime one, registered by the CLI (`prism_codegen::register_foreign_functions`) after the static tables and consulted only when they miss. *Rejected:* the design's result pointer and error return (D5), which needs a new call shape, a test and a cold block at each call site, for a convention that `error-unwinding` replaced.

**D13. The record's format.** A record is `PRB` and a version byte (1), a little-endian `u16` length of the rest, then the item's Rust name, Prism name and shim symbol (each a `u8` length and UTF-8 bytes), the parameter count, each parameter's Prism name and type code, and the result's type code (0 `Unit`, 1 `Byte`, 2 `Short`, 3 `Int`, 4 `Long`, 5 `Float`, 6 `Double`, 7 `Boolean`, 8 `String`). The macro writes every string itself and takes each type code from the conversion trait's constant (`<T as prism::__private::Parameter>::TYPE`), so `rustc` resolves aliases; the array's length is a literal the macro computes, and a `const fn` assembles it. The record is a `#[used]`, exported (`#[unsafe(no_mangle)]`) static in the section `__DATA,prism_meta` on Mach-O, which keeps it from dead stripping; on ELF the same static in `prism_meta` is kept by its export (`--gc-sections` keeps exported symbols), which is all ELF needs. The reader walks the section, skipping zero padding between records. *Cost:* reading a 1,000-item section is linear (D8).

**D14. The section is read by hand.** Mach-O's segment commands and ELF's section headers are read by about sixty lines of `prism-bindings`, so the compiler gains no `object` dependency (its default features bring compression crates); `libloading` (already in `Cargo.lock`) loads the library.

**D15. The fingerprint and the cache's layout.** Under `<rust-build>/` (`PRISM_RUST_BUILD`, else `rust/` of the cache directory, the default one when the cache is off): `target/`, one cargo target directory shared by every program; and one `umbrella-<hash>/` per set of crates (the hash of their sorted absolute paths), holding the generated `Cargo.toml` and `src/lib.rs`, the library copied under its content hash, and a `state` file. The state holds the fingerprint (each file of the library's dep-info and each crate's `Cargo.toml` and `Cargo.lock`, with its size and modification time; the record format's and the table's versions) and the records. A check stats those files and compares; it starts no process. The toolchain's identity is stamped like the sources (corrected after review): the `rustc` that `RUSTC` or `PATH` names, and under rustup its `settings.toml` and its `toolchains` directory, which an install or update rewrites, plus a crate's `rust-toolchain.toml` or `rust-toolchain`; asking `rustc -V` would start a process on every run, and a library built by one toolchain is not loaded after the toolchain changed (state format 2). Not covered: `RUSTUP_TOOLCHAIN` set in the environment of one run only. Before spawning cargo, the builder snapshots known input stamps (previous dep-info, crate manifests, `build.rs`, `src/**/*.rs`, and toolchain inputs), removes any stale `state` file, and writes+stats a sentinel file to record a filesystem pre-build timestamp (`build_start`); after cargo finishes it records a post-build sentinel timestamp (`build_end`). `state` is written only when every non-umbrella, non-target input has `modified < build_start` and matches its pre-build `(size, modified)` stamp (so neither mid-build edits nor future-mtime files poison the cache). Separately, `dirty_during_build` is set only when a non-generated input changed relative to `pre_stamps` or has `modified` within `[build_start, build_end]`, so untouched future-mtime files skip caching without triggering an infinite `--watch` rebuild/restart loop.

**D16. The load check.** At load the CLI resolves each item's shim and its record's exported static by symbol and compares the static's bytes with the record the program was checked against: a library rebuilt behind the session is refused (`E6006`) without reading the file again. The library's `prism_library_init` receives the runtime table and returns what it was built with: table version, layout version, record version and whether it unwinds.

**D17. The panic's report.** `RustPanicException: <message>`, Kotlin's form for the exception class that `rust-data-and-errors` makes, located at the Prism call. Rust's location is not printed: a path dependency's `file!()` is absolute, and the Prism location is the one the program can act on. The `prism` crate installs a panic hook in its library (whose `std` is its own) that writes nothing.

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

1. Where the two crates live until they are published. **Settled by the apply:** `crates/prism-rust` and `crates/prism-rust-macros`, workspace members, packages `prism` and `prism-macros`. The package name `prism` does not collide with the binary `prism` of `prism-cli` (a library and a binary of two packages write different files), so users write `prism = { path = ".../crates/prism-rust" }`.
2. ~~The cold start of every program grew by about 1.6 M instructions.~~ Found and removed (D20).

## What the apply changed

Built (groups 1 to 8):

- `crates/prism-rust` (`prism`): the conversion traits with their record constants (`Parameter`, `Return`), `catch` and `finish`, the record's `const fn`, the runtime table's handle and `prism_library_init`, the quiet panic hook. `crates/prism-rust-macros` (`prism-macros`): `#[export]`, about 230 lines. `crates/prism-bindings`: the section reader (Mach-O and ELF by hand), the records, the per-item hashes, the generated Prism source, `umbrella.rs` (the build under a fingerprint and `BuiltLibrary::watch_inputs`), and `spawn.rs` (`run` and `replace_process` via `dlsym`). `prism-object::foreign`: the format's constants, the type codes, `LibraryInfo`. The runtime table's version 3 (`raise_foreign_panic`) and the run-time error kind `RustPanic`.
- The resolver's crate directory (one more `stat`, only for an import that names no file), `SourceOrigin::Rust`, `SourceNode::rust_items`, the provider interface (`install_rust_modules`, one stored reference); `E1011` and `E6006`; the CLI's provider, `rust::load`, `prism bindings`; the backend's registry of foreign entries, consulted after the runtime's tables miss; `--watch` background Rust rebuilds and fresh-process restarts (`watch.rs`, `windows.rs`); and the guide page `docs/guide/calling-rust.md` (linked from `docs/guide/prism-for-kotlin-developers.md`).

**D18. Strings are lent to the shim by address (`&String`).** Found while testing: an external's `String` parameter is owned, as for any external (the library lends strings to the runtime with `&String`), so the generated wrapper retained each string argument and the shim never released it, a leak the allocation check caught. The generated external declares `&String`, the shim reads the reference from the place it is given, and a string argument costs no count at all. `prism bindings` and importing files still see `String`.

**D19. Tests that start cargo** (D9). `crates/prism-cli/tests/rust_modules.rs` (25 tests: 24 run by default, 22 of them named `..._with_a_compiled_crate`, plus 1 ignored call-cost benchmark; 9 end-to-end `--watch` tests) builds through `<target>/tmp/prism-rust-tests`, shared by every test and run; the two fixture crates are `examples/rust/greet/core` and `crates/prism-cli/tests/rust/echo/core` (edition 2024, which checks the expansion under the newer edition's `unsafe` attributes). Cargo's own lock on its target directory makes parallel tests wait for one build instead of building twice; the nested cargo runs `--offline`, from the generated crate's directory under `target/`, so the repository's `.cargo/config.toml` limits its jobs. A test that edits a crate copies it to a directory of a fixed name (`target/tmp/rust-modules-<test>`), so cargo reuses what it compiled for it and the shared directory does not grow with each run. Cost on this machine: about 4.5 to 5.0 s for the full 23-test file when warm, about 6 s from an empty build directory (`syn` and the `prism` crates compiled once); the in-process sweeps of `examples/` skip `examples/rust`. Found: `fs::copy` keeps a file's modification time, older than what cargo built from the last copy, and cargo then judges the copy fresh; the tests write their copies instead.

**D20. Nothing of the build or the loader is bound at launch.** The 1.6 M instructions every program had gained at launch were found by bisection: absent at the commit of the Rust crates, present at the commit of the CLI; present with the provider's installation and the loading removed; gone when the umbrella build was stripped, and then when only its `std::process::Command` was. Linking `Command` costs an executable about 1.25 M instructions at every launch on macOS whether it starts a process or not (a Rust program that references `Command::new(..).status()` behind a condition never true: 16.5 M against 14.8 M), and importing `posix_spawnp`, `waitpid` and the file actions directly cost the rest, about 0.45 M (each import is bound at launch). So cargo is started by `prism-bindings::spawn`, which resolves those functions with `dlsym` at the first spawn, runs cargo in the generated crate's directory with its output in a file there, and waits; process restarts under `--watch` (`replace_process`) resolve `execv` with `dlsym` the same way; and the library is loaded with `dlopen` and `dlsym` declared directly (their imports cost nothing measurable), so `libloading` is no longer a dependency. The loader's `unsafe` is three calls, commented with what each relies on; `spawn` has unit tests of its directory, environment, output, status and `replace_process`.

**D21. The shim's path costs eight instructions.** Measured first at about 500 instructions a call: the shims are compiled in the user's crate at its profile, unoptimized; the conversions of the `prism` crate were not inlined across crates; and the panic hook's count was a thread-local, a call of the platform's lookup twice per call on macOS. Now the generated crate builds its library at `opt-level = 1` (it is the root, so its `[profile.dev]` is the one cargo applies; the user's crates compile a little slower, once per edit); `catch`, `finish` and every conversion are `#[inline(always)]`, the panic's path an out-of-line cold function; the count is one process-wide atomic, which is the program thread's because generated code runs on one thread at a time, so only a panic on another thread of the library during a call loses Rust's own report.

**D22. `--watch` restarts replace the process with lazy `execv`.** On a Rust file edit (content-hash filtered against `BuiltLibrary::watch_inputs()`, which excludes the umbrella cache directory, target directory and toolchain entries; falling back to `Cargo.toml` and recursive `src/` watching while a build is failing so creating a missing `mod` file such as `src/extra.rs` triggers recovery), `WatchSession` runs `rust::build_library` on a background thread while the running program continues, coalesces overlapping edits, and queues a follow-up rebuild immediately if an edit landed during the build (`dirty_during_build`). When the build finishes, Prism files are checked against the new binding record through a thread-local `with_prebuilt` override without touching the running program's loaded foreign shims or loading a second library in place; if checking fails, errors are reported and the old program keeps running. If checking succeeds and a different library is already loaded, the session stops any running program cleanly, flushes output, prints `watch: rebuilt the Rust library; restarting`, shuts down the window server if active, and calls `prism_bindings::spawn::replace_process` (`execv`) on the main thread with the original arguments. Re-execing preserves the PID, stdio pipes, Ctrl-C signal handling and working directory, leaves zero orphan processes, never swaps a `cdylib` in place, and adds zero dynamic imports at launch. Because `--edits` runs an in-process scripted session that cannot survive `execv`, an edit script that switches or adds a Rust library after one is already loaded stops cleanly and exits with status 1 and a clear message rather than silently ignoring the restart.

**D23. Imported crates must declare distinct Cargo names.** A crate's Cargo package or library name need not match its Prism import path, but two crates imported by the same program share one umbrella Cargo workspace and attribute exported items by `CARGO_CRATE_NAME` in shim symbols. `RustBuild::library` therefore rejects two crates in the same program that declare the same Cargo package name or normalized library crate name (for example `foo-bar` and `foo_bar`) before starting cargo, reporting `E1011` naming both crate directories and the colliding name instead of silently misattributing exports.

**D8's table, measured** (release build, this machine):

| What | Bound | Measured |
|---|---|---|
| A program that imports no Rust module | no instruction added; no `stat` beyond D1's | no new code runs. Interleaved against `main` (`49c11b53`) after task 7.1 (`d7699792`): identical 246 dynamic symbols (`nm -u` diff empty); `prism --version` fewest of five 36.08 M against `main`'s 36.06 M (within noise). `cold_start_timing`: `println` 43.7 M (bound 45.0 M), `map-set` 238.3 M (bound 250.0 M), `list` 216.4 M, `todo-warm` 88.9 M, `todo` 212.1 M (known open miss on `main`, bound 207.0 M) |
| A program whose crates did not change | no cargo process; fingerprint under 1 ms; load and slots under 2 ms | no cargo (a test). `examples/rust/greet` without the check cache: resolve 0.44 to 0.52 ms (a program without a crate: 0.47 ms), so the fingerprint check, the records' decoding and the generated source's parse are lost in the noise; 1.8 to 1.96 ms to `main` against 1.17 ms, which covers compiling the module's unit (cached otherwise), `dlopen`, the initialization and the record comparison: under 2 ms |
| Reading a binding record | 2 µs an item | 1.0 µs an item at 1,000 items, 1.6 at 100, with the sort and the generated source (an ignored test of `prism-bindings`) |
| A foreign call over numbers | 12 instructions over a Prism call, plus the shim | 16.0 instructions over a call of the same function in Prism (24 a call), of which the shim is 8 (two counts, the add, the return; the catch costs nothing on the way out): about 8 for the wrapper and the location (`a_foreign_call_costs_little_more_than_a_prism_call_with_a_compiled_crate`, ignored, release). Before D21: about 500 a call |
| A `&str` argument of an ordinary string | no copy, no allocation | no count, no copy, no allocation (D18; `string_utf8` lends the bytes) |
| A Rust body edit | no Prism file rechecked or recompiled | tested both across runs (`rust_edits_recheck_only_what_they_name_with_a_compiled_crate`) and across a `--watch` restart (`a_rust_body_edit_restarts_watch_without_recompiling_prism_with_a_compiled_crate`) |

`compile_timing` (release, `PRISM_ASSERT_TIMING=1`, at `d7699792`): zero shapes over their bound in instructions across all 6 tests (`instances_are_collected_in_linear_time`, `library_imports_cost_per_file`, `member_files_cost_per_file`, `programs_of_many_files_compile_in_linear_time`, `the_precompiled_library_loads_in_linear_time` all passed; in `every_stage_compiles_in_linear_time`, 7 shapes missed in wall time only under concurrent machine load—`closures-kept-past-blocks` borrow x4.66, `data-classes` mir x4.61, `sealed-whens` mir x4.64, `sealed-subtypes` mir x4.70, `deep-hierarchies` mir x4.63, `word-coercions` mir x4.64, `generic-overrides` type x4.65—all linear in instructions). No shape was added: the new work runs only for a crate, once per module, and is linear (the record's test above).

Not verified: ELF (the reader has a unit test of a hand-built file, nothing was built on Linux).
