## ADDED Requirements

### Requirement: Owning Closures Take Shares of the Paths They Capture
A closure that owns its captures and captures a path reaching an `Rc` MUST take, where it is built, a share of the first `Rc` on the path, instead of owning the path's binding or holding a borrow, and MUST read the rest of the path through that share when it runs. The binding MUST stay usable, and the closure MUST hold no borrow for that capture.

#### Scenario: An escaping closure takes a share through a reference
- **WHEN** `struct Counter { var n: Int }` and `fun clicker(c: &Rc<Counter>): () -> Unit = { c.n += 1 }` are declared and `fun main() { val c = Rc(Counter(0)); val click = clicker(c); click(); click(); println(c.n) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0: the closure owns a share, not a borrow of `c`

#### Scenario: A stored closure leaves its share's binding usable
- **WHEN** `struct Todo { val title: String, var done: Bool }`, `fun Todo.toggle() { done = !done }` and `struct Button { val onClick: () -> Unit }` are declared and `fun main() { val t = Rc(Todo("a", false)); val b = Button({ t.toggle() }); b.onClick(); println(t.done) }` runs with `--check-allocations`
- **THEN** stdout is `true`, and the exit status is 0

## MODIFIED Requirements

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

