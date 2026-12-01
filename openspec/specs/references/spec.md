# References Specification

## Purpose
The references specification defines how borrowed references are used: as the type checker enforces it, where borrows are created implicitly, how values are read and written through references, how reference bindings are re-pointed and reborrowed, how borrowed nullables are viewed, and how reference types relate; and as the borrow checker enforces it, how long each borrow lasts, which accesses conflict with it, what a call's result keeps borrowed, how closures borrow or own what they capture, which `escaping` parameters may keep, and why an escaping function value holds no borrow. It also defines the four lifetime elision rules, which tie a returned borrow to inputs from the signature alone, for callers (what a call's result keeps borrowed) and callees (what a body may return or store through its inputs).

## Requirements

### Requirement: Implicit Shared Borrow at Argument Sites
Where a call's parameter has type `&T`, an argument of type `T` MUST be borrowed implicitly. A place argument (a variable or a `.` field path) MUST be borrowed where it lives, without being consumed. A string's character `s[i]` is a value, not a place. Any other argument MUST be evaluated, in a consuming position, into a temporary of the referent type that lives until the end of the statement. Default values are arguments. Elsewhere a borrow MUST be written with `&`.

#### Scenario: Implicit shared borrow at argument sites
- **WHEN** `fun greet(name: &String)` and `struct User { val name: String }` are declared and a body of `fun f(u: &User, name: String)` runs `greet(name)`, `greet(u.name)` and `greet("Ada")`
- **THEN** the body typechecks successfully, and neither `name` nor `u.name` is reported as moved

#### Scenario: Borrowing the result of a call
- **WHEN** `fun make(): String` and `fun greet(name: &String)` are declared and `fun f() { greet(make()) }` is checked
- **THEN** the file typechecks successfully

#### Scenario: A branch result is a temporary
- **WHEN** `fun greet(name: &String)` and `struct User { val name: String }` are declared, and `fun f(c: Bool, u: User, v: User) { greet(if (c) u.name else v.name) }` and `fun g(c: Bool) { greet(if (c) "a" else "b") }` are checked
- **THEN** the type checker emits `E4017` for `u.name` and for `v.name`, and accepts `g`

#### Scenario: A temporary is converted before it is borrowed
- **WHEN** `fun show(n: &Int?): Int { val m: Int? = n; return m ?: 0 }` is declared and `fun main() { println(show(5)); println(show(null)) }` runs
- **THEN** it prints `5` and then `0`: the argument `5` is wrapped as an `Int?` and the borrow points at the wrapped value

#### Scenario: A default value is borrowed like an argument
- **WHEN** `fun greet(name: &String = "guest")` is declared and `fun f() { greet() }` is checked
- **THEN** the file typechecks successfully

#### Scenario: Calling a function-typed value
- **WHEN** `fun f(g: (&String) -> Unit, s: String) { g(s) }` is checked
- **THEN** the file typechecks successfully

#### Scenario: Borrows outside arguments are written
- **WHEN** `struct User { val name: String }` is declared, and `fun f(name: String) { val r: &String = name }` and `fun g(u: &User): &String = u.name` are checked
- **THEN** the type checker emits `E4002` for `f`, with help suggesting `&name`, and `E4005` for `g`, with help suggesting `&u.name`

#### Scenario: A string character is borrowed as a temporary
- **WHEN** `fun show(c: &Char): Int = 1` is declared and `fun f() { var s = "ab"; val r = &s[0]; s = "cd"; println(show(s[1])); println(r) }` is checked
- **THEN** the file typechecks successfully: `r` and the argument of `show` borrow temporaries holding the characters, not `s`

### Requirement: Explicit Mutable Borrows at Call Sites
A parameter of type `&mut T` MUST NOT borrow an owned argument implicitly. The caller MUST write `&mut`, and an owned place passed without it MUST be rejected with `E4004`, with help suggesting `&mut` before the argument. The receiver of a `mut fun` call is the one exception: it is borrowed mutably without `&mut` (see "Mutable Receivers Must Be Mutable Places").

#### Scenario: Explicit mutation at call sites
- **WHEN** `fun bump(r: &mut Int)` is declared, and a body declares `var x = 1` and calls `bump(x)` and `bump(&mut x)`
- **THEN** the type checker emits `E4004` for `bump(x)`, with help suggesting `&mut x`, and accepts `bump(&mut x)`

### Requirement: Passing a Mutable Borrow Reborrows It
A place of type `&mut T` passed as an argument where `&mut T` or `&T` is expected, or a place of type `(&mut T)?` passed where `(&mut T)?` or `(&T)?` is expected, MUST be reborrowed for the call rather than moved, so that it stays usable afterwards. `&mut` applied to a `val` binding MUST be rejected with `E4003`, whatever the binding's type.

#### Scenario: Passing a mutable borrow twice
- **WHEN** `fun bump(r: &mut Int)` and `fun read(r: &Int): Int` are declared and `fun f(r: &mut Int): Int { bump(r); bump(r); return read(r) }` is checked
- **THEN** the file typechecks successfully, and each call reborrows `r` without `&mut`

#### Scenario: Passing an optional mutable borrow twice
- **WHEN** `struct User { var name: String }`, `fun edit(m: (&mut User)?) {}` and `fun both(a: (&mut User)?, b: (&mut User)?) {}` are declared, and `fun f(m: (&mut User)?) { edit(m); edit(m) }`, `fun g(u: User) { var p = u; val m: (&mut User)? = &mut p; edit(m); edit(m) }` and `fun h(m: (&mut User)?) { both(m, m) }` are checked
- **THEN** the borrow checker accepts `f` and `g`, where each call reborrows `m` and `m` stays usable, and emits `E5003` at the second `m` in `both(m, m)`, two mutable reborrows passed to one call

#### Scenario: Mutable borrow of a val reference binding rejected
- **WHEN** `fun f(r: &mut Int) { val m = &mut r }` is checked
- **THEN** the type checker emits `E4003`, because `&mut r` borrows the `val` binding `r` itself

### Requirement: Copy-Out From References
Where a value of type `T` is expected and the expression has a reference or box type (`&T`, `&mut T`, `Heap<T>` or nested borrows and boxes of `T`), a `Copy` value MUST be copied out implicitly, at every value position: initializers with a type, assigned values, returned values, by-value arguments, constructor fields and payloads, and default values. `(&T)?` MUST be accepted where `T?` is expected when `T` is `Copy`. An unannotated initializer MUST keep the reference or box type.

#### Scenario: Copy-out of a borrowed primitive
- **WHEN** `fun g(x: Int): Int` is declared and `fun f(a: &Int): Int = g(a)` is checked
- **THEN** the call typechecks, copying the `Int` out of the borrow

#### Scenario: Copy-out at every value position
- **WHEN** `struct Point : Copy { val x: Int }` and `struct Line { val start: Point }` are declared and a body of `fun f(a: &Int, p: &mut Point): Point` runs `val x: Int = a`, `var y = 0`, `y = a`, `val l = Line(p)` and `return p`
- **THEN** the body typechecks successfully

#### Scenario: Copy-out through nested and nullable borrows
- **WHEN** `fun f(a: &&Int): Int = a` and `fun g(a: (&Int)?): Int? = a` are checked
- **THEN** both typecheck successfully

#### Scenario: An unannotated initializer copies the borrow
- **WHEN** `fun f(a: &Int): &Int { val b = a; return b }` is checked
- **THEN** the file typechecks successfully, and `b` has type `&Int`

#### Scenario: Copy-out of a box's contents
- **WHEN** `struct Point : Copy { val x: Int }` is declared and `fun f(h: Heap<Int>, r: &Heap<Point>): Int { val n: Int = h; val p: Point = r; return h }` and `fun g(h: Heap<Int>): Heap<Int> { val k = h; return k }` are checked
- **THEN** both typecheck successfully, `h` stays usable in `f` after each copy, and `k` has type `Heap<Int>`, a move of the box

### Requirement: Writing Through a Mutable Reference
`*r = v` MUST write `v` into the place `r` refers to, and `*h = v` into the contents of the box `h`, each `*` peeling one reference or box layer. Every reference layer written through MUST be `&mut` and every box layer a mutable place, or it is `E4003`. A `*` of a value that is neither a reference nor a box MUST be `NotAReference` (`E4019`). The value MUST be checked against the referent type in a consuming position; the binding holding a reference MAY be a `val`.

#### Scenario: Writing through a mutable borrow
- **WHEN** `fun bump(r: &mut Int) { *r = r + 1 }` is checked
- **THEN** it typechecks and writes through `r`; `r = 5` in the same body is rejected with `E4003`, because `r` is a `val` binding of reference type, with help suggesting `*r = 5`

#### Scenario: Writing through nested borrows
- **WHEN** `fun f(rr: &mut &mut Int) { **rr = 0 }` and `fun g(rr: &(&mut Int)) { **rr = 0 }` are checked
- **THEN** `f` typechecks successfully and the type checker emits `E4003` for `g`, because the outer borrow is shared

#### Scenario: Writing through a shared borrow rejected
- **WHEN** `fun f(r: &Int) { *r = 5 }` is checked
- **THEN** the type checker emits `E4003`, stating that a shared borrow cannot be written through

#### Scenario: Writing through a value that is not a reference
- **WHEN** `fun f() { var x = 1; *x = 5 }` is checked
- **THEN** the type checker emits `E4019` naming the type `Int`, saying that `*` needs a reference or a `Heap`

#### Scenario: The written value is checked and consumed
- **WHEN** `struct User { val name: String }` is declared and a body of `fun f(r: &mut String, a: &Int, n: &mut Int, s: String, u: User)` runs `*n = a`, `*r = s`, `*r = u.name` and `*n = "x"`
- **THEN** `*n = a` (a copy-out) and `*r = s` (a move of a whole parameter) are accepted, the type checker emits `E4017` for `u.name`, and it emits `E4002` for `"x"`

#### Scenario: Writing through the result of a call
- **WHEN** `fun pick(a: &mut Int, b: &mut Int): &mut Int` is declared and a body declares `var a = 1` and `var b = 2` and runs `*pick(&mut a, &mut b) = 0`
- **THEN** the body typechecks successfully

#### Scenario: Writing a box's contents
- **WHEN** `fun f(h: Heap<Int>, r: &mut Heap<Int>): Int { var m = h; *m = 2; *m += 1; **r = 3; *r = Heap(4); return m }` is checked
- **THEN** the body typechecks successfully: `*m = 2` and `*m += 1` write the contents of `m`, `**r = 3` the contents of the box `r` refers to, and `*r = Heap(4)` replaces that box

#### Scenario: Writing through a box that is not mutable rejected
- **WHEN** `struct Holder { val h: Heap<Int> }` is declared and `fun f(h: Heap<Int>) { *h = 1 }`, `fun g(r: &Heap<Int>) { **r = 1 }` and `fun k(o: Holder) { var p = o; *p.h = 1 }` are checked
- **THEN** the type checker emits `E4003` for each, with help suggesting a `var` binding for `f`, a `&mut` borrow for `g`, and a `var` field for `k`

#### Scenario: Assigning the contents' type to a box rejected
- **WHEN** `fun f(h: Heap<Int>) { var m = h; m = 5 }` is checked
- **THEN** the type checker emits `E4002`, with help suggesting `*m = 5`

### Requirement: Re-Pointing Reference Variables
Assigning to a `var` binding of reference type MUST re-point it to the assigned reference without writing to any referent. Assigning a value of the referent's type to such a binding MUST be rejected (`E4002` for a `var`, `E4003` alone for a `val`), with help suggesting `*r = v` when the reference is `&mut`.

#### Scenario: Re-pointing a reference variable
- **WHEN** a body declares `var r: &Int = &a` and later assigns `r = &b`
- **THEN** `r` refers to `b`, and neither `a` nor `b` is modified

#### Scenario: Assigning a value to a mutable reference variable
- **WHEN** a body declares `var x = 1`, `var y = 2` and `var r: &mut Int = &mut x`, then assigns `r = 5` and `r = &mut y`
- **THEN** the type checker emits `E4002` for `r = 5`, with help suggesting `*r = 5`, and accepts `r = &mut y`

### Requirement: Borrowed Nullables Expose Their Contents
`&(T?)` MUST convert implicitly to `(&T)?`, and `&mut (T?)` to `(&mut T)?` or `(&T)?`, wherever such a type is expected. Safe navigation and `?:` MUST read through references to a nullable as if they were `(&T)?`. A place of type `T?` passed to a `(&T)?` parameter MUST be borrowed where it lives. `(&T)?` MUST NOT convert to `&(T?)`.

#### Scenario: Borrowing a nullable field without cloning
- **WHEN** `struct User { val nick: String? }`, `fun greet(n: &String)` and `fun show(n: (&String)?)` are declared and a body of `fun f(u: &User)` runs `show(u.nick)`, `greet(&u.nick ?: &"anon")` and `val a: (&String)? = &u.nick`
- **THEN** the body typechecks successfully, and `u.nick` is not reported as moved

#### Scenario: Elvis over a borrowed nullable
- **WHEN** `fun greet(n: &String)` is declared, and `fun f(n: &String?) { greet(n ?: &"anon") }` and `fun g(n: &String?) { greet(n ?: "anon") }` are checked
- **THEN** `f` typechecks successfully, and the type checker emits `E4002` for `g`, because `"anon"` is a `String` and the left side is a `&String`

#### Scenario: Safe navigation through a borrowed nullable
- **WHEN** `struct User { val id: Int }` is declared and `fun f(n: &User?): Int? = n?.id` and `fun g(n: &User?): Bool = n == null` are checked
- **THEN** both typecheck successfully

#### Scenario: Mutable view of a borrowed nullable
- **WHEN** `fun set(r: (&mut Int)?)` and `fun read(r: (&Int)?)` are declared and `fun f(m: &mut Int?) { set(m); read(m) }` is checked
- **THEN** the file typechecks successfully

#### Scenario: Optional borrow does not become a borrowed nullable
- **WHEN** `fun g(r: &String?)` is declared and `fun f(r: (&String)?) { g(r) }` is checked
- **THEN** the type checker emits `E4004`

### Requirement: Reference Types Are Invariant
`&U` MUST be assignable to `&T` only when `U` and `T` are the same type, or differ only in that a reference inside `U` is `&mut` where `T` has `&`. `&mut U` MUST be assignable to `&mut T` only when `U` and `T` are the same type. `&mut U` MUST be assignable to `&T` whenever `&U` is.

#### Scenario: A borrowed value is not a borrowed nullable
- **WHEN** `fun g(r: &Int?)` is declared and `fun f(a: &Int) { g(a) }` is checked
- **THEN** the type checker emits `E4004`, because `&Int` and `&(Int?)` refer to values of different layouts

#### Scenario: Mutable borrows weaken to shared ones
- **WHEN** `fun read(r: &Int): Int` and `fun peek(rr: &&Int): Int` are declared and `fun f(r: &mut Int, rr: &(&mut Int)): Int { return read(r) + peek(rr) }` is checked
- **THEN** the file typechecks successfully

### Requirement: Method Receivers Borrow Implicitly
The receiver of an extension call MUST be passed by the extension's receiver mode with nothing written at the call site: borrowed shared for `fun`, borrowed mutably for `mut fun`, and by value for `consuming fun` (see `ownership`). Any number of `&`, `&mut` and `Heap<T>` layers around the receiver MUST be looked through. A place MUST be borrowed where it lives, and any other receiver MUST be a temporary, in a consuming position, that lives until the end of the statement.

#### Scenario: Shared receivers of places, references and temporaries
- **WHEN** `struct User { val name: String }`, `fun User.greet(): String`, `fun String.shout(): String` and `fun make(): User` are declared, and a body of `fun f(u: User, r: &User, rr: &&User, m: &mut User, h: Heap<User>)` runs `u.greet()`, `u.name.shout()`, `r.greet()`, `rr.greet()`, `m.greet()`, `h.greet()`, `make().greet()` and `"a".shout()`
- **THEN** the body typechecks successfully, and neither `u` nor `u.name` is reported as moved

#### Scenario: A branch receiver is a temporary
- **WHEN** `fun String.shout(): String` and `struct User { val name: String }` are declared and `fun f(c: Bool, u: User, v: User): String = (if (c) u.name else v.name).shout()` is checked
- **THEN** the type checker emits `E4017` for `u.name` and for `v.name`

### Requirement: Method-Call Receivers Are Classified Before Resolution
The receiver of every call `value.name(...)` MUST be classified before the member it calls is resolved, since that depends on the receiver's type: a place, or a `?.` chain of fields over a place or over a temporary root (`u()?.name`), is read in place, and anything else is a temporary in a consuming position. This applies to a function-typed field call and to the built-in `clone()` as to an extension call.

#### Scenario: A branch receiver of clone is a temporary
- **WHEN** `struct User { val name: String }` is declared and `fun g(c: Bool, u: User, v: User): String = (if (c) u.name else v.name).clone()` is checked
- **THEN** the type checker emits `E4017` for `u.name` and for `v.name`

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

### Requirement: Shared Borrows Coexist
Any number of shared borrows of a value MUST be allowed to be live at the same time, together with reads of the value through its owner.

#### Scenario: Concurrent shared borrows
- **WHEN** `fun both(a: &String, b: &String): Int = 1` and `fun greet(s: &String): Int = 1` are declared and `fun f(s: String): Int { val r = &s; val t = &s; greet(s); return both(r, t) + both(s, s) }` is checked
- **THEN** the file passes `prism check`

