# Spec Delta: standard-library

## ADDED Requirements

### Requirement: The Inherited Bodies of Any's Members Are Library Functions
The member file of `Any` MUST declare three `internal` functions that are the inherited bodies of `equals`, `hashCode` and `toString` for an object: identity, the identity hash, and the class's qualified name, `@` and that hash in hexadecimal. They MUST NOT dispatch to an override. Their function-table slots MUST fill positions 0 to 2 of the table of every class that does not override the member, and they MUST be what a `super` call reaches when no superclass overrides it.

#### Scenario: The defaults in a class's table and behind super
- **WHEN** `open class Node` and `class Leaf : Node() { override fun toString(): String = "leaf of " + super.toString(); override fun hashCode(): Int = super.hashCode() + 1 }` are declared and `fun main() { val l = Leaf(); val n = Node(); println(l.toString().length > 16); println(l.hashCode() - 1 == (l as Node).hashCode() - 1); println(n.equals(n)); println(n.equals(l)) }` runs with `--check-allocations`, and `prism dump-layout` runs on the file
- **THEN** stdout is `true`, `true`, `true` and `false`, one per line, the text of `l` starts with `leaf of main::Leaf@`, and the dump shows positions 0 to 2 of `main::Node` and position 0 of `main::Leaf` filled by the three library functions

## MODIFIED Requirements

### Requirement: Any Is a Built-In Type With Members in a Member File
`Any` MUST be in scope in every file without an import, like the other built-in types. The library's member file `prism/core/primitives.prism` MUST declare its members, `public fun Any.equals(other: Any?): Boolean`, `public fun Any.hashCode(): Int` and `public fun Any.toString(): String`, written in Prism over private externals of the runtime that take a `&Any`. They MUST be members: usable without an import, through `&` layers, and before any extension. A use on an `Any` or an interface value MUST be a call of the declaration.

#### Scenario: Members of Any need no import
- **WHEN** a file without imports declares `fun f(x: Any, y: &Any, z: Any?): Int = x.toString().length + y.hashCode() + (z?.toString()?.length ?: 0) + (if (x.equals(z)) 1 else 0)`
- **THEN** the file typechecks, `z?.toString()` having the type `String?`

#### Scenario: Declarations of Any's members
- **WHEN** `prism abi` prints the ABI of the member file `prism/core/primitives.prism`
- **THEN** it holds `public fun Any.equals(other: Any?): Boolean`, `public fun Any.hashCode(): Int` and `public fun Any.toString(): String`, and no external

#### Scenario: Members of Any are calls of their declarations
- **WHEN** `prism dump-typed-tree` runs on `fun f(x: &Any): Int = x.toString().length + x.hashCode()`
- **THEN** the body calls `prism/core/primitives::Any.toString` and `prism/core/primitives::Any.hashCode`, each with a shared receiver borrow of the dereferenced binding `x`, and no built-in

#### Scenario: A member of Any on an interface value runs the object's override
- **WHEN** `interface Named`, `class Tag(val n: Int) : Named { override fun toString(): String = "tag $n"; override fun equals(other: Any?): Boolean = other is Tag && other.n == n; override fun hashCode(): Int = n }` and `fun main() { val a: Named = Tag(1); val b: Named = Tag(1); println(a.toString()); println(a.equals(b)); println(a == b); println(a.hashCode()) }` run with `--check-allocations`
- **THEN** stdout is `tag 1`, `true`, `true` and `1`, one per line, and the exit status is 0
