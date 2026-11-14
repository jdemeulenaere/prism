## ADDED Requirements

### Requirement: Import Declarations
An import MUST be one of: a package import, two or more identifiers separated by dots, which MAY end in `.*` or be followed by `as` and an identifier; a root-anchored import, `/` and identifiers separated by `/`; or a sibling import, one identifier. `as` MUST be a keyword only there. Separators MUST NOT be mixed, and `.*` and `as` MUST NOT be combined (`E2001`).

#### Scenario: The import forms
- **WHEN** parsing `import a.b.C`, `import a.b.*`, `import a.b.C as D`, `import /a/b` and `import b`
- **THEN** they are a package import of `C` in `a.b`, a star import of `a.b`, a package import of `C` in `a.b` under the name `D`, a root-anchored import of `a/b` and a sibling import of `b`

#### Scenario: Malformed imports rejected
- **WHEN** parsing `import /a.b`, `import a/b`, `import a.*.b`, `import a.b.* as c` or `import a.b as`
- **THEN** the parser reports `E2001` for each

#### Scenario: The word as stays an identifier
- **WHEN** parsing `fun f(as: Int): Int = as + 1`
- **THEN** it parses, `as` naming the parameter

### Requirement: The internal Modifier
`internal` MUST be accepted wherever `public`, `package` and `private` are: before a top-level declaration, and before `val` or `var` of a struct field. It MUST be a keyword only in those positions, and a declaration or field MUST carry at most one visibility modifier (`E2001`).

#### Scenario: Internal declarations and fields
- **WHEN** parsing `internal fun helper(): Int = 1`, `internal val limit: Int = 3` and `internal struct NodeId : Copy { internal val word: Int }`
- **THEN** each declaration, and the field, has internal visibility

#### Scenario: The word internal stays an identifier
- **WHEN** parsing `fun f(internal: Int): Int = internal + 1`
- **THEN** it parses, `internal` naming the parameter

#### Scenario: Two visibility modifiers rejected
- **WHEN** parsing `public internal fun f(): Int = 1`
- **THEN** the parser reports `E2001`