### Requirement: A Mutable Borrow Is Exclusive
While a mutable borrow of a place is live, the borrow checker MUST reject any other borrow of an overlapping place and any read of it through its owner with `BorrowConflict` (`E5003`). While a shared borrow is live, it MUST reject a mutable borrow of an overlapping place with `E5003`. A closure capture and the implicit borrow of an argument or a receiver are borrows.

#### Scenario: Exclusive mutable borrow prevents concurrent access
- **WHEN** `fun print(n: &Int) {}` and `fun bump(r: &mut Int) {}` are declared and a body declares `var x = 1` and then runs `val m = &mut x; val k = &mut x; print(m)`, or `val m = &mut x; print(x); print(m)`, or `val r = &x; bump(&mut x); print(r)`
- **THEN** the borrow checker emits `E5003` at the second `&mut x`, at `x` in `print(x)`, and at `&mut x` in `bump(&mut x)`

#### Scenario: A mutable receiver conflicts with a live shared borrow
- **WHEN** `struct Stack { var count: Int }`, `mut fun Stack.push(n: Int) {}` and `fun print(n: &Int) {}` are declared and a body runs `var v = Stack(0); val c = &v.count; v.push(1); print(c)`
- **THEN** the borrow checker emits `E5003` at the receiver `v` of `push`

#### Scenario: Two mutable borrows passed to one call
- **WHEN** `struct User { var name: String }` and `fun touch(a: &mut User, b: &mut String) {}` are declared and a body runs `var u = User("a"); touch(&mut u, &mut u.name)`
- **THEN** the borrow checker emits `E5003` at `&mut u.name`

### Requirement: Borrowed Values Cannot Be Assigned or Moved
While a borrow of a place is live, the borrow checker MUST reject an assignment to an overlapping place with `AssignToBorrowed` (`E5004`), and a move of an overlapping place with `MoveOutWhileBorrowed` (`E5005`). Re-pointing a reference variable MUST NOT count as an assignment to what it refers to.

#### Scenario: Assigning a borrowed value
- **WHEN** `struct User { var name: String }`, `fun print(n: &Int) {}` and `fun greet(s: &String): Int = 1` are declared, and a body runs `var x = 1; val r = &x; x = 2; print(r)`, or `var u = User("a"); val n = &u.name; u.name = "b"; greet(n)`, or `var w = User("a"); val v = &w; w.name = "b"; greet(v.name)`
- **THEN** the borrow checker emits `E5004` at `x` in `x = 2` and at `w.name` in the assignment, and accepts `u.name = "b"`: a borrow of a `var` string field lends a share of the string, which `n` still reads (D11 of `strings-as-objects`)

#### Scenario: Moving a borrowed value
- **WHEN** `fun take(s: String) {}` and `fun greet(s: &String): Int = 1` are declared and `fun f(s: String) { val r = &s; take(s); greet(r) }` is checked
- **THEN** the borrow checker emits `E5005` at `s` in `take(s)`, with help suggesting `s.clone()`

### Requirement: Borrows Last Until Their Last Use
A borrow MUST be live from where it is created until the last use of every reference that holds it, on each path, and not until the end of its block. A use in a later iteration of a loop MUST keep the borrow live around the loop.

#### Scenario: Borrow ends at its last use
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f() { var x = 1; val r = &x; print(r); x = 2 }` is checked
- **THEN** the file passes `prism check`, because `r` is not used after `print(r)`

#### Scenario: A borrow used on one path only
- **WHEN** `fun print(n: &Int) {}` is declared, and `fun f(c: Bool) { var x = 1; val r = &x; if (c) print(r); x = 2 }` and `fun g(c: Bool) { var x = 1; val r = &x; if (c) x = 2; print(r) }` are checked
- **THEN** the borrow checker accepts `f` and emits `E5004` at `x` in `x = 2` of `g`

#### Scenario: A borrow used in a later iteration
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f(c: Bool) { var x = 1; val r = &x; while (c) { print(r); x = 2 } }` is checked
- **THEN** the borrow checker emits `E5004` at `x` in `x = 2`, whose borrow is later used by `print(r)` in a later iteration of the loop

### Requirement: References Carry Their Borrows
A reference copied into another local, wrapped as a `(&T)?`, borrowed itself, reborrowed, or borrowed through for one of its referent's fields MUST keep the borrows it holds live for as long as the new reference is live. A value written through a reference MUST become held by what the reference points at. Re-pointing a `var` reference MUST end the borrows it held, from that point on.

#### Scenario: A copied reference keeps the borrow
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f() { var x = 1; val r = &x; val r2 = r; x = 2; print(r2) }` is checked
- **THEN** the borrow checker emits `E5004` at `x` in `x = 2`

#### Scenario: Re-pointing a reference variable ends its old borrow
- **WHEN** `fun print(n: &Int) {}` is declared, and `fun f() { var a = 1; var b = 2; var r: &Int = &a; r = &b; a = 3; print(r) }` and `fun g() { var a = 1; var b = 2; var r: &Int = &a; r = &b; b = 3; print(r) }` are checked
- **THEN** the borrow checker accepts `f` and emits `E5004` at `b` in `b = 3` of `g`

#### Scenario: Re-pointing a mutable reference at the value it borrowed
- **WHEN** `fun bump(r: &mut Int) {}` is declared, and `fun f() { var x = 1; var r: &mut Int = &mut x; bump(r); r = &mut x; bump(r) }` and `fun g(c: Bool) { var x = 1; var r: &mut Int = &mut x; while (c) { bump(r); r = &mut x } }` are checked
- **THEN** the file passes `prism check`, because the new borrow of `x` replaces the old one, which `r` no longer holds once it is assigned

#### Scenario: A reborrow keeps its source borrowed
- **WHEN** `struct User { var name: String }` is declared and a body runs `var u = User("a"); val m = &mut u; val n = &mut m.name; u.name = "b"; *n = "c"`
- **THEN** the borrow checker emits `E5004` at `u.name`, because `n` borrows through `m`, which borrows `u`

#### Scenario: References of references
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f() { var x = 1; var r = &x; val rr = &r; x = 2; print(rr) }` is checked
- **THEN** the borrow checker emits `E5004` at `x` in `x = 2`

#### Scenario: Writing a borrow through a reference
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f() { var a = 1; var b = 2; var r: &Int = &b; val rr = &mut r; *rr = &a; a = 3; print(r) }` is checked
- **THEN** the borrow checker emits `E5004` at `a` in `a = 3`, because `r` now refers to `a`

#### Scenario: An optional borrow keeps the borrow
- **WHEN** `struct Profile { var tags: List<Int>? }` and `fun show(n: (&List<Int>)?) {}` are declared and a body runs `var p = Profile(null); val a: (&List<Int>)? = &p.tags; p.tags = null; show(a)`
- **THEN** the borrow checker emits `E5004` at `p.tags` in `p.tags = null`

### Requirement: Values Hold Only the Borrows Their Type Can Reach
A value MUST hold a borrow of a reference itself only when its type can refer to a reference (`&&T`, `&(&T)?`) or is a function type. A reference copied out through another, a call's result and a value written through a `&mut &T` MUST hold the borrows of what the reference refers to, not a borrow of the reference.

#### Scenario: A reference read through another holds what it refers to
- **WHEN** `fun print(n: &Int) {}` is declared, and `fun f() { var a = 1; var b = 2; var r: &Int = &a; val rr = &r; val c: &Int = rr; r = &b; print(c) }`, `fun g() { var a = 1; var b = 2; var r: &Int = &a; val h = { r }; val q = h(); r = &b; print(q) }` and `fun k() { var a = 1; var r: &Int = &a; val rr = &r; val c: &Int = rr; a = 3; print(c) }` are checked
- **THEN** the borrow checker accepts `f` and `g`, where `c` and `q` are copies of `r`'s value that do not borrow `r`, and emits `E5004` at `a` in `a = 3` of `k`, because `c` still refers to `a`

### Requirement: Calls and Closures Write Borrows Through What They Are Given
A call MUST be assumed to write the borrows of its other arguments through each `&mut R` or `(&mut R)?` argument whose `R` holds borrows, through each function-typed argument and through a called function value, and a closure the borrows of its other captures through each variable it captures mutably. What these point at MUST hold those borrows afterwards, however the reference reached them.

#### Scenario: Writing a borrow through a closure
- **WHEN** `fun print(n: &Int) {}`, `fun run(f: () -> Int): Int = f()` and `fun apply(g: (&Int) -> Int, v: &Int): Int = g(v)` are declared, and `fun f(c: Bool) { var b = 2; var r: &Int = &b; val rr = &mut r; if (c) { val a = 1; run { *rr = &a; 1 } }; print(r) }` and `fun g(c: Bool) { var b = 2; var r: &Int = &b; if (c) { val a = 1; apply({ v -> r = v; 1 }, &a) }; print(r) }` are checked
- **THEN** the borrow checker emits `E5006` for `a` in `f`, because the closure may write a borrow of `a` into `r` through `rr`, and in `g`, because `apply` may pass `&a` to the closure that writes `r`

#### Scenario: Writing a borrow through a mutable reference argument
- **WHEN** `fun print(n: &Int) {}`, `fun h(s: &mut &Int, v: &Int) {}` and `fun set(s: (&mut &Int)?, v: &Int) {}` are declared, and `fun g(s: &mut &Int) { val n = 1; val t = s; h(t, &n) }` and `fun f(c: Bool) { var b = 2; var r: &Int = &b; if (c) { val a = 1; set(&mut r, &a) }; print(r) }` are checked
- **THEN** the borrow checker emits `E5006` for `n` in `g`, because `h` may write `&n` into the caller's reference that `s` points at, and for `a` in `f`, because `set` may write `&a` into `r`

### Requirement: Disjoint Fields Are Borrowed Independently
Borrows of different fields of one value MUST NOT conflict, whether the value is a local or is reached through a reference. A borrow of the value itself, or of a field, MUST conflict with a borrow of any place inside it.

#### Scenario: Disjoint field borrows
- **WHEN** `struct User { var name: String }`, `struct Order { var user: User, var email: String }` and `fun touch(a: &mut User, b: &mut String) {}` are declared, and `fun f(o: &mut Order) { touch(&mut o.user, &mut o.email) }` and `fun g(o: Order) { var p = o; val a = &mut p.user; val b = &mut p.email; touch(a, b) }` are checked
- **THEN** the file passes `prism check`

#### Scenario: A borrow of the whole value conflicts with a field borrow
- **WHEN** `struct User { var name: String }`, `struct Order { var user: User, var email: String }` and `fun touch(a: &mut User, b: &mut String) {}` are declared and a body runs `var p = Order(User("a"), "b"); val a = &mut p.user; val b = &p; touch(a, &mut p.email)`
- **THEN** the borrow checker emits `E5003` at `&p`, and not at `&mut p.email`

### Requirement: Mutable Receivers Are Borrowed After the Arguments
The mutable borrow of a `mut fun` call's receiver MUST start when the call is made, after its arguments are evaluated, so arguments that read the receiver and end before the call MUST NOT conflict with it. A borrow that an argument still holds when the call is made MUST conflict with it.

#### Scenario: Two-phase receiver borrows
- **WHEN** `struct Stack { var count: Int }`, `mut fun Stack.push(n: Int) {}`, `mut fun Stack.pushRef(n: &Int) {}` and `fun Stack.size(): Int = count` are declared, and a body runs `var v = Stack(0); v.push(v.size()); v.push(v.count)`, or `var w = Stack(0); w.pushRef(&w.count)`
- **THEN** the borrow checker accepts `v.push(v.size())` and `v.push(v.count)`, and emits `E5003` at the receiver `w` of `pushRef`, because `&w.count` is still held by the call

### Requirement: Safe-Call Receivers Are Borrowed at Their Test
A receiver that a `?.` test reaches (the payload of a nullable), shared or mutable, MUST be borrowed right after its test, before the arguments, so an argument that changes or mutably borrows the tested value MUST conflict with that borrow, as MUST one that reads it while the receiver is borrowed mutably.

#### Scenario: A safe-call receiver is borrowed at its test
- **WHEN** `struct Stack { var count: Int }`, `mut fun Stack.push(n: Int) {}`, `fun Stack.show(n: Int) {}` and `fun clear(s: &mut Stack?): Int { *s = null; return 1 }` are declared, and a body runs `var n: Stack? = Stack(0); n?.push(clear(&mut n))`, or `var m: Stack? = Stack(0); m?.show(clear(&mut m))`
- **THEN** the borrow checker emits `E5003` at `&mut n` and at `&mut m`, because the receiver is borrowed from the test of its tag, which `clear` could otherwise make `null` before the call

### Requirement: Calls Returning References Keep Their Inputs Borrowed
The result of a call whose type contains a reference outside a function type MUST hold the borrows passed to the inputs its elision rule ties it to (see "The Elision Rules Tie a Returned Borrow to Inputs"), each in its own mode, so a `&mut` argument it is tied to MUST stay frozen while the result is live: for a method with a borrowed receiver, the receiver's borrows only; for any other function, those of every input borrow. Function values and defaults follow their own requirements below.

#### Scenario: A returned borrow keeps every input borrowed
- **WHEN** `fun first(a: &String, b: &String): &String = a`, `fun take(s: String) {}` and `fun greet(s: &String): Int = 1` are declared, and `fun f(x: String, y: String) { val r = first(&x, &y); take(y); greet(r) }` and `fun g(x: String, y: String) { val r = first(&x, &y); greet(r); take(y) }` are checked
- **THEN** the borrow checker emits `E5005` at `y` in `take(y)` of `f`, and accepts `g`

#### Scenario: A mutable input stays frozen while the result is live
- **WHEN** `fun pick(a: &mut Int): &Int = a` and `fun print(n: &Int) {}` are declared and `fun f() { var x = 1; val r = pick(&mut x); print(x); print(r) }` is checked
- **THEN** the borrow checker emits `E5003` at `x` in `print(x)`

#### Scenario: A method result keeps its receiver borrowed
- **WHEN** `struct Team { var lead: String }`, `fun Team.captain(): &String = &lead` and `fun greet(s: &String): Int = 1` are declared and a body runs `var t = Team("a"); val c = t.captain(); t.lead = "b"; greet(c)`
- **THEN** the borrow checker emits `E5004` at `t.lead`

#### Scenario: A method result does not keep its other arguments borrowed
- **WHEN** `struct Team { var lead: String }`, `mut fun Team.leader(o: &String): &mut String = &mut lead` and `fun greet(s: &String): Int = 1` are declared and a body runs `var t = Team("a"); var s = "x"; val l = t.leader(&s); s = "y"; greet(l)`
- **THEN** the file passes `prism check`, because the result of `leader` is tied to its receiver only

### Requirement: The Elision Rules Tie a Returned Borrow to Inputs
Which inputs a returned borrow (a result whose type contains a reference outside a function type) comes from MUST follow from the signature alone, without lifetime annotations. Input borrows are the parameters whose type contains a reference outside a function type and the receiver of a non-`consuming` method. Rules 1 (one input borrow) and 3 (several) tie the result to every input borrow, rule 2 (a borrowed receiver) to the receiver only, and rule 4 (none) to nothing.

#### Scenario: Rule 1 - Single input borrow parameter
- **WHEN** `struct Team { var lead: String; var nick: String? }`, `fun nick(t: &Team): (&String)? = &t.nick`, `fun lead(t: &Team): &String = &t.lead` and `fun greet(s: &String): Int = 1` are declared and a body runs `var t = Team("a", null); val l = lead(&t); t.lead = "b"; greet(l)`
- **THEN** the borrow checker accepts `nick` and `lead`, and emits `E5004` at `t.lead` in the assignment, because the result of `lead` is tied to its argument

#### Scenario: Rule 3 - Multiple input borrow parameters
- **WHEN** `fun longest(a: &String, b: &String, c: Bool): &String = if (c) a else b`, `fun pick(a: &mut Int, b: &Int): &Int = b` and `fun print(n: &Int) {}` are declared and `fun f() { var x = 1; val y = 2; val r = pick(&mut x, &y); print(x); print(r) }` is checked
- **THEN** the borrow checker accepts `longest` and `pick`, and emits `E5003` at `x` in `print(x)`, because the result of `pick` borrows from both inputs, each in its own mode, whatever its body returns

#### Scenario: The signature decides, not the body
- **WHEN** `struct User { val name: String }`, `struct Team { var lead: String }`, `val DEFAULT = User("guest")`, `fun Team.fallback(): &User = &DEFAULT` and `fun greet(s: &String): Int = 1` are declared and a body runs `var t = Team("a"); val f = t.fallback(); t.lead = "b"; greet(f.name)`
- **THEN** the borrow checker emits `E5004` at `t.lead`, because rule 2 ties the result of `fallback` to its receiver, although its body returns a borrow of a top-level `val`

#### Scenario: Elision across files uses the imported signature
- **WHEN** `lib/team.prism` declares `public struct Team { var lead: String }`, `public fun Team.captain(o: &String): &String = &lead` and `public fun first(a: &String, b: &String): &String = a`, and `app/main.prism` imports `/lib/team` and declares `fun greet(s: &String): Int = 1` and `fun take(s: String) {}`, and either `fun f(t: Team, s: String): Int { var u = t; var x = s; val c = u.captain(&x); x = "y"; return greet(c) }` or `fun g(a: String, b: String): Int { val r = first(&a, &b); take(b); return greet(r) }`
- **THEN** `prism check app/main.prism` accepts `f`, whose call result is tied to the receiver only by the imported signature of `captain`, and emits `E5005` at `b` in `take(b)` of `g`, whose call result is tied to both arguments of `first`

### Requirement: Returned Borrows Derive Only From Tied Inputs
A body MUST return only borrows of top-level `val`s, which are valid everywhere, or borrows derived from the inputs its elision rule ties the result to. The borrow checker MUST reject a returned borrow of a local, a temporary or a by-value parameter with `DanglingBorrowReturn` (`E5008`), and one derived from a parameter the result is not tied to with `UntiedBorrowReturn` (`E5009`).

#### Scenario: Rule 2 - Method receiver borrow
- **WHEN** `struct Team { var lead: String }`, `fun greet(s: &String): Int = 1` and `fun Team.captain(o: &String): &String = &lead` are declared and `fun f(t: Team, s: String): Int { var u = t; var x = s; val c = u.captain(&x); x = "y"; return greet(c) }` is checked, or `fun Team.other(o: &String): &String = o` is checked
- **THEN** the borrow checker accepts `f`, because the result of `captain` is tied to the receiver `u` only, and emits `E5009` at `o` in the body of `other`, which returns a borrow derived from a parameter other than its receiver

#### Scenario: Rule 4 - Zero input borrows returning a borrow
- **WHEN** `fun f(): &Int { val n = 1; return &n }` and `fun g(s: String): &String = &s` are checked
- **THEN** the borrow checker emits `E5008` at `&n` in `f`, a borrow of the local `n`, and at `&s` in `g`, a borrow of the by-value parameter `s`

#### Scenario: Returning a borrow of a local under any rule
- **WHEN** `struct Team { var lead: String }` and `fun make(): String = "x"` are declared, and `fun f(t: &Team): &String { val s = "x"; return &s }`, `fun g(t: &Team): &String = &make()` and `fun Team.h(): &String { val c = lead.clone(); return &c }` are checked
- **THEN** the borrow checker emits `E5008` for each: at `&s` for the local `s`, at `&make()` for a temporary value, and at `&c` for the local `c`

#### Scenario: Borrow of a top-level val
- **WHEN** `struct User { val name: String }`, `val DEFAULT = User("guest")`, `fun greet(s: &String): Int = 1`, `fun guest(): &User = &DEFAULT` and `fun orGuest(u: &User, c: Bool): &User = if (c) u else &DEFAULT` are declared and `fun f(): Int { val g = guest(); return greet(g.name) }` is checked
- **THEN** the file passes `prism check`: a borrow of a top-level `val` may be returned under any rule, including from `guest`, which has no input borrow, and the result of `guest` keeps nothing borrowed

#### Scenario: A top-level value cannot borrow a temporary
- **WHEN** `fun make(): String = "x"`, `val LIMIT = 10`, `val REF: &Int = &LIMIT`, `val R: &Int = &1` and `val S: &String = &make()` are checked
- **THEN** the borrow checker accepts `REF` and emits `E5008` at `&1` and at `&make()`, borrows of temporaries that end with the initializer

#### Scenario: A borrow read through a reference or a closure
- **WHEN** `struct Team { val lead: String }` and `fun lead(t: &Team): &String = &t.lead` are declared, and `fun f(a: &Int): &Int { val rr = &a; val x: &Int = rr; return x }`, `fun g(t: &Team): &String { val h = { lead(t) }; return h() }` and `fun Team.name(): &String { val h = { &lead }; return h() }` are checked
- **THEN** the file passes `prism check`: each returned borrow derives from the input its rule ties the result to, not from the local reference or the closure's borrow of the parameter it was read through

### Requirement: Function Types Elide by the Same Rules
A function type MUST elide by rules 1, 3 and 4: a call of a function value MUST tie its result to every input-borrow argument, or, when its type has no input borrow, to the function value's own borrows. So a closure MUST return only borrows of top-level `val`s or derived from its reference parameters (`E5009` otherwise), or, when its type has no input borrow, also of what it captures by borrow; a borrow of its own local or temporary is `E5008`.

#### Scenario: A closure returning a borrow
- **WHEN** `fun app(g: (&Int) -> &Int): Int = 1` is declared and `fun f(): Int = app { k -> k }` and `fun h(): Int = app { k -> val m = 2; &m }` are checked
- **THEN** the borrow checker accepts `f` and emits `E5008` at `&m` in the closure of `h`

#### Scenario: A closure may return a borrow of what it captures
- **WHEN** `fun greet(s: &String): Int = 1` is declared, and `fun f(s: String): Int { var t = s; val g = { &t }; val r = g(); t = "b"; return greet(r) }` and `fun h(s: String): Int { var t = s; val g = { &t }; val r = g(); greet(r); t = "b"; return 1 }` are checked
- **THEN** the borrow checker accepts both closures, emits `E5004` at `t` in `t = "b"` of `f`, because `r` keeps the closure's borrow of `t`, and accepts `h`

#### Scenario: A closure taking a borrowed parameter cannot return its captures
- **WHEN** `fun app(g: (&Int) -> &Int): Int = 1` is declared and `fun f(): Int { val n = 1; return app { k -> &n } }` is checked
- **THEN** the borrow checker emits `E5009` at `&n` in the closure, naming the captured `n`, because the result of a closure of type `(&Int) -> &Int` is tied to its parameter `k` only

#### Scenario: Returning a borrow obtained from a function-typed parameter
- **WHEN** `fun call(h: () -> &Int): &Int = h()` and `fun apply(g: (&Int) -> &Int, v: &Int): &Int = g(v)` are checked
- **THEN** the borrow checker emits `E5009` for `call`, naming the function-typed parameter `h`, since a caller does not keep what the closure passed for it borrows, and accepts `apply`, since the result of `g(v)` is tied to `v` by `g`'s type (elision rule 1) and `v` is `apply`'s single input borrow

### Requirement: Default Values Borrow Only Through Shared References
A reference-typed parameter's default MUST return only a borrow of the temporary in the caller's slot, of a top-level `val`, or derived from what an earlier shared reference parameter (`&T`, `(&T)?`) or a `fun` receiver refers to. A default borrowing an earlier by-value parameter, or deriving a borrow from an earlier `&mut` or function-typed parameter or a `mut fun` receiver, which the call passes beside it, MUST be rejected at its declaration with `E5009`.

#### Scenario: A default borrowing an earlier by-value parameter
- **WHEN** `fun m(a: String, b: &String = a): Int = 1` and `fun k(a: Int, b: &Int = a): Int = 1` are checked
- **THEN** the borrow checker emits `E5009` at `a` in each default value, because the call takes `a` by value

#### Scenario: A default borrowing a mutable receiver
- **WHEN** `struct User { var name: String }` is declared, and `mut fun User.rename(n: &String = name) {}`, `fun f(m: &mut User, n: &String = m.name): Int = 1` and `fun g() { var u = User("a"); u.rename() }` are checked
- **THEN** the borrow checker emits `E5009` at `name` in the default of `rename` and at `m.name` in the default of `f`, and nothing at the call `u.rename()`

#### Scenario: A default reading through a shared reference keeps it borrowed
- **WHEN** `struct User { var name: String }`, `fun User.hi(n: &String = name): &String = &name`, `fun hello(u: &User, n: &String = u.name): &String = n`, `fun greet(s: &String): Int = 1` and `fun pair(s: &String, u: &mut User): Int = 1` are declared, and `fun f(): Int { var u = User("a"); val h = u.hi(); greet(h); return greet(hello(&u)) }`, `fun g(): Int { var u = User("a"); return pair(hello(&u), &mut u) }` and `fun k(): Int { var u = User("a"); val h = hello(&u); return greet(h) }` are checked
- **THEN** the borrow checker accepts both defaults and `f`, where `h` keeps only the receiver `u` borrowed; emits `E5003` at `&mut u` in `g`, because the result of `hello` borrows `u` through its argument and its default; and emits `E5006` at `hello(&u)` in `k`, because that result is also tied to the default's slot, which ends with the caller's statement

### Requirement: Default Value Results Keep Their Shared Inputs Borrowed
The result of a default value MUST hold the borrows of its slot and what the earlier shared reference arguments, and a `fun` receiver, borrow, and nothing else: not the default's own borrows of the earlier arguments (see "Default Values Borrow Only Through Shared References").

#### Scenario: An omitted reference default after a by-value parameter
- **WHEN** `fun greet(a: String, n: &String = "anon"): Int = 1` is declared and `fun f(s: String): Int = greet(s)` is checked
- **THEN** the file passes `prism check`

### Requirement: Borrows Stored Through Inputs Outlive the Call
A body MAY store a borrow derived from its inputs through a `&mut R` parameter whose `R` holds borrows, and a closure into a variable it captures, since callers keep what such a parameter or variable points at borrowed by every other operand (see "Calls and Closures Write Borrows Through What They Are Given"). A by-value parameter MUST end when its body returns, so storing a borrow of a local, a temporary or a by-value parameter there MUST be rejected with `DroppedWhileBorrowed` (`E5006`).

#### Scenario: Storing an input borrow through another input
- **WHEN** `fun store(slot: &mut &Int, v: &Int) { *slot = v }` is checked
- **THEN** the file passes `prism check`

#### Scenario: Storing a borrow of a by-value parameter
- **WHEN** `fun run2(f: (Int) -> Int): Int = f(1)` and `fun print(n: &Int) {}` are declared, and `fun keep(slot: &mut &Int, v: Int) { *slot = &v }` and `fun g() { var a = 1; var r: &Int = &a; run2 { x -> r = &x; 1 }; print(r) }` are checked
- **THEN** the borrow checker emits `E5006` at `&v`, which `keep`'s caller would see through `slot` after `v` ends, and at `&x`, which `r` would keep after the closure returns

#### Scenario: Storing a copy of an input borrow through another input
- **WHEN** `fun run(f: () -> Int): Int = f()` and `fun set(s: &mut &Int, v: &&Int) {}` are declared, and `fun keep(slot: &mut &Int, v: &Int) { run { *slot = v; 1 } }` and `fun put(slot: &mut &Int, v: &Int) { set(slot, &v) }` are checked
- **THEN** the file passes `prism check`, because what is written through `slot` is a copy of `v`, never a borrow of the parameter `v`, which ends when the function returns

### Requirement: Borrowed Values Outlive Their Borrows
A local or temporary MUST NOT be dropped, or end its storage, while a borrow of it is live. Such a drop MUST be rejected by the borrow checker with `DroppedWhileBorrowed` (`E5006`), pointing at the borrow, with a related location where the value ends.

#### Scenario: Borrow of a local that goes out of scope
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f(c: Bool) { var a = 1; var r: &Int = &a; if (c) { val n = 1; r = &n }; print(r) }` is checked
- **THEN** the borrow checker emits `E5006` at `&n`, saying that `n` does not live long enough, with a related location at the closing brace of the `if` branch

