## MODIFIED Requirements

### Requirement: Ambiguous Imported Names Rejected at Use
When two imported modules export the same name and a file uses that name as a value or a type, or calls it with arguments that a function of each accepts with equal parameter types, the type checker MUST reject the use with `E4012`, naming both modules. Importing both modules without using the name MUST be accepted. A top-level declaration of the file with the name of an imported symbol MUST be accepted and tried first.

#### Scenario: Using a name exported by two imports
- **WHEN** `a/lib` exports `public fun helper(x: Int): Int`, `b/lib` exports `public fun helper(x: String): Int`, and a file importing both calls `helper("s")`; and when `b/lib` exports `public fun helper(x: Int): Int` instead and the file calls `helper(1)`
- **THEN** the first call resolves to `b/lib`'s `helper`, the only one that accepts a `String`, and for the second the type checker emits `E4012` naming `a/lib` and `b/lib`, and no other error for the call

#### Scenario: Unused colliding names accepted
- **WHEN** the same two modules are imported and `helper` is never referenced
- **THEN** the file typechecks successfully

#### Scenario: Ambiguous type name in an annotation
- **WHEN** both imported modules export `public struct User` and the file declares `fun f(u: User): Int`
- **THEN** the type checker emits `E4012` for the annotation

#### Scenario: Local declaration colliding with an import
- **WHEN** a file imports `a/lib`, which exports `public fun helper(x: Int): Int`, declares its own `fun helper(x: String): Int`, and calls `helper("s")` and `helper(1)`
- **THEN** the file typechecks successfully: the first call resolves to the local `helper`, and the second, which the local one does not accept, to `a/lib`'s

#### Scenario: Local declaration resolving an ambiguity
- **WHEN** a file imports both `a/lib` and `b/lib`, which each export `helper`, declares its own `helper`, and uses it
- **THEN** the use resolves to the local declaration and no `E4012` is reported

### Requirement: The First Level That Accepts a Call Wins
The candidates of a call MUST be the functions of its name that the file declares and that the files it imports give it, in two groups: the file's own, then its imports', a file imported under two spellings counting once. The first group holding a candidate that accepts the call's shape and argument types MUST give the call its candidates; the other MUST NOT be consulted. A local of function type MUST hide every function of its name.

#### Scenario: The file's own overload is preferred
- **WHEN** `a/lib` exports `public fun describe(x: Int?): Int = 1`, and a file importing it declares `fun describe(x: Int?): Int = 2` and `fun f(): Int = describe(1)`
- **THEN** the call resolves to the file's own function, with no `E4012`

#### Scenario: A file imported under two spellings is one candidate
- **WHEN** `a/lib.prism` declares `package a`, `public fun helper(x: Int): Int = x + 1`, `public struct P { val x: Int }` and `public fun P.twice(): Int = x * 2`, and `a/main.prism` declares `package a`, `import /a/lib`, `import /prism/core`, `import lib` and a `main` that prints `helper(1)` and `P(2).twice()`
- **THEN** it prints `2` and `4`, with no `E4012`: the two imports name one file, which the file imports once

#### Scenario: A local function value hides the overloads
- **WHEN** `fun twice(x: Int): Int = x * 2` and `fun twice(x: Double): Double = x` are declared and `fun f(twice: (String) -> Int): Int = twice("a")` is checked
- **THEN** the file typechecks, the call calling the parameter

### Requirement: Members of a Type Require Importing Its Module
A file MUST be able to receive and pass along a value whose nominal type is defined in a module it does not import directly. Reading or writing that value's fields, matching on its enum variants, constructing it, or naming the type in an annotation MUST be rejected with `E4014`, naming the type, its defining module and the import to add. The type checker MUST read only the ABIs of the file's direct imports. A type the file may not name, a `package` type of another package or an `internal` type of the other root, MUST hide its fields and variants (`E4006`) even when its module is imported.

