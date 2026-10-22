## ADDED Requirements

### Requirement: Var Fields Are Writable Through Any Path
A `var` field MUST be a mutable place wherever it is reached: through a shared `&` or `&mut` reference, an owned `val` or `var` binding, a `val` field, a list element, a box or `this`. It MAY be assigned, compound-assigned, borrowed with `&mut` and be the receiver of a `mut fun` call. A `val` field MUST NOT be assigned or mutably borrowed through any path (`E4003`), and the value a reference points at MUST still be replaced only through `&mut` at every layer (`*r = v`).

#### Scenario: Writing fields through a shared reference
- **WHEN** `struct User { var name: String, var age: Int, val id: Int }` is declared and `fun g(u: &User) { u.age = 3; u.name = "x"; u.age += 1 }`, `fun h(u: User) { u.age = 3 }` and `fun k(us: &List<User>) { for (u in us) { u.age = 0 } }` are checked
- **THEN** every function typechecks

#### Scenario: Val fields and whole values stay immutable
- **WHEN** the `User` above is declared and `fun a(u: &User) { u.id = 3 }` and `fun b(u: &User, v: User) { *u = v }` are checked
- **THEN** the type checker emits `E4003` for each

#### Scenario: A field write is seen through every reference
- **WHEN** `struct Counter { var n: Int }`, `fun bump(c: &Counter) { c.n += 1 }` and `fun main() { val c = Counter(0); bump(c); bump(c); println(c.n) }` run
- **THEN** stdout is `2`

### Requirement: Borrows of Guarded Fields Hold an Access
A `var` field whose type is not `Copy` (a type parameter unless bounded by `Copy`) MUST be guarded. A borrow of a guarded field, or of a place reached through one, MUST hold an access to the guarded fields its path crosses (the innermost of each run with no dereference or element between), exclusive for a mutable borrow or `mut fun` receiver ending at that field and shared otherwise, until its statement ends, or the block of the `val` or `var` it initializes.

#### Scenario: Iterating a field while replacing it through an alias
- **WHEN** `struct Bag { var items: List<String> }` is declared and `fun clear(a: &Bag, b: &Bag) { for (s in a.items) { b.items = listOf() } }` and `fun main() { val bag = Bag(listOf("x")); clear(bag, bag) }` run
- **THEN** stderr is `panic: field accessed while borrowed` and the location of `b.items` in the assignment, and the exit status is 101

#### Scenario: A borrow bound to a val holds its access to the block's end
- **WHEN** the `Bag` above is declared and `fun f(a: &Bag, b: &Bag) { val first = &a.items[0]; b.items.add("y"); println(first) }` and `fun main() { val bag = Bag(listOf("x")); f(bag, bag) }` run
- **THEN** stderr is `panic: field accessed while borrowed` and the location of the call of `add`, and the exit status is 101

#### Scenario: Accesses end with their statement
- **WHEN** the `Bag` above is declared and `fun f(a: &Bag, b: &Bag) { println(a.items.size); b.items = listOf("y", "z"); println(a.items.size) }` and `fun main() { val bag = Bag(listOf("x")); f(bag, bag) }` run with `--check-allocations`
- **THEN** stdout is `1` and `2`, one per line, and the exit status is 0

### Requirement: Writes of Guarded Fields Are Exclusive Accesses
A write of a guarded field MUST be an exclusive access for the write alone, and a mutable borrow taken through a shared reference of a place reached through a guarded field MUST hold its access to the last guarded field it crosses exclusive. An access that conflicts with a held one, their memory overlapping and one of them exclusive, MUST end the program with the run-time error `field accessed while borrowed` at the new access. A `var` field of a `Copy` type MUST take no access.

#### Scenario: Writing an element's field while the list is read
- **WHEN** `struct Todo { var title: String }` and `struct Bag { var items: List<Todo> }` are declared and `fun f(a: &Bag, b: &Bag) { for (t in a.items) { b.items[0].title = "y" } }` and `fun main() { val bag = Bag(listOf(Todo("x"))); f(bag, bag); println(bag.items[0].title) }` run with `--check-allocations`
- **THEN** stdout is `y`, and the exit status is 0: the loop only reads the list, and the write replaces a field of an element

