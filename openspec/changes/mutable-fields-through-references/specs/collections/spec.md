## MODIFIED Requirements

### Requirement: Writing Elements Needs a Mutable List
Assigning `xs[i] = v`, compound-assigning `xs[i] += v`, borrowing `&mut xs[i]` and calling a mutating member `xs[i].add(v)` MUST need a mutable place: the list must be a `var` binding, a `var` field (reached through any path), or reached through `&mut` or a writable `Heap<T>` (`E4003` otherwise). Writing a `var` field of an element (`xs[i].done = true`) MUST NOT need a mutable list, since a `var` field is writable through any path. An assignment MUST drop the old element and move the value in.

#### Scenario: Writing an element of a list that is not mutable rejected
- **WHEN** `fun f(xs: &List<Int>) { xs[0] = 1 }` and `fun g() { val ys = listOf(1); ys[0] += 1 }` are checked
- **THEN** the type checker emits `E4003` for each

#### Scenario: Writing a field of an element of a shared list
- **WHEN** `struct Todo { var done: Bool }` is declared and `fun f(xs: &List<Todo>) { xs[0].done = true }` and `struct Bag { var items: List<Int> }` with `fun g(b: &Bag) { b.items[0] = 1 }` are checked
- **THEN** both typecheck: `done` is a `var` field, and `b.items` is a `var` field, so its list is a mutable place whose write holds an exclusive access to it