#### Scenario: Borrow of a temporary that is dropped
- **WHEN** `fun make(): String = "x"`, `fun first(a: &String, b: &String): &String = a` and `fun greet(s: &String): Int = 1` are declared, and `fun f(s: String) { var r: &String = &s; r = &make(); greet(r) }` and `fun g(s: String) { val r = first(&make(), &s); greet(r) }` are checked
- **THEN** the borrow checker emits `E5006` at `&make()` in `f` and in `g`, saying that a temporary value is dropped while borrowed, with help suggesting to bind the value to a local first

#### Scenario: Borrowed temporaries that are extended
- **WHEN** `fun make(): String = "x"` and `fun greet(s: &String): Int = 1` are declared, and `fun f() { val r = &make(); greet(r) }`, `fun g(c: Bool, s: String) { val r = if (c) &make() else &s; greet(r) }` and `fun h(n: String?): Int = greet(&n ?: &"anon")` are checked
- **THEN** the file passes `prism check`, because each temporary lives as long as `r`, or until the end of the statement that borrows it

#### Scenario: A borrow of a loop's local kept for the next iteration
- **WHEN** `fun print(n: &Int) {}` is declared and `fun f(c: Bool) { var a = 1; var r: &Int = &a; while (c) { val n = 1; print(r); r = &n } }` is checked
- **THEN** the borrow checker emits `E5006` at `&n`, with the later use `print(r)` labelled as in a later iteration of the loop, and nothing for the assignment of the next iteration's `n`

#### Scenario: A closure stores a borrow of its own local in a capture
- **WHEN** `fun print(n: &Int) {}` and `fun run(f: () -> Int): Int = f()` are declared and `fun f() { var a = 1; var r: &Int = &a; run { val n = 2; r = &n; 1 }; print(r) }` is checked
- **THEN** the borrow checker emits `E5006` at `&n`, because the closure's local `n` ends while `r` refers to it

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

### Requirement: A Binding's Captured Paths Follow Its Fields
A closure's captured paths of one binding MUST be ordered by their steps, fields in declaration order, whatever the order of their uses, so that reordering the uses of one binding inside a closure changes neither its captures nor its environment.

#### Scenario: Reordered uses keep the captures
- **WHEN** `struct P { var x: Int, var y: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `prism dump-typed-tree` runs on `fun f(): Int { var p = P(1, 2); return run { p.y + p.x } }`
- **THEN** the closure captures the paths `p.x` then `p.y`, both borrowed

### Requirement: Closures Capture by Inferred Borrow
A closure MUST borrow each path it captures that it does not own (see "Closures That Escape Own Their Captures" and "Closures That Outlive a Captured Binding Own It"): mutably when its body assigns, writes through or mutably borrows it or a part of it, or holds a closure capturing it mutably, and shared otherwise. The borrows MUST last from the closure's creation while its value is live, and conflicting uses of an overlapping place meanwhile MUST be rejected as for any borrow.

#### Scenario: Closures capture by inferred borrow
- **WHEN** `struct User { var name: String }`, `fun greet(s: &String): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared, and a body declares `var u = User("a")` and runs `val f = { u.name = "z"; 1 }; greet(u.name); run(f)`, or `val g = { greet(u.name) }; greet(u.name); run(g)`, or `val h = { greet(u.name) }; u.name = "b"; run(h)`, or `val k = { u.name = "z"; 1 }; run(k); u.name = "b"`
- **THEN** the borrow checker emits `E5003` at `u.name` in `greet(u.name)` after `f`, accepts `g`, emits `E5004` at `u.name` in the assignment after `h`, and accepts `k`, whose borrow ends when `run(k)` returns

#### Scenario: Moving a captured variable while the closure is live
- **WHEN** `fun take(s: String) {}`, `fun greet(s: &String): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(s: String) { val g = { greet(s) }; take(s); run(g) }` is checked
- **THEN** the borrow checker emits `E5005` at `s` in `take(s)`

#### Scenario: A nested closure makes the capture mutable
- **WHEN** `fun run(f: () -> Int): Int = f()` and `fun print(n: &Int) {}` are declared and a body runs `var x = 1; val f = { run { x = 2; 1 } }; print(x); run(f)`
- **THEN** the borrow checker emits `E5003` at `x` in `print(x)`, because the outer closure borrows `x` mutably for the inner one

#### Scenario: A closure borrowing a field leaves the others free
- **WHEN** `struct User { var name: String }`, `struct Order { var user: User, var email: String }`, `fun greet(s: &String): Int = 1`, `fun show(u: &User): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared, and a body declares `var o = Order(User("a"), "b")` and runs `val f = { o.email = "z"; 1 }; greet(o.user.name); o.user.name = "c"; run(f)`, or `val g = { o.email = "z"; 1 }; greet(o.email); run(g)`, or `val h = { o.user.name = "z"; 1 }; show(o.user); run(h)`
- **THEN** the borrow checker accepts `f`, whose closure borrows only `o.email`, emits `E5003` at `o.email` in `greet(o.email)` after `g`, and emits `E5003` at `o.user` in `show(o.user)` after `h`, because `o.user` contains the captured `o.user.name`

#### Scenario: A closure writing through a mutable reference leaves the other fields free
- **WHEN** `struct P { var x: Int, var y: Int }` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(r: &mut P): Int { val g = { r.x += 1; r.x }; r.y = 5; return run(g) }` is checked
- **THEN** the file passes `prism check`, because the closure borrows `r.x` mutably and the assignment writes `r.y`

### Requirement: Borrow Conflict Diagnostics Show the Borrow and Its Later Use
A diagnostic of `E5003`, `E5004` or `E5005` MUST point at the conflicting access and name the place, and MUST list as related locations where the conflicting borrow was created and where it is used later, with ", in later iteration of loop" when that use is reached only through a loop's back edge. A borrow made by a closure MUST also label the use inside the closure that decided how it is captured, naming the path the closure captures.

#### Scenario: Conflict points at the borrow and its later use
- **WHEN** `fun print(n: &Int) {}` is declared and `prism check` runs on `fun f() { var x = 1; val r = &x; x = 2; print(r) }`
- **THEN** it reports `error[E5004]: cannot assign to 'x' because it is borrowed` at `x` in `x = 2`, labelled "'x' is assigned here while borrowed", with a related location at `&x` labelled "'x' is borrowed here" and one at `r` in `print(r)` labelled "borrow later used here"

