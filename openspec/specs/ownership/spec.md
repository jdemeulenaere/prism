# Ownership Specification

## Purpose
The ownership specification defines Prism's single-owner value model as the type checker enforces it: which types are `Copy` or `Clone`, how `: Copy` and `: Clone` declarations are checked, explicit cloning, what a move may take its value from, and why top-level declarations are immutable. It also holds the flow-sensitive rules that the borrow checker enforces on MIR: no use of a moved or uninitialized value, and reinitialization by assignment. Borrow conflicts are the `references` spec's.

## Requirements

### Requirement: Copy and Clone Are Declared on Structs and Enums
A struct or enum MUST be `Copy` only when it declares `: Copy`, and `Clone` only when it declares `: Clone` or `: Copy`. Without a marker it MUST be move-only and not cloneable, whatever its fields. A `Copy` value is duplicated implicitly by a bitwise copy that runs no user code. A `Clone` value is duplicated only by an explicit `.clone()`. Every other use of a non-`Copy` value moves it.

#### Scenario: Opt-in Copy struct
- **WHEN** `struct Point : Copy { val x: Double, val y: Double }` and `struct Line { val start: Point, val end: Point }` are declared and `fun f(l: Line): Point = l.start` is checked
- **THEN** the file typechecks successfully, because reading a `Copy` field copies it

#### Scenario: Struct without a marker is move-only
- **WHEN** `struct Point { val x: Int, val y: Int }` (no marker, all fields `Copy`) and `struct Line { val start: Point }` are declared and `fun f(l: Line): Point = l.start` is checked
- **THEN** the type checker emits `E4017`, because `Point` is not `Copy`

#### Scenario: Copy enum with payloads
- **WHEN** `enum Shape : Copy { Circle(Double), Square(Double), Empty }` and `struct Slot { val shape: Shape }` are declared and `fun f(s: Slot): Shape = s.shape` is checked
- **THEN** the file typechecks successfully

#### Scenario: Clone struct is not Copy
- **WHEN** `struct User : Clone { val name: String }` and `struct Team { val lead: User }` are declared, and `fun f(t: &Team): User = t.lead.clone()` and `fun g(t: &Team): User = t.lead` are checked
- **THEN** `f` typechecks successfully and the type checker emits `E4017` for `g`

#### Scenario: Copy implies Clone
- **WHEN** `struct Point : Copy { val x: Int }` is declared and `fun f(p: &Point): Point = p.clone()` is checked
- **THEN** the file typechecks successfully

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

### Requirement: Marker Declarations Are Checked Structurally
A `: Copy` declaration MUST be rejected with `InvalidMarkerDeclaration` (`E4016`) when any field or variant payload is not `Copy`, and a `: Clone` declaration when any is not `Clone`, unless the type has a clone hook; marker parameters count as satisfying it. The diagnostic MUST name the marker, the field (or variant and payload position) and its type, once per field. A local or imported struct or enum is `Copy` or `Clone` as its marker and, for a generic type, its type arguments say.

#### Scenario: Copy declaration with a non-Copy field rejected
- **WHEN** `struct User : Copy { val id: Int, val name: String, val tags: Heap<Int> }` is declared
- **THEN** the type checker emits `E4016` once for `name` and once for `tags`, and accepts `id`

#### Scenario: Copy enum with a non-Copy payload rejected
- **WHEN** `enum Event : Copy { Click(Int, Int), Text(String) }` is declared
- **THEN** the type checker emits `E4016` naming variant `Text`, its first payload and the type `String`

#### Scenario: Nested Copy types accepted
- **WHEN** `struct Point : Copy { val x: Int, val y: Int }` and `struct Rect : Copy { val origin: Point, val size: Point? }` are declared
- **THEN** both declarations typecheck successfully

#### Scenario: Field of a non-Copy struct rejected
- **WHEN** `struct Point { val x: Int }` (no marker) and `struct Rect : Copy { val origin: Point }` are declared
- **THEN** the type checker emits `E4016` naming `origin` and `Point`

#### Scenario: Clone declaration over Clone and Copy fields
- **WHEN** `struct Point : Copy { val x: Int }`, `struct User : Clone { val name: String }`, `struct Team : Clone { val lead: User, val at: Point }` and `struct Bad : Clone { val p: Raw }` with `struct Raw { val n: Int }` are declared
- **THEN** `Team` typechecks successfully and the type checker emits `E4016` for `Bad.p`

#### Scenario: Field of an imported marked type
- **WHEN** `geo/types` exports `public struct Point : Copy { val x: Int }`, `public struct Label : Clone { val text: String }` and `public struct Path { val name: String }`, and a file importing `/geo/types` declares `struct Seg : Copy { val a: Point }`, `struct Pin : Clone { val l: Label }` and `struct Bad : Copy { val l: Label }`
- **THEN** `Seg` and `Pin` typecheck successfully and the type checker emits `E4016` for `Bad.l`

#### Scenario: Generic fields of a marked declaration
- **WHEN** `struct Box<T> : Copy { val v: T }`, `struct Cell<T> : Clone { val v: T, val next: Heap<T>? }` and `struct Bad<T> : Copy { val b: Box<String> }` are declared
- **THEN** `Box` and `Cell` typecheck successfully, and the type checker emits `E4016` for `Bad.b`, because `Box<String>` is not `Copy`

#### Scenario: A clone hook waives the field check
- **WHEN** `struct Task : Clone { val name: String, val run: () -> Unit }` and `operator fun Task.clone(): Task = Task(name.clone(), { println(1) })` are declared, and `fun f(t: &Task): Task = t.clone()` is checked
- **THEN** the file typechecks successfully, although the field `run` is not `Clone`

### Requirement: Drop Hooks Are Declared With Their Type
A struct or enum MAY have one drop hook, `operator mut fun T.drop()`, declared in its own file without a visibility modifier, with no parameter, a `Unit` result, and no type parameters but the type's own, in order and unbounded. Any other `operator` function named `drop` MUST be rejected with `InvalidOperatorDeclaration` (`E4035`), naming the rule it breaks. A drop hook runs whenever a value of its type is dropped (`execution`).

#### Scenario: Drop hooks accepted
- **WHEN** a file declares `struct Session { val id: Int }`, `operator mut fun Session.drop() { println(id) }`, `enum Slot { Full(String), Empty }`, `operator mut fun Slot.drop() {}`, `struct Owned<T>(val v: T)` and `operator mut fun <T> Owned<T>.drop() {}`
- **THEN** the file typechecks successfully

#### Scenario: Drop hook shapes rejected
- **WHEN** a file declaring `struct Session { val id: Int }` declares, one at a time, `operator fun Session.drop() {}`, `operator consuming fun Session.drop() {}`, `operator mut fun Session.drop(now: Bool) {}`, `operator mut fun Session.drop(): Int = 0`, `public operator mut fun Session.drop(): Unit {}`, `operator mut fun String.drop() {}` and `operator fun drop() {}`
- **THEN** the type checker emits `E4035` for each, saying that a drop hook is `operator mut fun Session.drop()` declared without a visibility modifier in the file of a struct or enum

#### Scenario: A drop hook outside its type's file rejected
- **WHEN** `lib/net.prism` declares `public struct Session(val id: Int)`, and `app/main.prism` imports `/lib/net` and declares `operator mut fun Session.drop() {}`
- **THEN** the type checker emits `E4035` for the hook in `app/main.prism`, saying that a drop hook belongs to the file declaring `Session`

#### Scenario: Generic drop hook shapes rejected
- **WHEN** a file declaring `struct Pair<A, B>(val a: A, val b: B)` declares, one at a time, `operator mut fun <A> Pair<A, Int>.drop() {}`, `operator mut fun <B, A> Pair<B, A>.drop() {}` and `operator mut fun <A : Clone, B> Pair<A, B>.drop() {}`
- **THEN** the type checker emits `E4035` for each, saying that a drop hook of `Pair` is declared for every `Pair<A, B>`, with its type parameters in order and unbounded

### Requirement: A Type With a Drop Hook Is Not Copy
A struct or enum declared `: Copy` MUST NOT have a drop hook: its declaration MUST be rejected with `E4035`, saying that a `Copy` value is copied bitwise, so a hook would run once per copy.

#### Scenario: A Copy type with a drop hook rejected
- **WHEN** a file declares `struct Handle : Copy { val id: Int }` and `operator mut fun Handle.drop() {}`
- **THEN** the type checker emits `E4035` at the hook, naming the `: Copy` marker of `Handle`

### Requirement: A Clone Type With a Drop Hook Has a Clone Hook
A struct or enum declared `: Clone` that has a drop hook MUST also have a clone hook, so that cloning never duplicates what its drop releases. Otherwise its drop hook MUST be rejected with `E4035`, with help suggesting `operator fun T.clone(): T`.

#### Scenario: A Clone type with a drop hook alone rejected
- **WHEN** a file declares `struct Session : Clone { val id: Int }` and `operator mut fun Session.drop() {}`
- **THEN** the type checker emits `E4035` at the hook, with help suggesting `operator fun Session.clone(): Session`

#### Scenario: A Clone type with both hooks accepted
- **WHEN** a file declares `fun open(): Int = 1`, `struct Session : Clone { val id: Int }`, `operator mut fun Session.drop() {}` and `operator fun Session.clone(): Session = Session(open())`
- **THEN** the file typechecks successfully

### Requirement: Drop Hooks Are Never Called by Name
A call of `drop()` on a value whose type has a drop hook, through any `&`, `&mut`, `Heap<T>` or `?.`, the hook's own `this` included, MUST be rejected with `DropHookCalled` (`E4036`), with help saying that a value is dropped where its owner's scope ends and that moving it into a function or a block drops it earlier. An extension named `drop` on such a type, in any file, MUST be rejected with `E4010`.

#### Scenario: Calling a drop hook rejected
- **WHEN** a file declares `struct Session { val id: Int }` and `operator mut fun Session.drop() {}`, and `fun f(s: Session) { var t = s; t.drop() }` and `fun g(h: &mut Heap<Session>) { h.drop() }` are checked
- **THEN** the type checker emits `E4036` for each call

