## MODIFIED Requirements

### Requirement: Stable Paths
A fact MUST attach only to a stable path: `this`, a parameter, a `val` local, a top-level `val`, a `var` local ("Facts About Var Locals"), or `a.p` where `a` is a stable path and `p` a `val` field, read through references (to non-`Copy` values), boxes and shares. A `var` field, a property with a getter, a delegated local or class property, a `@Weak` property or local, a list element, a call's result, and a binding of a reference or box of a nullable MUST NOT be narrowed.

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

#### Scenario: A weak property or local is not narrowed
- **WHEN** `class Comment(@Weak val parent: Comment?) { val replies = mutableListOf<Comment>(); fun f(): Int { if (parent != null) { return parent.replies.size }; return 0 } }` is checked
- **THEN** the type checker emits `E4006` for `parent.replies` with help naming `val p = parent ?: return` and `parent?.replies`

### Requirement: A Nullable That Is Not Narrowed Says Why
When a value of type `T?` is used where a `T` is needed, the diagnostic (`E4006`, `E4002`, `E4004`, `E4005` or `E4026`) MUST carry help: for a stable path, that it may be null here, with the test to write; for a `var` field, delegated property/local or getter, why it is not smart cast, suggesting a `val`; for a `@Weak` property/local, naming `val p = ... ?: return` and `?.`; for any other expression, to bind it to a `val` and test it. No such help MUST mention a payload, a move or a borrow.

#### Scenario: Help for a stable path
- **WHEN** `struct User { val name: String }` and `fun f(u: User?): Int = u.name.length` are checked
- **THEN** the type checker emits `E4006` with help saying that `u` may be null here and suggesting `if (u != null)` or `?.`

#### Scenario: Help for an argument
- **WHEN** `fun take(s: String): Int = 1` and `fun f(s: String?): Int = take(s)` are checked
- **THEN** the type checker emits `E4004` with the same help for `s`

#### Scenario: Help for a weak property
- **WHEN** a `@Weak` property `parent` is accessed as `parent.replies` or passed to a non-null `Comment` parameter after `if (parent != null)`
- **THEN** the diagnostic carries help naming `val p = parent ?: return` and `parent?.`

## ADDED Requirements

### Requirement: Weak Property and Local Typing
A `@Weak` class property or local MUST have a nullable class or interface type with defined identity (rejecting non-nullable types, `String?`, numbers, `Boolean?`, `Char?`, `enum class`, val-only `data class`, function types, structs, enums, `Any?`, and type parameters with `E4029`). An unannotated `@Weak` local or private property infers `T?` from a valid class or interface initializer. Misplaced or repeated `@Weak` MUST be rejected with `E4029`.

#### Scenario: Disallowed weak target types and placements rejected
- **WHEN** a file declares `@Weak val a: Comment`, `@Weak val b: String?`, `@Weak val c: Int?`, `@Weak val d: (() -> Unit)?`, `@Weak val e: Point?` (for a val-only `data class Point(val x: Int)`), or `@Weak fun f() {}`
- **THEN** the type checker emits `E4029` for each, with help saying a weak reference names a nullable class or interface with identity