#### Scenario: Copy fields take no access
- **WHEN** `struct Counter { var n: Int }` is declared and `fun f(a: &Counter, b: &Counter) { val r = &a.n; b.n = 5; println(r) }` and `fun main() { val c = Counter(1); f(c, c) }` run
- **THEN** stdout is `5`, and the exit status is 0

### Requirement: Replacing an Element Takes Its Guarded Field
A write of an element or of a box's contents that owns memory, reached through a shared reference past a guarded field, and a mutable borrow of such a place that is not `Copy`, MUST take an exclusive access to the last guarded field before it: a borrow reaching into that element through the field's value in another body holds an access to the field only. A `Copy` place past the field owns nothing and MUST take an exclusive access to its own memory only.

#### Scenario: Replacing an element while a callee iterates into it
- **WHEN** `struct Bag { var items: List<List<String>> }` is declared and `fun h(xs: &List<List<String>>, b: &Bag) { for (x in xs[0]) { b.items[0] = listOf(); println(x) } }` and `fun main() { val bag = Bag(listOf(listOf("a"))); h(bag.items, bag) }` run
- **THEN** stderr is `panic: field accessed while borrowed` and the location of `b.items[0]` in the assignment, and the exit status is 101: the write would free the list the loop walks

### Requirement: A Function Value Called in a Guarded Field Holds an Access
A call of a function value held in a guarded field, or in a place reached through one, MUST hold the shared accesses a borrow of the value would take, from after its arguments are evaluated to the end of the call when its result holds no borrow.

#### Scenario: Replacing a closure while it runs
- **WHEN** `struct H { var f: () -> Unit }` and `val G: H = H({ println("a") })` are declared and `fun main() { val s = "x" + "y"; G.f = { G.f = { println("b") }; println(s) }; G.f() }` runs
- **THEN** stderr is `panic: field accessed while borrowed` and the location of `G.f` in the closure's assignment, and the exit status is 101: the write would free the closure running, and `s` with it

### Requirement: A Replaced Value Is Dropped After the Write
A write of a value reached through a reference MUST store the new value before the old one is dropped, so that a drop hook reaching the place through another reference sees the new value, and clearing a list MUST empty it before its elements are dropped. An access the write holds lasts through the drop, so a hook borrowing the field being written ends the program with `field accessed while borrowed`.

#### Scenario: A drop hook during a write sees the new value
- **WHEN** `struct B { val n: Int }` has a drop hook printing `Global.inner.c.x`, `struct Inner { val c: Heap<C>, val b: Heap<B>? }` with `struct C { val x: Int }`, `struct Holder { var inner: Inner }` and `val Global: Holder = Holder(Inner(Heap(C(1)), Heap(B(1))))` are declared and `main` runs `Global.inner = Inner(Heap(C(2)), null)` and prints `Global.inner.c.x` with `--check-allocations`
- **THEN** stdout is `2` and `2`, one per line, and the exit status is 0

#### Scenario: A drop hook during a clear sees an empty list
- **WHEN** `struct Item { val c: Heap<C> }`, `struct Bag { var items: List<Item> }` and `val Global: Bag` holding two items are declared, `C`'s drop hook prints `Global.items[0].c.x`, and `main` runs `Global.items.clear()`
- **THEN** stderr is `panic: list index 0 out of range for size 0` and the location of the hook's read, and the exit status is 101: the hook finds no element, never a dropped one

### Requirement: Returned Borrows Hand Their Accesses to the Caller
A function, extension, closure or composable whose result type can hold a borrow MUST return with the accesses it still holds at its return left held, and its caller MUST end them where the call's temporary scope ends: the end of the statement holding the call, or the block of the binding the call initializes when that binding can hold a borrow. A function whose result holds no borrow MUST end its accesses before it returns.

