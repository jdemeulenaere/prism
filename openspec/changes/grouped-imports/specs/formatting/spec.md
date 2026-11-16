## MODIFIED Requirements

### Requirement: Imports Are Sorted
The formatter MUST print a file's import lines sorted by their text after `import`, a root-anchored path (`/a/b`) comparing with its leading `/`, so root-anchored imports come before sibling ones, a group comparing as its directory followed by `/{`, and lines of the same text keeping their order, and the names of a group sorted the same way. When a comment lies between the first import and the end of the last import line, the formatter MUST keep the imports and the names in their written order.

#### Scenario: Imports sorted by path
- **WHEN** formatting `package app\nimport widgets\nimport /prism/core\nimport /app/model\nimport /prism/collections/map\nfun main() {}`
- **THEN** the result is `package app\n\nimport /app/model\nimport /prism/collections/map\nimport /prism/core\nimport widgets\n\nfun main() {}\n`

#### Scenario: Imports with comments among them are kept in order
- **WHEN** formatting `import widgets\n// The core.\nimport /prism/core\nfun main() {}`
- **THEN** the result is `import widgets\n// The core.\nimport /prism/core\n\nfun main() {}\n`

#### Scenario: Groups and their names sorted
- **WHEN** formatting `import {view, model}\nimport /prism/compose/ui/{unit, modifier}\nimport /prism/compose/ui/graphics/color\nimport /prism/compose/ui/dp\nimport /app/theme\nfun main() {}`
- **THEN** the result is `import /app/theme\nimport /prism/compose/ui/dp\nimport /prism/compose/ui/graphics/color\nimport /prism/compose/ui/{modifier, unit}\nimport {model, view}\n\nfun main() {}\n`

#### Scenario: A comment in a group keeps the written order
- **WHEN** formatting `import /b/{d, c /* the c */}\nimport /a/x\nfun main() {}`
- **THEN** the result is `import /b/{d, c /* the c */}\nimport /a/x\n\nfun main() {}\n`

## ADDED Requirements

### Requirement: Import Groups Are Printed
The formatter MUST print a group as its directory path, `/` and its names in braces, a list of "Breaking Lists" with one space after each comma and none inside the braces, and a group of one, without a comment inside it, as a plain import line. It MUST otherwise keep each import line as written: it never merges lines into a group nor splits a group into lines.

#### Scenario: A group formatted
- **WHEN** formatting `import  / prism/compose/material3/ {  button ,text }\nimport {model,view}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/{button, text}\nimport {model, view}\n\nfun main() {}\n`

#### Scenario: A trailing comma keeps a group one name per line
- **WHEN** formatting `import /prism/compose/material3/{button, text,}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/{\n    button,\n    text,\n}\n\nfun main() {}\n`

#### Scenario: A group too long for a line is broken
- **WHEN** formatting a group of `/prism/compose/foundation` whose names, joined, would make the line longer than 100 characters
- **THEN** the result holds `import /prism/compose/foundation/{`, then each name on a line of its own, indented one level and followed by a comma, then `}`

#### Scenario: A group of one is a plain import
- **WHEN** formatting `import /prism/compose/material3/{text}\nimport {model}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/text\nimport model\n\nfun main() {}\n`

#### Scenario: Import lines are neither merged nor split
- **WHEN** formatting `import /a/b\nimport /a/c\nimport /a/{d, e}\nfun main() {}`
- **THEN** the result is `import /a/b\nimport /a/c\nimport /a/{d, e}\n\nfun main() {}\n`: three import lines, the last a group
