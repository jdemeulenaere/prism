## ADDED Requirements

### Requirement: A Share Reads Like a Shared Reference
Every read that looks through a `Heap<T>` MUST look through an `Rc<T>`: field reads, calls with shared receivers, safe navigation, `when` subjects, `for` iterables, template parts and copy-out of `Copy` contents. Where a parameter has type `&T` or `(&T)?`, an `Rc<T>` argument, behind any references, MUST lend its contents as a box does, without being consumed.

#### Scenario: Reading and lending a share
- **WHEN** `struct Todo { val id: Int, val title: String }` and `fun show(t: &Todo): Int = t.id` are declared and `fun f(r: Rc<Todo>, rr: &Rc<Todo>, xs: &List<Rc<Todo>>): Int { var n = show(r) + show(rr) + r.title.length; for (t in xs) { n += show(t) }; return n }` is checked
- **THEN** the file typechecks, and `r` is not reported as moved

### Requirement: The Contents of a Share Are Never Moved or Replaced
The contents of an `Rc<T>` MUST NOT be moved out (`E4017`, with help suggesting a borrow or a clone through a borrow), replaced (`*r = v`), mutably borrowed or given to a `mut fun` receiver (`E4003`), except for their `var` fields, which MUST be writable through a share as through any shared reference, an `Rc` dereference being a shared layer for guarded fields' accesses.

#### Scenario: Writing a var field through a share
- **WHEN** `struct Todo { val id: Int, var done: Bool, var title: String }` and `fun Todo.toggle() { done = !done }` are declared and `fun f(r: Rc<Todo>) { r.toggle(); r.title = "x" }` is checked
- **THEN** the file typechecks

#### Scenario: Moving or replacing the contents rejected
- **WHEN** the `Todo` above and `mut fun Todo.reset()` are declared and `fun a(r: Rc<Todo>): Todo = r`, `fun b(r: Rc<Todo>, t: Todo) { *r = t }`, `fun c(r: Rc<Todo>) { r.reset() }` and `fun d(r: Rc<Todo>) { r.id = 2 }` are checked
- **THEN** the type checker emits `E4017` for `a`, with help suggesting a borrow, and `E4003` for `b`, `c` and `d`
