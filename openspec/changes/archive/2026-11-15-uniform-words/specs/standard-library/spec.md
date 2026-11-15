## ADDED Requirements

### Requirement: Any Is a Built-In Type With Members in a Member File
`Any` MUST be in scope in every file without an import, like the other built-in types. The library's member file `kotlin/Primitives.prism` MUST declare its members, `public fun Any.hashCode(): Int` and `public fun Any.toString(): String`, written in Prism over two private externals of the runtime that take a `&Any`. They MUST be members: usable without an import, through `&` layers, and before any extension. A use MUST be a call of the declaration.

#### Scenario: Members of Any need no import
- **WHEN** a file without imports declares `fun f(x: Any, y: &Any, z: Any?): Int = x.toString().length + y.hashCode() + (z?.toString()?.length ?: 0)`
- **THEN** the file typechecks, `z?.toString()` having the type `String?`

#### Scenario: Declarations of Any's members
- **WHEN** `prism abi` prints the ABI of the member file `kotlin/Primitives.prism`
- **THEN** it holds `public fun Any.hashCode(): Int` and `public fun Any.toString(): String`, and no external

#### Scenario: Members of Any are calls of their declarations
- **WHEN** `prism dump-typed-tree` runs on `fun f(x: &Any): Int = x.toString().length + x.hashCode()`
- **THEN** the body calls `kotlin/Primitives::Any.toString` and `kotlin/Primitives::Any.hashCode`, each with a shared receiver borrow of the dereferenced binding `x`, and no built-in

### Requirement: An Any Has a Text Form
An `Any` MUST be accepted wherever a value with a text form is: as an argument of `print` and `println`, and as a part of a string template, each giving the text its `toString()` returns. An `Any?` has no text form of its own, like any nullable of a type that is not a scalar.

#### Scenario: Printing a word
- **WHEN** `fun f(x: Any, y: &Any): String { println(x); print(y); return "x = $x" }` is checked, and then `fun g(z: Any?): String = "$z"`
- **THEN** the first typechecks, and the second is rejected with `E4026`
