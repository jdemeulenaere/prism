# Spec Delta: execution

## ADDED Requirements

### Requirement: Casts Across Units and Hierarchies
A test or cast to a class MUST pass for an object of that class or of a subclass of it, whichever unit declares the classes and whichever unit made the object; one to an interface MUST pass for an object of a class that implements it, directly, through a superclass or through another interface. A failed `as` MUST be the runtime error `class cast: <found> cannot be cast to <type>`, `<found>` being the qualified name of the object's class, and a failed `as?` MUST give `null`.

#### Scenario: A cast to another unit's class
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int)` and `public fun make(): Any = Todo(5)`, and `app/main.prism`, importing it, declares `fun main() { val a = make(); println(a is Todo); println((a as Todo).id) }` and runs with `--check-allocations`
- **THEN** stdout is `true` and `5`, and the exit status is 0

#### Scenario: Tests through a superclass and an inherited interface
- **WHEN** `lib/shape.prism` declares `public interface Named`, `public interface Tagged : Named`, `public open class Shape : Tagged` and `public fun make(): Any = Shape()`, and `app/main.prism`, importing it, declares `class Circle : Shape()`, `class Other` and `fun main() { val a: Any = Circle(); val b = make(); println(a is Shape); println(a is Named); println(b is Circle); println(b is Tagged); println((b as? Circle) == null); println(a is Other) }` and runs with `--check-allocations`
- **THEN** stdout is `true`, `true`, `false`, `true`, `true` and `false`, one per line, and the exit status is 0

#### Scenario: Failed casts down and to an interface
- **WHEN** `main.prism` declares `interface Named`, `open class Shape`, `class Circle : Shape()` and `fun main() { val s: Shape = Shape(); val c = s as Circle }`, or the same with `val n = s as Named`, and runs
- **THEN** stderr is `panic: class cast: main::Shape cannot be cast to main::Circle`, or `... to main::Named`, with the location of the cast, and the exit status is 101

### Requirement: Objects of Subclasses Are Destroyed Whole
Destroying an object of a class with a superclass MUST release what the superclass's properties hold, in declaration order from the outermost class down, then what its own hold, exactly once each, whichever units declare the classes and through whichever type the last reference was held. An object expression's object MUST also release its captures. A program whose objects form no cycle MUST pass `--check-allocations`.

#### Scenario: A hierarchy holding strings and objects
- **WHEN** `class Tag(val text: String)`, `interface Named`, `open class Base(val name: String) { val tag: Tag = Tag("t" + "1") }` and `class Sub(val extra: String) : Base("b" + "c"), Named` are declared and `fun main() { val n: Named = Sub("x" + "y"); val a: Any = n; val l = object : Named { val held: Tag = Tag("o" + "k") }; println(a is Base) }` runs with `--check-allocations`
- **THEN** stdout is `true`, the exit status is 0, and no leak or invalid free is reported

### Requirement: Leak Reports Name Object Expressions
Under `--check-allocations`, a live object of an object expression MUST be listed under the name `<module>::<enclosing declaration>#object<index>` with the location of the expression as its creation site, and a cycle through it MUST be listed as one.

#### Scenario: A listener that holds its holder
- **WHEN** `main.prism` declares `interface Listener { fun fire(): Int }`, `class Button { var listener: Listener? = null }` and, on line 3, `fun main() { val b = Button(); b.listener = object : Listener { override fun fire(): Int { b.listener = null; return 1 } } }`, and runs with `--check-allocations`
- **THEN** stderr holds `allocation check: objects still live at exit: 2`, a line for `main::Button` and one for `main::main#object0`, both created on line 3, and `allocation check: reference cycles: 1`, and the exit status is 102

### Requirement: Dispatch Is Measured Against Targets
On a release build, a benchmark (`dispatch_timing`) MUST report, each against a baseline program: a call of an open member (target: 0.3 ns over a final member's); a call through an interface (0.6 ns); `is` and `as` to a subclass (0.3 ns over a property read) and to an interface (0.5 ns); `==` on an open class that nothing overrides (0.3 ns over a final class's); an own property of a subclass of another file's class (0.4 ns); and, without targets, calls over four classes in a fixed shuffle.

#### Scenario: Running the dispatch benchmark
- **WHEN** `cargo test --release -p prism-cli --test dispatch_timing -- --ignored --nocapture` runs on a developer machine
- **THEN** it prints each figure as the difference of the medians of 15 interleaved runs of a program and its baseline, beside its target, and fails on a time only when `PRISM_ASSERT_TIMING=1` is set

### Requirement: Construction and Object Expressions Are Measured
`dispatch_timing` MUST also report an object of a subclass two levels deep constructed and dropped (target: 2.5 ns over an object of a final class with the same properties), and an object expression that captures one object, evaluated and called once (1.0 ns over a lambda that owns the same capture, called once).

#### Scenario: The construction figures
- **WHEN** the benchmark runs
- **THEN** it prints both figures beside their targets, in the same form as the others
