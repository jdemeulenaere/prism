## MODIFIED Requirements

### Requirement: Import Declarations
An import MUST be a root-anchored import, `/` and identifiers separated by `/` (`import /core/fmt`), or a sibling import, one identifier (`import doo`). A path with a dot (`import a.b.C`), a sibling path with a `/`, a `*` in place of a name, and an `as` after the path MUST each be rejected with `E2001`, whose message says that an import names one file and, for a dotted path, the import to write.

#### Scenario: The import forms
- **WHEN** parsing `import /a/b` and `import b`
- **THEN** they are a root-anchored import of `a/b` and a sibling import of `b`

#### Scenario: Malformed imports rejected
- **WHEN** parsing `import a.b.*`, `import *`, `import a.b.C as D`, `import /a/b as c`, `import a.b.C`, `import /a.b` or `import a/b`
- **THEN** the parser reports `E2001` for each, the first two saying that an import names one file, the next two that an import takes no alias, and the last three that an import names a file, with the root-anchored and the sibling import to write

#### Scenario: The word as stays an identifier
- **WHEN** parsing `fun f(as: Int): Int = as + 1`
- **THEN** it parses, `as` naming the parameter
