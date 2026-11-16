## ADDED Requirements

### Requirement: A Precompiled Library File Serves Only Its Own Inputs
A program MUST take a library file from the precompiled library only when the file's source is exactly the source its entry was built from, each of its direct imports has the ABI hash the entry was built against, and the program's target identity (`build-cache`) is the one the entry was built for: the inputs of its check and code keys, the compiler aside. Otherwise the file MUST be compiled from its source like any file.

#### Scenario: A replaced module with a new ABI recompiles its importers
- **WHEN** a Rust test runs a program importing `/prism/collections/map_of` with the bundled library in which `prism/core/pair` is replaced by its source with one more public function
- **THEN** `--explain-cache` lists `prism/core/pair.prism` and every library file the program reaches that imports it directly as `checked`, and every other library file as `precompiled`

#### Scenario: A replaced module with the same ABI is compiled alone
- **WHEN** the same test replaces `prism/core/pair` by its source with one more private function instead
- **THEN** `--explain-cache` lists `prism/core/pair.prism` as `checked` and every other library file, its importers included, as `precompiled`, and the program prints what it prints with the bundled library

#### Scenario: Another target compiles the library
- **WHEN** a Rust test runs the todo app headless with a precompiled library whose recorded target identity differs from the process's
- **THEN** `--explain-cache` lists every library file as `checked`, and the dump of the app's first frame is the one the shipped library gives
