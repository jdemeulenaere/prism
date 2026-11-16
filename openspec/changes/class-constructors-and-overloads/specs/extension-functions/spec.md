## MODIFIED Requirements

### Requirement: Class Members Take Precedence Over Extensions
A call `value.name(...)` or a read `value.name` on a value of class type MUST resolve to a member of the class visible at the use that accepts the call; failing that to a member of `Any`; failing that to a receiver function value named `name`; and only then to an extension. The members of the name are the first level of the call's candidates and the extensions the next, so an extension is reached only when no member of its name accepts the call's shape and argument types. An extension declared in the class's own file with the name and parameter types of a member visible there MUST be rejected with `E4010`. A member that is not visible MUST NOT take part.

#### Scenario: A member wins over an imported extension
- **WHEN** `lib/todo.prism` declares `public class Todo(val id: Int) { fun label(): Int = id }`, and a file importing it declares `fun Todo.label(): Int = 0` and `fun main() { println(Todo(7).label()) }`, and runs with `--check-allocations`
- **THEN** stdout is `7`: the call is the member, and the extension of another file is accepted and never chosen for a class value

#### Scenario: An extension named like a member of its own file
- **WHEN** a file declares `class Todo(val id: Int) { fun label(): Int = id }` and `fun Todo.label(): Int = 0`
- **THEN** the type checker emits `E4010` for the extension, saying that the member always takes precedence

#### Scenario: An extension of other parameter types is reached
- **WHEN** `class A { fun f(x: Int): String = "member" }` and `fun A.f(x: String): String = "extension"` are declared and `fun main() { println(A().f(1)); println(A().f("s")) }` runs with `--check-allocations`
- **THEN** stdout is `member` and `extension`, one per line, and the exit status is 0

#### Scenario: An extension beside a member of another file
- **WHEN** `lib/base.prism` declares `public class Child(val k: Int)`, `public open class A { open fun f(c: Child, n: Long): String = "member " + c.k.toString() }`, `public interface I { fun g(c: Child, n: Long): String }`, `public interface J : I` and `public class Both : A(), J` overriding `f` and `g` to return `"Both.f "` and `"Both.g "` with `c.k`, and `app/main.prism`, importing it, declares `fun A.f(b: Boolean): String = "extension of A"`, `fun I.g(b: Boolean): String = "extension of I"` and `fun J.g(s: String): String = "extension of J " + s` and a `main` that calls `f(true)` and `f(Child(1), 2L)` through `A`, `g(false)` and `g(Child(3), 4L)` through `I`, and `g("s")` and `g(Child(5), 6L)` through `J`, each on a `Both`, with `--check-allocations`
- **THEN** stdout is `extension of A`, `Both.f 1`, `extension of I`, `Both.g 3`, `extension of J s` and `Both.g 5`, one per line, and the exit status is 0, as Kotlin prints: an extension whose key, its name alone in its file, is a member's is called directly, never through the member's position, and an extension of an interface of another file is accepted
