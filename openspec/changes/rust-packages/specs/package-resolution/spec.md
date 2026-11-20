## MODIFIED Requirements

### Requirement: Import Resolution and Workspace Anchoring
The resolver MUST resolve each import to a verified `.prism` file on disk, a sibling or a root-anchored one, or, when no such file exists, to a directory of that path holding a `Cargo.toml`, a Rust module (`rust-interop`). A root-anchored import of two or more segments whose first segment is `prism` MUST instead resolve to the bundled library file of that path. Import paths MUST consist of identifier segments only.

#### Scenario: Root-anchored import with leading slash
- **WHEN** a source file declares `import /core/fmt`
- **THEN** the target resolves to `<workspace_root>/core/fmt.prism`

#### Scenario: Sibling import without leading slash
- **WHEN** a file in `<workspace_root>/app/ui/` declares `import widgets`
- **THEN** the target resolves to `<workspace_root>/app/ui/widgets.prism`

#### Scenario: Import of a library module
- **WHEN** a source file declares `import /prism/system`
- **THEN** the target is the bundled file `prism/system`, and an import of a file the library does not have (`import /prism/nothing`) fails with `FileNotFound` (`E1002`), naming the bundled library

#### Scenario: Import of a Rust crate
- **WHEN** a source file declares `import /core` or, beside it, `import core`, the workspace holds `core/Cargo.toml` and no `core.prism`
- **THEN** the target is the Rust module of the directory `<workspace_root>/core`, whose module path is `core`, and the directory's other files are read by cargo alone

#### Scenario: Target file does not exist
- **WHEN** an import targets a non-existent file on disk
- **THEN** resolution MUST fail with diagnostic `FileNotFound` (`E1002`)

#### Scenario: Import attempting directory traversal
- **WHEN** an import path contains `.` or `..` path segments (`import ../x`, `import ./x`, `import /a/../x`)
- **THEN** parsing MUST fail with a syntax error (`E2001`) whose message says import paths cannot contain `.` or `..` and suggests a root-anchored import

#### Scenario: Invalid import path rejected by resolution
- **WHEN** a file imports itself by a root-anchored or a sibling import
- **THEN** resolution MUST reject the import with `InvalidImportPath` (`E1006`)

#### Scenario: A dotted import names the import to write
- **WHEN** a file declares `import shop.models.Order`, as a Kotlin file would, or `import shop.models.first`
- **THEN** parsing fails with a syntax error (`E2001`) at the first dot, whose message says that an import names a file, written `import /shop/models` from the root or `import models` beside the importing file, and `/shop/models/first` or `first` for the second

#### Scenario: A directory is not imported
- **WHEN** a file declares `import /prism/compose/material3`, a directory of the bundled library, or `import /shop` where the workspace holds the directory `shop` with no `Cargo.toml` and no `shop.prism`
- **THEN** resolution fails with `FileNotFound` (`E1002`), and for the library directory its help lists the files of that directory, each as the import to write

#### Scenario: Import target escaping workspace boundary
- **WHEN** an import resolves to a path outside the discovered workspace root (such as through a symlink)
- **THEN** resolution MUST reject the target with `WorkspaceBoundaryViolation` (`E1005`)

## ADDED Requirements

### Requirement: A Rust Module Is Built Once per Graph
The graph of a program MUST ask for the binding records of all its Rust modules at once, after every Prism file is reached, so that one build serves them all; a Rust module MUST import nothing and see no member module. A module whose crate does not build or whose records cannot be read MUST be `E1011` at the import that names it.

#### Scenario: Two files import one crate
- **WHEN** `ui/main.prism` and `ui/view.prism` both declare `import /core`
- **THEN** the graph holds one Rust module `core`, and cargo is started at most once