#### Scenario: An extension named drop on a type with a hook rejected
- **WHEN** `lib/net.prism` declares `public struct Session(val id: Int)` and `operator mut fun Session.drop() {}`, and `app/main.prism` imports `/lib/net` and declares `mut fun Session.drop() {}`
- **THEN** the type checker emits `E4010` for the extension, saying that the drop hook of `Session` always takes precedence and is never called by name

#### Scenario: Functions named drop stay ordinary
- **WHEN** a file declares `fun <T> drop(x: T) {}`, `struct Token { val id: Int }` and `mut fun Token.drop() {}`, and `fun f(t: Token) { var u = t; u.drop(); drop(u) }` is checked
- **THEN** the file typechecks successfully: `Token` has no drop hook, so `drop` is an ordinary extension, and the top-level `drop` an ordinary function

### Requirement: Values With Drop Hooks Are Not Taken Apart
A pattern or destructuring declaration that would move a part out of a value whose type has a drop hook MUST be rejected with `E4017`, saying that the type has a drop hook and cannot be taken apart, with help suggesting a borrow (`when (&s)`). Binding `Copy` parts, wildcards and borrowing patterns MUST stay accepted.

#### Scenario: Taking apart an enum with a drop hook rejected
- **WHEN** a file declares `enum Slot { Full(String), Empty }` and `operator mut fun Slot.drop() {}`, and `fun f(s: Slot): String = when (s) { Slot.Full(val t) -> t; Slot.Empty -> "" }` is checked
- **THEN** the type checker emits `E4017` for `val t`, saying that `Slot` has a drop hook and cannot be taken apart, with help suggesting `when (&s)`

#### Scenario: Destructuring a struct with a drop hook rejected
- **WHEN** a file declares `struct Named { val name: String, val id: Int }` and `operator mut fun Named.drop() {}`, and `fun f(n: Named): String { val (name) = n; return name }` and `consuming fun Named.take(): String { val (name) = this; return name }` are checked
- **THEN** the type checker emits `E4017` for both destructuring declarations

#### Scenario: Copy parts and borrows of a value with a drop hook
- **WHEN** with that `Named`, `fun f(n: Named): Int { val (id) = n; return id }` and `fun g(n: &Named): Int = when (n) { Named(name = val s, id = _) -> s.length }` are checked
- **THEN** the file typechecks successfully: `id` is copied and `s` borrows its field, so nothing is taken apart

#### Scenario: A field with a drop hook moves out with its holder taken apart
- **WHEN** a file declares `struct Session { val id: Int }`, `operator mut fun Session.drop() {}` and `struct Holder { val session: Session, val tag: Int }`, and `fun f(h: Holder): Session { val (session) = h; return session }` is checked
- **THEN** the file typechecks successfully: `Holder` has no drop hook, so it can be taken apart, and `session` keeps its hook

### Requirement: Clone Hooks Are Declared With Their Type
A struct or enum declared `: Clone` MAY have one clone hook, `operator fun T.clone(): T`, declared in its own file without a visibility modifier, with a shared receiver, no parameter, the result `T`, and no type parameters but the type's own, in order, each unbounded or, for a marker parameter, bounded by `Clone`. Any other `operator` function named `clone` MUST be rejected with `E4035`. The clone hook replaces the type's field-wise clone (`execution`).

#### Scenario: Clone hooks accepted
- **WHEN** a file declares `struct Ticket : Clone { val id: Int }`, `operator fun Ticket.clone(): Ticket = Ticket(id + 100)`, `struct Owned<T> : Clone { val v: T }` and `operator fun <T : Clone> Owned<T>.clone(): Owned<T> = Owned(v.clone())`
- **THEN** the file typechecks successfully

#### Scenario: Clone hook shapes rejected
- **WHEN** a file declaring `struct Ticket : Clone { val id: Int }` declares, one at a time, `operator mut fun Ticket.clone(): Ticket = Ticket(id)`, `operator fun Ticket.clone(): Int = id`, `operator fun Ticket.clone(deep: Bool): Ticket = Ticket(id)` and `public operator fun Ticket.clone(): Ticket = Ticket(id)`
- **THEN** the type checker emits `E4035` for each, saying that a clone hook is `operator fun Ticket.clone(): Ticket` declared without a visibility modifier

#### Scenario: A clone hook needs the Clone marker
- **WHEN** a file declares `struct Token { val id: Int }` and `operator fun Token.clone(): Token = Token(id)`, or `struct Point : Copy { val x: Int }` and `operator fun Point.clone(): Point = Point(x)`
- **THEN** the type checker emits `E4035` for each hook: with help suggesting `: Clone` on `Token`, and saying that a `Copy` value is copied bitwise for `Point`

### Requirement: Hooks Cost Constant Compile Time per Declaration and Use
Checking a hook declaration, a call that resolves to a drop hook, a pattern's subject and a marker declaration MUST each take constant time beyond what they take today, and planning hook instances MUST take time linear in the distinct types a program drops, clones and instantiates, so that files and programs using hooks check in time linear in their size.

#### Scenario: Many hooked types check in linear time
- **WHEN** `PRISM_ASSERT_TIMING=1 cargo test --release -p prism-cli --test compile_timing -- --ignored --nocapture` runs the `drop-hooks` and `generic-hook-instances` shapes at their three sizes
- **THEN** each shape's time grows at most 4.6 times for each fourfold size

### Requirement: Explicit Clone
Every `Clone` type MUST have a built-in `clone()` member taking no arguments, unless a field named `clone` takes precedence. It looks through `&` and `&mut` and returns an owned temporary of the receiver's type without those borrows (a receiver that is not a place is a temporary, see `references`). `x?.clone()` MUST work on nullables. On a type that is not `Clone`, `x.clone()` MUST call a visible extension named `clone`, or else report `NotCloneable` (`E4018`) naming the type.

#### Scenario: Cloning a field through a borrow
- **WHEN** `struct User { val name: String }` is declared and `fun f(u: &User): String = u.name.clone()` is checked
- **THEN** the file typechecks successfully

#### Scenario: Cloning with safe navigation and elvis
- **WHEN** `struct User { val nick: String? }` is declared and `fun f(u: &User): String = u.nick?.clone() ?: "anonymous"` is checked
- **THEN** the file typechecks successfully

#### Scenario: Cloning through a safe navigation on a call result
- **WHEN** `struct User { val name: String }` and `fun u(): User? = User("a".clone())` are declared and `fun main() { println(u()?.name?.clone() ?: "none") }` runs with `--check-allocations`
- **THEN** it prints `a`, reports no live allocation and exits with status 0: the receiver of `clone()` is a `?.` chain of fields over the call's temporary, read in place as `u?.name?.clone()` is on a place

#### Scenario: Cloning a Heap
- **WHEN** `struct User : Clone { val name: String }` is declared and `fun f(h: &Heap<User>): Heap<User> = h.clone()` is checked
- **THEN** the file typechecks successfully

#### Scenario: Cloning a type without the marker rejected
- **WHEN** `struct Token { val id: Int }` is declared and `fun f(t: &Token): Token = t.clone()` is checked
- **THEN** the type checker emits `E4018` naming `Token`, with help suggesting `: Clone` on its declaration

#### Scenario: Cloning a function value rejected
- **WHEN** `fun f(g: () -> Unit) { val h = g.clone() }` is checked
- **THEN** the type checker emits `E4018`

#### Scenario: Clone takes no arguments
- **WHEN** `fun f(s: &String): String = s.clone(1)` is checked
- **THEN** the type checker emits `E4004`

#### Scenario: A field named clone wins over the built-in
- **WHEN** `struct S { val clone: () -> Int }` is declared and `fun f(s: &S): Int = s.clone()` is checked
- **THEN** the file typechecks successfully: the call invokes the field, because a member of the receiver's type takes precedence over the built-in `clone()`

#### Scenario: An extension named clone on a type that is not Clone
- **WHEN** `struct Token { val id: Int }` and `fun Token.clone(): Token = Token(id)` are declared and `fun f(t: &Token): Token = t.clone()` is checked
- **THEN** the file typechecks successfully: the call invokes the extension instead of reporting `E4018`

### Requirement: Consuming Positions
A value MUST be consumed when it initializes a local, a parameter default or a top-level `val`; is assigned, also through `*`; is passed to a by-value parameter, struct field or enum payload; is the receiver of a `consuming fun` call; or is returned (`return`, an expression body, a block or closure tail). Branches, block tails, parentheses and `?:` operands of a consuming position are consuming, as is a borrowed operand or receiver that is not a place (`references`). Other uses read in place.

#### Scenario: Branch results in a consuming position
- **WHEN** `struct User { val name: String }` is declared and `fun f(u: User, c: Bool): String { val n = if (c) u.name else "x"; return n }` is checked
- **THEN** the type checker emits `E4017` for `u.name`

#### Scenario: Elvis operands in a consuming position
- **WHEN** `struct User { val nick: String? }` is declared and `fun f(u: User): String = u.nick ?: "anonymous"` is checked
- **THEN** the type checker emits `E4017` for `u.nick`, with help suggesting `u.nick?.clone()`

#### Scenario: Reads in place are not moves
- **WHEN** `struct User { val name: String }` and `fun String.shout(): String` are declared and a body of `fun f(u: User): Bool` uses `u.name` as an operand (`u.name == "a"`, `u.name + "!"`), a `when` subject, the operand of `&` (`val r = &u.name`), the receiver of `clone()`, the receiver of a plain or `mut fun` extension call (`u.name.shout()`) or a discarded expression statement
- **THEN** the body typechecks successfully

#### Scenario: Borrowing a branch or elvis result
- **WHEN** `struct User { val name: String, val nick: String? }` is declared and a body of `fun f(c: Bool, u: User, v: User)` runs `val r = &(if (c) u.name else v.name)` and `val s = &(u.nick ?: "x")`
- **THEN** the type checker emits `E4017` for `u.name`, `v.name` and `u.nick`, because each borrow's operand is a temporary made by moving them

#### Scenario: Branch and elvis operands are consumed
- **WHEN** `struct User { val name: String, val nick: String? }` is declared and a body of `fun f(c: Bool, u: User)` uses `(if (c) u.name else "x") == "a"` or `"a" + (u.nick ?: "x")` as an operand, `(u.nick ?: "x").length`, `when (u.nick ?: "x") { ... }` or `s += (if (c) u.name else "x")`
- **THEN** the type checker emits `E4017` for `u.name` and `u.nick`, because each operand is a temporary made by moving them, while the same expressions over owned locals run