#### Scenario: Closure borrow labels
- **WHEN** `struct User { var name: String }`, `fun greet(s: &String): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared and `prism check` runs on `fun f() { var u = User("a"); val g = { u.name = "z"; 1 }; greet(u.name); run(g) }`
- **THEN** it reports `error[E5003]: cannot borrow 'u.name' as shared because it is also borrowed as mutable` at `u.name` in `greet(u.name)`, labelled "shared borrow occurs here", with related locations at the closure labelled "closure borrows 'u.name' mutably here", at `u.name` inside the closure labelled "borrow occurs due to this use of 'u.name' in the closure", and at `g` in `run(g)` labelled "mutable borrow later used here"

### Requirement: Lifetime and Escape Diagnostics Show Where the Value Ends
An `E5006` diagnostic MUST point at the borrow, with related locations where the borrowed value ends and where the borrow is used later. A parameter that ends when its body returns MUST be labelled at its declaration, and a later use by the caller, through a `&mut R` parameter, at that parameter. An `E5007` diagnostic MUST point at where the value escapes, with a related location at the capture or parameter holding a borrow, and help naming the path a closure reads through a reference it owns.

#### Scenario: Dropped value labels
- **WHEN** `fun print(n: &Int) {}` is declared and `prism check` runs on `fun f(c: Bool) { var a = 1; var r: &Int = &a; if (c) { val n = 1; r = &n }; print(r) }`
- **THEN** it reports `error[E5006]: 'n' does not live long enough` at `&n` labelled "borrowed value does not live long enough", with a related location at the `}` closing the branch labelled "'n' dropped here while still borrowed" and one at `r` in `print(r)` labelled "borrow later used here"

#### Scenario: Dropped parameter labels
- **WHEN** `prism check` runs on `fun keep(slot: &mut &String, v: String) { *slot = &v }`
- **THEN** it reports `error[E5006]: 'v' does not live long enough` at `&v` labelled "borrowed value does not live long enough", with a related location at the parameter `v` labelled "'v' is dropped when the function returns, while still borrowed" and one at the parameter `slot` labelled "borrow later used by the caller through 'slot'"

#### Scenario: Escaping closure labels
- **WHEN** `prism check` runs on `fun greet(s: &String): Int = 1` and `fun f(r: &String): () -> Int = { greet(r) }`
- **THEN** it reports `error[E5007]: a closure that captures the reference 'r' cannot escape` at the closure labelled "returned here", with a related location at `r` inside the closure labelled "'r' is captured here", a note that an escaping closure owns what it captures and a reference cannot be owned, and help suggesting to pass the value `r` refers to instead

#### Scenario: Escaping parameter labels
- **WHEN** `prism check` runs on `fun k(p: () -> Int): () -> Int = p`
- **THEN** it reports `error[E5007]: the parameter 'p' cannot escape` at `p` labelled "returned here", with a related location at the parameter labelled "'p' is a parameter here", a note that an unmarked function-typed parameter may borrow its caller's variables, and help suggesting `p: escaping () -> Int`

#### Scenario: Escaping closure help names the path
- **WHEN** `struct Todo { val id: Int, val title: String }` and `struct Counter { var n: Int }` are declared and `prism check` runs on `fun f(t: &Todo): () -> String = { t.title.clone() }` and `fun g(c: &Counter): () -> Int = { c.n }`
- **THEN** it reports `error[E5007]: a closure that captures the reference 't' cannot escape` with a related location at `t.title` labelled "'t' is captured here" and help "clone 't.title' into a 'val' before the closure and capture that instead: 'val title = t.title.clone()'", and for `g` the help "copy 'c.n' into a 'val' before the closure and capture that instead: 'val n = c.n'" with a note that a closure copies a field read through a reference only when the field is a `val`

### Requirement: Returned Borrow Diagnostics Name the Source
An `E5008` diagnostic MUST point at where the borrow is returned, name the local, temporary or parameter it borrows, and label where it is borrowed when that is elsewhere; for a function with no input borrow it MUST note that only borrows of top-level values can be returned. An `E5009` diagnostic MUST point at where the borrow is returned, name the parameter it derives from with a related location at that parameter, and note the rule that does not tie the result to it.

#### Scenario: Dangling returned borrow labels
- **WHEN** `prism check` runs on `fun f(): &Int { val n = 1; val r = &n; return r }`
- **THEN** it reports `error[E5008]: cannot return a borrow of local 'n'` at `r` in `return r` labelled "returned here", with a related location at `&n` labelled "'n' is borrowed here", and a note that `f` takes no borrowed input, so it can only return borrows of top-level values (elision rule 4)

#### Scenario: Untied returned borrow labels
- **WHEN** `struct Team { var lead: String }` is declared and `prism check` runs on `fun Team.other(o: &String): &String = o`
- **THEN** it reports `error[E5009]: method 'other' cannot return a borrow derived from parameter 'o'` at `o` in the body labelled "returned here", with a related location at the parameter `o` labelled "'o' is a parameter here", and a note that a method's returned borrow is tied to its receiver only (elision rule 2)

### Requirement: Compound Assignments Read and Write Their Target
The borrow checker MUST treat a compound assignment as a read of its target followed by a write of it. A live borrow of an overlapping place, shared or mutable, MUST be reported once, as `E5004` at the target. A closure whose body compound-assigns a captured variable or one of its fields MUST capture it mutably. A target that may have been moved MUST be rejected with `E5001`.

#### Scenario: Compound assignment while borrowed
- **WHEN** `fun print(n: &Int) {}` is declared and a body runs `var x = 1; val r = &x; x += 1; print(r)`, or `var y = 1; val m = &mut y; y += 1; print(m)`, or `var z = 1; val k = &z; print(k); z += 1`
- **THEN** the borrow checker emits `E5004` at `x` in `x += 1`, a single `E5004` at `y` in `y += 1`, not also an `E5003` for its read, and accepts the last, whose borrow ends at `print(k)`

#### Scenario: A closure compound-assigning a capture borrows it mutably
- **WHEN** `fun run(f: () -> Int): Int = f()` and `fun print(n: &Int) {}` are declared and a body runs `var count = 0; val f = { count += 1; count }; print(count); run(f)`, or `var total = 0; run { total += 1; total }; print(total)`
- **THEN** the borrow checker emits `E5003` at `count` in `print(count)`, and accepts the second, whose closure's borrow ends when `run` returns

#### Scenario: Compound assignment to a moved string
- **WHEN** `fun take(s: String) {}` is declared and `fun f() { var s = "a"; take(s); s += "b" }` is checked
- **THEN** the borrow checker emits `E5001` at `s` in `s += "b"`, with a related location at the `s` passed to `take`

### Requirement: Borrowing Bindings Borrow the Subject's Parts
A binding of a borrowed subject's part MUST be a borrow of that part, carrying the subject's loan. It is shared for a `&E` subject and mutable for a `&mut E` one. Like any borrow, it lasts until its last use, so assigning, moving or mutably borrowing the subject while it is live MUST be rejected as for any other borrow (`E5003` to `E5005`).

#### Scenario: Assigning the subject while a binding is live
- **WHEN** `enum Msg { Text(String), Empty }` and `fun len(s: &String): Int = 1` are declared and `fun f(m: Msg): Int { var v = m; return when (&v) { Msg.Text(val s) -> { v = Msg.Empty; len(s) }; Msg.Empty -> 0 } }` is checked
- **THEN** the borrow checker emits `E5004` at the assignment to `v`, labelling the borrow `&v` and the later use of `s`

#### Scenario: A binding's borrow ends at its last use
- **WHEN** with that `Msg` and `len`, `fun f(m: Msg): Int { var v = m; return when (&v) { Msg.Text(val s) -> { val n = len(s); v = Msg.Empty; n }; Msg.Empty -> 0 } }` is checked
- **THEN** the file passes the borrow checker

#### Scenario: A mutable binding is exclusive
- **WHEN** with that `Msg`, `fun count(m: &Msg): Int = 1` and `fun f(m: &mut Msg): Int = when (m) { Msg.Text(val s) -> { val n = count(m); *s = "x"; n }; Msg.Empty -> 0 }` are checked
- **THEN** the borrow checker emits `E5003` at `m` in `count(m)`, labelling the mutable borrow of the payload and its later use in `*s = "x"`

### Requirement: Disjoint Payloads Are Borrowed Independently
Borrows of different payloads of the same variant MUST NOT conflict, as borrows of different fields do not. Payloads of different variants share storage, so their places MUST overlap.

#### Scenario: Two mutable payload bindings
- **WHEN** `enum Pair { Of(String, String) }` and `fun swap(a: &mut String, b: &mut String) {}` are declared and `fun f(p: &mut Pair) { when (p) { Pair.Of(val a, val b) -> swap(a, b) } }` is checked
- **THEN** the file passes the borrow checker

### Requirement: A Box Lends Its Contents to Reference Parameters
Where a call's parameter has type `&T`, an argument of type `Heap<T>`, behind any number of boxes and references, MUST lend its contents: a place MUST be read where it lives and its contents borrowed, without being consumed, and any other argument MUST be a temporary whose contents are borrowed until the end of the statement. A `Heap<T>?` argument MUST lend its contents to a `(&T)?` parameter likewise.

#### Scenario: Passing a box where its contents are borrowed
- **WHEN** `enum Expr { Lit(Int), Neg(Heap<Expr>) }` and `fun eval(e: &Expr): Int = 0` are declared, and a body of `fun f(h: Heap<Expr>, r: &Heap<Expr>, hh: Heap<Heap<Expr>>)` runs `eval(h)`, `eval(h)`, `eval(r)`, `eval(hh)` and `eval(Heap(Expr.Lit(1)))`
- **THEN** the body typechecks successfully, and `h` is not reported as moved

#### Scenario: Passing an optional box where an optional borrow is expected
- **WHEN** `struct Tree { val value: Int, val left: Heap<Tree>? }` and `fun depth(t: (&Tree)?): Int = 0` are declared and `fun f(t: &Tree): Int = depth(t.left)` is checked
- **THEN** the file typechecks successfully, and `t.left` is not reported as moved

#### Scenario: A box is not lent to a mutable parameter implicitly
- **WHEN** `fun bump(r: &mut Int) {}` is declared and `fun f(h: Heap<Int>) { var m = h; bump(m); bump(&mut m) }` is checked
- **THEN** the type checker emits `E4004` for `bump(m)`, with help suggesting `&mut m`, and accepts `bump(&mut m)`, which borrows the contents of `m` mutably

### Requirement: Borrowed Boxes Convert to Borrowed Contents
`&Heap<T>` MUST convert implicitly to `&T`, and `&mut Heap<T>` to `&mut T` or `&T`, through any number of boxes, wherever such a type is expected, as a borrow of the box's contents. A borrowed `Heap<T>?` MUST convert to `(&T)?` likewise. A value that already fits its expected type MUST NOT be converted.

#### Scenario: Returning a borrow of a box's contents
- **WHEN** `struct Node { val value: Int, val next: Heap<Node>? }` is declared, and `fun contents(h: &Heap<Node>): &Node = h` and `fun next(n: &Node): (&Node)? = &n.next` are checked
- **THEN** both typecheck successfully

#### Scenario: A generic parameter borrows the box itself
- **WHEN** `fun <T> same(x: &T): &T = x` is declared and `fun f(h: Heap<Int>): Int { val r = same(&h); return 1 }` is checked
- **THEN** the file typechecks, and `r` has type `&Heap<Int>`

### Requirement: Borrows of a Box's Contents Borrow the Box
A box MUST own its contents: a borrow of a box's contents, or of a part of them, MUST conflict with uses of the box as a borrow of a part of an owned value does, so the box MUST NOT be assigned, moved or dropped while its contents are borrowed. A borrow of the contents of a by-value box MUST NOT be returned.

#### Scenario: Using a box while its contents are borrowed mutably
- **WHEN** `struct P { var x: Int }` is declared and `fun f(h: Heap<P>): Int { var m = h; val q = &mut m.x; val z = m.x; *q = 1; return z }` is checked
- **THEN** the borrow checker emits `E5003` at `m.x` in `val z = m.x`

#### Scenario: Replacing or moving a box while its contents are borrowed
- **WHEN** `struct P { var x: Int }` and `fun take(h: Heap<P>) {}` are declared, and `fun f(h: Heap<P>): Int { var m = h; val r = &m.x; m = Heap(P(2)); return r }` and `fun g(h: Heap<P>): Int { val r = &h.x; take(h); return r }` are checked
- **THEN** the borrow checker emits `E5004` for the assignment to `m` and `E5005` for the move of `h`

#### Scenario: Returning a borrow of a by-value box's contents
- **WHEN** `struct P { var x: Int }` is declared and `fun f(h: Heap<P>): &Int = &h.x` and `fun g(h: &Heap<P>): &Int = &h.x` are checked
- **THEN** the borrow checker emits `E5008` for `f`, a borrow of the parameter `h`, and accepts `g`, whose result borrows what `h` refers to

### Requirement: Template Parts Are Borrowed Until the Template Is Built
A template MUST read each `String` part in place, through a shared borrow that lasts until the template's result is built, and MUST NOT move it; a `var` string field lends a share instead, and a computed part is a temporary living until the end of the enclosing statement. A part whose evaluation needs a mutable borrow of a string that an earlier part of the same template borrows MUST be rejected as a borrow conflict (`E5003`), as for the operands of `+`.

#### Scenario: Borrowed parts stay usable
- **WHEN** `fun f(s: String, r: &mut String): String { val t = "$s and $r"; *r = t; return s }` is checked
- **THEN** the file typechecks and borrow-checks successfully

#### Scenario: A later part mutating a borrowed part rejected
- **WHEN** `fun grow(s: &mut String): Int { *s = s + "!"; return s.length }` and `fun f() { var s = "a"; val t = "$s ${grow(&mut s)}" }` are checked
- **THEN** the borrow checker emits `E5003` at `&mut s`, labelling the first part's borrow of `s` and its later use, where the template is built

### Requirement: Scalar Template Parts Are Read at Their Position
A scalar part MUST be read at its position in the template, so a later part writing the same place, through a mutable borrow, does not change the earlier part's text and is not a borrow conflict.

#### Scenario: A later part writing an earlier scalar part
- **WHEN** `fun bump(r: &mut Int): Int { *r = r + 1; return r }` and `fun f(): String { var n = 1; return "$n ${bump(&mut n)} $n" }` are checked
- **THEN** the file typechecks and borrow-checks successfully, the first part reading `n` before `bump` writes it

### Requirement: Closures That Escape Own Their Captures
A closure whose value may escape MUST own every path it captures (see `ownership`). A value escapes when it is returned from a function, closure or default value, initializes a top-level `val`, is stored in a struct field, an enum payload or a box, is written through a reference or to a field, is assigned to a captured variable, is passed for a generic parameter or an `escaping` parameter, or is captured by value by another closure, also after flowing through locals, nullables and branches.

#### Scenario: Escaping closures own their captures
- **WHEN** `struct Button { val onClick: () -> Int }` and `fun greet(s: &String): Int = 1` are declared, and `fun f(s: String): () -> Int = { greet(s) }`, `fun g(s: String): Button = Button({ greet(s) })`, `fun h(slot: &mut (() -> Int), s: String) { *slot = { greet(s) } }` and `fun m(a: Int, p: () -> Int = { a }): Int = p()` are checked
- **THEN** the file passes `prism check`, and each closure owns what it captures

#### Scenario: A closure bound to a local first
- **WHEN** `struct Button { val onClick: () -> Int }` and `fun greet(s: &String): Int = 1` are declared and `fun f(s: String): Button { val h = { greet(s) }; val k: (() -> Int)? = h; return Button(k ?: { 0 }) }` is checked
- **THEN** the file passes `prism check`, and the closure `{ greet(s) }` owns `s`, because its value reaches the field through `h`, the nullable `k` and the `?:`

#### Scenario: Boxed and generic closures own their captures
- **WHEN** `fun <T> keep(x: T): T = x`, `struct Box<T>(val v: T)` and `fun greet(s: &String): Int = 1` are declared, and `fun f(s: String): Int { val g = keep({ greet(s) }); return g() }`, `fun h(s: String): Int { val b = Heap({ greet(s) }); return 1 }`, `fun k(s: String): Box<() -> Int> = Box({ greet(s) })`, `fun m(): Heap<() -> Int> = Heap({ 2 })` and `fun n(): Int = keep({ 1 })()` are checked
- **THEN** the file passes `prism check`, the closures of `f`, `h` and `k` own `s`, and those of `m` and `n` capture nothing

#### Scenario: A nested closure captured by an escaping one
- **WHEN** `fun greet(s: &String): Int = 1` is declared and `fun f(s: String): () -> Int { val inner = { greet(s) }; return { inner() + 1 } }` is checked
- **THEN** the file passes `prism check`: the returned closure owns `inner`, so `inner` escapes and owns `s`

#### Scenario: A closure passed to an unmarked parameter keeps borrowing
- **WHEN** `fun <T> remember(calc: () -> T): T = calc()`, `fun run(f: () -> Int): Int = f()`, `fun take(s: String) {}` and `fun greet(s: &String): Int = 1` are declared and `fun f(s: String) { run { greet(s) }; remember { greet(s) }; take(s) }` is checked
- **THEN** the file passes `prism check`, because neither closure escapes, so both borrow `s`

#### Scenario: An escaping closure copies the field it reads
- **WHEN** `struct Todo { val id: Int, val title: String }` and `struct Button { val onClick: () -> Int }` are declared and `fun f(t: &Todo): Button = Button({ t.id * 2 })` is checked
- **THEN** the file passes `prism check`, and the closure owns a copy of `t.id`

### Requirement: Capture Modes Are Decided From the Source
The type checker MUST decide which captures a closure owns from the source, flow-insensitively, in time linear in the body: a closure stored in a local binding MUST own its captures when that binding, or a binding it flows into, is used at an escaping position anywhere in its body, whichever closure it holds there. The typed tree MUST record each capture's mode.

#### Scenario: A variable that may escape owns every closure stored in it
- **WHEN** `fun store(f: escaping () -> Int): Int = 1`, `fun take(s: String) {}` and `fun greet(s: &String): Int = 1` are declared and `fun f(s: String): Int { var h = { greet(s) }; h(); h = { 0 }; store(h); take(s); return 1 }` is checked
- **THEN** the borrow checker emits `E5001` at `s` in `take(s)`, with a related location at the closure `{ greet(s) }` labelled "value moved into closure here" and one at `h` in `store(h)` labelled "the closure owns its captures because it is passed to an escaping parameter here"

### Requirement: Closures That Outlive a Captured Binding Own It
A closure stored, directly or through other bindings, in a binding declared outside the block that declares one of its captures MUST own that capture, and MUST keep borrowing its other captures unless its value escapes. The type checker MUST decide this from the blocks the bindings are declared in, whether or not the closure is used after the captured binding's block ends. A closure MUST NOT own a capture for any other reason, so a conflicting use of a borrowed capture stays a borrow error.

#### Scenario: A closure kept past a block
- **WHEN** `fun greet(s: &String): Int = 1` is declared and `fun f(c: Bool): Int { var h: () -> Int = { 0 }; if (c) { val s = "a"; h = { greet(s) } }; return h() }` is checked
- **THEN** the file passes `prism check`, and the closure owns `s`

#### Scenario: Only the outlived capture is owned
- **WHEN** `fun greet(s: &String): Int = 1` is declared and `fun f(): Int { var count = 0; var h: () -> Int = { 0 }; var i = 0; while (i < 3) { val s = "a"; h = { count += 1; greet(s) }; i += 1 }; h(); return count }` is checked
- **THEN** the file passes `prism check`: the closure owns `s`, which ends with each iteration, and borrows `count` mutably

#### Scenario: A closure stored outside a binding's block owns it
- **WHEN** `fun take(s: String) {}` and `fun greet(s: &String): Int = 1` are declared and `fun f(c: Bool): Int { var h: () -> Int = { 0 }; if (c) { val s = "a"; h = { greet(s) }; h(); take(s) }; return 1 }` is checked
- **THEN** the borrow checker emits `E5001` at `s` in `take(s)`, with a related location at the closure labelled "value moved into closure here" and one at the assignment to `h` labelled "the closure is stored here, in a variable that outlives 's'"

#### Scenario: A conflict does not make a closure own its capture
- **WHEN** `fun take(s: String) {}`, `fun greet(s: &String): Int = 1` and `fun run(f: () -> Int): Int = f()` are declared and `fun f(s: String) { val g = { greet(s) }; take(s); run(g) }` is checked
- **THEN** the borrow checker emits `E5005` at `s` in `take(s)`, as it does for any closure that borrows `s`

### Requirement: Escaping Parameters Keep Function Values
A parameter declared `escaping` MUST hold a function value that holds no borrow: inside its function it MAY be stored, returned, boxed, passed to an `escaping` or generic parameter or captured by an escaping closure. Passing a value to it MUST make that value escape. An unmarked function-typed parameter MUST NOT escape, and MUST be rejected with `EscapingClosure` (`E5007`) when it does.

#### Scenario: Storing an escaping parameter
- **WHEN** `struct Button { val label: String, val onClick: () -> Unit }` is declared and `fun button(label: String, onClick: escaping () -> Unit): Button = Button(label, onClick)` and `fun later(f: escaping () -> Int): () -> Int = f` are checked
- **THEN** the file passes `prism check`

#### Scenario: An unmarked parameter cannot escape
- **WHEN** `struct Button { val onClick: () -> Int }` and `fun <T> keep(x: T): T = x` are declared, and `fun k(p: () -> Int): () -> Int = p`, `fun g(p: () -> Int): Button = Button(p)`, `fun h(p: () -> Int): Int = keep(p)()` and `fun m(p: () -> Int): () -> Int = { p() }` are checked
- **THEN** the borrow checker emits `E5007` for each: for `k`, `g` and `h` saying that the parameter `p` cannot escape, and for `m` that a closure that captures the parameter `p` cannot escape, each with help suggesting to declare `p` as `escaping`

#### Scenario: A closure passed to an escaping parameter
- **WHEN** `fun store(f: escaping () -> Int): Int = 1` and `fun greet(s: &String): Int = 1` are declared and `fun f(s: String): Int = store { greet(s) }` is checked
- **THEN** the file passes `prism check`, and the closure owns `s`

### Requirement: Escaping Function Values Hold No Borrows
A value whose type contains a function type MUST NOT escape when it may hold a borrow: a closure owning a reference, a borrowing closure or an unmarked function-typed parameter, or such a parameter itself. The borrow checker MUST reject it with `EscapingClosure` (`E5007`). A closure without captures, or owning only values that hold no borrow, such as copies of paths read through references, MAY escape.

#### Scenario: An escaping closure capturing a reference
- **WHEN** `struct Button { val onClick: () -> Int }` and `fun greet(s: &String): Int = 1` are declared and `fun f(r: &String): () -> Int = { greet(r) }` and `fun g(r: &String): Button = Button({ greet(r) + 1 })` are checked
- **THEN** the borrow checker emits `E5007` for each, saying that a closure that captures the reference `r` cannot escape

#### Scenario: A closure without captures may escape
- **WHEN** `struct Button { val onClick: () -> Int }` and `fun run(f: () -> Int): Int = f()` are declared, and `fun f(): () -> Int = { 1 }`, `fun g(): Button = Button({ 2 })` and `fun h(s: String): Int = run { s.clone(); 3 }` are checked
- **THEN** the file passes `prism check`

#### Scenario: Escaping through an escaping parameter
- **WHEN** `fun store(f: escaping () -> Int): Int = 1` and `fun greet(s: &String): Int = 1` are declared, and `fun f(r: &String): Int = store { greet(r) }` and `fun g(p: () -> Int): Int = store(p)` are checked
- **THEN** the borrow checker emits `E5007` at the closure in `f`, labelled "passed to an escaping parameter here", and at `p` in `g`

#### Scenario: An escaping closure copying through a reference
- **WHEN** `struct Todo { val id: Int, val title: String }` and `struct Button { val onClick: () -> Int }` are declared, and `fun f(r: &Int): () -> Int = { r }`, `fun g(t: &Todo): Button = Button({ t.id + 1 })` and `fun h(t: &Todo): () -> Int = { t.title.length }` are checked
- **THEN** the borrow checker accepts `f` and `g`, whose closures copy an `Int` read through the reference, and emits `E5007` for `h`, whose closure owns the reference `t` because `t.title` is not `Copy`

#### Scenario: Paths that a closure cannot copy keep the reference
- **WHEN** `struct Todo { val id: Int, val title: String }` and `struct Counter { var n: Int }` are declared and `fun f(c: &Counter): () -> Int = { c.n }` and `fun g(t: &mut Todo): () -> Int = { t.id }` are checked
- **THEN** the borrow checker emits `E5007` for each, because `n` is a `var` field read through a reference and `t` is a mutable reference, so each closure owns the reference itself

### Requirement: A Closure Returns No Borrow of What It Owns
In a closure's body, a returned borrow of a capture the closure owns MUST be rejected with `DanglingBorrowReturn` (`E5008`), naming the capture as owned by the closure. A borrow of a capture the closure borrows follows "Function Types Elide by the Same Rules".

#### Scenario: Returning a borrow of an owned capture
- **WHEN** `fun f(s: String): () -> &String = { &s }` is checked
- **THEN** the borrow checker emits `E5008` at `&s` in the closure, saying that it cannot return a borrow of captured `s`, which the closure owns

### Requirement: Calling a Function Value Borrows It
A call of a function value MUST only read it: it MUST NOT move it, and MAY be made through a shared reference or a `val`, any number of times. Passing a function value as an argument or storing it MUST move it.

#### Scenario: Calling a stored handler through a borrow
- **WHEN** `struct Button { val onClick: () -> Int }` is declared and `fun fire(b: &Button): Int = b.onClick() + b.onClick()` and `fun twice(h: escaping () -> Int): Int { val a = h(); return a + h() }` are checked
- **THEN** the file passes `prism check`

### Requirement: Implicit Closure Parameters Borrow and Escape Like Declared Ones
The borrow checker MUST treat a closure's implicit `it` exactly as the declared parameter of `{ it -> ... }`: a reference `it` follows the elision rules of the closure's function type, and an `it` whose parameter is not `escaping` MUST NOT be kept (`E5007`, naming the parameter `it`).

#### Scenario: A closure returning its implicit reference parameter
- **WHEN** `fun app(g: (&Int) -> &Int): Int = 1` is declared and `fun f(): Int = app { it }` and `fun h(): Int { val n = 1; return app { if (it > 0) it else &n } }` are checked
- **THEN** the borrow checker accepts `f` and emits `E5009` at `&n` in `h`, because the closure's result is tied to its parameter `it` only

#### Scenario: An implicit function-typed parameter escapes only when escaping
- **WHEN** `fun keepIt(f: escaping () -> Unit) {}`, `fun register(r: (escaping () -> Unit) -> Unit) {}` and `fun now(r: (() -> Unit) -> Unit) {}` are declared, and `fun f() { register { keepIt(it) } }` and `fun h() { now { keepIt(it) } }` are checked
- **THEN** `f` passes `prism check`, and the borrow checker emits `E5007` for `h`, saying that the parameter `it` cannot escape

### Requirement: Receivers of Function Values Are Borrowed Like Extension Receivers
The receiver of a call of a receiver function value MUST be borrowed as its parameter's type says: in `f(r, a)` as any `&T` or `&mut T` argument (implicitly for a shared receiver, with `&mut` written for a mutable one); in `r.f(a)` as the receiver of a `fun` or `mut fun` extension, looking through `&`, `&mut` and `Heap<T>` layers, a mutable receiver being a mutable place (`E4003` otherwise); and in `f(a)` as a reborrow of the innermost `this`.

#### Scenario: Mutable receivers of function values
- **WHEN** `struct Builder { var size: Int }` is declared and `fun a(f: mut Builder.() -> Unit) { var b = Builder(0); f(&mut b); b.f() }`, `fun c(f: mut Builder.() -> Unit) { val b = Builder(0); b.f() }` and `fun d(f: mut Builder.() -> Unit) { var b = Builder(0); f(b) }` are checked
- **THEN** the type checker accepts `a`, emits `E4003` for `c`, because `b` is a `val`, and emits `E4004` for `d`, because a mutable borrow is written `&mut b`

#### Scenario: A shared receiver may be a temporary
- **WHEN** `struct Scope : Copy {}` and `fun make(): Scope = Scope()` are declared and `fun a(f: Scope.() -> Int): Int = f(Scope()) + make().f()` is checked
- **THEN** the file passes `prism check`, each receiver being a temporary that lives until the end of the statement

### Requirement: Context Arguments Are Shared Borrows
A context argument MUST be a shared borrow of its candidate's referent (the innermost receiver lambda's or the extension's receiver, or the context parameter), held for the call as any shared argument is, so a call needing a context MUST NOT be made while the candidate is mutably borrowed elsewhere.

#### Scenario: A context argument from a mutable receiver
- **WHEN** `struct Modifier : Copy { val fraction: Double }`, `struct Builder { var count: Int }` and `context(b: Builder) fun Modifier.counted(): Int = b.count` are declared and `fun build(f: mut Builder.() -> Int): Int { var b = Builder(1); return b.f() }` and `fun g(): Int = build { count += 1; Modifier(0.0).counted() }` are checked
- **THEN** the file passes `prism check`, the call of `counted` borrowing the lambda's receiver shared after the write through it

### Requirement: Receiver Function Types Elide Like Function Types
A function type with a receiver MUST elide by rules 1, 3 and 4 as every function type does, its receiver counting as an input borrow like any reference parameter, so it MUST tie a returned borrow exactly as the plain function type with the same parameters does. A context parameter MUST count as an input borrow parameter: with a borrowed receiver, rule 2 ties a returned borrow to the receiver only.

#### Scenario: A receiver lambda returning a borrow of its other parameter
- **WHEN** `struct Scope : Copy {}` and `fun pick(f: Scope.(&Int) -> &Int): Int = 1` are declared and `fun a(): Int = pick { k -> k }` and `fun b(): Int = pick { k -> val m = 2; &m }` are checked
- **THEN** the borrow checker accepts `a`, because the result of a `Scope.(&Int) -> &Int` is tied to both of its input borrows, and emits `E5008` at `&m` in `b`

#### Scenario: A context extension returns a borrow of its receiver only
- **WHEN** `struct Team { val lead: String }`, `struct RowScope { val name: String }`, `context(s: RowScope) fun Team.leader(): &String = &lead` and `context(s: RowScope) fun Team.scopeName(): &String = &s.name` are checked
- **THEN** the borrow checker accepts `leader` and emits `E5009` at `&s.name` in `scopeName`, because rule 2 ties the result to the receiver only

### Requirement: Borrows of Remembered Values Hold No Loan
A borrow that `remember` gives MUST hold no loan of any local and MUST be valid until the body that took it ends, as a borrow of a top-level `val` is: no write of a local conflicts with it, and a composable MAY return it under any elision rule. The runtime keeps it valid, since no slot is released before its pass ends.

#### Scenario: A composable returns a remembered borrow
- **WHEN** `compose fun items(): &List<Int> = remember { listOf(1, 2) }` and `compose fun C() { println(items().size) }` are declared and `fun main() { val c = composition { C() } }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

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
A `var` field whose type is neither `Copy` (a type parameter unless bounded by `Copy`) nor a string MUST be guarded. A borrow of a guarded field, or of a place reached through one, MUST hold an access to the guarded fields its path crosses (the innermost of each run with no dereference or element between), exclusive for a mutable borrow or `mut fun` receiver ending at that field and shared otherwise, until its statement ends, or the block of the `val` or `var` it initializes.

