## MODIFIED Requirements

### Requirement: Import Declarations
An import MUST be a root-anchored import, `/` and identifiers separated by `/` (`import /core/fmt`), or a sibling import, one identifier (`import doo`). An import that ends in `.*`, or that is followed by `as` and a name, MUST be rejected with `E2001`, whose message says that an import names a file and that there is no star import, or no import alias.

#### Scenario: The import forms
- **WHEN** parsing `import /a/b` and `import b`
- **THEN** they are a root-anchored import of `a/b` and a sibling import of `b`

#### Scenario: Malformed imports rejected
- **WHEN** parsing `import a.b.*`, `import /a/b/*`, `import a.b.C as D`, `import /a/b as c` or `import *`
- **THEN** the parser reports `E2001` for each, the first two saying that an import names one file and the next two that an import takes no alias

#### Scenario: The word as stays an identifier
- **WHEN** parsing `fun f(as: Int): Int = as + 1`
- **THEN** it parses, `as` naming the parameter
