# Spec Delta: hot-reload

## ADDED Requirements

### Requirement: Overrides and Default Methods Are Reloaded Like Functions
A reload that changes the body of an override, of an interface's default method, of an initializer or of a member of an object expression, and leaves every class's layout and tables as they were, MUST repoint the slots of the changed bodies: every later call, through any supertype, on any object, made before or after the reload, runs the new body.

#### Scenario: An object made before a reload runs the new override
- **WHEN** `open class Shape { open fun area(): Int = 1 }`, `class Square : Shape() { override fun area(): Int = 4 }` and `fun main() { val s: Shape = Square(); println(s.area()); println(s.area()) }` run under `after line 1: edit main.prism main.prism.v2`, where `Square.area` returns `9`
- **THEN** stdout holds `4` and `9`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

#### Scenario: A default method's body
- **WHEN** `interface Named { fun id(): Int = 1 }`, `class A : Named` and `fun main() { val n: Named = A(); println(n.id()); println(n.id()) }` run under `after line 1: edit main.prism main.prism.v2`, where the default body of `id` returns `2`
- **THEN** stdout holds `1` and `2`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

### Requirement: A Reload That Changes a Class's Tables Runs main Again
A reload that gives a class of the running program other tables MUST NOT be applied to it: a supertype added or removed; an overridable member added, removed or retyped, in the class or a supertype; an override added or removed; a member opened or made final. It MUST end the program at its next reload point or call, print `reload: the supertypes or overridable members of <module>::<Class> changed; running main again` once per such class in name order, and run `main` in a fresh program.

#### Scenario: An override added
- **WHEN** `open class Shape { open fun area(): Int = 1 }`, `class Square : Shape()` and `fun main() { val s: Shape = Square(); println(s.area()); println(s.area()) }` run under `after line 1: edit main.prism main.prism.v2`, where `Square` gains `override fun area(): Int = 4`
- **THEN** stdout holds `1`, then `4` and `4`, and stderr holds, in order, `reload: the supertypes or overridable members of main::Square changed; running main again` and `watch: main returned with status 0; waiting for changes`

#### Scenario: An open member added to a superclass in another file
- **WHEN** `lib/base.prism` declares `public open class Base { open fun a(): Int = 1 }`, `app/main.prism`, importing it, declares `class Sub : Base()`, holds a `Sub` in a top-level `val` and prints its `a()` in a loop, and the session edits `lib/base.prism` to add `open fun b(): Int = 2` before the next line is printed
- **THEN** stderr holds `reload: the supertypes or overridable members of app/main::Sub changed; running main again` and the same line for `lib/base::Base`, and the lines printed after them come from a fresh program

#### Scenario: A changed parameter type of an interface member
- **WHEN** `interface Sink { fun put(n: Int): Int }`, `class Sum : Sink { override fun put(n: Int): Int = n }` and `fun main() { val s: Sink = Sum(); println(s.put(1)); println(s.put(1)) }` run under `after line 1: edit main.prism main.prism.v2`, where `put` takes and returns a `Double` in both declarations and `main` prints `s.put(1.5)` twice
- **THEN** stdout holds `1`, then `1.5` and `1.5`, and stderr holds `reload: the supertypes or overridable members of main::Sum changed; running main again`

### Requirement: Type Tests Answer Alike Before and After a Reload
A test or cast to a class or an interface MUST give the same answer for an object whether the object and the testing code were compiled before or after a reload that the program survived.

#### Scenario: An old object tested by new code
- **WHEN** `interface Named`, `open class Shape`, `class Circle : Shape(), Named`, `fun check(x: Any): Boolean = x is Shape` and `fun main() { val c: Any = Circle(); println(check(c)); println(check(c)) }` run under `after line 1: edit main.prism main.prism.v2`, where the body of `check` becomes `x is Circle && x is Named && x !is String`
- **THEN** stdout holds `true` and `true`, and stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`

## MODIFIED Requirements

### Requirement: Reloads That Keep Every Layout Keep the Program
A reload that leaves every class's layout and tables as they were MUST keep the program running: one that adds or removes a class or an interface, or that changes only bodies, initializers, final members and final computed properties. No object made before a reload MUST be read or written by code compiled for another layout of its class, nor called through tables built for other positions.

#### Scenario: A member added to a class keeps the program
- **WHEN** `class Counter { var count: Int = 0 }` and `fun main() { val c = Counter(); c.count = 7; println(c.count); println(c.count) }` run under `after line 1: edit main.prism main.prism.v2`, where `Counter` gains `fun reset() { count = 0 }` and the computed property `val twice: Int get() = count * 2` and nothing else changes
- **THEN** stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`, and stdout holds `7` and `7`

#### Scenario: A final member and a new subclass keep the program
- **WHEN** `open class Shape { open fun area(): Int = 1 }` and `fun main() { val s = Shape(); println(s.area()); println(s.area()) }` run under `after line 1: edit main.prism main.prism.v2`, where `Shape` gains `fun twice(): Int = area() * 2` and the file gains `class Square : Shape() { override fun area(): Int = 4 }`
- **THEN** stderr is exactly `reload: applied main.prism` and `watch: main returned with status 0; waiting for changes`, and stdout holds `1` and `1`