#### Scenario: A getter lends a guarded field
- **WHEN** `struct Bag { var items: List<String> }`, `fun Bag.first(): &String = &items[0]` and `fun main() { val bag = Bag(listOf("x")); println(bag.first()); bag.items = listOf("y"); println(bag.first()) }` run with `--check-allocations`
- **THEN** stdout is `x` and `y`, one per line, and the exit status is 0

#### Scenario: A returned borrow keeps its access in the caller
- **WHEN** the `Bag` and `first` above are declared and `fun f(a: &Bag, b: &Bag) { val s = a.first(); b.items = listOf(); println(s) }` and `fun main() { val bag = Bag(listOf("x")); f(bag, bag) }` run
- **THEN** stderr is `panic: field accessed while borrowed` and the location of `b.items`, and the exit status is 101

### Requirement: Copy Reads and Assigned Values End Their Accesses Early
A borrow of a guarded field, or a returned borrow holding accesses, that is used only to copy a `Copy` value out MUST hold its accesses only until the copy is made. An assignment MUST evaluate its value, then, when the value's type holds no borrow, end the accesses taken while evaluating it, and then write its target.

#### Scenario: Replacing a field with a value computed from it
- **WHEN** `struct Bag { var items: List<Int> }` is declared and `fun main() { val bag = Bag(listOf(1, 2, 3)); val r = &bag; r.items = r.items.map { it * 2 }; println(r.items[2]) }` runs with `--check-allocations`, with `/prism/collections` imported
- **THEN** stdout is `6`, and the exit status is 0

#### Scenario: A copied element does not hold its access
- **WHEN** `struct Bag { var items: List<Int> }` is declared and `fun f(a: &Bag, b: &Bag) { val n: Int = a.items[0]; b.items = listOf(n + 1); println(b.items[0]) }` and `fun main() { val bag = Bag(listOf(1)); f(bag, bag) }` run with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

### Requirement: A Borrow of a Guarded Field Cannot Outlive Its Access
A borrow of a guarded field, or a reference derived from one, used after the scope of its access ended MUST be rejected by the borrow checker with `E5006`, saying that the borrow outlives the field's access and labelling the end of the statement or block that ends it. Conflicts between a write or mutable borrow of a `var` field through a shared reference and a live borrow of an overlapping place in the same body MUST be rejected statically (`E5003`, `E5004`).

#### Scenario: A borrow kept past its statement rejected
- **WHEN** `struct Bag { var items: List<String> }` is declared and `fun f(a: &Bag): Int { var first: &String = &"z"; if (a.items.size > 0) { first = &a.items[0] }; return first.length }` is checked
- **THEN** the borrow checker emits `E5006`, saying that a borrow of the field `items` outlives its access, labelling the end of the statement `first = &a.items[0]` and the later use `first.length`

#### Scenario: Reading a state held in a var field
- **WHEN** `struct M { var s: MutableState<List<String>> }` is declared and `fun f(a: &M) { for (x in a.s.value) { println(x) } }`, `fun g(a: &M) { val v = &a.s.value; println(v.size) }` and `fun main() { val m = M(mutableStateOf(listOf("a"))); f(m); g(m) }` run with `--check-allocations`, with `/prism/compose/runtime` imported
- **THEN** stdout is `a` and `1`, one per line, and the exit status is 0: the state's guard, which reads the borrow of `s`, ends before the access to `s` does

#### Scenario: A conflict in one body is a compile error
- **WHEN** `struct Bag { var items: List<String> }` and `fun greet(s: &String) {}` are declared and `fun f(r: &Bag) { val s = &r.items[0]; r.items = listOf(); greet(s) }` is checked
- **THEN** the borrow checker emits `E5004` at `r.items` in the assignment

### Requirement: A Captured Path Stops Before a Guarded Field Reached Through a Reference
A captured path MUST also stop before a guarded `var` field reached through a shared reference (references, "Borrows of Guarded Fields Hold an Access"), so that the closure takes that field's access each time its body uses it rather than for as long as the closure value lives.

