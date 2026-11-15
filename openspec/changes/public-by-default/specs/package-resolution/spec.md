## ADDED Requirements

### Requirement: The Entry Point Is Not a Name of Its Package
A top-level function named `main` without a receiver MUST NOT be among its package's names, whatever its modifier: it MUST clash with no other file's `main`, MUST NOT be found by another file, and a file that declares it MUST NOT reach another file through that name.

#### Scenario: Two programs in one directory
- **WHEN** `app/main.prism` declares `package app` and `fun main() { println(1) }`, `app/large.prism` declares `package app` and `fun main() { val n: Int = "two" }`, and `prism run --check-allocations app/main.prism` runs
- **THEN** it prints `1` with status 0: the two do not clash, and `app/large.prism` is outlined and never checked

#### Scenario: Another file's entry point is not found
- **WHEN** `app/tool.prism` of that package declares `fun again() { main() }`
- **THEN** the type checker emits `E4001` for `main`

## MODIFIED Requirements

### Requirement: Files of a Package Share a Namespace
The files of the package `a.b` MUST be the `.prism` files directly in `<root>/a/b/`, and those of the root package the files directly in the root. A file MUST see every declaration of its package's other files that is not private, without an import, as it sees its own.

#### Scenario: A declaration of another file of the package
- **WHEN** `app/widgets.prism` declares `package app` and `package fun button(): Int = 1`, and `app/main.prism` declares `package app` and `fun main(): Int = button()`, with no import
- **THEN** `prism check app/main.prism` succeeds, the call resolving to `app/widgets::button`

#### Scenario: A private declaration stays in its file
- **WHEN** `app/widgets.prism` declares `package app` and `private fun secret(): Int = 1`, and `app/main.prism` declares `package app` and `fun main(): Int = secret()`
- **THEN** the type checker emits `E4001` for `secret`

#### Scenario: Files of the root package
- **WHEN** `/workspace/util.prism` declares `public fun twice(n: Int): Int = n * 2` and `/workspace/main.prism` declares `fun main(): Int = twice(2)`, neither with a package declaration
- **THEN** `prism check /workspace/main.prism` succeeds

#### Scenario: An unmarked declaration of another file of the package
- **WHEN** `app/widgets.prism` declares `package app` and `fun button(): Int = 1`, and `app/main.prism` declares `package app` and `fun main(): Int = button()`, with no import
- **THEN** `prism check app/main.prism` succeeds, the call resolving to `app/widgets::button`

### Requirement: Package Imports
`import a.b.C` MUST bring the declarations named `C` of the package `a.b` into the file: a path of two or more segments separated by dots, the last being the name and the others the package. A package that neither a directory under the root nor the library gives, or that has no non-private declaration of that name, MUST fail resolution with `UnresolvedImport` (`E1010`), whether or not the name is used.

#### Scenario: Importing one name
- **WHEN** `lib/text.prism` declares `package lib`, `public fun shout(s: &String): String = s.clone()` and `public fun whisper(s: &String): String = s.clone()`, and `app/main.prism` declares `package app`, `import lib.shout` and `fun f(): String = shout("a") + whisper("a")`
- **THEN** `shout` resolves to `lib/text::shout`, and the type checker emits `E4001` for `whisper`

#### Scenario: An import that names nothing
- **WHEN** a file of that workspace declares `import lib.nothing`, or `import nowhere.thing`
- **THEN** resolution fails with `E1010`, saying that the package `lib` declares no `nothing`, or that there is no package `nowhere`

#### Scenario: An import of a private name
- **WHEN** `lib/text.prism` also declares `private fun hidden(): Int = 1`, and a file of another package declares `import lib.hidden`
- **THEN** resolution fails with `E1010`, saying that `hidden` is private to `lib/text.prism`

#### Scenario: An import of a declaration without a written type
- **WHEN** `lib/text.prism` also declares `fun twice(n: Int) = n * 2`, and a file of another package declares `import lib.twice` and `fun f(): Int = twice(1)`
- **THEN** resolution succeeds, the name being one the package declares, and the type checker emits `E4042` for the call (`type-system`)

### Requirement: Two Files of a Package Do Not Declare One Name
Two files of a package MUST NOT both declare a non-private function, value or type of one name, nor a non-private extension of one name, receiver type name and context: resolution MUST fail with `ConflictingPackageDeclarations` (`E1009`), naming both files, for every program that references the package. A private declaration MUST clash with nothing outside its file.

#### Scenario: A name declared by two files
- **WHEN** `app/a.prism` and `app/b.prism` both declare `package app` and `package fun helper(): Int = 1`, and `app/main.prism` declares `package app` and `fun main() {}`
- **THEN** `prism check app/main.prism` fails with `E1009`, naming `helper`, `app/a.prism` and `app/b.prism`

#### Scenario: Private names and extensions of different receivers do not clash
- **WHEN** `app/a.prism` declares `private fun helper(): Int = 1` and `package fun Int.label(): String = "i"`, and `app/b.prism` declares `private fun helper(): Int = 2` and `package fun String.label(): String = "s"`, both in the package `app`
- **THEN** `prism check app` succeeds

#### Scenario: A struct and a value of one name in two files
- **WHEN** `app/a.prism` declares `package struct Gap : Copy { val size: Int }` and `app/b.prism` declares `package val Gap: Int = 0`, both in the package `app`
- **THEN** `prism check app` fails with `E1009`

#### Scenario: An unmarked name declared by two files
- **WHEN** `app/a.prism` declares `package app` and `fun helper(): Int = 1`, `app/b.prism` declares `package app` and `fun helper() = 2`, whose type is not written, and `app/main.prism` declares `package app` and `fun main() {}`
- **THEN** `prism check app/main.prism` fails with `E1009`, naming `helper`, `app/a.prism` and `app/b.prism`
