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
A reload in which a class the running program declares has another layout fingerprint (a stored property added, removed, renamed, reordered or changed in type or mutability, private ones included) MUST NOT be applied to the running program. It MUST end the program at its next reload point or call, without an error, print `reload: the layout of <module>::<Class> changed; running main again` once per such class in order of their names, and run `main` in a fresh program.

#### Scenario: A property added to a class
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val c = Counter(); c.count = 7; println(c.count); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `Counter` gains `var step: Int = 2` as its first member and `main` prints `c.count + c.step` twice
- **THEN** stdout holds `7`, then `9` and `9`, and stderr holds, in order, `reload: the layout of main::Counter changed; running main again` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A private property added in another file
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int)`, `app/main.prism` holds a `Todo` in a top-level `val` and prints its `id` in a loop, and the session edits `lib/todo.prism` to add `private val pad: String = "x"` before the next line is printed
- **THEN** stderr holds `reload: the layout of lib/todo::Todo changed; running main again`, `app/main.prism` is neither checked nor compiled again, and the lines printed after it come from a fresh program

### Requirement: A Class's Layout Fingerprint Covers Names and Mutability
The layout fingerprint of a class MUST cover, for each stored property in storage order, its name, whether it is a `var`, its position and its storage type, as a struct's type fingerprint covers its fields. Two properties of one type that change places, a renamed property and a `val` made a `var` MUST therefore change it: code that is still running reads a `val` property in place, unguarded, and no object made before a reload may be read with one property where it holds another.

#### Scenario: Two properties of one type change places
- **WHEN** `class Model { var x: Int = 10; var y: Int = 20 }`, `fun show(m: Model) { println("${m.x} ${m.y}") }` and `fun main() { val m = Model(); show(m); m.x = 11; show(m) }` run under `after line 1: edit main.prism main.prism.v2`, where the declarations of `x` and `y` change places and nothing else changes
- **THEN** stdout holds `10 20`, then `10 20` and `11 20`, and stderr holds `reload: the layout of main::Model changed; running main again`: the object made before the edit is never read with `x` where it holds `y`

#### Scenario: A val property made a var
- **WHEN** `class Pet(val name: String)`, `class Model { val pet: Pet = Pet("first" + " pet") }`, `fun tick(m: Model) { }`, `fun use(s: &String, m: Model): Int { tick(m); println(s); return s.length }` and `fun main() { val m = Model(); println("start"); println(use(m.pet.name, m)) }` run under `after line 1: edit main.prism main.prism.v2`, where `pet` becomes a `var` and `tick` assigns `m.pet = Pet("other")`
- **THEN** stderr holds `reload: the layout of main::Model changed; running main again` and stdout holds `start`, then `start`, `first pet` and `9`: the `main` that lent `m.pet.name` in place never runs the `tick` that replaces `pet`

### Requirement: An Event Script Goes On After a Layout Restart
When a layout change runs `main` again, an app's event script MUST go on in the fresh program with the command after the one the reload arrived at. The commands before it, an `edit` that brought the reload included, MUST NOT run again.

#### Scenario: A layout change in an app driven by an event script
- **WHEN** an app whose composable remembers a `CounterModel` (a class with `val count: MutableState<Int>` and `fun inc() { count.value += 1 }`) and shows `Count: <count>` above a button `Add` that calls `inc`, runs headless under the event script `click "Add"`, `click "Add"`, `dump`, `edit main.prism main.prism.v2`, `dump`, `click "Add"`, `dump`, where the edit gives `CounterModel` a first property `var step: Int = 10` that `inc` adds
- **THEN** the three dumps show `Count: 2`, `Count: 0` and `Count: 10`, stderr is exactly `reload: the layout of main::CounterModel changed; running main again` and `watch: main returned with status 0; waiting for changes`, and the session ends with status 0: the script's first three commands ran once

### Requirement: Reloads That Keep Every Layout Keep the Program
A reload that adds or removes a class, or that changes only members, bodies, initializers or computed properties, MUST keep the program running. No object made before a reload MUST be read or written by code compiled for another layout of its class.

#### Scenario: A member added to a class keeps the program
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val c = Counter(); c.count = 7; println(c.count); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `Counter` gains `fun reset() { count = 0 }` and the computed property `val twice: Int get() = count * 2` and nothing else changes
- **THEN** stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`, and stdout holds `7` and `7`