#### Scenario: A field of a branch result is read from a temporary
- **WHEN** `struct User { val name: String }` is declared and `fun main() { val c = 1 > 0; val a = User("a".clone()); val b = User("b".clone()); println((if (c) a else b).name.clone()); val o: User? = null; println((o ?: User("x".clone())).name.length) }` runs with `--check-allocations`
- **THEN** it prints `a` and then `1`, reports no live allocation and exits with status 0: the branch and the `?:` are temporaries made by moving their operands, and the field is read from them

#### Scenario: Borrowing a safe navigation
- **WHEN** `struct User { val name: String, val id: Int }` is declared and a body of `fun f(u: User?)` runs `val r = &u?.name` and `val i = &u?.id`
- **THEN** the type checker emits `E4017` for `u?.name`, with help suggesting `u?.name?.clone()`, and accepts `&u?.id`, whose temporary is a copy

### Requirement: Moves Take Whole Values Only
A non-`Copy` value in a consuming position MUST be a whole owned local or by-value parameter, or a temporary (a call, constructor, literal or variant). Taking it from a field (also through a borrow, `Heap<T>` or a temporary), a safe navigation or a top-level `val` MUST be rejected with `CannotMoveOut` (`E4017`), naming the source. Its help MUST suggest a borrow, `.clone()` for a `Clone` type, and destructuring a whole owned local without a drop hook. The error type is never reported.

#### Scenario: Moving a non-Copy field rejected
- **WHEN** `struct User { val id: Int, val name: String }` is declared and a body of `fun f(u: User)` declares `val n = u.name`
- **THEN** the type checker emits `E4017` stating that `name` cannot be moved out of `u`, with help suggesting `&u.name`, `u.name.clone()` or `val (name) = u`, while `val i = u.id` in the same body is accepted

#### Scenario: Help for a field that cannot be cloned
- **WHEN** `struct Token { val id: Int }` and `struct Session { val token: Token }` are declared and `fun f(s: Session): Token = s.token` is checked
- **THEN** the type checker emits `E4017`, with help suggesting `&s.token` and no `.clone()`

#### Scenario: Field moves at every consuming site
- **WHEN** with `fun take(s: String)` and `struct Tag { val s: String }` declared, `u.name` for `u: User` is passed to `take`, returned from a function returning `String`, passed to the constructor `Tag(u.name)`, or assigned to a `var` local
- **THEN** the type checker emits `E4017` at each site, and `u.name.clone()` is accepted at each site

#### Scenario: Moving a field through a borrow or Heap
- **WHEN** `fun f(u: &User): String = u.name`, `fun g(u: &mut User): String = u.name` or `fun h(u: Heap<User>): String = u.name` is checked
- **THEN** the type checker emits `E4017` for each

#### Scenario: Moving a field out of a temporary
- **WHEN** `fun make(): User` is declared and `fun f(): String = make().name` is checked
- **THEN** the type checker emits `E4017`

#### Scenario: Moving through a safe navigation
- **WHEN** `fun f(u: User?): String? = u?.name` is checked
- **THEN** the type checker emits `E4017`, while `fun g(u: User?): Int? = u?.id` and `fun h(u: User?): String? = u?.name?.clone()` typecheck successfully

#### Scenario: Moving out of a top-level val
- **WHEN** a file declares `val GREETING = "hi"` and `val LIMIT = 10` at top level, and `fun f(): String = GREETING` and `fun g(): Int = LIMIT`
- **THEN** the type checker emits `E4017` for `GREETING`, with help suggesting `&GREETING` or `GREETING.clone()`, and accepts `g`

#### Scenario: Whole values and temporaries accepted
- **WHEN** `fun take(u: User)` is declared and a body of `fun f(u: User)` runs `val v = u`, `take(v)`, `take(User(1, "a"))`, `take(make())` and `val h = helper` for a top-level `fun helper(): Int`
- **THEN** the body typechecks successfully; whether `u` or `v` is used after it moved is checked by the borrow checker, not by this rule

#### Scenario: Field of a type from an unimported module
- **WHEN** `shop/models` exports `public struct Money : Copy { val cents: Int }` and `public struct Note : Clone { val text: String }`, `shop/api` exports `public struct Order { val price: Money, val note: Note }`, and a file that imports only `/shop/api` declares `fun f(o: Order) { val p = o.price; val c = o.note.clone(); val n = o.note }`
- **THEN** the type checker accepts `o.price` and `o.note.clone()` and emits `E4017` for `val n = o.note`, without reporting `E4014`

### Requirement: A Default Value Does Not Move Earlier Parameters
Inside a parameter's default value, an earlier parameter or `this` MUST NOT be moved, because the default only borrows them. Such a move MUST be rejected with `CannotMoveOut` (`E4017`) naming the parameter, with help suggesting `.clone()` for a `Clone` type.

#### Scenario: Moving an earlier parameter in a default value
- **WHEN** `struct User : Clone { val name: String }` is declared and `fun f(a: String, b: String = a): Int = 1`, `fun User.g(u: User = this): Int = 1`, `fun h(a: String, b: String = a.clone()): Int = 1` and `fun k(a: Int, b: Int = a): Int = b` are checked
- **THEN** the type checker emits `E4017` for `a` in `f`, naming the parameter `a` and suggesting `a.clone()`, and for `this` in `g`, and accepts `h` and `k`

### Requirement: A Closure Does Not Move Its Captures
Inside a closure, a non-`Copy` variable that the closure captures MUST NOT be moved, since the closure may be called more than once, whether it borrows or owns its captures (see `references`). Such a move MUST be rejected by the type checker with `CannotMoveOut` (`E4017`), naming "captured variable `s`", noting that a closure never gives away what it captures, and suggesting `.clone()` for a `Clone` type. A `Copy` capture MUST be copied, and a variable declared inside the closure MAY be moved.

#### Scenario: Moving a captured variable inside a closure
- **WHEN** `fun take(s: String) {}`, `fun run(f: () -> Int): Int = f()` and `struct Token { val id: Int }` are declared, and `fun f(s: String): Int = run { take(s); 1 }`, `fun g(t: Token): Int = run { val u = t; 1 }`, `fun h(s: String): Int = run { take(s.clone()); 1 }`, `fun k(n: Int): Int = run { val m = n; m }` and `fun l(): Int = run { val s = "a"; take(s); 1 }` are checked
- **THEN** the type checker emits `E4017` for `s` in `f`, naming the captured variable `s` and suggesting `s.clone()`, and for `t` in `g`, without a `.clone()` suggestion, and accepts `h`, `k` and `l`

