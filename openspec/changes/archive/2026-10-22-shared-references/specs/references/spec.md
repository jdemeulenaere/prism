## ADDED Requirements

### Requirement: A Share Reads Like a Shared Reference
Every read that looks through a `Heap<T>` MUST look through an `Rc<T>`: field reads, calls with shared receivers, safe navigation, `when` subjects, `for` iterables, template parts and copy-out of `Copy` contents. Where a parameter has type `&T` or `(&T)?`, an `Rc<T>` argument, behind any references, MUST lend its contents as a box does, without being consumed, and a borrowed share MUST convert to a borrow of its contents (`&Rc<T>` as `&T`).

#### Scenario: Reading and lending a share
- **WHEN** `struct Todo { val id: Int, val title: String }` and `fun show(t: &Todo): Int = t.id` are declared and `fun f(r: Rc<Todo>, rr: &Rc<Todo>, xs: &List<Rc<Todo>>): Int { var n = show(r) + show(rr) + r.title.length; for (t in xs) { n += show(t) }; return n }` is checked
- **THEN** the file typechecks, and `r` is not reported as moved

#### Scenario: Matching, copying and printing through a share
- **WHEN** `enum Shape { Circle(Int), Square(Int) }` is declared and `fun area(s: Rc<Shape>): Int = when (s) { Shape.Circle(val r) -> 3 * r * r; Shape.Square(val w) -> w * w }` and `fun main() { val k = Rc(3); val m: Int = k; println(area(Rc(Shape.Circle(2))) + m); println("$k") }` run with `--check-allocations`
- **THEN** stdout is `15` and `3`, and the exit status is 0

### Requirement: The Contents of a Share Are Never Moved or Replaced
The contents of an `Rc<T>` MUST NOT be moved out (`E4017`, with help suggesting a borrow or a clone through a borrow), replaced (`*r = v`), mutably borrowed or given to a `mut fun` receiver (`E4003`), except for their `var` fields, which MUST be writable through a share as through any shared reference, an `Rc` dereference being a shared layer for guarded fields' accesses.

#### Scenario: Writing a var field through a share
- **WHEN** `struct Todo { val id: Int, var done: Bool, var title: String }` and `fun Todo.toggle() { done = !done }` are declared and `fun f(r: Rc<Todo>) { r.toggle(); r.title = "x" }` is checked
- **THEN** the file typechecks

#### Scenario: Moving or replacing the contents rejected
- **WHEN** the `Todo` above and `mut fun Todo.reset()` are declared and `fun a(r: Rc<Todo>): Todo = r`, `fun b(r: Rc<Todo>, t: Todo) { *r = t }`, `fun c(r: Rc<Todo>) { r.reset() }` and `fun d(r: Rc<Todo>) { r.id = 2 }` are checked
- **THEN** the type checker emits `E4017` for `a`, with help suggesting a borrow, and `E4003` for `b`, `c` and `d`

### Requirement: Shares of One Value Guard Its Fields Together
Since every share of a value reaches the same memory, a borrow of a guarded field through one share and a write or mutable borrow of it through another MUST conflict at run time (`field accessed while borrowed`, located at the second access), as through two shared references, and so MUST replacing a guarded field holding a share while a borrow reaches into its contents.

#### Scenario: Two shares of one value alias
- **WHEN** `struct Bag { var items: List<String> }` is declared and `fun main() { val a = Rc(Bag(listOf("x"))); val b = a.clone(); for (s in a.items) { b.items.add("z") } }` runs with `--check-allocations`
- **THEN** stderr is `panic: field accessed while borrowed` located at `b.items`, and the exit status is 101

#### Scenario: A share replaced while its contents are borrowed
- **WHEN** `struct Todo { var title: String }`, `struct Holder { var current: Rc<Todo> }` and `fun show(t: &Todo, h: &Holder) { h.current = Rc(Todo("other")); println(t.title) }` are declared and `fun main() { val h = Holder(Rc(Todo("first"))); show(h.current, h) }` runs with `--check-allocations`
- **THEN** stderr is `panic: field accessed while borrowed` located at `h.current` in `show`, and the exit status is 101

