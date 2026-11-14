## ADDED Requirements

### Requirement: The internal Modifier Is Printed as Written
The formatter MUST print `internal` where it is written, before a top-level declaration or a struct field, as it prints `public`, `package` and `private`, with one space after it.

#### Scenario: Internal declarations and fields
- **WHEN** formatting `internal   fun f(): Int = 1` and `struct S { internal  val n: Int }`
- **THEN** the results are `internal fun f(): Int = 1` and `struct S { internal val n: Int }`

## MODIFIED Requirements

### Requirement: File Structure
The formatter MUST put exactly one blank line after the package declaration and after the last import when something follows them, and print import paths with `/` or `.` between segments. The output MUST end with exactly one newline, and an input without declarations or comments MUST format to the empty file. Every line MUST end with `\n`: `\r\n` line endings, in code and in comments, are normalized. A leading byte order mark is dropped, as `rustfmt` does, so the output never starts with one.

#### Scenario: Package and imports separated
- **WHEN** formatting `package app\nimport /core/fmt\nimport util\nfun main() {}`
- **THEN** the result is `package app\n\nimport /core/fmt\nimport util\n\nfun main() {}\n`

#### Scenario: Line endings normalized
- **WHEN** running `prism fmt main.prism` on a file containing `val x = 1 // one\r\nval y = 2\r\n`, laid out canonically apart from its line endings
- **THEN** the file then contains `val x = 1 // one\nval y = 2\n` and the command prints `main.prism`

#### Scenario: Leading byte order mark dropped
- **WHEN** running `prism fmt main.prism` on a file that starts with a byte order mark (U+FEFF) followed by `val x = 1\n`
- **THEN** the file then contains `val x = 1\n` without the mark and the command prints `main.prism`

#### Scenario: Package imports printed
- **WHEN** formatting `package app\nimport  a.b.C  as  D\nimport a . b . *\nfun main() {}`
- **THEN** the result is `package app\n\nimport a.b.*\nimport a.b.C as D\n\nfun main() {}\n`: a package import keeps its dots, its `.*` and its alias, with single spaces around `as`

### Requirement: Imports Are Sorted
The formatter MUST print a file's imports sorted by the text printed after `import`, a root-anchored path (`/a/b`) comparing with its leading `/`, so root-anchored imports come first, and imports of the same path keeping their order. When a comment lies between the first and the last import, the formatter MUST keep the imports in their written order.

#### Scenario: Imports sorted by path
- **WHEN** formatting `package app\nimport widgets\nimport /prism/core\nimport /app/model\nimport /prism/collections\nfun main() {}`
- **THEN** the result is `package app\n\nimport /app/model\nimport /prism/collections\nimport /prism/core\nimport widgets\n\nfun main() {}\n`

#### Scenario: Imports with comments among them are kept in order
- **WHEN** formatting `import widgets\n// The core.\nimport /prism/core\nfun main() {}`
- **THEN** the result is `import widgets\n// The core.\nimport /prism/core\n\nfun main() {}\n`

#### Scenario: Imports of every form sorted
- **WHEN** formatting `import widgets\nimport androidx.compose.runtime.remember\nimport /lib/text\nimport androidx.compose.runtime.*\nfun main() {}`
- **THEN** the result is `import /lib/text\nimport androidx.compose.runtime.*\nimport androidx.compose.runtime.remember\nimport widgets\n\nfun main() {}\n`
