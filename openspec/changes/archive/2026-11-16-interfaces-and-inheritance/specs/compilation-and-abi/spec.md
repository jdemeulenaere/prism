# Spec Delta: compilation-and-abi

## ADDED Requirements

### Requirement: An Interface Has an ABI Entry
Phase 1 MUST record, for each interface that is not private, from its syntax alone: its name, visibility and type parameters, whether it is a `fun interface`, its super-interfaces as written, and each member that is not private as a function's or a property's entry, with whether it has a body. An interface type in a signature MUST be recorded by its module, name and type arguments. No body's text MUST be part of the entry.

#### Scenario: The printed entry of an interface
- **WHEN** `prism abi lib/shapes.prism` runs on a file declaring `public fun interface Mapper<T> : Named { fun apply(value: T): T; fun twice(value: T): T = apply(apply(value)); private fun helper(): Int = 1 }` and `public interface Named { val name: Int }`
- **THEN** it prints the fun interface `Mapper<T>` with the supertype `Named`, the abstract function `apply(value: T): T` and the function `twice(value: T): T` with a body, and the interface `Named` with the abstract property `val name: Int`, and neither `helper` nor any body

### Requirement: A Class's ABI Entry Records Its Supertypes and Modifiers
A class's entry MUST also hold: whether the class is `open` or `abstract`; its supertypes as written, the superclass first, with their type arguments and without constructor arguments; for each member that is not private, whether it is `open`, `abstract`, an `override` and `final`, with `protected` among its visibilities; and for each property whether it is open. An `override` without a written type MUST be recorded without one.

#### Scenario: The printed entry of a subclass
- **WHEN** `prism abi app/vm.prism` runs on a file importing `lib/lifecycle` and declaring `public abstract class Screen(val id: Int) : ViewModel(), Named { protected abstract fun title(): Int; final override fun toString(): String = "s"; open val depth: Int = 0; override fun onCleared() { } }`
- **THEN** it prints the abstract class `Screen` with the supertypes `lib/lifecycle::ViewModel` and `Named`, the protected abstract function `title(): Int`, the final override `toString(): String`, the open property `val depth: Int`, the override `onCleared` and the property `val id: Int`

### Requirement: A File's ABI Records the Supertypes Its Exports Reach
A file's ABI MUST record, among its reachable definitions, the entry of every class and interface that one of its exported classes or interfaces has as a supertype, directly or through others, each taken from its defining file's declarations alone. The ABI hash MUST cover them, so a change to a supertype's entry changes the hash of every file that exports a subtype of it.

#### Scenario: A changed base rechecks subclasses and their users
- **WHEN** `lib/base.prism` declares `public open class Base { open fun step(n: Int): Int = n }`; `app/model.prism` imports it and declares `public class Model : Base() { override fun step(n: Int): Int = n + 1 }`; `app/main.prism` imports only `app/model` and prints `Model().step(1)`; `app/other.prism` declares `public fun other(): Int = 1` and `app/side.prism` imports only it; all are checked; and `Base` then gains `open fun reset(): Int = 0`
- **THEN** the next `prism check --explain-cache` over the five files lists `lib/base.prism`, `app/model.prism` and `app/main.prism` as `checked` and `app/other.prism` and `app/side.prism` as `reused`; and when instead only the body of `step` in `Base` changes, it lists `lib/base.prism` as `checked` and the four others as `reused`

### Requirement: The ABI Hash of a Hierarchy Covers Signatures and Modifiers Only
The ABI hash MUST change when a supertype is added, removed or reordered, when a class or a member becomes `open`, `abstract` or final, when an override is added or removed, and when an interface member gains or loses its body. It MUST NOT change when a body, a default body, an initializer, a supertype's constructor arguments or a private member changes, nor when members are reordered.

#### Scenario: Edits that keep and that change the hash
- **WHEN** `lib/shape.prism` declares `public open class Shape(val sides: Int) { open fun area(): Int = 0; private fun helper(): Int = 1 }` and `public class Square : Shape(4) { override fun area(): Int = 16 }` and is edited, each edit made alone to that text: the body of `Square.area` changes; `Shape(4)` becomes `Shape(2 + 2)`; `helper` is removed; `helper` is declared before `area`; and then: `area` in `Shape` loses `open` and `Square` its override; `Square` loses its override alone; `Square` becomes `open`
- **THEN** `prism abi lib/shape.prism` prints the hash of the original after each of the first four edits, and another after each of the last three

### Requirement: Table Positions Follow From ABI Entries
The position of an overridable member in a class's table and in an interface's table MUST be a function of the entries of the type and of its supertypes alone, in an order that does not depend on the order of declarations and gives a private member no position. So a private member added to a class or an interface, and members reordered, MUST neither check nor compile any other file again, and every unit MUST still call the member it resolved.

#### Scenario: A private member and a reordering under a dependent
- **WHEN** `lib/base.prism` declares `public open class Base { open fun a(): Int = 1; open fun b(): Int = 2 }`, `app/main.prism` imports it and declares `class Sub : Base() { override fun b(): Int = 20 }` and `fun main() { val x: Base = Sub(); println(x.a() + x.b()) }`, the program runs with `prism run --explain-cache app/main.prism`, `Base` is edited to declare `b` before `a` and to gain `private fun c(): Int = 3` between them, and the program runs again
- **THEN** both runs print `21`, and the second lists `app/main.prism` as `reused`
