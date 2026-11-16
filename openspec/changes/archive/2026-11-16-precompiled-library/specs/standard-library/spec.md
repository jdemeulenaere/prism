## MODIFIED Requirements

### Requirement: The Compiler Ships the Library
The `prism` executable MUST contain the source of every library file and MUST NOT read library files from disk. The sources MUST be the `.prism` files under the top-level `library/` directory of the compiler's repository, the module `prism/<path>` being the file `library/prism/<path>.prism`, a file of the package `prism` or of a package below it ("The Library's Files"). It MUST also contain the precompiled library, which `cargo build` makes from those sources.

#### Scenario: A library module is imported
- **WHEN** `app/main.prism` declares `import /prism/core`, `import /prism/system` and `fun main() { println(1); exitProcess(3) }`, in a workspace with no `prism` directory
- **THEN** `prism run app/main.prism` prints `1` and exits with status 3

#### Scenario: The composer module is not in the prelude
- **WHEN** `prism check --explain-cache main.prism` runs on a file without imports, and again after the file declares `import /prism/composer`
- **THEN** the first explanation names no `prism/composer.prism`, and the second names it

### Requirement: Library Modules Compile Like Workspace Files
A library file MUST go through every stage a workspace file does, when the compiler is built: Phase 1 extracts its ABI, Phase 2 checks its bodies, and its code is a unit of its own. Its generics are instantiated per program. A program MUST take from the precompiled library each library file it reaches whose entry is for that file's inputs (`compilation-and-abi`), and MUST NOT parse, check or compile such a file. Of the other library files it MUST parse only those it reaches.

#### Scenario: Unreached modules are not parsed
- **WHEN** `prism check --explain-cache main.prism` runs on a file without imports
- **THEN** its file lines name `prism/core/primitives.prism`, `prism/collections/list.prism` and `main.prism`, and no other library file

#### Scenario: An imported module is parsed
- **WHEN** `prism check --explain-cache main.prism` runs on a file that declares `import /prism/compose/runtime/remember`
- **THEN** its file lines name the two member files, `prism/compose/runtime/remember.prism` and `main.prism`, and no other library file

#### Scenario: A cold start compiles no library file
- **WHEN** `PRISM_CACHE=off prism run --explain-cache --headless examples/apps/todo/main.prism` runs on a release build
- **THEN** every line of a library file reads `  precompiled <path>`, the app's three files read `  checked`, and a Rust test counting the parses of a run of it finds none of a library file

## ADDED Requirements

### Requirement: The Precompiled Library Matches Its Sources
For the target of the machine that built it, the precompiled library MUST hold, for every library file that passes its checks, exactly what compiling that file from its embedded source gives: its ABI and ABI hash, its summary, its generic records and its code. The library's tests MUST compile every bundled file from its source and fail, naming the file, where an entry differs or is missing.

#### Scenario: The shipped library is the library
- **WHEN** a Rust test of `library_tests.rs` compiles every bundled library file from its source with the precompiled library disabled, and compares each result with the precompiled entry of that file
- **THEN** every file has an entry, and each entry's ABI hash, summary, records and code are byte for byte those of the fresh compilation

### Requirement: A Library File That Does Not Compile Is Left Out
A library file that fails its checks or its code generation when the compiler is built MUST be left out of the precompiled library with every library file that imports it, directly or not, with a build warning naming each; building the compiler MUST NOT fail for it. A program that reaches such a file MUST compile it from its source, reporting its errors as for any library file.

#### Scenario: A broken library module is compiled at run time
- **WHEN** a Rust test builds a precompiled library from the bundled library with `prism/core/pair` replaced by a module holding a type error, and a program importing `/prism/collections/map_of` runs with it
- **THEN** the builder names `prism/core/pair` and the files that import it as left out, and the run reports the type error at `prism/core/pair.prism` with the location it reports today
