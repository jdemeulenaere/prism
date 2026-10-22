## ADDED Requirements

### Requirement: Owning Closures Take Shares of the Paths They Capture
A closure that owns its captures and reads a path of a `val` binding through an `Rc` MUST take, where it is built, a share of the first `Rc` on the path (the binding, a field holding one, or a reference's referent) when no `var` field comes before it ("A Share Is Taken Once per Rc and Before Var Fields"), instead of owning the binding or holding a borrow, and MUST read the rest of the path through it when it runs. The binding MUST stay usable, and the closure MUST hold no borrow for that path.

#### Scenario: An escaping closure takes a share through a reference
- **WHEN** `struct Counter { var n: Int }` and `fun clicker(c: &Rc<Counter>): () -> Unit = { c.n += 1 }` are declared and `fun main() { val c = Rc(Counter(0)); val click = clicker(c); click(); click(); println(c.n) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0: the closure owns a share, not a borrow of `c`

#### Scenario: A stored closure leaves its share's binding usable
- **WHEN** `struct Todo { val title: String, var done: Bool }`, `fun Todo.toggle() { done = !done }` and `struct Button { val onClick: () -> Unit }` are declared and `fun main() { val t = Rc(Todo("a", false)); val b = Button({ t.toggle() }); b.onClick(); println(t.done) }` runs with `--check-allocations`
- **THEN** stdout is `true`, and the exit status is 0

### Requirement: A Share Is Taken Once per Rc and Before Var Fields
An owning closure MUST take one share for every path it reads through the same `Rc`, and MUST NOT take a share of an `Rc` reached past a `var` field, which a later write may re-point: the share MUST be of an `Rc` before the path's first `var` field, through which the closure reads that field when it runs, as a Kotlin lambda reads a property.

#### Scenario: One share per Rc, read past a var field when it runs
- **WHEN** `struct Todo { val title: String }`, `struct Board { val current: Rc<Todo>, var next: Rc<Todo>, val id: Int }` are declared and `prism dump-typed-tree` runs on `fun watch(b: &Board, s: &Rc<Board>): () -> String = { b.current.title + s.next.title + b.current.title + b.id.toString() }`
- **THEN** the closure's captures print as `share b.current`, `copy b.id` and `share *s`, and a `main` that builds `Board(Rc(Todo("a")), Rc(Todo("x")), 7)` and `Rc(Board(Rc(Todo("y")), Rc(Todo("b")), 0))`, calls `watch` on them, then sets the share's `next` to `Rc(Todo("c"))` and prints the closure's result prints `aca7` with `--check-allocations`: the closure reads `next` through its share when it runs

#### Scenario: A nested closure's share is shared by its parent
- **WHEN** `struct Todo { val title: String }`, `struct Board { val current: Rc<Todo> }` and `struct Button { val onClick: () -> Unit }` are declared and `fun outer(b: &Board): Button = Button({ val inner = Button({ println(b.current.title) }); inner.onClick() })` and `fun main() { val o = outer(Board(Rc(Todo("a")))); o.onClick() }` run with `--check-allocations`
- **THEN** both closures share `b.current`, stdout is `a`, and the exit status is 0

### Requirement: Paths Without a Share Before a Var Field Are Not Shared
A path an owning closure reads with no `Rc` before its first `var` field MUST be taken by the rules for paths through no share, and a `var` binding MUST NOT be shared but taken by the rules for any `var` (`E4028`): neither has a stable owner whose share would see later writes.

#### Scenario: A share past a var field of a borrowed value is not taken
- **WHEN** `struct Todo { val title: String }` and `struct Board { val current: Rc<Todo>, var next: Rc<Todo>, val id: Int }` are declared and `fun watch(b: &Board): () -> String = { b.next.title.clone() }` is checked
- **THEN** the borrow checker emits `E5007` for the reference `b`, with a note that a closure takes a share read through a `var` field only from an `Rc` holding the field (keep the `Board` in an `Rc`) and help cloning `b.next` into a `val` before the closure; and an owning closure reading `board.next.title` of a local `val board: Board` owns `board`, so a later `board.next = Rc(Todo("c"))` is `E5001`

#### Scenario: A var binding is not shared
- **WHEN** `struct Counter { var n: Int }` and `struct Button { val onClick: () -> Unit }` are declared and `fun f(): Button { var c = Rc(Counter(0)); return Button({ c.n += 1 }) }` is checked
- **THEN** the type checker emits `E4028` for `c`

## MODIFIED Requirements

### Requirement: Owning Closures Copy the Val Paths They Can
A closure that owns its captures MUST copy each captured path that has projections, where the closure is built, when the path's type is `Copy`, its binding is a `val`, it dereferences no `&mut` reference, and every field it reads is a `val` field, since a `var` field may be written through any path (references, "Var Fields Are Writable Through Any Path"). A path it reads through an `Rc` reached before any `var` field MUST be shared ("Owning Closures Take Shares of the Paths They Capture"). Otherwise the closure MUST own the path's whole binding, merged with the binding's other paths, by the rules for capturing a binding by value.

#### Scenario: Copying a field leaves its binding usable
- **WHEN** `struct User { val id: Int, val name: String }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User) {}` are declared and `fun f(u: User): Button { val b = Button({ u.id + 1 }); take(u); return b }` is checked
- **THEN** the file passes `prism check`: the closure copies `u.id`, and `u` is moved only by `take(u)`

#### Scenario: A non-Copy field takes the whole binding
- **WHEN** `struct User { val id: Int, val name: String }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User) {}` are declared and `fun f(u: User): Button { val b = Button({ u.name.length + u.id }); take(u); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `u` in `take(u)`, with a related location at the closure labelled "value moved into closure here", because the closure owns the whole binding `u` for its path `u.name`, and `u.id` with it

#### Scenario: A var field of a val binding is not copied
- **WHEN** `struct Counter { var n: Int, val label: String }` and `struct Button { val onClick: () -> Int }` are declared and `fun f(c: Counter): Button { val b = Button({ c.n }); println(c.label); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `c` in `c.label`: `c.n` is a `var` field, which a later write through `c` could change, so the closure owns the whole binding `c` rather than a copy that would not see the write

### Requirement: Built-In Copy Types
`Int`, `Double`, `Bool`, `Char`, `Unit`, `Nothing`, the built-in `Range`, shared borrows `&T` and `attached` function types MUST be `Copy`, and `T?` MUST be `Copy` exactly when `T` is. A type parameter MUST be `Copy` exactly when it is bounded by `Copy`. `&mut T`, `String`, `Heap<T>`, `Rc<T>`, function types that are not `attached` (composable or not), unbounded or `Clone`-bounded type parameters and type names with no declaration in scope MUST NOT be `Copy`.

#### Scenario: Copy built-ins as fields of a Copy struct
- **WHEN** `struct S : Copy { val a: Int, val b: Double, val c: Bool, val d: Char, val e: Unit, val r: Range, val n: Int? }` is declared
- **THEN** the declaration typechecks successfully

#### Scenario: String is move-only
- **WHEN** `struct User : Copy { val name: String }` is declared
- **THEN** the type checker emits `E4016` naming the field `name` and the type `String`

#### Scenario: Non-Copy built-ins rejected in a Copy declaration
- **WHEN** a `: Copy` struct declares a field of type `Heap<Int>`, `() -> Unit`, `compose () -> Unit` or `String?`
- **THEN** the type checker emits `E4016` naming that field

#### Scenario: Unknown type name is not Copy
- **WHEN** `struct Id : Copy { val v: UInt64 }` is declared and no struct or enum `UInt64` is in scope
- **THEN** the type checker emits `E4016` naming the field `v`

#### Scenario: Shared borrows are Copy
- **WHEN** a file declares `val LIMIT = 10`, `val REF: &Int = &LIMIT` and `fun f(): &Int = REF` at top level
- **THEN** the file typechecks successfully, because reading a `&Int` copies the borrow

#### Scenario: Copy-bounded type parameters are Copy
- **WHEN** `fun <T : Copy> get(x: &T): T = x` and `fun <T : Clone> take(x: &T): T = x` are checked
- **THEN** `get` typechecks successfully, copying `x` out of the borrow, and the type checker emits `E4017` for `take`

#### Scenario: Attached function values are copied, plain ones moved
- **WHEN** `fun keep(f: attached () -> Unit) {}` and `fun hold(f: escaping () -> Unit) {}` are declared and `fun a(onClick: attached () -> Unit) { keep(onClick); keep(onClick) }` and `fun b(h: escaping () -> Unit) { hold(h); hold(h) }` are checked
- **THEN** the borrow checker accepts `a` and emits `E5001` for the second use of `h` in `b`

### Requirement: Built-In Clone Types
Every `Copy` type and `String` MUST be `Clone`, `T?` and `Heap<T>` MUST be `Clone` exactly when `T` is, and `Rc<T>` MUST be `Clone` whatever `T` is, cloning a share rather than its contents. A type parameter MUST be `Clone` exactly when it is bounded by `Copy` or `Clone`. `&mut T`, function types, unbounded type parameters and type names with no declaration in scope MUST NOT be `Clone`.

#### Scenario: Clone built-ins as fields of a Clone struct
- **WHEN** `struct Doc : Clone { val title: String, val note: String?, val body: Heap<Int>, val size: Int }` is declared
- **THEN** the declaration typechecks successfully

#### Scenario: Non-Clone built-ins rejected in a Clone declaration
- **WHEN** a `: Clone` struct declares a field of type `() -> Unit` (`struct Task : Clone { val run: () -> Unit }`)
- **THEN** the type checker emits `E4016` naming that field

#### Scenario: A share is Clone whatever its contents
- **WHEN** `struct Task : Clone { val run: Rc<() -> Unit> }` is declared and `fun f(t: &Rc<String>): Rc<String> = t.clone()` is checked
- **THEN** both typecheck: `Rc<() -> Unit>` is `Clone` although `() -> Unit` is not, and `t.clone()` takes a share

#### Scenario: Clone-bounded type parameters are Clone
- **WHEN** `fun <T : Clone> c(x: &Heap<T>): Heap<T> = x.clone()` is checked
- **THEN** the file typechecks successfully

