## ADDED Requirements

### Requirement: Conflicting Field Accesses End the Program
A conflicting access to a guarded field (references, "Writes of Guarded Fields Are Exclusive Accesses") MUST end the program as every runtime error does (execution, "Runtime Errors End the Program"): stderr is `panic: field accessed while borrowed` and the location of the access that failed, and the exit status is 101. A program whose accesses never conflict MUST run as it would without them and free every value once.

#### Scenario: Location of a conflicting write
- **WHEN** `app/main.prism` declares `struct Bag { var items: List<String> }` and `fun clear(a: &Bag, b: &Bag) { for (s in a.items) { b.items = listOf() } }`, with `b.items` starting at line 9, column 52, and `main` calls `clear(bag, bag)`
- **THEN** stderr is exactly `panic: field accessed while borrowed` and `  at app/main.prism:9:52`, each followed by a newline, and the exit status is 101

#### Scenario: Model objects changed through references
- **WHEN** a program declares `struct Todo { val id: Int, var title: String, var done: Bool }` and `fun Todo.toggle() { done = !done }`, `fun Todo.rename(t: String) { title = t }`, builds `val todos = listOf(Todo(1, "a", false), Todo(2, "b", false))`, runs `for (t in todos) { t.toggle() }`, `todos[1].rename("c")` and prints each item's title and `done` with `--check-allocations`
- **THEN** stdout is `a true` and `c true`, one per line, and the exit status is 0