#### Scenario: A closure in a default value moving an earlier parameter
- **WHEN** `fun take(s: String) {}` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(a: String, b: Int = run { take(a); 1 }): Int = b` is checked
- **THEN** the type checker emits `E4017` for `a`, naming the captured variable `a`

#### Scenario: Moving a captured variable after the closure ran
- **WHEN** `fun take(s: String) {}`, `fun greet(s: &String): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(s: String) { run { greet(s) }; take(s) }` is checked
- **THEN** the file passes `prism check`, because the closure's borrow of `s` ends when `run` returns

#### Scenario: An owning closure does not move its capture
- **WHEN** `fun take(s: String) {}` and `fun store(f: escaping () -> Int): Int = 1` are declared and `fun f(s: String): Int = store { take(s); 1 }` is checked
- **THEN** the type checker emits `E4017` for `s`, naming the captured variable `s` and noting that a closure never gives away what it captures

### Requirement: No Mutable Top-Level State
Top-level declarations MUST be immutable: a top-level `var` MUST be rejected by the parser with `E2001`, whatever its visibility, with a message saying that mutable state belongs in locals and parameters (and, in UI code, in state handles). Top-level `val` declarations and local `var` declarations MUST be unaffected.

#### Scenario: Top-level var rejected
- **WHEN** a file declares `var counter = 0`, `public var counter: Int = 0` or `package var counter: Int = 0` at top level
- **THEN** the parser rejects the declaration with `E2001`, pointing at `var`

#### Scenario: Top-level val and local var accepted
- **WHEN** a file declares `val LIMIT = 10` at top level and `fun f(): Int { var x = LIMIT; x = x + 1; return x }`
- **THEN** the file typechecks successfully

### Requirement: A Top-Level Value's Var Fields Are Writable
The `var` fields of a top-level value MUST be writable through any path, as any value's are (references, "Var Fields Are Writable Through Any Path"): the binding is immutable, not the fields its type declares `var`.

#### Scenario: A var field of a top-level value
- **WHEN** `struct Settings { var volume: Int }`, `val Global: Settings = Settings(1)` and `fun main() { Global.volume = 7; println(Global.volume) }` run with `--check-allocations`
- **THEN** stdout is `7`, and the exit status is 0

### Requirement: Moving Out of a Borrow Is Rejected
Where a value of type `T` is expected and an expression of type `&T` or `&mut T` is given for a non-`Copy` `T`, the type checker MUST reject it with `CannotMoveOut` (`E4017`), naming the source "borrow `u`", where `u` is the expression. Its help MUST suggest `u.clone()` when `T` is `Clone`, and otherwise suggest taking a `&T`. A `Copy` value is copied out instead (see the `references` spec).

#### Scenario: Move out of a borrow rejected
- **WHEN** `struct User : Clone { val name: String }` and `fun take(u: User)` are declared and `fun f(u: &User) { take(u) }` is checked
- **THEN** the type checker rejects the argument as a move out of a borrow: `E4017` with the source "borrow `u`", with help suggesting `u.clone()`

#### Scenario: Help for a borrow that cannot be cloned
- **WHEN** `struct Token { val id: Int }` is declared and `fun f(t: &Token): Token = t` is checked
- **THEN** the type checker emits `E4017` with the source "borrow `t`", with help suggesting a `&Token` and no `.clone()`

#### Scenario: Moves out of a borrow at every consuming site
- **WHEN** `struct Tag { val s: String }` and `fun get(s: &String): &String` are declared and a body of `fun f(r: &String, m: &mut String)` runs `val a: String = r`, `var b = "x"`, `b = m`, `val t = Tag(r)` and `val c: String = get(r)`
- **THEN** the type checker emits `E4017` at each of the four sites that take a borrow, naming the borrow `r`, `m`, `r` and `get(r)`, with help suggesting `.clone()`

### Requirement: Consuming Receivers Follow the Move Rules
The receiver of a `consuming fun` call MUST be checked as a consuming position. A whole local, parameter or temporary MUST be moved into the call, and when it is reached through `Heap<T>` layers only, each box MUST be unboxed: its contents moved out and the box freed. A field, a top-level `val`, an index or a safe navigation of a field MUST be rejected with `E4017`, as for any move. Through a reference, a `Copy` receiver MUST be copied out and any other MUST be rejected with `E4017`.

#### Scenario: Consuming method moves the receiver
- **WHEN** `struct User { val name: String }`, `struct Account { val owner: User }`, `consuming fun User.toAccount(): Account = Account(this)` and `fun make(): User` are declared and a body of `fun f(u: User)` runs `val a = u.toAccount()` and `val b = make().toAccount()`
- **THEN** the body typechecks successfully; a later use of `u` is a use after move, which the borrow checker reports, not the type checker

#### Scenario: Consuming a field receiver rejected
- **WHEN** `struct User : Clone { val name: String }`, `struct Order { val user: User }` and `consuming fun User.toAccount(): Account` are declared and `fun f(o: Order): Account = o.user.toAccount()` is checked
- **THEN** the type checker emits `E4017` for the field `user` of `o`, with help suggesting `o.user.clone()`

#### Scenario: Consuming through a borrow
- **WHEN** `consuming fun User.toAccount(): Account`, `struct Point : Copy { val x: Int }` and `consuming fun Point.moved(): Point` are declared, and `fun f(r: &User): Account = r.toAccount()`, `fun g(h: &Heap<User>): Account = h.toAccount()` and `fun k(p: &Point): Point = p.moved()` are checked
- **THEN** the type checker emits `E4017` for `f`, naming the borrow `r`, and for `g`, naming the borrow `h`, and accepts `k`, copying the `Point` out

#### Scenario: Consuming through a box
- **WHEN** `consuming fun User.toAccount(): Account`, `struct Team { val lead: Heap<User> }` are declared, and `fun f(h: Heap<User>): Account = h.toAccount()`, `fun g(hh: Heap<Heap<User>>): Account = hh.toAccount()` and `fun k(t: Team): Account = t.lead.toAccount()` are checked
- **THEN** the type checker accepts `f` and `g`, each unboxing its receiver, and emits `E4017` for `k`, because `t.lead` is a field

#### Scenario: Consuming a top-level val receiver rejected
- **WHEN** a file declares `val GUEST = User("guest")` and `consuming fun User.toAccount(): Account`, and `fun f(): Account = GUEST.toAccount()`
- **THEN** the type checker emits `E4017` for the top-level value `GUEST`

#### Scenario: Consuming safe call
- **WHEN** `consuming fun User.toAccount(): Account` and `struct Team { val lead: User? }` are declared, and `fun f(u: User?): Account? = u?.toAccount()` and `fun g(t: Team): Account? = t.lead?.toAccount()` are checked
- **THEN** the type checker accepts `f`, which moves `u`, and emits `E4017` for `g`, because `t.lead` is a field

### Requirement: Use After Move Is Rejected
A non-`Copy` value moved out of a local or parameter (by any consuming position) MUST NOT be used on a path on which it was moved, until it is assigned again. Reading, copying, moving, borrowing, calling or capturing it, or assigning one of its fields, MUST be rejected by the borrow checker with `UseAfterMove` (`E5001`). A value of a `Copy` type MUST be copied, never moved.

#### Scenario: Value move on assignment
- **WHEN** `fun take(s: String) {}` and `struct Tag { val s: String }` are declared, and a body of `fun f(a: String)` moves `a` by `val b = a`, by `take(a)` or by `val t = Tag(a)`, and then runs `take(a)`
- **THEN** the borrow checker emits `E5001` at `a` in the last `take(a)`

#### Scenario: Every use after a move is rejected
- **WHEN** `fun take(s: String) {}`, `fun greet(s: &String): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared, and after `take(s)` a body of `fun f(s: String)` compares `s == "a"`, passes `greet(s)` (an implicit borrow), declares `val r = &s`, calls `s.clone()`, discards `s` as a statement, or runs `run { greet(s) }`, whose closure captures `s`
- **THEN** the borrow checker emits `E5001` at each of these uses of `s`

#### Scenario: Copy values are copied, not moved
- **WHEN** `struct Point : Copy { val x: Int }`, `fun g(p: Point) {}` and `fun h(n: Int) {}` are declared and `fun f(p: Point, n: Int) { g(p); g(p); val m = n; h(n); h(m) }` is checked
- **THEN** the file passes `prism check`

#### Scenario: Use after a consuming method call
- **WHEN** `struct User { val name: String }`, `struct Account { val owner: User }`, `consuming fun User.toAccount(): Account = Account(this)` and `fun greet(n: &String): Int = 1` are declared, and `fun f(u: User): Int { val a = u.toAccount(); return greet(u.name) }` or `fun g(u: User?) { val a = u?.toAccount(); val b = u?.toAccount() }` is checked
- **THEN** the borrow checker emits `E5001` at `u` in `u.name`, and at `u` in the second `u?.toAccount()`, which uses a possibly moved value

#### Scenario: A consuming receiver is moved before the arguments
- **WHEN** `struct Stack { var count: Int }`, `consuming fun Stack.into(n: Int): Int = n`, `fun bump(s: &mut Stack): Int = 1`, `mut fun Stack.push(n: Int) {}` and `fun Stack.size(): Int = count` are declared, and a body runs `var s = Stack(0); val k = s.into(bump(&mut s))`, or `var v = Stack(0); v.push(v.size())`
- **THEN** the borrow checker emits `E5001` at `&mut s`, because `s` moved into the receiver before `bump` was called, and accepts `v.push(v.size())`, whose receiver is borrowed after the arguments

#### Scenario: Conditional move
- **WHEN** `fun take(s: String) {}`, `fun check(s: String): Bool = true` and `fun g() {}` are declared, and a body of `fun f(c: Bool, n: Int, s: String)` moves `s` on one path only, by `if (c) take(s)`, by `when (n) { 1 -> take(s); else -> g() }` or by `val ok = c && check(s)`, and then runs `take(s)`
- **THEN** the borrow checker emits `E5001` at the last `take(s)`, saying that `s` is possibly moved

#### Scenario: Moves on separate paths are accepted
- **WHEN** `fun take(s: String) {}` is declared and a body of `fun f(c: Bool, s: String)` runs `if (c) take(s) else take(s)`, or `if (c) { take(s); return }` followed by `take(s)`
- **THEN** the file passes `prism check`, because no path moves `s` twice

#### Scenario: Loop move
- **WHEN** `fun take(s: String) {}` is declared and a body of `fun f(c: Bool, s: String)` runs `while (c) take(s)`, `for (i in 0..3) take(s)` or `do { take(s) } while (c)`
- **THEN** the borrow checker emits `E5001` at `s` in `take(s)`, whose related location is the same `take(s)` labelled as a move in a previous iteration of the loop

#### Scenario: A move followed by break is not repeated
- **WHEN** `fun take(s: String) {}` is declared and `fun f(c: Bool, s: String) { while (c) { take(s); break } }` is checked
- **THEN** the file passes `prism check`, because no iteration follows the move

#### Scenario: Plain enum is move-only without the marker
- **WHEN** `enum Color { Red, Green }` and `fun paint(c: Color) {}` are declared and `fun f(c: Color) { paint(c); paint(c) }` is checked, or the same with `enum Color : Copy { Red, Green }`
- **THEN** the borrow checker emits `E5001` at the second `c`, with help suggesting `: Copy` on the declaration of `Color` and no `.clone()`, and with the marker the file passes `prism check`

#### Scenario: Use of a String after it moved
- **WHEN** `fun take(s: String) {}` is declared and `fun f(a: String) { val b = a; take(a) }` and `fun g() { take("x"); take("x") }` are checked
- **THEN** the borrow checker emits `E5001` for `f`, with help suggesting `a.clone()` and no `: Copy`, and accepts `g`, because each string literal evaluates to a fresh owned `String`

### Requirement: Assignment Reinitializes a Moved Variable
Assigning a whole new value to a moved `var` MUST make it usable again from that assignment on, on the paths that pass through the assignment. Assigning one of its fields MUST NOT reinitialize it, and is a use after move.

#### Scenario: Reinitialization by assignment
- **WHEN** `fun take(s: String) {}` is declared and `fun f(a: String, b: String) { var s = a; take(s); s = b; take(s) }` is checked
- **THEN** the file passes `prism check`

#### Scenario: Reinitialization before the next iteration
- **WHEN** `fun take(s: String) {}` is declared and a body of `fun f(c: Bool, d: Bool)` runs `var s = "a"; while (c) { take(s); s = "b" }`, or `var t = "a"; while (c) { take(t); if (d) t = "b" }`
- **THEN** the borrow checker accepts the first loop and emits `E5001` at `t` in `take(t)`, which a previous iteration may have moved without reassigning it

#### Scenario: Assigning a field of a moved value
- **WHEN** `struct User { var name: String }` and `fun take(u: User) {}` are declared and a body runs `var u = User("a"); take(u); u.name = "b"`, or `var v = User("a"); take(v); v = User("b"); take(v)`
- **THEN** the borrow checker emits `E5001` at `u.name`, and accepts the assignment of the whole `v`

### Requirement: Use-After-Move Diagnostics Show the Moves
An `E5001` diagnostic MUST point at the use and name the value, and MUST list as related locations the moves that reach the use, each labelled "value moved here", with ", in previous iteration of loop" when only a loop's back edge leads from the move to the use. It MUST note the value's type, and help MUST suggest `.clone()` for a `Clone` type and `: Copy` for a struct or enum that could be `Copy`.