#### Scenario: Field access on a type from an unimported module
- **WHEN** `shop/api` exports `public fun first(): Order`, where `Order` is declared in `shop/models`, and a file that imports only `/shop/api` evaluates `first().price`
- **THEN** the type checker emits `E4014` naming `Order`, `shop/models` and `import /shop/models`

#### Scenario: Passing the value along without touching its members
- **WHEN** the same file declares `fun keep(): Unit { send(first()) }`, where `send(o: Order)` is also exported by `shop/api`
- **THEN** the file typechecks successfully

#### Scenario: Importing the defining module
- **WHEN** the file also imports `/shop/models` and evaluates `first().price`
- **THEN** the access typechecks with the declared type of `price`

#### Scenario: Naming an unimported type in an annotation
- **WHEN** a file that imports only `/shop/api` declares `fun total(o: Order): Int = o.price`, or uses `Order` in any other annotation (a local, a return type, a struct field)
- **THEN** the type checker emits `E4014` at the annotation, naming `Order`, `shop/models` and `import /shop/models`, and reports no further error for uses of `o`

#### Scenario: A field of a type the file cannot see
- **WHEN** `shop/api.prism` declares `package struct Receipt { val total: Int }` and `public fun last(): Receipt = Receipt(1)`, and a file of another package that imports `/shop/api` evaluates `last().total`
- **THEN** the type checker emits `E4006` for `total`, while a file of the package `shop` that imports `/shop/api` reads the field

#### Scenario: A class's members need its file's import
- **WHEN** `lib/todo.prism` exports `public class Todo(val id: Int) { var done: Boolean = false; fun label(): Int = id * 2 }`, `lib/make.prism` imports it and exports `public fun make(): Todo = Todo(7)` and `public fun show(t: Todo): Int = t.label()`, and a file importing only `/lib/make` and `/prism/core` holds `val t = make()`, prints `show(t)`, then reads `t.id`, calls `t.label()`, writes `t.done = true` and constructs `Todo(1)`
- **THEN** the type checker emits `E4014` for the read, the call, the write and the construction, each naming `lib/todo` with the help `add 'import /lib/todo'`, and none for holding the object and passing it on; with `import /lib/todo` the file runs

### Requirement: Internal Visibility
A declaration or field marked `internal` MUST be visible in every file of its root that imports its file, whatever their packages: the workspace for a workspace file, the bundled library for a library file. A use from the other root MUST be `E4007`. It MUST be exported as a `public` one is: in the ABI and its hash, with its types written (`E3001`).

#### Scenario: An internal declaration across packages of a workspace
- **WHEN** `lib/ids.prism` declares `package lib` and `internal fun next(): Int = 1`, and `app/main.prism` declares `package app`, `import /lib/ids` and `fun f(): Int = next()`
- **THEN** the file typechecks

#### Scenario: The library's internal declarations are hidden from programs
- **WHEN** a file declares `import /prism/compose/ui/node` and `fun f(n: NodeId) {}`
- **THEN** the type checker emits `E4007` at `NodeId`, saying that it is internal to the library

#### Scenario: An internal declaration needs its types written
- **WHEN** a file declares `internal fun twice(n: Int) = n * 2`
- **THEN** ABI extraction fails with `E3001`, naming the function and its visibility

## REMOVED Requirements

### Requirement: Top-Level Names Resolve by Level
**Reason**: A file has two levels again: its own declarations, which shadow, and those of the files it imports, where two imports giving one name are `E4012` at its use ("Ambiguous Imported Names Rejected at Use"). There is no package level, no star import and no default import (D-013).
**Migration**: None.

### Requirement: Variants Are Named Through Their Enum
**Reason**: Every import is of a file again, and an imported file brings the bare names of its enums' variants as before.
**Migration**: None.

## RENAMED Requirements

- FROM: `### Requirement: Members Need No Import, Names Do`
- TO: `### Requirement: Members of a Type Require Importing Its Module`