#### Scenario: Iterating a field while replacing it through an alias
- **WHEN** `struct Bag { var items: List<String> }` is declared and `fun clear(a: &Bag, b: &Bag) { for (s in a.items) { b.items = listOf() } }` and `fun main() { val bag = Bag(listOf("x")); clear(bag, bag) }` run
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` and the location of `b.items` in the assignment, and the exit status is 101

#### Scenario: A borrow bound to a val holds its access to the block's end
- **WHEN** the `Bag` above is declared and `fun f(a: &Bag, b: &Bag) { val first = &a.items[0]; b.items.add("y"); println(first) }` and `fun main() { val bag = Bag(listOf("x")); f(bag, bag) }` run
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` and the location of the call of `add`, and the exit status is 101

#### Scenario: Accesses end with their statement
- **WHEN** the `Bag` above is declared and `fun f(a: &Bag, b: &Bag) { println(a.items.size); b.items = listOf("y", "z"); println(a.items.size) }` and `fun main() { val bag = Bag(listOf("x")); f(bag, bag) }` run with `--check-allocations`
- **THEN** stdout is `1` and `2`, one per line, and the exit status is 0

### Requirement: Writes of Guarded Fields Are Exclusive Accesses
A write of a guarded field MUST be an exclusive access for the write alone, and a mutable borrow taken through a shared reference of a place reached through a guarded field MUST hold its access to the last guarded field it crosses exclusive. An access that conflicts with a held one, their memory overlapping and one of them exclusive, MUST raise the run-time error `field accessed while borrowed` at the new access. A `var` field of a `Copy` type MUST take no access.

#### Scenario: Writing an element's field while the list is read
- **WHEN** `struct Todo { var title: String }` and `struct Bag { var items: List<Todo> }` are declared and `fun f(a: &Bag, b: &Bag) { for (t in a.items) { b.items[0].title = "y" } }` and `fun main() { val bag = Bag(listOf(Todo("x"))); f(bag, bag); println(bag.items[0].title) }` run with `--check-allocations`
- **THEN** stdout is `y`, and the exit status is 0: the loop only reads the list, and the write replaces a field of an element

#### Scenario: Copy fields take no access
- **WHEN** `struct Counter { var n: Int }` is declared and `fun f(a: &Counter, b: &Counter) { val r = &a.n; b.n = 5; println(r) }` and `fun main() { val c = Counter(1); f(c, c) }` run
- **THEN** stdout is `5`, and the exit status is 0

### Requirement: Writes Inside a Lent Value Do Not Conflict With Its Loan
A shared access to a value MUST NOT conflict with an exclusive access lying within a guarded field the value holds without an indirection between (a hole of the shared access), in either order, since every borrow, write and glue walk into that field takes an access of its own. So anyone with a shared reference to a value reached through a guarded `var` field may write its `var` fields, as in Kotlin, while replacing the value, or a part outside its guarded fields, still conflicts.