#### Scenario: Use after move points at the move
- **WHEN** `fun take(s: String) {}` is declared and `prism check` runs on `fun f(s: String) { take(s); take(s) }`
- **THEN** it reports `error[E5001]: use of moved value 's'` at the second `s`, labelled "value used here after move", with a related location at the first `s` labelled "value moved here", a note that `'s'` has type `'String'`, which is not `'Copy'`, and help suggesting `s.clone()`

#### Scenario: Possibly moved value
- **WHEN** `fun take(s: String) {}` is declared and `prism check` runs on `fun f(c: Bool, s: String) { if (c) take(s); take(s) }`
- **THEN** it reports `error[E5001]: use of possibly moved value 's'` at the second `s`, with a related location at the first `s`

#### Scenario: Labels point at the operands
- **WHEN** `struct Pair { val a: String, val b: String }`, `struct User { var name: String }` and `fun take(u: User) {}` are declared, and `fun f(s: String): Pair = Pair(s, s)`, `fun g(s: String): Bool { val t = s; return s == "a" }` or `fun h() { var u = User("a"); take(u); u.name = "b" }` is checked
- **THEN** the borrow checker emits `E5001` labelled at the operand that uses the value (the second `s`, the compared `s`, `u.name`), with its related location at the operand that moved it (the first `s`, the `s` of `val t = s`, the `u` passed to `take`), not at the whole construction, comparison or assignment

#### Scenario: Copy suggestion for a type whose members are all Copy
- **WHEN** `struct Point { val x: Int, val y: Int }`, `struct Name { val text: String }`, `fun g(p: Point) {}` and `fun h(n: Name) {}` are declared and `fun f(p: Point, n: Name) { g(p); g(p); h(n); h(n) }` is checked
- **THEN** the borrow checker emits `E5001` twice: for `p` with help suggesting `: Copy` on `Point`, and for `n` with neither a `: Copy` nor a `.clone()` suggestion

### Requirement: Reading an Uninitialized Value Is Rejected
A local MUST NOT be read on a path on which it has not been assigned. Such a read MUST be rejected by the borrow checker with `UseOfUninitialized` (`E5002`), with a related location at the jump that skips the local's declaration. Today the only such path is a `continue` in a `do`/`while` body whose condition reads a body local declared after the `continue`.

#### Scenario: Continue skips a declaration that the condition reads
- **WHEN** `fun next(): Int = 0` is declared and `fun f(c: Bool) { do { val s = "a"; if (c) continue; val x = next() } while (x > 0) }` is checked
- **THEN** the borrow checker emits `E5002` at `x` in the condition, saying that `x` is possibly uninitialized, with a related location at the `continue` labelled as skipping the declaration of `x`

#### Scenario: Condition reading only locals declared before the continue
- **WHEN** `fun next(): Int = 0` is declared and `fun f(c: Bool) { do { val x = next(); if (c) continue; val y = "b" } while (x > 0) }` is checked
- **THEN** the file passes `prism check`

### Requirement: Markers of Generic Types Are Conditional
A marker's parameters MUST be the type parameters that occur in a field or payload type of its declaration. An instantiation MUST be `Copy` when the marker is `Copy` and every marker parameter's argument is `Copy`, and `Clone` when the marker is `Copy` or `Clone` and every marker parameter's argument is `Clone`. The declaration check MUST treat each marker parameter as satisfying the marker.

#### Scenario: A Copy generic struct
- **WHEN** `struct Pair<A, B> : Copy { val a: A, val b: B }`, `struct User : Clone { val name: String }` and `struct Raw { val n: Int }` are declared, and `fun f(p: &Pair<Int, Int>): Pair<Int, Int> = p`, `fun g(p: &Pair<User, Int>): Pair<User, Int> = p.clone()`, `fun h(p: &Pair<String, Int>): Pair<String, Int> = p` and `fun k(p: &Pair<Raw, Int>): Pair<Raw, Int> = p.clone()` are checked
- **THEN** `f` and `g` typecheck successfully, the type checker emits `E4017` for `h`, because `Pair<String, Int>` is `Clone` but not `Copy`, and `E4018` for `k`

#### Scenario: A type parameter that no field uses does not condition the marker
- **WHEN** `struct Handle<T> : Copy { val id: Int }` is declared and `fun f(h: &Handle<String>): Handle<String> = h` is checked
- **THEN** the file typechecks successfully, because `Handle<String>` is `Copy`

#### Scenario: A marker parameter inside a non-Copy built-in
- **WHEN** `struct W<T> : Copy { val h: Heap<T> }` and `struct C<T> : Clone { val h: Heap<T>, val n: T? }` are declared
- **THEN** the type checker emits `E4016` for `W.h` and accepts `C`

### Requirement: Taking a Value Apart Moves It Whole
A pattern or destructuring declaration that binds a non-`Copy` part by value MUST move its whole subject. That subject MUST be a whole owned local, a by-value parameter, the `this` of a `consuming fun`, or a call, constructor or literal temporary. A field, a borrow's referent, a top-level `val`, a captured or default-borrowed binding, or a branch, block or `?:` expression MUST be `E4017`, with help suggesting a borrow (`&`).

#### Scenario: Taking a field apart rejected
- **WHEN** `enum Msg { Text(String), Empty }` and `struct Inbox { val last: Msg }` are declared and `fun f(i: Inbox): String = when (i.last) { Msg.Text(val s) -> s; Msg.Empty -> "" }` is checked
- **THEN** the type checker emits `E4017` stating that field `last` of `i` cannot be taken apart, with help suggesting `when (&i.last)`

#### Scenario: Taking a top-level value apart rejected
- **WHEN** with that `Msg`, a file declares `val WELCOME = Msg.Text("hi")` and `fun f(): String = when (WELCOME) { Msg.Text(val s) -> s; Msg.Empty -> "" }`
- **THEN** the type checker emits `E4017` for the top-level value `WELCOME`

#### Scenario: Taking a branch result apart rejected
- **WHEN** with that `Msg`, `fun f(c: Bool, a: Msg, b: Msg): String = when (if (c) a else b) { Msg.Text(val s) -> s; Msg.Empty -> "" }` is checked
- **THEN** the type checker emits `E4017`, with help suggesting binding the value to a `val` first

#### Scenario: Taking apart through a safe navigation rejected
- **WHEN** `struct User { val name: String, val id: Int }` and `struct Box { val u: User? }` are declared and `fun f(b: Box?): Int = when (b?.u) { null -> 0; User(name = val s) -> 1 }` is checked
- **THEN** the type checker emits `E4017` for field `u` of `b`, with help suggesting a match on `&b` with a `null` branch, since `&b?.u` would move the field

#### Scenario: Owned locals and temporaries are taken apart
- **WHEN** with that `Msg`, `fun make(): Msg` is declared and `fun f(m: Msg): String = when (m) { Msg.Text(val s) -> s; Msg.Empty -> "" }` and `fun g(): String = when (make()) { Msg.Text(val s) -> s; Msg.Empty -> "" }` are checked
- **THEN** both typecheck successfully

#### Scenario: Copy parts and wildcards do not take a value apart
- **WHEN** `enum Pair { Of(String, Int) }` and `struct Inbox { val last: Pair }` are declared and `fun f(i: Inbox): Int = when (i.last) { Pair.Of(_, val n) -> n }` is checked
- **THEN** the file typechecks, since `n` is copied and the field is only read

### Requirement: Use After Taking Apart Is Rejected
A value that a branch or destructuring declaration took apart MUST be moved on that path, so a later use of it MUST be `E5001`, whose "value moved here" label points at the binding that moved a part. When the value was a `when` subject, the help MUST suggest matching on its borrow (`when (&m)`).

#### Scenario: Using a subject after a branch took it apart
- **WHEN** `enum Msg { Text(String), Empty }` and `fun show(m: &Msg) {}` are declared and `fun f(m: Msg) { when (m) { Msg.Text(val s) -> println(s); Msg.Empty -> {} }; show(m) }` is checked
- **THEN** the borrow checker emits `E5001` at `m` in `show(m)`, labelling `val s` as where the value moved, with help suggesting `when (&m)`

#### Scenario: A branch that does not take the subject apart leaves it usable
- **WHEN** with that `Msg` and `show`, `fun f(m: Msg) { when (m) { Msg.Text(_) -> println(1); Msg.Empty -> {} }; show(m) }` is checked
- **THEN** the file passes the borrow checker

#### Scenario: Using a destructured value
- **WHEN** `struct User { val name: String, val id: Int }` and `fun show(u: &User) {}` are declared and `fun f(u: User) { val (name) = u; show(u) }` is checked
- **THEN** the borrow checker emits `E5001` at `u` in `show(u)`, labelling the entry `name` as where the value moved

### Requirement: Unboxing Moves the Contents Out
A `Heap<T>`, after its references are peeled, MUST have a built-in member function `unbox()` of type `T`, taking no arguments (`E4004` otherwise), whose receiver is consuming: it MUST move the contents out of the box and free the box. Its receiver MUST follow the move rules of consuming receivers. `h?.unbox()` on an owned `Heap<T>?` MUST have type `T?`.

#### Scenario: Unboxing a whole value
- **WHEN** `struct User { val name: String }` is declared and `fun f(h: Heap<User>): User = h.unbox()`, `fun g(): Int = Heap(1).unbox()` and `fun k(hh: Heap<Heap<Int>>): Heap<Int> = hh.unbox()` are checked
- **THEN** all three typecheck; a later use of `h` in `f` would be a use after move, which the borrow checker reports

#### Scenario: Unboxing a field or through a borrow rejected
- **WHEN** `struct Node : Clone { val value: Int, val next: Heap<Node>? }` and `struct Holder { val h: Heap<Int> }` are declared, and `fun f(o: Holder): Int = o.h.unbox()` and `fun g(r: &Heap<Node>): Node = r.unbox()` are checked
- **THEN** the type checker emits `E4017` for the field `h` of `o`, and for `g`, naming the borrow `r`, with help suggesting `r.clone().unbox()`

#### Scenario: Unboxing an optional box
- **WHEN** `struct Node { val value: Int, val next: Heap<Node>? }` is declared and `fun f(n: Heap<Node>?): Node? = n?.unbox()` is checked
- **THEN** the file typechecks successfully

