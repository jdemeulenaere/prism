# Design: precompiled-library

## Context

Measured on `main` at `a92dc0e0` (2026-11-16), release build, on the machine the agents share, while other agents' builds ran (load averages 7 to 15): every figure in instructions is the compiling thread's (`PRISM_INSTRUCTION_STATS=1`), which load does not move; times are given beside them for scale and were not taken on an idle machine. `kotlin-collections` (groups 3 and 4) and `data-enum-sealed` (groups 1 to 3) are on that commit; both add library files while this packet is applied.

How a run starts today (`crates/prism-cli/src/run.rs`, `build_program`): the resolver builds the graph and parses every reached file (library modules once per process, `parse_library_module`); `extract_abis` runs Phase 1 for every node; then each file's code comes from its unit entry, from the program's library entry, or from Phase 2 (type check, MIR, borrow check, compose transform, summary), the backend's support check and code generation (lowering, Cranelift); instances are planned from summaries and built from records; everything is defined in one JIT module and linked.

Two facts make this change possible now:

- **A library file's outputs do not depend on the program.** Its check key is its module path, its source, its imports' ABI hashes and the compiler; its unit key adds the target (`build-cache`). Since D-016 no unit holds another file's layout, and since D-020 a generic class is compiled once in its own unit. The cache already shares library units between workspaces; the precompiled library is that sharing moved to the compiler's build.
- **The library requests no instance at a concrete type.** A program importing all 104 library files with an empty `main` plans no instance. Every instance is requested by a program's own code, at its own type arguments.

The probes (scratch, not committed; task 1.2 turns them into `cold_start_timing.rs`): the todo app as it is (`todo`); the todo app whose `main` first builds `mutableListOf(1, 2, 3)` (`list`), the probe of `kotlin-collections` 4.7; the same with `mutableMapOf(Pair("a", 1))`, `put`, `mutableSetOf("x")` and `add` (`map-set`); a file whose `main` prints one string (`println`); a file importing every library file with an empty `main` (`everything`).

## Goals / Non-Goals

**Goals:** a cold start (no cache entry) parses, checks and compiles no library file it can take from the compiler; the todo app's cold first frame well inside gate 3's 50 ms, with bounds in instructions that a test holds; `cargo build` alone builds it; a precompiled library that does not match `library/` can never be used.

**Non-Goals (scope cuts):** no compiling of bodies at their first call (`lazy-library-bodies` is withdrawn, D2); no stage 6 (`generic-functions-once`) and no precompiled instances (D7); no `prism build` (D13 only checks that this work is not redone for it); no distribution or packaging beyond what this repository's own `cargo build` needs: a `prism` copied to a machine with other CPU features compiles its library as today (D6); no cross-compiled `prism` (the build script runs on the build machine and builds for it); the backend's support check's own cost (a finding, below) is not addressed here.

## Decisions

### D1. Where a cold start goes (measured)

An instrumented build (throwaway) counted the instructions of each stage per kind of code, fewest of five runs (`PRISM_CACHE=off`); the instrumentation adds about 2% (632 M against 619 M uninstrumented for the todo app). M instructions:

| todo app (632 M, 46 to 53 ms) | library units | library generics' instances | app files (3) | program |
|---|---|---|---|---|
| process start before Rust's `main` (dynamic loader, frameworks) | | | | 39.8 |
| parse (resolve) | 11.1 | | 1.0 | 6.4 resolve |
| Phase 1 (ABIs, headers, definitions) | 10.9 | | 0.5 | 1.7 member scope |
| type check | 57.5 | | 7.2 | |
| MIR | 15.2 | | 3.1 | |
| borrow check | 42.4 | | 9.2 | |
| compose transform | 3.6 | | 1.9 | |
| summary and records | 2.1 | | 1.2 | |
| backend support check | 73.4 | | 7.6 | |
| instance building | | 2.4 | | |
| lowering | 57.6 | 7.3 | 13.1 | |
| Cranelift | 149.3 | 19.1 | 47.1 | |
| artifacts | 3.0 | 0.6 | 0.9 | |
| keys, link, the JIT module | | | | 14.3 |
| **total** | **426.1 (67%)** | **29.4 (5%)** | **93.3 (15%), instance planning included** | **62.2 (10%)** |

Unattributed: 21.3 M (3%). In time, the library's units were 31 to 36 ms of 46 to 53 ms.

| | total | library units | instances | app | program | library units reached |
|---|---|---|---|---|---|---|
| `list` | 789 M | 570 (72%) | 32 (4%) | 96 | 67 | 61 |
| `map-set` | 1,141 M | 893 (78%) | 40 (3.5%) | 102 | 75 | 72 |
| `println` | 67 M | 19 (28%) | 0 | 0.6 | 44 (40 before `main`) | 5 |
| `everything` | 1,108 M (88 ms; 5.9 G and 450 ms in a debug build) | all | 0 | 0 | | 104 |

So **a precompiled library removes at most two thirds of the todo app's cold start today, three quarters of a program that uses maps and sets, and less for small programs**, whose floor is the 40 M instructions (about 2 ms) the process spends before Rust's `main`. Instances are 3.5 to 5%. After `kotlin-collections`' operators exist, each use of an operator at a new element type is an instance of about 1.2 M instructions (0.08 ms, the measured mean); a screen with twenty such uses adds about 25 M, so the share removable falls to about 65% for such a todo app, the rest being the app's own code and its instances, all cached after its first run.

