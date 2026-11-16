# Proposal: precompiled-library

## Why

A cold `prism run` (no cache entry: a fresh machine, CI, every test case, every new build of the compiler) checks and generates the code of every bundled library file the program reaches. Measured on `main` at `a92dc0e0`, that is **two thirds of the todo app's cold start** (426 of 632 M instructions on the compiling thread, about 31 to 36 of 46 to 53 ms), and more as programs reach more of the library: a UI program that builds one `mutableListOf` costs +25%, one with a map and a set +82%. Gate 3 asks for a first frame within 50 ms of a cold JIT start, and `kotlin-collections`' switch, which makes every program load `ArrayList`, is blocked on this cost (its D19, owner's decision 8). The library is the same for every program, so it should be built once, when the compiler is built.

## What Changes

- **The compiler ships its library compiled.** `cargo build` builds, beside the `prism` executable it already builds, the outputs of every bundled library file for the build machine's target: its ABI and ABI hash, its summary, its generic records and its code unit, the same relocatable artifact the build cache stores. They are embedded in `prism`, as the library's sources already are. No other tool, no network, no step after `cargo build`.
- **A program takes the library files it reaches from them.** A run or a check takes a reached library file's ABI, summary, records and code from the precompiled library, without parsing, checking or compiling it, and without reading or writing the build cache for it. It compiles a library file as today only when the precompiled entry is not the one for its inputs: a library file whose source differs (a test library), or one of whose imports is not taken from the precompiled library, or a different target identity.
- **What stays per program:** the program's own files, and the instances of generic library functions at the program's type arguments (5% of the todo app's cold start; removed by stage 6, `generic-functions-once`, which this change does not anticipate). They are cached in the user's cache as today.
- `--explain-cache` shows a library file served this way as `  precompiled <path>`.
- **Measured effect** (simulated with today's cache, D5): the todo app's cold start from 619 M instructions and 42 to 46 ms to about 220 M and 16 ms; the list, map and set program from 1,124 M to about 265 M; the bounds are set in `example-apps` and checked by a release timing test.
- **The pipeline moves out of `prism-cli`** into a library crate the build script can call (`prism-pipeline`), and a leaf crate holds the image (`prism-library-image`). No change to what users write.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `standard-library`: the executable ships the library precompiled; library files are compiled when the compiler is built, and a program parses and compiles none it can take from there; the shipped library matches its sources; a library that does not compile leaves its files out.
- `compilation-and-abi`: when a precompiled library file may be used for a program (its source, its imports, the target identity).
- `build-cache`: precompiled library files bypass the cache; `--explain-cache` lines; the library's check and unit entries (and the program's library entry) only for library files the precompiled library does not serve.
- `hot-reload`: library files are never watched or reloaded, the precompiled ones included.
- `example-apps`: the cold first frame's target and the cold start's bounds in instructions.

## Impact

- New crates `crates/prism-pipeline` (the per-file pipeline, moved from `crates/prism-cli/src/workspace.rs`, `library_index.rs`, `unwritten_members.rs` and parts of `plan.rs`, plus the image's format and builder) and `crates/prism-library-image` (a build script and one static). `crates/prism-cli/src/run.rs` and `workspace.rs` take library files from the image; `cache.rs`'s library entry serves only the rest.
- Workspace `Cargo.toml`: two members and `[profile.release.build-override] opt-level = 3`, so that the build script and `prism` share one compiled copy of the compiler crates.
- `prism` grows by about 1.5 MB (16.4 MB release today). `cargo build` reruns the build script when a library file or a compiler crate changes: about 0.1 s of compiling in release and 0.45 s in debug, plus a link of the build script.
- Tests: the fixture suite's 1,649 executable cases each run on a cache of their own and compile their library files today; they stop doing so (a todo-sized UI case in debug from about 240 to 80 ms). `cache_tests.rs` asserts library lines as `checked` or `reused` in 26 places; they become `precompiled`, and the tests of the library entry move to a test library.
- `kotlin-collections` group 5 is unblocked at this change's first stopping point; `lazy-library-bodies` is withdrawn from `ROADMAP.md`.
- No invariant of `AGENTS.md` §2 changes (design, "Invariants").