#### Scenario: unbox takes no arguments
- **WHEN** `fun f(h: Heap<Int>): Int = h.unbox(1)` is checked
- **THEN** the type checker emits `E4004`, saying that `unbox()` takes no arguments

### Requirement: Moving Out of a Box Is Rejected
Where a value of type `T` is expected and an expression of type `Heap<T>`, behind any boxes and references, is given for a non-`Copy` `T`, the type checker MUST reject it with `CannotMoveOut` (`E4017`), naming the source "the contents of `Heap` `h`", with help suggesting `h.unbox()`. A `Copy` value is copied out instead (see the `references` spec).

#### Scenario: Taking a box's contents where a value is expected
- **WHEN** `struct User { val name: String }` and `fun take(u: User) {}` are declared, and `fun f(h: Heap<User>) { take(h) }`, `fun g(h: Heap<User>): User = h` and `fun k(h: Heap<User>) { val u: User = h }` are checked
- **THEN** the type checker emits `E4017` at each, naming the contents of `Heap` `h`, with help suggesting `h.unbox()`

### Requirement: Capturing by Value Moves the Binding
A closure that owns a capture (see `references`) MUST copy a `Copy` binding and move any other binding into itself where the closure is built. A later use of a moved binding MUST be rejected with `UseAfterMove` (`E5001`), labelling the closure as where the value moved and the reason the closure owns it. A copied binding MUST stay usable.

#### Scenario: Using a binding a closure took
- **WHEN** `struct Button { val onClick: () -> Int }`, `fun take(s: String) {}` and `fun greet(s: &String): Int = 1` are declared and `fun f(s: String): Button { val b = Button({ greet(s) }); take(s); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `s` in `take(s)`, with a related location at the closure labelled "value moved into closure here" and one at the closure's use as a field labelled "the closure owns its captures because it is stored in a field here", and help suggesting `val m = s.clone()` before the closure, capturing `m` instead

#### Scenario: A copied capture stays usable
- **WHEN** `struct Button { val onClick: () -> Int }` is declared and `fun f(n: Int): Button { val b = Button({ n + 1 }); val m = n * 2; return b }` is checked
- **THEN** the file passes `prism check`

#### Scenario: Passing an owned function value moves it
- **WHEN** `fun store(f: escaping () -> Int): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared, and `fun f(h: escaping () -> Int): Int { store(h); return h() }`, `fun g(h: escaping () -> Int): Int { run(h); return run(h) }` and `fun k(h: escaping () -> Int): Int { val a = run { h() }; return a + run { h() } }` are checked
- **THEN** the borrow checker emits `E5001` at `h` in `h()` of `f` and at the second `h` of `g`, and accepts `k`, whose closures borrow `h`

### Requirement: Captures by Value Are Values the Closure Can Take
A closure that owns a capture MUST capture only a `val`, and, for a non-`Copy` binding, only one its builder owns. Capturing by value a `var`, or a non-`Copy` capture of an enclosing closure or earlier parameter read in a default value, MUST be rejected by the type checker with `CannotCaptureByValue` (`E4028`), labelling the capture and why the closure owns it, with help suggesting a fix that applies (a `val` copy or clone of the path the closure reads, or, for a written `var`, not escaping).

#### Scenario: Capturing a var by value
- **WHEN** `struct Button { val onClick: () -> Int }` is declared and `fun f(): Button { var n = 1; val b = Button({ n }); n = 2; return b }` is checked
- **THEN** the type checker emits `E4028` at `n` in the closure, saying that the variable `n` cannot be captured by value, with a related location at the closure's use as a field and help suggesting `val m = n` before the closure

#### Scenario: Capturing what the closure cannot take
- **WHEN** `fun store(f: escaping () -> Int): Int = 1`, `fun run(f: () -> Int): Int = f()` and `fun greet(s: &String): Int = 1` are declared, and `fun f(s: String): Int = run { store { greet(s) } }`, `fun g(a: String, p: () -> Int = { greet(a) }): Int = p()` and `fun h(n: Int): Int = run { store { n } }` are checked
- **THEN** the type checker emits `E4028` at `s` in `f`, noting that `s` is captured by the enclosing closure, and at `a` in `g`, noting that a default value only borrows earlier parameters, each with help suggesting to clone it into a `val` first, and accepts `h`, whose `n` is copied