**Finding, out of scope:** the backend's support check (`prism_codegen::check_file`) is 13% of the todo app's cold start (81 M), 11.5 M of it for `compose/layout/size.prism`, a file of 39 lines; app files pay it too (7.6 M of the app's 93 M). It classifies types per body without sharing across bodies. With the library precompiled, only the app's part remains; it is a follow-up for `ROADMAP.md` at archive, not this packet.

### D2. The owner's direction holds; stage 6 is not needed first

The direction: build the library's units once per compiler build and ship them, so that a program links the units it imports. The measurements support it and need nothing beside it to bring the cold start within bounds (D5): no lazy bodies, no stage 6. They contradict an older premise, D-011's and `ROADMAP.md`'s ("once generic code is compiled once"): precompiling waits for nothing, because a library unit holds no instance and generic functions are compiled per program from their records, which can be shipped too.

Rejected: **bodies compiled at their first call** (`lazy-library-bodies`): it moves the same compiling into frames (jitter on first interactions, the first click on each kind of widget paying its code), needs a JIT re-entrant under the program role and unwinding (D-018), and leaves the front end of every library file in each cold start (73 M of the support check and 129 M of type, MIR and borrow stages for the todo app); **the first run filling the user's cache** is what exists today (D4).

### D3. What is built: one image of the library for the build's target

For each library file, in check order, the image holds: its module path; the exact source it was built from; its direct imports' module paths and the ABI hash of each, as its check key saw them; its own ABI hash; its summary (`FileSummary` encoding); its generic records (`GenericRecord` encodings, by Monomorphization Hash); its unit (`UnitArtifact` encoding, the bytes the cache stores); and, from group 4, its `FileAbi`, the headers of the types it exports, the definitions of every struct and enum it declares (private ones included, as Phase 1a reads them) and its top-level values' initializer hashes (`initializer_hashes`). A header records the image format version, the target identity it was built for (`prism_codegen::isa::target_identity()`, which covers CPU features), and an index from module path to offset, so that a program decodes only the files it reaches, from the executable's read-only pages, and pages in nothing else.

Not built: instances (D7); a second image for another target identity (D13).

Sizes, from the cache entries of `everything`: units 1.00 MB, records 0.10 MB, summaries 0.03 MB, sources 0.15 MB; ABIs, headers and definitions are not serialized today (estimate 0.2 to 0.3 MB). About 1.5 MB, on a 16.4 MB `prism`. **Uncompressed**: gzip would make the units 0.16 MB, but decompressing 1 MB costs about 2 ms, more than everything else the image costs a start, and adds a dependency.

### D4. When it is built and how it reaches a program: a build script, embedded

`crates/prism-library-image/build.rs` builds the image when `cargo build` builds `prism` and writes it to `OUT_DIR`; `crates/prism-library-image/src/lib.rs` holds `pub static IMAGE: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/library.image"))`; `prism-cli` depends on it, and `RunOptions` and `CheckOptions` take it by default. The build script build-depends on `prism-pipeline` (D12), so it runs the compiler's own code, built from the same sources in the same `cargo` invocation, over `prism_library::Library::bundled()`, the same embedded sources the executable carries: no network, no other tool, no step after `cargo build`, and the precompiled library of a checkout is always its own.

What today's cache already gives, and why it is not enough. Library unit entries are keyed by inputs that do not name the program, so a library file compiled for one program is reused by every program and workspace on the machine **for the same compiler executable** (the "floor" of D5 is exactly that second program's start). The cold cost is paid: after every build of the compiler (its identity is its executable's hash), so on every edit-build-run of a contributor or an agent; by every test case, since each runs on a cache of its own (1,649 executable fixture cases; a todo-sized UI case in debug spends about 240 ms to `main`, 80 ms with its library cached); on CI, a fresh machine and a new version; with `PRISM_CACHE=off` or an unwritable cache; and gate 3 is defined on a cold start. "The first run fills a shared library entry" is today's behaviour, and it is not enough.

Rejected:
- **A second stage**: the built `prism` compiles its library and writes the result beside itself or into a second build. Not `cargo build`, so `cargo test`, `cargo install` and every agent's worktree would need the step, and a forgotten step gives a stale or missing library.
- **At install, or at first run into the user's cache**: not hermetic, the first run of every new build still cold, CI and tests unchanged.
- **An image checked into the repository**: a 1.5 MB binary rewritten by every commit that touches code generation, merge conflicts between worktrees, and nothing at run time could tell it was built by another compiler.
- **Files beside the executable**: `standard-library` says `prism` is one self-contained file that never reads its library from disk; a file beside it can be swapped or go stale.
- **The build script in `prism-cli`**: it cannot build-depend on its own package; the pipeline must be in a crate below it (D12), and a leaf crate keeps the `include_bytes!` out of `prism-cli`'s sources.

**Sharing the compiler's build.** A build dependency is compiled once with the normal one when profiles and features match. Measured with a two-crate probe on cargo 1.99: the dev profile shares by default; release compiles the crate twice unless `[profile.release.build-override] opt-level = 3`, and once with it. The workspace sets it (task 2.3), so the compiler crates (Cranelift included, which the existing `profile.dev.package` overrides already optimize in both) are compiled once, and the build script runs exactly the code `prism` runs. Cost per build that reruns it (any compiler crate or library file changed): a link of the build script (about one more link of `prism`'s size) and the library's compilation, 0.09 s in release and 0.45 s in debug (measured: `everything`). Task 2.3 measures clean and incremental builds before and after and records them.

**A contributor who edits a library file** runs `cargo build` or `cargo test` as today: cargo reruns the build script (`cargo:rerun-if-changed` on `library/`, and `prism-library`, a build dependency, changes), then rebuilds what depends on `prism-library` as it does today. A running `prism` keeps the library it was built with (D10).

### D5. The floor, measured: what a cold start costs with the library precompiled

Simulated with today's cache: the program is run once to fill a cache, then a copy of it whose every file ends with one more comment (so each of its files is cold) runs against that cache made read-only, so that library units are read from unit entries one by one, as a new program reads them, and nothing is written. Variant A deletes the instance entries first (instances cold, as they will be); variant B keeps them. Fewest instructions of five runs; first frames are medians of nine interleaved runs.

| | cold today | floor A (instances cold) | floor B (instances cached) | projected with the image (A, less reading entries one by one, less the library's parse and Phase 1) |
|---|---|---|---|---|
| todo | 618.7 M, 41.8 ms to `main` | 254.6 M, 18.2 ms | 213.1 M, 14.9 ms | about 218 M |
| `list` | 773.8 M (+25%) | 276.1 M | 230.1 M | about 231 M |
| `map-set` | 1,124.0 M (+82%) | 325.7 M | 268.2 M | about 265 M |
| `println` | 63.4 M | 51.6 M | 51.4 M | about 47 M |
| todo, first frame after start | 45.2 ms (42.2 to 48.0) | 18.3 ms (17.1 to 19.6) | 14.8 ms | about 16 ms |
| todo, debug build, to `main` | 241 ms | 80 ms | | |

Warm (everything cached), for comparison: the todo app 105 M and 5.1 to 5.4 ms; first frame 5.6 ms.

**Per-unit cost of a precompiled file** (warm run of `everything`, 104 library units): decoding its unit 0.07 M, defining it in the JIT module and linking 0.16 M, its check key 0.07 M (not computed for a precompiled file); parse and Phase 1 0.47 M (removed by group 4). So about 0.25 M instructions, 15 to 20 µs, per library file a program reaches, against 8 M (0.6 ms) compiled today; the todo app reaches 51 files, the toolkit tour 69, all of them `everything`, about 26 M (2 ms). `explicit-file-imports`' "3 µs per unit warm" counted the read of the library entry only. Reading 72 unit entries one by one from disk cost 27 M in the `map-set` floor (0.38 M each, file reads and checksums), which the image does not pay.

So the precompiled library alone takes every probe within bounds; instances are 12 to 16% of the floor (D7); the library's parse and Phase 1 are 9 to 12% of it (group 4).

### D6. Keys and correctness

Invariant 3: a file's artifact depends only on its content, its direct imports' ABI hashes, the compiler version and the target. An image entry is used for a library file of a program only when (`compilation-and-abi`, "A Precompiled Library File Serves Only Its Own Inputs"):

1. **the source is the same**: the program's source of that module equals the source the entry holds, compared byte for byte (a `memcmp`, about 0.02 M instructions for the todo app's 51 files; hashing them would cost 30 times more);
2. **the imports' ABI hashes are the same**: each direct import's ABI hash in this program equals the one the entry recorded, which holds when the import is itself served (its hash comes from the image) and is checked when it was compiled; files are visited in check order, so this is one pass;
3. **the target identity is the same** as the image header's, compared once per process;
4. **the compiler is the same**: by construction, since the build script runs the same compiled crates in the same build (D4), with no identity to compare at run time. The test of "The Precompiled Library Matches Its Sources" compiles every library file from its source in the test process and compares byte for byte, so a divergence (a non-deterministic encoding, a build that did not share its units) fails the suite.

So a stale image is impossible three ways: cargo reruns the build script on any change of `library/` or of a compiler crate; a module whose source differs is not served; and the suite compares the image with a fresh compilation. A file not served is compiled and cached exactly as today (`build-cache`'s keys, the program's library entry), which is also how a test library (`Library::with_modules`) runs.

