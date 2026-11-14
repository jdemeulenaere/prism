## ADDED Requirements

### Requirement: Top-Level Names Resolve by Level
A name that no local scope declares MUST resolve in the first of these levels that has a declaration of the kind wanted (a type, a value or function, an extension of the receiver): the file's package imports of that name; its package, the file's own declarations before its other files'; its star imports and its root-anchored and sibling imports; the default imports. Two declarations of one level in different files MUST be `E4012` at the use.

#### Scenario: A package import wins over the package
- **WHEN** `lib/text.prism` declares `public fun label(): Int = 1`, `app/names.prism` declares `package app` and `package fun label(): Int = 2`, and `app/main.prism` declares `package app`, `import lib.label` and `fun main() { println(label()) }`
- **THEN** `prism run app/main.prism` prints `1`

#### Scenario: The file's own declaration wins over its package's
- **WHEN** `app/names.prism` declares `package app` and `package fun label(): Int = 2`, and `app/main.prism` declares `package app`, its own `fun label(): Int = 3` and `fun main() { println(label()) }`
- **THEN** `prism run app/main.prism` prints `3`, and no error is reported for the two declarations

#### Scenario: A file's declaration wins over a default import
- **WHEN** a file without imports declares `fun listOf(n: Int): Int = n` and `fun f(): Int = listOf(3)`
- **THEN** it typechecks, the call resolving to the file's own `listOf`

#### Scenario: Two star imports of one name
- **WHEN** `a/lib.prism` and `b/lib.prism` each declare `public fun helper(): Int = 1`, and a file declares `import a.*`, `import b.*` and `fun f(): Int = helper()`
- **THEN** the type checker emits `E4012` naming `a/lib` and `b/lib`, and the file typechecks when `helper` is never used

### Requirement: Variants Are Named Through Their Enum
The bare name of a variant MUST be in scope only in the file that declares its enum and in a file that imports that file by a root-anchored or sibling import. Anywhere else a variant MUST be written `Enum.Variant`, its enum being in scope as any type name is; a `when` pattern over a value of the enum MUST still accept its bare variant names.

#### Scenario: A variant of an enum of another file of the package
- **WHEN** `app/colors.prism` declares `package app`, `package enum Color : Copy { Red, Green }` and `package fun pick(): Color = Color.Green`, and `app/main.prism`, of the same package and with no import, declares `val c: Color = Color.Red` and `when (pick()) { Red -> 3; Green -> 4 }`, or declares `fun f(): Color = Red`, or declares that `f` after `import colors`
- **THEN** the first typechecks, the second is rejected with `E4001` for `Red`, and the third typechecks, the sibling import bringing every name of its file

### Requirement: Internal Visibility
A declaration or field marked `internal` MUST be visible in every file of the workspace when a workspace file declares it, and in every file of the bundled library when a library file does, whatever their packages; a use from the other side MUST be `E4007`. It MUST be exported as a `public` one is: in the ABI and its hash, with its types written (`E3001`).

#### Scenario: An internal declaration across packages of a workspace
- **WHEN** `lib/ids.prism` declares `package lib` and `internal fun next(): Int = 1`, and `app/main.prism` declares `package app`, `import lib.next` and `fun f(): Int = next()`
- **THEN** the file typechecks

#### Scenario: The library's internal declarations are hidden from programs
- **WHEN** a file declares `import androidx.compose.ui.node.NodeId` and `fun f(n: NodeId) {}`
- **THEN** the type checker emits `E4007` at `NodeId`, saying that it is internal to the library

#### Scenario: An internal declaration needs its types written
- **WHEN** a file declares `internal fun twice(n: Int) = n * 2`
- **THEN** ABI extraction fails with `E3001`, naming the function and its visibility

## MODIFIED Requirements

### Requirement: Ambiguous Imported Names Rejected at Use
When two imports of one level ("Top-Level Names Resolve by Level") give the same name from different files and a file uses that name (as a value, callee or type), the type checker MUST reject the use with an ambiguity error (`E4012`) that names both files. Importing both without using the name MUST be accepted. A top-level declaration of the file with the name of a star-imported or path-imported symbol MUST be accepted and MUST shadow it, with no ambiguity reported.

#### Scenario: Using a name exported by two imports
- **WHEN** `a/lib` exports `public fun helper(x: Int): Int`, `b/lib` exports `public fun helper(x: String): Int`, and a file importing both calls `helper("s")`
- **THEN** the type checker emits `E4012` naming `a/lib` and `b/lib`, and no other error for the call

#### Scenario: Unused colliding names accepted
- **WHEN** the same two modules are imported and `helper` is never referenced
- **THEN** the file typechecks successfully

#### Scenario: Ambiguous type name in an annotation
- **WHEN** both imported modules export `public struct User` and the file declares `fun f(u: User): Int`
- **THEN** the type checker emits `E4012` for the annotation

#### Scenario: Local declaration colliding with an import
- **WHEN** a file imports `a/lib`, which exports `public fun helper(x: Int): Int`, declares its own `fun helper(x: String): Int`, and calls `helper("s")`
- **THEN** the file typechecks successfully, and the call resolves to the local `helper`

#### Scenario: Local declaration resolving an ambiguity
- **WHEN** a file imports both `a/lib` and `b/lib`, which each export `helper`, declares its own `helper`, and uses it
- **THEN** the use resolves to the local declaration and no `E4012` is reported

### Requirement: Members Need No Import, Names Do
A file MUST be able to receive a value whose nominal type it does not name, pass it along, and read and write its fields, from the definition that the ABI of the declaration giving the value records: when the type is visible to the file, and under each field's own visibility. Naming the type (an annotation, a construction, a variant) MUST need it in scope like any name: `E4001` otherwise, with help naming its import.

#### Scenario: Field access on a type from an unimported module
- **WHEN** `shop/api` exports `public fun first(): Order`, where `Order` is declared in `shop/models`, and a file that imports only `/shop/api` evaluates `first().price`
- **THEN** the access typechecks with the declared type of `price`: reading a field of a value needs no import of its type

#### Scenario: Passing the value along without touching its members
- **WHEN** the same file declares `fun keep(): Unit { send(first()) }`, where `send(o: Order)` is also exported by `shop/api`
- **THEN** the file typechecks successfully

#### Scenario: Importing the defining module
- **WHEN** the file also imports `/shop/models` and evaluates `first().price`
- **THEN** the access typechecks with the declared type of `price`

#### Scenario: Naming an unimported type in an annotation
- **WHEN** a file that imports only `/shop/api` declares `fun total(o: Order): Int = o.price`, or uses `Order` in any other annotation (a local, a return type, a struct field)
- **THEN** the type checker emits `E4001` at the annotation, with help naming `import shop.Order`, and reports no further error for uses of `o`

#### Scenario: A field of a type the file cannot see
- **WHEN** `shop/api.prism` declares `package struct Receipt { val total: Int }` and `public fun last(): Receipt = Receipt(1)`, and a file of another package that imports `shop.last` evaluates `last().total`
- **THEN** the type checker emits `E4006` for `total`: the definition of a type hidden from the file serves layout alone

## RENAMED Requirements

- FROM: `### Requirement: Members of a Type Require Importing Its Module`
- TO: `### Requirement: Members Need No Import, Names Do`
