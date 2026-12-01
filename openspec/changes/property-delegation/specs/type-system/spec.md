## MODIFIED Requirements

### Requirement: Stable Paths
A fact MUST attach only to a stable path: `this`, a parameter, a `val` local, a top-level `val`, a `var` local ("Facts About Var Locals"), or `a.p` where `a` is a stable path and `p` a `val` field, read through references (to non-`Copy` values), boxes and shares. A `var` field, a property with a getter, a delegated local or class property, a list element, a call's result, and a binding of a reference or box of a nullable MUST NOT be narrowed.

#### Scenario: Parameters and val locals
- **WHEN** `struct User { val name: String }`, `fun User.greet(): Int = 1`, `fun find(): User? = null`, `fun f(u: User?): Int { if (u == null) return 0; return u.name.length + u.greet() }` and `fun g(): Int { val u = find(); if (u == null) return 0; return u.name.length }` are checked
- **THEN** the file typechecks, `u` having type `User` after each `if`

#### Scenario: A val field of a stable path
- **WHEN** `struct Profile { val bio: String? }`, `struct User { val profile: Profile?, val nick: String? }` and `fun f(u: &User): Int { if (u.nick == null || u.profile == null || u.profile.bio == null) return 0; return u.nick.length + u.profile.bio.length }` are checked
- **THEN** the file typechecks: `u.nick`, `u.profile` and `u.profile.bio` are narrowed through the reference `u`

#### Scenario: A top-level value
- **WHEN** a file declares `val MOTTO: String? = null` and `fun f(): Int = if (MOTTO != null) MOTTO.length else 0`
- **THEN** the file typechecks

#### Scenario: A var field is not narrowed
- **WHEN** `struct User { var nick: String? }` and `fun f(u: &User): Int { if (u.nick != null) { return u.nick.length }; return 0 }` are checked
- **THEN** the type checker emits `E4006` for `u.nick.length`, with help saying that `nick` is a `var` property and suggesting to read it into a `val` first

#### Scenario: A getter, an element and a call are not narrowed
- **WHEN** `struct User { val names: List<String?> }`, `val User.first: String? get() = null` and `fun pick(): String? = null` are declared and a body of `fun f(u: &User): Int` runs `if (u.first != null) { return u.first.length }`, `if (u.names[0] != null) { return u.names[0].length }` or `if (pick() != null) { return pick().length }`
- **THEN** the type checker emits `E4006` for each `length`

#### Scenario: A reference to a nullable is not narrowed
- **WHEN** `fun f(r: &String?): Int { if (r != null) { return r.length }; return 0 }` is checked
- **THEN** the type checker emits `E4006` for `r.length`, while `fun g(r: &String?): Int { val s = r ?: return 0; return s.length }` typechecks

#### Scenario: A delegated local or class property is not narrowed
- **WHEN** `val s: String? by lazy { "hi" }` is declared locally or in a class and `if (s != null) { println(s.length) }` is checked
- **THEN** the type checker emits `E4006` for `s.length`, with help saying that a delegated property is not smart cast and suggesting binding it to a `val`

### Requirement: A Nullable That Is Not Narrowed Says Why
When a value of type `T?` is used where a `T` is needed, the diagnostic (`E4006`, `E4002`, `E4004`, `E4005` or `E4026`) MUST carry help: for a stable path, that it may be null here, with the test to write; for a `var` field, a delegated property or local, or a property with a getter, that it is not smart cast and why, suggesting a `val`; for any other expression, to bind it to a `val` and test it. No such help MUST mention a payload, a move or a borrow.

#### Scenario: Help for a stable path
- **WHEN** `struct User { val name: String }` and `fun f(u: User?): Int = u.name.length` are checked
- **THEN** the type checker emits `E4006` with help saying that `u` may be null here and suggesting `if (u != null)` or `?.`

#### Scenario: Help for an argument
- **WHEN** `fun take(s: String): Int = 1` and `fun f(s: String?): Int = take(s)` are checked
- **THEN** the type checker emits `E4004` with the same help for `s`

## ADDED Requirements

### Requirement: Delegated Declaration Typing
A delegated declaration MUST resolve `operator fun getValue(thisRef, property)` (and `setValue(thisRef, property, value)` for `var`) once at `by`, passing `null` or `this` as `thisRef` and `KProperty<*>` as `property`. Missing, unmarked or incompatible operators MUST be `E4002` at `by` naming the operator and signature. An omitted type MUST be inferred from `getValue`'s return type; a written type MUST accept `getValue`'s result and fit `setValue`'s `value`.

#### Scenario: Generic delegate and result conversion
- **WHEN** a generic delegate `class Box<T>(var v: T)` defines `getValue`/`setValue`, and `val a: Any by Box(1)`, `val b: Int? by Box(1)` and `var c: Int? by Box<Int?>(1)` are checked and run
- **THEN** `a` coerces `Int` to `Any`, `b` coerces `Int` to `Int?`, and `c` accepts `null`, while `val bad: String by Box(1)` is rejected with `E4002`

#### Scenario: Missing setValue on delegated var rejected
- **WHEN** `var x by lazy { 1 }` is checked
- **THEN** the type checker emits `E4002` at `by` naming `setValue` and the signature it looked for

### Requirement: Lambdas Capture the Hidden Delegate
A lambda reading or writing a delegated local MUST capture the hidden delegate binding by value or share rather than creating a mutable cell or rejecting the capture with `E4028`, so that enclosing code and multiple lambdas share the delegate even when kept past the local's scope.

#### Scenario: Two lambdas and an escaping lambda share a delegated local
- **WHEN** `fun make(): Pair<() -> Unit, () -> Int> { var n by mutableStateOf(0); val inc = { n += 1 }; val read = { n }; inc(); return inc to read }` runs under `--check-allocations`
- **THEN** calling the returned `inc` then `read` prints `2`, with zero leaks