**Names, `internal` and the member files.** Image entries are looked up only for nodes whose origin is the library; no workspace file can be a library module (`E1008`), and module paths are unique. `internal` is visible within the library root, and an image entry's ABI is the one its file's Phase 1 gives (`in_library`), so visibility is unchanged. The member files' ABIs come from the image like any other; the member scope (`MemberScope::from_abis`, 1.7 M for the todo app) is still built per run (a follow-up could ship it).

**Compile-time cost of the checks**: the source comparison, a binary search in the index per reached file, and decoding; about 0.25 M instructions per reached file in all (D5). Nothing grows with the size of the library beyond the index's logarithm.

### D7. Generic functions' instances: none precompiled

| option | what it serves | cost | verdict |
|---|---|---|---|
| (a) none | nothing; instances are compiled per program and cached in the user's cache | todo 25 instances, 29.4 M cold (11.5% of floor A); `map-set` 31, 39.9 M | **chosen** |
| (b) the instances the library itself requests | nothing: the library requests none at a concrete type | none | empty today |
| (c) every generic function at a fixed list of element types (`Int`, `Long`, `Double`, `Boolean`, `Char`, `String`, `Any?`) | the todo app: 10 of its 25 instances (states of `String` and `Boolean`); `map-set` 16 of 31; nothing at app types (`Rc<Todo>`, `Filter`) | about 60 generic functions today (more after the operators) times 7 types: 420 instances, about 500 M instructions in every build and 1.5 MB of binary, most never used; two-parameter generics (`K`, `V`) multiply | at best 12 M, 5% of the floor, for twice the image |
| (d) the instances the examples need | what the examples need | a list kept by hand, overfitted to the examples | rejected |

The bounds hold without them (D14). Stage 6 compiles each generic function once over words, which makes every instance disappear and the whole library precompilable as it is; until then instances are cached after a program's first run.

### D8. The front end without library sources (group 4)

After group 3 a cold start still parses each reached library file and runs its Phase 1 (todo: 22 M, 9% of the floor; `map-set` 39 M; every warm start pays it too: 22 of the todo app's 66 M after process start). The review of `explicit-file-imports` found why lazily parsed library nodes alone do not help: a workspace file's Phase 1 binds its signatures from its imports' exported type headers, Phase 1a needs every struct and enum definition, private ones included, and nothing serializes `FileAbi`. Group 4 does:

- a codec for `FileAbi`, `ExportedSymbol`, `AbiTypeDefinition`, `NominalHeader`, `AbiClass` and the types they hold, in `prism-mir`'s codec style (exhaustive matches, canonical bytes; `prism-mir` already depends on `prism-abi`), with a test that the decoded ABI equals the extracted one and hashes the same for every library file;
- library nodes whose image entry is valid get their direct imports from the image and no syntax tree: `SourceNode::source_file` becomes lazily parsed for library nodes (parsed on first use: a dump command, the quote of `E4043`), and `extract_abis` and `initializer_hashes` take a served file's ABI, headers, definitions and initializer hashes from the image;
- a test counts the parses of library modules (a counter in `parse_library_module`) and holds a cold start of the todo app to zero.

What `prism check` reads: for a served library file, its ABI and summary from the image, nothing from the cache. Error messages that quote library source (a type error in a library file, which only a test library or an unserved file can have; `E4043`'s quote) parse it from the embedded source on that path only. Runtime error locations in library code are compiled into the units, as today.

### D9. The cache around it

A served file reads and writes no cache entry, and its records are not written as record entries (`build-cache`, "Precompiled Library Files Bypass the Cache"); a program whose library files are all served neither reads nor writes a library entry. Instances of library generics are keyed and cached as today, their records found in the image first (`record_of`), then in the cache, then by checking the generic's file again. The library entry (`LibraryBundle`) stays for unserved files (a test library, another target); deleting it is possible once nothing needs it, and is not done here. `--explain-cache` prints `  precompiled <path>`: the library lines stay, since they show which library files a program reaches (`standard-library`'s scenarios rely on them).

### D10. Hot reload

Library files are not on disk for a program; a session never watches or reloads one, served or not (`hot-reload`, "Library Files Are Never Reloaded"). In a development checkout, editing `library/` during a session changes nothing: the session runs the library of the `prism` it was started with, and the edit takes effect when `prism` is rebuilt and the session restarted, as today. A reload's build plan keeps the library units' keys from the session's start; their units are never rebuilt.

### D11. A library that does not compile still builds the compiler

If a library file fails its checks or code generation in the build script, the image leaves it out with every file that imports it, directly or not, and the build script prints a `cargo:warning` naming each; the build does not fail. A program reaching such a file compiles it and reports its errors as today, and the library's tests fail (`check_library`, and "The Shipped Library Is the Library": a missing entry). A failing build would stop a contributor from building the compiler to see the error in context; a library entirely absent (the build script cannot create a JIT module, say) is the same fallback for every file.

### D12. The pipeline moves to `prism-pipeline`

The build script must call the per-file pipeline, which lives in `prism-cli`'s library, and a package cannot build-depend on itself. Moved, unchanged in behaviour, to `crates/prism-pipeline`: from `workspace.rs` `extract_abis`, `typecheck_file`, `elaborate_file`, `elaborate_and_summarize`, `ElaboratedFile`, `ProgramAbis`, `module_path`, `source_of`, `check_library` and `WorkspaceError` with its conversions; `library_index.rs`; `unwritten_members.rs`; `plan.rs`'s `ProgramDefinitions` and `program_types`; and the new `image.rs` (format, encoder, decoder, `build_library_image`, a sibling of `check_library` that also summarizes, keeps records and encodes). `prism-cli` keeps the command line, the cache, runs, watch sessions, explanations, diagnostics and windows, and re-exports what moved under its old paths (`prism_cli::workspace::WorkspaceError`, `prism_cli::check_library`), so its tests do not change. `prism-pipeline` has no `window` feature, so the build dependency and the normal one share their units.

Rejected: the whole of `prism-cli`'s library moved (`run.rs` and `watch.rs` hold window hooks behind a feature, which would make the build dependency's features differ from the binary's and compile the crate twice); a build script that includes `prism-cli`'s files by `#[path]` (two copies of the code compiled differently).

### D13. Ahead-of-time builds

`prism build` (gate 6) is not designed here. What this change fixes for it: an image entry is the relocatable artifact the cache stores, with relocations by symbol name and the link-time cells and ids of D-016 and D-019, which an object writer can emit as it would a cached unit; the front-end half (ABIs, summaries, records) is backend-independent. An AOT target identity (other settings, position-independent code) would not match the JIT's image: `prism build` then compiles the library at its own settings (a release build is not the cold-start path) or the build script writes a second image for that identity, which the format allows (one image per identity, chosen by its header). Neither is decided here, and nothing here has to be redone for either.

### D14. Bounds and tests

Bounds in instructions to `main` (`PRISM_CACHE=off`, release, fewest of five; held by `cold_start_timing.rs`, which the spec names):

| program | today | after group 3 (stopping point 1) | after group 4 (in the spec) |
|---|---|---|---|
| todo app | 618.7 M | at most 255 M | at most 230 M |
| `map-set` | 1,124.0 M | at most 325 M | at most 280 M |
| `println` | 63.4 M | at most 55 M | at most 50 M |

Group 3's bounds are floor A's figures, which include reading entries from disk that the image does not do; group 4's are the projection plus about 5%. The todo app's cold first frame: target 25 ms (`example-apps`, from 50 ms; simulated 18.3 ms), warm target 20 ms unchanged; gate 3's 50 ms is unchanged.

Tests:
- `a_cold_start_compiles_no_library_file` (`cache_tests.rs`, default suite): the todo app and the `println` program with `PRISM_CACHE=off --explain-cache`: every library line `precompiled`; with group 4, no library parse (the counter).
- `the_shipped_library_is_the_library` (`library_tests.rs`, default suite): every bundled file compiled from source with the image disabled, compared byte for byte with its entry (ABI hash, summary, records, unit; from group 4 the ABI, headers, definitions and initializer hashes too). It costs about 0.45 s in a debug test process, about what `check_library`'s test costs today.
- The scenarios of `compilation-and-abi` (a replaced module with and without a new ABI, another target) with `Library::with_modules` and an image whose header names another identity.
- `compile_timing` shape `library-reach`: an entry file importing 6, 24 and 96 library files with an empty `main`; the stage `load` (index lookup, source comparison, decode, define) is judged like every stage, at most x4.6 per x4.

### D15. What it frees

- `lazy-library-bodies` is withdrawn (`ROADMAP.md`), and with it the re-entrant JIT it needed.
- A library file costs a program about 0.25 M instructions when reached, whatever its size or how much code its bodies hold (D5). So the rules that existed to keep library files cheap to compile can relax: `kotlin-collections` D19's "member files are declarations only" (a member file with bodies, as Kotlin's `AbstractCollection` has, costs a program its decoding, not its compiling); keeping data classes and generated members out of collection files; writing a helper as a Rust intrinsic to spare its compile time. The library's compile time still counts in `compile_timing` and in every `cargo build` (the build script), not per program. The 200-line limit stays: it is about files a reader and a reviewer can hold, and about hot reload of user files, not about the cold start.
- The owner's question 1 to the user (which collection names every file sees): option (a)'s cost, six member files that every program loads, was measured at 0.5 ms cold; served from the image it is about 1.5 M instructions (0.1 ms). The figure should be updated when the question is next put.
- `kotlin-collections` group 5 may assume: a library file it adds costs a program about 0.25 M when reached; instances of generic functions are still compiled per program and per type argument (about 1.2 M each, cached after the first run); D19's bound, the todo app at most +3% over 617.7 M, becomes: the todo app after the flag day at most +5% over this change's final record.

