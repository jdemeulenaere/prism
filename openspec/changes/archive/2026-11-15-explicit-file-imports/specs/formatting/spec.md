## MODIFIED Requirements

### Requirement: File Structure
The formatter MUST put exactly one blank line after the package declaration and after the last import when something follows them, and print import paths with `/` between segments. The output MUST end with exactly one newline, and an input without declarations or comments MUST format to the empty file. Every line MUST end with `\n`: `\r\n` line endings, in code and in comments, are normalized. A leading byte order mark is dropped, as `rustfmt` does, so the output never starts with one.

#### Scenario: Package and imports separated
- **WHEN** formatting `package app\nimport /core/fmt\nimport util\nfun main() {}`
- **THEN** the result is `package app\n\nimport /core/fmt\nimport util\n\nfun main() {}\n`

#### Scenario: Line endings normalized
- **WHEN** running `prism fmt main.prism` on a file containing `val x = 1 // one\r\nval y = 2\r\n`, laid out canonically apart from its line endings
- **THEN** the file then contains `val x = 1 // one\nval y = 2\n` and the command prints `main.prism`

#### Scenario: Leading byte order mark dropped
- **WHEN** running `prism fmt main.prism` on a file that starts with a byte order mark (U+FEFF) followed by `val x = 1\n`
- **THEN** the file then contains `val x = 1\n` without the mark and the command prints `main.prism`

### Requirement: Imports Are Sorted
The formatter MUST print a file's imports sorted by path, a root-anchored path (`/a/b`) comparing as its text with the leading `/`, so root-anchored imports come before sibling ones, and imports of the same path keeping their order. When a comment lies between the first and the last import, the formatter MUST keep the imports in their written order.

#### Scenario: Imports sorted by path
- **WHEN** formatting `package app\nimport widgets\nimport /prism/core\nimport /app/model\nimport /prism/collections/map\nfun main() {}`
- **THEN** the result is `package app\n\nimport /app/model\nimport /prism/collections/map\nimport /prism/core\nimport widgets\n\nfun main() {}\n`

#### Scenario: Imports with comments among them are kept in order
- **WHEN** formatting `import widgets\n// The core.\nimport /prism/core\nfun main() {}`
- **THEN** the result is `import widgets\n// The core.\nimport /prism/core\n\nfun main() {}\n`