#### Scenario: Capturing a written var by value
- **WHEN** `struct Button { val onClick: () -> Int }` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(): Button { var n = 0; return Button({ n += 1; n }) }` and `fun h(): Button { var n = 0; return Button({ run { n += 1; n } }) }` are checked
- **THEN** the type checker emits `E4028` at `n` in each, with help saying that the closure writes `n` and a closure cannot write what it owns, and suggesting to keep it from escaping, rather than a `val` copy it could not write

#### Scenario: A borrowed var capture is unaffected
- **WHEN** `fun run(f: () -> Int): Int = f()` is declared and `fun f(): Int { var n = 1; run { n += 1; n }; return n }` is checked
- **THEN** the file passes `prism check`, because the closure borrows `n`

#### Scenario: Capturing a field of a var by value
- **WHEN** `struct P { val x: Int }` and `struct Button { val onClick: () -> Int }` are declared and `fun f(): Button { var p = P(1); val b = Button({ p.x }); p = P(2); return b }` is checked
- **THEN** the type checker emits `E4028` at `p.x` in the closure, saying that the variable `p` cannot be captured by value, with help suggesting `val x = p.x` before the closure

#### Scenario: A field of an enclosing closure's capture is copied
- **WHEN** `struct User { val id: Int, val name: String }`, `fun store(f: escaping () -> Int): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(u: User): Int = run { store { u.id } }` is checked
- **THEN** the file passes `prism check`: the inner closure copies `u.id` from the outer closure's borrow of it, and gives nothing of `u` away

### Requirement: Owning Closures Copy the Val Paths They Can
A closure that owns its captures MUST copy each captured path that has projections, where the closure is built, when its type is `Copy`, its binding is a `val`, it dereferences no `&mut` reference, and it reads only `val` fields, since any path may write a `var` field. Under the same conditions a string path MUST be shared there; a path read through an `Rc` before any `var` field MUST be shared instead. Otherwise the closure MUST own the path's whole binding, merged with its other paths.

#### Scenario: Copying a field leaves its binding usable
- **WHEN** `struct User { val id: Int, val name: String }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User) {}` are declared and `fun f(u: User): Button { val b = Button({ u.id + 1 }); take(u); return b }` is checked
- **THEN** the file passes `prism check`: the closure copies `u.id`, and `u` is moved only by `take(u)`

#### Scenario: A non-Copy field takes the whole binding
- **WHEN** `struct User { val id: Int, val tags: List<Int> }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User) {}` are declared and `fun f(u: User): Button { val b = Button({ u.tags.size + u.id }); take(u); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `u` in `take(u)`, with a related location at the closure labelled "value moved into closure here", because the closure owns the whole binding `u` for its path `u.tags`, and `u.id` with it

#### Scenario: A var field of a val binding is not copied
- **WHEN** `struct Counter { var n: Int, val label: String }` and `struct Button { val onClick: () -> Int }` are declared and `fun f(c: Counter): Button { val b = Button({ c.n }); println(c.label); return b }` is checked
- **THEN** the borrow checker emits `E5001` at `c` in `c.label`: `c.n` is a `var` field, which a later write through `c` could change, so the closure owns the whole binding `c` rather than a copy that would not see the write

#### Scenario: A string field is shared and leaves its binding usable
- **WHEN** `struct User { val id: Int, val name: String }`, `struct Button { val onClick: () -> Int }` and `fun take(u: User): Int = u.id` are declared and `fun f(u: User): Button { val b = Button({ u.name.length + u.id }); println(take(u)); return b }` is called by `fun main() { println(f(User(7, "abc")).onClick()) }` under `--check-allocations`
- **THEN** stdout is `7` and `10`, one per line, and the exit status is 0: the closure shares `u.name` and copies `u.id`, and `u` is moved only by `take(u)`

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

### Requirement: A Narrowed Path Is the Value It Narrows
Consuming a narrowed path MUST move the value it is a view of: a narrowed whole local or by-value parameter moves that binding, so a later use of it is `E5001`, and a narrowed field path, top-level value or path through a borrow is `E4017` as its unnarrowed read is, with the same help. A narrowed `Copy` value is copied. Narrowing MUST NOT make any value movable that was not, nor leave a binding usable after its payload moved.

#### Scenario: Moving a narrowed parameter moves the parameter
- **WHEN** `fun take(s: String) {}`, `fun show(s: &String?) {}` and `fun f(s: String?) { if (s == null) return; take(s); show(s) }` are checked
- **THEN** the borrow checker emits `E5001` at `s` in `show(s)`, labelling `take(s)` as where the value moved

#### Scenario: A narrowed field cannot be moved
- **WHEN** `struct User { val nick: String? }` and `fun f(u: User): String { if (u.nick == null) return ""; return u.nick }` are checked
- **THEN** the type checker emits `E4017` for `u.nick`, with help suggesting `&u.nick` or `u.nick.clone()`, while `return u.nick.clone()` typechecks

#### Scenario: A narrowed Copy value is copied
- **WHEN** `fun f(n: Int?): Int { if (n == null) return 0; val a = n; val b = n; return a + b }` is checked
- **THEN** the file passes the type checker and the borrow checker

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
- **THEN** the file passes `prism check`: `r.name` and `s` are shared like class values (`Consuming a String Takes a Share`), and `s` stays usable after `val a = s`

### Requirement: A Binding Holds Its Object Until Its Scope Ends
A binding of a counted type MUST hold its reference from its initialization to the end of its scope, unless its last use in the same run of code hands the reference on (a store, a return, an argument of a constructor), after which the receiver holds it; a temporary MUST hold its own to the end of its statement. An object MUST be destroyed when its last reference is released, its properties then in declaration order. A write MUST store the new reference before it releases the old one.

#### Scenario: An object outlives the binding that made it
- **WHEN** `class Node(val id: Int)`, `class Holder { var node: Node? = null }` and `fun fill(h: Holder) { val n = Node(9); h.node = n }` are declared and `fun main() { val h = Holder(); fill(h); println(h.node?.id ?: 0); h.node = Node(1); println(h.node?.id ?: 0) }` runs with `--check-allocations`
- **THEN** stdout is `9` and `1`, one per line, the exit status is 0 and no object is reported leaked or freed twice

#### Scenario: A last use hands the reference on
- **WHEN** `class Node(val id: Int)`, `class Box(val node: Node)` and `fun wrap(): Box { val n = Node(3); return Box(n) }` are declared and `fun main() { println(wrap().node.id) }` runs with `--check-allocations` in every counting mode
- **THEN** stdout is `3`, the exit status is 0, and `prism dump-mir --counted` shows `n` moved into the constructor's argument and not dropped

#### Scenario: A use after a store keeps the binding
- **WHEN** `class Node(val id: Int)` and `class Box(val node: Node)` are declared and `fun main() { val n = Node(4); val b = Box(n); println(n.id + b.node.id) }` runs with `--check-allocations`
- **THEN** stdout is `8`, and `prism dump-mir --counted` shows `n` shared into the constructor's argument and dropped at the end of its scope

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

### Requirement: An Interface Type Is Clone and Never Copy
A value of an interface type MUST behave under the ownership rules as a value of class type does: it is `Clone` and never `Copy`, a struct or enum that holds one cannot be `Copy` (`E4016`), and it holds no borrow.

#### Scenario: A struct holding an interface value
- **WHEN** `interface Listener { fun fire(): Int }` and `struct Row : Copy { val listener: Listener }` are checked
- **THEN** the type checker emits `E4016` for the field `listener`

### Requirement: Consuming a String Takes a Share
A consuming position ("Consuming Positions") whose value is a place of type `String` or `String?` MUST take another reference to the string and leave the place initialized and usable: a local, a parameter, `this`, a field, a property, a list element, a top-level value, the referent of a reference, a pattern binding and a capture alike. A string that is not a place MUST be moved, as any temporary. `E5001`, `E4017` and `E5005` MUST NOT be reported for a value of type `String` or `String?`.

#### Scenario: Every consuming use leaves the string usable
- **WHEN** `struct Tag { val text: String }` and `fun take(s: String): Int = s.length` are declared and `fun main() { val s = 12.toString(); val t = s; var u = s; u = s; val g = Tag(s); val xs = listOf(s, s); println(take(s) + take(s) + t.length + u.length + g.text.length + xs[1].length) }` runs with `--check-allocations`
- **THEN** stdout is `12`, the exit status is 0, and one allocation holds the text for all of them

#### Scenario: A string taken from a field, an element, a reference and a top-level value
- **WHEN** `struct User { val name: String, val nick: String? }`, `val Greeting: String = "hi " + 1.toString()` and `fun pick(u: &User, r: &String, xs: &List<String>): String { val a = u.name; val b: String = r; val c = xs[0]; val d = u.nick ?: "none"; return a + b + c + d + Greeting }` are declared and `fun main() { val u = User("a", null); val xs = listOf("c"); println(pick(u, "b", xs)); println(u.name) }` runs with `--check-allocations`
- **THEN** stdout is `abcnonehi 1` and `a`, one per line, and the exit status is 0: none of the reads is a move out of where the string lives

#### Scenario: A string moved while borrowed is shared instead
- **WHEN** `fun take(s: String): Int = s.length` and `fun show(s: &String): Int = s.length` are declared and `fun main() { val s = 5.toString(); val r = &s; println(take(s) + show(r) + take(s)) }` runs with `--check-allocations`
- **THEN** stdout is `3`, and the exit status is 0

### Requirement: Cloning a String Is a Share
`s.clone()` on a `String` or a `String?` MUST be accepted and MUST give another reference to the same string, without allocating. A `String` MUST stay `Clone` and MUST NOT be `Copy`: a struct or enum holding one MUST NOT be declared `Copy` (`E4016`), and a string MUST satisfy a `Clone` bound and not a `Copy` bound.

#### Scenario: A clone allocates nothing
- **WHEN** `fun main() { val s = 1234.toString(); val t = s.clone(); val u = t.clone(); println("$s$t$u") }` runs under the allocation check
- **THEN** it prints `123412341234` and makes two allocations, the text of `s` and the template's result, and none is live afterwards

#### Scenario: A string under marker bounds
- **WHEN** `struct Pair : Copy { val name: String }`, `fun <T : Clone> twice(x: &T): T = x.clone()` and `fun <T : Copy> same(x: T): T = x` are declared and `fun a(s: String): String = twice(s)` and `fun b(s: String): String = same(s)` are checked
- **THEN** the type checker emits `E4016` for `Pair`, accepts `a`, and rejects `b`, saying that `String` is not `Copy`

### Requirement: Closures That Own Their Captures Share Strings
A closure that owns its captures (`references`) MUST take a captured string as it copies a `Copy` value: a string reached from a `val` binding through `val` fields, or read through a shared reference, MUST be shared where the closure is built, and the binding MUST stay usable. `E4028` and `E5007` MUST NOT be reported for a capture because it is a string the builder does not own or reads through a reference. A captured `var` local MUST still be `E4028`.

#### Scenario: A stored closure keeps its string
- **WHEN** `struct Button { val onClick: () -> Int }`, `struct User { val name: String }` and `fun make(u: &User, r: &String, s: String): Button { val b = Button({ u.name.length + r.length + s.length }); println(s); return b }` are declared and `fun main() { val u = User(10.toString()); val b = make(u, 200.toString(), 3000.toString()); println(b.onClick()) }` runs with `--check-allocations`
- **THEN** stdout is `3000` and `9`, one per line, and the exit status is 0: the closure holds a reference to each of the three strings, and `s` stays usable after it is built

#### Scenario: An object expression shares a captured string
- **WHEN** `interface Greeter { fun greet(): String }` and `fun make(name: String): Greeter { val g = object : Greeter { override fun greet(): String = "hi " + name }; println(name); return g }` are declared and `fun main() { val n = 7.toString(); val g = make(n); println(g.greet()); println(n) }` runs with `--check-allocations`
- **THEN** stdout is `7`, `hi 7` and `7`, one per line, and the exit status is 0: the object holds a share of `name`, which stays usable, as an owning closure's capture does

#### Scenario: A var string is still not captured by value
- **WHEN** `struct Button { val onClick: () -> Int }` is declared and `fun f(): Button { var s = "a"; val b = Button({ s.length }); s = "bb"; return b }` is checked
- **THEN** the type checker emits `E4028` for `s`, saying that the variable `s` cannot be captured by value, with help suggesting a `val`

#### Scenario: A string of an enclosing closure and of a default value
- **WHEN** `fun store(f: escaping () -> Int): Int = f()`, `fun run(f: () -> Int): Int = f()` and `fun greet(s: &String): Int = s.length` are declared and `fun f(s: String): Int = run { store { greet(s) } }` and `fun g(a: String, p: () -> Int = { greet(a) }): Int = p()` are called by `fun main() { println(f("ab") + g("abc")) }` under `--check-allocations`
- **THEN** stdout is `5`, and the exit status is 0: each closure takes its own reference to the string, where it was `E4028`

### Requirement: Single-Owner Values Still Move
The move rules MUST keep applying to every type that is neither `Copy` nor shared: a struct or enum that is not `Copy`, a `List<T>`, a `Heap<T>` and a function value. A second use of such a value after a move MUST be `E5001`, taking one from a field, an element or a borrow MUST be `E4017`, and moving one while it is borrowed MUST be `E5005`, each with the notes and help its requirement gives.

#### Scenario: A struct holding a string still moves
- **WHEN** `struct User { val name: String }`, `struct Team { val lead: User }` and `fun take(u: User): Int = u.name.length` are declared, and `fun a(u: User): Int { val v = u; return take(u) }`, `fun b(t: &Team): User = t.lead` and `fun c(u: User): Int { val r = &u; val n = take(u); return n + r.name.length }` are checked
- **THEN** `a` is rejected with `E5001`, noting that `u` has type `User`, `b` with `E4017` for `t.lead`, and `c` with `E5005` for `u`

#### Scenario: A list of strings still moves
- **WHEN** `fun count(xs: List<String>): Int = xs.size` is declared and `fun f(): Int { val xs = listOf("a", "b"); val n = count(xs); return n + xs.size }` is checked
- **THEN** the borrow checker emits `E5001` for `xs`, noting that it has type `List<String>`

### Requirement: Any Is Clone, Never Copy, and Shared
`Any` MUST be `Clone` and MUST NOT be `Copy`, and `Any?` follows as every nullable does. A consuming use of a place of type `Any` or `Any?` MUST share the word and leave the place usable ("A Place of Word Type Is Read by Sharing"); a word that is not a place is moved. A value converted to an `Any` MUST be consumed as a by-value argument is: a `Copy` value is copied, a class, interface or string value or a word is shared, and any other share is moved.

#### Scenario: A word is shared, and cloned redundantly
- **WHEN** `fun take(x: Any) {}` is declared and `fun f(x: Any) { take(x.clone()); take(x) }` and `fun g(x: Any) { take(x); take(x) }` are checked, and `g` runs on a `Pet(3)` with a `take` that prints its `id`, under `--check-allocations`
- **THEN** both pass, and the run prints `3` twice and exits with status 0

#### Scenario: Any in marker declarations
- **WHEN** `struct Holder : Clone { val value: Any?, val count: Int }` and `struct Bad : Copy { val value: Any }` are declared
- **THEN** the first typechecks, and the second is rejected with `E4016` naming the field `value` and the type `Any`

#### Scenario: A share given for a word is moved
- **WHEN** `struct Todo { val id: Int }` and `fun take(x: Any) {}` are declared and `fun f(t: Rc<Todo>) { take(t.clone()); take(t); println(t.id) }` is checked
- **THEN** the borrow checker emits `E5001` at `t` in `t.id`: `take(t)` moved the share into the word

### Requirement: A Cast to a Share Takes a Share of Its Operand
The operand of `as` or `as?` MUST be read in place, and stay usable, when the cast's type is `Copy`. When the type is a share, or `Any`, or the nullable of one, the operand MUST be consumed as a by-value argument is: a word place, a local, a field, an element, a top-level value or the referent of a borrow, is shared ("A Place of Word Type Is Read by Sharing") and stays usable. The operand of a type test is never consumed.

#### Scenario: Casting to a number keeps the word
- **WHEN** `fun f(x: Any, r: &Any): Double = (x as Double) + (x as Double) + (r as Double)` is checked
- **THEN** it passes: each cast copies the number out of the word

#### Scenario: Casting to a share shares the word
- **WHEN** `struct Todo { val id: Int }` is declared and `fun f(x: Any): Int { val t = x as Rc<Todo>; val u = x as Rc<Todo>; return t.id + u.id }` and `fun g(x: Any): Int { val t = x.clone() as Rc<Todo>; val u = x as Rc<Todo>; return t.id + u.id }` are checked, and `f(Rc(Todo(2)))` is printed under `--check-allocations`
- **THEN** both pass, and the run prints `4` and exits with status 0

#### Scenario: Casting a borrowed word to a share shares it
- **WHEN** `struct Todo { val id: Int }` and `struct Slot { val value: Any }` are declared and `fun f(r: &Any, s: &Slot): Int { val a = r as Rc<Todo>; val b = s.value as? Rc<Todo>; return a.id + (b?.id ?: 0) }` is called twice on the same word and slot under `--check-allocations`
- **THEN** it prints `3` twice and exits with status 0: neither cast is `E4017`

### Requirement: Consuming an Interface Value or a Word Takes a Share
A consuming use of a place of interface type MUST take another reference to the object and leave the place usable, as for a place of class type: no use of an interface value is a move, and `E5001`, `E4017` and `E4037` MUST NOT name one. A parameter and a receiver of interface type MUST be owned by the callee. A value of type `Any` MUST be shared as well ("Any Is Clone, Never Copy, and Shared").

#### Scenario: One listener in three holders
- **WHEN** `interface Listener { fun fire(): Int }`, `class Once(val n: Int) : Listener { override fun fire(): Int = n }`, `class Holder(val first: Listener, var current: Listener)` and `fun call(l: Listener): Int = l.fire()` are declared and `fun main() { val l: Listener = Once(4); val h = Holder(l, l); val xs = listOf(l, h.current); println(call(l) + call(l) + h.first.fire() + xs[1].fire()) }` runs with `--check-allocations`
- **THEN** stdout is `16`, the exit status is 0, and no use of `l` is rejected as a use after a move

#### Scenario: An Any is shared too
- **WHEN** `fun take(x: Any) { println(x) }` and `fun f(x: Any) { take(x); take(x) }` are declared and `f("word")` and `f(4)` run with `--check-allocations`
- **THEN** stdout is `word`, `word`, `4` and `4`, one per line, and the exit status is 0

### Requirement: Values of a Class's Type Parameter Are Shared
A value of a type parameter of a class or interface MUST behave under the ownership rules as an interface value does: `Clone` and never `Copy`, holding no borrow, and a consuming use of a place of its type MUST take another reference and leave the place usable, so `E5001`, `E4017` and `E4037` MUST NOT name one. A property of such a type MUST NOT be lent or guarded ("A Place of Word Type Is Read by Sharing").

#### Scenario: One item in three places
- **WHEN** `class Pet(val id: Int)` and `class Holder<T>(var item: T) { fun twice(): Holder<T> = Holder(item); fun swap(x: T): T { val old = item; item = x; return old } }` are declared and `fun main() { val h = Holder(Pet(1)); val k = h.twice(); val old = h.swap(Pet(2)); println(old.id + h.item.id + k.item.id) }` runs with `--check-allocations`
- **THEN** stdout is `4`, the exit status is 0, and no use of `item` is rejected

### Requirement: A Value Given for a Type Parameter Is Consumed by Its Own Type's Rule
A value given where a class's member, constructor or property declares a type parameter MUST be consumed as a value given for `Any` is: a `Copy` value copied, a class, interface or string value or a word shared, and any other value moved. A value read from such a position MUST be a value of the type the use substitutes, never a borrow into the object.

#### Scenario: A word given twice
- **WHEN** `class Box<T>(val value: T)` is declared and `fun f(a: Any) { val b = Box(a); val c = Box(a); println("${b.value} ${c.value}") }` and `fun g(n: Int, o: Box<Int>) { val b = Box(n); val c = Box(n); val m = o.value; val k = o.value; println(b.value + c.value + m + k) }` are declared and `fun main() { f("a"); g(1, Box(2)) }` runs with `--check-allocations`
- **THEN** stdout is `a a` and `6`, one per line, and the exit status is 0: `a` is shared into each box, as any `Any` given twice is

### Requirement: A Function's Type Parameter Bounded by a Class or an Interface Is Shared
In a generic function, a value of a type parameter bounded by a class or an interface MUST be shared as a value of its bound is: a consuming use of its place MUST take another reference and leave the place usable.

#### Scenario: Showing an entity twice
- **WHEN** `interface Named { fun name(): Int }`, `class Pet(val id: Int) : Named { override fun name(): Int = id }`, `fun show(n: Named): Int = n.name()` and `fun <T : Named> twice(x: T): Int = show(x) + show(x)` are declared and `fun main() { println(twice(Pet(4))) }` runs with `--check-allocations`
- **THEN** stdout is `8`, and the exit status is 0

### Requirement: A Place of Word Type Is Read by Sharing
A by-value read of a place of word type (`Any`, `Any?`, a word type parameter, or the nullable of one) MUST take a share of the word where it is read, a retain for an object and nothing for an immediate, and hold no access to the place afterwards. A write MUST store the new word and then release the old one. `E4017`, `E5001` and `field accessed while borrowed` MUST NOT name a place of word type, and `.clone()` of a word MUST stay accepted, giving the same share.

#### Scenario: A box read and replaced in one template
- **WHEN** `class Box<T>(var value: T) { fun get(): T = value; fun replace(next: T): T { val old = value; value = next; return old } }` is declared and `fun main() { val ints = Box(41); ints.value = ints.get() + 1; println("${ints.value} ${ints.replace(7)} ${ints.get()}") }` runs with `--check-allocations`
- **THEN** stdout is `42 42 7`, as Kotlin prints, and the exit status is 0

#### Scenario: An Any property taken by value
- **WHEN** `class Pet(val id: Int)` and `class Holder(var item: Any) { fun swap(next: Any): Any { val old = item; item = next; return old } }` are declared and `fun main() { val h = Holder("a"); println("${h.swap("b")} ${h.item}"); val p = Holder(Pet(1)); val old = p.swap(Pet(2)); val again = p.item.clone(); println((old as Pet).id + (p.item as Pet).id + (again as Pet).id) }` runs with `--check-allocations`
- **THEN** stdout is `a b` and `5`, one per line, and the exit status is 0: `val old = item` is not `E4017`

#### Scenario: A word captured and used again
- **WHEN** a closure captures `val a: Any = Pet(3)` and its result and `a` are both read (`val f = { a }; println((f() as Pet).id + (a as Pet).id)`), a member of `class Cell<T>(var item: T)` captures `val held = item` in a closure, assigns `item = f()` and returns `held`, and an object expression implementing `interface Source { fun get(): Any }` captures `val a: Any = "x"` and is called before and after `a` is printed, each run with `--check-allocations`
- **THEN** each prints Kotlin's answer (`6`, the cell's sum, `x x x`) and exits with status 0

