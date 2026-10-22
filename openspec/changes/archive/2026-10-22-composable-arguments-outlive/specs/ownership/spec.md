## MODIFIED Requirements

### Requirement: Built-In Copy Types
`Int`, `Double`, `Bool`, `Char`, `Unit`, `Nothing`, the built-in `Range` and shared borrows `&T`, function references `&F` included, MUST be `Copy`, and `T?` MUST be `Copy` exactly when `T` is. A type parameter MUST be `Copy` exactly when it is bounded by `Copy`. `&mut T`, `String`, `Heap<T>`, `Rc<T>`, function types (composable or not), unbounded or `Clone`-bounded type parameters and type names with no declaration in scope MUST NOT be `Copy`.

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
- **WHEN** `fun keep(f: &() -> Unit) {}` and `fun hold(f: escaping () -> Unit) {}` are declared and `fun a(onClick: &() -> Unit) { keep(onClick); keep(onClick) }` and `fun b(h: escaping () -> Unit) { hold(h); hold(h) }` are checked
- **THEN** the borrow checker accepts `a`, which copies the function reference that replaced the attached value (`composable-arguments-outlive`), and emits `E5001` for the second use of `h` in `b`

