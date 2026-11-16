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
The formatter MUST print a group as its directory path, `/` and its names in braces, with one space after each comma and none inside the braces: on one line when it fits, filled otherwise ("Long Import Groups Are Filled"), and as a list of "Breaking Lists" when written with a trailing comma or a comment inside the braces. A group of one without a comment MUST be printed as a plain import line. Import lines are never merged into a group nor split.

#### Scenario: A group formatted
- **WHEN** formatting `import  / prism/compose/material3/ {  button ,text }\nimport {model,view}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/{button, text}\nimport {model, view}\n\nfun main() {}\n`

#### Scenario: A trailing comma keeps a group one name per line
- **WHEN** formatting `import /prism/compose/material3/{button, text,}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/{\n    button,\n    text,\n}\n\nfun main() {}\n`

#### Scenario: A group of one is a plain import
- **WHEN** formatting `import /prism/compose/material3/{text}\nimport {model}\nfun main() {}`
- **THEN** the result is `import /prism/compose/material3/text\nimport model\n\nfun main() {}\n`

#### Scenario: Import lines are neither merged nor split
- **WHEN** formatting `import /a/b\nimport /a/c\nimport /a/{d, e}\nfun main() {}`
- **THEN** the result is `import /a/b\nimport /a/c\nimport /a/{d, e}\n\nfun main() {}\n`: three import lines, the last a group

### Requirement: Long Import Groups Are Filled
A group without a trailing comma or a comment inside its braces that does not fit on one line MUST be filled: its names packed up to the line width, the first line holding `import`, the directory, `{` and the names that fit after it, each later line indented one level, a name that does not fit on a line starting the next, and `}` after the last name, on the last line. A filled group holds no trailing comma, so formatting it again fills it again.

#### Scenario: A group too long for a line is filled
- **WHEN** formatting `import /prism/compose/foundation/{background, basic_text, basic_text_field, border, clickable, toggleable, lazy_column, scroll}\nfun main() {}`
- **THEN** the result is `import /prism/compose/foundation/{background, basic_text, basic_text_field, border, clickable,\n    lazy_column, scroll, toggleable}\n\nfun main() {}\n`: the names sorted, the first line 94 characters long

#### Scenario: A group written one name per line is filled
- **WHEN** formatting a group of the fourteen files `alignment` to `text_unit` of `/prism/compose/ui`, written one name per line without a trailing comma
- **THEN** the result is `import /prism/compose/ui/{alignment, color, constraints, dp, layout, layout_modifier, measurable,\n    measure_scope, modifier, placeable, run_app, shape, text_style, text_unit}`: two lines

#### Scenario: A group whose first name does not fit starts its names on the next line
- **WHEN** formatting a group whose directory is so long that `import`, the directory, `{` and its first name make a line longer than 100 characters
- **THEN** the first line ends with `{`, and the names are filled from the next line, indented one level
