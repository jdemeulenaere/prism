# Spec Delta: hot-reload

## ADDED Requirements

### Requirement: Members and Constructors Are Reloaded Like Functions
A reload that changes the body of a member function, an accessor, a constructor, an initializer or an `init` block and leaves the class's layout unchanged MUST repoint the slots of the changed bodies, so that every later call runs the new body on every object, whichever code made the object. A member or constructor whose signature changed MUST get a new slot, as any function. A slot's contract MUST mention a class by its type fingerprint, which does not change with the class's body.

#### Scenario: An object made before a reload runs the new member
- **WHEN** `class Counter { var count: Int = 0; fun inc() { count += 1 } }` and `fun main() { val c = Counter(); c.inc(); println(c.count); c.inc(); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `inc` adds `10`
- **THEN** stdout holds `1` and `11`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A new initializer applies to objects made after the reload
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val a = Counter(); println(a.count); val b = Counter(); println(a.count + b.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `count` is initialized with `5`
- **THEN** stdout holds `0` and `5`: `a` keeps its value and `b` is constructed by the new code

### Requirement: A Reload That Changes a Class's Layout Runs main Again
A reload in which a class the running program declares has another layout fingerprint (a stored property added, removed, reordered or changed in type or mutability, private ones included) MUST NOT be applied to the running program. It MUST end the program at its next reload point or call, without an error, print `reload: the layout of <module>::<Class> changed; running main again` once per such class in order of their names, and run `main` in a fresh program.

#### Scenario: A property added to a class
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val c = Counter(); c.count = 7; println(c.count); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `Counter` gains `var step: Int = 2` as its first member and `main` prints `c.count + c.step` twice
- **THEN** stdout holds `7`, then `9` and `9`, and stderr holds, in order, `reload: the layout of main::Counter changed; running main again` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A private property added in another file
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int)`, `app/main.prism` holds a `Todo` in a top-level `val` and prints its `id` in a loop, and the session edits `lib/todo.prism` to add `private val pad: String = "x"` before the next line is printed
- **THEN** stderr holds `reload: the layout of lib/todo::Todo changed; running main again`, `app/main.prism` is neither checked nor compiled again, and the lines printed after it come from a fresh program

### Requirement: Reloads That Keep Every Layout Keep the Program
A reload that adds or removes a class, or that changes only members, bodies, initializers or computed properties, MUST keep the program running. No object made before a reload MUST be read or written by code compiled for another layout of its class.

#### Scenario: A member added to a class keeps the program
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val c = Counter(); c.count = 7; println(c.count); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `Counter` gains `fun reset() { count = 0 }` and the computed property `val twice: Int get() = count * 2` and nothing else changes
- **THEN** stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`, and stdout holds `7` and `7`