### Requirement: A Compound Assignment to a Word Property Reads, Combines and Writes
A compound assignment to a property of a type parameter that the receiver's arguments give a type (`box.value += 1` for a `Box<Int>`), own or inherited, MUST read the property, unbox it, combine it with the value, box the result and write it, evaluating the receiver once. `++` and `--` of such a property of type `Byte`, `Short` or `Char` MUST be rejected with `E4044`, not supported yet.

#### Scenario: A compound assignment to a word property
- **WHEN** `class Box<T>(var value: T)`, `open class Counter<T>(var count: T)` and `class Clicks : Counter<Int>(0) { fun click() { count += 1 } }` are declared and a `main` runs `val box = Box(1); box.value += 1; box.value *= 5; box.value++; println(box.value)`, `text.value += "b"` on a `Box("a")`, `long.value -= 3L` on a `Box(2L)`, `make(made).value += 4` where `make` counts its calls, and two clicks, with `--check-allocations`
- **THEN** stdout is `11`, `ab`, `-1`, `1` and `2`, and the exit status is 0: the receiver of `make(made).value += 4` is evaluated once

### Requirement: Parameters and Receivers Are Lent
A parameter of a counted type (a class, interface or string value, a word, an array, or a nullable of one) and every receiver MUST be lent by the caller: the object MUST stay alive for the whole call without a reference of the callee's own, and the callee MUST take one only where it keeps the value. Results, and the value parameters of constructors and class initializers, MUST be owned. Nothing about a body MAY change how it is called.

#### Scenario: A lent argument is kept by a store
- **WHEN** `class Node(val id: Int)`, `class Holder { var node: Node? = null }` and `fun keep(h: Holder, n: Node) { h.node = n }` are declared and `fun main() { val h = Holder(); val n = Node(5); keep(h, n); println(n.id + (h.node?.id ?: 0)) }` runs with `--check-allocations`
- **THEN** stdout is `10`, the exit status is 0, and `prism dump-mir --counted` shows `keep`'s `n` lent and shared into the property, and no drop of `h` or `n` in `keep`

#### Scenario: A value read from a var property is retained for the call
- **WHEN** `class Child(val id: Int)`, `class Holder(var child: Child)` and `fun replace(h: Holder, c: Child): Int { h.child = Child(9); return c.id }` are declared and `fun main() { val h = Holder(Child(1)); println(replace(h, h.child)); println(h.child.id) }` runs with `--check-allocations` in every counting mode
- **THEN** stdout is `1` and `9`, one per line, and the exit status is 0: the caller holds a reference to the old child until `replace` returns

#### Scenario: An element given to a call that clears its list
- **WHEN** `class Child(val id: Int)` and `fun clearing(xs: MutableList<Child>, c: Child): Int { xs.clear(); return c.id }` are declared and `fun main() { val xs = mutableListOf(Child(7)); println(clearing(xs, xs[0])) }` runs with `--check-allocations` in every counting mode
- **THEN** stdout is `7`, and the exit status is 0
