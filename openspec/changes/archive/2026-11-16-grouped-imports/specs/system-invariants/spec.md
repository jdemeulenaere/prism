## MODIFIED Requirements

### Requirement: Zero Mandatory Build Files and Zero Marker Files
A Prism workspace MUST require no build configuration files and no marker files (`.prism-root`, `.git`). The build graph MUST be readable from the files themselves: a file's dependencies are the files its import lines name, `import /core/fmt` from the root, `import doo` beside the importing file, one file per name of a group (`import /prism/compose/material3/{button, text}`), and the library's two member files, which declare the members of the built-in types, with no index of a directory and no analysis of the names a file uses.

#### Scenario: Pure path workspace root discovery
- **WHEN** the compiler discovers a project root
- **THEN** it derives the root path strictly by matching the file path against its declared package statement

#### Scenario: A file that nothing imports is not part of the build
- **WHEN** a directory holds a program's files and a file that none of them imports, whatever that file contains
- **THEN** the compiler never reads it, and it can neither break the program nor cause any of its files to be checked again

#### Scenario: A group names one file per name
- **WHEN** `app/main.prism` declares `import /lib/{text, math}`, and the directory `lib` also holds `draft.prism`, whatever it contains
- **THEN** the program's files are `app/main.prism`, `lib/text.prism` and `lib/math.prism`, and `lib/draft.prism` is never read
