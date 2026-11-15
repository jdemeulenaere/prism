# Spec Delta: ownership

## ADDED Requirements

### Requirement: A Class Type Is Clone and Never Copy
A class type MUST be `Clone` and MUST NOT be `Copy`, like an `Rc<T>`: a struct or enum that holds a class value MUST NOT be declared `Copy` (`E4016`) and MAY be declared `Clone`; a class type MUST satisfy a `Clone` bound and MUST NOT satisfy a `Copy` bound. `.clone()` on a class value MUST be accepted and give another reference to the same object.

#### Scenario: A class as a type argument with a bound
- **WHEN** `class Todo(val id: Int)`, `fun <T : Clone> twice(x: &T): T = x.clone()` and `fun <T : Copy> same(x: T): T = x` are declared and `fun a(t: Todo): Todo = twice(t)` and `fun b(t: Todo): Todo = same(t)` are checked
- **THEN** the type checker accepts `a` and rejects `b`, saying that `Todo` is not `Copy`

### Requirement: Consuming a Class Value Takes a Share
A consuming position ("Consuming Positions") whose value is a place of class type MUST take another reference to the object and leave the place initialized and usable: a local, a parameter, `this`, a property, a list element, a top-level value, the referent of a reference and a capture alike. A value of class type that is not a place MUST be moved, as any temporary. `E5001` and `E4017` MUST NOT be reported for a value of class type.

#### Scenario: Every consuming use leaves the binding usable
- **WHEN** `class Todo(val id: Int)`, `struct Row { val todo: Todo }`, `fun take(t: Todo): Int = t.id` and `fun main() { val t = Todo(1); val u = t; var v = t; v = t; val r = Row(t); val xs = listOf(t, t); println(take(t) + take(t) + u.id + v.id + r.todo.id + xs[1].id) }` run with `--check-allocations`
- **THEN** stdout is `6`, and the exit status is 0

#### Scenario: A class value taken from a field, an element, a reference and a top-level value
- **WHEN** `class Todo(val id: Int)`, `struct Row { val todo: Todo }`, `val First: Todo = Todo(1)` and `fun main() { val r = Row(Todo(2)); val xs = listOf(Todo(3)); val a = r.todo; val b = xs[0]; val ref: &Todo = &a; val c: Todo = ref; val d = First; println(a.id + b.id + c.id + d.id) }` run with `--check-allocations`
- **THEN** stdout is `8`, and the exit status is 0: none of the four is a move out of where the value lives

#### Scenario: A list of objects is still moved, and named as written
- **WHEN** `class Todo(val id: Int)`, `fun eat(todos: List<Todo>): Int = todos.size` and `fun main() { val todos = listOf(Todo(1)); println(eat(todos)); println(eat(todos)) }` are checked
- **THEN** the borrow checker emits `E5001` for `todos`, with the note `'todos' has type 'List<Todo>', which is not 'Copy'`: a diagnostic of any stage names a class as the program wrote it, never as the share it is lowered to

#### Scenario: The same uses of a string are still moves
- **WHEN** `struct Row { val name: String }` and `fun f(r: &Row): String = r.name` and `fun g(s: String): Int { val a = s; return s.length }` are checked
- **THEN** the type checker emits `E4017` in `f` and the borrow checker `E5001` in `g`, as before

### Requirement: A Binding Holds Its Object Until Its Scope Ends
A binding of class type MUST hold its reference from its initialization to the end of its scope, whatever uses consume it in between; a parameter and `this` to the end of the callee; a temporary to the end of its statement. An object MUST be destroyed when its last reference is released, and its properties released then in declaration order. An assignment to a `var` binding or property of class type MUST store the new reference before it releases the old one.

#### Scenario: An object outlives the binding that made it
- **WHEN** `class Node(val id: Int)`, `class Holder { var node: Node? = null }` and `fun fill(h: Holder) { val n = Node(9); h.node = n }` are declared and `fun main() { val h = Holder(); fill(h); println(h.node?.id ?: 0); h.node = Node(1); println(h.node?.id ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `9` and `1`, one per line, the exit status is 0 and no object is reported leaked or freed twice

### Requirement: Closures That Own Their Captures Share Class Values
A closure that owns its captures (`references`) and reads a path through a class value MUST take, where it is built, a reference to the first class value on the path that no `var` property precedes, and MUST read the rest of the path through it when it runs. It MUST NOT copy a property read through a class value where it is built. The captured binding MUST stay usable.

#### Scenario: A stored closure reads a property when it runs
- **WHEN** `class Counter { var count: Int = 0; val step: Int = 2 }` and `struct Button { val onClick: () -> Int }` are declared and `fun main() { val c = Counter(); val b = Button({ c.count + c.step }); c.count = 5; println(b.onClick()); println(c.count) }` runs with `--check-allocations`
- **THEN** stdout is `7` and `5`, one per line, and the exit status is 0: the closure holds a reference to the object and reads `count` and `step` when it is called

### Requirement: A Capture Is Not Rejected for Being a Class Value
`CannotCaptureByValue` (`E4028`) MUST NOT be reported for a capture because its type is a class: a class value that the closure's builder does not own is shared. It MUST still be reported for a captured `var` local, whatever its type.

#### Scenario: A nested closure captures an enclosing closure's object
- **WHEN** `class Counter { var count: Int = 0 }`, `fun store(f: escaping () -> Unit): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(c: Counter): Int = run { store { c.count += 1 } }` is checked
- **THEN** the file passes `prism check`: the inner closure takes its own reference, where a `String` captured this way is `E4028`

#### Scenario: A var local of class type is still not captured by value
- **WHEN** `class Counter { var count: Int = 0 }` and `struct Button { val onClick: () -> Unit }` are declared and `fun f(): Button { var c = Counter(); val b = Button({ c.count += 1 }); c = Counter(); return b }` is checked
- **THEN** the type checker emits `E4028` for `c`, saying that the variable `c` cannot be captured by value, with help suggesting a `val`

### Requirement: Classes Have No Drop or Clone Hook
A drop hook or a clone hook declared for a class type MUST be rejected with `E4044`.

#### Scenario: A drop hook on a class
- **WHEN** `class Session(val id: Int)` and `operator mut fun Session.drop() { }` are checked
- **THEN** the type checker emits `E4044`, saying that a class has no destructor in this version
