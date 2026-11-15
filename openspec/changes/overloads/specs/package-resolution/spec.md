# Spec Delta: package-resolution

## MODIFIED Requirements

### Requirement: Two Files of a Package Do Not Declare One Name
Two files of a package MUST NOT both declare a non-private value or type of one name, nor one a function and the other a value or type of its name: resolution MUST fail with `ConflictingPackageDeclarations` (`E1009`), naming both files. Functions of one name, and extensions of one name and receiver, MAY be declared by several files: they are overloads, and those of equal parameter types are `E4012` at a call both accept. A private declaration MUST clash with nothing outside its file.

#### Scenario: A name declared by two files
- **WHEN** `app/a.prism` and `app/b.prism` both declare `package app` and `package val limit: Int = 1`, and `app/main.prism` declares `package app` and `fun main() {}`
- **THEN** `prism check app/main.prism` fails with `E1009`, naming `limit`, `app/a.prism` and `app/b.prism`

#### Scenario: Private names and extensions of different receivers do not clash
- **WHEN** `app/a.prism` declares `fun helper(): Int = 1` and `package fun Int.label(): String = "i"`, and `app/b.prism` declares `fun helper(): Int = 2` and `package fun String.label(): String = "s"`, both in the package `app`
- **THEN** `prism check app` succeeds

#### Scenario: A struct and a value of one name in two files
- **WHEN** `app/a.prism` declares `package struct Gap : Copy { val size: Int }` and `app/b.prism` declares `package val Gap: Int = 0`, both in the package `app`
- **THEN** `prism check app` fails with `E1009`

#### Scenario: Functions of one name in two files
- **WHEN** `app/a.prism` declares `package app` and `package fun helper(x: Int): Int = 1`, `app/b.prism` declares `package app` and `package fun helper(x: String): Int = 2`, and `app/main.prism`, of the same package, declares `import /prism/core`, `import a`, `import b` and `fun main() { println(helper(1) + helper("s")) }`; and when `app/b.prism` declares `package fun helper(x: Int): Int = 2` instead
- **THEN** the first program prints `3`, and for the second `prism check app/main.prism` reports `E4012` at `helper(1)`, naming `app/a` and `app/b`