## MODIFIED Requirements

### Requirement: Closures Capture Paths
A closure MUST capture, for each use of a binding of an enclosing scope, the path that use reads: the binding, then each field access and `Heap<T>` or `Rc<T>` dereference the use goes through, and a first dereference of the binding itself when it is a `val` reference. A path MUST stop at an index, a safe navigation, a state's `value`, a call, and any other dereference of a reference. When one captured path is a prefix of another, the closure MUST capture the prefix only.

#### Scenario: A closure captures the fields it uses
- **WHEN** `struct P { var x: Int, var y: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(): Int { var p = P(1, 2); return run { p.x + p.y + p.x } }`
- **THEN** the closure captures the paths `p.x` and `p.y`, each once, both borrowed, and not the binding `p`

#### Scenario: A use of the whole binding subsumes its paths
- **WHEN** `struct P { var x: Int, var y: Int }`, `struct Q { val p: P, val n: Int }`, `fun size(p: &P): Int = p.x` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(q: Q): Int = run { q.p.x + size(q.p) + q.n }` and `fun g(q: Q): Int = run { q.n + size(q.p) + q.p.y + q.p.x }`
- **THEN** each closure captures the paths `q.p` and `q.n`, in the order of the fields of `Q` whatever the order of the uses

#### Scenario: Paths go through references and boxes
- **WHEN** `struct Todo { val id: Int, val title: String }`, `struct P { var x: Int, var y: Int }`, `struct Cell { val inner: Heap<P> }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(t: &Todo, c: &Cell): Int = run { t.id + c.inner.x }`
- **THEN** the closure captures the paths `t.id` and `c.inner.x`, the first through the reference `t` and the second through the reference `c` and the box `c.inner`

#### Scenario: Paths stop at indices, safe navigations and other references
- **WHEN** `struct P { var x: Int, var y: Int }`, `struct Bag { val items: List<Int>, val tag: P? }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(b: &Bag, i: Int, rr: &&P): Int = run { b.items[i] + (b.tag?.x ?: 0) + rr.x }`
- **THEN** the closure captures the paths `b.items`, `b.tag`, `i` and `*rr`, which ends before the dereference of the reference `*rr` holds

#### Scenario: A path does not go through a var reference
- **WHEN** `struct Todo { val id: Int, val title: String }` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(a: &Todo, b: &Todo): Int { var r = a; val g = { r.id }; r = b; return run(g) }` is checked
- **THEN** the borrow checker emits `E5004` at the assignment `r = b`, because the closure captures the binding `r`, whose later re-pointing it would see

#### Scenario: Paths go through shares
- **WHEN** `struct P { var x: Int, var y: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(r: Rc<P>): Int = run { r.x + r.y }`
- **THEN** the closure captures the paths `r.x` and `r.y`, both borrowed, through the share `r`

### Requirement: A Captured Path Stops Before a Guarded Field Reached Through a Reference
A captured path MUST also stop before a guarded `var` field reached through a shared reference or a share (references, "Borrows of Guarded Fields Hold an Access"), so that the closure takes that field's access each time its body uses it rather than for as long as the closure value lives.

#### Scenario: A path stops before a guarded field reached through a reference
- **WHEN** `struct Bag { var items: List<Int>, var count: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(b: &Bag): Int = run { b.items.size + b.count }`
- **THEN** the closure captures the one path `*b`, borrowed, and not `b.items`: `items` is a guarded field reached through the reference `b`, and the path `b.count` is subsumed by its prefix `*b`

#### Scenario: A path stops before a guarded field reached through a share
- **WHEN** `struct Bag { var items: List<Int>, var count: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(b: Rc<Bag>): Int = run { b.items.size + b.count }`
- **THEN** the closure captures the one path `*b`, borrowed: `items` is a guarded field reached through the share `b`
