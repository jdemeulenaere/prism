## ADDED Requirements

### Requirement: A Grouped Import Is One Import per Name
A grouped import line (`syntax`, "Grouped Imports") MUST resolve exactly as its expansion, one import line per name in written order: every rule of "Import Resolution and Workspace Anchoring" and "Only Imported Files Are Read" applies to each name, and the file's direct imports, its graph and what it reads MUST be those of the expansion.

#### Scenario: A group resolves as its lines
- **WHEN** `app/main.prism` declares `import /lib/{text, math}` and `import {model, view}`, and a Rust test of the resolver builds its graph, and the graph of the same file with `import /lib/text`, `import /lib/math`, `import model` and `import view` instead
- **THEN** both graphs hold the same files, and `app/main.prism`'s direct imports are `lib/text.prism`, `lib/math.prism`, `app/model.prism` and `app/view.prism` in that order in both

#### Scenario: A grouped program runs
- **WHEN** `app/main.prism` declares `package app`, `import /prism/{core}`, `import /lib/{text, math}` and a `main` that prints `twice(1)` of `lib/math.prism` and `greet()` of `lib/text.prism`
- **THEN** `prism run --check-allocations app/main.prism` prints `2` and the greeting

#### Scenario: A missing name in a group
- **WHEN** `app/main.prism` declares `import /lib/{text, nothing}` where `lib/text.prism` exists and `lib/nothing.prism` does not, or `import /prism/compose/material3/{text, nothing}`
- **THEN** `prism check app/main.prism` fails with `FileNotFound` (`E1002`) for `/lib/nothing`, or `/prism/compose/material3/nothing`, located at `nothing` in `app/main.prism`

#### Scenario: A directory named in a group
- **WHEN** `app/main.prism` declares `import /prism/compose/{material3}`
- **THEN** resolution fails with `FileNotFound` (`E1002`) for `/prism/compose/material3`, whose help lists the files of that directory, as for `import /prism/compose/material3`

#### Scenario: A file imports itself in a group
- **WHEN** `app/main.prism` declares `import {helper, main}`
- **THEN** resolution fails with `InvalidImportPath` (`E1006`) located at `main`

#### Scenario: A name imported twice
- **WHEN** `app/main.prism` declares `import /lib/{text, text}` and `import /lib/text`, and calls `greet()` of `lib/text.prism`
- **THEN** it checks with no error: the three imports name one file, which the file imports once

### Requirement: Import Errors Name Their Place
A `FileNotFound` (`E1002`), `WorkspaceBoundaryViolation` (`E1005`) or `InvalidImportPath` (`E1006`) of an import MUST be shown at the import's place: the importing file, line and column of the import line, or of the name in a group, since a grouped name's path is not written whole in the file.

#### Scenario: A missing file is shown at its import
- **WHEN** `app/main.prism` declares `package app` and, on line 5, `import /lib/nothing`, and `prism check app/main.prism` runs from the workspace root
- **THEN** the diagnostic `error[E1002]` shows `--> app/main.prism:5:1` and quotes the import line, with a caret under its first column; a name in a group is shown at its own column
