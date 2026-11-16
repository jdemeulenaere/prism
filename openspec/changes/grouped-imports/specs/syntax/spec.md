## MODIFIED Requirements

### Requirement: Import Declarations
An import MUST be a root-anchored import, `/` and identifiers separated by `/` (`import /core/fmt`), a sibling import, one identifier (`import doo`), or a group of names of one directory ("Grouped Imports"). A path with a dot (`import a.b.C`), a sibling path with a `/`, a `*` in place of a name, and an `as` after the path MUST each be rejected with `E2001`, whose message says that an import names one file and, for a dotted path, the import to write.

#### Scenario: The import forms
- **WHEN** parsing `import /a/b` and `import b`
- **THEN** they are a root-anchored import of `a/b` and a sibling import of `b`

#### Scenario: Malformed imports rejected
- **WHEN** parsing `import a.b.*`, `import *`, `import a.b.C as D`, `import /a/b as c`, `import a.b.C`, `import /a.b` or `import a/b`
- **THEN** the parser reports `E2001` for each, the first two saying that an import names one file, the next two that an import takes no alias, and the last three that an import names a file, with the root-anchored and the sibling import to write

#### Scenario: The word as stays an identifier
- **WHEN** parsing `fun f(as: Int): Int = as + 1`
- **THEN** it parses, `as` naming the parameter

## ADDED Requirements

### Requirement: Grouped Imports
An import line MAY end in braces holding one or more file names of one directory, separated by commas, with an optional trailing comma, on one line or several: after a root-anchored directory (`import /a/b/{c, d}`), after the root (`import /{c, d}`), or alone, for files beside the importing file (`import {c, d}`). It MUST parse as one import per name, in written order: a root-anchored import of the directory's path and the name, or a sibling import of the name.

#### Scenario: The grouped forms
- **WHEN** parsing `import /a/b/{c, d}`, `import /{e, f}` and `import {g, h}`
- **THEN** the file's imports are, in order, root-anchored imports of `a/b/c`, `a/b/d`, `e` and `f`, and sibling imports of `g` and `h`, each located at its name

#### Scenario: A group over several lines
- **WHEN** parsing `import /prism/compose/material3/{\n    button,\n    text,\n}\nfun main() {}`
- **THEN** the file's imports are root-anchored imports of `prism/compose/material3/button` and `prism/compose/material3/text`, and its declaration is `main`

#### Scenario: A group of one and a repeated name
- **WHEN** parsing `import /a/{b}` and `import /a/{b, b}`
- **THEN** the first is one root-anchored import of `a/b`, and the second two

#### Scenario: Malformed groups rejected
- **WHEN** parsing `import /a/{}`, `import /a/{b/c}`, `import /a/{b.c}`, `import /a/{b, {c}}`, `import /a/{..}`, `import /a/{*}`, `import a/{b}`, `import /a/{b}/c`, `import /a/{b} as c`, `import /a/{b as c}` or `import /a/{b, c`
- **THEN** the parser reports `E2001` for each, at the token that is wrong: the first saying that a group names at least one file, the next three that each name of a group is one file of its directory, `{..}` that import paths cannot contain `.` or `..`, `{*}` that there is no star import, `import a/{b}` that an import names a file, `import /a/{b}/c` that a group ends its import, the two with `as` that an import takes no alias, and the last that a `}` is expected