#### Scenario: A path stops before a guarded field reached through a reference
- **WHEN** `struct Bag { var items: List<Int>, var count: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(b: &Bag): Int = run { b.items.size + b.count }`
- **THEN** the closure captures the one path `*b`, borrowed, and not `b.items`: `items` is a guarded field reached through the reference `b`, and the path `b.count` is subsumed by its prefix `*b`

## MODIFIED Requirements

### Requirement: Mutable Receivers Must Be Mutable Places
The receiver of a `mut fun` call MUST be borrowed mutably without `&mut`. It MUST be a `var` binding, a `var` field reached through any path (references, "Var Fields Are Writable Through Any Path"), a field path whose every hop is mutable, a place reached through `&mut` (a `val` binding holding a `&mut T` is reborrowed), or a temporary. A `val` binding, a `val` field, or any other place reached through a shared `&` MUST be rejected with `E4003`.

#### Scenario: Method receivers borrow implicitly
- **WHEN** `struct User { var name: String }` and `mut fun User.rename(n: String) { name = n }` are declared, and a body declares `var u = User("a")` and `val w = User("b")` and calls `u.rename("x")` and `w.rename("y")`
- **THEN** the type checker accepts `u.rename("x")`, which borrows `u` mutably without `&mut`, and emits `E4003` for `w.rename("y")`, with help suggesting `var w`

#### Scenario: Mutable receivers through references
- **WHEN** `mut fun User.rename(n: String)` is declared, and `fun f(m: &mut User) { m.rename("x"); m.rename("y") }` and `fun g(r: &User) { r.rename("x") }` are checked
- **THEN** the type checker accepts `f`, reborrowing `m` for each call, and emits `E4003` for `g`

#### Scenario: Mutable receiver on a field path
- **WHEN** `struct User { var name: String }`, `struct Team { var lead: User, val owner: User }` and `mut fun User.rename(n: String)` are declared, and a body declares `var t: Team` and calls `t.lead.rename("x")` and `t.owner.rename("y")`, and `fun h(p: &mut Team) { p.lead.rename("z") }` is checked
- **THEN** the type checker accepts `t.lead.rename("x")` and `h`, and emits `E4003` for `t.owner.rename("y")`

#### Scenario: Mutable receiver on a var field through a shared reference
- **WHEN** `struct User { var name: String }`, `struct Team { var lead: User, val owner: User }` and `mut fun User.rename(n: String)` are declared, and `fun k(t: &Team) { t.lead.rename("x") }` and `fun m(t: &Team) { t.owner.rename("y") }` are checked
- **THEN** the type checker accepts `k`, whose call holds an exclusive access to `t.lead`, and emits `E4003` for `m`, because `owner` is a `val` field

#### Scenario: Mutable receiver of a temporary
- **WHEN** `fun make(): User` and `mut fun User.rename(n: String)` are declared and `fun f() { make().rename("x") }` is checked
- **THEN** the file typechecks successfully, as `&mut make()` does

#### Scenario: Mutable call on the implicit receiver
- **WHEN** `mut fun User.rename(n: String)` is declared, and `mut fun User.reset() { rename("") }` and `fun User.peek() { rename("") }` are checked
- **THEN** the type checker accepts `reset`, reborrowing `this`, and emits `E4003` for `peek`, because its `this` is a shared borrow

#### Scenario: Mutable safe call on a nullable place
- **WHEN** `mut fun User.rename(n: String)` is declared, and a body declares `var u: User? = null` and `val v: User? = null` and runs `u?.rename("x")` and `v?.rename("y")`
- **THEN** the type checker accepts `u?.rename("x")` and emits `E4003` for `v?.rename("y")`

### Requirement: Closures Capture Paths
A closure MUST capture, for each use of a binding of an enclosing scope, the path that use reads: the binding, then each field access and `Heap<T>` dereference the use goes through, and a first dereference of the binding itself when it is a `val` reference. A path MUST stop at an index, a safe navigation, a state's `value`, a call, and any other dereference of a reference. When one captured path is a prefix of another, the closure MUST capture the prefix only.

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