#### Scenario: Writing inside a value lent from a guarded field
- **WHEN** `struct Sub { var name: String, var count: Int, var tags: List<String> }`, `struct Model { var sub: Sub, var items: List<String> }`, `fun Sub.rename(n: String) { name = n }`, `fun Sub.tag(t: String) { tags.add(t) }`, `fun Model.addItem(x: String) { items.add(x) }` and `fun rename(s: &Sub, n: String) { s.name = n }` are declared, and `main` renames `m.sub` through both, then calls `edit(m)`, where `fun edit(m: &Model)` calls `m.sub.rename("b")`, `m.sub.tag("t")`, `m.addItem("i")` and `rename(m.sub, m.sub.name + "c")`, sets `m.sub.count = 3` and prints the fields, with `--check-allocations`
- **THEN** stdout is `y` and `bc 3 1 1`, one per line, and the exit status is 0; so are a setter assigned through a guarded field (`h.box.value = "b"` with `var box: Box<String>`) and a method writing fields of a value reached through a share's guarded field

#### Scenario: Replacing a value while it is lent
- **WHEN** `struct Sub { val id: Int, var name: String }`, `struct Model { var sub: Sub }` and `fun swap(s: &Sub, m: &Model) { m.sub = Sub(2, "n"); println(s.name) }` are declared and `fun main() { val m = Model(Sub(1, "a")); swap(m.sub, m) }` runs
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` located at `m.sub` in `swap`, and the exit status is 101: `id` lies outside every guarded field of `Sub`; a write of `s.name` while the caller lends `m.sub.name` too, and `s.tags.add("q")` while the caller lends `m.sub.tags[0]`, fail the same way

#### Scenario: A mutable receiver past a guarded field holds it exclusively
- **WHEN** `struct Sub { var items: List<Int> }`, `struct Model { var sub: Sub }`, `mut fun Sub.shout() { items = listOf(items.size + 1) }` and `fun f(m: &Model) { m.sub.shout() }` are declared and `fun main() { val m = Model(Sub(listOf())); m.sub.shout(); println(m.sub.items[0]); f(m) }` runs
- **THEN** stdout is `1`, then stderr is `IllegalStateException: field accessed while borrowed` located at the read of `items` in `shout`, and the exit status is 101: the receiver, a mutable borrow through a shared reference, holds `sub` exclusively, and the `mut fun`'s own reads of its fields are not told apart from another reference's; a method with a shared receiver writes the same fields

### Requirement: Replacing an Element Takes Its Guarded Field
A write of an element or of a box's contents that owns memory, reached through a shared reference past a guarded field, and a mutable borrow of such a place that is not `Copy`, MUST take an exclusive access to the last guarded field before it: a borrow reaching into that element through the field's value in another body holds an access to the field only. A `Copy` place past the field owns nothing and MUST take an exclusive access to its own memory only.

#### Scenario: Replacing an element while a callee iterates into it
- **WHEN** `struct Bag { var items: List<List<String>> }` is declared and `fun h(xs: &List<List<String>>, b: &Bag) { for (x in xs[0]) { b.items[0] = listOf(); println(x) } }` and `fun main() { val bag = Bag(listOf(listOf("a"))); h(bag.items, bag) }` run
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` and the location of `b.items[0]` in the assignment, and the exit status is 101: the write would free the list the loop walks