### D16. Invariants

None of `AGENTS.md` §2 changes, and nothing here is for the user:

- **Zero build files, zero marker files** is about Prism programs: a program still names every file it depends on, and a file it does not reach is not read (its image entry is not decoded; its pages are not touched). The repository's first `build.rs` is Rust's, built by `cargo build`.
- **Deterministic hermetic builds**: an image entry is the artifact of its file's content, its imports' ABI hashes, the compiler and the target, and is used only when those match (D6).
- **The one input a file does not name** (the member files) is unchanged.

## Risks / Trade-offs

- [The build script's link and run lengthen every incremental build of a compiler crate] → measured in task 2.3 (expected: one link and 0.45 s in debug); if it is more than a few seconds, the build script can be gated to skip the code half when `PRISM_LIBRARY_IMAGE=off` is set, which the brief's workflow would then name. Not added unless measured.
- [Cargo stops sharing units between the build script and `prism` (a feature added to one side, a profile setting)] → the compiler crates compile twice, and the image could be built by different code; task 2.3 asserts the count of `rustc` invocations of `prism-codegen` in `cargo build --release -v`, and the byte-for-byte test catches a divergence.
- [Non-deterministic encodings] → the cache already depends on deterministic encodings; the byte-for-byte test runs in the default suite.
- [The image is built for the build machine's CPU features; a `prism` copied elsewhere compiles its library] → stated scope; the fallback is today's behaviour.
- [Test binaries grow] → each test binary that links `prism-cli` carries the image (1.5 MB, about 40 binaries, 60 MB of `target/`).
- [`cache_tests.rs` is rewritten in 26 places and its library-entry tests move to a test library] → the delta's scenarios say how; the tests keep exercising the library entry for unserved files.
- [A served file's errors] → a served file passed its checks by construction; a library file that fails is not served (D11).

## Migration Plan

No user-visible migration: programs, their sources and their caches stay valid (entries of library files are simply no longer read; old ones age out). The cache format version is bumped only if an entry's layout changes (it does not here). Rollback: revert the commits; the cache is unaffected.

## What a reviewer should attack

1. **The floor's simulation** (D5): library units read from a read-only cache stand for the image. Does decoding from the executable cost what decoding from a read entry costs, and does nothing else (the cache's executable identity, failed writes) bias it? Group 3's measured figures settle it; the bounds of group 3 are the simulation's own figures.
2. **Sharing units between the build script and `prism`** (D4): the probe was two crates; the workspace has optional features, per-package profile overrides and `blake3`'s settings. Count the compilations in a real build.
3. **The validity rule** (D6): source equality plus imports' ABI hashes plus target, and the compiler by construction. Is there an input of a library unit that is not among them (a runtime table the code generator reads, an environment variable, `cfg(debug_assertions)` in the build script's compiled code)? The byte-for-byte test is the backstop; attack whether it runs in the configuration that ships (a release `prism`).
4. **The instrumented split** (D1): the support check's 81 M is large enough to doubt; it is measured per file and reproduced (11.5 M for `size.prism`).
5. **`prism check` and watch sessions** take served files from the image: is any path left that reads a library file's syntax tree after group 4 (dumps, `E4043`, the formatter, the language server to come)?
6. **D12's move** is mechanical but wide; check that no behaviour moves with the code (every test of `prism-cli` passes unchanged before the image exists, task 2.2).

## The decisions I am least sure of

1. **Group 4 inside this change.** It is 9 to 12% of the floor and of every warm start, and costs a codec of the ABI types (several hundred lines) and lazily parsed library nodes. It could be its own packet; it is here because it removes the last per-program cost of library files and the bounds in the spec assume it.
2. **D7, no precompiled instances.** A fixed list of element types would take 5% off the todo app's floor; rejected for build time and size, and because stage 6 removes the need. If stage 6 slips by months, option (c) restricted to `String`, `Boolean` and `Int` states is the cheap middle.
3. **The bounds** (D14) are projections for group 4, from a simulation, with 5% headroom.
4. **D11, warning instead of failing the build.** A contributor sees a warning, not an error, when the library is broken; the suite fails. The alternative, failing `cargo build`, is stricter and stops anyone from building the compiler while the library is broken.
5. **The first-frame target from 50 to 25 ms** in `example-apps`: gate 3 stays at 50 ms; the tighter target catches regressions of this change, but a toolkit that grows its first frame's own work (layout, text) could miss it for reasons that have nothing to do with the library.

**Owner's answers, 2026-11-16.** All five stand as proposed. (1) Group 4 stays in this change, after stopping point 1; if the implementer of groups 1 to 3 runs out of room, group 4 is another implementer's, not another packet. (2) No instance is precompiled; stage 6 is the answer, and the middle option is kept in `ROADMAP.md` in case it slips. (3) The bounds are projections: after group 3 and again after group 4 the implementer records what is measured and sets each bound at the measured figure plus 5%, saying so; a bound is never loosened to pass without the reason beside it. (4) A library that does not compile is a build warning and a failing suite, so that the compiler can still be built to see why. (5) The benchmark's first-frame target becomes 25 ms; gate 3 in `docs/north-star.md` stays at 50 ms until the figure is taken on a quiet machine. The finding that the backend's support check is 13% of the todo app's cold start (11.5 M instructions for one 39-line file) goes to `ROADMAP.md` as its own item (task in group 5).

## What the apply changed

### Group 1: the record before the change (`eafaff71`, 2026-11-16)

Task 1.1: the main specs this delta modifies have not moved since `a92dc0e0`; nothing to re-copy. `openspec validate precompiled-library --strict` passes.

Task 1.2, `cold_start_timing` (release, `PRISM_CACHE=off`, fewest of five, instructions of the compiling thread; times at load averages 13 to 18, for scale only):

| program | instructions to `main` | ms to `main` | D5's "cold today" |
|---|---|---|---|
| todo | 615.0 M | 43.9 | 618.7 M |
| `list` (reported) | 769.9 M | 55.8 | 773.8 M |
| `map-set` | 1,120.7 M | 83.7 | 1,124.0 M |
| `println` | 59.2 M | 2.7 | 63.4 M |

Within 1% of D5 but for `println` (-6.6%: this probe's file imports `/prism/core` alone). The map and set program also imports `/prism/collections/maps`, `set` and `collection`, which `put` and `add` need (`E4014`). Its bounds, until 3.9 sets group 3's: each figure plus 5% (646 M, 1,177 M, 62 M).

Task 1.3, build times of `prism-cli` (clean: after `cargo clean -p` of the workspace's crates only; then after touching `crates/prism-codegen/src/lower.rs`, then `library/prism/core.prism`), at load averages 13 to 16 (other agents' builds), so a few tenths of a second are noise:

| | clean | touch `lower.rs` | touch `core.prism` |
|---|---|---|---|
| debug | 6.0 s | 1.0 s | 0.8 s |
| release | 20.5 s | 6.2 s | 4.0 s |

### Group 2: the pipeline crate

`crates/prism-pipeline` holds what D12 lists (`phases.rs`: `extract_abis`, `typecheck_file`, `elaborate_file`, `elaborate_and_summarize`, `ElaboratedFile`, `ProgramAbis`, `module_path`, `source_of`, `check_library`; `error.rs`: `WorkspaceError`; `definitions.rs`: `ProgramDefinitions`, `program_types`; `library_index.rs` and `unwritten_members.rs` moved whole), and also `diagnostics.rs`, moved whole: `WorkspaceError::render` formats through it, and an inherent method cannot be defined outside its type's crate. `prism-cli` re-exports each item under its old path (`prism_cli::diagnostics`, `prism_cli::workspace::WorkspaceError`, `prism_cli::check_library`, `prism_cli::plan::program_types`). One departure: `ElaboratedFile::record`, which writes cache entries, stays in `prism-cli` as the free function `workspace::record_file`, since the cache is `prism-cli`'s. No test file changed; `cargo test --workspace`: 6,107 passed, 0 failed, 33 ignored, as before (207 s before at load averages 15 to 65, 151 s after at 10 to 19: the suite's time follows the load).

Task 2.2: `cold_start_timing` 615.1 M (todo), 770.0 M (list), 1,120.5 M (map-set), 59.0 M (println): within 0.1% of group 1. `compile_timing` (with `PRISM_ASSERT_TIMING=1`, at load averages 10 to 20 while this worktree's suite ran): two shapes over a bound, neither in code this group moved: `deep-hierarchies` (mir x4.60 per x4, in time only, instructions within bound) and `small-files` (resolve x4.66 per x4 in instructions, bound x4.6), whose stage times `DependencyGraph::from_entries_with_library` alone, in `prism-resolver`, which no group of this change edits. Rerun at stopping point 1 (3.9).

Task 2.3: `[profile.release.build-override] opt-level = 3` is in the workspace `Cargo.toml`. With no build script yet, `prism_codegen` is compiled once in each profile; the count that matters is 3.3's.

### Group 3: the precompiled library

What was built, and where it departs from D3 to D11:

- **The image** (`prism-pipeline/src/image.rs`) is D3's without group 4's parts. Each entry also ends with its **key**, the BLAKE3 hash of its body, written by the builder. A served file's plan entry takes it as both its check key and its code key: a served file needs no key from the cache's inputs (no `file_check_key`, D5's 0.07 M per file), a watch session compares plans by it as by any key, and no cache key can equal it. The key is not checked against the body when an entry is decoded: hashing every reached unit would cost a start more than decoding it, and `the_shipped_library_is_the_library` compares every entry with a fresh compilation in the default suite.
- **The rule of D6** is `LibraryImage::serves`: a library node; its module's entry; its source byte for byte; its own ABI hash and each direct import's module path and ABI hash, in order, as Phase 1 of this program gives them (group 3 still runs Phase 1 for every file); the target identity compared once per build. Its own ABI hash is compared too, which D6 does not ask: it costs nothing and makes the rule independent of Phase 1's determinism.
- **What a served file costs a start**: its summary decoded when the plan is made, its unit decoded only when the build needs it (never in a reload, D10), its records decoded only when an instance misses. `record_of` takes a served file's records from its entry, never from the cache, and never writes them.
- **The cache**: `LibraryBundle::read` reads no library entry when every library file is served (an empty key list), so a program the image serves reads and writes no entry of the library (`build-cache`'s new scenario). Unserved library files keep the library entry exactly as before.
- **`prism check`** serves the same files by the same rule (`CheckOptions::library_image`), with summaries from the image.
- **The builder** (`build_library_image`) leaves out a file that fails with every file that imports it, directly or not (a second pass catches files of an import cycle compiled before the failure was known), and returns an error only when the library's graph, its Phase 1 or the backend cannot start; the build script then writes an empty image (read as none) with a warning, and does the same if the builder panics (D11).
- **Tests**: the new scenarios of `compilation-and-abi`, `build-cache` ("A cold and a warm run of a program over the library", "A program the precompiled library serves writes no library entry") and `standard-library` ("A cold start compiles no library file") are in a new file, `crates/prism-cli/tests/precompiled_library_tests.rs`, rather than `cache_tests.rs` (2,900 lines, tests of the `prism` binary): they compile in the process with test libraries and images, and run a program whose output they compare in a child process of the test binary. "Another target compiles the library" re-encodes the shipped image with another identity string (`ImageEntry::to_module`, `encode_image`). The scenarios of a program's library entry run on a test library in which every file has one more comment (`commented_library`), so that the image serves none. `the_shipped_library_is_the_library`, `a_changed_entry_is_not_the_library` (one byte of `prism/core/pair`'s unit changed in a copy of the image: the comparison names `prism/core/pair: unit` and nothing else) and both halves of "A broken library module is compiled at run time" are in `library_tests.rs`; the builder's half lives there too, since it needs a program run beside it. The test that the bundled library leaves nothing out is `the_shipped_library_is_the_library` itself (every bundled module has an entry, and the build script prints a warning for any left out).
- **Byte for byte in the shipping configuration**: `the_shipped_library_is_the_library` passes in the debug suite and in `cargo test --release` (the release image, built by the opt-level 3 build script, against a release test binary). The debug and release images differ only in their target identity string (the backend's flags differ between the two builds), so a debug image never serves a release `prism` or the reverse.
- **Hot reload** needed no code: a watch session's builds take the image through `BuildRequest::image`; library files were never watched. `watch_session_tests.rs`' `editing_the_library_s_sources_on_disk_does_nothing` holds the scenario.

**Sharing the compiled crates** (task 3.3), counted in `cargo build -v` after `cargo clean -p` of each crate: in release, `prism_codegen`, `prism_typechecker`, `cranelift_codegen` and `blake3` are each compiled once (opt-level 3), and `prism_pipeline` once; in debug the same five once each; in a test build (`cargo test --workspace --no-run -v`) `prism_typechecker` once, with the `test-support` feature, and `prism_pipeline` once, so the build script runs the code the tests run. The build script runs once; a second `cargo build` runs nothing; touching `library/prism/core.prism` recompiles `prism-library` (its `include_str!`), reruns the build script and rebuilds `prism-library-image` and `prism-cli`.

**Sizes**: the image is 1,266,762 bytes for 104 files: units 0.97 MB, sources 0.17 MB, records 0.09 MB, summaries 8 KB, imports and hashes 25 KB, header and index 5 KB. `prism` (release) from 16,555,088 to 17,850,144 bytes (+1.30 MB).

**Build times** (task 3.3, the six figures of 1.3 again, at load averages 12 to 17):

| | clean | touch `lower.rs` | touch `core.prism` |
|---|---|---|---|
| debug, before | 6.0 s | 1.0 s | 0.8 s |
| debug, after | 8.2 s | 2.2 s | 2.1 s |
| release, before | 20.5 s | 6.2 s | 4.0 s |
| release, after | 24.5 s | 13.1 s | 5.2 s |

The release figure after an edit of a compiler crate is the cost to watch. A `--timings` report of it shows the build script's link (0.7 s) and run (0.4 s) are small; the rest is lost pipelining: `prism-cli` now depends on `prism-library-image`, whose build script needs `prism-codegen` and `prism-pipeline` fully compiled rather than their metadata, so `prism-cli`'s own compilation (9 s in release) no longer overlaps theirs. Not addressed here (D4's risk entry offered a switch to skip the image; it would not restore the overlap). A follow-up for `ROADMAP.md`: let `prism-cli` compile without the image's crate, the `prism` binary and the test binaries linking the image in (a symbol `prism-cli` declares and the leaf crate defines), so that only the final links wait for the build script.

### Measured at stopping point 1

Release build, 2026-11-16, at load averages 12 to 41 (other agents' builds): instructions are the compiling thread's, which load does not move; times are for scale.

| | before (group 1) | after group 3 | design's interim bound | bound set |
|---|---|---|---|---|
| todo, to `main` | 615.0 M | 211.6 M (15.1 to 17.0 ms) | 255 M | 223 M |
| `list` (reported) | 769.9 M | 227.4 M | | |
| `map-set` | 1,120.7 M | 266.6 M (20.0 to 22.9 ms) | 325 M | 281 M |
| `println` | 59.2 M | 44.5 M (1.3 ms) | 55 M | 47 M |

Each bound set in `cold_start_timing.rs` and in the `example-apps` delta is the measured figure plus 5%, the owner's rule; the delta's figures were group 4's projections (230 M, 280 M, 50 M), which group 4 replaces with its own measurement plus 5%. The image does better than D5's floor A (254.6 M for the todo app), which read 51 unit entries from disk: D5's projection of about 218 M is met. `PRISM_CACHE=off cold_start_timing` passes with `PRISM_ASSERT_TIMING=1`.

The todo app's cold first frame (`app_frame_timing`, twenty runs, at load averages 41 falling to about 20): median 17.4 ms (smallest 14.7, largest 40.2; 15.5 to 21.1 in its bracket), against 45.2 ms in D5; warm 8.0 ms (5.1 to 14.5). Gate 3's 50 ms is met; group 5's 25 ms target would be.

A debug build's cold start of the todo app (what each of the suite's executable cases pays): 78 to 99 ms to `main` (about 0.99 G instructions), against 241 ms in D5. `cargo test --workspace`: 6,120 passed, 0 failed, 33 ignored (13 more tests than group 2's 6,107), in 152 s at load averages 15 to 20 (207 s before at 15 to 65; the suite's time follows the machine's load more than this change).

`compile_timing` with `PRISM_ASSERT_TIMING=1`: one shape over a bound, `generic-overrides` (type x4.62 per x4, in time only: its instructions are within bound; while other processes used 30% of the cores; the type checker is not touched by this change). The two misses of group 2's run (`deep-hierarchies` mir, `small-files` resolve) are within their bounds here (x4.48 in time and x4.00 in instructions; x4.09 in instructions).

Stopping point 1 is reached: `kotlin-collections` group 5 may start. D15's bound for it stands: a library file it adds costs a program about 0.25 M instructions when reached (decoding and defining its unit; its parse and Phase 1, about 0.47 M, until group 4); instances of generic functions are still compiled per program; the todo app after its flag day at most +5% over this record (211.6 M).

### Group 4: no library parse on a start

What was built, and where it departs from D8:

- **The codec** (`crates/prism-mir/src/abi_codec.rs`) covers `FileAbi` and every type it holds, `prism_ast`'s `Visibility`, `ReceiverMode`, `Variance`, `ClassKind` and `DefaultInputs` among them. `prism-mir` now depends on `prism-abi` (a dev-dependency before; D8 assumed it already was): `prism-abi` is a leaf of `prism-ast` and `blake3`, so the build waits on nothing new. Every implementation destructures its struct without `..` and matches its enum without a wildcard (field-less enums through a macro whose `match` is exhaustive), so **a field or variant added to the ABI's types is a compile error until the image carries it**. It was tested by the rebase over `data-enum-sealed` group 4: `NominalKind::EnumClass`, `ExportedSymbol::Enum::enum_class` and `AbiTypeDefinition::enum_class` failed the build with five errors naming them until encoded. Units' `type_ids` need nothing: they are part of the unit's encoding, which the image already holds. Tests: the codec's own (every variant with no field at its default round-trips and re-encodes to the same bytes; every truncation decodes to nothing), `every_library_abi_round_trips_its_encoding` (all 104 files: the decoded ABI equals the extracted one, and its hash computed again, by the new `FileAbi::computed_hash`, is the extracted hash), `the_image_s_phase_one_is_the_sources` (the whole library's ABIs and definitions from the image equal those from its sources), and `the_shipped_library_is_the_library` now compares the package, ABI, headers, definitions and initializer hashes too.
- **The image** (format version 2) gains per module its package, its `FileAbi`, its exported types' headers (sorted by name), the definitions of every type it declares (sorted by name; the program's definitions are a map, so their order is no input) and its top-level values' names and initializer hashes. The builder takes a file's definitions from the map `extract_abis` built rather than binding them a second time, so there is one binder.
- **The rule for Phase 1, stricter than D6's for units.** A library file's Phase 1 comes from the image when its entry holds its source byte for byte and each of its direct imports' Phase 1 came from the image with the ABI hash the entry recorded (an import cycle is taken whole or not at all), visited in check order (`precompiled_phase_one`). So everything its Phase 1 would read (its imports' headers, the definitions its exports reach, which may be another module's) is what it read when the image was built, without relying on the ABI hash covering headers and definitions. A file whose import's source differs is parsed and extracted; its unit is still served by D6's rule afterwards when the import's new ABI hash is the recorded one (`a_replaced_module_with_the_same_abi_is_compiled_alone` still holds; `a_replaced_module_and_its_importers_are_parsed` shows exactly the replaced module and its direct importers parsed, with the ABIs of a graph that parses everything). Only test libraries meet this case: the shipped image is built from the sources `prism` embeds.
- **Library nodes parsed lazily.** `prism-resolver` cannot depend on `prism-pipeline`, so it takes a trait, `PrecompiledModules` (the image implements it): a library module whose entry holds its source gets its package and imports from the entry and no tree. `SourceNode::source_file()` (the field became a private `OnceLock`) parses on first use through `parse_library_module`, which shares a bundled module's tree across the process as before. `library_parses()` counts every tree a library node obtained, parsed or shared. The constructors that take the image are new (`from_entries_with_precompiled`, `from_entry_with_precompiled`); the old ones parse as before. `prism run`, `prism check` and watch sessions pass the image, and only when it was built for the process's target (`image_for_target`): an image for another target serves no Phase 1 either, as "Another target compiles the library" expects.
- **The users of a library file's syntax tree**, enumerated by replacing the field: Phase 1 (`extract_abis_with`: never for a file the image gives), Phase 2 (`typecheck_file`: for a file not served, for the quote of `E4043`, on its error path only, and for the fallback of `record_of` when an entry's records do not decode), the quote of `E4043` (`unwritten_members`), the initializer hashes of a file not served (a served file's come from the image), and the dump commands (`dump-typed-tree`, `dump-mir`, `dump_library_module`, `library_abis`), whose graphs are built without the image and parse as before. `prism abi` and `prism fmt` parse the path they are given and never build a graph. Tests: `a_start_parses_no_library_file` (the todo app, cold, warm and checked, in a child process: zero library trees, against more than 40 without the image; the app instantiates generic library functions, from the image's records), `an_error_quoting_a_served_library_file_parses_it` (a test image whose module has a class with an inferred property: the node is unparsed after the graph, and `E4043`'s help quotes `val items: Int = 3 + 4`, the same error as without the image), `the_abi_of_a_library_file` (`prism abi library/prism/core/pair.prism`), and the existing tests of `dump_library_module` and of `E4043`.
- **`PRISM_INSTRUCTION_STATS`** printed nothing for the orchestrator because `prism run` prints `timing: instructions to main` only with `--timings` as well. Behaviour unchanged; `prism help` now lists the variable under ENVIRONMENT with that condition, and `cold_start_timing.rs`'s header gives the command by hand.
- **The benchmark** reports the todo app's warm start (`todo-warm`: a cache of its own filled by one run first), not bounded.

Compile-time cost: for each reached library file, an index lookup, a source comparison and the decoding of its package, imports, ABI, headers and definitions; a file it does not reach costs nothing. Nothing grows with the library's size beyond the index's logarithm.

### Measured at the end of group 4

Release build on `main` at `f1cd2a9b` with this group, 2026-11-16, at load averages about 10 (other agents' builds): instructions are the compiling thread's, fewest of five; times are for scale. The base moved since stopping point 1: `kotlin-collections` part three builds the members of every class an import's exports reach, which its implementer measured at about +2% (216.2 M for the todo app against 211.6 M).

| | stopping point 1 | end of group 4 (first run; second run on the final head) | design's projection | bound set (larger run + 5%) |
|---|---|---|---|---|
| todo, cold, to `main` | 211.6 M (216.2 M on the moved base) | 194.9 M (14.1 ms); 197.0 M | 230 M | 207 M |
| `list` (reported) | 227.4 M | 206.5 M; 208.5 M | | |
| `map-set`, cold | 266.6 M | 235.9 M (17.9 ms); 238.2 M | 280 M | 250 M |
| `println`, cold | 44.5 M | 41.8 M (1.1 ms); 43.0 M | 50 M | 45 M |
| todo, warm (reported) | 105 M in D5, before this change | 75.9 M (3.8 ms); 82.9 M | | |

Every projection is met. Each bound in `cold_start_timing.rs` and the `example-apps` delta is the larger of the two runs plus 5%, the owner's rule: two runs of the benchmark, each the fewest of five, differ by 1 to 3%, mostly in the process's start before Rust's `main`, which also moves with the environment (the one-string program run by hand from a shell counts about 47.6 M, 5 M more than in the benchmark), so the first run's figure alone would have left the one-string program 2% of headroom. The todo app's cold start lost 21 M (10%) on the moved base, about D8's 22 M; the warm start lost about 29 M against D5's 105 M (the warm figure was not measured at stopping point 1). `a_start_parses_no_library_file` holds the todo app to zero library trees, cold, warm and checked.

The image is 1,449,491 bytes for 104 files (1,266,762 at stopping point 1, before the library grew with `kotlin-collections` part three and enum classes and before this group's parts); `prism` (release) is 18,414,720 bytes.

`cargo test --workspace`: 6,172 passed, 0 failed, 34 ignored. `compile_timing` with `PRISM_ASSERT_TIMING=1`, all shapes (831 s, other processes using 19 to 98% of the cores): no shape over a bound in instructions. One miss in time, `word-coercions` (mir x4.66 per x4 in time, x4.06 in instructions, while other processes used 19% of the cores), a stage this group does not touch; twelve UNDECIDED in time while other processes used 79 to 98% of the cores. `many-imports` and `small-files` grow x4.01 to x4.14 in instructions.

### Group 5: timing shape, targets and documents

- **`library-reach`** (`compile_timing.rs`, `the_precompiled_library_loads_in_linear_time`): an entry importing 6, 24 and 96 library modules, spread evenly over the sorted module paths, with an empty `main`, compiled whole by `compile_program_with` with the shipped image (stage `load`: resolution with the image, Phase 1 from it, the entry's own check, the summaries and units decoded, the JIT module defined and linked); every reached library file is asserted `precompiled`. A separate benchmark rather than a stage of the per-file shapes, since what grows is the number of files, not a file's size. Its instructions are judged at any count (a load is 14 to 82 M, below the 75 M the per-file shapes need before judging), its time from 5 ms. Measured, release: 13.98 M (28 files reached), 51.05 M (59), 81.50 M (102): x2.41 per x4 in instructions, x2.38 in time, against x4.6; the reached files grow slower than the imports, and the cost per reached file is 0.5 to 0.8 M instructions, the entry's check of up to 96 imported ABIs included. A file importing every library module (`everything` of D1) starts cold in 107.5 M instructions to `main`, 1,108 M before this change.
- **The cold first frame's target is 25 ms** (`app_frame_timing.rs`, `example-apps`' "The Apps Start Quickly"), gate 3 of `docs/north-star.md` staying at 50 ms. Measured with `PRISM_ASSERT_TIMING=1`, twenty runs, at load averages 8 to 11 while other agents' builds kept the cores busy (2% idle at its start): median 15.5 ms (13.9 to 39.6; 14.5 to 19.3 in all but ten runs), **met**; warm 5.0 ms (3.9 to 10.9), met against 20 ms. Of the benchmark's other targets, 28 were met and two were undecided in time (todo typing p99, back to back and paced: the bound within the runs' spread on the busy machine).
- **`ROADMAP.md`** gained the two lines this change found: the backend's support check (13% of the todo app's cold start before the library was precompiled, 81 M instructions, 11.5 M for one 39-line file) and the pipelining that release rebuilds lost to the build script (6.2 s to 13.1 s after an edit of a compiler crate), each with the remedy named.
- **On the final head** (`8564e5ef` and this record), release, at load averages 8 to 11: `compile_timing` with `PRISM_ASSERT_TIMING=1`, all shapes and `library-reach` (x2.41 per x4 in instructions), passes: no shape over a bound in instructions and none decided over one in time (`word-coercions`' time miss of the group 4 run did not recur); its UNDECIDED lines are growths in time while other processes kept the cores busy. `cold_start_timing` passes with the bounds above. `cargo test --workspace`: 6,172 passed, 0 failed, 35 ignored.

## Review

A fresh adversarial review (2026-11-16), on `main` at `282a9994` (`kotlin-collections`' performance fixes merged: 105 library files). It found no wrong code, wrong ABI or stale entry; it added three guards the change lacked, and documents.

- **R1. Inputs outside the key (D6, the deterministic-builds invariant): none found.** The pipeline's crates read no environment variable (`PRISM_CODE_STATS`, `PRISM_INSTRUCTION_STATS` and the cache's are read by `prism-cli` alone; `--inject-error` is armed in the runtime, the code being the same). `cfg(debug_assertions)` changes checks only, and Cranelift's verifier flag, which the target identity carries: the debug and release images differ in their identity string alone, their bodies byte for byte equal (1,437,368 bytes after the header). Features: the release build compiles `prism_codegen`, `prism_typechecker` and `prism_pipeline` once (counted with `-v` after an edit); `cargo test -p prism-cli` compiles `prism_typechecker` and `prism_pipeline` twice, the build script's copy without `test-support`, which adds only `test_prelude()`, so the claim "the same compiled code" holds for `prism`, not for that test build, where "the same source" holds and `the_shipped_library_is_the_library` is the backstop. A cross build (`--target`) runs the build script on the host and embeds the host's identity (triple and CPU flags), which the target never matches: every library file is compiled at run time there, correct and slow (`ROADMAP.md`). Runtime entries and descriptors are named by symbol and resolved at link, type ids are claimed from names (D-019): an entry's unit is the relocatable artifact the cache already shares between programs and processes. Library files see no member file; a workspace file's member modules are served like any library file.
- **R2. An entry is what a program compiles, not only what the library compiles.** `the_shipped_library_is_the_library` compiles the library in its own graph and order, with one linker: it could not see a unit that depended on the graph around it, the order, or the linker's state. `each_library_file_compiles_in_a_program_to_its_entry` compiles five programs (`examples/run`, the todo app, the counter, a map and a list program) whole from their sources without the image, in their own check order with one linker for workspace and library files, and compares 140 library files' ABI, summary, records and unit with their entries: equal.
- **R3. A type two files away.** `a_type_changed_two_files_away_recompiles_what_reaches_it`: an image built from a test library where `near` returns a `Mid` holding a `Far` of `far`, `near` importing `mid` alone; run with `Far` given another layout: `far`, `mid` and `near` are compiled (the ABI hash of `near` covers `Far`'s definition, which its export reaches), every other file is served, and the program reads the new layout.
- **R4. The ABI codec, fuzzed** (`crates/prism-mir/src/abi_codec_fuzz.rs`): random ABIs with every variant and field drawn, 400 seeds round-trip exactly and re-encode to their bytes, every prefix is rejected, no changed byte panics the decoder; over 200 seeds, a value changed at any one draw (a field, a length, a variant) encodes differently, decodes to itself, and hashes differently. The hand-written test missed a decode that swaps two fields of equal value (`is_open` and `is_override`, both `true` in it), which the fuzz catches (checked by making that swap). The hash leaves out, on purpose and correctly: type parameters' names (types name a parameter by index), a function parameter's default inputs (its default's text is hashed and they follow from it), a member parameter's default text (its generator is the class's; a caller depends on the inputs, which are hashed), a struct field default's inputs. A changed byte can decode to a plausible value (lengths are not canonical, and an entry's key is not checked at decode, by design): the bytes are the executable's own read-only data, trusted as its code is.
- **R5. Lazy parsing.** The users of a library file's syntax tree are seven call sites, each checked: Phase 1 and 2 of an unserved file, the builder, `E4043`'s quote (error path), the initializer hashes of an unserved file, and the dumps, whose graphs are built without the image. `prism fmt` and `prism abi` parse the path they are given. Runtime error locations inside library code are compiled into the units and are the fixtures' (`collections/errors-and-their-messages--remove-at-a-negative-index`: `at prism/collections/array_list.prism:116:43`, run with the image). The Phase 1 rule is transitive (a file is parsed when any import was), stricter than group 4's text says ("its direct importers"); `a_replaced_module_and_its_importers_are_parsed` cannot tell the two apart, since `prism/core/pair`'s only importer is `map_of`.
- **R6. Determinism.** A clean debug build of `prism-library-image` in a scratch target directory and the worktree's incremental one: identical images (SHA-256 `1d65ce12…`, before the rebase); release, the worktree's and a scratch directory's: identical (`a0c1fc71…`, 1,439,427 bytes, 105 files). No path, time or map order reaches the image.
- **R7. D11 by hand.** A type error added to `library/prism/core/pair.prism`: `cargo build` warns for `prism/core/pair` and `prism/collections/map_of` and succeeds; a program importing `/prism/core` alone runs with every file `precompiled`; one importing `/prism/core/pair` reports `E4005` at `prism/core/pair.prism:16:28` as without an image; the todo app runs under `--check-allocations`.
- **R8. The lost pipelining has no small fix.** Any crate depending on `prism-library-image` waits for its build script, which waits for the compiler crates to be compiled, not only their metadata; restoring the overlap needs the `prism` binary in a package of its own (depending on `prism-cli` and the image) and `prism-cli`'s integration tests, which name `CARGO_BIN_EXE_prism` and the image, with it. Recorded in `ROADMAP.md`; a release rebuild after touching `lower.rs` (and `prism-typechecker`) took 18.4 s at load averages 10 to 13.
- **R9. Costs on `282a9994`.** Release, `PRISM_ASSERT_TIMING=1 cold_start_timing`: todo 195.3 M (bound 207 M), map-set 236.8 M (250 M), one string 42.0 M (45 M); list 207.0 M; warm todo 76.0 M. The benchmark's first run after a build reported 168.9 M warm: a build cache identifies `prism` by its executable only once the file is two seconds old, and hashes a younger one at every run (about 90 M instructions); the benchmark now waits for the executable to settle before its warm runs (fixed in review). The image is 1,439,427 bytes for 105 files, `prism` 18,416,144 bytes. Rechecked on the final base `d844d74b` (`data-enum-sealed`'s objects and sealed types merged): todo 195.5 M, map-set 237.1 M, one string 41.9 M, warm todo 76.0 M; the image 1,441,052 bytes, `prism` 18,553,616 bytes; `cargo test --workspace` 6,208 passed, 0 failed, 35 ignored; the codec's fuzz covers the new `AbiClass` fields (objects, companions, sealed subtypes). `compile_timing` with `PRISM_ASSERT_TIMING=1`, all shapes, at load averages 6 to 15: no shape over a bound in instructions; `library-reach` x2.65 per x4 in instructions (12.1, 52.7, 85.5 M); one miss in time alone, `closures-kept-past-blocks` (borrow x4.62 per x4 in time, x4.01 in instructions, other processes using 22% of the cores), at x4.41 when run again alone, a stage this change does not touch; eight UNDECIDED in time (`interface-calls`, `generic-uses`) while other processes used 41 to 79% of the cores. `cargo test --workspace`: 6,180 passed, 0 failed, 35 ignored.
- **R10. Not reached.** A real-window run; `app_frame_timing`'s cold first frame (25 ms target) was not measured again here; the release suite (`cargo test --release`) of `library_tests.rs` was not run again (the debug and release image bodies being equal, R1). `cargo build -p prism-runtime` for `aarch64-linux-android`, `aarch64-apple-ios` and `aarch64-apple-ios-sim` succeeds; no cross build of `prism` itself was tried (R1).
