# Spec Delta: compilation-and-abi

## ADDED Requirements

### Requirement: A Class Has an ABI Entry of Its Header and Member Signatures
Phase 1 MUST record, for each class that is not private, from its syntax alone: its name and visibility; each constructor that is not private, with its visibility, its parameters and whether each has a default; each member function that is not private, as a function's entry; and its nested classes that are not private, each with an entry of its own under the name `Outer.Inner`. A class type in a signature MUST be recorded by its module and name.

#### Scenario: The printed entry of a class
- **WHEN** `prism abi lib/todo.prism` runs on a file declaring `public class Todo(val id: Int, private val secret: Int, title: String = "x") { var done: Boolean = false`, on the next line `private set`, then `val label: String get() = "t"`, `private var cache: Int = 0`, `fun toggle() { done = !done }` and `private fun reset() { } }`
- **THEN** it prints the class `Todo` with the constructor `(id: Int, secret: Int, title: String = ...)`, the properties `val id: Int`, `var done: Boolean` with a private setter and `val label: String` with a getter, and the function `toggle(): Unit`, and neither `secret` as a property, `cache`, `reset` nor any body or initializer

### Requirement: A Class's ABI Entry Lists Its Properties and Their Accessors
A class's entry MUST list each property that is not private with its name, whether it is a `val` or a `var`, its type when written, its setter's visibility when it differs from the property's, and whether its getter and its setter are the default ones. `prism abi` MUST print a class entry as a class header followed by its members' signatures, without bodies, initializers or private members.

#### Scenario: The printed properties of a class
- **WHEN** `prism abi` runs on a file declaring a public class `Model` with `var filter: Int = 0` followed on the next line by `private set`, `val left: Int get() = 1`, `val id: Int = 3` and `private val cache: Int = 0`
- **THEN** it prints `var filter: Int` with a private setter, `val left: Int` with a written getter and `val id: Int` with default accessors, and nothing for `cache`


### Requirement: A Class's ABI Hash Covers No Private Member, Initializer or Body
The ABI hash MUST cover exactly a class's entry. It MUST NOT change when a private member is added, removed, renamed or retyped, when members are reordered, or when an initializer, an `init` block, a default's text or a body changes. It MUST change when a signature that is not private changes, when such a property changes its type, its mutability, its setter's visibility or whether an accessor is the default one, and when a default is added or removed.

#### Scenario: Edits that keep the hash
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { private var cache: Int = 0; var done: Boolean = false; fun toggle() { done = !done } }` and is edited, one edit at a time, to add `private val extra: String = "x"`, to remove `cache`, to initialize `done` with `id > 3`, to add `init { println(id) }`, to move `toggle` before `done`, and to change the body of `toggle`
- **THEN** `prism abi lib/todo.prism` prints the same ABI hash after each edit, and `prism check --explain-cache` on a file that imports it lists that file as `reused` after each

#### Scenario: Edits that change the hash
- **WHEN** the same class is edited, one edit at a time, to make `done` a `val`, to give it the setter visibility `private`, to give it a written getter, to add a parameter with a default to the constructor, and to remove `private` from a member
- **THEN** the ABI hash differs after each edit

### Requirement: A Member Without a Written Type Is Recorded by Name
A member that is not private and whose declaration does not give its type (`classes`, "A Member Without a Written Type Is Used in Its File Only") MUST be in its class's entry with its name and kind and without a type, so that it takes part in resolving names in other files and the ABI hash covers its presence and not its inferred type. `prism abi` MUST print it with `: <inferred>` in place of its type.

#### Scenario: Changing an inferred member's initializer
- **WHEN** `lib/model.prism` declares `public class Model { val items = listOf(1) }` and the initializer becomes `listOf("a")`
- **THEN** `prism abi` prints `val items: <inferred>` and the same ABI hash before and after

### Requirement: No File's Code Holds Another File's Class Layout
The order, sizes and positions of a class's stored properties MUST NOT be part of its ABI, and the artifact of a unit MUST NOT depend on them for a class another file declares: it MUST depend only on what the hermetic-builds invariant lists. So a change to a class's private stored properties MUST neither check nor compile any other file again.

#### Scenario: A private property added to an imported class
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { var done: Boolean = false }`, `app/main.prism` imports it and declares `fun main() { val t = Todo(4); t.done = true; println(t.id); println(t.done) }`, the program runs with `prism run --explain-cache app/main.prism`, `private val pad: String = "x"` is added as the first member of `Todo`, and the program runs again
- **THEN** both runs print `4` and `true`, and the second lists `app/main.prism` as `reused` and `lib/todo.prism` as `checked`