### Requirement: Glue Running Prism Code Holds Accesses
Equality glue and clone glue MUST hold a shared access to each guarded field they walk while comparing or cloning it may run Prism code (an `equals` operator, a clone hook, or a function value's captures reaching one), so that the code cannot replace the field under the walk through another reference. A conflict MUST end the program with `field accessed while borrowed`, located at the conflicting access in the code run.

#### Scenario: An equals operator replacing the list it is compared in
- **WHEN** `struct Key { val k: String }`, `struct Box { var items: List<Key> }`, `struct Holder { var boxed: Heap<Box> }`, `val G: Holder` holding two keys, `operator fun Key.equals(other: &Key): Bool { G.boxed.items = listOf(); return k == other.k }` and `fun Box.same(o: &Box): Bool = this == o` are declared and `main` prints `G.boxed.same(o)` for an equal `o`
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` located at `G.boxed.items` in the operator, and the exit status is 101: the operator would free the list being compared, and its own receiver; so does `same(G.boxed, o)` with `var boxed: Box` and `fun same(b: &Box, o: &Box): Bool = b == o`

#### Scenario: A clone hook replacing the list it is cloned from
- **WHEN** `Key` and `Box` above are declared `: Clone`, `Key` with a clone hook that runs `G.boxed.items = listOf()`, and `fun Box.dup(): Box = this.clone()`, and `main` calls `G.boxed.dup()`
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` located at `G.boxed.items` in the hook, and the exit status is 101

### Requirement: A Function Value Called in a Guarded Field Holds an Access
A call of a function value held in a guarded field, or in a place reached through one, MUST hold the shared accesses a borrow of the value would take, from after its arguments are evaluated to the end of the call when its result holds no borrow.

#### Scenario: Replacing a closure while it runs
- **WHEN** `struct H { var f: () -> Unit }` and `val G: H = H({ println("a") })` are declared and `fun main() { val s = "x" + "y"; G.f = { G.f = { println("b") }; println(s) }; G.f() }` runs
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` and the location of `G.f` in the closure's assignment, and the exit status is 101: the write would free the closure running, and `s` with it

### Requirement: A Replaced Value Is Dropped After the Write
A write of a value reached through a reference MUST store the new value before the old one is dropped, so that a drop hook reaching the place through another reference sees the new value, and clearing a list MUST empty it before its elements are dropped. An access the write holds lasts through the drop, so a hook borrowing the field being written ends the program with `field accessed while borrowed`.

#### Scenario: A drop hook during a write sees the new value
- **WHEN** `struct B { val n: Int }` has a drop hook printing `Global.inner.c.x`, `struct Inner { val c: Heap<C>, val b: Heap<B>? }` with `struct C { val x: Int }`, `struct Holder { var inner: Inner }` and `val Global: Holder = Holder(Inner(Heap(C(1)), Heap(B(1))))` are declared and `main` runs `Global.inner = Inner(Heap(C(2)), null)` and prints `Global.inner.c.x` with `--check-allocations`
- **THEN** stdout is `2` and `2`, one per line, and the exit status is 0

#### Scenario: A drop hook during a clear sees an empty list
- **WHEN** `struct Item { val c: Heap<C> }`, `struct Bag { var items: List<Item> }` and `val Global: Bag` holding two items are declared, `C`'s drop hook prints `Global.items[0].c.x`, and `main` runs `Global.items.clear()`
- **THEN** stderr is `IndexOutOfBoundsException: Index 0 out of bounds for length 0` and the location of the hook's read, and the exit status is 101: the hook finds no element, never a dropped one

### Requirement: Returned Borrows Hand Their Accesses to the Caller
A function, extension, closure or composable whose result type can hold a borrow (a reference, or a keeper such as a composition) MUST return with the accesses it still holds at its return left held, and its caller MUST end them where the call's temporary scope ends: the end of the statement holding the call, or the block of the binding the call initializes when that binding can hold a borrow. A function whose result holds no borrow MUST end its accesses before it returns.

#### Scenario: A getter lends a guarded field
- **WHEN** `struct Bag { var items: List<String> }`, `fun Bag.first(): &String = &items[0]` and `fun main() { val bag = Bag(listOf("x")); println(bag.first()); bag.items = listOf("y"); println(bag.first()) }` run with `--check-allocations`
- **THEN** stdout is `x` and `y`, one per line, and the exit status is 0

#### Scenario: A returned borrow keeps its access in the caller
- **WHEN** the `Bag` and `first` above are declared and `fun f(a: &Bag, b: &Bag) { val s = a.first(); b.items = listOf(); println(s) }` and `fun main() { val bag = Bag(listOf("x")); f(bag, bag) }` run
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` and the location of `b.items`, and the exit status is 101

#### Scenario: A receiver reached through a guarded field holds its access with the result
- **WHEN** `struct Box { var items: List<String> }`, `val Box.first: &List<String> get() = &items` and `struct M { var b: Box }` are declared and `fun g(a: &M) { val v = &a.b.first; println(v.size) }`, `fun h(a: &M) { val v = a.b.first; println(v.size) }` and `fun main() { val m = M(Box(listOf("a"))); g(m); h(m) }` run with `--check-allocations`
- **THEN** stdout is `1` and `1`, one per line, and the exit status is 0: the access to `b` the receiver's borrow takes lasts as long as `v`, which may borrow it

#### Scenario: A returned composition keeps its content's accesses in the caller
- **WHEN** `struct Bag { var items: List<String> }`, `fun build(b: &Bag): Composition { val first = &b.items[0]; return composition { println(first) } }` and `fun reset(b: &Bag) { b.items = listOf("y") }` are declared and `fun main() { val bag = Bag(listOf("x")); val c = build(bag); reset(bag) }` runs with `--check-allocations`
- **THEN** stdout is `x`, stderr is `IllegalStateException: field accessed while borrowed` and the location of `b.items` in `reset`, and the exit status is 101: the composition holds a borrow through `items`, so `build` leaves its access held for the block of `c`, rather than freeing the element the composition shows

### Requirement: Copy Reads and Assigned Values End Their Accesses Early
A borrow of a guarded field, or a returned borrow holding accesses, that is used only to copy a `Copy` value out MUST hold its accesses only until the copy is made. An assignment MUST evaluate its value, then, when the value's type holds no borrow, end the accesses taken while evaluating it, and then write its target. Likewise, a call argument whose type holds no borrow MUST end the accesses taken while evaluating it before the call.

#### Scenario: Replacing a field with a value computed from it
- **WHEN** `struct Bag { var items: List<Int> }` is declared and `fun main() { val bag = Bag(listOf(1, 2, 3)); val r = &bag; r.items = r.items.map { it * 2 }; println(r.items[2]) }` runs with `--check-allocations`, with `/prism/collections` imported
- **THEN** stdout is `6`, and the exit status is 0

#### Scenario: A copied element does not hold its access
- **WHEN** `struct Bag { var items: List<Int> }` is declared and `fun f(a: &Bag, b: &Bag) { val n: Int = a.items[0]; b.items = listOf(n + 1); println(b.items[0]) }` and `fun main() { val bag = Bag(listOf(1)); f(bag, bag) }` run with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

#### Scenario: An argument computed from the field it is passed to write
- **WHEN** `struct Sub { var name: String }`, `struct Model { var sub: Sub }` and `fun Sub.rename(n: String) { name = n }` are declared and `fun main() { val m = Model(Sub("a")); m.sub.rename(m.sub.name + "!"); m.sub.rename("${m.sub.name.length}"); println(m.sub.name) }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0

#### Scenario: An argument computed from a returned borrow
- **WHEN** `struct Cells { var items: List<String> }`, `fun Cells.first(): &String = &items[0]` and `fun Cells.replaceFirst(value: String) { items[0] = value }` are declared and `fun main() { val c = Cells(listOf("a")); c.replaceFirst(c.first() + "!"); println(c.first()) }` runs with `--check-allocations`
- **THEN** stdout is `a!`, and the exit status is 0: the access `first` hands over ends with the argument, before `replaceFirst` writes the element it lent

### Requirement: A Borrow of a Guarded Field Cannot Outlive Its Access
A borrow of a guarded field, or a reference derived from one, used after the scope of its access ended MUST be rejected by the borrow checker with `E5006`, saying that the borrow outlives the field's access and labelling the end of the statement or block that ends it. Conflicts between a write or mutable borrow of a `var` field through a shared reference and a live borrow of an overlapping place in the same body MUST be rejected statically (`E5003`, `E5004`).

#### Scenario: A borrow kept past its statement rejected
- **WHEN** `struct Bag { var items: List<String> }` is declared and `fun f(a: &Bag): Int { var first: &String = &"z"; if (a.items.size > 0) { first = &a.items[0] }; return first.length }` is checked
- **THEN** the borrow checker emits `E5006`, saying that a borrow of the field `items` outlives its access, labelling the end of the statement `first = &a.items[0]` and the later use `first.length`

#### Scenario: Reading a state held in a var field
- **WHEN** `struct M { var s: MutableState<List<String>> }` is declared and `fun f(a: &M) { for (x in a.s.value) { println(x) } }`, `fun g(a: &M) { val v = &a.s.value; println(v.size) }` and `fun main() { val m = M(mutableStateOf(listOf("a"))); f(m); g(m) }` run with `--check-allocations`, with `/prism/compose/runtime` imported
- **THEN** stdout is `a` and `1`, one per line, and the exit status is 0: the access to `s` the getter's receiver takes lasts as long as the value it lends

#### Scenario: A conflict in one body is a compile error
- **WHEN** `struct Bag { var items: List<String> }` and `fun greet(s: &String) {}` are declared and `fun f(r: &Bag) { val s = &r.items[0]; r.items = listOf(); greet(s) }` is checked
- **THEN** the borrow checker emits `E5004` at `r.items` in the assignment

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
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` located at `b.items`, and the exit status is 101

#### Scenario: A share replaced while its contents are borrowed
- **WHEN** `struct Todo { var title: String }`, `struct Holder { var current: Rc<Todo> }` and `fun show(t: &Todo, h: &Holder) { h.current = Rc(Todo("other")); println(t.title) }` are declared and `fun main() { val h = Holder(Rc(Todo("first"))); show(h.current, h) }` runs with `--check-allocations`
- **THEN** stderr is `IllegalStateException: field accessed while borrowed` located at `h.current` in `show`, and the exit status is 101

### Requirement: Arguments of Composables Outlive Them
Every reference argument of a call of a composable or composable function value, receiver and context included, MUST outlive the callee's group: a durable place, a place reached through an `Rc` the composition keeps a share of, or a value moved into the composition. A callee MAY keep its shared-reference parameters, capture them in closures the composition keeps, pass them on and read them in a restart. A `&mut` parameter MUST be used during the call only.

#### Scenario: A row toggles the item it was given
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `fun Todo.toggle() { done = !done }`, `compose fun Check(onToggle: &() -> Unit) { onToggle() }` and `compose fun Row(todo: &Todo) { Check(onToggle = { todo.toggle() }) }` are declared and `fun main() { val c = composition { val t = remember { Todo(1, false) }; Row(t); println(t.done) } }` runs with `--check-allocations`
- **THEN** stdout is `true`, and the exit status is 0: the callback captures a pointer to the row's `todo`

#### Scenario: One callback given to several children
- **WHEN** `compose fun Button(onClick: &() -> Unit) { onClick() }` and `compose fun Picker(onSelect: &(Int) -> Unit) { for (n in 1..3) { Button(onClick = { onSelect(n) }) }; Button(onClick = { onSelect(0) }) }` are declared and `fun main() { val c = composition { Picker { println("picked $it") } } }` runs with `--check-allocations`
- **THEN** stdout is `picked 1`, `picked 2`, `picked 3` and `picked 0`, one per line, and the exit status is 0

### Requirement: Durable Places
A place MUST be durable when its root is a remembered value, an observable read, a top-level value, a shared-reference parameter of the enclosing composable or lambda, or a lambda's capture of a durable place, and each step is a `val` field, a dereference, a list element or box contents, through `val` reference locals too. A `var` field, a borrow a call returns other than an observable read, a `var` or owned local and a `&mut` parameter MUST NOT be durable, nor what they reach.

#### Scenario: Durable arguments
- **WHEN** `struct Item { val id: Int, val title: String }`, `struct Catalog { val items: List<Item> }`, `val Default: Item = Item(0, "none")` and `compose fun Show(i: &Item) { }` are declared and `compose fun Screen(c: &Catalog) { val kept = remember { Item(1, "a") }; Show(kept); Show(Default); Show(c.items[0]); for (i in c.items) { Show(i) }; val first = &c.items[0]; Show(first) }` is checked
- **THEN** the file typechecks: every argument is durable and passed as a pointer

### Requirement: Captures of a Composition's Content Are Durable
In the content of a composition (a closure given to `composition`, `setContent` or `runApp`) and in composable lambdas it encloses, a capture of the content MUST be a durable root, there only (outside the content the captured local keeps its own durability): what it owns belongs to the composition, and what it borrows stays borrowed while the composition is used (references, "Compositions Hold the Borrows of Their Content").

#### Scenario: Root content passes what it captures
- **WHEN** `struct Item { val id: Int, val title: String }` and `compose fun Show(i: &Item, t: &MutableState<Int>) { println("${i.title} ${t.value}") }` are declared and `fun main() { val item = Item(1, "a" + "b"); val t = mutableStateOf(0); val c = composition { Show(item, t) }; t.value = 1; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `ab 0`, `ab 1` and `true`, one per line, and the exit status is 0

#### Scenario: A composable's own local captured by a composition's content is still moved
- **WHEN** `compose fun Show(s: &String) { println(s) }` and `compose fun Hook(onCall: &() -> Unit) { }` are declared and `compose fun A(n: Int) { val s = "number $n"; Show(s); Hook(onCall = { val c = composition { println(s) } }) }` is composed by `fun main() { val c = composition { A(3) } }` under `--check-allocations`
- **THEN** stdout is `number 3` and the exit status is 0: `Show` is given a reference to the string, which stays usable; with `val s = listOf(n)`, `Show(s: &List<Int>)` and the content printing `s.size`, the borrow checker emits `E5001` at `s` in the content: `s` is durable inside the content only, so `Show(s)` moves it into the composition

### Requirement: Arguments Reached Through an Rc Keep a Share
A reference argument that is not durable, but whose path dereferences an `Rc` after its last step that is not durable and is durable from there on, MUST be passed as the contents of a share the composition keeps for the call: the group open at the call MUST keep a share of that `Rc` until the call runs again with another one, released at the end of that pass, and keep the same share when the call runs again with a share of the same allocation.

#### Scenario: Rows given shared items of a state's list
- **WHEN** `struct Todo { val id: Int, val title: String }`, `compose fun Row(t: &Todo) { println("row ${t.title}") }` and `compose fun Rows(items: &SnapshotStateList<Rc<Todo>>) { for (t in items) { key(t.id) { Row(t) } } }` are declared and `fun main() { val items = mutableStateListOf(Rc(Todo(1, "a")), Rc(Todo(2, "b"))); val c = composition { Rows(items) }; items.add(Rc(Todo(3, "c"))); println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `row a`, `row b`, `row c` and `true`, one per line, and the exit status is 0: the first two rows keep their shares and skip, and only the new one runs

### Requirement: Temporaries and Owned Locals Are Moved Into the Composition
A reference argument of a composable call that is not a place, or that is a whole owned local or by-value parameter of the caller, MUST be moved into the composition at the call (copied when `Copy`, and given another reference when a string, which leaves the local usable) and kept by the group open at the call until the call runs again, the replaced value released at the end of that pass. A later use of a moved local, which is never a string, MUST be `E5001`, with a note that a composable keeps what it is given and help suggesting `remember` or `.clone()`.

#### Scenario: A template and a local given to a composable
- **WHEN** `compose fun Label(s: &String) { println(s) }` is declared and `fun main() { val c = composition { val n = 2; Label("count $n"); val label = "x" + "y"; Label(label) } }` runs with `--check-allocations`
- **THEN** stdout is `count 2` and `xy`, one per line, and the exit status is 0

#### Scenario: A local used after a composable kept it
- **WHEN** `compose fun Label(s: &String) { println(s) }` is declared and `compose fun Two() { val label = "x" + "y"; Label(label); Label(label) }` is composed by `fun main() { val c = composition { Two() } }` under `--check-allocations`
- **THEN** stdout is `xy` and `xy`, one per line, and the exit status is 0; with `val label = listOf(1, 2)` and `Label(s: &List<Int>)`, the borrow checker emits `E5001` at the second `label`, with a note that a composable keeps what it is given and help suggesting `remember { ... }`

### Requirement: Arguments That Do Not Outlive a Composable Are Rejected
A reference argument of a composable call that is not a string ("Strings Given to Composables Are Never Rejected"), is not durable, not reached through an `Rc` after its last step that is not durable, and not moved MUST be rejected with `E4037`, naming the parameter and the composable, labelling the step that is not durable, with help naming the fixes that apply (for a `var` field, first a `val` field holding a `MutableState`; then an `Rc`, the containing object, a copy or a clone, or `remember`), in one snippet when that step starts at the argument.

#### Scenario: An element of a state's list rejected
- **WHEN** `struct Todo { val id: Int, val title: String }` and `compose fun Row(t: &Todo) { }` are declared and `compose fun Rows(items: &SnapshotStateList<Todo>) { for (t in items) { Row(t) } }` is checked
- **THEN** the type checker emits `E4037` at `t` in `Row(t)`, saying that the argument for `t` may not outlive `Row`, labelling the borrow returned by `next`, with help suggesting `List<Rc<T>>` or passing the object that holds it, and no clone, since `Todo` is not `Clone`: a state list changes in place

#### Scenario: A var field and a field of a local rejected
- **WHEN** `struct Box { var title: String, val name: String }` and `compose fun Label(s: &String) { println(s) }` are declared, `compose fun A(b: &Box) { Label(b.title) }` and `compose fun B() { val b = Box("a", "b"); Label(b.name) }` are composed by `fun main() { val box = Box("a", "b"); val c = composition { A(box); B() } }` under `--check-allocations`
- **THEN** stdout is `a` and `b`, one per line, and the exit status is 0: a string is never rejected; with `List<Int>` in place of `String` (`Label(s: &List<Int>)`, `Box(listOf(1), listOf(2))`), the type checker emits `E4037` in `A`, labelling the `var` field `title`, and in `B`, labelling the owned local `b`, each with help suggesting a clone (`b.title.clone()`) or remembering the value

#### Scenario: A model's var field shown in a Text
- **WHEN** `struct Profile { var name: String = "Ada" }` is declared and `compose fun Screen() { val profile = remember { Profile() }; Text(profile.name) }` is shown by `runApp(width = 200, height = 100) { Screen() }` in a headless run whose script dumps
- **THEN** the dump shows the text `"Ada"`, and the exit status is 0: the composition keeps a reference to the string the `var` field holds

### Requirement: Closures Kept by the Composition Capture What Outlives Them
A function value given to a function-reference parameter of a composable, and a closure literal in a composable body given to one of any callee, MUST be kept by the composition, capturing each path by the first rule that applies: a `Copy` path of `val` fields by copy, a durable place by pointer, a path reaching an `Rc` after its last non-durable step by share, an owned local by move; a `var` local MUST be `E4028`, anything else `E4037`.

#### Scenario: What a row's callbacks capture
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `struct TodoList { val items: SnapshotStateList<Rc<Todo>> }`, `fun TodoList.remove(id: Int) { }`, `compose fun Button(onClick: &() -> Unit) { }` and `compose fun Screen(list: &TodoList) { for (todo in list.items) { Button(onClick = { list.remove(todo.id) }); Button(onClick = { todo.done = true }) } }` are checked
- **THEN** the file typechecks: the first closure captures a pointer to `list` and a copy of `todo.id`, and the second a share of the `Rc` `todo` names

#### Scenario: A closure capturing an element of a state's list rejected
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `compose fun Button(onClick: &() -> Unit) { }` and `compose fun Screen(items: &SnapshotStateList<Todo>) { for (todo in items) { Button(onClick = { todo.done = true }) } }` are checked
- **THEN** the type checker emits `E4037` at the capture of `todo`, saying that it may not outlive the composition, labelling the borrow returned by `next`, with help suggesting `List<Rc<T>>`

#### Scenario: A modifier's callback in a composable body is kept
- **WHEN** `struct Model { var n: Int }`, `fun Model.inc() { n += 1 }` and `compose fun Card(model: &Model) { Box(modifier = Modifier.size(20.dp).clickable { model.inc() }) { } }` are checked, importing the toolkit
- **THEN** the file typechecks: the closure given to the plain function `clickable` is kept by `Card`'s group and captures a pointer to `model`

### Requirement: The Composition Keeps No Unmarked Function-Typed Parameter
A value the composition keeps for a call, a closure kept as above or a value moved into the composition for a reference argument, MUST NOT hold an unmarked by-value parameter of function type, or of a nullable function type, of the enclosing function or lambda: given whole, captured by the kept closure, or reached through locals and closures that took it. Such a parameter may hold a closure whose environment is in its caller's frame ("Escaping Parameters Keep Function Values"), which ends with the call, while the composition calls what it keeps after the call returns. It MUST be rejected with `EscapingClosure` (`E5007`) at the kept value, labelling the capture that holds the parameter and the parameter, with a note that the composition keeps the value after the call and help to declare the parameter as a function reference (`onPick: &() -> Unit`, `(&() -> Unit)?` for a nullable one), which the caller's composition keeps. A function reference parameter and an `escaping` one MAY be kept, and an unmarked one MAY be called, passed on by value and captured by closures that are not kept.

#### Scenario: A callback parameter kept by the composition rejected
- **WHEN** `compose fun Row(onPick: () -> Unit) { Button(onClick = { onPick() }) { Text("x") } }` and `compose fun Screen() { val labels = remember { mutableStateOf(0) }; Column { Text("${labels.value}"); Row { labels.value = 5 } } }` are declared and `fun main() { runApp(width = 400, height = 300) { Screen() } }` runs headless under `--check-allocations` with the script `click 20 30` twice, importing the toolkit; and in other forms `Row` gives `onPick` whole to `Button`, to a composable taking `&() -> Unit`, through a local or a local closure, to `Modifier.clickable { onPick() }` or `SideEffect { onPick() }`, takes `(() -> Unit)?`, or forwards it by value through two composables to one that keeps it, or a composable's `content: @Composable () -> Unit` is given to a composable taking `&@Composable () -> Unit` that restarts alone, and `Row` is called in a branch, a `key`, a loop or a composable that restarts alone or is skipped
- **THEN** the program does not compile, and the exit status is 1: the borrow checker emits `E5007` at the kept value (the closure, or the parameter given whole), labelling the capture of `onPick` and the parameter, with help to declare it as `onPick: &() -> Unit`; before, the click called a closure whose environment was in `Screen`'s ended frame

#### Scenario: A callback parameter called during the call runs
- **WHEN** `compose fun Row(onPick: () -> Unit) { onPick(); Button(onClick = { println("pressed") }) { Text("pick") } }` is called as `Row { println("pick $s") }` by a screen holding `val s = "a" + "b"`, in a headless app under `--check-allocations` whose script clicks `"pick"`, then a button that recomposes the screen, then `"pick"` again
- **THEN** stdout is `pick ab`, `pressed`, `pick ab` and `pressed`, one per line, and the exit status is 0: the parameter is called while its caller's frame is live, and nothing keeps it

#### Scenario: A callback declared as a function reference is kept
- **WHEN** the program of "A callback parameter kept by the composition rejected" declares `compose fun Row(onPick: &() -> Unit)`, and its script clicks `"x"`, dumps, and clicks `"x"` again
- **THEN** the dump shows the text `5`, and the exit status is 0: the caller's group keeps the closure, which captures a pointer to the remembered state

### Requirement: Values Built From Callbacks Hold Them
A call returning a keeper (a `@Keeper` struct: `Composition`, `Modifier`) MUST hold the borrows of every argument that is or holds a reference, receiver included, by the callee's signature. Such a keeper MUST be checked as any value holding borrows (`E5006`, `E5008`); stored in a field, payload, box, list, state or top-level value, or given to a generic or `escaping` parameter, it MUST be `E5007`; given to a composable, its borrows MUST be durable (`E4037`).

#### Scenario: A remembered modifier with a callback rejected
- **WHEN** `compose fun A() { val c = remember { mutableStateOf(0) }; val m = remember { Modifier.clickable { c.value += 1 } } }` and `compose fun B(onClick: &() -> Unit) { val m = remember { Modifier.clickable(onClick = onClick) } }` are checked, importing the toolkit
- **THEN** the borrow checker emits `E5008` in `A`, the calculation returning a borrow of its own closure, and `E5007` in `B`, a modifier holding a borrow given to `remember`'s result

#### Scenario: A helper forwarding a callback into a modifier
- **WHEN** `fun Modifier.selectable(onSelect: &() -> Unit): Modifier = clickable(onClick = onSelect)` and `fun Modifier.wrapped(onSelect: &() -> Unit): Modifier = clickable { onSelect() }` are checked, importing the toolkit
- **THEN** the borrow checker accepts `selectable`, whose result is tied to `onSelect`, and emits `E5008` for `wrapped`, which returns a borrow of its own closure

### Requirement: Keepers Given by Reference or Captured Hold Durable Borrows
A keeper given to a reference parameter of a composable, or taken by a closure the composition keeps, MUST hold durable borrows only (`E4037` otherwise), as one given by value. A keeper local given by reference MUST be moved into the composition, never lent from the frame.

#### Scenario: A modifier given by reference is moved into the composition
- **WHEN** `compose fun Card(m: &Modifier, t: &MutableState<Int>) { println("card ${t.value}"); Box(modifier = m) { } }` and `compose fun Screen() { val t = remember { mutableStateOf(0) }; val m = Modifier.size(50.dp).padding(3.dp); Card(m, t); Box(modifier = Modifier.size(20.dp).clickable { t.value += 1 }) { } }` run headless through `runApp { Screen() }` under `--check-allocations`, with the script `click 10 10` and `dump tree`
- **THEN** stdout is `card 0`, `card 1` and a tree whose first box shows `size(50x50) padding(3)`, and the exit status is 0: the local `m` is moved into the composition, so `Card` restarted alone reads the kept modifier, not the screen's ended frame

#### Scenario: A modifier holding a local's callback rejected
- **WHEN** `compose fun Card(m: &Modifier) { Box(modifier = m) { } }` and `compose fun Show(onShow: &() -> Modifier) { Box(modifier = onShow()) { } }` are declared and `compose fun A(n: Int) { val text = "t $n"; val cb = { println(text) }; Card(Modifier.clickable(onClick = cb)) }` and `compose fun B(n: Int) { val text = "t $n"; val cb = { println(text) }; val m = Modifier.clickable(onClick = cb); Show(onShow = { m }) }` are checked, importing the toolkit
- **THEN** the type checker emits `E4037` in `A` at the modifier given to `Card` and in `B` at the capture of `m`, each labelling the local `cb`, with help to write the callback in the call that makes the modifier or take it as a function reference parameter

### Requirement: Keepers Made Through Function Values Hold What They Borrow
A keeper returned by a call of a function value, or by a call given a function value by value, MUST hold what that function value borrows; given to a composable, those borrows MUST be durable (`E4037`).

#### Scenario: A modifier made through a function value rejected
- **WHEN** `fun make(f: () -> Modifier): Modifier = f()` is declared and `compose fun A(n: Int) { val text = "t $n"; val cb = { println(text) }; val f: () -> Modifier = { Modifier.clickable(onClick = cb) }; Box(modifier = f()) { } }` and `compose fun B(n: Int) { val text = "t $n"; val cb = { println(text) }; Box(modifier = make { Modifier.clickable(onClick = cb) }) { } }` are checked, importing the toolkit
- **THEN** the type checker emits `E4037` at the modifier of each `Box`, labelling the local `f` in `A` and the capture of `cb` in `B`, locals of the composable that end with its call

### Requirement: Compositions Hold the Borrows of Their Content
A closure given to a by-value function parameter of a `@DrivesComposition` function MUST own its environment and MAY hold borrows, which the keeper the call returns or writes through MUST hold, checked as any borrow (`E5003`, `E5005`, `E5006`, `E5008`). A keeper holding borrows stored in a field, payload, box, list, state or top-level value, or passed to a generic or `escaping` parameter, MUST be `E5007`.

#### Scenario: A composition keeps its state borrowed
- **WHEN** `compose fun Screen(s: &MutableState<Int>) { println(s.value) }` and `fun consume(s: MutableState<Int>) {}` are declared and `fun main() { val s = mutableStateOf(0); val c = composition { Screen(s) }; consume(s); c.recompose() }` is checked
- **THEN** the borrow checker emits `E5005` at `s` in `consume(s)`, labelling the content's borrow of `s` and the later use of `c`

#### Scenario: A composition returned with the content it was given
- **WHEN** `fun show(): Composition = composition { println("shown") }` and `fun watch(s: &MutableState<Int>): Composition = composition { println(s.value) }` are declared and `fun main() { val c = show(); println(c.recompose()); val s = mutableStateOf(1); val w = watch(s); s.value = 2; println(w.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `shown`, `false`, `1`, `2` and `true`, one per line, and the exit status is 0

#### Scenario: New content holding borrows given to a composition in a local
- **WHEN** `compose fun Show(s: &String) { println(s) }` is declared and `fun main() { val a = "x" + "y"; val b = "z" + "w"; val c = composition { Show(a) }; c.setContent { Show(b) }; println(c.recompose()) }` runs with `--check-allocations`
- **THEN** stdout is `xy`, `zw` and `false`, one per line, and the exit status is 0: the composition in a local holds the borrows of both contents

#### Scenario: Storing a composition that holds borrows rejected
- **WHEN** `struct App { val c: Composition }` is declared and `fun main() { val s = mutableStateOf(0); val app = App(composition { println(s.value) }) }` is checked
- **THEN** the borrow checker emits `E5007` at the composition stored in `App`, saying that a composition holding borrows of its content cannot be stored there

### Requirement: Observable Reads Are Durable
The result of a call of a function or getter annotated `@ObservableRead` (standard-library, "Observable Reads") MUST be a durable root for composable arguments and the captures of kept closures, whatever its receiver, with the steps below it classified as for any durable place. A borrow returned by any other call MUST stay not durable (`E4037`).

#### Scenario: A getter without the annotation rejected
- **WHEN** `struct Box { var title: String }`, `fun Box.name(): &String = &title` and `compose fun Label(s: &String) { println(s) }` are declared and `compose fun A(b: &Box, s: &MutableState<String>) { Label(s.value); Label(b.name()) }` is composed by `fun main() { val b = Box("t"); val s = mutableStateOf("v"); val c = composition { A(b, s) } }` under `--check-allocations`
- **THEN** stdout is `v` and `t`, one per line, and the exit status is 0: a string returned by a getter is kept by the composition; with `List<Int>` in place of `String`, the type checker accepts `Label(s.value)` and emits `E4037` at `b.name()`, labelling a borrow returned by `name`

#### Scenario: An element of a state's value given to a composable
- **WHEN** `struct Todo { val id: Int, var done: Bool }`, `compose fun Row(t: &Todo) { }` and `compose fun Button(onClick: &() -> Unit) { }` are declared and `compose fun Rows(items: &MutableState<List<Todo>>) { for (t in items.value) { Row(t); Button(onClick = { t.done = true }) } }` is checked
- **THEN** the file typechecks: the state's value is an observable read, its elements durable, so `Row` is given a pointer and the closure captures one

### Requirement: Borrows of Narrowed Paths
A narrowed path MUST be lent as the place it is: an implicit borrow at an argument or a receiver, or a written `&`, is a shared borrow of the nullable's payload, which conflicts with a write to the nullable while it is used, as a borrow of a field does. `&mut` of a narrowed path MUST borrow the declared nullable and end its facts (`type-system`, "Writes Through a Local End Its Facts"). A narrowed path through a `var` field does not exist, so no field guard is involved.

#### Scenario: A borrow of a narrowed local conflicts with its assignment
- **WHEN** `fun len(s: &String): Int = s.length` and `fun f(a: String?): Int { var s = a; if (s == null) return 0; val r = &s; s = null; return len(r) }` are checked
- **THEN** `r` has type `&String`, and the borrow checker emits `E5004` for the assignment of `s`, labelling the borrow `&s` and its later use

#### Scenario: A mutable borrow takes the declared type
- **WHEN** `fun clear(s: &mut String?) { *s = null }` and `fun f(a: String?): Int { var s = a; if (s == null) return 0; clear(&mut s); return s.length }` are checked
- **THEN** `&mut s` has type `&mut String?`, and the type checker emits `E4006` for `s.length`

### Requirement: An Object Is Read Through Any Reference to It
Every rule under which an `Rc<T>` reads like a shared reference MUST hold for a class value and its object: property reads, member calls, safe navigation, `when` subjects and template parts look through it, behind any `&` layers. A `&Todo` MUST be a reference to a place that holds a class value: where a value of class type is expected, reading it MUST give another reference to the object.

#### Scenario: Writing through a val binding and a reference
- **WHEN** `class Todo(val id: Int) { var done: Boolean = false }`, `fun mark(t: &Todo) { t.done = true }` and `fun keep(t: &Todo): Todo = t` are declared and `fun main() { val t = Todo(1); mark(t); val u = keep(t); println(t.done); println(u == t) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `true`, one per line, and the exit status is 0

### Requirement: Var Properties Are Writable Through Any Reference
A `var` property MUST be writable through a class value however it is held: a `val` binding, a parameter, a `&Todo`, a property of another object. A `val` property MUST NOT be writable outside its initialization (`E4003`).

#### Scenario: A val property written after construction
- **WHEN** `class Todo(val id: Int)` and `fun f(t: Todo) { t.id = 2 }` are checked
- **THEN** the type checker emits `E4003`, saying that `id` is a `val` property

### Requirement: Reading a Var Property of Class Type Holds No Access
A read of a `var` property, a list element or a top-level value of class type where a value is expected MUST end its access with the read. Where a place expression continues after one (`holder.current.title`), the object MUST be held by a temporary reference until the end of the statement, or of the block of a `val` binding a borrow of what follows, and the rest of the path MUST be read from it. A `val` property of class type MUST be read in place.

#### Scenario: A callee replaces the object its argument was read through
- **WHEN** `class Todo(var title: String)`, `class Holder(var current: Todo)` and `fun show(s: &String, h: Holder) { h.current = Todo("other"); println(s) }` are declared and `fun main() { val h = Holder(Todo("first")); show(h.current.title, h); println(h.current.title) }` runs with `--check-allocations`
- **THEN** stdout is `first` and `other`, one per line, and the exit status is 0: the first object lives until the statement ends, and no field is reported accessed while borrowed

#### Scenario: A method replaces the property it was called through
- **WHEN** `class Node(val id: Int) { fun replaceIn(h: Holder): Int { h.current = Node(id + 1); return id } }` and `class Holder(var current: Node)` are declared and `fun main() { val h = Holder(Node(1)); println(h.current.replaceIn(h)); println(h.current.id) }` runs with `--check-allocations`
- **THEN** stdout is `1` and `2`, one per line, and the exit status is 0

#### Scenario: The same shape with a share written by hand still conflicts
- **WHEN** `struct Todo { var title: String }`, `struct Holder { var current: Rc<Todo> }` and `fun show(t: &Todo, h: &Holder) { h.current = Rc(Todo("other")); println(t.title) }` are declared and `fun main() { val h = Holder(Rc(Todo("first"))); show(h.current, h) }` runs
- **THEN** stderr is `IllegalStateException: field accessed while borrowed`, as before: the rule is for class values

### Requirement: A Borrow Locks the Reference, Not the Object
A borrow of a place that holds a class value, or of a path through a class value, MUST conflict only with assigning the place that holds the reference. It MUST NOT make an assignment to a property of the object an error, whichever reference the assignment goes through: a guarded property is protected by its run-time access and a `val` property by never being assigned. Borrows through an `Rc<T>` MUST conflict as before.

#### Scenario: A local lambda sees a property written after it was made
- **WHEN** `class Counter { var count: Int = 0; var name: String = "a" }` is declared and `fun main() { val c = Counter(); val show = { println("${c.count} ${c.name}") }; c.count = 3; c.name = "b"; show() }` runs with `--check-allocations`
- **THEN** stdout is `3 b`, and the exit status is 0: neither assignment is rejected as an assignment to a borrowed value

#### Scenario: The variable that holds a borrowed object is not reassigned
- **WHEN** `class Counter { var count: Int = 0 }` is declared and `fun f(): Int { var c = Counter(); val read = { c.count }; c = Counter(); return read() }` is checked
- **THEN** the borrow checker emits `E5004` at `c = Counter()`: the closure borrows the variable `c`

#### Scenario: The same write through a share written by hand is still rejected
- **WHEN** `struct Counter { var n: Int }` is declared and `fun main() { val c = Rc(Counter(1)); val show = { println(c.n) }; c.n = 3; show() }` is checked
- **THEN** the borrow checker emits `E5004` at `c.n = 3`, as before

### Requirement: Val Properties Are Durable Steps
In the rules for durable places, a `val` property of an object MUST count as a `val` field and a class value as a dereference; a `var` property MUST NOT be durable, nor what it reaches.

#### Scenario: A remembered model's val property
- **WHEN** `class Model { val items: List<Int> = listOf(1, 2); var name: String = "a" }` and `@Composable fun Show(xs: &List<Int>) { println(xs.size) }` are declared and `fun main() { val c = composition { val m = remember { Model() }; Show(m.items) } }` runs with `--check-allocations`
- **THEN** stdout is `2`, and the exit status is 0: `m.items` is durable and passed as a pointer

### Requirement: Class Values Given to Composables Are Kept by Reference
A value of class type given to a composable's parameter of class type MUST be an owned argument: the callee receives another reference. Given to a reference parameter, it MUST be passed as a pointer when its place is durable; otherwise the group open at the call MUST keep a reference to the object until the call runs again with another one, released at the end of that pass.

#### Scenario: A local object given to two composables
- **WHEN** `class Todo(val id: Int)`, `@Composable fun Row(todo: Todo) { println(todo.id) }` and `@Composable fun Ref(todo: &Todo) { println(todo.id + 10) }` are declared and `fun main() { val c = composition { val t = Todo(1); Row(t); Ref(t); Row(t) } }` runs with `--check-allocations`
- **THEN** stdout is `1`, `11` and `1`, one per line, and the exit status is 0: `t` is neither moved into the composition nor rejected

### Requirement: A Class Argument of a Composable Is Never Rejected for Its Lifetime
`ArgumentDoesNotOutliveComposable` (`E4037`) and `UseAfterMove` (`E5001`) MUST NOT be reported for a class-typed argument of a composable, wherever the argument is read from.

#### Scenario: An element of a state list given to a row
- **WHEN** `class Todo(val id: Int)` and `@Composable fun Row(todo: Todo) { println(todo.id) }` are declared and `fun main() { val items = mutableStateListOf(Todo(1), Todo(2)); val c = composition { for (t in items) { key(t.id) { Row(t) } } } }` runs with `--check-allocations`
- **THEN** stdout is `1` and `2`, one per line, and the exit status is 0

### Requirement: Closures the Composition Keeps Capture Class Values by Reference
A closure the composition keeps ("Closures Kept by the Composition Capture What Outlives Them") MUST capture a path through a class value by the first rule that applies: a `Copy` path of `val` properties by copy; a durable place by pointer; otherwise a reference to the first class value on the path that no `var` property precedes, through which it reads the rest when it runs. A `var` local MUST stay `E4028`. No capture MUST be `E4037` because its type is a class.

#### Scenario: A row's callbacks capture their item
- **WHEN** `class Todo(val id: Int) { var done: Boolean = false; fun toggle() { done = !done } }`, `class TodoList { var removed: Int = 0; fun remove(todo: Todo) { removed = todo.id } }`, `@Composable fun Button(onClick: &() -> Unit) { onClick() }` and `@Composable fun Row(todo: Todo, list: TodoList) { Button(onClick = { todo.toggle() }); Button(onClick = { list.remove(todo) }) }` are declared and `fun main() { val t = Todo(3); val l = TodoList(); val c = composition { Row(t, l) }; println(t.done); println(l.removed) }` runs with `--check-allocations`
- **THEN** stdout is `true` and `3`, one per line, and the exit status is 0: each closure holds references to the objects it names

### Requirement: A Var String Field Is Not Guarded
A `var` field or property whose declared type is `String` or `String?` MUST NOT be guarded: reading, borrowing or writing it MUST take no access and never raise `field accessed while borrowed`. A write MUST compute the new value first and run no program code between releasing the old reference and storing it. Another field that is not `Copy` MUST stay guarded, one of a struct's or a function's type parameter included, except a field of word type ("A Var Field of Word Type Is Not Guarded").

#### Scenario: A callee assigns the field it was lent
- **WHEN** `struct Holder { var name: String }` and `fun show(text: &String, h: &Holder) { h.name = "new"; println(text) }` are declared and `fun main() { val h = Holder("old"); show(h.name, h); println(h.name) }` runs with `--check-allocations`
- **THEN** stdout is `old` and `new`, one per line, and the exit status is 0

#### Scenario: A class's var string property
- **WHEN** `class Profile(var name: String)`, `fun rename(p: Profile): Int { p.name = p.name + "!"; return p.name.length }` and `fun show(text: &String, n: Int) { println(text); println(n) }` are declared and `fun main() { val p = Profile("Ada"); show(p.name, rename(p)); val t = p.name; println(t) }` runs with `--check-allocations`
- **THEN** stdout is `Ada`, `4` and `Ada!`, one per line, and the exit status is 0

#### Scenario: A state's string stays guarded
- **WHEN** `fun clear(s: &MutableState<String>) { s.value = "" }` and `fun show(text: &String, s: &MutableState<String>) { clear(s); println(text) }` are declared and `fun main() { val s = mutableStateOf("old"); show(s.value, s) }` runs
- **THEN** stderr holds `IllegalStateException: field accessed while borrowed`, and the exit status is 101: the state's field has the type of a type parameter

### Requirement: A Shared Borrow of a Var String Field Lends a Share
A shared borrow of a place whose last field is a `var` field of type `String` or `String?`, written with `&` or implicit (an argument, a receiver, an operand, a template part, a printed argument), MUST borrow a temporary holding a reference to the string read at that point, living until the statement ends, or the block of the `val` or `var` it initializes. A later write of the field MUST NOT change what the borrow reads. A `&mut` borrow MUST be the field's own address.

#### Scenario: An earlier operand keeps its value
- **WHEN** `struct Holder { var name: String }` and `fun rename(h: &Holder): String { h.name = "new"; return "!" }` are declared and `fun main() { val h = Holder("old"); println("${h.name}${rename(h)}"); h.name = "old"; println(h.name + rename(h)); h.name = "old"; println(h.name == rename(h)); println(h.name) }` runs with `--check-allocations`
- **THEN** stdout is `old!`, `old!`, `false` and `new`, one per line, and the exit status is 0

#### Scenario: A written borrow keeps the string it read
- **WHEN** `struct Holder { var name: String }` and `fun grow(s: &mut String) { *s = s + "!" }` are declared and `fun main() { val h = Holder("old"); val r = &h.name; h.name = "later"; println(r); grow(&mut h.name); println(h.name) }` runs with `--check-allocations`
- **THEN** stdout is `old` and `later!`, one per line, and the exit status is 0

### Requirement: Strings Given to Composables Are Never Rejected
A string given to a reference parameter of a composable MUST be passed as its address when its place is durable. Any other string MUST be kept by the group open at the call: a reference to it, or the temporary itself, kept while it equals the one kept there by `==` and replaced otherwise, the old one released at the end of the pass. Such an argument MUST NOT be rejected with `E4037`, and a local given this way MUST NOT be moved: it stays usable.

#### Scenario: A var field, a local and a getter's result shown in a label
- **WHEN** `struct Box { var title: String, val name: String }`, `fun Box.label(): &String = &name` and `compose fun Label(s: &String) { println(s) }` are declared, and `compose fun Screen(b: &Box, local: String) { Label(b.title); Label(local); Label(b.label()); println(local.length) }` is composed by `fun main() { val b = Box("t", "n"); val c = composition { Screen(b, "loc") } }` under `--check-allocations`
- **THEN** stdout is `t`, `loc`, `n` and `3`, one per line, and the exit status is 0: nothing is `E4037` or `E5001`, and the composition releases what it kept when it is dropped

#### Scenario: An equal string keeps its slot
- **WHEN** `compose fun Label(s: &String) { println("label") }` and `compose fun Screen(n: &MutableState<Int>) { Label("n is ${n.value / 10}") }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose(); n.value = 10; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `label` and `label`: the second pass makes an equal string, which leaves `Label` skipped, and the third makes another one

### Requirement: Closures the Composition Keeps Capture Strings by Pointer or by Share
A closure the composition keeps (`references`, "Kept Closures") MUST capture a string by pointer when its place is durable and by a reference to the string otherwise, never `E4037` or `E4028` for being a string. Two such closures with the same code MUST be equal when each string capture equals the other's by `==`.

#### Scenario: A handler that captures a local string
- **WHEN** `compose fun Row(onClick: &() -> Unit) { println("row") }` and `compose fun Screen(n: &MutableState<Int>) { val label = "item ${n.value / 10}"; Row(onClick = { println(label) }) }` are declared and `fun main() { val n = mutableStateOf(1); val c = composition { Screen(n) }; n.value = 2; c.recompose() }` runs with `--check-allocations`
- **THEN** stdout is `row`, once: the second pass builds a handler whose captured string equals the kept one's, so `Row` is skipped

### Requirement: A Var Field of Word Type Is Not Guarded
A `var` field or property whose declared type is a word, `Any`, `Any?`, or a class's or an interface's type parameter or its nullable, MUST NOT be guarded, as a `var` string field is not: reading, borrowing or writing it MUST take no access and MUST never raise `field accessed while borrowed`. A by-value read of it MUST take a share of the word (`ownership`, "A Place of Word Type Is Read by Sharing").

#### Scenario: A template whose later part writes an earlier part's property
- **WHEN** `class Pet(val id: Int)` and `class Box<T>(var value: T)` are declared, with `fun bump(b: Box<Int>): Int { b.value = b.value + 1; return 0 }`, `fun swapPet(b: Box<Pet>): String { b.value = Pet(9); return "!" }` and `fun swapWord(b: Box<Any?>): String { b.value = null; return " " }`, and `fun main() { val b = Box(1); println("${b.value} ${bump(b)} ${b.value}"); val p = Box(Pet(1)); println("${p.value.id} ${swapPet(p)} ${p.value.id}"); val w = Box<Any?>("old"); println("${w.value ?: "null"}${swapWord(w)}${w.value ?: "null"}") }` runs with `--check-allocations`
- **THEN** stdout is `1 0 2`, `1 ! 9` and `old null`, one per line, and the exit status is 0

### Requirement: A Shared Borrow of a Var Word Field Lends a Share
A shared borrow of a `var` field of word type, written or implicit (an argument, a receiver, an operand, a template part, a printed argument), MUST lend a share of the word taken where the borrow is made, released where the access of a guarded field would have ended, so that a later write of the field changes nothing an earlier read or borrow sees. A `&mut` borrow MUST be the field's own address.

#### Scenario: A word compared with what replaced it
- **WHEN** `class Box<T>(var value: T)`, `fun replace(b: Box<Int>): Int { val old = b.value; b.value = old + 10; return old }` and `fun rename(b: Box<String>): String { b.value = "new"; return "old" }` are declared and `fun main() { val a = Box(5); println(a.value == replace(a)); println(a.value); val s = Box("old"); println(s.value == rename(s)); println(s.value) }` runs with `--check-allocations`
- **THEN** stdout is `true`, `15`, `true` and `new`, one per line, and the exit status is 0

#### Scenario: A loop that reads and writes a word property
- **WHEN** `class Pet(val id: Int)` and `class Box<T>(var value: T)` are declared and a `main` adds `0..4` into a `Box(0)` by `b.value = b.value + i`, reads and replaces a `Box<Pet?>` three times in a `while` loop printing `previous?.id ?: -1`, and reads and replaces a `Box<Any>` holding a `Pet` three times in a `for` loop printing `held is Pet`, with `--check-allocations`
- **THEN** stdout is `10`, `-1`, `0`, `1`, `true`, `false` and `false`, one per line, and the exit status is 0
