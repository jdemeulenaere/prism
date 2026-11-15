# Spec Delta: extension-functions

## REMOVED Requirements

### Requirement: Only the Innermost Receiver Is Implicit
**Reason**: Kotlin resolves a bare name through every enclosing receiver, and a class member used inside a lambda with a receiver is the common case this rule rejected.
**Migration**: "Every Enclosing Receiver Is Implicit" replaces it. A program the old rule accepted resolves each bare name as before, since the innermost receiver is still tried first. The `E4001` whose help named an outer receiver no longer exists, and the fixtures of its two scenarios become accepted programs.

## ADDED Requirements

### Requirement: Every Enclosing Receiver Is Implicit
A bare name that is not a local or a parameter MUST resolve through each enclosing receiver in turn, innermost first: the receivers of the lambdas with a receiver, the extension or the class member around the name. The first receiver at which the name resolves MUST be used, and only then top-level declarations and imports. `this` alone MUST stay the innermost receiver.

#### Scenario: An outer receiver's field and extension
- **WHEN** `struct User { val name: String }`, `struct Scope : Copy {}`, `fun column(f: Scope.() -> Unit) { f(Scope()) }`, `fun show(s: &String) {}` and `fun User.greet(): Int = 1` are declared, and `fun User.card(): Int { var n = 0; column { show(name); n = greet() }; return n }` is checked
- **THEN** the file typechecks: `name` is `this.name` and `greet()` is `this.greet()` of the extension's receiver, which the lambda captures

#### Scenario: Nested scopes see the outer scopes' extensions
- **WHEN** `struct RowScope : Copy {}`, `struct BoxScope : Copy {}`, `fun row(f: RowScope.() -> Unit) { f(RowScope()) }`, `fun box(f: BoxScope.() -> Unit) { f(BoxScope()) }`, `fun RowScope.spacer(): Int = 1`, `fun RowScope.gap(): Int = 3` and `fun BoxScope.spacer(): Int = 2` are declared and `fun main() { row { box { println(spacer()); println(gap()) }; println(spacer()) } }` runs with `--check-allocations`
- **THEN** stdout is `2`, `3` and `1`, one per line: the innermost receiver that has the name wins, and a name only the outer one has is found there

#### Scenario: A class member's properties inside a lambda with a receiver
- **WHEN** `struct Scope : Copy {}`, `fun column(f: Scope.() -> Unit) { f(Scope()) }` and `class Screen(val title: Int) { var shown: Int = 0; fun show() { column { shown = title + 1 } } }` are declared and `fun main() { val s = Screen(4); s.show(); println(s.shown) }` runs with `--check-allocations`
- **THEN** stdout is `5`, and the exit status is 0

### Requirement: Receivers Are Tried Members First, at a Bounded Cost
At each enclosing receiver, a visible member, field or member property of its type MUST be tried before an extension on its type. An outer receiver that a lambda uses this way MUST be a capture of that lambda, by the rules for captures. Resolving a bare name MUST cost at most one member lookup and one extension lookup per enclosing receiver.

#### Scenario: Deep nesting resolves in linear time
- **WHEN** the `compile_timing` shape `nested-receivers` is compiled at depths 16, 32, 64 and 128
- **THEN** no stage of at least 5 ms grows on average faster than x2.5 per doubling of the depth

### Requirement: Class Members Take Precedence Over Extensions
A call `value.name(...)` or a read `value.name` on a value of class type MUST resolve to a member of the class visible at the use; failing that to a member of `Any`; failing that to a receiver function value named `name`; and only then to an extension. An extension declared in the class's own file with the name of a member visible there MUST be rejected with `E4010`. A member that is not visible MUST NOT take part.

#### Scenario: A member wins over an imported extension
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { fun label(): Int = id }`, and a file importing it declares `fun Todo.label(): Int = 0` and `fun main() { println(Todo(7).label()) }`, and runs with `--check-allocations`
- **THEN** stdout is `7`: the call is the member, and the extension of another file is accepted and never chosen for a class value

#### Scenario: An extension named like a member of its own file
- **WHEN** a file declares `class Todo(val id: Int) { fun label(): Int = id }` and `fun Todo.label(): Int = 0`
- **THEN** the type checker emits `E4010` for the extension, saying that the member always takes precedence

### Requirement: Extensions on a Class Type Receive the Object
An extension function or property whose receiver type is a class MUST receive the object: in its body `this` MUST be a value of the class type, another reference to the object the call was made on. The receiver modes `mut` and `consuming` MUST be rejected on such an extension with `E4044`.

#### Scenario: An extension stores its receiver
- **WHEN** `class Todo(val id: Int)`, `class Box { var kept: Todo? = null }` and `fun Todo.keepIn(box: Box): Todo { box.kept = this; return this }` are declared and `fun main() { val t = Todo(1); val b = Box(); println(t.keepIn(b) == t); println(b.kept == t) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `true`, one per line, and the exit status is 0

#### Scenario: A receiver mode on a class extension
- **WHEN** `class Todo(val id: Int)` and `mut fun Todo.reset() { }` are checked
- **THEN** the type checker emits `E4044`, saying that every reference to an object can change it and that no receiver mode applies
